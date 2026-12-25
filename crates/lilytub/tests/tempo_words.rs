//! Runs `lilytub` on scores with tempo words and checks the tempo changes
//! of their MIDI files, with `lilytub-playback.ly` included as for
//! playback (`Tempo_word_performer`) and without it.

use std::path::PathBuf;
use std::process::Command;

/// The tempo changes of the MIDI file of `music` (a `\score`), as
/// `QUARTERS:BPM` with the BPM to a tenth; `playback` includes
/// `lilytub-playback.ly` before it, as `lilytub play` does.
fn tempi(name: &str, music: &str, playback: bool) -> String {
  let dir: PathBuf = std::env::temp_dir()
    .join(format!("lilytub-tempo-words-{name}-{}", std::process::id()));
  let _ = std::fs::remove_dir_all(&dir);
  std::fs::create_dir_all(&dir).unwrap();
  let include = if playback {
    "\\include \"lilytub-playback.ly\"\n"
  } else {
    ""
  };
  std::fs::write(
    dir.join("score.ly"),
    format!("\\version \"2.26.0\"\n{include}{music}\n"),
  )
  .unwrap();
  let output = Command::new(env!("CARGO_BIN_EXE_lilytub"))
    .args(["-dno-print-pages", "score.ly"])
    .current_dir(&dir)
    .output()
    .unwrap();
  let stderr = String::from_utf8_lossy(&output.stderr);
  assert!(output.status.success(), "lilytub failed:\n{stderr}");
  assert!(
    !stderr.contains("warning") && !stderr.contains("error"),
    "{stderr}"
  );
  // The extension that LilyPond uses on the platform.
  let file = if cfg!(windows) {
    "score.mid"
  } else {
    "score.midi"
  };
  let bytes = std::fs::read(dir.join(file)).unwrap();
  let _ = std::fs::remove_dir_all(&dir);
  control_track_tempi(&bytes)
}

/// The tempo changes of the first track of a standard MIDI file, which is
/// LilyPond's control track: meta events only.
fn control_track_tempi(bytes: &[u8]) -> String {
  assert_eq!(&bytes[0..4], b"MThd");
  let division = f64::from(u16::from_be_bytes([bytes[12], bytes[13]]));
  let header_length =
    u32::from_be_bytes(bytes[4..8].try_into().unwrap()) as usize;
  let mut at = 8 + header_length;
  assert_eq!(&bytes[at..at + 4], b"MTrk");
  let end = at
    + 8
    + u32::from_be_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
  at += 8;
  let vlq = |at: &mut usize| {
    let mut n = 0u64;
    loop {
      let b = bytes[*at];
      *at += 1;
      n = (n << 7) | u64::from(b & 0x7f);
      if b & 0x80 == 0 {
        return n;
      }
    }
  };
  let mut tick = 0u64;
  let mut tempi = Vec::new();
  while at < end {
    tick += vlq(&mut at);
    assert_eq!(bytes[at], 0xff, "not a meta event in the control track");
    let kind = bytes[at + 1];
    at += 2;
    let length = vlq(&mut at) as usize;
    if kind == 0x51 {
      let us = u32::from_be_bytes([0, bytes[at], bytes[at + 1], bytes[at + 2]]);
      tempi.push(format!(
        "{}:{:.1}",
        tick as f64 / division,
        60_000_000.0 / f64::from(us)
      ));
    }
    at += length;
  }
  tempi.join(" ")
}

#[test]
fn ritardando_to_the_end_reaches_its_tempo_at_the_last_note() {
  let music = r#"\score { \relative { c''4 d^"rit." e f | g1 } \midi { \tempo 4 = 120 } }"#;
  assert_eq!(
    tempi("rit-end", music, true),
    "0:120.0 1:120.0 2:104.0 3:88.0 4:72.0 8:72.0"
  );
}

#[test]
fn without_the_playback_file_words_are_text() {
  let music = r#"\score { \relative { c''4 d^"rit." e f | g1 } \midi { \tempo 4 = 120 } }"#;
  assert_eq!(tempi("plain", music, false), "0:120.0");
}

#[test]
fn a_tempo_ends_a_ritardando_in_a_markup() {
  let music = r#"\score {
  \relative { \tempo 4 = 100 c''4 d^\markup \italic "Ritard." e f | g2 g^"a tempo" | c1 }
  \midi { }
}"#;
  assert_eq!(
    tempi("a-tempo", music, true),
    "0:100.0 1:100.0 2:92.0 3:84.0 4:76.0 6:100.0"
  );
}

#[test]
fn tempo_primo_ends_an_accelerando() {
  let music = r#"\score { \relative { c''4 d^"poco accel." e f | g1^"Tempo I" | c1 } \midi { } }"#;
  assert_eq!(
    tempi("tempo-primo", music, true),
    "0:60.0 1:60.0 2:63.0 3:66.0 4:60.0"
  );
}

#[test]
fn the_words_of_several_staves_count_once() {
  let music = r#"\score {
  \new PianoStaff << \relative { c''4 d^"rit." e f | g1 } \relative { c4 d_"rit." e f | g1 } >>
  \midi { }
}"#;
  assert_eq!(
    tempi("staves", music, true),
    "0:60.0 1:60.0 2:52.0 3:44.0 4:36.0 8:36.0"
  );
}

#[test]
fn a_tempo_mark_with_text_only_is_heard() {
  let music =
    r#"\score { \relative { c''4 \tempo "rit." d e f | g1 } \midi { } }"#;
  assert_eq!(
    tempi("tempo-text", music, true),
    "0:60.0 1:60.0 2:52.0 3:44.0 4:36.0 8:36.0"
  );
}

#[test]
fn a_tempo_change_ends_a_ritardando() {
  let music = r#"\score { \relative { \tempo 4 = 90 c''4 d^"rit." e f | \tempo 4 = 120 g1 } \midi { } }"#;
  assert_eq!(
    tempi("tempo-change", music, true),
    "0:90.0 1:90.0 2:78.0 3:66.0 4:120.0"
  );
}

/// `\articulate` puts a tempo change at "rit.", which wins.
#[test]
fn articulate_does_not_slow_down_twice() {
  let music = r#"\include "articulate.ly"
\score { \articulate \relative { \tempo 4 = 100 c''4 d^"rit." e f | g1 } \midi { } }"#;
  assert_eq!(tempi("articulate", music, true), "0:100.0 1:60.0");
}
