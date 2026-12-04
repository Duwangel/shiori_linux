use std::sync::Arc;
use crate::state::Shared;
use tauri::{AppHandle, Manager};

pub fn parse(_text: &str) -> Option<(u32, u32)> { None }
pub fn normalize(text: &str) -> String { text.to_string() }
pub fn run(_shared: Arc<Shared>) {}

fn shared(app: &AppHandle) -> Arc<Shared> {
    Arc::clone(&app.state::<Arc<Shared>>())
}

pub fn run_action(app: &tauri::AppHandle, name: &str) {
    let shared: Arc<Shared> = shared(app);
    match name {
        "walkthrough" => crate::ui_windows::toggle_walkthrough(&shared),
        "replay" => {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || crate::clip::save_replay(&shared));
        }
        "clip" => {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || crate::clip::toggle(&shared));
        }
        "mascot" => {
            let key = shared.config.lock().unwrap().str("mascot_click_hotkey");
            crate::mascot::toggle_view_only(&shared.app, &key);
        }
        "screenshot" => {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || crate::screenshots::take(&shared));
        }
        other => eprintln!("unknown action: {other}"),
    }
}