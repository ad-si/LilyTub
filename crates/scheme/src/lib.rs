//! A Guile-compatible Scheme interpreter.
//!
//! LilyTub uses Scheme the way GNU LilyPond uses Guile: as the language of
//! its initialisation files and of user extensions inside scores.  This
//! crate implements the subset of Guile 3 that LilyPond relies on.
//!
//! The interpreter is single-threaded and keeps its state in thread-local
//! storage; call [`init`] (or use [`run`]) on the thread that will use it.

pub mod bytevector;
pub mod compile;
pub mod derived;
pub mod error;
pub mod eval;
pub mod format;
pub mod goops;
pub mod hashtable;
pub mod heap;
pub mod matcher;
pub mod module;
mod module_data;
pub mod number;
pub mod port;
pub mod prims;
pub mod printer;
pub mod reader;
pub mod syntax;
pub mod value;

use std::cell::Cell;

pub use error::{R, Thrown};
pub use eval::{apply, call0, call1, call2, call3, eval_str, eval_toplevel, load_file};
pub use module::{defprim, defvar};
pub use printer::{display_string, write_string};
pub use value::{Object, PrimFn, V, Value, equal, eqv, gensym, intern, keyword, keyword_str};

/// Defines a primitive in the core module:
/// `prim!(name, required, optional, rest?, |args| ...)`.
#[macro_export]
macro_rules! prim {
    ($name:expr, $req:expr, $opt:expr, $rest:expr, $f:expr) => {{
        let f: $crate::PrimFn = $f;
        $crate::module::defprim($name, $req, $opt, $rest, f)
    }};
}

thread_local! {
    static INITIALIZED: Cell<bool> = const { Cell::new(false) };
}

/// Sets up the interpreter on the current thread; idempotent.
pub fn init() {
    if INITIALIZED.with(|i| i.replace(true)) {
        return;
    }
    module::core_module();
    eval::init();
    compile::init();
    syntax::init();
    prims::init();
    module::init();
    hashtable::init();
    port::init();
    reader::init();
    format::init();
    bytevector::init();
    derived::init();
    matcher::init();
    goops::init();
    prims::init_scheme_prelude();
    module::relocate_library_bindings();
}

/// The `errno` of a failed system call.  On Windows the error is a Win32
/// error code, which the C library (and so Guile) reports as the `errno`
/// its `_dosmaperr` maps it to.
pub fn errno(err: &std::io::Error) -> i32 {
    let Some(code) = err.raw_os_error() else { return 0 };
    if !cfg!(windows) {
        return code;
    }
    // The values of the Microsoft C library's <errno.h>.
    const ENOENT: i32 = 2;
    const E2BIG: i32 = 7;
    const ENOEXEC: i32 = 8;
    const EBADF: i32 = 9;
    const ECHILD: i32 = 10;
    const EAGAIN: i32 = 11;
    const ENOMEM: i32 = 12;
    const EACCES: i32 = 13;
    const EEXIST: i32 = 17;
    const EXDEV: i32 = 18;
    const EINVAL: i32 = 22;
    const EMFILE: i32 = 24;
    const ENOSPC: i32 = 28;
    const EPIPE: i32 = 32;
    const ENOTEMPTY: i32 = 41;
    match code {
        2 | 3 | 15 | 18 | 53 | 67 | 161 | 206 => ENOENT,
        4 => EMFILE,
        5 | 16 | 19..=36 | 65 | 82 | 83 | 108 | 132 | 158 | 167 => EACCES,
        6 | 114 | 130 => EBADF,
        7..=9 | 1816 => ENOMEM,
        10 => E2BIG,
        11 | 188..=202 => ENOEXEC,
        17 => EXDEV,
        80 | 183 => EEXIST,
        89 | 164 | 215 => EAGAIN,
        109 => EPIPE,
        112 => ENOSPC,
        128 | 129 => ECHILD,
        145 => ENOTEMPTY,
        _ => EINVAL,
    }
}

/// The process id, as `getpid` gives it.  WebAssembly has no processes;
/// there it is 1.
pub fn process_id() -> u32 {
    #[cfg(target_family = "wasm")]
    {
        1
    }
    #[cfg(not(target_family = "wasm"))]
    {
        std::process::id()
    }
}

/// `std::fs::canonicalize`, but on Windows a path on a drive comes back
/// as `C:\...` rather than in the verbatim form `\\?\C:\...`, in which
/// `/` is not a separator: joining `data/ly` to it would name nothing.
pub fn canonicalize(path: impl AsRef<std::path::Path>) -> std::io::Result<std::path::PathBuf> {
    let canonical = std::fs::canonicalize(path)?;
    #[cfg(windows)]
    if let Some(std::path::Component::Prefix(prefix)) = canonical.components().next()
        && let std::path::Prefix::VerbatimDisk(_) = prefix.kind()
        && let Some(rest) = canonical.to_str().and_then(|s| s.strip_prefix(r"\\?\"))
    {
        return Ok(std::path::PathBuf::from(rest));
    }
    Ok(canonical)
}

/// Stack size of the interpreter thread.  Scheme code recurses deeply and
/// each Scheme call consumes several native frames.
#[cfg(not(target_family = "wasm"))]
const STACK_SIZE: usize = 2 << 30;

/// Runs `f` with an initialised interpreter.  WebAssembly has no threads:
/// there `f` runs on the main stack, whose size is set at link time.
#[cfg(target_family = "wasm")]
pub fn run<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    init();
    f()
}

/// Runs `f` on a dedicated thread with an initialised interpreter.
#[cfg(not(target_family = "wasm"))]
pub fn run<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let handle = std::thread::Builder::new()
        .name("scheme".to_owned())
        .stack_size(STACK_SIZE)
        .spawn(move || {
            init();
            f()
        })
        .expect("failed to start interpreter thread");
    match handle.join() {
        Ok(v) => v,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

/// Formats an uncaught throw together with a short backtrace.
pub fn report_error() -> String {
    let thrown = error::pending();
    let mut text = format!("ERROR: {}\n", error::describe(thrown));
    let loading = eval::load_stack();
    if !loading.is_empty() {
        text.push_str(&format!("While loading: {}\n", loading.join(" <- ")));
    }
    let frames = eval::backtrace(12);
    if !frames.is_empty() {
        text.push_str("Backtrace (innermost first):\n");
        for frame in frames {
            text.push_str(&format!("  {frame}\n"));
        }
    }
    eval::unwind_calls(0);
    eval::unwind_loads(0);
    text
}
