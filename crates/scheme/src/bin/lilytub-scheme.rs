//! Stand-alone runner for the Scheme interpreter, mainly for testing it
//! against Guile: `lilytub-scheme [-L dir]... (FILE | -c EXPR)`.

use std::process::ExitCode;

use lilytub_scheme::{Value, error, eval, port, sym};

fn usage() -> ExitCode {
    eprintln!("usage: lilytub-scheme [-L DIR]... (FILE | -c EXPR) [ARG]...");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut load_path: Vec<String> = Vec::new();
    let mut expr: Option<String> = None;
    let mut file: Option<String> = None;
    let mut rest: Vec<String> = Vec::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-L" => match args.next() {
                Some(dir) => load_path.push(dir),
                None => return usage(),
            },
            "-c" => match args.next() {
                Some(e) => {
                    expr = Some(e);
                    rest.extend(args.by_ref());
                }
                None => return usage(),
            },
            "-s" => {}
            _ => {
                file = Some(arg);
                rest.extend(args.by_ref());
            }
        }
    }
    if expr.is_none() && file.is_none() {
        return usage();
    }
    let code = lilytub_scheme::run(move || {
        eval::set_load_path(&load_path);
        let mut command_line = vec![Value::str(file.as_deref().unwrap_or("lilytub-scheme"))];
        command_line.extend(rest.iter().map(|a| Value::str(a)));
        lilytub_scheme::defvar("%command-line", Value::list(&command_line));
        let result = match (&expr, &file) {
            (Some(e), _) => eval::eval_str(e),
            (None, Some(f)) => eval::load_file(f),
            (None, None) => unreachable!(),
        };
        port::flush_all();
        match result {
            Ok(_) => 0u8,
            Err(_) => {
                let (key, args) = error::pending();
                if key == sym!("quit") {
                    return match args.as_pair().map(|p| p.car()) {
                        None => 0,
                        Some(v) if v == Value::FALSE => 1,
                        Some(v) => v.as_fixnum().map_or(0, |n| n as u8),
                    };
                }
                eprint!("{}", lilytub_scheme::report_error());
                1
            }
        }
    });
    ExitCode::from(code)
}
