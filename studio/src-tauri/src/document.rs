//! The score's file: opening and saving with the system's dialogs, the
//! window's title, and asking before changes are lost.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use tauri::{AppHandle, Runtime, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult};
use tauri_plugin_opener::OpenerExt;

const LILYPOND_EXTENSIONS: [&str; 3] = ["ly", "ily", "lyi"];

#[derive(Default)]
pub struct DocumentState {
    /// Whether the score has changes not saved, as the page last said.
    pub edited: AtomicBool,
    /// The files to open that the page has not taken yet (see
    /// `take_opened_paths`), or None once it has taken them, after which
    /// they are sent to it as `open-paths` events.
    pending: Mutex<Option<Vec<PathBuf>>>,
}

impl DocumentState {
    pub fn new(paths: Vec<PathBuf>) -> Self {
        DocumentState { edited: AtomicBool::new(false), pending: Mutex::new(Some(paths)) }
    }

    /// Opens the files at `paths` (given by the system while the app
    /// runs) once the page is ready for them.  Only macOS sends files to a
    /// running app; elsewhere, opening a file starts another one.
    #[cfg(target_os = "macos")]
    pub fn open<R: Runtime>(&self, app: &AppHandle<R>, paths: Vec<PathBuf>) {
        use tauri::{Emitter, Manager};
        let mut pending = self.pending.lock().unwrap();
        match pending.as_mut() {
            Some(waiting) => waiting.extend(paths),
            None => {
                let _ = app.emit("open-paths", paths);
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.set_focus();
                }
            }
        }
    }
}

/// A file the score is kept in.
#[derive(Serialize)]
pub struct Place {
    path: PathBuf,
    name: String,
    directory: PathBuf,
}

impl Place {
    fn new(path: PathBuf) -> Result<Self, String> {
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned());
        let directory = path.parent().map(Path::to_path_buf);
        match (name, directory) {
            (Some(name), Some(directory)) => Ok(Place { path, name, directory }),
            _ => Err(format!("not a file: {}", path.display())),
        }
    }
}

#[derive(Serialize)]
pub struct Document {
    #[serde(flatten)]
    place: Place,
    text: String,
}

/// The files given on the command line or opened from the file manager
/// before the page was ready.
#[tauri::command]
pub fn take_opened_paths(state: tauri::State<'_, DocumentState>) -> Vec<PathBuf> {
    state.pending.lock().unwrap().take().unwrap_or_default()
}

#[tauri::command]
pub async fn read_document(path: PathBuf) -> Result<Document, String> {
    // A relative path (from the command line) is the working directory's.
    let path = std::path::absolute(&path).unwrap_or(path);
    let bytes = std::fs::read(&path).map_err(|error| error.to_string())?;
    let text = String::from_utf8(bytes).map_err(|_| "not UTF-8 text".to_owned())?;
    // As the editor has it: LilyPond skips a byte order mark too.
    let text = text.strip_prefix('\u{feff}').map(str::to_owned).unwrap_or(text);
    Ok(Document { place: Place::new(path)?, text })
}

#[tauri::command]
pub async fn pick_open_path<R: Runtime>(app: AppHandle<R>, directory: Option<PathBuf>) -> Option<PathBuf> {
    let mut dialog =
        app.dialog().file().set_title("Open a Score").add_filter("LilyPond", &LILYPOND_EXTENSIONS).add_filter("All files", &["*"]);
    if let Some(directory) = directory {
        dialog = dialog.set_directory(directory);
    }
    dialog.blocking_pick_file()?.into_path().ok()
}

/// Asks for a folder to search for `\include`d files and music fonts.
#[tauri::command]
pub async fn pick_folder<R: Runtime>(app: AppHandle<R>) -> Option<PathBuf> {
    app.dialog().file().set_title("Add an Include Folder").blocking_pick_folder()?.into_path().ok()
}

