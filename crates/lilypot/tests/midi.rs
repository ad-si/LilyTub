//! Compares the MIDI files LilyPot writes with those of GNU LilyPond 2.26.0,
//! byte for byte.
//!
//! Each `tests/midi/NAME.midi` was written by LilyPond from `NAME.ly`
//! (`lilypond -dno-print-pages NAME.ly`).  The performers, which turn music
//! into audio elements, are not ported yet.  So each test creates by hand
//! the audio elements that upstream's performers create for the score, in
//! the order in which they create them, and has the performance written.
//! The helpers below play the roles of the performers; they double as a
//! description of what the performers have to do.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::Once;

use lilypot::geometry::Direction;
use lilypot::midi::audio::{START, STOP};
use lilypot::midi::{
    AudioColumn, AudioControlChange, AudioElementRef, AudioInstrument, AudioKey, AudioNote, AudioPianoPedal, AudioSpanDynamic, AudioStaff,
    AudioTempo, AudioText, AudioTextType, AudioTimeSignature, MidiControlChangeAnnouncer, PedalType, Performance,
};
use lilypot::moment::Moment;
use lilypot::music_output::{MusicOutput, as_music_output};
use lilypot::output_def::OutputDef;
use lilypot::pitch::Pitch;
use lilypot::rational::Rational;
use lilypot::{boot, lily, ly_module, warn};
use lilypot_scheme::{Value, apply, intern, module};

fn r(n: i64, d: i64) -> Rational {
    Rational::new(n, d)
}

/// A moment without a grace part.
fn mom(n: i64, d: i64) -> Moment {
    Moment::from_main(r(n, d))
}

/// A pitch in LilyPond's default note names, e.g. `bes'` or `cih,`.
fn pitch(name: &str) -> Pitch {
    let marks = name.find(['\'', ',']).unwrap_or(name.len());
    let (note, octave_marks) = name.split_at(marks);
    let notename = "cdefgab".find(&note[..1]).expect("note name") as i32;
    let alteration = match &note[1..] {
        "" => r(0, 1),
        "is" => r(1, 2),
        "es" => r(-1, 2),
        "ih" => r(1, 4),
        "eh" => r(-1, 4),
        "isih" => r(3, 4),
        "eseh" => r(-3, 4),
        other => panic!("unknown alteration: {other}"),
    };
    let up = octave_marks.matches('\'').count() as i32;
    let down = octave_marks.matches(',').count() as i32;
    Pitch::new(up - down - 1, notename, alteration)
}

/// `absolute-volume-alist` of ly/midi-init.ly, which
/// `dynamicAbsoluteVolumeFunction` looks dynamics up in.
fn absolute_volume(dynamic: &str) -> f64 {
    match dynamic {
        "f" => 0.75,
        "mf" => 0.68,
        "p" => 0.55,
        "pp" => 0.49,
        other => panic!("unknown dynamic: {other}"),
    }
}

/// `instrument-equalizer-alist` of ly/midi-init.ly, which
/// `instrumentEqualizer` looks instruments up in.
fn instrument_equalizer(instrument: &str) -> Option<(f64, f64)> {
    match instrument {
        "flute" => Some((0.0, 0.7)),
        "violin" => Some((0.2, 1.0)),
        "cello" => Some((0.2, 0.8)),
        _ => None,
    }
}

/// `Score_performer` and the performers of the Score context
/// (`Time_signature_performer`, `Control_track_performer`,
/// `Tempo_performer`).
struct Score {
    performance: &'static Performance,
    /// The column of the current time step.
    column: Cell<Option<&'static AudioColumn>>,
    control_track: Cell<Option<&'static AudioStaff>>,
    /// `Staff_performer::channel_count_`.
    channel_count: Cell<i32>,
    /// The dynamic spans that are still open; `Dynamic_performer::finalize`
    /// closes them.
    open_spans: RefCell<Vec<&'static AudioSpanDynamic>>,
}

impl Score {
    /// `Score_performer::initialize`.
    fn new() -> Score {
        let performance = Performance::new(false);
        performance.midi.set(Some(OutputDef::new()));
        Score {
            performance,
            column: Cell::new(None),
            control_track: Cell::new(None),
            channel_count: Cell::new(0),
            open_spans: RefCell::new(Vec::new()),
        }
    }

    fn now(&self) -> Moment {
        self.column.get().expect("prepare a time step first").when()
    }

    /// `Score_performer::prepare`: every time step gets a column.
    fn prepare(&self, when: Moment) {
        let column = AudioColumn::new(when);
        self.column.set(Some(column));
        self.announce(column);
    }

    /// `Score_performer::announce_element` and what
    /// `Score_performer::acknowledge_audio_elements` does later in the time
    /// step: the performance knows every element (staves separately), and
    /// every item belongs to the column of the time step.
    fn announce(&self, elem: impl Into<AudioElementRef>) {
        let elem = elem.into();
        if let Some(staff) = elem.as_staff() {
            self.performance.audio_staffs.borrow_mut().push(staff);
        }
        self.performance.add_element(elem, None);
        if let Some(item) = elem.as_item() {
            self.column.get().expect("prepare a time step first").add_audio_item(item);
        }
    }

    /// The first time step of the Score context: `process_music` of
    /// `Time_signature_performer`, `Control_track_performer` and
    /// `Tempo_performer`, in this order.  The control track comes into
    /// being here, before any other staff: `Staff_performer` creates its
    /// staff only when it acknowledges an element, which happens after
    /// `process_music`.
    fn start(&self, time_signature: (i64, i64, i32), wholes_per_minute: Rational) {
        let (num, den, beat_base_clocks) = time_signature;
        let sig = AudioTimeSignature::new(r(num, 1), r(den, 1), beat_base_clocks);
        self.start_with(sig, || (), wholes_per_minute);
    }

