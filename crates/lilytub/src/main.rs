use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    ExitCode::from(lilytub_scheme::run(move || lilytub::cli::run(args)))
}
