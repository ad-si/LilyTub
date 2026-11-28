//! lily/extender-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, equal, sym};

use crate::context::{Context, melisma_busy};
use crate::engraver::{GrobInfo, lookup_acknowledger, make_spanner};
use crate::engraver_acknowledgers;
use crate::engravers::lyric_engraver::get_current_note_head;
use crate::geometry::{Direction, LEFT, RIGHT, START};
use crate::grob::{Spanner, extract_grob_set, pointer_group_interface};
use crate::iterators::lyric_combine_music_iterator::get_voice_to_lyrics;
use crate::prob::{Prob, assign_event_once};
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

pub struct ExtenderEngraver {
    extender_ev: Cell<Option<&'static Prob>>,
    lyric_ev: Cell<Option<&'static Prob>>,
    hyphen_ev: Cell<Option<&'static Prob>>,
    extender: Cell<Option<Spanner>>,
    pending_extender: Cell<Option<Spanner>>,

    pending_autoextender: Cell<bool>,
    pending_autoextender_melisma_busy: Cell<bool>,
}

/// Ends the extender at the last of its heads, unless it has a right
/// bound already.
pub fn completize_extender(sp: Spanner) -> R<()> {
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

impl ExtenderEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(ExtenderEngraver {
            extender_ev: Cell::new(None),
            lyric_ev: Cell::new(None),
            hyphen_ev: Cell::new(None),
            extender: Cell::new(None),
            pending_extender: Cell::new(None),
            pending_autoextender: Cell::new(false),
            pending_autoextender_melisma_busy: Cell::new(false),
        }))
    }

    fn listen_lyric(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        // No assign_event_once: the listener of the Lyric_engraver warns
        // about conflicting events.
        if self.lyric_ev.get().is_none() {
            self.lyric_ev.set(Some(ev));
        }
        let lyric_ev = self.lyric_ev.get().expect("set above");

        let text = lyric_ev.get_property(sym!("text"));

        if equal(text, Value::str(" ")) {
            // Don't register _ as a lyric starting an autoextender ...
            self.lyric_ev.set(None);

            // ... but note that we actually are inside a melisma now.
            if self.pending_autoextender.get() {
                self.pending_autoextender_melisma_busy.set(true);
            }
        } else if let Some(pending) = self.pending_extender.get()
            && self.pending_autoextender.get()
            && !self.pending_autoextender_melisma_busy.get()
        {
            pending.suicide();
            self.pending_extender.set(None);
        }
        Ok(())
    }

    fn listen_hyphen(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        // No assign_event_once: the listener of the Hyphen_engraver warns
        // about conflicting events.
        if self.hyphen_ev.get().is_none() {
            self.hyphen_ev.set(Some(ev));
        }
        Ok(())
    }

    fn listen_extender(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        assign_event_once(&self.extender_ev, ev);
        Ok(())
    }

    /// A CompletizeExtenderEvent is sent at the end of each lyrics block,
    /// so that a pending extender ends properly if the lyrics end before
    /// the associated voice; otherwise its right bound would extend to the
    /// next note column if no lyric follows.
    fn listen_completize_extender(&self, _tr: &'static Translator, _ev: &'static Prob) -> R<()> {
        if let Some(pending) = self.pending_extender.get() {
            completize_extender(pending)?;
            self.pending_extender.set(None);
        }
        Ok(())
    }

    fn acknowledge_lyric_syllable(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let item = info.item_arg()?;
        if let Some(extender) = self.extender.get() {
            extender.set_bound(LEFT, item.grob())?;
        }

        if let Some(pending) = self.pending_extender.get() {
            pending.set_object(sym!("next"), item.self_scm());
            completize_extender(pending)?;
            self.pending_extender.set(None);
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(ExtenderEngraver, "Extender_engraver";
        "lyric" => listen_lyric,
        "hyphen" => listen_hyphen,
        "extender" => listen_extender,
        "completize_extender" => listen_completize_extender,
    )
}

impl TranslatorImpl for ExtenderEngraver {
    fn class_name(&self) -> &'static str {
        "Extender_engraver"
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
        let table = engraver_acknowledgers!(ExtenderEngraver, "Extender_engraver";
            "lyric_syllable" => acknowledge_lyric_syllable,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        let mut create_extender = false;
        let mut causing_event = None;

        if let Some(extender_ev) = self.extender_ev.get() {
            create_extender = true;
            causing_event = Some(extender_ev);
            self.pending_autoextender.set(false);
        } else if let Some(lyric_ev) = self.lyric_ev.get()
            && self.hyphen_ev.get().is_none()
            && to_bool(tr.get_property(sym!("autoExtenders")))
        {
            let voice = get_voice_to_lyrics(tr.context())?;

            if voice.is_some() {
                // An auto-extender is wanted only if the voice is in a
                // melisma.  But melismata indicated by _ in lyric mode
                // should work too, and these can be detected only when the
                // *next* lyric event comes along.  So the auto-extender is
                // created unconditionally and killed off when the next
                // lyric event comes along if that isn't an underscore _.
                create_extender = true;
                causing_event = Some(lyric_ev);
                self.pending_autoextender.set(true);

                // Clean up the inherited state; this is set to true, if
                // necessary, in stop_translation_timestep or even (in case
                // of a lyric melisma _) in a future time step.
                self.pending_autoextender_melisma_busy.set(false);
            }
        }

        if create_extender {
            let causing_event = causing_event.expect("set together with create_extender");
            let extender = make_spanner(tr, "LyricExtender", causing_event.value())?;
            self.extender.set(Some(extender));
            extender.set_property(sym!("auto-generated"), Value::bool(self.pending_autoextender.get()))?;
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        let voice = get_voice_to_lyrics(tr.context())?;

        if let Some(voice) = voice
            && self.pending_autoextender.get()
        {
            // The call to melisma_busy is delayed until here since a
            // melisma might have started during the time step.
            self.pending_autoextender_melisma_busy.set(self.pending_autoextender_melisma_busy.get() || melisma_busy(voice));
        }

        if self.extender.get().is_some() || self.pending_extender.get().is_some() {
            let h = match voice {
                Some(voice) => get_current_note_head(voice)?,
                None => None,
            };

            if let Some(h) = h {
                if let Some(extender) = self.extender.get() {
                    pointer_group_interface::add_grob(extender.grob(), sym!("heads"), h)?;
                }

                if let Some(pending) = self.pending_extender.get() {
                    pointer_group_interface::add_grob(pending.grob(), sym!("heads"), h)?;
                }
            } else if let Some(pending) = self.pending_extender.get()
                && !to_bool(tr.get_property(sym!("extendersOverRests")))
            {
                completize_extender(pending)?;
                self.pending_extender.set(None);
            }
            if let Some(extender) = self.extender.get() {
                // After stop_translation_timestep, extender is always
                // unset.
                self.pending_extender.set(Some(extender));
                self.extender.set(None);
            }
        }

        self.extender_ev.set(None);
        self.lyric_ev.set(None);
        self.hyphen_ev.set(None);
        Ok(())
    }

    fn finalize(&self, _tr: &'static Translator) -> R<()> {
        if let Some(pending) = self.pending_extender.get() {
            if self.pending_autoextender.get() && !self.pending_autoextender_melisma_busy.get() {
                pending.suicide();
            } else {
                completize_extender(pending)?;

                if pending.get_bound(RIGHT)?.is_none() {
                    pending.warning("unterminated extender");
                }
            }

            self.pending_extender.set(None);
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Extender_engraver", listeners(), ExtenderEngraver::create);
}