    /// Like `start`; `marks` stands for `Mark_performer::process_music`,
    /// which comes between those of `Control_track_performer` and
    /// `Tempo_performer`.
    fn start_with(&self, sig: &'static AudioTimeSignature, marks: impl FnOnce(), wholes_per_minute: Rational) {
        self.announce(sig);

        let control_track = AudioStaff::new_control_track();
        self.announce(control_track);
        *control_track.track_name.borrow_mut() = "control track".to_owned();
        self.control_track.set(Some(control_track));
        let (major, minor, patch) = lilypot::LILYPOND_VERSION;
        // The first text is a placeholder for the name of the sequence.
        for (type_, text) in [
            (AudioTextType::TrackName, "control track".to_owned()),
            (AudioTextType::Text, "creator: ".to_owned()),
            (AudioTextType::Text, format!("{:<30}", format!("LilyPond {major}.{minor}.{patch}"))),
        ] {
            let text = AudioText::new(type_, &text);
            control_track.add_audio_item(text);
            self.announce(text);
        }

        // Control_track_performer::acknowledge_audio_element takes the
        // time signatures, markers and tempo changes in the order in which
        // they were announced.
        control_track.add_audio_item(sig);
        marks();

        let tempo = AudioTempo::new(wholes_per_minute);
        self.announce(tempo);
        control_track.add_audio_item(tempo);
    }

    /// `Time_signature_performer::process_music` for a later `\time`.
    fn time_signature(&self, num: i64, den: i64, beat_base_clocks: i32) {
        let sig = AudioTimeSignature::new(r(num, 1), r(den, 1), beat_base_clocks);
        self.announce(sig);
        self.control_track.get().expect("control track").add_audio_item(sig);
    }

    /// `Tempo_performer::process_music` after tempoWholesPerMinute changed.
    fn tempo(&self, wholes_per_minute: Rational) {
        let tempo = AudioTempo::new(wholes_per_minute);
        self.announce(tempo);
        self.control_track.get().expect("control track").add_audio_item(tempo);
    }

    /// `Mark_performer::process_music` for a rehearsal mark, with the
    /// markup that `Mark_engraver` would print.
    fn mark(&self, markup: Value) {
        let text = AudioText::from_markup(AudioTextType::Marker, markup).expect("mark text");
        self.announce(text);
        self.control_track.get().expect("control track").add_audio_item(text);
    }

    /// `finalize` of `Dynamic_performer`, `Staff_performer` and
    /// `Control_track_performer`, then `Performance::process`, which
    /// `ly:run-translator` calls.
    fn finish(&self, end: Moment) {
        for span in self.open_spans.borrow_mut().drain(..) {
            span.set_end_moment(end);
        }
        for staff in self.performance.audio_staffs.borrow().iter() {
            staff.end_mom.set(end);
        }
        self.performance.process().expect("Performance::process");
    }
}

/// `Staff_performer` and the other performers of a Staff context:
/// `Key_performer` and `Midi_control_change_performer`.  Of the channel
/// mappings, `midiChannelMapping = #'instrument` is left out.
struct Staff<'a> {
    score: &'a Score,
    /// The id of the context; `\new` for one without a name.
    id: &'static str,
    /// Whether midiChannelMapping is `voice` rather than `staff`, the
    /// default.
    channel_per_voice: bool,
    /// `Staff_performer::channel_map_`: the voices in the order of their
    /// channels.
    voice_channels: RefCell<Vec<String>>,
    /// The midiInstrument property.
    midi_instrument: Option<&'static str>,
    /// The MIDI control properties (midiPanPosition, ...) the context has
    /// when its staff is created.
    midi_controls: Vec<(&'static str, f64)>,
    merge_unisons: bool,
    channel: Cell<i32>,
    instrument_string: RefCell<String>,
    audio_staff: Cell<Option<&'static AudioStaff>>,
}

/// `Staff_performer::Midi_control_initializer`.
struct MidiControlInitializer<'a> {
    staff: &'a Staff<'a>,
    audio_staff: &'static AudioStaff,
}

impl MidiControlChangeAnnouncer for MidiControlInitializer<'_> {
    fn get_property_value(&self, property_name: &str) -> Value {
        match self.staff.midi_controls.iter().find(|(name, _)| *name == property_name) {
            Some(&(_, value)) => Value::real(value),
            None => Value::NIL,
        }
    }

    fn do_announce(&self, item: &'static AudioControlChange) {
        item.item.channel.set(self.staff.channel.get());
        self.audio_staff.add_audio_item(item);
        self.staff.score.announce(item);
    }
}

/// `Midi_control_change_performer::Control_change_announcer`: announces
/// the control changes for one `\set`.
struct ControlChangeAnnouncer<'a> {
    staff: &'a Staff<'a>,
    symbol: &'static str,
    value: f64,
}

impl MidiControlChangeAnnouncer for ControlChangeAnnouncer<'_> {
    fn get_property_value(&self, property_name: &str) -> Value {
        if self.symbol == property_name { Value::real(self.value) } else { Value::NIL }
    }

    fn do_announce(&self, item: &'static AudioControlChange) {
        self.staff.score.announce(item);
        // The Staff context itself is the origin, not a Voice.
        self.staff.acknowledge("", item.into());
    }
}

