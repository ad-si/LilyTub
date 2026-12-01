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
        return if is_file(&file_name) { file_name } else { String::new() };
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
        let candidate = if ext.is_empty() { name.to_owned() } else { format!("{name}.{ext}") };
        let found = find(&candidate);
        if !found.is_empty() {
            return found;
        }
    }
    String::new()
}
