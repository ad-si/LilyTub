//! The window, its menu and the events of the app.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use tauri::menu::{AboutMetadata, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, RunEvent, Runtime, WindowEvent};

use crate::document::{self, DocumentState};
use crate::engine::{self, Engine};

pub fn run() {
    // The files given on the command line.
    let paths: Vec<PathBuf> =
        std::env::args_os().skip(1).filter(|arg| !arg.to_string_lossy().starts_with('-')).map(PathBuf::from).collect();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(Arc::new(Engine::new()))
        .manage(DocumentState::new(paths))
        .menu(menu)
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            match id {
                "quit" => {
                    // Asks about changes not saved, as closing the window
                    // does; the app ends with its last window.
                    for window in app.webview_windows().values() {
                        let _ = window.close();
                    }
                }
                "new" | "open" | "save" | "save-as" => {
                    let _ = app.emit("menu", id);
                }
                _ => {}
            }
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event
                && window.state::<DocumentState>().edited.load(Ordering::Relaxed)
            {
                // The page asks whether to save, then closes the window.
                api.prevent_close();
                let _ = window.emit("close-requested", ());
            }
        })
        .invoke_handler(tauri::generate_handler![
            engine::engine_info,
            engine::font,
            engine::compile,
            engine::cancel,
            document::take_opened_paths,
            document::read_document,
            document::pick_open_path,
            document::pick_save_path,
            document::pick_folder,
            document::write_file,
            document::set_document,
            document::confirm_unsaved,
            document::close_window,
            document::open_url,
        ])
        .build(tauri::generate_context!())
        .expect("cannot start LilyTub Studio");
    app.run(|app, event| match event {
        RunEvent::Exit => app.state::<Arc<Engine>>().clean_up(),
        // Files opened from the Finder.
        #[cfg(target_os = "macos")]
        RunEvent::Opened { urls } => {
            let paths = urls.into_iter().filter_map(|url| url.to_file_path().ok()).collect();
            app.state::<DocumentState>().open(app, paths);
        }
        _ => {}
    });
}

fn menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let item = |id: &str, text: &str, accelerator: &str| MenuItem::with_id(app, id, text, true, Some(accelerator));
    let about = AboutMetadata {
        name: Some("LilyTub Studio".to_owned()),
        version: Some(env!("CARGO_PKG_VERSION").to_owned()),
        website: Some("https://github.com/ad-si/LilyTub".to_owned()),
        license: Some("GPL-3.0-or-later".to_owned()),
        ..Default::default()
    };
    let quit = item("quit", "Quit LilyTub Studio", "CmdOrCtrl+Q")?;
    let file = Submenu::with_items(
        app,
        "File",
        true,
        &[
            &item("new", "New", "CmdOrCtrl+N")?,
            &item("open", "Open…", "CmdOrCtrl+O")?,
            &PredefinedMenuItem::separator(app)?,
            &item("save", "Save", "CmdOrCtrl+S")?,
            &item("save-as", "Save As…", "CmdOrCtrl+Shift+S")?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::close_window(app, None)?,
        ],
    )?;
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ],
    )?;
    let window = Submenu::with_items(
        app,
        "Window",
        true,
        &[&PredefinedMenuItem::minimize(app, None)?, &PredefinedMenuItem::fullscreen(app, None)?],
    )?;
    #[cfg(target_os = "macos")]
    {
        let app_menu = Submenu::with_items(
            app,
            "LilyTub Studio",
            true,
            &[
                &PredefinedMenuItem::about(app, None, Some(about))?,
                &PredefinedMenuItem::separator(app)?,
                &PredefinedMenuItem::services(app, None)?,
                &PredefinedMenuItem::separator(app)?,
                &PredefinedMenuItem::hide(app, None)?,
                &PredefinedMenuItem::hide_others(app, None)?,
                &PredefinedMenuItem::show_all(app, None)?,
                &PredefinedMenuItem::separator(app)?,
                &quit,
            ],
        )?;
        Menu::with_items(app, &[&app_menu, &file, &edit, &window])
    }
    #[cfg(not(target_os = "macos"))]
    {
        file.append_items(&[&PredefinedMenuItem::separator(app)?, &quit])?;
        let help = Submenu::with_items(app, "Help", true, &[&PredefinedMenuItem::about(app, None, Some(about))?])?;
        Menu::with_items(app, &[&file, &edit, &window, &help])
    }
}