impl<'a> Staff<'a> {
    fn new(score: &'a Score, id: &'static str) -> Staff<'a> {
        Staff {
            score,
            id,
            channel_per_voice: false,
            voice_channels: RefCell::new(Vec::new()),
            midi_instrument: None,
            midi_controls: Vec::new(),
            merge_unisons: false,
            channel: Cell::new(-1),
            instrument_string: RefCell::new(String::new()),
            audio_staff: Cell::new(None),
        }
    }

    /// `Staff_performer::new_audio_staff`.
    fn new_audio_staff(&self, voice: &str) -> &'static AudioStaff {
        let audio_staff = AudioStaff::new();
        audio_staff.merge_unisons.set(self.merge_unisons);
        let track_name = format!("{}:{voice}", self.id);
        if track_name != ":" {
            *audio_staff.track_name.borrow_mut() = track_name.clone();
            let name = AudioText::new(AudioTextType::TrackName, &track_name);
            audio_staff.add_audio_item(name);
            self.score.announce(name);
        }
        self.score.announce(audio_staff);
        self.audio_staff.set(Some(audio_staff));

        // The instrument is set here and again by the caller, so every
        // staff with an instrument starts with two program changes.
        if !self.instrument_string.borrow().is_empty() {
            self.set_instrument(voice);
        }
        // Set initial values (if any) for MIDI controls.
        MidiControlInitializer { staff: self, audio_staff }.announce_control_changes();
        audio_staff
    }

    /// `Staff_performer::get_audio_staff`: unless the channels are mapped
    /// to instruments, a context has one audio staff.
    fn get_audio_staff(&self, voice: &str) -> &'static AudioStaff {
        match self.audio_staff.get() {
            Some(audio_staff) => audio_staff,
            None => self.new_audio_staff(voice),
        }
    }

    /// `Staff_performer::set_instrument`.
    fn set_instrument(&self, voice: &str) {
        let instrument_string = self.instrument_string.borrow().clone();
        let instrument = AudioInstrument::new(&instrument_string);
        instrument.item.channel.set(self.channel.get());
        self.score.announce(instrument);
        let audio_staff = self.get_audio_staff(voice);
        audio_staff.add_audio_item(instrument);
        let drums = apply(lily!("percussion?"), &[intern(&instrument_string)]).expect("percussion?");
        audio_staff.percussion.set(drums == Value::TRUE);
    }

    /// `Staff_performer::acknowledge_audio_element` for an element that a
    /// performer in the Voice context `voice` (empty: in the Staff context
    /// itself) announced.
    fn acknowledge(&self, voice: &str, elem: AudioElementRef) {
        // Staff_performer::new_instrument_string
        let new_instrument = match self.midi_instrument {
            Some(instrument) if *self.instrument_string.borrow() != instrument => {
                *self.instrument_string.borrow_mut() = instrument.to_owned();
                true
            }
            _ => false,
        };
        // Staff_performer::get_channel
        if self.channel_per_voice {
            // Every staff counts its voices from zero.
            let mut voice_channels = self.voice_channels.borrow_mut();
            let channel = voice_channels.iter().position(|v| v == voice).unwrap_or_else(|| {
                voice_channels.push(voice.to_owned());
                voice_channels.len() - 1
            });
            self.channel.set(channel as i32);
        } else if self.channel.get() < 0 {
            // The staves count the channels up.
            self.channel.set(self.score.channel_count.get());
            self.score.channel_count.set(self.channel.get() + 1);
        }
        if new_instrument {
            self.set_instrument(voice);
            // Staff_performer::set_instrument_name
            let instrument_name = AudioText::new(AudioTextType::InstrumentName, &self.instrument_string.borrow());
            self.score.announce(instrument_name);
            self.get_audio_staff(voice).add_audio_item(instrument_name);
        }
        let audio_staff = self.get_audio_staff(voice);
        if let Some(item) = elem.as_item() {
            item.item().channel.set(self.channel.get());
            audio_staff.add_audio_item(item);
        }
    }

    /// `Key_performer::process_music` for a `\key`.
    fn key(&self, accidentals: i32, major: bool) {
        let key = AudioKey::new(accidentals, major);
        self.score.announce(key);
        self.acknowledge("", key.into());
    }

    /// `Midi_control_change_performer::announce_control_change` for a
    /// `\set Staff.midi... = value`.  The property is set, and the control
    /// change announced, while the music is iterated, i.e. before
    /// `process_music` of any performer in the time step.
    fn set(&self, symbol: &'static str, value: f64) {
        ControlChangeAnnouncer { staff: self, symbol, value }.announce_control_changes();
    }

    /// `Lyric_performer::process_music` for a syllable, in a Lyrics
    /// context (which has a `Staff_performer` of its own).
    fn lyric(&self, syllable: &str) {
        // A string is wrapped in \tied-lyric, as when it is printed.
        let markup = apply(lily!("make-tied-lyric-markup"), &[Value::str(syllable)]).expect("lyric markup");
        let text = AudioText::from_markup(AudioTextType::Lyric, markup).expect("lyric text");
        self.score.announce(text);
        self.acknowledge("", text.into());
    }

    /// `Dynamic_performer::equalize_volume` in a context of this staff.
    fn equalize_volume(&self, volume: f64) -> f64 {
        // The Score context sets instrumentName to "bright acoustic".
        let instrument = self.midi_instrument.unwrap_or("bright acoustic");
        let mut volume = volume;
        if let Some((min, max)) = instrument_equalizer(instrument) {
            volume = min + (max - min) * volume;
        }
        volume.clamp(AudioSpanDynamic::MINIMUM_VOLUME, AudioSpanDynamic::MAXIMUM_VOLUME)
    }
}

/// The performers of a Voice context: `Dynamic_performer`,
/// `Piano_pedal_performer` and `Note_performer` (or
/// `Drum_note_performer`), whose `process_music` run in this order.
struct Voice<'a> {
    staff: &'a Staff<'a>,
    /// The id of the Voice context; empty for one without a name.
    id: &'static str,
    /// The open dynamic span.
    dynamic: Cell<&'static AudioSpanDynamic>,
}

