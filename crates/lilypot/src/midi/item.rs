//! MIDI events: the bytes each audio item becomes (lily/midi-item.cc).
//!
//! Upstream allocates one `Midi_item` object per event and shares pointers
//! to it between the walker, its queue of sounding notes and the track.
//! The objects are never modified once they are shared, so here they are
//! plain values that get copied.  `MidiItem` stands in for `Midi_item *`;
//! a `dynamic_cast` is a match on it.

use lilypot_scheme::{R, apply, intern};

use crate::duration::intlog2;
use crate::geometry::LEFT;
use crate::input::Input;
use crate::lily;
use crate::rational::Rational;
use crate::scm::to_i32;

use super::audio::{
    AudioControlChange, AudioInstrument, AudioItemRef, AudioKey, AudioNote, AudioPianoPedal, AudioTempo, AudioText, AudioTimeSignature,
    PedalType, located_warning,
};
use super::be_u24;

const PITCH_WHEEL_CENTER: i32 = 0x2000;
const PITCH_WHEEL_SEMITONE: i32 = 0x1000;

/// A number in MIDI's variable-length encoding: seven bits per byte, most
/// significant first, with the high bit set on all bytes but the last.
pub fn int2midi_varint_string(i: i32) -> Vec<u8> {
    let mut i = i;
    let mut buffer = i & 0x7f;
    loop {
        i >>= 7;
        if i <= 0 {
            break;
        }
        buffer <<= 8;
        buffer |= 0x80;
        buffer += i & 0x7f;
    }
    let mut str = Vec::new();
    loop {
        str.push(buffer as u8);
        if buffer & 0x80 != 0 {
            buffer >>= 8;
        } else {
            break;
        }
    }
    str
}

/// Any piece of MIDI information.
#[derive(Clone, Copy)]
pub enum MidiItem {
    EndOfTrack(MidiEndOfTrack),
    Duration(MidiDuration),
    ControlChange(MidiControlChange),
    Instrument(MidiInstrument),
    Key(MidiKey),
    TimeSignature(MidiTimeSignature),
    Note(MidiNote),
    NoteOff(MidiNoteOff),
    Text(MidiText),
    PianoPedal(MidiPianoPedal),
    Tempo(MidiTempo),
}

impl MidiItem {
    /// The MIDI event for an audio item; none for an instrument without a
    /// name.
    pub fn get_midi(a: AudioItemRef) -> Option<MidiItem> {
        match a {
            AudioItemRef::Key(i) => Some(MidiItem::Key(MidiKey::new(i))),
            AudioItemRef::Instrument(i) => {
                if i.str.borrow().is_empty() {
                    None
                } else {
                    Some(MidiItem::Instrument(MidiInstrument::new(i)))
                }
            }
            AudioItemRef::Note(i) => Some(MidiItem::Note(MidiNote::new(i))),
            AudioItemRef::PianoPedal(i) => Some(MidiItem::PianoPedal(MidiPianoPedal::new(i))),
            AudioItemRef::Tempo(i) => Some(MidiItem::Tempo(MidiTempo::new(i))),
            AudioItemRef::TimeSignature(i) => Some(MidiItem::TimeSignature(MidiTimeSignature::new(i))),
            AudioItemRef::Text(i) => Some(MidiItem::Text(MidiText::new(i))),
            AudioItemRef::ControlChange(i) => Some(MidiItem::ControlChange(MidiControlChange::new(i))),
        }
    }

