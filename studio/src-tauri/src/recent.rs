//! The File menu's Open Recent submenu: the scores last opened or saved,
//! kept between starts.  On macOS, they are also given to the system,
//! which shows them in the Dock's menu of the app and in Recent Items.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tauri::menu::{MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

use crate::document::DocumentState;

/// The ids of the File menu and of its Open Recent submenu.
pub const FILE_MENU_ID: &str = "file";
pub const MENU_ID: &str = "open-recent";
/// The id of the Clear Menu item; those of the files are their paths
/// after `ITEM_PREFIX`.
const CLEAR_ID: &str = "recent-clear";
const ITEM_PREFIX: &str = "recent:";
const MAX_FILES: usize = 10;

pub struct RecentFiles {
  /// The JSON file the list is kept in, if the app's data folder is known.
  store: Option<PathBuf>,
  /// The files, the last opened first.
  paths: Mutex<Vec<PathBuf>>,
}

impl RecentFiles {
  pub fn load<R: Runtime>(app: &AppHandle<R>) -> Self {
    let store = app
      .path()
      .app_data_dir()
      .ok()
      .map(|directory| directory.join("recent-files.json"));
    let paths = store
      .as_ref()
      .and_then(|store| std::fs::read(store).ok())
      .and_then(|bytes| serde_json::from_slice(&bytes).ok())
      .unwrap_or_default();
    RecentFiles {
      store,
      paths: Mutex::new(paths),
    }
  }

  /// Changes the list with `change` and keeps the result, then shows it
  /// in the menu.
  fn change<R: Runtime>(
    &self,
    app: &AppHandle<R>,
    change: impl FnOnce(&mut Vec<PathBuf>),
  ) -> Result<(), String> {
    let paths = {
      let mut paths = self.paths.lock().unwrap();
      change(&mut paths);
      paths.clone()
    };
    show_in_menu(app, &paths).map_err(|error| error.to_string())?;
    let Some(store) = &self.store else {
      return Ok(());
    };
    let json = serde_json::to_vec(&paths).map_err(|error| error.to_string())?;
    if let Some(directory) = store.parent() {
      std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    }
    std::fs::write(store, json).map_err(|error| error.to_string())
  }
}

/// Fills the Open Recent submenu once the app has started.
pub fn init<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
  let recent = RecentFiles::load(app);
  let paths = recent.paths.lock().unwrap().clone();
  app.manage(recent);
  show_in_menu(app, &paths)
}

/// Puts the file at `path`, just opened or saved, first in the list.
#[tauri::command]
pub fn add_recent_file<R: Runtime>(
  app: AppHandle<R>,
  state: tauri::State<'_, RecentFiles>,
  path: PathBuf,
) -> Result<(), String> {
  // The menu's ids and the JSON file hold paths as text.
  if path.to_str().is_none() {
    return Ok(());
  }
  #[cfg(target_os = "macos")]
  dock::note(&app, path.clone());
  state.change(&app, |paths| {
    paths.retain(|recent| *recent != path);
    paths.insert(0, path);
    paths.truncate(MAX_FILES);
  })
}

/// Handles a click on an item of the submenu; returns whether `id` is
/// one of its items.
pub fn on_menu_event<R: Runtime>(app: &AppHandle<R>, id: &str) -> bool {
  let state = app.state::<RecentFiles>();
  if id == CLEAR_ID {
    #[cfg(target_os = "macos")]
    dock::clear(app);
    let _ = state.change(app, Vec::clear);
    return true;
  }
  let Some(path) = id.strip_prefix(ITEM_PREFIX).map(PathBuf::from) else {
    return false;
  };
  if path.is_file() {
    app.state::<DocumentState>().open(app, vec![path]);
  } else {
    let _ = state.change(app, |paths| paths.retain(|recent| *recent != path));
    app
      .dialog()
      .message(format!("{} has been moved or deleted.", path.display()))
      .title(format!("“{}” cannot be found", name_of(&path)))
      .kind(MessageDialogKind::Warning)
      .show(|_| {});
  }
  true
}

