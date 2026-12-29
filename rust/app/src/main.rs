//! Ventana de Anonimize Medical (Tauri). Toda la lógica está en `anonimizer-api`; aquí sólo se
//! abre una ventana privada y se reenvían las llamadas de la interfaz al comando `api`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anonimizer_api::prefs::{cleanup_profile, webview_profile_dir};
use anonimizer_api::{selftest, Api, PrefStore, Window};
use serde_json::{json, Value};
use std::path::PathBuf;
use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_dialog::DialogExt;

const ACCEPTED: &[&str] = &["pdf", "txt"];

#[derive(Default)]
struct Args {
    self_test: bool,
    self_test_report: Option<PathBuf>,
    expect_ocr: Option<String>,
    low_resources: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args::default();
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
            other => return Err(format!("argumento desconocido: {other}")),
        }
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
        // La interfaz copia con navigator.clipboard; sin complemento de portapapeles nativo.
        Err("no_clipboard".into())
    }
}

/// Único comando expuesto: la interfaz llama `invoke('api', {method, args})`.
#[tauri::command]
async fn api(state: tauri::State<'_, Api>, method: String, args: Vec<Value>) -> Result<Value, String> {
    let api = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || api.call(&method, &args)).await.map_err(|e| e.to_string())
}

fn main() {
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
        let api = Api::new(PrefStore::new(None), args.low_resources, None);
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
    // almacenamiento local) sobrevive al cierre. Se limpia también al iniciar, por si un cierre
    // con error dejó restos. Las preferencias van a prefs.json (validadas en Rust).
    let profile = webview_profile_dir();
    cleanup_profile(&profile);
    let low = args.low_resources;
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![api])
        .setup(move |app| {
            let handle = app.handle().clone();
            app.manage(Api::new(PrefStore::new(None), low, Some(Box::new(TauriWindow(handle)))));
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("Anonimize Medical")
                .inner_size(1280.0, 820.0)
                .min_inner_size(900.0, 600.0)
                .background_color(tauri::window::Color(0x0f, 0x17, 0x2a, 0xff))
                .incognito(true)
                .data_directory(webview_profile_dir())
                .disable_drag_drop_handler() // la zona de soltar es HTML5 (como en PyWebView)
                .devtools(cfg!(debug_assertions))
                .build()?;
            Ok(())
        })
        .build(context)
        .expect("no se pudo iniciar la ventana");
    app.run(move |handle, event| {
        if let RunEvent::Exit = event {
            if let Some(api) = handle.try_state::<Api>() {
                api.shutdown();
            }
            cleanup_profile(&profile);
        }
    });
}