    /// The name of the item's class.
    pub fn name(&self) -> &'static str {
        match self {
            MidiItem::EndOfTrack(_) => "Midi_end_of_track",
            MidiItem::Duration(_) => "Midi_duration",
            MidiItem::ControlChange(_) => "Midi_control_change",
            MidiItem::Instrument(_) => "Midi_instrument",
            MidiItem::Key(_) => "Midi_key",
            MidiItem::TimeSignature(_) => "Midi_time_signature",
            MidiItem::Note(_) => "Midi_note",
            MidiItem::NoteOff(_) => "Midi_note_off",
            MidiItem::Text(_) => "Midi_text",
            MidiItem::PianoPedal(_) => "Midi_piano_pedal",
            MidiItem::Tempo(_) => "Midi_tempo",
        }
    }

    /// The audio item this event renders, which locates diagnostics.
    pub fn audio(&self) -> Option<AudioItemRef> {
        match self {
            MidiItem::EndOfTrack(_) | MidiItem::Duration(_) => None,
            MidiItem::ControlChange(m) => Some(m.audio.into()),
            MidiItem::Instrument(m) => Some(m.audio.into()),
            MidiItem::Key(m) => Some(m.audio.into()),
            MidiItem::TimeSignature(m) => Some(m.audio.into()),
            MidiItem::Note(m) => Some(m.audio.into()),
            MidiItem::NoteOff(m) => Some(m.note.audio.into()),
            MidiItem::Text(m) => Some(m.audio.into()),
            MidiItem::PianoPedal(m) => Some(m.audio.into()),
            MidiItem::Tempo(m) => Some(m.audio.into()),
        }
    }

    pub fn origin(&self) -> Option<Input> {
        self.audio().and_then(AudioItemRef::origin)
    }

    /// `dynamic_cast<Midi_note *>`: the start or the end of a note.
    pub fn is_note(&self) -> bool {
        matches!(self, MidiItem::Note(_) | MidiItem::NoteOff(_))
    }

    /// `dynamic_cast<Midi_note_off *>`.
    pub fn is_note_off(&self) -> bool {
        matches!(self, MidiItem::NoteOff(_))
    }

    /// `dynamic_cast<Midi_channel_item *>`: the channel of an event that
    /// has one.
    pub fn channel_mut(&mut self) -> Option<&mut i32> {
        match self {
            MidiItem::ControlChange(m) => Some(&mut m.channel),
            MidiItem::Instrument(m) => Some(&mut m.channel),
            MidiItem::Note(m) => Some(&mut m.channel),
            MidiItem::NoteOff(m) => Some(&mut m.note.channel),
            MidiItem::PianoPedal(m) => Some(&mut m.channel),
            _ => None,
        }
    }

    /// The bytes of the event, without its delta time (upstream's
    /// `to_string`).
    pub fn to_bytes(&self) -> R<Vec<u8>> {
        Ok(match self {
            MidiItem::EndOfTrack(m) => m.to_bytes(),
            MidiItem::Duration(m) => m.to_bytes(),
            MidiItem::ControlChange(m) => m.to_bytes(),
            MidiItem::Instrument(m) => m.to_bytes()?,
            MidiItem::Key(m) => m.to_bytes(),
            MidiItem::TimeSignature(m) => m.to_bytes(),
            MidiItem::Note(m) => m.to_bytes(),
            MidiItem::NoteOff(m) => m.to_bytes(),
            MidiItem::Text(m) => m.to_bytes(),
            MidiItem::PianoPedal(m) => m.to_bytes(),
            MidiItem::Tempo(m) => m.to_bytes(),
        })
    }
}

#[derive(Clone, Copy, Default)]
pub struct MidiEndOfTrack;

impl MidiEndOfTrack {
    pub fn to_bytes(&self) -> Vec<u8> {
        // The zero is the length of the (empty) meta event data.
        vec![0xff, 0x2f, 0x00]
    }
}

/// Not used; upstream leaves this class abstract.
#[derive(Clone, Copy)]
pub struct MidiDuration {
    pub seconds: f64,
}

impl MidiDuration {
    pub fn new(seconds_f: f64) -> MidiDuration {
        MidiDuration { seconds: seconds_f }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        format!("<duration: {:.6}>", self.seconds).into_bytes()
    }
}

/// MIDI control change.
#[derive(Clone, Copy)]
pub struct MidiControlChange {
    pub channel: i32,
    pub audio: &'static AudioControlChange,
}

impl MidiControlChange {
    pub fn new(ai: &'static AudioControlChange) -> MidiControlChange {
        MidiControlChange { channel: ai.item.channel.get(), audio: ai }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        vec![(0xb0 + self.channel) as u8, self.audio.control as u8, self.audio.value as u8]
    }
}

/// Change instrument event.
#[derive(Clone, Copy)]
pub struct MidiInstrument {
    pub channel: i32,
    pub audio: &'static AudioInstrument,
}

impl MidiInstrument {
    pub fn new(a: &'static AudioInstrument) -> MidiInstrument {
        // Upstream applies C's tolower to each byte.  What that does to
        // the bytes of non-ASCII characters depends on the locale; here
        // they are left alone.
        a.str.borrow_mut().make_ascii_lowercase();
        MidiInstrument { channel: a.item.channel.get(), audio: a }
    }

    pub fn to_bytes(&self) -> R<Vec<u8>> {
        let mut program_byte = 0u8;
        let name = self.audio.str.borrow().clone();
        let program = apply(lily!("midi-program"), &[intern(&name)])?;
        if program.is_true() {
            program_byte = to_i32(program) as u8;
        } else {
            located_warning(self.audio.item.element().origin(), &format!("no such MIDI instrument: `{name}'"));
        }
        Ok(vec![(0xc0 + self.channel) as u8, program_byte])
    }
}

