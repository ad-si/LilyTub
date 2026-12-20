//! What performers produce: audio items (notes, tempo and key changes,
//! pedals, ...) grouped by time into columns and by MIDI track into staves
//! (lily/audio-element.cc, lily/audio-item.cc, lily/audio-column.cc,
//! lily/audio-staff.cc).
//!
//! Upstream links these objects with raw pointers and has `Performance`
//! own them.  Here they live in the never-collected heap and refer to each
//! other with `&'static` references.  The class hierarchy becomes one
//! struct per concrete class, each embedding the data of its base class
//! (`AudioItem` or `AudioElement`), plus two enums that stand in for
//! pointers to the base classes: `AudioItemRef` for `Audio_item *` and
//! `AudioElementRef` for `Audio_element *`.  A `dynamic_cast` is a match
//! on those enums.

use std::cell::{Cell, RefCell};
use std::fmt;

use lilytub_scheme::{R, Value, apply, heap};

use crate::geometry::Direction;
use crate::input::Input;
use crate::lily;
use crate::misc::contract;
use crate::moment::Moment;
use crate::parser::support::is_markup;
use crate::pitch::Pitch;
use crate::prob::Prob;
use crate::rational::Rational;
use crate::warn;

use super::chunk::MidiTrack;
use super::stream::MidiStream;
use super::walker::MidiWalker;

pub use crate::geometry::{START, STOP};

/// printf's `%f`.
fn fmt_f(x: f64) -> String {
  if x.is_nan() {
    "nan".to_owned()
  } else if x.is_infinite() {
    if x < 0.0 { "-inf" } else { "inf" }.to_owned()
  } else {
    format!("{x:.6}")
  }
}

/// `Diagnostics::warning`: located if an origin is known.
pub(super) fn located_warning(origin: Option<Input>, s: &str) {
  match origin {
    Some(input) => input.warning(s),
    None => warn::warning(s, ""),
  }
}

// ---- Audio_element -------------------------------------------------------

/// The data of the base class `Audio_element`: the event that caused the
/// element, which locates diagnostics.
#[derive(Default)]
pub struct AudioElement {
  cause: Cell<Option<&'static Prob>>,
}

impl AudioElement {
  pub fn cause(&self) -> Option<&'static Prob> {
    self.cause.get()
  }

  /// Only `Performance::add_element` sets the cause.
  pub(super) fn set_cause(&self, cause: Option<&'static Prob>) {
    self.cause.set(cause);
  }

  pub fn origin(&self) -> Option<Input> {
    self.cause.get().map(|cause| cause.origin())
  }

  pub fn warning(&self, s: &str) {
    located_warning(self.origin(), s);
  }

  pub fn programming_error(&self, s: &str) {
    match self.origin() {
      Some(input) => input.programming_error(s),
      None => warn::programming_error(s, ""),
    }
  }
}

/// `Audio_element *`: a reference to an audio element of any class.
#[derive(Clone, Copy)]
pub enum AudioElementRef {
  Item(AudioItemRef),
  SpanDynamic(&'static AudioSpanDynamic),
  Column(&'static AudioColumn),
  Staff(&'static AudioStaff),
}

impl AudioElementRef {
  pub fn element(self) -> &'static AudioElement {
    match self {
      AudioElementRef::Item(i) => &i.item().element,
      AudioElementRef::SpanDynamic(d) => &d.element,
      AudioElementRef::Column(c) => &c.element,
      AudioElementRef::Staff(s) => &s.element,
    }
  }

  /// `dynamic_cast<Audio_item *>`.
  pub fn as_item(self) -> Option<AudioItemRef> {
    match self {
      AudioElementRef::Item(i) => Some(i),
      _ => None,
    }
  }

  /// `dynamic_cast<Audio_staff *>`.
  pub fn as_staff(self) -> Option<&'static AudioStaff> {
    match self {
      AudioElementRef::Staff(s) => Some(s),
      _ => None,
    }
  }

  /// The name of the element's class.
  pub fn name(self) -> &'static str {
    match self {
      AudioElementRef::Item(i) => i.name(),
      AudioElementRef::SpanDynamic(_) => "Audio_span_dynamic",
      AudioElementRef::Column(_) => "Audio_column",
      AudioElementRef::Staff(s) if s.is_control_track() => {
        "Audio_control_track_staff"
      }
      AudioElementRef::Staff(_) => "Audio_staff",
    }
  }
}