impl<'a> Voice<'a> {
    /// The first time step of a Voice context: `Dynamic_performer` opens a
    /// span, so that some dynamic is always in effect.  The volume is that
    /// of the absolute dynamic at this moment, if there is one.
    fn new(staff: &'a Staff<'a>, id: &'static str, dynamic: Option<&str>) -> Voice<'a> {
        let volume = staff.equalize_volume(dynamic.map_or(AudioSpanDynamic::DEFAULT_VOLUME, absolute_volume));
        let voice = Voice { staff, id, dynamic: Cell::new(AudioSpanDynamic::new(staff.score.now(), volume)) };
        voice.announce_span();
        voice
    }

    fn announce_span(&self) {
        let span = self.dynamic.get();
        self.staff.score.open_spans.borrow_mut().push(span);
        self.staff.score.announce(span);
        self.staff.acknowledge(self.id, span.into());
    }

    /// `Dynamic_performer::process_music` when a (de)crescendo starts or
    /// ends or there is an absolute dynamic: the open span ends now and a
    /// new one starts.  Returns the span that ended.
    fn start_span(&self, volume: f64) -> &'static AudioSpanDynamic {
        let score = self.staff.score;
        let closed = self.dynamic.get();
        closed.set_end_moment(score.now());
        score.open_spans.borrow_mut().retain(|span| !std::ptr::eq(*span, closed));
        self.dynamic.set(AudioSpanDynamic::new(score.now(), volume));
        self.announce_span();
        closed
    }

    /// `Note_performer::process_music` for one note, followed by what
    /// `Dynamic_performer::stop_translation_timestep` does with it.
    fn note_with(&self, name: &str, length: Moment, tie_event: bool, extra_velocity: i32) -> &'static AudioNote {
        // No instrumentTransposition.
        let note = AudioNote::new(pitch(name), length, tie_event, Pitch::default(), extra_velocity);
        self.announce_note(note);
        note
    }

    fn announce_note(&self, note: &'static AudioNote) {
        self.staff.score.announce(note);
        self.staff.acknowledge(self.id, note.into());
        note.dynamic.set(Some(self.dynamic.get()));
    }

    fn note(&self, name: &str, length: Moment) -> &'static AudioNote {
        self.note_with(name, length, false, 0)
    }

    /// The notes of a chord, in the order in which they are written.
    fn chord(&self, names: &str, length: Moment) -> Vec<&'static AudioNote> {
        names.split(' ').map(|name| self.note(name, length)).collect()
    }

    /// `Piano_pedal_performer::process_music` for one pedal event.  With
    /// several events in a time step, upstream goes through the pedals in
    /// the order sostenuto, sustain, una corda, and handles the release of
    /// a pedal before pressing it again.
    fn pedal(&self, type_: PedalType, dir: Direction) {
        let pedal = AudioPianoPedal::new(type_, dir);
        self.staff.score.announce(pedal);
        self.staff.acknowledge(self.id, pedal.into());
    }
}

/// Initialises the runtime and runs the test on the interpreter thread.
fn with_runtime(test: impl FnOnce() + Send + 'static) {
    // `Midi_stream` creates its temporary file in the current directory and
    // renames it to the destination, which must be on the same file system.
    static OUTPUT_DIR: Once = Once::new();
    OUTPUT_DIR.call_once(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("midi");
        std::fs::create_dir_all(&dir).expect("output directory");
        std::env::set_current_dir(&dir).expect("output directory");
    });
    lilypot_scheme::run(move || {
        let data_dir = boot::data_dir().expect("data directory");
        if boot::init(&data_dir).is_err() {
            panic!("{}", lilypot_scheme::report_error());
        }
        // Not interested in "MIDI output to ...".  A warning, on the other
        // hand, means that something is wrong: let it end the test run.
        warn::set_loglevel(warn::LOGLEVEL_WARN);
        warn::set_warning_as_error(true);
        test();
    });
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/midi").join(format!("{name}.midi"))
}

fn assert_same_bytes(name: &str, file: &str) {
    let actual = std::fs::read(file).expect("written MIDI file");
    let expected = std::fs::read(fixture(name)).expect("fixture");
    if actual != expected {
        let at = actual.iter().zip(&expected).position(|(a, e)| a != e).unwrap_or(actual.len().min(expected.len()));
        panic!(
            "{name}: differs from LilyPond's file at byte {at} ({} bytes written, {} expected)\n  actual:   {:02x?}\n  expected: {:02x?}",
            actual.len(),
            expected.len(),
            &actual[at..actual.len().min(at + 16)],
            &expected[at..expected.len().min(at + 16)]
        );
    }
}

/// Builds a performance with `build`, writes it and compares the file with
/// the one LilyPond wrote.
fn check(name: &'static str, build: impl FnOnce(&Score) + Send + 'static) {
    with_runtime(move || {
        let score = Score::new();
        build(&score);
        let file = format!("{name}.midi");
        // These scores have no title.
        if score.performance.write_output(&file, "").is_err() {
            panic!("{}", lilypot_scheme::report_error());
        }
        assert_same_bytes(name, &file);
    });
}

/// 4/4 with the quarter note as the beat: 24 MIDI clocks per click.
const COMMON_TIME: (i64, i64, i32) = (4, 4, 24);

/// The Score context's default tempoWholesPerMinute: 60 quarters a minute.
fn default_tempo() -> Rational {
    r(60, 4)
}

