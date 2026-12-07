//! Runs `lilytub audio` and checks which scores it writes WAV files for:
//! every score of a book without a `\midi` block, and only those with one
//! in a book that has one.
#![cfg(feature = "audio")]

use std::path::PathBuf;
use std::process::Command;

/// The WAV files `lilytub audio` writes for `source`, sorted.
fn wav_files(name: &str, source: &str) -> Vec<String> {
  let dir: PathBuf = std::env::temp_dir()
    .join(format!("lilytub-audio-test-{name}-{}", std::process::id()));
  let _ = std::fs::remove_dir_all(&dir);
  std::fs::create_dir_all(&dir).unwrap();
  std::fs::write(dir.join(format!("{name}.ly")), source).unwrap();
  let output = Command::new(env!("CARGO_BIN_EXE_lilytub"))
    .args(["audio", &format!("{name}.ly")])
    .current_dir(&dir)
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "lilytub audio failed:\n{}",
    String::from_utf8_lossy(&output.stderr)
  );
  let mut files: Vec<String> = std::fs::read_dir(&dir)
    .unwrap()
    .filter_map(|e| e.ok()?.file_name().into_string().ok())
    .filter(|n| n.ends_with(".wav"))
    .collect();
  files.sort();
  let _ = std::fs::remove_dir_all(&dir);
  files
}

#[test]
fn every_score_is_played_without_a_midi_block() {
  let source = r#"\version "2.26.0"
\relative { c''4 d e f }
\score { \relative { g'2 a } \layout { } }
\score { \relative { b'1 } }
\bookpart { \score { { c''1 } \layout { } } }
"#;
  assert_eq!(
    wav_files("none", source),
    ["none-1.wav", "none-2.wav", "none-3.wav", "none.wav"]
  );
}

/// A score for the pages and another for the sound: only the second is
/// played.
#[test]
fn only_the_midi_score_is_played_with_one() {
  let source = r#"\version "2.26.0"
music = \relative { c''4 d e f }
\score { \music \layout { } }
\score { \unfoldRepeats \music \midi { } }
"#;
  assert_eq!(wav_files("split", source), ["split.wav"]);
}

/// Each book decides for itself: the first plays its `\midi` score, the
/// second both of its scores.
#[test]
fn books_are_taken_one_by_one() {
  let source = r#"\version "2.26.0"
\book { \bookOutputSuffix "a" \score { { c''1 } \layout { } } \score { { d''1 } \midi { } } }
\book { \bookOutputSuffix "b" \score { { e''1 } } \score { { f''1 } \layout { } } }
"#;
  assert_eq!(
    wav_files("books", source),
    ["books-a.wav", "books-b-1.wav", "books-b.wav"]
  );
}