/// Asks where to save a file named `name` by default, in `directory` if
/// given.
#[tauri::command]
pub async fn pick_save_path<R: Runtime>(app: AppHandle<R>, name: String, directory: Option<PathBuf>) -> Result<Option<Place>, String> {
    let mut dialog = app.dialog().file().set_file_name(&name);
    if let Some(extension) = Path::new(&name).extension().and_then(|e| e.to_str()) {
        let extensions: &[&str] = if LILYPOND_EXTENSIONS.contains(&extension) { &LILYPOND_EXTENSIONS } else { &[extension] };
        let label = match extension {
            "ly" => "LilyPond".to_owned(),
            "midi" | "mid" => "MIDI".to_owned(),
            other => other.to_uppercase(),
        };
        dialog = dialog.add_filter(label, extensions);
    }
    if let Some(directory) = directory {
        dialog = dialog.set_directory(directory);
    }
    match dialog.blocking_save_file() {
        Some(path) => Place::new(path.into_path().map_err(|error| error.to_string())?).map(Some),
        None => Ok(None),
    }
}

/// Writes the request's body to the file named by its `name` header in
/// the directory of its `directory` header (both percent-encoded).
#[tauri::command]
pub async fn write_file(request: tauri::ipc::Request<'_>) -> Result<(), String> {
    let header = |key: &str| -> Result<String, String> {
        let value = request.headers().get(key).ok_or_else(|| format!("no {key} given"))?;
        percent_decode(value.to_str().map_err(|error| error.to_string())?)
    };
    let directory = PathBuf::from(header("directory")?);
    let name = header("name")?;
    if name.is_empty() || name.contains(['/', '\\']) || name == "." || name == ".." || !directory.is_absolute() {
        return Err(format!("cannot write {name} in {}", directory.display()));
    }
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("no file contents given".to_owned());
    };
    std::fs::write(directory.join(&name), bytes).map_err(|error| error.to_string())
}

/// Decodes `encodeURIComponent`'s encoding.
fn percent_decode(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3).ok_or("bad percent-encoding")?;
            out.push(u8::from_str_radix(hex, 16).map_err(|_| "bad percent-encoding")?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "bad percent-encoding".to_owned())
}

/// Shows `title` in the window's title bar and keeps whether the score
/// has changes not saved, for when the window is closed.
#[tauri::command]
pub fn set_document<R: Runtime>(
    window: WebviewWindow<R>,
    state: tauri::State<'_, DocumentState>,
    title: String,
    edited: bool,
) -> Result<(), String> {
    state.edited.store(edited, Ordering::Relaxed);
    window.set_title(&title).map_err(|error| error.to_string())
}

/// Asks whether to save the changes to the score `name` before they would
/// be lost: "save", "discard" or "cancel".
#[tauri::command]
pub async fn confirm_unsaved<R: Runtime>(app: AppHandle<R>, name: String) -> &'static str {
    let answer = app
        .dialog()
        .message("Your changes will be lost if you don't save them.")
        .title(format!("Save the changes to “{name}”?"))
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::YesNoCancelCustom("Save".to_owned(), "Don't Save".to_owned(), "Cancel".to_owned()))
        .blocking_show_with_result();
    match answer {
        MessageDialogResult::Yes => "save",
        MessageDialogResult::No => "discard",
        MessageDialogResult::Custom(label) if label == "Save" => "save",
        MessageDialogResult::Custom(label) if label == "Don't Save" => "discard",
        _ => "cancel",
    }
}

/// Closes the window after the page has dealt with the changes.
#[tauri::command]
pub fn close_window<R: Runtime>(window: WebviewWindow<R>) -> Result<(), String> {
    window.destroy().map_err(|error| error.to_string())
}

/// Opens a web page or an email address with the system's handler.
#[tauri::command]
pub fn open_url<R: Runtime>(app: AppHandle<R>, url: String) -> Result<(), String> {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("https:") || lower.starts_with("http:") || lower.starts_with("mailto:")) {
        return Err(format!("not a web address: {url}"));
    }
    app.opener().open_url(url, None::<&str>).map_err(|error| error.to_string())
}
