//! Plays tempo words: LilyTub's own performer, not a port, which
//! `ly/lilytub-playback.ly` adds to the Score context of `\midi` blocks
//! for playback only.  LilyPond, and LilyTub without it, plays them as
//! written text, at an unchanged tempo.
//!
//! A text script (`^"rit."`, `^\markup \italic "Ritard."`) or a tempo
//! mark with text only (`\tempo "a tempo"`) is a tempo word when it
//! reads, without dots, in any case and after an optional `poco` or
//! `molto`:
//!
//! * rit, ritard, ritardando, rall or rallentando: a gradual slowing to
//!   [`RIT`] times the tempo (to [`POCO_RIT`] after poco);
//! * accel, accelerando or stringendo: a gradual quickening to [`ACCEL`]
//!   times the tempo (to [`POCO_ACCEL`] after poco);
//! * a tempo: back to the last tempo set with `\tempo`;
//! * tempo I or tempo primo: back to the first tempo of the score.
//!
//! The words of all voices are heard, those of one moment counting once.
//! A gradual change ends where the next tempo word or tempo change is, or
//! at the end of the score: the tempo then changes, linearly with time,
//! at each moment in between, which the performer knows only once the
//! change has ended, so it fills in the tempi of the tempo items it has
//! announced then.  A tempo change at the moment of a word wins over the
//! word, which keeps `\articulate`, which puts one there for "rit.", from
//! slowing down twice.

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::midi::audio::{AudioTempo, AudioText};
use crate::moment::Moment;
use crate::performer::announce;
use crate::prob::Prob;
use crate::rational::Rational;
use crate::scm::{is_rational, to_rational};
use crate::translator::{
  Translator, TranslatorImpl, add_own_translator, static_translator_description,
};
use crate::translator_listeners;

/// The tempo a ritardando slows to, as a fraction of the tempo before it.
pub const RIT: (i64, i64) = (7, 10);
/// The same for poco rit.
pub const POCO_RIT: (i64, i64) = (17, 20);
/// The tempo an accelerando quickens to.
pub const ACCEL: (i64, i64) = (13, 10);
/// The same for poco accel.
pub const POCO_ACCEL: (i64, i64) = (23, 20);

/// What a tempo word asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TempoWord {
  /// A gradual change to this fraction of the tempo.
  Gradual(Rational),
  /// Back to the last tempo set with `\tempo`.
  ATempo,
  /// Back to the first tempo of the score.
  TempoPrimo,
}

/// The tempo word `text` is, if it is one.
pub fn tempo_word(text: &str) -> Option<TempoWord> {
  let text = text.to_lowercase().replace('.', " ");
  let words: Vec<&str> = text.split_whitespace().collect();
  let fraction =
    |(n, d): (i64, i64)| Some(TempoWord::Gradual(Rational::new(n, d)));
  let (poco, word) = match words[..] {
    ["a", "tempo"] => return Some(TempoWord::ATempo),
    ["tempo", "i" | "primo"] => return Some(TempoWord::TempoPrimo),
    ["poco", word] => (true, word),
    ["molto", word] | [word] => (false, word),
    _ => return None,
  };
  match (word, poco) {
    ("rit" | "ritard" | "ritardando" | "rall" | "rallentando", false) => {
      fraction(RIT)
    }
    ("rit" | "ritard" | "ritardando" | "rall" | "rallentando", true) => {
      fraction(POCO_RIT)
    }
    ("accel" | "accelerando" | "stringendo", false) => fraction(ACCEL),
    ("accel" | "accelerando" | "stringendo", true) => fraction(POCO_ACCEL),
    _ => None,
  }
}

/// A gradual change under way.
struct Gradual {
  start: Moment,
  start_tempo: Rational,
  fraction: Rational,
  /// The tempo items announced since the start, whose tempi are set once
  /// the change ends.
  items: Vec<(Moment, &'static AudioTempo)>,
}

pub struct TempoWordPerformer {
  /// The first tempo word heard in this time step, with its event.
  word: Cell<Option<(TempoWord, &'static Prob)>>,
  /// The last value of tempoWholesPerMinute.
  set_tempo: Cell<Option<Rational>>,
  /// Its first value.
  first_tempo: Cell<Option<Rational>>,
  /// The tempo played now.
  tempo: Cell<Rational>,
  gradual: RefCell<Option<Gradual>>,
}

impl TempoWordPerformer {
  fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
    Ok(Box::new(TempoWordPerformer {
      word: Cell::new(None),
      set_tempo: Cell::new(None),
      first_tempo: Cell::new(None),
      tempo: Cell::new(Rational::ZERO),
      gradual: RefCell::new(None),
    }))
  }

  fn hear(&self, ev: &'static Prob, text: Value) -> R<()> {
    if self.word.get().is_some() || text.is_false() || text.is_nil() {
      return Ok(());
    }
    if let Some(word) = tempo_word(&AudioText::markup_to_string(text)?) {
      self.word.set(Some((word, ev)));
    }
    Ok(())
  }

  fn listen_text_script(
    &self,
    _tr: &'static Translator,
    ev: &'static Prob,
  ) -> R<()> {
    self.hear(ev, ev.get_property(sym!("text")))
  }

