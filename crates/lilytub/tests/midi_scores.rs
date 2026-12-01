//! Runs `lilytub` on each score in `tests/midi` and compares the MIDI files
//! it writes with those of GNU LilyPond 2.26.0, byte for byte.
//!
//! Every score is run in two ways.
//!
//! `direct` runs the score as it is.  `NAME.midi` (and `NAME-1.midi`, ...
//! for a file with several scores) was written by LilyPond from `NAME.ly`
//! (`lilypond NAME.ly`).
//!
//! `player` runs the score without needing the music iterators: the music
//! of each `\score` becomes the argument of `\player` and a `Player` is
//! added to the Score context, see `tests/midi/player.ily`.  For music in
//! one voice this gives the same events at the same times as iterating
//! the music, so LilyPond writes the same file either way.  Where it does
//! not (several staves or voices, a score that starts with `\set` or with
//! grace notes), `NAME.player.midi` is what LilyPond writes for the
//! transformed score (`player_source`).
//!
//! `record_fixtures` writes the fixtures.

use std::path::{Path, PathBuf};
use std::process::Command;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/midi")
}

/// The score with its music played by the player.  This relies on the
/// layout of the scores: the music starts on the line after `\score {`.
fn player_source(source: &str) -> String {
    let player = fixtures().join("player.ily");
    let mut out = String::new();
    let mut after_score = false;
    for line in source.lines() {
        let mut line = line.to_owned();
        if after_score {
            let indent = line.len() - line.trim_start().len();
            line.insert_str(indent, "\\player ");
            after_score = false;
        }
        if line.trim() == "\\score {" {
            after_score = true;
        }
        line = line.replace("\\midi {", "\\midi { \\context { \\Score \\consists #Player }");
        out.push_str(&line);
        out.push('\n');
        if line.starts_with("\\version") {
            out.push_str(&format!("\\include \"{}\"\n", player.display()));
        }
    }
    out
}

/// The extension LilyPond gives MIDI files: `.mid` on Windows (see
/// `midi-extension` in scm/lily.scm).  The fixtures are named `.midi`.
const WRITTEN_EXT: &str = if cfg!(windows) { ".mid" } else { ".midi" };

/// The names of the MIDI files in a directory that belong to the score:
/// `NAME.midi`, `NAME-1.midi`, ... (with `ext` as the extension), without
/// the extension.
fn midi_files(dir: &Path, name: &str, ext: &str) -> Vec<String> {
    let mut files: Vec<String> = std::fs::read_dir(dir)
        .expect("directory")
        .filter_map(|entry| entry.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .filter(|file| {
            file.strip_prefix(name).and_then(|rest| rest.strip_suffix(ext)).is_some_and(|number| {
                number.is_empty() || number.strip_prefix('-').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            })
        })
        .map(|file| file[..file.len() - ext.len()].to_owned())
        .collect();
    files.sort();
    files
}

/// Has `program` (lilytub or LilyPond) process the score in a fresh
/// directory; returns the directory and the diagnostics.
fn process(program: &str, name: &str, with_player: bool, purpose: &str) -> (PathBuf, String) {
    let source = fixtures().join(format!("{name}.ly"));
    let work = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("midi_scores")
        .join(purpose)
        .join(if with_player { "player" } else { "direct" })
        .join(name);
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).expect("work directory");

    let input = if with_player {
        let input = work.join(format!("{name}.ly"));
        std::fs::write(&input, player_source(&std::fs::read_to_string(&source).expect("score"))).expect("player score");
        input
    } else {
        source
    };
    // The fonts are not ported yet.
    let output = Command::new(program).arg(&input).current_dir(&work).env("LILYTUB_SKIP", "ly:reset-all-fonts").output().expect(program);
    let log = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "{name}: {program} failed\n{log}");
    (work, log)
}

/// The fixture for the MIDI file `STEM.midi`, and for the one written with
/// the player: `STEM.player.midi`.
fn fixture(stem: &str) -> PathBuf {
    fixtures().join(format!("{stem}.midi"))
}

fn player_fixture(stem: &str) -> PathBuf {
    fixtures().join(format!("{stem}.player.midi"))
}