/// Replaces the items of the Open Recent submenu with `paths`.
fn show_in_menu<R: Runtime>(
  app: &AppHandle<R>,
  paths: &[PathBuf],
) -> tauri::Result<()> {
  let Some(submenu) = submenu(app) else {
    return Ok(());
  };
  while submenu.remove_at(0)?.is_some() {}
  for (path, label) in paths.iter().zip(labels(paths)) {
    let Some(text) = path.to_str() else { continue };
    let id = format!("{ITEM_PREFIX}{text}");
    // "&" marks the access key in menus; "&&" is a plain "&".
    let label = label.replace('&', "&&");
    submenu.append(&MenuItem::with_id(app, id, label, true, None::<&str>)?)?;
  }
  if !paths.is_empty() {
    submenu.append(&PredefinedMenuItem::separator(app)?)?;
  }
  submenu.append(&MenuItem::with_id(
    app,
    CLEAR_ID,
    "Clear Menu",
    !paths.is_empty(),
    None::<&str>,
  )?)
}

fn submenu<R: Runtime>(app: &AppHandle<R>) -> Option<Submenu<R>> {
  let file = app.menu()?.get(FILE_MENU_ID)?.as_submenu()?.clone();
  file.get(MENU_ID)?.as_submenu().cloned()
}

fn name_of(path: &Path) -> String {
  path.file_name().map_or_else(
    || path.display().to_string(),
    |name| name.to_string_lossy().into_owned(),
  )
}

/// The file's name after its folder's: "Scores/Song.ly".
fn short_path(path: &Path) -> PathBuf {
  match (path.parent().and_then(Path::file_name), path.file_name()) {
    (Some(folder), Some(name)) => Path::new(folder).join(name),
    _ => path.to_path_buf(),
  }
}

/// The menu's labels for `paths`: the files' names after their folders',
/// or their whole paths where those are the same.
fn labels(paths: &[PathBuf]) -> Vec<String> {
  paths
    .iter()
    .map(|path| {
      let short = short_path(path);
      let same = paths.iter().filter(|other| short_path(other) == short);
      if same.count() == 1 {
        short
      } else {
        path.clone()
      }
      .display()
      .to_string()
    })
    .collect()
}

/// The system's list of recent documents, which the Dock shows.
#[cfg(target_os = "macos")]
mod dock {
  use std::path::PathBuf;

  use objc2::MainThreadMarker;
  use objc2_app_kit::NSDocumentController;
  use objc2_foundation::{NSString, NSURL};
  use tauri::{AppHandle, Runtime};

  fn on_main_thread<R: Runtime>(
    app: &AppHandle<R>,
    task: impl FnOnce(&NSDocumentController) + Send + 'static,
  ) {
    let _ = app.run_on_main_thread(move || {
      if let Some(mtm) = MainThreadMarker::new() {
        task(&NSDocumentController::sharedDocumentController(mtm));
      }
    });
  }

  pub fn note<R: Runtime>(app: &AppHandle<R>, path: PathBuf) {
    on_main_thread(app, move |controller| {
      let Some(text) = path.to_str() else { return };
      let url = NSURL::fileURLWithPath(&NSString::from_str(text));
      controller.noteNewRecentDocumentURL(&url);
    });
  }

  pub fn clear<R: Runtime>(app: &AppHandle<R>) {
    on_main_thread(app, |controller| unsafe {
      controller.clearRecentDocuments(None);
    });
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn labels_of(paths: &[&str]) -> Vec<String> {
    labels(&paths.iter().map(PathBuf::from).collect::<Vec<_>>())
  }

  #[test]
  fn shows_the_files_names_after_their_folders() {
    assert_eq!(
      labels_of(&["/a/x/Song.ly", "/b/y/Song.ly", "/Etude.ly"]),
      ["x/Song.ly", "y/Song.ly", "/Etude.ly"]
    );
  }

  #[test]
  fn shows_the_whole_paths_where_those_are_the_same() {
    assert_eq!(
      labels_of(&["/a/x/Song.ly", "/b/x/Song.ly", "/c/x/Etude.ly"]),
      ["/a/x/Song.ly", "/b/x/Song.ly", "x/Etude.ly"]
    );
  }
}
