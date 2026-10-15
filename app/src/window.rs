use tauri::{AppHandle, Manager};

pub const MAIN_WINDOW: &str = "main";

pub fn show_main_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        log::error!("logName=mainWindowMissing");
        return;
    };
    let steps = [
        ("show", window.show()),
        ("unminimize", window.unminimize()),
        ("focus", window.set_focus()),
    ];
    for (step, result) in steps {
        if let Err(error) = result {
            log::warn!("logName=windowStepFailed, step={step}, error={error}");
        }
    }
}