impl From<AudioItemRef> for AudioElementRef {
  fn from(i: AudioItemRef) -> AudioElementRef {
    AudioElementRef::Item(i)
  }
}

impl From<&'static AudioSpanDynamic> for AudioElementRef {
  fn from(d: &'static AudioSpanDynamic) -> AudioElementRef {
    AudioElementRef::SpanDynamic(d)
  }
}

impl From<&'static AudioColumn> for AudioElementRef {
  fn from(c: &'static AudioColumn) -> AudioElementRef {
    AudioElementRef::Column(c)
  }
}

impl From<&'static AudioStaff> for AudioElementRef {
  fn from(s: &'static AudioStaff) -> AudioElementRef {
    AudioElementRef::Staff(s)
  }
}

// ---- Audio_item ----------------------------------------------------------

/// The data of the base class `Audio_item`: the column (moment) the item
/// belongs to and its MIDI channel.
pub struct AudioItem {
  element: AudioElement,
  audio_column: Cell<Option<&'static AudioColumn>>,
  pub channel: Cell<i32>,
}

impl AudioItem {
  fn new() -> AudioItem {
    AudioItem {
      element: AudioElement::default(),
      audio_column: Cell::new(None),
      channel: Cell::new(0),
    }
  }

  pub fn element(&self) -> &AudioElement {
    &self.element
  }

  pub fn get_column(&self) -> Option<&'static AudioColumn> {
    self.audio_column.get()
  }

  /// The column, for code that upstream dereferences without a check.
  pub(super) fn column(&self) -> &'static AudioColumn {
    self
      .audio_column
      .get()
      .expect("audio item without a column")
  }
}

