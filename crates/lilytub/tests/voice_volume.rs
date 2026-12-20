//! Runs `lilytub` on scores with `Voice.midiExpression` and checks the
//! note velocities and CC 11 events of their MIDI files, with
//! `lilytub-playback.ly` included as for playback (`Voice_volume_performer`)
//! and without it.

use std::path::PathBuf;
use std::process::Command;

#[derive(Debug, PartialEq, Eq)]
struct MidiSummary {
  /// Note On events over all tracks, as `KEY@VEL` sorted by `(tick, key, vel)`.
  notes: Vec<String>,
  /// CC 11 (Expression MSB) values emitted on any channel.
  cc11: Vec<u8>,
}

fn run_with_stderr(
  name: &str,
  music: &str,
  playback: bool,
) -> (MidiSummary, String) {
  let dir: PathBuf = std::env::temp_dir().join(format!(
    "lilytub-voice-volume-{name}-{}",
    std::process::id()
  ));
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
  let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
  assert!(output.status.success(), "lilytub failed:\n{stderr}");
  let bytes = std::fs::read(dir.join("score.midi")).unwrap();
  let _ = std::fs::remove_dir_all(&dir);
  (parse_midi(&bytes), stderr)
}

fn run(name: &str, music: &str, playback: bool) -> MidiSummary {
  let (summary, stderr) = run_with_stderr(name, music, playback);
  assert!(
    !stderr.contains("warning") && !stderr.contains("error"),
    "{stderr}"
  );
  summary
}

fn parse_midi(bytes: &[u8]) -> MidiSummary {
  assert_eq!(&bytes[0..4], b"MThd");
  let mut at = 8 + u32::from_be_bytes(bytes[4..8].try_into().unwrap()) as usize;
  let mut notes: Vec<(u64, u8, u8)> = Vec::new();
  let mut cc11 = Vec::new();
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
          let (d1, d2) = (bytes[at], bytes[at + 1]);
          let kind = status & 0xf0;
          at += if kind == 0xc0 || kind == 0xd0 { 1 } else { 2 };
          if kind == 0x90 && d2 > 0 {
            notes.push((tick, d1, d2));
          } else if kind == 0xb0 && d1 == 11 {
            cc11.push(d2);
          }
        }
      }
    }
    at = end;
  }
  notes.sort();
  MidiSummary {
    notes: notes
      .into_iter()
      .map(|(_, key, vel)| format!("{key}@{vel}"))
      .collect(),
    cc11,
  }
}

#[test]
fn separate_voice_expression_on_shared_staff() {
  let music = r"\score {
    \new Staff <<
      \new Voice { \voiceOne \set Voice.midiExpression = #0.8 c''4 }
      \new Voice { \voiceTwo \set Voice.midiExpression = #0.4 c'4 }
    >>
    \midi { }
  }";
  // With playback: each voice scales its own velocity (default 90 * 0.8 = 72,
  // 90 * 0.4 = 36) without emitting staff-wide CC 11.
  let pb = run("shared-pb", music, true);
  assert_eq!(pb.notes, ["60@36", "72@72"]);
  assert!(pb.cc11.is_empty(), "unexpected CC 11: {:?}", pb.cc11);

  // Without playback: plain LilyPond emits CC 11 on the shared staff channel
  // and keeps both notes at default velocity.
  let plain = run("shared-plain", music, false);
  assert_eq!(plain.notes, ["60@90", "72@90"]);
  assert_eq!(plain.cc11.len(), 2);
}

#[test]
fn with_block_and_mid_voice_changes() {
  let music = r"\score {
    \new Staff <<
      \new Voice \with { midiExpression = #0.5 } {
        \voiceOne c''4 \set Voice.midiExpression = #1.0 d''4
        \unset Voice.midiExpression e''4
      }
      \new Voice { \voiceTwo c'4 d'4 e'4 }
    >>
    \midi { }
  }";
  let pb = run("with-changes", music, true);
  assert_eq!(
    pb.notes,
    ["60@90", "72@45", "62@90", "74@90", "64@90", "76@90"]
  );
  assert!(pb.cc11.is_empty());
}

#[test]
fn staff_expression_still_emits_cc11_without_scaling_velocity() {
  let music = r"\score {
    \new Staff {
      \set Staff.midiExpression = #0.5
      c'4
    }
    \midi { }
  }";
  let pb = run("staff-cc-pb", music, true);
  let plain = run("staff-cc-plain", music, false);
  assert_eq!(pb, plain);
  assert_eq!(pb.notes, ["60@90"]);
  assert!(pb.cc11.contains(&64));
}

