//! Runs `lilytub` on scores with arpeggios and checks when the notes of
//! their MIDI files start and stop, with `lilytub-playback.ly` included as
//! for playback (`Arpeggio_performer`) and without it.

use std::path::PathBuf;
use std::process::Command;

/// The notes of the MIDI file of `music` (a `\score`), over all tracks, as
/// `KEY:START-STOP` in ticks (384 a quarter), sorted by start, then key;
/// `playback` includes `lilytub-playback.ly` before it, as `lilytub play`
/// does.
fn notes(name: &str, music: &str, playback: bool) -> Vec<String> {
  let dir: PathBuf = std::env::temp_dir()
    .join(format!("lilytub-arpeggios-{name}-{}", std::process::id()));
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
  midi_notes(&bytes)
}

/// The notes of a standard MIDI file with 384 ticks a quarter.
fn midi_notes(bytes: &[u8]) -> Vec<String> {
  assert_eq!(&bytes[0..4], b"MThd");
  assert_eq!(u16::from_be_bytes([bytes[12], bytes[13]]), 384);
  let mut at = 8 + u32::from_be_bytes(bytes[4..8].try_into().unwrap()) as usize;
  let mut notes = Vec::new();
  while at < bytes.len() {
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
    let mut sounding: Vec<(u8, u64)> = Vec::new();
    let mut status = 0u8;
    while at < end {
      tick += vlq(&mut at);
      if bytes[at] & 0x80 != 0 {
        status = bytes[at];
        at += 1;
      }
      match status {
        0xff => {
          at += 1;
          let length = vlq(&mut at) as usize;
          at += length;
        }
        0xf0 | 0xf7 => {
          let length = vlq(&mut at) as usize;
          at += length;
        }
        _ => {
          let (key, data2) = (bytes[at], bytes[at + 1]);
          let kind = status & 0xf0;
          at += if kind == 0xc0 || kind == 0xd0 { 1 } else { 2 };
          if kind == 0x90 && data2 > 0 {
            sounding.push((key, tick));
          } else if kind == 0x80 || kind == 0x90 {
            let i = sounding.iter().position(|(k, _)| *k == key).unwrap();
            let (_, start) = sounding.remove(i);
            notes.push((start, key, tick));
          }
        }
      }
    }
    assert!(sounding.is_empty(), "notes without an end");
    at = end;
  }
  notes.sort();
  notes
    .into_iter()
    .map(|(start, key, stop)| format!("{key}:{start}-{stop}"))
    .collect()
}

#[test]
fn rolls_upwards_and_stops_together() {
  let music = r"\score { \relative { <c' e g>2\arpeggio <c e g> } \midi { } }";
  // At the default tempo, a quarter a second, 50 ms are 19 ticks.
  assert_eq!(
    notes("up", music, true),
    [
      "60:0-768",
      "64:19-768",
      "67:38-768",
      "60:768-1536",
      "64:768-1536",
      "67:768-1536",
    ]
  );
  assert_eq!(
    notes("up-plain", music, false),
    [
      "60:0-768",
      "64:0-768",
      "67:0-768",
      "60:768-1536",
      "64:768-1536",
      "67:768-1536",
    ]
  );
}

#[test]
fn step_follows_the_tempo() {
  let music = r"\score { \relative {
    \tempo 4 = 120 <g' c, e>2\arpeggio
  } \midi { } }";
  // At 120 a minute, 50 ms are 38 ticks.
  assert_eq!(
    notes("tempo", music, true),
    ["60:0-768", "64:38-768", "67:76-768",]
  );
}

#[test]
fn unisons_start_together() {
  let music = r"\score { << \relative { <c' g'>2\arpeggio }
    \\ \relative { <c' e>2\arpeggio } >>
    \midi { } }";
  // Separate voices roll separately, each from its lowest note, whose
  // unison is one note in their staff's track.
  assert_eq!(
    notes("voices", music, true),
    ["60:0-768", "64:19-768", "67:19-768",]
  );
  let music = r"\score { \relative { <c' c e>2\arpeggio } \midi { } }";
  assert_eq!(notes("unison", music, true), ["60:0-768", "64:19-768"]);
}

#[test]
fn roll_takes_at_most_half_of_the_shortest_note() {
  let music = r"\score { \relative { <c' e g c e>16\arpeggio } \midi { } }";
  // Four steps in half of 96 ticks: 12 each.
  assert_eq!(
    notes("short", music, true),
    ["60:0-96", "64:12-96", "67:24-96", "72:36-96", "76:48-96",]
  );
}

#[test]
fn non_arpeggiato_and_chord_slur_do_not_roll() {
  for (name, command) in [
    ("non-arpeggiato", r"<c' e' g'>2\nonArpeggiato"),
    ("chord-slur", r"<c' e' g'>2\chordSlur"),
  ] {
    let music = format!(r"\score {{ {{ {command} }} \midi {{ }} }}");
    assert_eq!(
      notes(name, &music, true),
      ["60:0-768", "64:0-768", "67:0-768"],
      "{name}"
    );
  }
}

#[test]
fn connected_arpeggios_roll_as_one() {
  let piano = |connect: &str| {
    format!(
      r"\score {{ \new PianoStaff <<
        {connect}
        \new Staff {{ <e' g'>2\arpeggio }}
        \new Staff {{ \clef bass <c e>2\arpeggio }}
      >> \midi {{ }} }}"
    )
  };
  assert_eq!(
    notes(
      "connected",
      &piano(r"\set PianoStaff.connectArpeggios = ##t"),
      true
    ),
    sorted(&["48:0-768", "52:19-768", "64:38-768", "67:57-768"])
  );
  assert_eq!(
    notes("separate", &piano(""), true),
    sorted(&["48:0-768", "52:19-768", "64:0-768", "67:19-768"])
  );
}

/// `notes` sorted as `notes` sorts them.
fn sorted(notes: &[&str]) -> Vec<String> {
  let mut notes: Vec<(u64, u8, &str)> = notes
    .iter()
    .map(|note| {
      let (key, times) = note.split_once(':').unwrap();
      let start = times.split_once('-').unwrap().0;
      (start.parse().unwrap(), key.parse().unwrap(), *note)
    })
    .collect();
  notes.sort();
  notes
    .into_iter()
    .map(|(_, _, note)| note.to_owned())
    .collect()
}