/// `Audio_item *`: a reference to an audio item of any class.
#[derive(Clone, Copy)]
pub enum AudioItemRef {
  Key(&'static AudioKey),
  Instrument(&'static AudioInstrument),
  Note(&'static AudioNote),
  PianoPedal(&'static AudioPianoPedal),
  Text(&'static AudioText),
  Tempo(&'static AudioTempo),
  TimeSignature(&'static AudioTimeSignature),
  ControlChange(&'static AudioControlChange),
}

impl AudioItemRef {
  /// The base class part of the item.
  pub fn item(self) -> &'static AudioItem {
    match self {
      AudioItemRef::Key(i) => &i.item,
      AudioItemRef::Instrument(i) => &i.item,
      AudioItemRef::Note(i) => &i.item,
      AudioItemRef::PianoPedal(i) => &i.item,
      AudioItemRef::Text(i) => &i.item,
      AudioItemRef::Tempo(i) => &i.item,
      AudioItemRef::TimeSignature(i) => &i.item,
      AudioItemRef::ControlChange(i) => &i.item,
    }
  }

  pub fn get_column(self) -> Option<&'static AudioColumn> {
    self.item().get_column()
  }

  pub fn origin(self) -> Option<Input> {
    self.item().element.origin()
  }

  /// When the item starts to sound: at its column, but for a note of a
  /// rolled chord (see [`AudioNote::start_delay`]).  Not upstream.
  pub fn start(self) -> Moment {
    let when = self.item().column().when();
    match self {
      AudioItemRef::Note(n) => when + n.start_delay.get(),
      _ => when,
    }
  }

  /// [`Self::start`] in MIDI ticks.
  pub fn start_ticks(self) -> i32 {
    moment_to_ticks(self.start())
  }

  /// The name of the item's class.
  pub fn name(self) -> &'static str {
    match self {
      AudioItemRef::Key(_) => "Audio_key",
      AudioItemRef::Instrument(_) => "Audio_instrument",
      AudioItemRef::Note(_) => "Audio_note",
      AudioItemRef::PianoPedal(_) => "Audio_piano_pedal",
      AudioItemRef::Text(_) => "Audio_text",
      AudioItemRef::Tempo(_) => "Audio_tempo",
      AudioItemRef::TimeSignature(_) => "Audio_time_signature",
      AudioItemRef::ControlChange(_) => "Audio_control_change",
    }
  }

  /// `dynamic_cast<Audio_note *>`.
  pub fn as_note(self) -> Option<&'static AudioNote> {
    match self {
      AudioItemRef::Note(n) => Some(n),
      _ => None,
    }
  }

  /// `dynamic_cast<Audio_text *>`.
  pub fn as_text(self) -> Option<&'static AudioText> {
    match self {
      AudioItemRef::Text(t) => Some(t),
      _ => None,
    }
  }
}

macro_rules! audio_item_class {
  ($class:ident, $variant:ident) => {
    impl From<&'static $class> for AudioItemRef {
      fn from(i: &'static $class) -> AudioItemRef {
        AudioItemRef::$variant(i)
      }
    }

    impl From<&'static $class> for AudioElementRef {
      fn from(i: &'static $class) -> AudioElementRef {
        AudioElementRef::Item(AudioItemRef::$variant(i))
      }
    }
  };
}

audio_item_class!(AudioKey, Key);
audio_item_class!(AudioInstrument, Instrument);
audio_item_class!(AudioNote, Note);
audio_item_class!(AudioPianoPedal, PianoPedal);
audio_item_class!(AudioText, Text);
audio_item_class!(AudioTempo, Tempo);
audio_item_class!(AudioTimeSignature, TimeSignature);
audio_item_class!(AudioControlChange, ControlChange);

// ---- Audio_span_dynamic --------------------------------------------------

/// A stretch of time with a constant or linearly changing volume.
///
/// The span is open at its end: the volume grows or diminishes toward a
/// target, but whether it reaches it depends on the next span in the
/// performance.  For example, a crescendo notated as mf < p is represented
/// as [mf < x) [p ...), i.e. growth to some volume louder than mf followed
/// by an abrupt change to p.
pub struct AudioSpanDynamic {
  element: AudioElement,
  start_moment: Moment,
  start_volume: Cell<f64>,
  /// Target moment minus start moment.
  duration: Cell<f64>,
  /// Target volume minus start volume.
  gain: Cell<f64>,
}

impl AudioSpanDynamic {
  pub const MINIMUM_VOLUME: f64 = 0.0;
  pub const MAXIMUM_VOLUME: f64 = 1.0;
  pub const DEFAULT_VOLUME: f64 = 90.0 / 127.0;

  pub fn new(mom: Moment, volume: f64) -> &'static AudioSpanDynamic {
    let dynamic = heap::alloc(AudioSpanDynamic {
      element: AudioElement::default(),
      start_moment: mom,
      start_volume: Cell::new(0.0),
      duration: Cell::new(0.0),
      gain: Cell::new(0.0),
    });
    dynamic.set_volume(volume, volume);
    dynamic
  }

  pub fn element(&self) -> &AudioElement {
    &self.element
  }

  pub fn get_start_moment(&self) -> Moment {
    self.start_moment
  }

  pub fn get_start_volume(&self) -> f64 {
    self.start_volume.get()
  }

  pub fn get_duration(&self) -> f64 {
    self.duration.get()
  }

  pub fn set_end_moment(&self, mom: Moment) {
    let mut mom = mom;
    if mom < self.start_moment {
      self.element.programming_error(&format!(
        "end moment ({mom}) < start moment ({})",
        self.start_moment
      ));
      mom = self.start_moment;
    }
    self.duration.set(moment_to_real(mom - self.start_moment));
  }

