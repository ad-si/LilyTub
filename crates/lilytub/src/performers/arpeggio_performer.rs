//! Plays arpeggios: LilyTub's own performer, not a port, which
//! `ly/lilytub-playback.ly` adds to the Voice context of `\midi` blocks for
//! playback only.  LilyPond, and LilyTub without it, plays a chord with
//! `\arpeggio` as a plain chord.
//!
//! The notes of a chord with `\arpeggio` start one after the other, from
//! the lowest up, each [`STEP_SECONDS`] after the one before at the tempo
//! set with `\tempo`, and all stop together, at the end of the chord.  The
//! roll takes at most half of its shortest note.  Notes of the same pitch
//! start together.  With `connectArpeggios` set, as for an arpeggio across
//! the staves of a piano, the arpeggiated chords of all voices in the
//! context it is set in roll as one.  `\nonArpeggiato` and `\chordSlur`
//! do not roll.
//!
//! Overrides of the Arpeggio grob (`\arpeggioArrowDown`, `\arpeggioBracket`,
//! ...) do not reach the contexts of a `\midi` block, which have no grob
//! definitions, so they cannot change the roll.
//!
//! The performer delays notes with [`AudioNote::start_delay`], which the
//! MIDI walker honors; nothing else in the MIDI output changes.

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::midi::audio::{AudioElementRef, AudioItemRef, AudioNote};
use crate::moment::Moment;
use crate::performer::AudioElementInfo;
use crate::prob::Prob;
use crate::rational::Rational;
use crate::scm::{is_rational, to_bool, to_rational};
use crate::translator::{
  Translator, TranslatorImpl, add_own_translator, static_translator_description,
};
use crate::translator_listeners;

/// The time between the starts of two notes of a rolled chord, in
/// seconds, as a fraction.
pub const STEP_SECONDS: (i64, i64) = (1, 20);

/// The tempo when none is set: a quarter note a second, as in
/// `performer-init.ly`.
const DEFAULT_WHOLES_PER_MINUTE: i64 = 15;

pub struct ArpeggioPerformer {
  /// The `\arpeggio` heard in this time step.
  event: Cell<Option<&'static Prob>>,
  /// The notes announced in this voice in this time step.
  notes: RefCell<Vec<&'static AudioNote>>,
}

impl ArpeggioPerformer {
  fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
    Ok(Box::new(ArpeggioPerformer {
      event: Cell::new(None),
      notes: RefCell::new(Vec::new()),
    }))
  }

  fn listen_arpeggio(
    &self,
    _tr: &'static Translator,
    ev: &'static Prob,
  ) -> R<()> {
    self.event.set(Some(ev));
    Ok(())
  }

  /// The notes of the chord this voice rolls now: none without an
  /// `\arpeggio`.
  fn chord(&self) -> Vec<&'static AudioNote> {
    if self.event.get().is_none() {
      return Vec::new();
    }
    self.notes.borrow().clone()
  }
}

/// The arpeggio performers of `context` and the contexts below it.
fn performers_below(
  context: &'static Context,
  out: &mut Vec<&'static ArpeggioPerformer>,
) {
  if let Some(group) = context.implementation() {
    for tr in group.translators_iter() {
      if let Some(performer) = tr
        .implementation()
        .as_any()
        .downcast_ref::<ArpeggioPerformer>()
      {
        out.push(performer);
      }
    }
  }
  for child in context.children_iter() {
    performers_below(child, out);
  }
}

/// Rolls `notes` upwards, a step of `step` (in whole notes) apart, at most
/// half of the shortest note long.
fn roll(mut notes: Vec<&'static AudioNote>, step: Rational) {
  let height =
    |note: &AudioNote| note.pitch.tone_pitch() + note.transposing.tone_pitch();
  notes.sort_by(|a, b| {
    height(a)
      .partial_cmp(&height(b))
      .unwrap_or(std::cmp::Ordering::Equal)
  });
  let mut steps = Vec::with_capacity(notes.len());
  let mut count = 0i64;
  for (i, note) in notes.iter().enumerate() {
    if i > 0 && height(note) != height(notes[i - 1]) {
      count += 1;
    }
    steps.push(count);
  }
  let Some(shortest) = notes
    .iter()
    .map(|note| note.length_mom.get().main_part)
    .filter(|length| *length > Rational::ZERO)
    .min_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
  else {
    return;
  };
  if count == 0 {
    return;
  }
  let longest = shortest / Rational::from_int(2);
  let step = if step * Rational::from_int(count) > longest {
    longest / Rational::from_int(count)
  } else {
    step
  };
  for (note, n) in notes.iter().zip(steps) {
    note
      .start_delay
      .set(Moment::from_main(step * Rational::from_int(n)));
  }
}

impl TranslatorImpl for ArpeggioPerformer {
  fn class_name(&self) -> &'static str {
    "Arpeggio_performer"
  }
  fn as_any(&self) -> &dyn Any {
    self
  }
  fn is_layout(&self) -> bool {
    false
  }
  fn is_performer(&self) -> bool {
    true
  }
  fn listener_list(&self) -> Value {
    listeners()
  }

  fn start_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
    self.event.set(None);
    self.notes.borrow_mut().clear();
    Ok(())
  }

  fn acknowledge_audio_element(
    &self,
    _tr: &'static Translator,
    info: AudioElementInfo,
  ) -> R<()> {
    if let AudioElementRef::Item(AudioItemRef::Note(note)) = info.elem {
      self.notes.borrow_mut().push(note);
    }
    Ok(())
  }

  /// Rolls the chord of this voice, or with `connectArpeggios`, those of
  /// all voices in the context that sets it.  Each voice of a connected
  /// arpeggio rolls them all again, the same way, as the voices have all
  /// heard their notes by now, while none has yet started the next time
  /// step.
  fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
    let notes = self.chord();
    if notes.is_empty() {
      return Ok(());
    }
    let connected = to_bool(tr.get_property(sym!("connectArpeggios")))
      .then(|| tr.context().where_defined(sym!("connectArpeggios")))
      .flatten()
      .map(|(group, _)| group);
    let notes = match connected {
      None => notes,
      Some(group) => {
        let mut performers = Vec::new();
        performers_below(group, &mut performers);
        performers
          .iter()
          .flat_map(|performer| performer.chord())
          .collect()
      }
    };
    let tempo = tr.get_property(sym!("tempoWholesPerMinute"));
    let wholes_per_minute = if is_rational(tempo) {
      to_rational(tempo)
    } else {
      Rational::from_int(DEFAULT_WHOLES_PER_MINUTE)
    };
    let (n, d) = STEP_SECONDS;
    let step = wholes_per_minute * Rational::new(n, d * 60);
    roll(notes, step);
    Ok(())
  }
}

fn listeners() -> Value {
  translator_listeners!(ArpeggioPerformer, "Arpeggio_performer";
      "arpeggio" => listen_arpeggio,
  )
}

pub(crate) fn init() {
  add_own_translator(
    "Arpeggio_performer",
    static_translator_description(
      "",
      "Roll chords with @code{\\arpeggio}: their notes start one after \
       the other.  LilyTub's own, for playback.",
      listeners(),
      "connectArpeggios tempoWholesPerMinute",
      "",
    ),
    ArpeggioPerformer::create,
  );
}