#[test]
fn simple() {
    check("simple", |score| {
        let staff = Staff::new(score, "\\new");

        score.prepare(mom(0, 1));
        score.start(COMMON_TIME, default_tempo());
        let voice = Voice::new(&staff, "", None);
        voice.note("c'", mom(1, 4));

        score.prepare(mom(1, 4));
        voice.note("d'", mom(1, 8));

        score.prepare(mom(3, 8));
        voice.note("e'", mom(1, 8));

        score.prepare(mom(1, 2));
        voice.chord("f' a'", mom(1, 2));

        score.finish(mom(1, 1));
    });
}

#[test]
fn chords() {
    // Notes that stop at the same time leave the walker's priority queue in
    // an order that depends on the heap algorithm.
    check("chords", |score| {
        let staff = Staff::new(score, "\\new");

        score.prepare(mom(0, 1));
        score.start(COMMON_TIME, default_tempo());
        let voice = Voice::new(&staff, "", None);
        voice.chord("c' e' g' b' d''", mom(1, 4));

        score.prepare(mom(1, 4));
        voice.chord("c' d' e' f' g' a' b' c'' d''", mom(3, 4));

        score.prepare(mom(1, 1));
        voice.chord("c' e' g'", mom(1, 4));

        score.prepare(mom(5, 4));
        voice.chord("d' f' a'", mom(1, 2));

        score.prepare(mom(7, 4));
        voice.chord("c' g'", mom(1, 4));

        score.prepare(mom(2, 1));
        voice.chord("c' e'", mom(1, 1));

        score.finish(mom(3, 1));
    });
}

#[test]
fn tie() {
    check("tie", |score| {
        let staff = Staff::new(score, "\\new");
        // Tie_performer::acknowledge_audio_element: the note that follows a
        // tie gives its length to the note the tie started at, but stays in
        // the staff.
        let tied = |head: &'static AudioNote, note: &'static AudioNote| note.tie_to(head, Moment::ZERO);

        score.prepare(mom(0, 1));
        score.start(COMMON_TIME, default_tempo());
        let voice = Voice::new(&staff, "", None);
        let c = voice.note_with("c'", mom(1, 4), true, 0);

        score.prepare(mom(1, 4));
        tied(c, voice.note("c'", mom(1, 8)));

        score.prepare(mom(3, 8));
        let d = voice.note_with("d'", mom(1, 8), true, 0);

        score.prepare(mom(1, 2));
        tied(d, voice.note("d'", mom(1, 2)));

        score.prepare(mom(1, 1));
        let e = voice.note_with("e'", mom(1, 2), true, 0);
        let g = voice.note_with("g'", mom(1, 2), true, 0);

        score.prepare(mom(3, 2));
        tied(e, voice.note("e'", mom(1, 4)));
        tied(g, voice.note("g'", mom(1, 4)));

        // The rest.
        score.prepare(mom(7, 4));

        score.finish(mom(2, 1));
    });
}

#[test]
fn grace() {
    check("grace", |score| {
        let staff = Staff::new(score, "\\new");
        // Grace notes come before the main moment; `get_event_length` moves
        // their length to the grace part as well.
        let grace_mom = |main: Rational, grace: Rational| Moment::new(main, grace);
        let grace_length = Moment::new(r(0, 1), r(1, 16));

        // The score starts before moment zero, which `Performance::process`
        // finds out.
        score.prepare(grace_mom(r(0, 1), r(-1, 16)));
        score.start(COMMON_TIME, default_tempo());
        let voice = Voice::new(&staff, "", None);
        voice.note("d'", grace_length);

        score.prepare(mom(0, 1));
        let c = voice.note("c'", mom(1, 4));

        score.prepare(grace_mom(r(1, 4), r(-1, 8)));
        voice.note("e'", grace_length);
        // Note_performer::process_music: grace notes shorten the previous
        // non-grace note, if it would overlap them.
        c.length_mom.set(score.now() - mom(0, 1));

        // The previous notes are grace notes: nothing to shorten.
        score.prepare(grace_mom(r(1, 4), r(-1, 16)));
        voice.note("f'", grace_length);

        score.prepare(mom(1, 4));
        voice.note("g'", mom(1, 4));

        score.prepare(mom(1, 2));
        voice.note("c''", mom(1, 2));

        score.finish(mom(1, 1));
    });
}

#[test]
fn key_time() {
    check("key-time", |score| {
        let staff = Staff::new(score, "\\new");

        // \time 3/4: beatBase 1/4, beatStructure (1 1 1).
        score.prepare(mom(0, 1));
        score.start((3, 4, 24), default_tempo());
        let voice = Voice::new(&staff, "", None);
        voice.note("d'", mom(1, 4));
        // The Staff context's performers run after those of its Voice
        // contexts, so the key follows the note in the staff.  The track
        // sorts it out.
        staff.key(2, true);

        score.prepare(mom(1, 4));
        voice.note("fis'", mom(1, 4));

        score.prepare(mom(1, 2));
        voice.note("a'", mom(1, 4));

        // \time 6/8: beatBase 1/8 (12 clocks), beatStructure (3 3), so a
        // click every three eighths.
        score.prepare(mom(3, 4));
        voice.note("g'", mom(3, 8));
        staff.key(-2, false);
        score.time_signature(6, 8, 36);

        score.prepare(mom(9, 8));
        voice.note("bes'", mom(3, 8));

        // \time 5/4: beatStructure (2 3) has no common beat but the base.
        score.prepare(mom(3, 2));
        voice.note("c'", mom(1, 1));
        staff.key(0, true);
        score.time_signature(5, 4, 24);

        score.prepare(mom(5, 2));
        voice.note("e'", mom(1, 4));

        score.finish(mom(11, 4));
    });
}

