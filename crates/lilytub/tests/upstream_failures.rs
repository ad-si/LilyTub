//! Input on which LilyPond 2.26 crashes or fails where it should not, so
//! that there is no output of its own to compare with.

use std::path::Path;
use std::process::Output;

/// Typesets `score` as SVG in a directory of its own.
fn typeset(name: &str, score: &str) -> Output {
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("upstream_failures").join(name);
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).expect("work directory");
    std::fs::write(work.join("score.ly"), score).expect("input file");
    std::process::Command::new(env!("CARGO_BIN_EXE_lilytub"))
        .args(["-dbackend=svg", "score.ly"])
        .current_dir(&work)
        .output()
        .expect("lilytub")
}

/// Issue #6040: ties between omitted note heads fail an assertion in
/// LilyPond, as the empty extents of the heads give NaN coordinates.
#[test]
fn ties_between_omitted_note_heads() {
    let output = typeset("omitted-tied-heads", "\\version \"2.26.0\"\n{ \\omit NoteHead c'1~ c'1 c'4~ c' <c' e'>2~ q }\n");
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "lilytub failed\n{log}");
    assert!(!log.contains("infinity or nan"), "{log}");
    assert!(!log.contains("programming error"), "{log}");
}