  pub fn set_volume(&self, start: f64, target: f64) {
    let (mut start, mut target) = (start, target);
    // Not-a-number is invalid too (upstream tests `!(start >= 0)`).
    if start < 0.0 || start.is_nan() {
      self
        .element
        .programming_error(&format!("invalid start volume: {}", fmt_f(start)));
      start = Self::DEFAULT_VOLUME;
    }
    if target < 0.0 || target.is_nan() {
      self.element.programming_error(&format!(
        "invalid target volume: {}",
        fmt_f(target)
      ));
      target = start;
    }
    self.start_volume.set(start);
    self.gain.set(target - start);
  }

  pub fn get_volume(&self, mom: Moment) -> f64 {
    let when = moment_to_real(mom - self.start_moment);
    let (start_volume, duration, gain) = (
      self.start_volume.get(),
      self.duration.get(),
      self.gain.get(),
    );
    if when <= 0.0 {
      if when < 0.0 {
        self.element.programming_error(&format!(
          "asked to compute volume at {} for dynamic span of duration {} starting at {}",
          fmt_f(when),
          fmt_f(duration),
          self.start_moment
        ));
      }
      return start_volume;
    }
    if when >= duration {
      self.element.programming_error(&format!(
        "asked to compute volume at +{} for dynamic span of duration {} starting at {}",
        fmt_f(when),
        fmt_f(duration),
        self.start_moment
      ));
      return start_volume + gain;
    }
    contract(gain, when / duration, start_volume)
  }
}

/// A moment as a number of whole notes.  Grace time is squeezed in before
/// the main moment at 9/40 of its notated length.
pub fn moment_to_real(m: Moment) -> f64 {
  (m.main_part + Rational::new(9, 40) * m.grace_part).to_f64()
}

/// A moment in MIDI ticks: 384 per quarter note.
pub fn moment_to_ticks(m: Moment) -> i32 {
  (moment_to_real(m) * 384.0 * 4.0) as i32
}

// ---- concrete audio items ------------------------------------------------

pub struct AudioKey {
  pub item: AudioItem,
  /// Number of sharps (positive) or flats (negative).
  pub accidentals: i32,
  pub major: bool,
}

impl AudioKey {
  pub fn new(acc: i32, major: bool) -> &'static AudioKey {
    heap::alloc(AudioKey {
      item: AudioItem::new(),
      accidentals: acc,
      major,
    })
  }
}

pub struct AudioInstrument {
  pub item: AudioItem,
  /// The instrument name; `Midi_instrument` lower-cases it in place.
  pub str: RefCell<String>,
}

impl AudioInstrument {
  pub fn new(instrument_string: &str) -> &'static AudioInstrument {
    heap::alloc(AudioInstrument {
      item: AudioItem::new(),
      str: RefCell::new(instrument_string.to_owned()),
    })
  }
}

pub struct AudioNote {
  pub item: AudioItem,
  pub pitch: Pitch,
  /// Zero for a note that was tied to an earlier one.
  pub length_mom: Cell<Moment>,
  pub transposing: Pitch,
  pub dynamic: Cell<Option<&'static AudioSpanDynamic>>,
  pub extra_velocity: i32,
  /// The note this one continues.
  pub tied: Cell<Option<&'static AudioNote>>,
  pub tie_event: bool,
  /// How much later than its column the note starts; it still stops at
  /// the column plus its length.  Not upstream: only LilyTub's own
  /// `Arpeggio_performer`, which rolls chords for playback, sets it.
  pub start_delay: Cell<Moment>,
  /// Multiplier on the note's MIDI velocity, 1.0 unless set.  Not
  /// upstream: only LilyTub's own `Voice_volume_performer`, which applies
  /// `Voice.midiExpression` per voice for playback, sets it.
  pub volume_scale: Cell<f64>,
}