  /// A tempo mark with text only: one with a metronome mark changes
  /// tempoWholesPerMinute, which wins anyway.
  fn listen_tempo_change(
    &self,
    _tr: &'static Translator,
    ev: &'static Prob,
  ) -> R<()> {
    let count = ev.get_property(sym!("metronome-count"));
    if count.is_false() || count.is_nil() {
      self.hear(ev, ev.get_property(sym!("text")))?;
    }
    Ok(())
  }

  /// Ends the gradual change under way, if any, at `end`: its tempo items
  /// get their tempi, and the tempo is the one it reached.
  fn end_gradual(&self, end: Moment) {
    let Some(gradual) = self.gradual.borrow_mut().take() else {
      return;
    };
    let end = end.main_part;
    let length = end - gradual.start.main_part;
    let at = |when: Rational| {
      if length.is_zero() {
        return gradual.start_tempo;
      }
      let when = if when < end { when } else { end };
      let progress = (when - gradual.start.main_part) / length;
      gradual.start_tempo
        * (Rational::from_int(1)
          + (gradual.fraction - Rational::from_int(1)) * progress)
    };
    for (when, item) in &gradual.items {
      item.wholes_per_minute.set(at(when.main_part));
    }
    self.tempo.set(at(end));
  }

  /// Plays `tempo` from now on.
  fn change_to(
    &self,
    tr: &'static Translator,
    cause: &'static Prob,
    tempo: Rational,
  ) {
    if tempo != self.tempo.get() {
      announce(tr, Some(cause), AudioTempo::new(tempo));
      self.tempo.set(tempo);
    }
  }
}

impl TranslatorImpl for TempoWordPerformer {
  fn class_name(&self) -> &'static str {
    "Tempo_word_performer"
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

  fn process_music(&self, tr: &'static Translator) -> R<()> {
    let now = tr.now_mom();
    let property = tr.get_property(sym!("tempoWholesPerMinute"));
    if is_rational(property) {
      let set_tempo = to_rational(property);
      if self.set_tempo.get() != Some(set_tempo) {
        // Tempo_performer plays it.
        self.end_gradual(now);
        self.set_tempo.set(Some(set_tempo));
        if self.first_tempo.get().is_none() {
          self.first_tempo.set(Some(set_tempo));
        }
        self.tempo.set(set_tempo);
        return Ok(());
      }
    }
    if let Some((word, cause)) = self.word.get() {
      self.end_gradual(now);
      match word {
        TempoWord::Gradual(fraction) => {
          *self.gradual.borrow_mut() = Some(Gradual {
            start: now,
            start_tempo: self.tempo.get(),
            fraction,
            items: Vec::new(),
          });
        }
        TempoWord::ATempo => {
          if let Some(tempo) = self.set_tempo.get() {
            self.change_to(tr, cause, tempo);
          }
        }
        TempoWord::TempoPrimo => {
          if let Some(tempo) = self.first_tempo.get() {
            self.change_to(tr, cause, tempo);
          }
        }
      }
    }
    if let Some(gradual) = self.gradual.borrow_mut().as_mut() {
      let item = AudioTempo::new(gradual.start_tempo);
      gradual.items.push((now, announce(tr, None, item)));
    }
    Ok(())
  }

  fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
    self.word.set(None);
    Ok(())
  }

  /// A gradual change that lasts to the end of the score reaches its
  /// tempo at the last moment before the end, where the last notes start,
  /// rather than at the end, where they stop.
  fn finalize(&self, tr: &'static Translator) -> R<()> {
    let now = tr.now_mom();
    let last = self.gradual.borrow().as_ref().and_then(|gradual| {
      gradual
        .items
        .iter()
        .map(|(when, _)| *when)
        .rfind(|when| when.main_part < now.main_part)
    });
    self.end_gradual(last.unwrap_or(now));
    Ok(())
  }
}

fn listeners() -> Value {
  translator_listeners!(TempoWordPerformer, "Tempo_word_performer";
      "text_script" => listen_text_script,
      "tempo_change" => listen_tempo_change,
  )
}

pub(crate) fn init() {
  add_own_translator(
    "Tempo_word_performer",
    static_translator_description(
      "",
      "Play tempo words (rit., accel., a tempo, ...) as gradual or sudden \
       tempo changes.  LilyTub's own, for playback.",
      listeners(),
      "tempoWholesPerMinute",
      "",
    ),
    TempoWordPerformer::create,
  );
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn words() {
    let gradual = |n, d| Some(TempoWord::Gradual(Rational::new(n, d)));
    for (text, word) in [
      ("rit.", gradual(7, 10)),
      ("Ritard.", gradual(7, 10)),
      ("rallentando", gradual(7, 10)),
      ("molto rall.", gradual(7, 10)),
      ("poco rit.", gradual(17, 20)),
      ("Poco  a", None),
      ("accel.", gradual(13, 10)),
      ("poco stringendo", gradual(23, 20)),
      ("a tempo", Some(TempoWord::ATempo)),
      ("A Tempo.", Some(TempoWord::ATempo)),
      ("Tempo I", Some(TempoWord::TempoPrimo)),
      ("tempo primo", Some(TempoWord::TempoPrimo)),
      ("rit. e dim.", None),
      ("poco a poco rit.", None),
      ("dolce", None),
      ("", None),
    ] {
      assert_eq!(tempo_word(text), word, "{text:?}");
    }
  }
}
