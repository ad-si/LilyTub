//! lily/lyric-engraver.cc
//!
//! Makes the texts of lyric syllables, one lyric at a time.  Multiple
//! copies of this engraver are to be used for multiple voices.
//!
//! `get_voice_to_lyrics`, which upstream defines in this file, is in
//! `iterators/lyric_combine_music_iterator.rs`.

use std::any::Any;
use std::cell::Cell;
use std::cmp::Ordering;

use lilypot_scheme::{R, Value, equal, sym};

use crate::context::{Context, melisma_busy};
use crate::engraver::{make_item, non_null};
use crate::grob::{Grob, Item};
use crate::iterators::lyric_combine_music_iterator::get_voice_to_lyrics;
use crate::moment::Moment;
use crate::prob::{Prob, assign_event_once};
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator, get_event_length_at};
use crate::translator_listeners;
use crate::warn;

pub struct LyricEngraver {
    event: Cell<Option<&'static Prob>>,
    text: Cell<Option<Item>>,
    last_text: Cell<Option<Item>>,
}

/// The note head in the voice that started now, if there is one.
pub fn get_current_note_head(voice: &'static Context) -> R<Option<&'static Grob>> {
    let now = voice.now_mom();
    for entry in voice.get_property(sym!("busyGrobs")).iter() {
        let g = Grob::unsmob(entry.cdr()?);
        let end_mom = entry.car()?.downcast::<Moment>();
        let (Some(g), Some(end_mom)) = (g, end_mom) else {
            warn::programming_error("busyGrobs invalid", "");
            continue;
        };

        // It's a bit irritating that we just have the length and duration
        // of the grob.
        let cause = non_null(g.event_cause()?, "get_current_note_head", "the event of a busy grob")?;
        let end_from_now = now + get_event_length_at(cause, now);

        // More than a single grace note cannot be included using busyGrobs
        // on ungraced lyrics, since a grob ending on grace time will just
        // have disappeared from busyGrobs by the time the ungraced lyrics
        // appear.  At best a single grace note is caught.
        //
        // However, a single grace note ending on a non-grace time is
        // indistinguishable from a proper note ending on a non-grace time.
        // So there really is no way to obey includeGraceNotes here, not
        // with this mechanism.
        if end_mom.compare(end_from_now) == Ordering::Equal
            && g.as_item().is_some()
            && g.internal_has_interface(sym!("note-head-interface"))
        {
            return Ok(Some(g));
        }
    }
    Ok(None)
}

impl LyricEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(LyricEngraver { event: Cell::new(None), text: Cell::new(None), last_text: Cell::new(None) }))
    }

    fn listen_lyric(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        assign_event_once(&self.event, ev);
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(LyricEngraver, "Lyric_engraver";
        "lyric" => listen_lyric,
    )
}

impl TranslatorImpl for LyricEngraver {
    fn class_name(&self) -> &'static str {
        "Lyric_engraver"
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

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if let Some(event) = self.event.get() {
            let text = event.get_property(sym!("text"));

            if equal(text, Value::str(" ")) {
                if let Some(last_text) = self.last_text.get() {
                    last_text.set_property(sym!("self-alignment-X"), tr.get_property(sym!("lyricMelismaAlignment")))?;
                }
            } else {
                self.text.set(Some(make_item(tr, "LyricText", event.value())?));
            }
        }

        let voice = get_voice_to_lyrics(tr.context())?;
        if let Some(last_text) = self.last_text.get()
            && let Some(voice) = voice
            && to_bool(voice.get_property(sym!("melismaBusy")))
            && !to_bool(tr.context().get_property(sym!("ignoreMelismata")))
        {
            last_text.set_property(sym!("self-alignment-X"), tr.get_property(sym!("lyricMelismaAlignment")))?;
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        if let Some(text) = self.text.get() {
            if let Some(voice) = get_voice_to_lyrics(tr.context())?
                && let Some(head) = get_current_note_head(voice)?
            {
                text.set_x_parent(head.get_x_parent());
                if melisma_busy(voice) && !to_bool(tr.get_property(sym!("ignoreMelismata"))) {
                    text.set_property(sym!("self-alignment-X"), tr.get_property(sym!("lyricMelismaAlignment")))?;
                }
            }

            self.last_text.set(Some(text));
            self.text.set(None);
        }
        self.event.set(None);
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Lyric_engraver", listeners(), LyricEngraver::create);
}