#[derive(Clone, Copy)]
pub struct MidiKey {
    pub audio: &'static AudioKey,
}

impl MidiKey {
    pub fn new(a: &'static AudioKey) -> MidiKey {
        MidiKey { audio: a }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        vec![0xff, 0x59, 0x02, (self.audio.accidentals & 0xff) as u8, !self.audio.major as u8]
    }
}

#[derive(Clone, Copy)]
pub struct MidiTimeSignature {
    pub audio: &'static AudioTimeSignature,
}

impl MidiTimeSignature {
    pub fn new(a: &'static AudioTimeSignature) -> MidiTimeSignature {
        MidiTimeSignature { audio: a }
    }

    /// Empty if MIDI cannot express the time signature.  The event then
    /// consists of its delta time only, which corrupts the track; upstream
    /// does the same.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut warned = false;
        let mut warn_unsupported = || {
            if !warned {
                warned = true;
                located_warning(
                    self.audio.item.element().origin(),
                    &format!("Unsupported MIDI time signature: ({})/({})", self.audio.num, self.audio.den),
                );
            }
        };

        let mut num = self.audio.num;
        if !num.is_finite() || num < Rational::ZERO {
            warn_unsupported();
            return Vec::new();
        }

        let mut den = self.audio.den;
        if !den.is_finite() || den <= Rational::ZERO {
            warn_unsupported();
            return Vec::new();
        }

        // Out of range signals unsupported.
        let mut midi_dlog: i32 = 0x100;
        for _ in 0..2 {
            if num.denominator() == 1 {
                let dlog = intlog2(den.numerator());
                if den.numerator() == 1i64 << dlog {
                    // e.g., 4/4, which can be encoded without loss;
                    // or 4/(1/2), which this converts to 8/1;
                    // or 2/(8/3), which this converts to 6/8
                    if dlog <= 0xff {
                        let new_num = num * Rational::from(den.denominator());
                        if new_num <= Rational::from(0xff) {
                            num = new_num;
                            midi_dlog = dlog;
                            break;
                        }
                    }
                }
            }

            // Reduce the time signature the easy way and try one more
            // time.  This should allow encoding some weird time signatures
            // to measure-length equivalents, e.g., 9/12 as 3/4.
            num /= den;
            den = Rational::from(num.denominator());
            num = Rational::from(num.numerator());
        }

        // Couldn't find a way to preserve the measure length.
        if midi_dlog > 0xff {
            // num and den are integers as a result of the loop above.  Keep
            // the powers of two in the denominator and throw away other
            // factors.  This multiplies the measure length in the MIDI
            // file, so it will on occasion be not horrible: when the
            // notated number of measures in notated time signature matches
            // the factor we have discarded.  This seems unlikely.
            warn_unsupported();
            midi_dlog = intlog2(den.numerator());
        }

        if num.numerator() > 0xff || midi_dlog > 0xff {
            warn_unsupported();
            return Vec::new();
        }

        vec![0xff, 0x58, 0x04, (num.numerator() & 0xff) as u8, (midi_dlog & 0xff) as u8, (self.audio.beat_base_clocks & 0xff) as u8, 0x08]
    }
}

/// The start of a note.
#[derive(Clone, Copy)]
pub struct MidiNote {
    pub channel: i32,
    pub audio: &'static AudioNote,
    /// 0-127.
    pub velocity: u8,
}

impl MidiNote {
    pub const C0_PITCH: i32 = 60;

    pub fn new(a: &'static AudioNote) -> MidiNote {
        let volume = match a.dynamic.get() {
            Some(dynamic) => dynamic.get_volume(a.item.column().when()) * 127.0,
            None => 90.0,
        };
        // Upstream converts this sum straight to uint8_t before clamping
        // it, which is undefined outside 0-255.  This is what the reference
        // build (clang, arm64) makes of it: every sum outside 0-127 becomes
        // full velocity, also a negative one.
        let velocity = (volume + f64::from(a.extra_velocity)) as i32;
        let velocity = if (0..0x7f).contains(&velocity) { velocity as u8 } else { 0x7f };
        MidiNote { channel: a.item.channel.get(), audio: a, velocity }
    }

    /// How far the pitch is from its semitone, in units of the pitch wheel.
    pub fn get_fine_tuning(&self) -> i32 {
        let mut tune = (self.audio.pitch.tone_pitch() + self.audio.transposing.tone_pitch()) * Rational::from(2);
        tune -= Rational::from(self.get_semitone_pitch());
        tune *= Rational::from(PITCH_WHEEL_SEMITONE);
        tune.to_f64() as i32
    }

