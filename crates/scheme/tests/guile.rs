//! Runs each `tests/guile/*.scm` program and compares its output with the
//! output recorded from GNU Guile 3 (`*.expected`, see `make guile-expected`).

use std::path::PathBuf;
use std::process::Command;

/// Programs that need a Unix system: `open-pipe` runs `/bin/sh`, as
/// Guile's does, and Windows has no file permissions.
const UNIX_ONLY: &[&str] = &["permissions.scm", "pipes.scm"];

#[test]
fn matches_guile() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/guile");
    let mut programs: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("test directory")
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "scm"))
        .filter(|path| cfg!(unix) || !path.file_name().is_some_and(|name| UNIX_ONLY.iter().any(|u| name == *u)))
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
        let output = Command::new(env!("CARGO_BIN_EXE_lilytub-scheme"))
            .arg("-L")
            .arg(&dir)
            .arg(program)
            .output()
            .expect("failed to run lilytub-scheme");
        let actual = String::from_utf8_lossy(&output.stdout);
        if actual != expected {
            let first_difference = expected
                .lines()
                .zip(actual.lines())
                .position(|(e, a)| e != a)
                .unwrap_or_else(|| expected.lines().count().min(actual.lines().count()));
            failures.push(format!(
                "{}: output differs at line {}\n  expected: {}\n  actual:   {}\n  stderr: {}",
                program.display(),
                first_difference + 1,
                expected.lines().nth(first_difference).unwrap_or("<end of output>"),
                actual.lines().nth(first_difference).unwrap_or("<end of output>"),
                String::from_utf8_lossy(&output.stderr).lines().take(6).collect::<Vec<_>>().join("\n          "),
            ));
        }
    }
    assert!(failures.is_empty(), "{} of {} programs differ:\n{}", failures.len(), programs.len(), failures.join("\n"));
}
