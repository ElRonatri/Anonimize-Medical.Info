//! Comandos de la aplicación (port de `backend/api.py` y `backend/appdata.py`), sin interfaz:
//! la ventana Tauri (`rust/app`) sólo los expone a la interfaz React.

pub mod api;
pub mod prefs;
pub mod selftest;
pub mod worker;

pub use api::{Api, Window};
pub use prefs::PrefStore;
