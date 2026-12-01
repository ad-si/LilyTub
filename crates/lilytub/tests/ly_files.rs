//! Runs `lilytub` on each `.ly` program of the suites under `tests/` and
//! compares what it prints with the output recorded from GNU LilyPond 2.26
//! (`*.expected`, see `scripts/parse-tests.sh`): standard output, then the
//! diagnostics and the exit status.  The repository root is written as
//! `<root>` in both, so the outputs don't depend on the checkout location.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The suites, as in `scripts/parse-tests.sh`.
const SUITES: &[&str] = &["parse", "trace", "engravers", "pages", "layout", "typeset"];

/// Programs (`SUITE/NAME.ly`) whose recorded output holds only on macOS,
/// where it was recorded: the last digits of results computed with the
/// platform's libm (`sin`, `atan2`, `exp`, ...).
const MACOS_ONLY: &[&str] = &["typeset/fused-multiply-add.ly"];

fn repo_root() -> PathBuf {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest_dir.ancestors().nth(2).expect("repository root").to_path_buf()
}

fn run(program: &Path, work_dir: &Path) -> String {
    // With `/` on Windows too: some messages show the name as given.
    let output = Command::new(env!("CARGO_BIN_EXE_lilytub"))
        .arg("--loglevel=WARN")
        .arg(program.to_string_lossy().replace('\\', "/"))
        .current_dir(work_dir)
        // Until the font subsystem is merged.
        .env("LILYTUB_SKIP", "ly:reset-all-fonts")
        .output()
        .expect("failed to run lilytub");
    format!(
        "{}--- diagnostics ---\n{}exit status: {}\n",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
        output.status.code().unwrap_or(-1)
    )
}

#[test]
fn matches_lilypond() {
    let work_dir = std::env::temp_dir().join(format!("lilytub-ly-files-{}", std::process::id()));
    std::fs::create_dir_all(&work_dir).expect("work directory");

    let root = repo_root();
    let mut failures = Vec::new();
    let mut count = 0;
    for suite in SUITES {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join(suite);
        let mut programs: Vec<PathBuf> = std::fs::read_dir(&dir)
            .expect("test directory")
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|path| path.extension().is_some_and(|ext| ext == "ly"))
            .filter(|path| {
                cfg!(target_os = "macos")
                    || !path.file_name().is_some_and(|name| MACOS_ONLY.contains(&format!("{suite}/{}", name.to_string_lossy()).as_str()))
            })
            .collect();
        programs.sort();
        for program in programs {
            count += 1;
            let Ok(expected) = std::fs::read_to_string(program.with_extension("expected")) else {
                failures.push(format!("{}: missing expected output", program.display()));
                continue;
            };
            // On Windows, lilytub writes `\` in file names as `/`, as LilyPond does.
            let actual = run(&program, &work_dir).replace(&format!("{}/", root.display()).replace('\\', "/"), "<root>/");
            if actual != expected {
                let line = expected
                    .lines()
                    .zip(actual.lines())
                    .position(|(e, a)| e != a)
                    .unwrap_or_else(|| expected.lines().count().min(actual.lines().count()));
                failures.push(format!(
                    "{}: output differs at line {}\n  expected: {}\n  actual:   {}",
                    program.display(),
                    line + 1,
                    expected.lines().nth(line).unwrap_or("<end of output>"),
                    actual.lines().nth(line).unwrap_or("<end of output>"),
                ));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&work_dir);
    assert!(count > 0, "no test programs found");
    assert!(failures.is_empty(), "{} of {count} programs differ:\n{}", failures.len(), failures.join("\n"));
}
