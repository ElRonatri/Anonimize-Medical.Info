//! Segunda capa de privacidad en la API Rust (equivale a tests/test_guard.py, parte de integración).
//! Cada prueba tiene su control: el dato presente bloquea; sin él, se guarda.

use anonimizer_api::api::{atomic_write, verify_output};
use anonimizer_api::{Api, PrefStore, Window};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("anonimize-guard-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[derive(Default)]
struct Clip(Arc<Mutex<Vec<String>>>);

impl Window for Clip {
    fn open_files(&self) -> Vec<String> {
        vec![]
    }
    fn save_file(&self, _: &str, _: &str, _: &str) -> Option<PathBuf> {
        None
    }
    fn pick_folder(&self) -> Option<PathBuf> {
        None
    }
    fn copy_text(&self, text: &str) -> Result<(), String> {
        self.0.lock().unwrap().push(text.to_string());
        Ok(())
    }
}

fn api_in(dir: &Path, window: Option<Clip>) -> Api {
    Api::new(
        PrefStore::new(Some(dir.join("prefs.json"))),
        false,
        window.map(|w| Box::new(w) as Box<dyn Window>),
    )
}

fn residue(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".partial"))
        .collect()
}

fn pdfium_ok() -> bool {
    match anonimizer_pdf::pdfium::lock() {
        Ok(_) => true,
        Err(e) if std::env::var_os("ANONIMIZE_REQUIRE_PDFIUM").is_some() => panic!("{e}"),
        Err(_) => false,
    }
}

