//! The search path for input, font and initialisation files
//! (flower/file-path.cc, lily/relocate.cc).

use std::cell::RefCell;

use crate::file_name::FileName;

/// The separator of the directories in a search path.
pub const PATHSEP: &str = if cfg!(windows) { ";" } else { ":" };

thread_local! {
  static GLOBAL_PATH: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
  static SET_UP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn is_file(name: &str) -> bool {
  std::fs::metadata(name).is_ok_and(|m| !m.is_dir())
}

pub fn is_dir(name: &str) -> bool {
  std::fs::metadata(name).is_ok_and(|m| m.is_dir())
}

/// Adds the current directory and the data directories to the search
/// path, around whatever `-I` already put there (`setup_paths`); only
/// the first call does anything.
pub fn setup(datadir: &str) {
  if SET_UP.replace(true) {
    return;
  }
  append("");
  // The last item comes first in the path.
  prepend(&format!("{datadir}/fonts/svg/"));
  prepend(&format!("{datadir}/fonts/otf/"));
  prepend(&format!("{datadir}/scm"));
  prepend(&format!("{datadir}/ps"));
  prepend(&format!("{datadir}/ly"));
  // Music fonts installed into LilyPond's own data directory, which
  // LilyPond finds without -I, come last: LilyTub's own fonts, the -I
  // directories and the current directory take precedence.
  for dir in lilypond_datadirs() {
    append(&format!("{dir}/fonts/otf/"));
    append(&format!("{dir}/fonts/svg/"));
  }
}

/// The data directories of an installed LilyPond (`share/lilypond/*`):
/// `$LILYPOND_DATADIR` if it is set, as LilyPond uses it, otherwise
/// those of the `lilypond` in `PATH`, otherwise those under the first
/// usual installation prefix that has any.  A desktop application on
/// macOS gets a `PATH` without Homebrew or MacPorts, hence the prefixes.
/// In a prefix, `current` comes first, then the versions, newest first.
#[cfg(not(target_family = "wasm"))]
pub fn lilypond_datadirs() -> Vec<String> {
  use std::path::{Path, PathBuf};

  fn version_key(name: &str) -> Vec<u64> {
    name.split('.').map(|n| n.parse().unwrap_or(0)).collect()
  }

  fn datadirs_in(prefix: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(prefix.join("share/lilypond")) else {
      return Vec::new();
    };
    let mut dirs: Vec<(String, PathBuf)> = entries
      .filter_map(|entry| {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        let path = entry.path();
        path.join("fonts/otf").is_dir().then_some((name, path))
      })
      .collect();
    dirs.sort_by(|(a, _), (b, _)| {
      (b == "current")
        .cmp(&(a == "current"))
        .then_with(|| version_key(b).cmp(&version_key(a)))
    });
    let mut seen = Vec::new();
    dirs
      .into_iter()
      .filter_map(|(_, path)| {
        let path = lilytub_scheme::canonicalize(&path).unwrap_or(path);
        if seen.contains(&path) {
          return None;
        }
        seen.push(path.clone());
        Some(path.to_string_lossy().into_owned())
      })
      .collect()
  }

  if let Some(dir) = std::env::var_os("LILYPOND_DATADIR") {
    let dir = PathBuf::from(dir);
    return if dir.join("fonts/otf").is_dir() {
      vec![dir.to_string_lossy().into_owned()]
    } else {
      Vec::new()
    };
  }

  // As LilyPond finds its data: next to the binary, through symlinks.
  let exe_names: &[&str] = if cfg!(windows) {
    &["lilypond.exe", "lilypond"]
  } else {
    &["lilypond"]
  };
  let on_path = std::env::var_os("PATH").and_then(|paths| {
    std::env::split_paths(&paths).find_map(|dir| {
      exe_names
        .iter()
        .map(|name| dir.join(name))
        .find(|exe| exe.is_file())
    })
  });
  if let Some(exe) = on_path {
    let exe = lilytub_scheme::canonicalize(&exe).unwrap_or(exe);
    if let Some(prefix) = exe.parent().and_then(Path::parent) {
      let dirs = datadirs_in(prefix);
      if !dirs.is_empty() {
        return dirs;
      }
    }
  }

  let prefixes: &[&str] = if cfg!(windows) {
    &[]
  } else {
    &["/opt/homebrew", "/usr/local", "/opt/local", "/usr"]
  };
  prefixes
    .iter()
    .map(|prefix| datadirs_in(Path::new(prefix)))
    .find(|dirs| !dirs.is_empty())
    .unwrap_or_default()
}

#[cfg(target_family = "wasm")]
pub fn lilypond_datadirs() -> Vec<String> {
  Vec::new()
}

pub fn append(dir: &str) {
  GLOBAL_PATH.with(|p| p.borrow_mut().push(dir.to_owned()));
}

pub fn prepend(dir: &str) {
  GLOBAL_PATH.with(|p| p.borrow_mut().insert(0, dir.to_owned()));
}

pub fn directories() -> Vec<String> {
  GLOBAL_PATH.with(|p| p.borrow().clone())
}

/// The search path joined with `:` (`;` on Windows), for messages.
pub fn to_string() -> String {
  directories().join(PATHSEP)
}

/// Finds a file: absolute names are checked as they are, others are
/// searched for in each directory in order.  Returns an empty string if
/// the file is not found; `-` and the empty name are returned unchanged.
pub fn find(name: &str) -> String {
  if name.is_empty() || name == "-" {
    return name.to_owned();
  }
  let file_name = FileName::new(name);
  if file_name.is_absolute {
    let file_name = file_name.to_string();
    return if is_file(&file_name) {
      file_name
    } else {
      String::new()
    };
  }
  for dir in directories() {
    // `dir` and `name` concatenated.
    let mut file_name = FileName::new(name);
    let mut dir = FileName::new(&dir);
    file_name.root = std::mem::take(&mut dir.root);
    file_name.is_absolute = std::mem::take(&mut dir.is_absolute);
    let dir = dir.to_string();
    if file_name.dir.is_empty() {
      file_name.dir = dir;
    } else if !dir.is_empty() {
      file_name.dir = format!("{dir}/{}", file_name.dir);
    }
    let candidate = file_name.to_string();
    if is_file(&candidate) {
      return candidate;
    }
  }
  String::new()
}

/// Like [`find`], trying each extension (`""` meaning none) in turn.
pub fn find_with_extensions(name: &str, extensions: &[&str]) -> String {
  if name.is_empty() || name == "-" {
    return name.to_owned();
  }
  for ext in extensions {
    let candidate = if ext.is_empty() {
      name.to_owned()
    } else {
      format!("{name}.{ext}")
    };
    let found = find(&candidate);
    if !found.is_empty() {
      return found;
    }
  }
  String::new()
}
