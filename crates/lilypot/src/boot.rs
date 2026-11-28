//! Start-up: locating the data directory and loading the Scheme runtime.

use std::path::{Path, PathBuf};

use lilypot_scheme::{R, Value, defvar, eval, module};

/// Finds the directory holding `scm/`, `ly/`, `fonts/` and `ps/`.
///
/// Order: `$LILYPOT_DATADIR`, `../share/lilypot` relative to the
/// executable (after resolving symlinks), then the source tree this
/// binary was built from.
pub fn data_dir() -> Option<PathBuf> {
    let is_data_dir = |dir: &Path| dir.join("scm/lily/lily.scm").is_file();
    if let Some(dir) = std::env::var_os("LILYPOT_DATADIR").map(PathBuf::from) {
        return if is_data_dir(&dir) { Some(dir) } else { None };
    }
    // Resolving symlinks makes a link to the binary (as package managers
    // put in their `bin`) find the data of the installation it points to.
    if let Ok(exe) = std::env::current_exe().and_then(|exe| exe.canonicalize())
        && let Some(prefix) = exe.parent().and_then(Path::parent)
    {
        let dir = prefix.join("share/lilypot");
        if is_data_dir(&dir) {
            return Some(dir);
        }
    }
    let dev = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../share/lilypot");
    if is_data_dir(&dev) { dev.canonicalize().ok() } else { None }
}

/// Sets up the engine (search paths and the `ly:` procedures) without
/// loading any Scheme code.  Must run on the interpreter thread.
pub fn init_engine(data_dir: &Path) -> R<()> {
    let datadir = data_dir.to_string_lossy().into_owned();
    crate::program_option::set_datadir(&datadir);
    crate::file_path::setup(&datadir);
    crate::ly::init();
    defvar("%lilypot-datadir", Value::str(&datadir));
    eval::set_load_path(&[data_dir.join("scm").to_string_lossy().into_owned()]);
    Ok(())
}

/// Initialises the engine and loads `lily.scm`, which in turn loads the
/// rest of the Scheme runtime.  Must run on the interpreter thread.
pub fn init(data_dir: &Path) -> R<()> {
    init_engine(data_dir)?;
    // Upstream creates the (lily) module from C++ and loads lily.scm into it.
    let lily = crate::scm::lily_module();
    let saved = module::set_current_module(lily);
    let result = match eval::search_load_path("lily/lily") {
        Some(path) => eval::load_file(&path).map(|_| ()),
        None => lilypot_scheme::error::misc("lilypot", "cannot find lily/lily.scm in ~S", &[Value::str(&data_dir.to_string_lossy())]),
    };
    module::set_current_module(saved);
    result
}