#[test]
fn export_blocks_what_the_main_engine_missed() {
    let dir = temp_dir("missed");
    let api = api_in(&dir, None);
    let item = api.process_text("Diagnóstico: neumonía. Control en 2 semanas.", json!({}))
        ["result"]
        .clone();
    let mut doc = json!({"id": item["id"], "name": "x", "edited": true, "meta": {},
        "text": "Diagnóstico: neumonía.\nContacto de emergencia: Wanjiru Kamau, +56 9 8765 4321"});
    let target = dir.join("documento_anonimizado.md");
    let r = api.export_document(&target, &doc, "md", &json!({}));
    assert_eq!(r["error"], json!("privacy_check_failed"), "{r}");
    assert_eq!(r["guard"]["verdict"], json!("block"));
    assert!(!target.exists() && residue(&dir).is_empty());
    assert!(!r.to_string().contains("Wanjiru") && !r.to_string().contains("8765"));
    // Control: sin el dato se guarda.
    doc["text"] = json!("Diagnóstico: neumonía.\nContacto de emergencia: [CONTACTO_1]");
    assert_eq!(
        api.export_document(&target, &doc, "md", &json!({}))["ok"],
        json!(true)
    );
    assert!(target.exists());
    // La lista de excepciones es por valor.
    doc["text"] = json!("Contacto de emergencia: Wanjiru Kamau");
    let r = api.export_document(
        &target,
        &doc,
        "md",
        &json!({"whitelist": ["Wanjiru Kamau"]}),
    );
    assert_eq!(r["ok"], json!(true), "{r}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_batch_with_one_bad_document_writes_nothing() {
    let dir = temp_dir("batch");
    let api = api_in(&dir, None);
    let a = api.process_text("Diagnóstico: neumonía.", json!({}))["result"]["id"].clone();
    let b = api.process_text("Diagnóstico: asma.", json!({}))["result"]["id"].clone();
    let mut docs = vec![
        json!({"id": a, "name": "a", "edited": false, "text": "Diagnóstico: neumonía.", "meta": {}}),
        json!({"id": b, "name": "b", "edited": true, "meta": {}, "text": "Diagnóstico: asma. Correo: i.okonkwo44@correo.cl"}),
    ];
    let out = dir.join("salida");
    std::fs::create_dir_all(&out).unwrap();
    let r = api.export_to_folder(&out, &docs, "txt", &json!({}), false);
    assert!(
        r["ok"] != json!(true) && r["failed_index"] == json!(2) && r["written"] == json!([]),
        "{r}"
    );
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0);
    docs[1]["text"] = json!("Diagnóstico: asma. Correo: [EMAIL_1]");
    assert_eq!(
        api.export_to_folder(&out, &docs, "txt", &json!({}), false)["count"],
        json!(2)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_failed_write_leaves_no_partial_file() {
    let dir = temp_dir("write");
    let target = dir.join("ocupado");
    std::fs::create_dir_all(target.join("dentro")).unwrap(); // renombrar sobre una carpeta no vacía falla
    assert!(atomic_write(&target, b"datos").is_err());
    assert!(residue(&dir).is_empty());
    assert!(atomic_write(&dir.join("ok.txt"), b"datos").is_ok() && residue(&dir).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_clipboard_is_checked_too() {
    let dir = temp_dir("clip");
    let copied = Arc::new(Mutex::new(vec![]));
    let api = api_in(&dir, Some(Clip(copied.clone())));
    assert_eq!(
        api.copy_to_clipboard("Paciente: Ignatius Okonkwo-Prieto")["error"],
        json!("privacy_check_failed")
    );
    assert!(copied.lock().unwrap().is_empty());
    assert_eq!(
        api.copy_to_clipboard("Paciente: [PACIENTE_1]")["ok"],
        json!(true)
    );
    assert_eq!(copied.lock().unwrap().len(), 1);
    // una alerta pendiente tampoco se copia
    assert_eq!(api.copy_to_clipboard("Se adjunta 137755130")["error"], json!("privacy_review_required"));
    assert_eq!(copied.lock().unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// PDF mínimo escrito a mano (con su tabla xref) para inyectar partes ocultas.
fn hand_pdf(text: &str, title: Option<&str>, annotation: bool, attachment: bool) -> Vec<u8> {
    let content = format!("BT /F1 12 Tf 72 720 Td ({text}) Tj ET");
    let mut objs: Vec<String> = vec![];
    let names = if attachment {
        " /Names << /EmbeddedFiles << /Names [(a.txt) 7 0 R] >> >>"
    } else {
        ""
    };
    objs.push(format!("<< /Type /Catalog /Pages 2 0 R{names} >>"));
    objs.push("<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into());
    let annots = if annotation { " /Annots [6 0 R]" } else { "" };
    objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >>{annots} >>"));
    objs.push(format!(
        "<< /Length {} >>\nstream\n{content}\nendstream",
        content.len()
    ));
    objs.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into());
    objs.push(
        "<< /Type /Annot /Subtype /Text /Rect [400 400 500 450] /Contents (RUT 13.775.513-0) >>"
            .into(),
    );
    objs.push("<< /Type /Filespec /F (a.txt) /EF << /F 8 0 R >> >>".into());
    objs.push("<< /Type /EmbeddedFile /Length 4 >>\nstream\nhola\nendstream".into());
    let info = title.map(|t| format!("<< /Title ({t}) >>"));
    if let Some(i) = &info {
        objs.push(i.clone());
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = vec![];
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for off in offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    let info_ref = if info.is_some() {
        format!(" /Info {} 0 R", objs.len())
    } else {
        String::new()
    };
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R{info_ref} >>\nstartxref\n{xref}\n%%EOF\n",
            objs.len() + 1
        )
        .as_bytes(),
    );
    out
}

fn verdict(pdf: &[u8]) -> Value {
    verify_output(
        "pdf",
        pdf,
        &Value::Null,
        None,
        Path::new("documento_anonimizado.pdf"),
        &[],
        true,
    )
}

#[test]
fn pdf_hidden_content_blocks() {
    if !pdfium_ok() {
        return;
    }
    let clean = hand_pdf("Paciente: [PACIENTE_1]. Neumonia.", None, false, false);
    assert_ne!(
        verdict(&clean)["verdict"],
        json!("block"),
        "{}",
        verdict(&clean)
    );
    let visible = hand_pdf("Paciente: Ignatius Okonkwo", None, false, false);
    assert_eq!(verdict(&visible)["verdict"], json!("block"));
    for (pdf, what) in [
        (
            hand_pdf(
                "Paciente: [PACIENTE_1].",
                Some("Nombre: Ignatius Okonkwo"),
                false,
                false,
            ),
            "metadata",
        ),
        (
            hand_pdf("Paciente: [PACIENTE_1].", None, true, false),
            "annotation",
        ),
        (
            hand_pdf("Paciente: [PACIENTE_1].", None, false, true),
            "attachment",
        ),
    ] {
        let v = verdict(&pdf);
        assert_eq!(v["verdict"], json!("block"), "{what} {v}");
    }
    assert_eq!(verdict(b"%PDF-1.4 basura")["verdict"], json!("block"));
}

#[test]
fn a_pending_alert_writes_nothing_and_keeps_existing_files() {
    // Revisión de Codex e99d13c: un RUT válido sin formato (alerta «review») no debe escribirse.
    let dir = temp_dir("review");
    let api = api_in(&dir, None);
    let item = api.process_text("Diagnóstico: neumonía.", json!({}))["result"].clone();
    let mut doc = json!({"id": item["id"], "name": "x", "edited": true, "meta": {}, "text": "137755130"});
    let target = dir.join("documento_anonimizado.txt");
    std::fs::write(&target, "contenido anterior").unwrap();
    let r = api.export_document(&target, &doc, "txt", &json!({}));
    assert_eq!(r["error"], json!("privacy_review_required"), "{r}");
    assert_eq!(r["guard"]["by_category"], json!({"ID": 1}));
    assert!(!r.to_string().contains("137755130"));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "contenido anterior");
    assert!(residue(&dir).is_empty());
    // Resolver la alerta: conservar ese valor concreto, u ocultarlo.
    assert_eq!(api.export_document(&target, &doc, "txt", &json!({"whitelist": ["137755130"]}))["ok"], json!(true));
    doc["text"] = json!("[RUN_CL_1]");
    assert_eq!(api.export_document(&target, &doc, "txt", &json!({}))["ok"], json!(true));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn page_images_are_a_notice_not_an_identity_alert() {
    use anonimizer_core::file_guard::inspect_sections;
    let notice = vec!["pdf_page_images".to_string()];
    let clean = Ok((vec![("text".to_string(), "Paciente: [PACIENTE_1].".to_string())], notice.clone(), 2));
    let i = inspect_sections("pdf", clean, None, None, &[], &|_| 0);
    assert_eq!((i.verdict(), i.notices()), ("pass", vec!["pdf_page_images"]));
    let ambiguous = Ok((vec![("text".to_string(), "Se adjunta 137755130".to_string())], notice, 2));
    assert_eq!(inspect_sections("pdf", ambiguous, None, None, &[], &|_| 0).verdict(), "review");
}

#[test]
fn gray_document_is_not_exported_or_copied_until_its_pages_are_accepted() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let dir = temp_dir("gray");
    let copied = Arc::new(Mutex::new(vec![]));
    let api = api_in(&dir, Some(Clip(copied.clone())));
    // PDF sin capa de texto (como un escaneo) leído sin OCR: la página no se pudo verificar.
    let pdf = anonimizer_pdf::writer::synthetic_text_pdf(&[]);
    let files = vec![json!({"name": "scan.pdf", "data": anonimizer_api::api::b64encode(&pdf)})];
    let job = api.start_batch(files, json!({"ocr_mode": "off"}))["job_id"].as_str().unwrap().to_string();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let state = loop {
        let s = api.get_job(&job, vec![]);
        if s["done"] == json!(true) || std::time::Instant::now() > deadline {
            break s;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let id = state["items"][0]["id"].clone();
    let text = state["results"][id.as_str().unwrap()]["text"].clone();
    let doc = json!({"id": id, "name": "x", "text": text, "edited": false, "meta": {}});
    let r = api.review_documents(std::slice::from_ref(&doc), &json!({}));
    let r = &r["reviews"][id.as_str().unwrap()];
    assert_eq!((r["status"].clone(), r["pending_incomplete"].clone()), (json!("gray"), json!(["1"])), "{r}");

    let target = dir.join("salida.txt");
    std::fs::write(&target, "anterior").unwrap();
    let res = api.export_document(&target, &doc, "txt", &json!({}));
    assert_eq!((res["error"].clone(), res["pages"].clone()), (json!("incomplete_pages"), json!(["1"])));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "anterior");
    let out = dir.join("lote");
    std::fs::create_dir_all(&out).unwrap();
    let res = api.export_to_folder(&out, std::slice::from_ref(&doc), "txt", &json!({}), false);
    assert_eq!(res["error"], json!("incomplete_pages"));
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0);
    let res = api.call("copy_to_clipboard", &[text.clone(), json!({}), doc.clone()]);
    assert_eq!(res["error"], json!("incomplete_pages"));
    assert!(copied.lock().unwrap().is_empty());

    // control: aceptar esa página en ese documento permite entregarlo
    let mut accepted = doc.clone();
    accepted["accept_incomplete"] = json!(["1"]);
    let r = api.review_documents(std::slice::from_ref(&accepted), &json!({}));
    assert_eq!(r["reviews"][id.as_str().unwrap()]["status"], json!("green"));
    assert_eq!(api.export_document(&target, &accepted, "txt", &json!({}))["ok"], json!(true));
    assert_eq!(api.call("copy_to_clipboard", &[text, json!({}), accepted])["ok"], json!(true));
    assert_eq!(copied.lock().unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_partial_exception_writes_and_copies_nothing() {
    // Revisión de Codex 9d94502: «775» no autoriza el RUT 13.775.513-0 (ni «org» un correo).
    let dir = temp_dir("partial");
    let copied = Arc::new(Mutex::new(vec![]));
    let api = api_in(&dir, Some(Clip(copied.clone())));
    let item = api.process_text("Diagnóstico: neumonía.", json!({}))["result"].clone();
    let doc = json!({"id": item["id"], "name": "x", "edited": true, "meta": {}, "text": "RUT: 13.775.513-0"});
    let target = dir.join("salida.txt");
    std::fs::write(&target, "anterior").unwrap();
    let r = api.export_document(&target, &doc, "txt", &json!({"whitelist": ["775"]}));
    assert_eq!(r["error"], json!("privacy_check_failed"), "{r}");
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "anterior");
    assert!(residue(&dir).is_empty());
    assert_eq!(api.copy_to_clipboard_with("Correo: paciente@example.org", &json!({"whitelist": ["org"]}))["ok"], json!(false));
    assert!(copied.lock().unwrap().is_empty());
    // control: el valor completo sí
    assert_eq!(api.export_document(&target, &doc, "txt", &json!({"whitelist": ["13.775.513-0"]}))["ok"], json!(true));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_alphanumeric_exception_does_not_authorize_the_bare_number() {
    // Revisión de Codex f627fa0: «REF137755130» o un correo con esos dígitos no autorizan el RUT.
    let dir = temp_dir("alnum");
    let copied = Arc::new(Mutex::new(vec![]));
    let api = api_in(&dir, Some(Clip(copied.clone())));
    let item = api.process_text("Diagnóstico: neumonía.", json!({}))["result"].clone();
    let doc = json!({"id": item["id"], "name": "x", "edited": true, "meta": {}, "text": "RUT: 13.775.513-0"});
    let target = dir.join("salida.txt");
    for kept in ["REF137755130", "137755130@example.org", "Ficha 137755130"] {
        std::fs::write(&target, "anterior").unwrap();
        let opts = json!({"whitelist": [kept]});
        let r = api.export_document(&target, &doc, "txt", &opts);
        assert_eq!(r["error"], json!("privacy_check_failed"), "{kept}: {r}");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "anterior");
        assert_eq!(api.copy_to_clipboard_with("RUT: 13.775.513-0", &opts)["ok"], json!(false), "{kept}");
    }
    assert!(copied.lock().unwrap().is_empty());
    // control: el identificador con otro formato sí
    let r = api.export_document(&target, &doc, "txt", &json!({"whitelist": ["13775513-0"]}));
    assert_eq!(r["ok"], json!(true), "{r}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn names_in_a_shift_handover_are_critical_even_in_lowercase() {
    // Revisión de Codex (fuzz-00053): nombres en minúsculas junto a sus RUT ya ocultos.
    use anonimizer_core::guard;
    let shift = "entrega de turno · Sala 3\n\
Cama 1: cristóbal tapia kamau, RUT [RUN_CL_1]. Dg: Colecistitis aguda litiásica.\n\
Cama 2: renata contreras rodríguez, RUT [RUN_CL_2]. Dg: Insuficiencia cardíaca.\n\
Cama 3: agustina carmen castro pérez, RUT [RUN_CL_3]. Dg: Fractura de radio distal.\n\
Cama 4: francisco ñancupil rodríguez, RUT [RUN_CL_4]. Dg: Infección urinaria baja.\n\
Cama 5: rosa camila gutiérrez figueroa, RUT [RUN_CL_5]. Dg: Insuficiencia cardíaca.\n";
    let chars: Vec<char> = shift.chars().collect();
    let all = guard::scan(shift, None, "text", &[]);
    let names: Vec<String> = all
        .iter()
        .filter(|f| f.rule == "bed_line")
        .map(|f| chars[f.start..f.end].iter().collect())
        .collect();
    assert_eq!(
        names,
        ["cristóbal tapia kamau", "renata contreras rodríguez", "agustina carmen castro pérez",
         "francisco ñancupil rodríguez", "rosa camila gutiérrez figueroa"]
    );
    for dx in ["Colecistitis aguda litiásica", "Insuficiencia cardíaca", "Fractura de radio distal"] {
        let at = shift[..shift.find(dx).unwrap()].chars().count();
        let end = at + dx.chars().count();
        assert!(!all.iter().any(|f| f.start < end && at < f.end), "{dx}");
    }
    assert_eq!(guard::verdict(&all), "block");
    let hidden = "Cama 1: [PACIENTE_1], RUT [RUN_CL_1]. Dg: Colecistitis aguda.\n";
    assert!(!guard::scan(hidden, None, "text", &[]).iter().any(|f| f.rule == "bed_line"));
    let dir = temp_dir("shift");
    let api = api_in(&dir, None);
    let item = api.process_text("Diagnóstico: neumonía.", json!({}))["result"].clone();
    let doc = json!({"id": item["id"], "name": "x", "edited": true, "meta": {}, "text": shift});
    let target = dir.join("turno.txt");
    assert_eq!(api.export_document(&target, &doc, "txt", &json!({}))["error"], json!("privacy_check_failed"));
    assert!(!target.exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn combined_acceptance_is_bound_to_the_document_not_the_position() {
    // Revisión de Codex 33f557c: aceptar 2:1 de A+B, quitar B y añadir C no acepta la página de C.
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let dir = temp_dir("combined-accept");
    let api = api_in(&dir, None);
    let a = api.process_text("Diagnóstico: neumonía.", json!({}))["result"]["id"].as_str().unwrap().to_string();
    let pdf = anonimizer_pdf::writer::synthetic_text_pdf(&[]);
    let file = |n: &str| json!({"name": n, "data": anonimizer_api::api::b64encode(&pdf)});
    let job = api.start_batch(vec![file("b.pdf"), file("c.pdf")], json!({"ocr_mode": "off"}))["job_id"]
        .as_str()
        .unwrap()
        .to_string();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let state = loop {
        let s = api.get_job(&job, vec![]);
        if s["done"] == json!(true) || std::time::Instant::now() > deadline {
            break s;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let b = state["items"][0]["id"].as_str().unwrap().to_string();
    let c = state["items"][1]["id"].as_str().unwrap().to_string();
    let combined = |ids: &[&str], accept: Value| {
        let ids: Vec<String> = ids.iter().map(|s| s.to_string()).collect();
        let res = api.combine_items(ids.clone(), json!({}));
        let text = if res["result"].is_object() { res["result"]["text"].clone() } else { res["text"].clone() };
        json!({"id": "combined", "ids": ids, "name": "", "text": text, "edited": false, "meta": {},
               "accept_incomplete": accept})
    };
    let status = |doc: &Value| {
        let r = api.review_documents(std::slice::from_ref(doc), &json!({}));
        (r["reviews"]["combined"]["status"].clone(), r["reviews"]["combined"]["pending_incomplete"].clone())
    };
    assert_eq!(status(&combined(&[&a, &b], json!([]))), (json!("gray"), json!(["2:1"])));
    let ab = combined(&[&a, &b], json!([format!("{b}#1")]));
    assert_eq!(status(&ab).0, json!("green"));
    assert_eq!(api.export_document(&dir.join("ab.txt"), &ab, "txt", &json!({}))["ok"], json!(true));
    for accept in [json!([format!("{b}#1")]), json!(["2:1"])] {
        let ac = combined(&[&a, &c], accept.clone());
        assert_eq!(status(&ac), (json!("gray"), json!(["2:1"])), "{accept}");
        let target = dir.join("ac.txt");
        assert_eq!(api.export_document(&target, &ac, "txt", &json!({}))["error"], json!("incomplete_pages"));
        assert!(!target.exists());
    }
    // controles: la página de C aceptada en C sí, también tras reordenar
    assert_eq!(status(&combined(&[&a, &c], json!([format!("{c}#1")]))).0, json!("green"));
    assert_eq!(status(&combined(&[&c, &a], json!([format!("{c}#1")]))).0, json!("green"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_shift_handover_is_not_delivered_with_any_separator() {
    // Revisión de Codex 99c072f: «; RUT» o « RUT» en vez de la coma dejaban pasar los nombres.
    let names = ["cristóbal tapia kamau", "renata contreras rodríguez", "agustina carmen castro pérez",
                 "francisco ñancupil rodríguez", "rosa camila gutiérrez figueroa"];
    let ruts = ["12.188.838-6", "17.947.574-K", "19.683.493-1", "21.038.164-3", "18.358.455-3"];
    let dir = temp_dir("shift-sep");
    let api = api_in(&dir, None);
    for sep in [", ", "; ", " ", " - ", " | ", " / ", ": ", ",\t"] {
        let mut source = String::from("entrega de turno · Sala 3\n");
        for (i, (n, r)) in names.iter().zip(ruts).enumerate() {
            source.push_str(&format!("Cama {}: {n}{sep}RUT {r}. Dg: Insuficiencia cardíaca.\n", i + 1));
        }
        let res = api.process_text(&source, json!({"region": "CL"}));
        let result = res["result"].clone();
        let doc = json!({"id": result["id"], "name": "x", "text": result["text"], "edited": false, "meta": result});
        let target = dir.join("turno.txt");
        let _ = std::fs::remove_file(&target);
        let out = api.export_document(&target, &doc, "txt", &json!({}));
        if out["ok"] == json!(true) {
            let written = std::fs::read_to_string(&target).unwrap().to_lowercase();
            assert!(!names.iter().any(|n| written.contains(n)), "{sep:?}: {written}");
        } else {
            assert_eq!(out["error"], json!("privacy_check_failed"), "{sep:?}: {out}");
            assert!(!target.exists(), "{sep:?}");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_shift_handover_is_not_delivered_in_any_layout() {
    // Revisión de Codex b4ade02: salto de línea antes del RUT o viñetas dejaban pasar los nombres.
    use anonimizer_core::guard;
    let names = ["cristóbal tapia kamau", "renata contreras rodríguez", "agustina carmen castro pérez",
                 "francisco ñancupil rodríguez", "rosa camila gutiérrez figueroa"];
    let ruts = ["12.188.838-6", "17.947.574-K", "19.683.493-1", "21.038.164-3", "18.358.455-3"];
    let layouts: [(&str, &str, &str); 5] = [("", ",\n", "salto"), ("- ", ", ", "viñeta"), ("1. ", ", ", "numerada"),
                                            ("* ", ";\n\n", "viñeta y salto"), ("**", ", ", "negrita")];
    let dir = temp_dir("shift-layout");
    let api = api_in(&dir, None);
    for (prefix, sep, label) in layouts {
        let mut source = String::from("entrega de turno · Sala 3\n");
        for (i, (n, r)) in names.iter().zip(ruts).enumerate() {
            let head = if prefix == "**" { format!("**Cama {}:**", i + 1) } else { format!("{prefix}Cama {}:", i + 1) };
            source.push_str(&format!("{head} {n}{sep}RUT {r}. Dg: Insuficiencia cardíaca.\n"));
        }
        let result = api.process_text(&source, json!({"region": "CL"}))["result"].clone();
        let text = result["text"].as_str().unwrap().to_string();
        // Control: el original sin censurar se bloquea. Si queda un nombre a la vista, también la salida.
        assert_eq!(guard::verdict(&guard::scan(&source, Some(&source), "text", &[])), "block", "{label}: original");
        let flat = text.to_lowercase().replace([' ', '\n'], "");
        if names.iter().any(|n| flat.contains(&n.replace(' ', ""))) {
            assert_eq!(guard::verdict(&guard::scan(&text, Some(&source), "text", &[])), "block", "{label}: {text}");
        }
        let doc = json!({"id": result["id"], "name": "x", "text": text, "edited": false, "meta": result});
        for fmt in ["txt", "md", "json"] {
            let target = dir.join(format!("turno.{fmt}"));
            let _ = std::fs::remove_file(&target);
            let out = api.export_document(&target, &doc, fmt, &json!({}));
            if out["ok"] == json!(true) {
                let written = std::fs::read_to_string(&target).unwrap().to_lowercase();
                assert!(!names.iter().any(|n| written.contains(n)), "{label} {fmt}");
            } else {
                assert_eq!(out["error"], json!("privacy_check_failed"), "{label} {fmt}: {out}");
                assert!(!target.exists(), "{label} {fmt}");
            }
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_shift_handover_is_detected_per_record_even_without_rut() {
    // Revisión de Codex b725596: « · RUT», tabla, sin RUT y salto de línea tras los dos puntos.
    use anonimizer_core::guard;
    let names = ["cristóbal tapia kamau", "renata contreras rodríguez", "agustina carmen castro pérez",
                 "francisco ñancupil rodríguez", "rosa camila gutiérrez figueroa"];
    let ruts = ["12.188.838-6", "17.947.574-K", "19.683.493-1", "21.038.164-3", "18.358.455-3"];
    let row = |v: &str, i: usize, n: &str, r: &str| -> String {
        let dx = "Insuficiencia cardíaca";
        match v {
            "punto medio" => format!("Cama {i}: {n} · RUT {r}. Dg: {dx}.\n"),
            "tabla" => format!("| Cama {i} | {n} | RUT {r} | {dx}. |\n"),
            "sin RUT" => format!("Cama {i}: {n}. Dg: {dx}.\n"),
            _ => format!("Cama {i}:\n{n}, RUT {r}. Dg:\n{dx}.\n"),
        }
    };
    let dir = temp_dir("shift-record");
    let api = api_in(&dir, None);
    for v in ["punto medio", "tabla", "sin RUT", "salto tras dos puntos"] {
        let mut source = String::from("entrega de turno · Sala 3\n");
        for (i, (n, r)) in names.iter().zip(ruts).enumerate() {
            source.push_str(&row(v, i + 1, n, r));
        }
        let result = api.process_text(&source, json!({"region": "CL"}))["result"].clone();
        let text = result["text"].as_str().unwrap().to_string();
        // Control: el original sin censurar se bloquea. Si queda un nombre a la vista, también la salida.
        assert_eq!(guard::verdict(&guard::scan(&source, Some(&source), "text", &[])), "block", "{v}: original");
        let flat = text.to_lowercase().replace([' ', '\n'], "");
        if names.iter().any(|n| flat.contains(&n.replace(' ', ""))) {
            assert_eq!(guard::verdict(&guard::scan(&text, Some(&source), "text", &[])), "block", "{v}: {text}");
        }
        let doc = json!({"id": result["id"], "name": "x", "text": text, "edited": false, "meta": result});
        for fmt in ["txt", "md", "json"] {
            let target = dir.join(format!("turno.{fmt}"));
            let _ = std::fs::remove_file(&target);
            let out = api.export_document(&target, &doc, fmt, &json!({}));
            if out["ok"] == json!(true) {
                let written = std::fs::read_to_string(&target).unwrap().to_lowercase();
                assert!(!names.iter().any(|n| written.contains(n)), "{v} {fmt}");
            } else {
                assert_eq!(out["error"], json!("privacy_check_failed"), "{v} {fmt}: {out}");
            }
        }
    }
    // control: filas sin nombre no alertan
    let rows = "Cama 1: [PACIENTE_1], RUT [RUN_CL_1]. Dg: Colecistitis aguda.\nCama 2: libre.\n\
Cama 3: Neumonía adquirida en la comunidad, en tratamiento.\nCama 4:\nDg: Insuficiencia cardíaca.\n\
**Cama 5:**\n\n**Dg:** Fractura de radio distal derecha.\n| Cama 6 | [PACIENTE_2] | [RUN_CL_2] | Fractura de cadera |\n\
- Cama 7: paciente estable, sin cambios.\n";
    assert!(!guard::scan(rows, None, "text", &[]).iter().any(|f| f.rule == "bed_line"));
    let _ = std::fs::remove_dir_all(dir);
}

/// Variantes de entrega de turno de `tests/test_guard.py::REC_VARIANTS` (datos inventados).
fn rec_variants() -> Vec<(&'static str, String)> {
    let names = ["cristóbal tapia kamau", "renata contreras rodríguez", "agustina carmen castro pérez",
                 "francisco ñancupil rodríguez", "rosa camila gutiérrez figueroa"];
    let ruts = ["12.188.838-6", "17.947.574-K", "19.683.493-1", "21.038.164-3", "18.358.455-3"];
    let dx = ["Colecistitis aguda litiásica", "Insuficiencia cardíaca", "Fractura de radio distal",
              "Infección urinaria baja", "Neumonía adquirida en la comunidad"];
    let rows = |f: &dyn Fn(usize, &str, &str, &str) -> String| -> String {
        let mut s = String::from("entrega de turno · Sala 3\n");
        for i in 0..5 {
            s.push_str(&f(i + 1, names[i], ruts[i], dx[i]));
        }
        s
    };
    let split = |n: &str| {
        let p: Vec<&str> = n.split(' ').collect();
        format!("{}\n{}", p[..2].join(" "), p[2..].join(" "))
    };
    let mut header = String::from("| Cama | Paciente | RUT | Diagnóstico |\n|---|---|---|---|\n");
    let mut one = String::from("entrega de turno: ");
    for i in 0..5 {
        header.push_str(&format!("| {} | {} | {} | {} |\n", i + 1, names[i], ruts[i], dx[i]));
        one.push_str(&format!("{}Cama {}: {}, RUT {}, Dg: {}.", if i > 0 { " " } else { "" }, i + 1, names[i], ruts[i], dx[i]));
    }
    vec![
        ("coma", rows(&|i, n, r, d| format!("Cama {i}: {n}, RUT {r}. Dg: {d}.\n"))),
        ("sin RUT", rows(&|i, n, _, d| format!("Cama {i}: {n}. Dg: {d}.\n"))),
        ("sin separador", rows(&|i, n, r, d| format!("Cama {i} {n} RUT {r} Dg {d}\n"))),
        ("punto y coma", rows(&|i, n, r, d| format!("Cama {i}; {n}; RUT {r}; Dg: {d}\n"))),
        ("viñeta", rows(&|i, n, r, d| format!("- Cama {i}: {n}, RUT {r}. Dg: {d}.\n"))),
        ("numerada", rows(&|i, n, r, d| format!("{i}. Cama {i}: {n}, RUT {r}. Dg: {d}.\n"))),
        ("salto antes", rows(&|i, n, r, d| format!("Cama {i}:\n{n}, RUT {r}. Dg: {d}.\n"))),
        ("salto después", rows(&|i, n, r, d| format!("Cama {i}: {n}\nRUT {r}\nDg: {d}\n"))),
        ("nombre partido", rows(&|i, n, r, d| format!("Cama {i}: {}, RUT {r}. Dg: {d}.\n", split(n)))),
        ("tabla", rows(&|i, n, r, d| format!("| Cama {i} | {n} | RUT {r} | {d} |\n"))),
        ("tabla con encabezado", header),
        ("tabulador", rows(&|i, n, r, d| format!("Cama {i}\t{n}\t{r}\t{d}\n"))),
        ("punto medio", rows(&|i, n, r, d| format!("Cama {i} · {n} · RUT {r} · Dg: {d}\n"))),
        ("unicode", rows(&|i, n, r, d| format!("Cama {i}：{n} — RUT {r} • Dg： {d}\n"))),
        ("espacio duro", rows(&|i, n, r, d| format!("Cama\u{a0}{i}:\u{a0}{},\u{a0}RUT {r}. Dg: {d}.\n", n.replace(' ', "\u{a0}")))),
        ("una línea", one),
        ("OCR", rows(&|i, n, r, d| format!("Carna {}: {}, RUT {r}. Dg: {d}.\n", if i == 1 { "l".into() } else { i.to_string() }, n.replace('m', "rn")))),
        ("habitación", rows(&|i, n, r, d| format!("Hab. {}: {n}, RUT {r}. Dg: {d}.\n", 200 + i))),
        ("paciente N", rows(&|i, n, r, d| format!("Paciente {i}: {n}, RUT {r}. Dg: {d}.\n"))),
        ("cubículo", rows(&|i, n, _, d| format!("Cubículo {i} — {n} — {d}\n"))),
        ("sin cama", rows(&|_, n, r, d| format!("{n}, RUT {r}. Dg: {d}.\n"))),
        ("sin cama ni RUT", rows(&|_, n, _, d| format!("{n} — {d}\n"))),
        // revisión de Codex 22b61a4
        ("edad antes del nombre", rows(&|i, n, _, d| format!("Cama {i}: 54 años, {n}. Dg: {d}\n"))),
        ("sexo y edad en tabla", rows(&|i, n, _, d| format!("Cama {i}: F 54 años | {n} | {d}\n"))),
        // revisión de Codex 94eaf79
        ("edad y nombre con espacio", rows(&|i, n, _, d| format!("Cama {i}: 54 años {n}. Dg: {d}\n"))),
        ("sexo, edad y nombre", rows(&|i, n, _, d| format!("Cama {i}: M 54a {n} | {d}\n"))),
        ("nombre antes de la cama", rows(&|i, n, _, d| format!("{n} | Cama {i} | {d}\n"))),
        ("lista corta", format!("Entrega de turno\n{} — {}\n{} — {}\n", names[0], dx[0], names[1], dx[1])),
    ]
}

#[test]
fn a_shift_handover_is_never_delivered_in_any_structure() {
    // Revisión de Codex b725596: detección por estructura del registro, no por separador.
    use anonimizer_core::file_guard::{inspect_sections, text_parts};
    let names = ["cristóbal tapia kamau", "renata contreras rodríguez", "agustina carmen castro pérez",
                 "francisco ñancupil rodríguez", "rosa camila gutiérrez figueroa"];
    let leaked = |t: &str| {
        let low = t.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
        names.iter().any(|n| low.contains(n) || low.contains(&n.replace('m', "rn")))
    };
    let dir = temp_dir("shift-structure");
    let copied = Arc::new(Mutex::new(vec![]));
    let api = api_in(&dir, Some(Clip(copied.clone())));
    for (variant, source) in rec_variants() {
        let result = api.process_text(&source, json!({"region": "CL"}))["result"].clone();
        let text = result["text"].as_str().unwrap().to_string();
        let doc = json!({"id": result["id"], "name": "x", "text": text, "edited": false, "meta": result});
        for fmt in ["txt", "md", "json", "docx"] {
            let target = dir.join(format!("turno.{fmt}"));
            let _ = std::fs::remove_file(&target);
            let out = api.export_document(&target, &doc, fmt, &json!({}));
            if out["ok"] == json!(true) {
                let (parts, _) = text_parts(fmt, &std::fs::read(&target).unwrap()).unwrap();
                let all: Vec<String> = parts.into_iter().map(|(_, t)| t).collect();
                assert!(!leaked(&all.join("\n")), "{variant} {fmt}");
            } else {
                assert!(["privacy_check_failed", "privacy_review_required"].contains(&out["error"].as_str().unwrap()),
                        "{variant} {fmt}: {out}");
                assert!(!target.exists(), "{variant} {fmt}");
            }
        }
        if leaked(&text) {
            // el mismo texto como capa de texto de un PDF
            let pdf = Ok((vec![("text".to_string(), text.clone())], vec![], 0));
            assert_ne!(inspect_sections("pdf", pdf, Some(&source), None, &[], &|_| 0).verdict(), "pass", "{variant} pdf");
        }
        copied.lock().unwrap().clear();
        let out = api.copy_to_clipboard_with(&text, &json!({"document": {"id": result["id"]}})); // como la interfaz
        assert!(!(out["ok"] == json!(true) && leaked(&copied.lock().unwrap().join("\n"))), "{variant} copia");
    }
    // control de falsas alarmas
    let clean = "Indicación: Amoxicilina 500 mg cada 8 horas. Nota: Escala de Barthel 85. Cama 39.\nAcompaña su esposo [X].\n\
Cama 2: libre.\nHab. 204: [PACIENTE_1], RUT [RUN_CL_1]. Dg: Neumonía adquirida en la comunidad.\n\
| 1 | [PACIENTE_2] | [RUN_CL_2] | Fractura de cadera |\nPaciente 3: Insuficiencia cardíaca descompensada, en tratamiento.\n\
Cubículo 4 — libre\nCama 5: 54 años, [PACIENTE_3]. Dg: Asma bronquial.\nCama 6: F 61 años | [PACIENTE_4] | Fractura de cadera\nCama 7: 54 años [PACIENTE_5]. Dg: Asma.\nCama 8: M 54a [PACIENTE_6] | Fractura de cadera\n[PACIENTE_7] | Cama 9 | Neumonía grave\nDolor abdominal. Cama 10: [PACIENTE_8].\nCama 11: 54 años libre\nControl - Cama 12 - Asma\nValidado por | Camila Soto\nControl de signos vitales — cada 4 horas\nDolor abdominal — Colecistitis aguda\nFiebre persistente — Neumonía grave\n";
    assert!(!anonimizer_core::guard::scan(clean, None, "text", &[]).iter().any(|f| f.rule.starts_with("record")));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_shift_handover_with_residual_names_is_never_green() {
    // Revisión de Codex b725596: con nombres en la salida el semáforo nunca queda verde.
    let names = ["cristóbal tapia kamau", "renata contreras rodríguez", "agustina carmen castro pérez",
                 "francisco ñancupil rodríguez", "rosa camila gutiérrez figueroa"];
    let leaked = |t: &str| {
        let low = t.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
        names.iter().any(|n| low.contains(n) || low.contains(&n.replace('m', "rn")))
    };
    let dir = temp_dir("shift-green");
    let api = api_in(&dir, None);
    let status = |source: &str| {
        let result = api.process_text(source, json!({"region": "CL"}))["result"].clone();
        let doc = json!({"id": result["id"], "name": "x", "text": result["text"], "edited": false, "meta": result});
        let r = api.review_documents(std::slice::from_ref(&doc), &json!({}));
        (r["reviews"][result["id"].as_str().unwrap()]["status"].clone(), result["text"].as_str().unwrap().to_string())
    };
    for (variant, source) in rec_variants() {
        let (st, text) = status(&source);
        if leaked(&text) {
            assert!(st == json!("red") || st == json!("yellow"), "{variant}: {st}");
        }
    }
    // revisión de Codex 4f6731d: con varios códigos CIE-10, rojo en los 24 órdenes y los códigos quedan
    let cells = |i: usize, n: &str, k: char| match k {
        'C' => format!("Cama {i}"),
        'N' => n.to_string(),
        'D' => "J18.9 | I10 | E11.9 | N18.3".to_string(),
        _ => "54 años".to_string(),
    };
    let rows = ["Cristóbal Tapia Kamau", "Renata Contreras Rodríguez", "Agustina Carmen Castro Pérez"];
    let mut orders: Vec<Vec<char>> = vec![];
    for a in "CNDE".chars() {
        for b in "CNDE".chars().filter(|&b| b != a) {
            for c in "CNDE".chars().filter(|&c| c != a && c != b) {
                let d = "CNDE".chars().find(|&d| d != a && d != b && d != c).unwrap();
                orders.push(vec![a, b, c, d]);
            }
        }
    }
    for order in &orders {
        let mut source = String::from("Entrega de turno\n");
        for (i, n) in rows.iter().enumerate() {
            let line: Vec<String> = order.iter().map(|&k| cells(i + 1, n, k)).collect();
            source.push_str(&format!("{}\n", line.join(" | ")));
        }
        let (st, text) = status(&source);
        let o: String = order.iter().collect();
        assert!(["J18.9", "I10", "E11.9", "N18.3"].iter().all(|c| text.contains(c)), "{o}");
        if leaked(&text) {
            assert_eq!(st, json!("red"), "{o}");
        }
    }
    // resto de un apellido junto al marcador (OCR a 200 ppp)
    let result = api.process_text("Paciente: Isabel Soto\nDiagnóstico: Neumonía", json!({"region": "CL"}))["result"].clone();
    for (text, expected) in [("[PACIENTE_1] Núñez· RUT [RUN_CL_1]\nDiagnóstico: Neumonía", "red"),
                             ("[PACIENTE_1] · RUT [RUN_CL_1]\nDiagnóstico: Neumonía", "green")] {
        let doc = json!({"id": result["id"], "name": "x", "text": text, "edited": true, "meta": result});
        let r = api.review_documents(std::slice::from_ref(&doc), &json!({}));
        assert_eq!(r["reviews"][result["id"].as_str().unwrap()]["status"], json!(expected), "{text}");
    }
    // control: sin nombres puede quedar verde
    let (st, _) = status("entrega de turno · Sala 3\nCama 1: [PACIENTE_1], RUT [RUN_CL_1]. Dg: Colecistitis aguda.\n");
    assert_eq!(st, json!("green"));
    let (st, _) = status("Entrega de turno\nCama 1 | J18.9 | I10 | E11.9 | N18.3 | 54 años | [PACIENTE_1]\n");
    assert_eq!(st, json!("green"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_shift_handover_is_blocked_in_any_column_order() {
    // Revisión de Codex 4b70ee3: 24 permutaciones de cama, nombre, diagnóstico y edad con « | ».
    use anonimizer_core::file_guard::text_parts;
    let names = ["cristóbal tapia kamau", "renata contreras rodríguez", "agustina carmen castro pérez",
                 "francisco ñancupil rodríguez", "rosa camila gutiérrez figueroa"];
    let dx = ["Colecistitis aguda litiásica", "Insuficiencia cardíaca", "Fractura de radio distal",
              "Infección urinaria baja", "Neumonía adquirida en la comunidad"];
    let leaked = |t: &str| {
        let low = t.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
        names.iter().any(|n| low.contains(n))
    };
    let mut orders: Vec<Vec<char>> = vec![];
    let base = ['C', 'N', 'D', 'E'];
    for a in 0..4 { for b in 0..4 { for c in 0..4 { for d in 0..4 {
        let idx = [a, b, c, d];
        if (0..4).all(|k| idx.contains(&k)) { orders.push(idx.iter().map(|&k| base[k]).collect()); }
    }}}}
    assert_eq!(orders.len(), 24);
    let dir = temp_dir("shift-orders");
    let copied = Arc::new(Mutex::new(vec![]));
    let api = api_in(&dir, Some(Clip(copied.clone())));
    // revisión de Codex 2b7dac9: también con el diagnóstico codificado (CIE-10) u otros campos
    for code in [None, Some("J18.9"), Some("E11"), Some("(K81.0)"), Some("Barthel 85"), Some("J18.9 | I10 | E11.9 | N18.3")] {
    for order in orders.clone() {
        let mut source = String::from("entrega de turno · Sala 3\n");
        for i in 0..5 {
            let cells: Vec<String> = order.iter().map(|k| match k {
                'C' => format!("Cama {}", i + 1),
                'N' => names[i].to_string(),
                'D' => code.unwrap_or(dx[i]).to_string(),
                _ => "54 años".to_string(),
            }).collect();
            source.push_str(&format!("{}\n", cells.join(" | ")));
        }
        let o: String = order.iter().collect();
        let result = api.process_text(&source, json!({"region": "CL"}))["result"].clone();
        let text = result["text"].as_str().unwrap().to_string();
        let doc = json!({"id": result["id"], "name": "x", "text": text, "edited": false, "meta": result});
        for fmt in ["txt", "md", "json", "docx"] {
            let target = dir.join(format!("turno.{fmt}"));
            let _ = std::fs::remove_file(&target);
            if api.export_document(&target, &doc, fmt, &json!({}))["ok"] == json!(true) {
                let (parts, _) = text_parts(fmt, &std::fs::read(&target).unwrap()).unwrap();
                let all: Vec<String> = parts.into_iter().map(|(_, t)| t).collect();
                assert!(!leaked(&all.join("\n")), "{o} {code:?} {fmt}");
            }
        }
        copied.lock().unwrap().clear();
        let out = api.copy_to_clipboard_with(&text, &json!({"document": {"id": result["id"]}}));
        assert!(!(out["ok"] == json!(true) && leaked(&text)), "{o} {code:?} copia");
    }
    }
    let clean = "Cama 3: Neumonía adquirida, en tratamiento.\nCama 4 | Fractura de cadera | control radiográfico\n\
Cama 5 | Asma | paciente estable\nCama 6 | Colecistitis aguda | [PACIENTE_1] | 54 años\nCama 7: Infección urinaria, sin cambios\n\
Cama 8 | Neumonía grave | Insuficiencia cardíaca | hemodinamia estable\nCama 9 | Asma | control en policlínico\n\
Médico tratante: Dr. Andrés Valenzuela Ortiz RUT: 9.876.543-2\nEnfermera: Sra. Rosa Pérez | Turno noche\n\
Cama 10 | J18.9 | control radiográfico\nCama 11 | I50.0 | 54 años | [PACIENTE_9]\nCama 12 | K81.0 | Barthel 85 | sin cambios\n\
Cama 13: [PACIENTE_10], RUT [RUN_CL_10]. Dg: J18.9. Plan: control mañana.\nCama 14 | J18.9 | Dr. Andrés Valenzuela\n\
Cama 15 | J18.9 | I10 | E11.9 | N18.3 | 54 años | [PACIENTE_11]\nCama 16 | J18.9 | I10 | E11.9 | N18.3 | Barthel 40 | sin cambios\n";
    assert!(!anonimizer_core::guard::scan(clean, None, "text", &[]).iter().any(|f| f.rule.starts_with("record")));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_rest_of_a_name_between_a_marker_and_an_identifier_blocks() {
    use anonimizer_core::guard::{scan, verdict};
    for t in ["[PACIENTE_1] Núñez· RUT [RUN_CL_1]", "[PACIENTE_1] Espinoza · RUT 19.551.539-5", "[PATIENT_1] Smith | DNI [ID_1]"] {
        let f = scan(t, None, "text", &[]);
        assert!(f.iter().any(|f| f.rule == "marker_residue") && verdict(&f) == "block", "{t}");
    }
    for t in ["[PACIENTE_1] · RUT [RUN_CL_1]", "[PACIENTE_1] Paciente RUT [RUN_CL_1]", "[PROFESIONAL_1] Cirugía RUT [RUN_CL_2]", "[PACIENTE_1] Rutina de control"] {
        assert!(!scan(t, None, "text", &[]).iter().any(|f| f.rule == "marker_residue"), "{t}");
    }
}

#[test]
fn claude_review_f4e6f21_labels_filenames_headings_and_short_surnames() {
    use anonimizer_core::guard::{scan, scan_filename, verdict};
    // valores en negrita de Markdown, campo siguiente en la línea y dirección partida tras «AV.»
    for (text, value) in [
        ("- **Domicilio:** Los Olmos 1623, La Florida\n", "Los Olmos 1623, La Florida"),
        ("**Domicilio**: Los Olmos 1623\n", "Los Olmos 1623"),
        ("- **Nombre:** Juan Pérez Soto\n", "Juan Pérez Soto"),
        ("Domicilio: Los Aromos 1234 Comuna: Ñuñoa\n", "Los Aromos 1234"),
        ("Nombre: Juan Pérez Fecha de nacimiento: 12/03/1970\n", "Juan Pérez"),
        ("- **DOMICILIO:** AV.\n\n## PEDRO DE VALDIVIA 2552, BLOCK 1, PUENTE ALTO\n", "PEDRO DE VALDIVIA 2552, BLOCK 1, PUENTE ALTO"),
    ] {
        let f = scan(text, None, "text", &[]);
        let chars: Vec<char> = text.chars().collect();
        let found: Vec<String> = f
            .iter()
            .filter(|f| f.rule.starts_with("label:"))
            .map(|f| chars[f.start..f.end].iter().collect())
            .collect();
        assert!(found.iter().any(|v| v == value) && verdict(&f) == "block", "{text}: {found:?}");
    }
    // controles: sin datos o títulos clínicos
    for text in [
        "- **Diagnóstico:** Neumonía\n", "- **Domicilio:** [DIRECCION_1]\n", "- **Domicilio:** AV.\n\n## [DIRECCION_1]\n",
        "- **Paciente:** [PACIENTE_1]\n- **Edad:** 54 años\n", "## Signos Vitales\n", "Plan Terapéutico: reposo\n",
        "Domicilio: Av.\n\n## INDICACIONES\n",
    ] {
        assert!(scan(text, None, "text", &[]).is_empty(), "{text}");
    }
    // nombres de archivo: fechas y palabras clínicas no bloquean; nombres y números sí
    for (name, blocked) in [
        ("resumen_2027-01-15.txt", false), ("epicrisis_15-01-2027.docx", false), ("notas_turno_noche.md", false),
        ("lab_results.pdf", false), ("rosa_tapia_2027-01-15.txt", true), ("informe_12345678.txt", true),
        ("juan_perez_epicrisis.pdf", true),
    ] {
        assert_eq!(verdict(&scan_filename(name)) == "block", blocked, "{name}");
    }
    // apellidos cortos del original
    let source = "Paciente: Ana Paz Gil\nDiagnóstico: Neumonía\n";
    assert!(scan("Control con Gil mañana.", Some(source), "text", &[]).iter().any(|f| f.rule == "source_name"));
    assert!(!scan("Control con [PACIENTE_1] mañana.", Some(source), "text", &[]).iter().any(|f| f.rule == "source_name"));
}

#[test]
fn an_address_continuation_blocks_or_is_reviewed_but_clinical_lines_pass() {
    // revisión de Codex 9291a09 (como Python)
    use anonimizer_core::guard::{scan, verdict};
    for (text, expected) in [
        ("- **DOMICILIO:** AV.\n\n## BRASIL 1234\n\n- **Diagnóstico:** HTA\n", "block"),
        ("- **DOMICILIO:** [DIRECCION_1]\n\n## DE VALDIVIA 2552, BLOCK 1, PUENTE ALTO\n", "block"),
        ("- **DOMICILIO:** AV.\n\n## PEDRO DE VALDIVIA\n", "review"),
        ("- **DOMICILIO:** AV.\n- **Diagnóstico:** Neumonía\n", "pass"),
        ("- **DOMICILIO:** AV.\n\nGlucosa 92 mg/dL\n", "pass"),
        ("- **DOMICILIO:** AV.\n\nPA 120/80 mmHg\n", "pass"),
        ("- **DOMICILIO:** AV.\n\nAtorvastatina 20 mg en la noche\n", "pass"),
        ("- **Domicilio:** [DIRECCION_1]\n\n## INDICACIONES\n", "pass"),
    ] {
        assert_eq!(verdict(&scan(text, None, "text", &[])), expected, "{text}");
    }
}

#[test]
fn a_leak_split_across_lines_is_stopped_in_every_format() {
    // fuzz-03840, -04720 y -06260: el DOCX releído debe dar el mismo veredicto que el TXT (como Python)
    use anonimizer_core::export::export_bytes;
    use anonimizer_core::file_guard::text_parts;
    use anonimizer_core::guard::{scan, verdict};
    let check = |fmt: &str, text: &str| {
        let (sections, _) = text_parts(fmt, &export_bytes(fmt, text, &json!({}))).unwrap();
        let findings: Vec<_> = sections.iter().flat_map(|(w, t)| scan(t, None, w, &[])).collect();
        verdict(&findings)
    };
    for text in [
        "- **Dirección:** [DIRECCION_1]\n- **Fono:** (2)\n\n2108 9629\n\n- **Correo:** [EMAIL_1]\n",
        "- **Direccion:** Av.\n\n## [DIRECCION_1]\n\n- **Telefono:** 9\n\n9749 2684\n\n- **Correo:** [EMAIL_1]\n",
        "- **DOMICILIO:** AV.\n\n## BRASIL 1234\n\n- **Diagnóstico:** HTA\n",
    ] {
        assert_eq!(check("txt", text), "block", "{text}");
        for fmt in ["md", "json", "docx"] {
            assert_eq!(check(fmt, text), "block", "{fmt}: {text}");
        }
    }
    let (sections, _) = text_parts("docx", &export_bytes("docx", "- **Fono:** (2)\n\n2108 9629\n", &json!({}))).unwrap();
    let body: String = sections.iter().filter(|(w, _)| w == "text").map(|(_, t)| t.as_str()).collect();
    assert!(body.contains("Fono: (2)\n2108 9629"), "{body:?}");
}

#[test]
fn invisible_characters_and_glued_residue_do_not_hide_a_leak() {
    // como test_invisible_characters_* y placeholder_residue de Python
    use anonimizer_core::guard::{scan, verdict};
    let zw = "\u{200b}";
    for text in [
        format!("Se adjuntan antecedentes de Ju{zw}an Pé{zw}rez Soto, RUT [RUN_CL_1]."),
        format!("- **RUT:** [ID_1]{zw}45.678-5"),
        "- **Correo:** juan\u{2060}[EMAIL_1]".to_string(),
        "- **Paciente:** Mar\u{ad}ía Gonzá\u{ad}lez".to_string(),
        "- **Paciente:** Jose\u{301} Nu\u{301}n\u{303}ez".to_string(),
        "Paciente: Rosa Muñoz, RUT: １２.３４５.６７８-５".to_string(),
        "12.345[RUN_CL_1]".to_string(),
        "[PACIENTE_1]ez".to_string(),
    ] {
        let found = scan(&text, None, "text", &[]);
        assert_eq!(verdict(&found), "block", "{text:?}");
        let n = text.chars().count();
        assert!(found.iter().all(|f| f.start <= f.end && f.end <= n), "{text:?}");
    }
    let text = format!("Paciente: Ju{zw}an Pé{zw}rez Soto");
    let f = scan(&text, None, "text", &[]).into_iter().find(|f| f.category == "NAME").unwrap();
    let shown: String = text.chars().skip(f.start).take(f.end - f.start).filter(|c| *c != '\u{200b}').collect();
    assert_eq!(shown, "Juan Pérez Soto");
    for (text, expected) in [
        ("[TELEFONO_1]-877l", "review"),
        ("12.3[RUN_CL_1]", "review"),
        ("RUT[RUN_CL_1]", "pass"),
        ("N°[N_FICHA_1]", "pass"),
        ("**[PACIENTE_1]**, [FECHA_1].", "pass"),
        ("[DIRECCION_1]-[DIRECCION_2]", "pass"),
    ] {
        assert_eq!(verdict(&scan(text, None, "text", &[])), expected, "{text}");
    }
    let clean = "- **Paciente:** [PACIENTE_1]\n- **Diagnóstico:** Neumonía\nPA 120/80 mmHg";
    for noisy in [clean.replace(' ', &format!(" {zw}")), format!("\u{feff}{clean}"), clean.replace("Neumonía", "Neumo\u{ad}nía")] {
        assert_eq!(verdict(&scan(&noisy, None, "text", &[])), "pass", "{noisy:?}");
    }
}

#[test]
fn names_with_other_latin_letters_are_stopped() {
    // como test_names_with_other_latin_letters_are_stopped de Python
    use anonimizer_core::guard::{scan, verdict};
    for text in [
        "Se adjuntan antecedentes de João Conceição, RUT [RUN_CL_1].",
        "Derivo a Marián Žáková por dolor torácico.",
        "Cama 3: Łukasz Wiśniewski, RUT [RUN_CL_1]. Dg: Neumonía.",
        "- **Paciente:** Nguyễn Văn An",
        "El Sr. Wiśniewski evoluciona bien.",
    ] {
        assert_eq!(verdict(&scan(text, None, "text", &[])), "block", "{text}");
    }
    for text in ["Reflejo de Babiński positivo a derecha.", "Síndrome de Sjögren en control."] {
        assert_eq!(verdict(&scan(text, None, "text", &[])), "pass", "{text}");
    }
}

#[test]
fn a_split_address_is_hidden_and_clinical_values_are_kept() {
    // revisión de Codex 1cbe184 (como los tests de domicilios partidos de Python)
    use anonimizer_core::guard::{scan, verdict};
    for (fragment, token) in [
        ("AV.\nBrasil 1234/5", "1234/5"),
        ("AV.\nColón 1234-B", "1234-B"),
        ("AV.\n21 de Mayo 987", "Mayo 987"),
        ("AV.\nLos Aromos 1234\nDepto 503, Providencia", "Depto 503"),
        ("Los Aromos 1234\nDepto 503, Providencia", "Depto 503"),
        ("AV.\nLos Aromos\n2345, Depto 601, Providencia", "2345"),
        ("AV.\nLos Aromos\n2345, Providencia", "2345"),
        ("AV.\nLos Aromos\n2345 Providencia", "2345"),
        ("AV.\nLos Aromos\nN° 2345, Providencia", "2345"),
        ("AV.\nLos Aromos\n2345 - Providencia", "2345"),
        ("AV.\nLos Aromos\n2345, Providencia Hb=13.2", "Providencia"),
    ] {
        let o = anonymized(&format!("DOMICILIO : {fragment}"));
        assert!(!o.to_lowercase().contains(&token.to_lowercase()), "{o:?}");
        let shown = fragment.replacen("Los Aromos 1234\n", "[DIRECCION_1]\n", 1).replacen("Los Aromos\n", "[DIRECCION_1]\n", 1);
        let text = format!("- **DOMICILIO:** {shown}");
        assert_eq!(verdict(&scan(&text, None, "text", &[])), "block", "{text:?}");
    }
    for (fragment, token) in [
        ("AV.\nLos Aromos\n2 comprimidos cada 8 horas", "2 comprimidos"),
        ("AV.\nLos Aromos\n38,5 °C axilar", "38,5 °C"),
        ("AV.\nLos Aromos\n120/80 mmHg", "120/80"),
        ("AV.\nLos Aromos\n2345, Providencia Hb=13.2", "Hb=13.2"),
        ("AV.\nDiagnóstico: Neumonía", "Neumonía"),
        ("AV.\nAtorvastatina 20 mg en la noche", "Atorvastatina 20 mg"),
        ("AV.\nPA 120/80 mmHg", "120/80"),
        ("AV.\nGlucosa 92 mg/dL", "Glucosa 92"),
    ] {
        let o = anonymized(&format!("DOMICILIO : {fragment}"));
        assert!(o.contains(token), "{o:?}");
        assert_eq!(verdict(&scan(&o, None, "text", &[])), "pass", "{o:?}");
    }
    assert_eq!(verdict(&scan("- **DOMICILIO:** AV.\n\nColón 1234", None, "text", &[])), "review");
    let o = anonymized("DOMICILIO : AV.\nLos Aromos\n2345");
    assert!(!o.contains("Aromos"), "{o:?}");
    assert_eq!(verdict(&scan(&o, None, "text", &[])), "block", "{o:?}");
}

fn anonymized(text: &str) -> String {
    use anonimizer_core::document::{Block, Document, Page};
    use anonimizer_core::detector::Options;
    use anonimizer_core::pipeline::anonymize_document;
    let page = Page { number: 1, blocks: text.lines().map(Block::line).collect(), ocr: false, ocr_failed: false };
    let doc = Document { name: "nota.txt".into(), pages: vec![page], ..Default::default() };
    anonymize_document(&doc, &Options::from_value(&json!({"region": "CL"})))["text"].as_str().unwrap().to_string()
}

#[test]
fn an_honorific_before_a_line_break_still_marks_a_person() {
    // como Python: «$» aceptaba un salto final solo en Python (paridad mut-6735)
    use anonimizer_core::guard::{scan, verdict};
    for text in ["El Sr.\nWanjiru Kamau evoluciona bien.", "El Sr. \nWanjiru Kamau evoluciona bien.", "Sr. Wanjiru Kamau evoluciona bien."] {
        assert_eq!(verdict(&scan(text, None, "text", &[])), "block", "{text:?}");
    }
}

#[test]
fn the_rest_of_the_address_line_is_hidden_or_stopped_and_clinical_values_are_kept() {
    // revisión de Codex 8bb6657 (como los tests SAME_LINE_* de Python)
    use anonimizer_core::guard::{scan, verdict};
    let parts = [
        ("    Interior=403", "403"),
        ("    Depto 503", "503"),
        ("\tCP 7500000", "7500000"),
        ("    Piso 4", "Piso 4"),
        ("  |  Depto 12", "Depto 12"),
        (" ; Block 3", "Block 3"),
        ("    Código postal=7500000", "7500000"),
        ("    Unidad=905", "905"),
        ("    Of. 1203", "1203"),
        (" - Depto 12", "Depto 12"),
        ("    Torre B", "Torre B"),
        ("    C.P. 7500000", "7500000"),
        ("    Depto 12    Providencia", "Providencia"),
    ];
    for (tail, token) in parts {
        let src = format!("Nombre: Ana Pérez\nDomicilio: Los Aromos 2345{tail}\nPA 120/80 mmHg\nDiagnóstico: HTA");
        let out = anonymized(&src);
        assert!(!out.contains(token) && out.contains("PA 120/80 mmHg"), "{out}");
        if token != "Providencia" {
            let left = format!("Domicilio: [DIRECCION_1]{tail}\nPA 120/80 mmHg");
            assert_eq!(verdict(&scan(&left, None, "text", &[])), "block", "{left}");
        }
    }
    assert_eq!(verdict(&scan("Domicilio: [DIRECCION_1]    Providencia\nPA 120/80 mmHg", None, "text", &[])), "review");
    for tail in [
        "    Hb=13.2",
        "    PA 120/80 mmHg",
        "    Glucosa 92 mg/dL",
        "    Control en 3 días",
        "    HTA",
        "    Sin Alergias",
        "    Na+=139",
        "    Metformina 850 mg",
        "    Piso pélvico",
        "    Int. Quirúrgica",
    ] {
        let out = anonymized(&format!("Nombre: Ana Pérez\nDomicilio: Los Aromos 2345{tail}\nDiagnóstico: HTA"));
        assert!(out.contains(tail.trim()), "{out}");
        assert_eq!(verdict(&scan(&format!("Domicilio: [DIRECCION_1]{tail}"), None, "text", &[])), "pass", "{tail}");
    }
}