fn run(name: &str, with_player: bool) {
    let (work, log) = process(env!("CARGO_BIN_EXE_lilytub"), name, with_player, "test");

    let expected_files = midi_files(&fixtures(), name, ".midi");
    assert!(!expected_files.is_empty(), "{name}: no fixture");
    assert_eq!(midi_files(&work, name, WRITTEN_EXT), expected_files, "{name}: MIDI files written\n{log}");
    for stem in expected_files {
        let file = format!("{stem}{WRITTEN_EXT}");
        let fixture = if with_player && player_fixture(&stem).exists() { player_fixture(&stem) } else { fixture(&stem) };
        let expected = std::fs::read(&fixture).expect("fixture");
        let actual = std::fs::read(work.join(&file)).expect("written MIDI file");
        if actual != expected {
            let at = actual.iter().zip(&expected).position(|(a, e)| a != e).unwrap_or(actual.len().min(expected.len()));
            panic!(
                "{file}: differs from {} at byte {at} ({} bytes written, {} expected)\n  actual:   {:02x?}\n  expected: {:02x?}\n{log}",
                fixture.display(),
                actual.len(),
                expected.len(),
                &actual[at..actual.len().min(at + 16)],
                &expected[at..expected.len().min(at + 16)]
            );
        }
    }
}

/// Records the fixtures with GNU LilyPond (`lilypond`, or the program
/// named by `LILYPOND`):
///
/// ```sh
/// MIDI_SCORES_RECORD=1 cargo test -p lilytub --test midi_scores record_fixtures
/// ```
#[test]
fn record_fixtures() {
    if std::env::var_os("MIDI_SCORES_RECORD").is_none() {
        return;
    }
    let lilypond = std::env::var("LILYPOND").unwrap_or_else(|_| "lilypond".to_owned());
    for name in SCORES {
        let (direct, _) = process(&lilypond, name, false, "record");
        let (player, _) = process(&lilypond, name, true, "record");
        let files = midi_files(&direct, name, WRITTEN_EXT);
        assert!(!files.is_empty(), "{name}: LilyPond wrote no MIDI file");
        assert_eq!(midi_files(&player, name, WRITTEN_EXT), files, "{name}: MIDI files written with the player");
        for stem in files {
            let file = format!("{stem}{WRITTEN_EXT}");
            let direct_midi = std::fs::read(direct.join(&file)).expect("MIDI file");
            let player_midi = std::fs::read(player.join(&file)).expect("MIDI file");
            std::fs::write(fixture(&stem), &direct_midi).expect("fixture");
            if player_midi == direct_midi {
                let _ = std::fs::remove_file(player_fixture(&stem));
            } else {
                std::fs::write(player_fixture(&stem), &player_midi).expect("fixture");
            }
        }
    }
}

macro_rules! scores {
    ($($test:ident => $name:literal,)*) => {
        const SCORES: &[&str] = &[$($name),*];

        $(
            mod $test {
                #[test]
                fn direct() {
                    super::run($name, false);
                }

                #[test]
                fn player() {
                    super::run($name, true);
                }
            }
        )*
    };
}

scores! {
    addlyrics => "addlyrics",
    articulations => "articulations",
    beat => "beat",
    breathing => "breathing",
    channel_mapping => "channel-mapping",
    chords => "chords",
    controls => "controls",
    cresc => "cresc",
    drum_voice => "drum-voice",
    drums => "drums",
    drums_cc => "drums-cc",
    dynamics_odd => "dynamics-odd",
    grace => "grace",
    grace_mid => "grace-mid",
    instrument => "instrument",
    instrument_voices => "instrument-voices",
    key_time => "key-time",
    lyrics => "lyrics",
    lyrics_only => "lyrics-only",
    many_staves => "many-staves",
    mark_conflicts => "mark-conflicts",
    marks => "marks",
    microtone => "microtone",
    multi_score => "multi-score",
    partial => "partial",
    pedal => "pedal",
    pedal_odd => "pedal-odd",
    pedals_dynamics => "pedals-dynamics",
    ports => "ports",
    repeats => "repeats",
    simple => "simple",
    skip_typesetting => "skip-typesetting",
    stress => "stress",
    tempo => "tempo",
    tie => "tie",
    tie_bars => "tie-bars",
    time_signatures => "time-signatures",
    transposition => "transposition",
    two_staves => "two-staves",
    unisons => "unisons",
    velocity => "velocity",
    voices => "voices",
    volume => "volume",
}

#[test]
fn every_score_is_tested() {
    let mut scores: Vec<String> = std::fs::read_dir(fixtures())
        .expect("fixtures")
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "ly"))
        .map(|path| path.file_stem().expect("file name").to_string_lossy().into_owned())
        .collect();
    scores.sort();
    assert_eq!(scores, SCORES);
}
