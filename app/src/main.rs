//! PhoneBridge: make and take your phone's calls from your Mac.
//!
//! The Mac connects to the phone as a Bluetooth hands-free unit (like a car
//! kit). Calls still go through the phone's SIM; the Mac dials, answers,
//! declines and hangs up, and shows caller ID, signal and battery. Call audio
//! travels separately over adb (cable, Wi-Fi, hotspot or Tailscale), because
//! macOS won't carry it over Bluetooth for this role.

mod audio;
mod calls;
mod commands;
mod main_thread;
mod service;
mod state;
mod store;
mod tray;
mod window;

use std::time::Duration;

use objc2::MainThreadMarker;
use tauri::{Manager, RunEvent, WindowEvent};

const START_FALLBACK: Duration = Duration::from_secs(5);

fn main() {
    let built = tauri::Builder::default()
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(log::LevelFilter::Info)
                .build(),
        )
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::get_history,
            commands::clear_history,
            commands::get_log,
            commands::refresh_phones,
            commands::select_phone,
            commands::set_auto_connect,
            commands::connect,
            commands::disconnect,
            commands::dial,
            commands::redial,
            commands::answer,
            commands::decline,
            commands::hang_up,
            commands::send_dtmf,
            commands::swap_calls,
            commands::end_and_accept_waiting,
            commands::decline_waiting,
            commands::test_mac_audio,
            commands::report_ui_error,
            commands::window_ready,
            commands::get_audio_options,
            commands::save_audio_settings,
            commands::start_call_audio,
            commands::stop_call_audio,
            commands::set_up_wireless,
            commands::check_phone,
            commands::restart_adb,
        ])
        .setup(|app| {
            let mtm = MainThreadMarker::new().ok_or("PhoneBridge has to start on the main thread")?;
            let store = store::Store::new(app.path().app_data_dir()?);
            let service = service::PhoneService::new(app.handle().clone(), mtm, store);
            main_thread::install(service);
            // Normally the window starts the service; this covers a window that never loads.
            main_thread::after(START_FALLBACK, service::PhoneService::start);
            tray::create(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps the app in the menu bar so calls still come through.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                if let Err(error) = window.hide() {
                    log::warn!("logName=windowHideFailed, error={error}");
                }
            }
        })
        .build(tauri::generate_context!());

    let app = match built {
        Ok(app) => app,
        Err(error) => {
            eprintln!("PhoneBridge couldn't start: {error}");
            std::process::exit(1);
        }
    };

    app.run(|app, event| match event {
        RunEvent::Reopen { .. } => window::show_main_window(app),
        // Dropping the service closes the Bluetooth link cleanly.
        RunEvent::Exit => drop(main_thread::take()),
        _ => {}
    });
}
