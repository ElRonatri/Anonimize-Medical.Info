//! Ventana de Anonimize Medical (Tauri). Toda la lógica está en `anonimizer-api`; aquí sólo se
//! abre una ventana privada y se reenvían las llamadas de la interfaz al comando `api`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod probe;

use anonimizer_api::prefs::{cleanup_profile, cleanup_profile_with, webview_profile_dir};
use anonimizer_api::worker::{self, WorkerCommand};
use anonimizer_api::{selftest, Api, PrefStore, Window};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_dialog::DialogExt;

const ACCEPTED: &[&str] = &["pdf", "txt"];

/// Argumentos de WebView2 (Windows): sin informes de fallos (Crashpad) ni rebote al desplazar.
/// Reemplazan los de Tauri, así que se repiten los suyos (`msWebOOUI,msPdfOOUI,msSmartScreenProtection`).
#[cfg(windows)]
const WEBVIEW2_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,ElasticOverscroll \
--disable-breakpad --disable-crash-reporter";

#[derive(Default)]
struct Args {
    self_test: bool,
    self_test_report: Option<PathBuf>,
    expect_ocr: Option<String>,
    low_resources: bool,
    privacy: Option<PathBuf>,
    sentinel: String,
    crash: bool,
    hold: f64,
    deadline: f64,
    memory: Option<PathBuf>,
    idle: f64,
}

fn number(it: &mut impl Iterator<Item = String>, name: &str) -> Result<f64, String> {
    it.next().and_then(|v| v.parse().ok()).ok_or(format!("{name}: falta un número"))
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args { hold: 5.0, deadline: 600.0, idle: 70.0, ..Args::default() };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--self-test" => args.self_test = true,
            "--self-test-report" => args.self_test_report = Some(it.next().ok_or("falta la ruta del informe")?.into()),
            "--expect-ocr" => {
                let engine = it.next().ok_or("falta el motor de OCR")?;
                if !["tesseract", "rapidocr"].contains(&engine.as_str()) {
                    return Err(format!("motor de OCR desconocido: {engine}"));
                }
                args.expect_ocr = Some(engine);
            }
            "--low-resources" => args.low_resources = true,
            "--privacy-probe" => args.privacy = Some(it.next().ok_or("falta la carpeta de la sonda")?.into()),
            "--probe-sentinel" => args.sentinel = it.next().ok_or("falta el centinela")?,
            "--probe-crash" => args.crash = true,
            "--probe-hold" => args.hold = number(&mut it, "--probe-hold")?,
            "--probe-deadline" => args.deadline = number(&mut it, "--probe-deadline")?,
            "--memory-probe" => args.memory = Some(it.next().ok_or("falta la ruta del informe")?.into()),
            "--probe-idle" => args.idle = number(&mut it, "--probe-idle")?,
            other => return Err(format!("argumento desconocido: {other}")),
        }
    }
    if args.privacy.is_some() && args.sentinel.split_whitespace().count() < 3 {
        return Err("--probe-sentinel debe tener tres palabras (p. ej. 'Zxqwerty Centinela Qwmzk')".into());
    }
    Ok(args)
}

/// Diálogos nativos (tauri-plugin-dialog). Se llaman desde un hilo de trabajo, nunca desde el
/// hilo de la ventana.
struct TauriWindow(AppHandle);

impl Window for TauriWindow {
    fn open_files(&self) -> Vec<String> {
        self.0
            .dialog()
            .file()
            .add_filter("Documentos", ACCEPTED)
            .blocking_pick_files()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|p| p.into_path().ok())
            .map(|p| p.to_string_lossy().into_owned())
            .collect()
    }

    fn save_file(&self, default_name: &str, label: &str, ext: &str) -> Option<PathBuf> {
        self.0
            .dialog()
            .file()
            .set_file_name(default_name)
            .add_filter(label, &[ext.trim_start_matches('.')])
            .blocking_save_file()
            .and_then(|p| p.into_path().ok())
    }

    fn pick_folder(&self) -> Option<PathBuf> {
        self.0.dialog().file().blocking_pick_folder().and_then(|p| p.into_path().ok())
    }

    fn copy_text(&self, _text: &str) -> Result<(), String> {
        // Sin portapapeles nativo: el backend sólo aprueba (tras verificar) y la interfaz copia.
        Err("no_clipboard".into())
    }
}

