//! Generates ties between note heads of equal pitch
//! (lily/tie-performer.cc).

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, equal, sym};

use crate::context::Context;
use crate::midi::audio::{AudioElementRef, AudioItemRef, AudioNote};
use crate::moment::Moment;
use crate::performer::AudioElementInfo;
use crate::pitch::Pitch;
use crate::prob::Prob;
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

#[derive(Clone, Copy)]
struct HeadAudioEventTuple {
    head: AudioElementInfo,
    /// The end moment of the note, so we can calculate a skip and check
    /// whether the note still goes on.
    end_moment: Moment,
}

impl HeadAudioEventTuple {
    /// The note and the event that caused it, if it has both.
    fn note_and_event(&self) -> Option<(&'static AudioNote, &'static Prob)> {
        match (self.head.elem, self.head.event) {
            (AudioElementRef::Item(AudioItemRef::Note(th)), Some(left_mus)) => Some((th, left_mus)),
            _ => None,
        }
    }
}

pub struct TiePerformer {
    event: Cell<Option<&'static Prob>>,
    now_heads: RefCell<Vec<HeadAudioEventTuple>>,
    /// New tied notes.
    now_tied_heads: RefCell<Vec<HeadAudioEventTuple>>,
    /// Heads waiting for a closing tie.
    heads_to_tie: RefCell<Vec<HeadAudioEventTuple>>,
}

impl TiePerformer {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(TiePerformer {
            event: Cell::new(None),
            now_heads: RefCell::new(Vec::new()),
            now_tied_heads: RefCell::new(Vec::new()),
            heads_to_tie: RefCell::new(Vec::new()),
        }))
    }

    fn listen_tie(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.event.set(Some(ev));
        Ok(())
    }
}

impl TranslatorImpl for TiePerformer {
    fn class_name(&self) -> &'static str {
        "Tie_performer"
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
        if self.event.get().is_some() {
            tr.context().set_property(sym!("tieMelismaBusy"), Value::TRUE)?;
        }
        Ok(())
    }

    fn acknowledge_audio_element(&self, tr: &'static Translator, inf: AudioElementInfo) -> R<()> {
        let AudioElementRef::Item(AudioItemRef::Note(an)) = inf.elem else { return Ok(()) };
        let now = tr.now_mom();
        // For each tied note, store the info and its end moment, so we can
        // later on check whether (1) the note is still ongoing and (2) how
        // long the skip is with tieWaitForNote.
        let inf_mom = HeadAudioEventTuple { head: inf, end_moment: now + an.length_mom.get() };
        if an.tie_event {
            self.now_tied_heads.borrow_mut().push(inf_mom);
        } else {
            self.now_heads.borrow_mut().push(inf_mom);
        }

        // Find a previous note that ties to the current note.  If it
        // exists, remove it from the heads_to_tie vector and create the
        // tie.
        let Some(right_mus) = inf.event else { return Ok(()) };
        let mut heads_to_tie = self.heads_to_tie.borrow_mut();
        let right_pitch = right_mus.get_property(sym!("pitch"));

        let same_pitch = heads_to_tie
            .iter()
            .position(|it| it.note_and_event().is_some_and(|(_, left_mus)| equal(right_pitch, left_mus.get_property(sym!("pitch")))));
        // Failing that, a note that sounds the same will do.
        let found = same_pitch.or_else(|| {
            heads_to_tie.iter().position(|it| {
                it.note_and_event().is_some_and(|(_, left_mus)| {
                    match (left_mus.get_property(sym!("pitch")).downcast::<Pitch>(), right_pitch.downcast::<Pitch>()) {
                        (Some(p1), Some(p2)) => p1.tone_pitch() == p2.tone_pitch(),
                        _ => false,
                    }
                })
            })
        });
        if let Some(i) = found {
            let it = heads_to_tie.remove(i);
            if let Some((th, _)) = it.note_and_event() {
                // The end moment of the tied note is already stored.
                let skip = now - it.end_moment;
                an.tie_to(th, skip);
            }
        }
        Ok(())
    }

    fn start_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        tr.context().set_property(sym!("tieMelismaBusy"), Value::bool(!self.heads_to_tie.borrow().is_empty()))
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        let mut heads_to_tie = self.heads_to_tie.borrow_mut();
        // We might have dangling open ties like c~ d.  Close them, unless
        // the first note is still ongoing or we have tieWaitForNote set.
        if !to_bool(tr.get_property(sym!("tieWaitForNote"))) {
            let now = tr.now_mom();
            heads_to_tie.retain(|head| head.end_moment > now);
        }

        // Append now_heads and now_tied_heads to heads_to_tie for the next
        // time step.
        if self.event.get().is_some() {
            heads_to_tie.append(&mut self.now_heads.borrow_mut());
        }
        heads_to_tie.append(&mut self.now_tied_heads.borrow_mut());

        self.event.set(None);
        self.now_heads.borrow_mut().clear();
        self.now_tied_heads.borrow_mut().clear();
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(TiePerformer, "Tie_performer";
        "tie" => listen_tie,
    )
}

pub(crate) fn init() {
    add_translator("Tie_performer", listeners(), TiePerformer::create);
}