impl AudioNote {
  pub fn new(
    p: Pitch,
    m: Moment,
    tie_event: bool,
    transposing: Pitch,
    velocity: i32,
  ) -> &'static AudioNote {
    heap::alloc(AudioNote {
      item: AudioItem::new(),
      pitch: p,
      length_mom: Cell::new(m),
      transposing,
      dynamic: Cell::new(None),
      extra_velocity: velocity,
      tied: Cell::new(None),
      tie_event,
      start_delay: Cell::new(Moment::ZERO),
      volume_scale: Cell::new(1.0),
    })
  }

  /// Makes this note a continuation of `t`.  With tieWaitForNote, there
  /// might be a `skip` between the tied notes.
  pub fn tie_to(&'static self, t: &'static AudioNote, skip: Moment) {
    self.tied.set(Some(t));
    let first = self.tie_head();
    // Add the skip to the tied note and the length of the appended
    // note to the full duration of the tie.
    first
      .length_mom
      .set(first.length_mom.get() + (skip + self.length_mom.get()));
    self.length_mom.set(Moment::ZERO);
  }

  /// The first note of the chain of ties this note belongs to.
  pub fn tie_head(&'static self) -> &'static AudioNote {
    let mut first = self;
    while let Some(tied) = first.tied.get() {
      first = tied;
    }
    first
  }
}

/// `Audio_note::to_string`.
impl fmt::Display for AudioNote {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "#<Audio_note pitch {} len {}",
      self.pitch,
      self.length_mom.get()
    )?;
    if let Some(tied) = self.tied.get() {
      write!(f, " tied to {tied}")?;
    }
    if self.tie_event {
      write!(f, " tie_event")?;
    }
    write!(f, ">")
  }
}

/// The pedals of a piano (lily/include/piano-pedal.hh).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PedalType {
  Sostenuto,
  Sustain,
  UnaCorda,
}

pub const NUM_PEDAL_TYPES: usize = 3;

impl PedalType {
  pub const ALL: [PedalType; NUM_PEDAL_TYPES] = [
    PedalType::Sostenuto,
    PedalType::Sustain,
    PedalType::UnaCorda,
  ];
}

pub struct AudioPianoPedal {
  pub item: AudioItem,
  pub type_: PedalType,
  /// `START` presses the pedal, `STOP` releases it.
  pub dir: Direction,
}

impl AudioPianoPedal {
  /// Upstream default-constructs the pedal and assigns its members.
  pub fn new(type_: PedalType, dir: Direction) -> &'static AudioPianoPedal {
    heap::alloc(AudioPianoPedal {
      item: AudioItem::new(),
      type_,
      dir,
    })
  }
}

/// The kinds of text events; the values are the MIDI meta event types.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AudioTextType {
  Text = 1,
  Copyright,
  TrackName,
  InstrumentName,
  Lyric,
  Marker,
  CuePoint,
}

pub struct AudioText {
  pub item: AudioItem,
  pub type_: AudioTextType,
  /// `Performance::output` fills in the name of the sequence here.
  pub text_string: RefCell<String>,
}

impl AudioText {
  pub fn new(type_: AudioTextType, text_string: &str) -> &'static AudioText {
    heap::alloc(AudioText {
      item: AudioItem::new(),
      type_,
      text_string: RefCell::new(text_string.to_owned()),
    })
  }

  pub fn from_markup(
    type_: AudioTextType,
    markup: Value,
  ) -> R<&'static AudioText> {
    Ok(AudioText::new(type_, &AudioText::markup_to_string(markup)?))
  }

  pub fn markup_to_string(markup: Value) -> R<String> {
    let mut markup = markup;
    if is_markup(markup)? {
      markup = apply(lily!("markup->string"), &[markup])?;
    }
    Ok(markup.as_string().unwrap_or_default())
  }
}

pub struct AudioTempo {
  pub item: AudioItem,
  /// A cell, unlike upstream, so that `Tempo_word_performer` can set the
  /// tempi of a gradual change once it knows where the change ends.
  pub wholes_per_minute: Cell<Rational>,
}

impl AudioTempo {
  pub fn new(wholes_per_minute: Rational) -> &'static AudioTempo {
    heap::alloc(AudioTempo {
      item: AudioItem::new(),
      wholes_per_minute: Cell::new(wholes_per_minute),
    })
  }
}

pub struct AudioTimeSignature {
  pub item: AudioItem,
  pub num: Rational,
  pub den: Rational,
  /// MIDI clocks (24 per quarter note) per metronome click.
  pub beat_base_clocks: i32,
}