/// Único comando expuesto: la interfaz llama `invoke('api', {method, args})`.
#[tauri::command]
async fn api(state: tauri::State<'_, Api>, method: String, args: Vec<Value>) -> Result<Value, String> {
    if method == probe::PROBE_UI_METHOD && probe::store_ui_result(args.first().cloned().unwrap_or(Value::Null)) {
        return Ok(json!({"ok": true}));
    }
    let api = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || api.call(&method, &args)).await.map_err(|e| e.to_string())
}

fn main() {
    // Proceso de extracción (lo lanza la propia app): lee un PDF tras otro por las tuberías.
    if std::env::args().nth(1).as_deref() == Some(worker::WORKER_ARG) {
        std::process::exit(worker::serve());
    }
    worker::limit_crash_reports(false); // informes de error de Windows sin el heap
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let context = tauri::generate_context!();
    if args.self_test {
        let bundled = context.assets().get(&"index.html".into()).is_some();
        let api = Api::new(PrefStore::new(None), args.low_resources, None).with_worker(Some(WorkerCommand::current_exe()));
        let report = selftest::self_test(&api, args.expect_ocr.as_deref(), bundled);
        api.shutdown();
        let text = serde_json::to_string_pretty(&report).unwrap_or_default();
        println!("{text}");
        if let Some(path) = args.self_test_report {
            if std::fs::write(&path, &text).is_err() {
                std::process::exit(1);
            }
        }
        std::process::exit(if report["ok"] == json!(true) { 0 } else { 1 });
    }

    // Perfil de la vista web en una carpeta propia, en modo privado: nada de la página (caché,
    // almacenamiento local) sobrevive al cierre. Se limpia también al iniciar (en `setup`, ya
    // confirmado que no hay otra copia abierta usándolo), por si un cierre con error dejó restos.
    // Las preferencias van a prefs.json (validadas en Rust).
    let profile = webview_profile_dir();
    let low = args.low_resources;
    let privacy = args.privacy.clone().map(|dir| {
        std::sync::Arc::new(probe::Privacy::start(probe::PrivacyArgs {
            dir,
            sentinel: args.sentinel.clone(),
            crash: args.crash,
            hold: args.hold,
            deadline: args.deadline,
        }))
    });
    let memory = args.memory.clone().map(|report| {
        std::sync::Arc::new(probe::Memory::start(probe::MemoryArgs { report, idle: args.idle, deadline: args.deadline }))
    });
    let (privacy_setup, memory_setup) = (privacy.clone(), memory.clone());
    let app = tauri::Builder::default()
        // Una sola copia abierta: la segunda trae al frente la ventana de la primera y se cierra
        // antes de tocar el perfil de la vista web o las preferencias.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![api])
        .setup(move |app| {
            cleanup_profile(&webview_profile_dir());
            let handle = app.handle().clone();
            let api = Api::new(PrefStore::new(None), low, Some(Box::new(TauriWindow(handle.clone()))))
                .with_worker(Some(WorkerCommand::current_exe()));
            app.manage(api.clone());
            let builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("Anonimize Medical")
                .inner_size(1280.0, 820.0)
                .min_inner_size(900.0, 600.0)
                .background_color(tauri::window::Color(0x0f, 0x17, 0x2a, 0xff))
                .incognito(true)
                .data_directory(webview_profile_dir())
                .disable_drag_drop_handler() // la zona de soltar es HTML5 (como en PyWebView)
                .devtools(cfg!(debug_assertions))
                .on_page_load(|_, payload| {
                    if payload.event() == PageLoadEvent::Finished {
                        probe::PAGE_LOADED.store(true, Ordering::Relaxed);
                    }
                });
            #[cfg(windows)]
            let builder = builder.additional_browser_args(WEBVIEW2_ARGS);
            let window = builder.build()?;
            if let Some(p) = privacy_setup.clone() {
                std::thread::spawn(move || p.drive(&handle, &window, &api));
            } else if let Some(m) = memory_setup.clone() {
                std::thread::spawn(move || m.drive(&handle, &api));
            }
            Ok(())
        })
        .build(context)
        .expect("no se pudo iniciar la ventana");
    let code = app.run_return(move |handle, event| {
        if let RunEvent::Exit = event {
            if let Some(api) = handle.try_state::<Api>() {
                api.shutdown();
            }
        }
    });
    // La ventana ya cerró: se borra el perfil (reintenta ~18 s mientras WebView2 suelta los archivos).
    let started = std::time::Instant::now();
    cleanup_profile_with(&profile, 60);
    let cleanup_seconds = started.elapsed().as_secs_f64();
    let code = match (&privacy, &memory) {
        (Some(p), _) => p.finish(cleanup_seconds),
        (_, Some(m)) => m.exit_code(),
        _ => code,
    };
    std::process::exit(code);
}
