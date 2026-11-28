//! lily/hyphen-engraver.cc
//!
//! A time step is expected not to have both a hyphen and a vowel
//! transition, as they would collide.  With neither of the two, a
//! LyricSpace is created to constrain the minimum distance between lyric
//! words through spacing rods.  A LyricText is not expected in every time
//! step, however: think of _ skips in lyrics.  "some _ _ -- words" is
//! supported just as well as "some -- _ _ words" (but "some -- _ -- _
//! words", with a duplicate hyphen, prints a warning).

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, announce_end_grob, lookup_acknowledger, make_spanner};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, LEFT, RIGHT, START};
use crate::grob::{Item, Spanner, extract_grob_set};
use crate::prob::{Prob, assign_event_once};
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

pub struct HyphenEngraver {
    ev: Cell<Option<&'static Prob>>,
    finished_ev: Cell<Option<&'static Prob>>,

    syllable: Cell<Option<Item>>,
    last_syllable: Cell<Option<Item>>,

    /// A LyricHyphen, VowelTransition or LyricSpace, reset at every time
    /// step.
    hyphen: Cell<Option<Spanner>>,
    /// A previously created one awaiting completion; forgotten as soon as
    /// it finds a right bound.
    finished_hyphen: Cell<Option<Spanner>>,
}

/// Ends the hyphen at the last of its heads, unless it has a right bound
/// already.
pub fn completize_hyphen(sp: Spanner) -> R<()> {
    if sp.get_bound(RIGHT)?.is_none() {
        let heads = extract_grob_set(Some(sp.grob()), sym!("heads"))?;
        if let Some(&last) = heads.last() {
            // Only one of the elements is needed, so they are not all
            // converted to items.
            match last.as_item() {
                Some(head) => sp.set_bound(RIGHT, head.grob())?,
                None => last.programming_error("non-item among heads"),
            }
        }
    }
    Ok(())
}

impl HyphenEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(HyphenEngraver {
            ev: Cell::new(None),
            finished_ev: Cell::new(None),
            syllable: Cell::new(None),
            last_syllable: Cell::new(None),
            hyphen: Cell::new(None),
            finished_hyphen: Cell::new(None),
        }))
    }

    fn listen_hyphen(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        assign_event_once(&self.ev, ev);
        Ok(())
    }

    fn listen_vowel_transition(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        assign_event_once(&self.ev, ev);
        Ok(())
    }

    fn acknowledge_lyric_syllable(&self, tr: &'static Translator, info: GrobInfo) -> R<()> {
        let syllable = info.item_arg()?;
        self.syllable.set(Some(syllable));

        if self.hyphen.get().is_none() {
            self.hyphen.set(Some(make_spanner(tr, "LyricSpace", syllable.self_scm())?));
        }

        if let Some(finished_hyphen) = self.finished_hyphen.get() {
            finished_hyphen.set_bound(RIGHT, syllable.grob())?;
            announce_end_grob(tr, finished_hyphen.grob(), syllable.self_scm())?;
            self.finished_hyphen.set(None);
            self.finished_ev.set(None);
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(HyphenEngraver, "Hyphen_engraver";
        "hyphen" => listen_hyphen,
        "vowel_transition" => listen_vowel_transition,
    )
}

impl TranslatorImpl for HyphenEngraver {
    fn class_name(&self) -> &'static str {
        "Hyphen_engraver"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn is_engraver(&self) -> bool {
        true
    }
    fn is_midi(&self) -> bool {
        false
    }
    fn listener_list(&self) -> Value {
        listeners()
    }
    fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
        if start_end != START {
            return Value::UNDEFINED;
        }
        let table = engraver_acknowledgers!(HyphenEngraver, "Hyphen_engraver";
            "lyric_syllable" => acknowledge_lyric_syllable,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if let Some(ev) = self.ev.get() {
            let name = if ev.in_event_class(sym!("vowel-transition-event")) { "VowelTransition" } else { "LyricHyphen" };
            self.hyphen.set(Some(make_spanner(tr, name, ev.value())?));
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        if let Some(syllable) = self.syllable.get() {
            self.last_syllable.set(Some(syllable));
        }

        if let Some(hyphen) = self.hyphen.get() {
            match self.last_syllable.get() {
                Some(last_syllable) => hyphen.set_bound(LEFT, last_syllable.grob())?,
                None => {
                    hyphen.warning("hyphen or vowel transition has no syllable to attach to on its left; removing it");
                    hyphen.suicide();
                }
            }
        }

        if let Some(finished_hyphen) = self.finished_hyphen.get()
            && self.hyphen.get().is_some()
        {
            // A hyphen is pending completion, and another hyphen created in
            // this time step conflicts with it.  The pending one may be an
            // automatically created LyricSpace, in which case it is just
            // removed; this happens with "some _ -- words".  Otherwise there
            // are extraneous hyphens in the input (e.g., "some
            // \vowelTransition _ -- words"), which deserves a warning.
            if !finished_hyphen.internal_has_interface(sym!("lyric-space-interface")) {
                finished_hyphen.warning("this hyphen or vowel transition was overridden by a later one");
            }
            finished_hyphen.suicide();
        }

        if let Some(hyphen) = self.hyphen.get() {
            self.finished_hyphen.set(Some(hyphen));
            self.finished_ev.set(self.ev.get());
        }

        self.hyphen.set(None);
        self.ev.set(None);
        self.syllable.set(None);
        Ok(())
    }

    fn finalize(&self, _tr: &'static Translator) -> R<()> {
        if let Some(hyphen) = self.hyphen.get() {
            completize_hyphen(hyphen)?;

            if hyphen.get_bound(RIGHT)?.is_none() {
                hyphen.warning("removing unterminated hyphen");
                hyphen.suicide();
            }

            self.hyphen.set(None);
        }

        if let Some(finished_hyphen) = self.finished_hyphen.get() {
            completize_hyphen(finished_hyphen)?;

            if finished_hyphen.get_bound(RIGHT)?.is_none() {
                if self.finished_ev.get().is_some() {
                    finished_hyphen.warning("unterminated hyphen; removing");
                }
                finished_hyphen.suicide();
            }
            self.finished_hyphen.set(None);
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Hyphen_engraver", listeners(), HyphenEngraver::create);
}