impl AudioTimeSignature {
  pub fn new(
    num: Rational,
    den: Rational,
    beat_base_clocks: i32,
  ) -> &'static AudioTimeSignature {
    heap::alloc(AudioTimeSignature {
      item: AudioItem::new(),
      num,
      den,
      beat_base_clocks,
    })
  }
}

pub struct AudioControlChange {
  pub item: AudioItem,
  pub control: i32,
  pub value: i32,
}

impl AudioControlChange {
  pub fn new(control: i32, value: i32) -> &'static AudioControlChange {
    heap::alloc(AudioControlChange {
      item: AudioItem::new(),
      control,
      value,
    })
  }
}

// ---- Audio_column --------------------------------------------------------

/// The audio items of one moment.
pub struct AudioColumn {
  element: AudioElement,
  pub audio_items: RefCell<Vec<AudioItemRef>>,
  when: Cell<Moment>,
}

impl AudioColumn {
  pub fn new(when: Moment) -> &'static AudioColumn {
    heap::alloc(AudioColumn {
      element: AudioElement::default(),
      audio_items: RefCell::new(Vec::new()),
      when: Cell::new(when),
    })
  }

  pub fn element(&self) -> &AudioElement {
    &self.element
  }

  pub fn add_audio_item(&'static self, i: impl Into<AudioItemRef>) {
    let i = i.into();
    self.audio_items.borrow_mut().push(i);
    i.item().audio_column.set(Some(self));
  }

  pub fn when(&self) -> Moment {
    self.when.get()
  }

  pub fn ticks(&self) -> i32 {
    moment_to_ticks(self.when.get())
  }

  /// Shifts the column in time; for `Score_performer`, which uses it to
  /// cut out what skipTypesetting skips.
  pub fn offset_when(&self, d: Moment) {
    self.when.set(self.when.get() + d);
  }
}

// ---- Audio_staff ---------------------------------------------------------

/// The audio items of one MIDI track.
pub struct AudioStaff {
  element: AudioElement,
  pub end_mom: Cell<Moment>,
  pub percussion: Cell<bool>,
  pub merge_unisons: Cell<bool>,
  /// For tracing.
  pub track_name: RefCell<String>,
  pub audio_items: RefCell<Vec<AudioItemRef>>,
  /// Whether this is an `Audio_control_track_staff`.
  control_track: bool,
}

impl AudioStaff {
  fn alloc(control_track: bool) -> &'static AudioStaff {
    heap::alloc(AudioStaff {
      element: AudioElement::default(),
      end_mom: Cell::new(Moment::ZERO),
      percussion: Cell::new(false),
      merge_unisons: Cell::new(false),
      track_name: RefCell::new(String::new()),
      audio_items: RefCell::new(Vec::new()),
      control_track,
    })
  }

  pub fn new() -> &'static AudioStaff {
    AudioStaff::alloc(false)
  }

  /// An `Audio_control_track_staff`: the staff that represents the
  /// "control track" of a MIDI sequence (created by
  /// `Control_track_performer`).
  pub fn new_control_track() -> &'static AudioStaff {
    AudioStaff::alloc(true)
  }

  pub fn element(&self) -> &AudioElement {
    &self.element
  }

  /// `dynamic_cast<Audio_control_track_staff *>`.
  pub fn is_control_track(&self) -> bool {
    self.control_track
  }

  pub fn add_audio_item(&self, ai: impl Into<AudioItemRef>) {
    self.audio_items.borrow_mut().push(ai.into());
  }

  /// Writes the staff as track number `track`.
  pub fn output(
    &self,
    midi_stream: &mut MidiStream,
    track: i32,
    port: bool,
    start_mom: Moment,
  ) -> R<()> {
    let mut midi_track = MidiTrack::new(track, port);
    let mut i =
      MidiWalker::new(self, &mut midi_track, moment_to_ticks(start_mom));
    while i.ok() {
      i.process();
      i.next();
    }
    i.finalize(moment_to_ticks(self.end_mom.get()));
    midi_stream.write_chunk(&midi_track)
  }
}