#[test]
fn microtone() {
    check("microtone", |score| {
        let staff = Staff::new(score, "\\new");

        score.prepare(mom(0, 1));
        score.start(COMMON_TIME, default_tempo());
        let voice = Voice::new(&staff, "", None);
        voice.note("c'", mom(1, 4));

        score.prepare(mom(1, 4));
        voice.note("cih'", mom(1, 4));

        score.prepare(mom(1, 2));
        voice.note("eeh'", mom(1, 4));

        score.prepare(mom(3, 4));
        voice.chord("c' gisih'", mom(1, 4));

        score.finish(mom(1, 1));
    });
}

#[test]
fn pedal() {
    check("pedal", |score| {
        let staff = Staff::new(score, "\\new");

        score.prepare(mom(0, 1));
        score.start(COMMON_TIME, default_tempo());
        let voice = Voice::new(&staff, "", None);
        voice.pedal(PedalType::Sustain, START);
        voice.note("c'", mom(1, 4));

        score.prepare(mom(1, 4));
        voice.note("e'", mom(1, 4));

        score.prepare(mom(1, 2));
        voice.pedal(PedalType::Sustain, STOP);
        voice.pedal(PedalType::Sustain, START);
        voice.note("g'", mom(1, 4));

        score.prepare(mom(3, 4));
        voice.pedal(PedalType::Sostenuto, START);
        voice.note("c''", mom(1, 4));

        score.prepare(mom(1, 1));
        voice.pedal(PedalType::Sustain, STOP);
        voice.pedal(PedalType::UnaCorda, START);
        voice.note("c'", mom(1, 2));

        score.prepare(mom(3, 2));
        voice.pedal(PedalType::Sostenuto, STOP);
        voice.pedal(PedalType::UnaCorda, STOP);
        voice.note("e'", mom(1, 2));

        score.finish(mom(2, 1));
    });
}

#[test]
fn velocity() {
    // What `midi-extra-velocity` of the articulations adds up to goes into
    // the note.  The default volume gives 90.
    check("velocity", |score| {
        let staff = Staff::new(score, "\\new");

        score.prepare(mom(0, 1));
        score.start(COMMON_TIME, default_tempo());
        let voice = Voice::new(&staff, "", None);
        // An accent.
        voice.note_with("c'", mom(1, 4), false, 20);

        for (i, (name, extra_velocity)) in
            [("d'", 200), ("e'", -200), ("f'", -91), ("g'", 37), ("a'", 166), ("b'", -90), ("c''", -89)].into_iter().enumerate()
        {
            score.prepare(mom(i as i64 + 1, 4));
            voice.note_with(name, mom(1, 4), false, extra_velocity);
        }

        score.finish(mom(2, 1));
    });
}

#[test]
fn drums_cc() {
    check("drums-cc", |score| {
        let mut flute = Staff::new(score, "flute");
        flute.midi_instrument = Some("flute");
        flute.midi_controls = vec![("midiPanPosition", -0.5), ("midiReverbLevel", 0.3)];
        // performer-init.ly sets midiInstrument for DrumStaff contexts.
        let mut kit = Staff::new(score, "kit");
        kit.midi_instrument = Some("drums");

        score.prepare(mom(0, 1));
        score.start(COMMON_TIME, default_tempo());
        let flute_voice = Voice::new(&flute, "", None);
        flute_voice.note("c''", mom(1, 4));
        let drum_voice = Voice::new(&kit, "", None);
        // Drum_note_performer looks the pitches up in drumPitchTable
        // (midiDrumPitches of ly/drumpitch-init.ly).
        let drum = |pitch: Pitch, length: Moment| drum_voice.announce_note(AudioNote::new(pitch, length, false, Pitch::default(), 0));
        let bassdrum = Pitch::new(-2, 0, r(0, 1));
        let snare = Pitch::new(-2, 2, r(-1, 1));
        let hihat = Pitch::new(-2, 4, r(-1, 2));
        drum(bassdrum, mom(1, 4));

        score.prepare(mom(1, 4));
        flute.set("midiExpression", 0.5);
        flute_voice.note("d''", mom(1, 4));
        drum(snare, mom(1, 8));

        score.prepare(mom(3, 8));
        drum(hihat, mom(1, 8));

        score.prepare(mom(1, 2));
        flute.set("midiPanPosition", 1.0);
        flute.set("midiChorusLevel", 1.0);
        flute.set("midiBalance", 0.0);
        flute_voice.note("e''", mom(1, 2));
        // Drum_note_performer goes through the notes of a chord from the
        // last to the first.
        drum(hihat, mom(1, 2));
        drum(bassdrum, mom(1, 2));

        score.finish(mom(1, 1));
    });
}

