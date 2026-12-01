//! Runs each `tests/ly/*.scm` program and compares its output with the
//! output recorded from GNU LilyPond 2.26 (`*.expected`, see
//! `make ly-expected`).

use std::path::PathBuf;
use std::process::Command;

/// Programs whose recorded output holds only on macOS, where it was
/// recorded: the last digits of results computed with the platform's
/// libm (`sin`, `atan2`, `exp`, ...), or fonts installed with the system.
const MACOS_ONLY: &[&str] = &["fused-multiply-add.scm", "stems.scm", "system-fonts.scm"];

#[test]
fn matches_lilypond() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/ly");
    let mut programs: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("test directory")
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "scm"))
        .filter(|path| cfg!(target_os = "macos") || !path.file_name().is_some_and(|name| MACOS_ONLY.iter().any(|m| name == *m)))
        .collect();
    programs.sort();
    assert!(!programs.is_empty(), "no test programs found");

    let mut failures = Vec::new();
    for program in &programs {
        let expected_path = program.with_extension("expected");
        let Ok(expected) = std::fs::read_to_string(&expected_path) else {
            failures.push(format!("{}: missing expected output", program.display()));
            continue;
        };
        // Programs named *-noinit.scm run without LilyPond's Scheme
        // runtime.  Diagnostics are part of the expected output, in the
        // order they were written, so both streams share one pipe.
        let no_init = program.file_name().is_some_and(|n| n.to_string_lossy().ends_with("-noinit.scm"));
        let output = Command::new("sh")
            .arg("-c")
            .arg(r#"exec "$0" $1 --lilytub-load "$2" 2>&1"#)
            .arg(env!("CARGO_BIN_EXE_lilytub"))
            .arg(if no_init { "--lilytub-no-init" } else { "" })
            .arg(program)
            .output()
            .expect("failed to run lilytub");
        let actual = String::from_utf8_lossy(&output.stdout);
        if actual != expected {
            let first_difference = expected
                .lines()
                .zip(actual.lines())
                .position(|(e, a)| e != a)
                .unwrap_or_else(|| expected.lines().count().min(actual.lines().count()));
            failures.push(format!(
                "{}: output differs at line {}\n  expected: {}\n  actual:   {}",
                program.display(),
                first_difference + 1,
                expected.lines().nth(first_difference).unwrap_or("<end of output>"),
                actual.lines().nth(first_difference).unwrap_or("<end of output>"),
            ));
        }
    }
    assert!(failures.is_empty(), "{} of {} programs differ:\n{}", failures.len(), programs.len(), failures.join("\n"));
}
