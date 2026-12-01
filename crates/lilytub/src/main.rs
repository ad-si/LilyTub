use std::process::ExitCode;

// Engraving makes millions of short-lived allocations (vectors of grobs,
// skylines, formatted numbers) on top of the Scheme arena; mimalloc serves
// them faster than the system allocator.
#[cfg(not(target_family = "wasm"))]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    ExitCode::from(lilytub_scheme::run(move || lilytub::cli::run(args)))
}

/// The entry point of a run on a copy of the memory of a
/// `--lilytub-snapshot` run (the web playground), instead of `_start`,
/// which the C library lets run only once per memory, and which would set
/// up the interpreter again.  Returns the exit status, unless the run
/// leaves through `exit`.
#[cfg(target_family = "wasm")]
#[unsafe(no_mangle)]
pub extern "C" fn lilytub_resume() -> i32 {
    let args: Vec<String> = std::env::args().collect();
    let code = lilytub::cli::resume(&args).unwrap_or_else(|| {
        eprintln!("lilytub: no start-up snapshot to resume");
        1
    });
    i32::from(code)
}