#[test]
fn combines_with_dynamics_mutes_at_zero_and_clamps_small_scale() {
  let music = r"\score {
    \new Staff <<
      \new Voice { \voiceOne \set Voice.midiExpression = #0.5 c''4\f }
      \new Voice { \voiceTwo \set Voice.midiExpression = #0.0 c'4 }
      \new Voice { \voiceThree \set Voice.midiExpression = #0.01 e'4 }
    >>
    \midi { }
  }";
  let pb = run("dynamics-mute", music, true);
  // c'4 (60) is silenced at 0.0; e'4 (64) clamps to velocity 1; c''4 (72)
  // scales \f (95.25) by 0.5 -> 47.
  assert_eq!(pb.notes, ["64@1", "72@47"]);
  assert!(pb.cc11.is_empty());
}

#[test]
fn steps_aside_when_staff_performer_is_in_voice() {
  let music = r#"\score {
    \new Staff <<
      \new Voice { \voiceOne \set Voice.midiExpression = #0.5 c''4 }
      \new Voice { \voiceTwo c'4 }
    >>
    \midi {
      \context { \Staff \remove "Staff_performer" }
      \context { \Voice \consists "Staff_performer" }
    }
  }"#;
  let pb = run("staff-perf-voice", music, true);
  // Staff_performer is already per voice, so velocity is untouched and CC 11
  // is emitted natively.
  assert_eq!(pb.notes, ["60@90", "72@90"]);
  assert_eq!(pb.cc11, [64]);
}

#[test]
fn cue_voice_keeps_cc11_next_to_voice() {
  let music = r"\score {
    \new Staff <<
      \new Voice { \voiceOne c''4 }
      \new CueVoice { \voiceTwo \set CueVoice.midiExpression = #0.3 c'4 }
    >>
    \midi { }
  }";
  let pb = run("cue-voice", music, true);
  // CueVoice does not consist of Voice_volume_performer, so its CC 11 is not
  // dropped even with a sibling Voice on the staff.
  assert_eq!(pb.notes, ["60@90", "72@90"]);
  assert_eq!(pb.cc11, [38]);
}

#[test]
fn same_fixnum_on_staff_and_voice_does_not_reemit_cc11() {
  let music = r"\score {
    \new Staff {
      \set Staff.midiExpression = #1
      c'4
      \set Voice.midiExpression = #1
      d'4
    }
    \midi { }
  }";
  let pb = run("fixnum-pb", music, true);
  let plain = run("fixnum-plain", music, false);
  // Plain emits CC 11 on both \set events; playback suppresses the
  // voice-scoped one.
  assert_eq!(pb.cc11.len() + 1, plain.cc11.len());
}

#[test]
fn out_of_range_warns_and_keeps_previous_scale() {
  let music = r"\score {
    \new Staff {
      \set Voice.midiExpression = #0.5 c'4
      \set Voice.midiExpression = #1.5 d'4
    }
    \midi { }
  }";
  let (pb, stderr) = run_with_stderr("out-of-range", music, true);
  assert!(
    stderr.contains(
      "ignoring out-of-range value change for MIDI property `midiExpression'"
    ),
    "expected out-of-range warning, got:\n{stderr}"
  );
  assert_eq!(pb.notes, ["60@45", "62@45"]);
  assert!(pb.cc11.is_empty());
}

#[test]
fn midi_channel_mapping_voice() {
  let music = r"\score {
    \new Staff <<
      \new Voice = one { \voiceOne \set Voice.midiExpression = #0.8 c''4 }
      \new Voice = two { \voiceTwo \set Voice.midiExpression = #0.4 c'4 }
    >>
    \midi {
      \context {
        \Score
        midiChannelMapping = #'voice
      }
    }
  }";
  let pb = run("mapping-voice", music, true);
  assert_eq!(pb.notes, ["60@36", "72@72"]);
  assert!(pb.cc11.is_empty());
}