    /// The nearest semitone, counted from middle C.
    pub fn get_semitone_pitch(&self) -> i32 {
        let tune = ((self.audio.pitch.tone_pitch() + self.audio.transposing.tone_pitch()) * Rational::from(2)).to_f64();
        tune.round_ties_even() as i32
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let status_byte = (0x90 + self.channel) as u8;
        let mut str = Vec::new();

        // A microtone is played by bending the pitch of the whole channel
        // right before the note starts.
        if self.get_fine_tuning() != 0 {
            let finetune = PITCH_WHEEL_CENTER + self.get_fine_tuning();

            str.push((0xe0 + self.channel) as u8);
            str.push((finetune & 0x7f) as u8);
            str.push((finetune >> 7) as u8);
            // The delta time of the note-on event.
            str.push(0x00);
        }

        str.push(status_byte);
        str.push((self.get_semitone_pitch() + Self::C0_PITCH) as u8);
        str.push(self.velocity);
        str
    }
}

/// The end of a note.
#[derive(Clone, Copy)]
pub struct MidiNoteOff {
    /// The base class part.
    pub note: MidiNote,
    /// The start of the note.
    pub on: MidiNote,
}

impl MidiNoteOff {
    pub fn new(n: &MidiNote) -> MidiNoteOff {
        // The base class constructor computes the velocity (and reports
        // problems with the dynamics) a second time.
        let mut note = MidiNote::new(n.audio);
        note.channel = n.channel;
        // use note_on with velocity=0 instead of note_off
        note.velocity = 0;
        MidiNoteOff { note, on: *n }
    }

    pub fn get_semitone_pitch(&self) -> i32 {
        self.note.get_semitone_pitch()
    }

    pub fn get_fine_tuning(&self) -> i32 {
        self.note.get_fine_tuning()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let status_byte = (0x90 + self.note.channel) as u8;
        let mut str = vec![status_byte, (self.get_semitone_pitch() + MidiNote::C0_PITCH) as u8, self.note.velocity];

        if self.get_fine_tuning() != 0 {
            // Move pitch wheel back to the central position.
            str.push(0x00);
            str.push((0xe0 + self.note.channel) as u8);
            str.push((PITCH_WHEEL_CENTER & 0x7f) as u8);
            str.push((PITCH_WHEEL_CENTER >> 7) as u8);
        }
        str
    }
}

#[derive(Clone, Copy)]
pub struct MidiText {
    pub audio: &'static AudioText,
}

impl MidiText {
    pub fn new(a: &'static AudioText) -> MidiText {
        MidiText { audio: a }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let text = self.audio.text_string.borrow();
        let mut str = vec![0xff, self.audio.type_ as u8];
        str.extend(int2midi_varint_string(text.len() as i32));
        str.extend(text.as_bytes());
        str
    }
}

#[derive(Clone, Copy)]
pub struct MidiPianoPedal {
    pub channel: i32,
    pub audio: &'static AudioPianoPedal,
}

impl MidiPianoPedal {
    pub fn new(a: &'static AudioPianoPedal) -> MidiPianoPedal {
        MidiPianoPedal { channel: a.item.channel.get(), audio: a }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let status_byte = (0xb0 + self.channel) as u8;
        let controller = match self.audio.type_ {
            PedalType::Sostenuto => 0x42,
            PedalType::Sustain => 0x40,
            PedalType::UnaCorda => 0x43,
        };
        let pedal = if self.audio.dir == LEFT { 0x7f } else { 0 };
        vec![status_byte, controller, pedal]
    }
}

#[derive(Clone, Copy)]
pub struct MidiTempo {
    pub audio: &'static AudioTempo,
}

impl MidiTempo {
    pub fn new(a: &'static AudioTempo) -> MidiTempo {
        MidiTempo { audio: a }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        // I don't see any statement in the MIDI spec about what 0 might do.
        // I assume it could cause trouble. [DE]
        const MIN_US_PER_Q: i64 = 1;
        const MAX_US_PER_Q: i64 = 0xff_ffff;
        let us_per_min = Rational::from(60_000_000i64);
        let wholes_per_minute = self.audio.wholes_per_minute;
        let mut us_per_q = (us_per_min / (wholes_per_minute * Rational::from(4))).trunc_int();
        if !(MIN_US_PER_Q..=MAX_US_PER_Q).contains(&us_per_q) {
            us_per_q = us_per_q.clamp(MIN_US_PER_Q, MAX_US_PER_Q);
            located_warning(self.audio.item.element().origin(), &format!("Unsupported MIDI tempo (wholes/minute): {wholes_per_minute}"));
        }
        let mut str = vec![0xff, 0x51, 0x03];
        str.extend(be_u24(us_per_q as u32));
        str
    }
}