#[test]
fn unisons() {
    check("unisons", |score| {
        let plain = Staff::new(score, "plain");
        let mut merged = Staff::new(score, "merged");
        merged.merge_unisons = true;

        // `<< ... \\ ... >>` creates the Voice contexts "1" and "2".  The
        // staff is named after the first one that makes itself heard.
        score.prepare(mom(0, 1));
        score.start(COMMON_TIME, default_tempo());
        let voices: Vec<(Voice, Voice)> =
            [&plain, &merged].into_iter().map(|staff| (Voice::new(staff, "1", None), Voice::new(staff, "2", None))).collect();
        // { c'2 e'4 g'4 | c''1 } and { c'4 e'2 g'8 g'8 | c''2 c''2 }
        type Notes<'n> = &'n [(&'n str, Moment)];
        let steps: [(Moment, Notes, Notes); 7] = [
            (mom(0, 1), &[("c'", mom(1, 2))], &[("c'", mom(1, 4))]),
            (mom(1, 4), &[], &[("e'", mom(1, 2))]),
            (mom(1, 2), &[("e'", mom(1, 4))], &[]),
            (mom(3, 4), &[("g'", mom(1, 4))], &[("g'", mom(1, 8))]),
            (mom(7, 8), &[], &[("g'", mom(1, 8))]),
            (mom(1, 1), &[("c''", mom(1, 1))], &[("c''", mom(1, 2))]),
            (mom(3, 2), &[], &[("c''", mom(1, 2))]),
        ];
        for (i, (when, one, two)) in steps.into_iter().enumerate() {
            if i > 0 {
                score.prepare(when);
            }
            for (voice_one, voice_two) in &voices {
                for &(name, length) in one {
                    voice_one.note(name, length);
                }
                for &(name, length) in two {
                    voice_two.note(name, length);
                }
            }
        }

        score.finish(mom(2, 1));
    });
}

#[test]
fn ports() {
    // With midiChannelMapping = #'voice, every voice of a staff has its
    // own channel, and every track goes to its own port.
    check("ports", |score| {
        let mut one = Staff::new(score, "one");
        one.channel_per_voice = true;
        let mut two = Staff::new(score, "two");
        two.channel_per_voice = true;

        score.prepare(mom(0, 1));
        score.start(COMMON_TIME, default_tempo());
        let a = Voice::new(&one, "a", None);
        a.note("c'", mom(1, 2));
        let b = Voice::new(&one, "b", None);
        b.note("e'", mom(1, 1));
        let voice = Voice::new(&two, "", None);
        voice.note("g'", mom(1, 1));

        score.prepare(mom(1, 2));
        a.note("d'", mom(1, 2));

        score.finish(mom(1, 1));
        // Score_performer::finish
        score.performance.ports.set(true);
    });
}

#[test]
fn lyrics() {
    check("lyrics", |score| {
        let song = Staff::new(score, "song");
        let words = Staff::new(score, "words");

        // \mark \default: the mark performer comes between those for the
        // time signature and the tempo.  Only the first step is special.
        score.prepare(mom(0, 1));
        let bold = apply(lily!("make-bold-markup"), &[Value::str("A")]).expect("markup");
        let sig = AudioTimeSignature::new(r(4, 1), r(4, 1), 24);
        score.start_with(sig, || score.mark(bold), default_tempo());
        let tune = Voice::new(&song, "tune", None);
        tune.note("c'", mom(1, 4));
        words.lyric("do");

        score.prepare(mom(1, 4));
        tune.note("d'", mom(1, 4));
        words.lyric("re~mi");

        score.prepare(mom(1, 2));
        tune.note("e'", mom(1, 2));
        words.lyric("fa");
        score.mark(Value::str("Fine"));

        score.finish(mom(1, 1));
    });
}

/// Two staves with instruments, dynamics and a tempo change; written
/// through `ly:performance-write` with the title as the name.
#[test]
fn two_staves() {
    with_runtime(|| {
        let score = Score::new();
        let mut upper = Staff::new(&score, "upper");
        upper.midi_instrument = Some("violin");
        let mut lower = Staff::new(&score, "lower");
        lower.midi_instrument = Some("cello");
        let default_volume = upper.equalize_volume(AudioSpanDynamic::DEFAULT_VOLUME);

        // \tempo 4 = 90 sets tempoWholesPerMinute before the first step.
        score.prepare(mom(0, 1));
        score.start(COMMON_TIME, r(90, 4));
        let upper_voice = Voice::new(&upper, "", Some("p"));
        upper_voice.note("c''", mom(1, 4));
        let lower_voice = Voice::new(&lower, "", Some("mf"));
        lower_voice.note("c", mom(1, 2));

        // \< starts a span whose volumes are known only when it ends; until
        // then it has the default volume.
        score.prepare(mom(1, 4));
        let p = upper_voice.start_span(default_volume);
        let crescendo = upper_voice.dynamic.get();
        upper_voice.note("d''", mom(1, 4));

        score.prepare(mom(1, 2));
        upper_voice.note("e''", mom(1, 4));
        lower_voice.note("g,", mom(1, 2));

        score.prepare(mom(3, 4));
        upper_voice.note("f''", mom(1, 4));

        // \f ends the crescendo.  Dynamic_performer::finish_queued_spans
        // now sets the volumes of the spans since the last absolute
        // dynamic: the crescendo gets the whole gain.
        score.prepare(mom(1, 1));
        score.tempo(r(120, 4));
        let f_volume = upper.equalize_volume(absolute_volume("f"));
        upper_voice.start_span(f_volume);
        p.set_volume(p.get_start_volume(), p.get_start_volume());
        let gain = f_volume - p.get_start_volume();
        crescendo.set_volume(p.get_start_volume(), p.get_start_volume() + gain * (crescendo.get_duration() / crescendo.get_duration()));
        upper_voice.note("g''", mom(1, 2));
        lower_voice.note("c", mom(1, 4));

        score.prepare(mom(5, 4));
        lower_voice.note("e", mom(1, 4));

        score.prepare(mom(3, 2));
        let f = upper_voice.start_span(default_volume);
        let decrescendo = upper_voice.dynamic.get();
        upper_voice.note("e''", mom(1, 2));
        lower_voice.note("g", mom(1, 4));

        score.prepare(mom(7, 4));
        lower_voice.note("e", mom(1, 4));

        score.prepare(mom(2, 1));
        let pp_volume = upper.equalize_volume(absolute_volume("pp"));
        upper_voice.start_span(pp_volume);
        f.set_volume(f_volume, f_volume);
        let gain = pp_volume - f_volume;
        decrescendo.set_volume(f_volume, f_volume + gain * (decrescendo.get_duration() / decrescendo.get_duration()));
        upper_voice.note("c''", mom(1, 1));
        lower_voice.note("c", mom(1, 1));

        score.finish(mom(3, 1));

        // Book::process_score adds the \header blocks.
        let performance = score.performance.value();
        let header = ly_module::make_module();
        module::module_define(header, intern("title"), Value::str("Two Staves"));
        score.performance.push_header(header);
        let headers = apply(module::core_ref("ly:performance-headers"), &[performance]).expect("ly:performance-headers");
        assert_eq!(headers.list_to_vec().expect("list of headers"), [header]);
        assert!(as_music_output(performance).is_some());
        assert_eq!(apply(module::core_ref("ly:music-output?"), &[performance]), Ok(Value::TRUE));

        // write-performances-midis takes the name from the title.
        let written =
            apply(module::core_ref("ly:performance-write"), &[performance, Value::str("two-staves.midi"), Value::str("Two Staves")]);
        if written.is_err() {
            panic!("{}", lilypot_scheme::report_error());
        }
        assert_same_bytes("two-staves", "two-staves.midi");
    });
}

/// One event of a voice: the pitches of a rest, note or chord and how long
/// it lasts, in sixteenth notes.
type VoiceEvent = (Vec<&'static str>, i64);

/// Three voices of pseudo-random notes, chords and rests from few pitches,
/// so that there are plenty of unisons: notes that start together, notes
/// that start while another voice holds the pitch, and notes that stop at
/// the same time.
fn stress_voices() -> Vec<Vec<VoiceEvent>> {
    const PITCHES: [&str; 5] = ["c'", "d'", "e'", "f'", "g'"];
    const LENGTHS: [i64; 5] = [1, 2, 3, 4, 8];
    let mut state: u64 = 2026;
    let mut random = |bound: u64| {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((state >> 33) % bound) as usize
    };
    (0..3)
        .map(|_| {
            (0..40)
                .map(|_| {
                    // One rest in eight; otherwise one to three pitches.
                    let count = if random(8) == 0 { 0 } else { 1 + random(3) };
                    let first = random(PITCHES.len() as u64);
                    let pitches = (0..count).map(|i| PITCHES[(first + 2 * i) % PITCHES.len()]).collect();
                    (pitches, LENGTHS[random(LENGTHS.len() as u64)])
                })
                .collect()
        })
        .collect()
}

/// The score of `stress_voices` in LilyPond's language: the voices in a
/// staff that keeps unisons apart and in one that merges them.
fn stress_ly(voices: &[Vec<VoiceEvent>]) -> String {
    let mut music = String::new();
    for (voice, id) in voices.iter().zip(["a", "b", "c"]) {
        music.push_str(&format!("      \\new Voice = \"{id}\" {{"));
        for (pitches, length) in voice {
            let duration = match length {
                1 => "16",
                2 => "8",
                3 => "8.",
                4 => "4",
                _ => "2",
            };
            music.push(' ');
            match pitches.as_slice() {
                [] => music.push('r'),
                [pitch] => music.push_str(pitch),
                chord => music.push_str(&format!("<{}>", chord.join(" "))),
            }
            music.push_str(duration);
        }
        music.push_str(" }\n");
    }
    format!(
        "\\version \"2.26.0\"\n\\score {{\n  <<\n    \\new Staff = \"plain\" <<\n{music}    >>\n    \
         \\new Staff = \"merged\" \\with {{ midiMergeUnisons = ##t }} <<\n{music}    >>\n  >>\n  \\midi {{ }}\n}}\n"
    )
}

#[test]
fn stress() {
    let voices = stress_voices();
    // The fixture must be the score that is built here.  To renew it, put
    // the expected text into the file and run LilyPond on it.
    let ly = std::fs::read_to_string(fixture("stress").with_extension("ly")).expect("stress.ly");
    assert_eq!(ly, stress_ly(&voices));

    check("stress", move |score| {
        let plain = Staff::new(score, "plain");
        let mut merged = Staff::new(score, "merged");
        merged.merge_unisons = true;

        // When (in sixteenth notes) the events of each voice start.
        let starts: Vec<Vec<i64>> = voices
            .iter()
            .map(|voice| {
                voice
                    .iter()
                    .scan(0, |now, (_, length)| {
                        let start = *now;
                        *now += length;
                        Some(start)
                    })
                    .collect()
            })
            .collect();
        let end = voices.iter().map(|voice| voice.iter().map(|(_, length)| length).sum::<i64>()).max().expect("voices");
        let mut steps: Vec<i64> = starts.concat();
        steps.sort_unstable();
        steps.dedup();

        let mut staff_voices: Vec<Vec<Voice>> = Vec::new();
        for when in steps {
            score.prepare(mom(when, 16));
            if when == 0 {
                score.start(COMMON_TIME, default_tempo());
                // All voices exist from the start, also those that rest.
                staff_voices =
                    [&plain, &merged].into_iter().map(|staff| ["a", "b", "c"].map(|id| Voice::new(staff, id, None)).into()).collect();
            }
            // The contexts take their turns in the order of the score.
            for staff in &staff_voices {
                for (voice, (events, starts)) in staff.iter().zip(voices.iter().zip(&starts)) {
                    if let Ok(i) = starts.binary_search(&when) {
                        let (pitches, length) = &events[i];
                        for pitch in pitches {
                            voice.note(pitch, mom(*length, 16));
                        }
                    }
                }
            }
        }

        score.finish(mom(end, 16));
    });
}

/// A performance without staves (everything skipped) writes no file.
#[test]
fn no_tracks() {
    with_runtime(|| {
        let performance = Performance::new(false);
        performance.process().expect("Performance::process");
        warn::expect_warning("cannot create a zero-track MIDI file; skipping `no-tracks.midi'");
        assert!(performance.write_output("no-tracks.midi", "").is_ok());
        assert!(!Path::new("no-tracks.midi").exists());
    });
}
