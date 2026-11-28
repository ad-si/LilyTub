//! lily/tie-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value, equal, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, announce_end_grob, lookup_acknowledger, make_spanner};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, LEFT, RIGHT, START};
use crate::grob::{Grob, Spanner};
use crate::layout::{tie, tie_column};
use crate::moment::Moment;
use crate::pitch::Pitch;
use crate::prob::{Prob, as_stream_event, assign_event_once};
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator, get_event_length_at};
use crate::translator_listeners;
use crate::warn;

/// A note head waiting for the head it is tied to.
#[derive(Clone, Copy)]
struct HeadEventTuple {
    head: &'static Grob,
    end_moment: Moment,
    tie_stream_event: Option<&'static Prob>,
    tie_event: Option<&'static Prob>,
    tie: Spanner,
    /// Whether a tie from the same moment has been made.  Without this,
    /// the c and e of `<c e g>~ g` would be reported as unterminated ties.
    tie_from_chord_created: bool,
}

/// Manufactures ties: acknowledges note heads, and connects the notes
/// that finish at this time with the notes that start at this time if
/// there is a tie event.
///
/// TODO upstream: remove the dependency on musical info; tie on the basis
/// of position and duration-log of the heads, not of the events.
pub struct TieEngraver {
    /// Whether the tie event has been processed and can be dropped, or
    /// is to be kept for later portions of a split note.
    event_processed: Cell<bool>,
    event: Cell<Option<&'static Prob>>,
    now_heads: RefCell<Vec<&'static Grob>>,
    heads_to_tie: RefCell<Vec<HeadEventTuple>>,
    ties: RefCell<Vec<Spanner>>,
    tie_column: Cell<Option<Spanner>>,
}

/// If `tie_from_chord_created` is set, another note of the same moment
/// made a tie, so this one is not necessarily unterminated.
fn report_unterminated_tie(tie_start: &HeadEventTuple) {
    if !tie_start.tie_from_chord_created {
        tie_start.tie.warning("unterminated tie");
        tie_start.tie.suicide();
    }
}

/// Whether the end of an event was made by a split in
/// `Completion_heads_engraver` rather than by user input.
fn has_autosplit_end(event: Option<&Prob>) -> bool {
    match event {
        Some(event) => to_bool(event.get_property(sym!("autosplit-end"))),
        None => false,
    }
}

impl TieEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(TieEngraver {
            event_processed: Cell::new(false),
            event: Cell::new(None),
            now_heads: RefCell::new(Vec::new()),
            heads_to_tie: RefCell::new(Vec::new()),
            ties: RefCell::new(Vec::new()),
            tie_column: Cell::new(None),
        }))
    }

    fn listen_tie(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        if !to_bool(tr.get_property(sym!("skipTypesetting"))) {
            assign_event_once(&self.event, ev);
        }
        Ok(())
    }

    fn report_all_unterminated(&self) {
        for tup in self.heads_to_tie.borrow().iter() {
            report_unterminated_tie(tup);
        }
        self.heads_to_tie.borrow_mut().clear();
    }

    fn tie_notehead(&self, tr: &'static Translator, h: &'static Grob, enharmonic: bool) -> R<bool> {
        let mut found = false;

        let count = self.heads_to_tie.borrow().len();
        for i in 0..count {
            let tup = self.heads_to_tie.borrow()[i];
            let th = tup.head;
            let right_ev = h.event_cause()?;
            let left_ev = th.event_cause()?;

            // Maybe positions should be checked, too.
            let (Some(right_ev), Some(left_ev)) = (right_ev, left_ev) else { continue };

            // A tie is made only if the pitches are equal, and not if the
            // end of the event was made by Completion_heads_engraver.
            let p1 = left_ev.get_property(sym!("pitch"));
            let p2 = right_ev.get_property(sym!("pitch"));
            let same_pitch = if enharmonic {
                match (p1.downcast::<Pitch>(), p2.downcast::<Pitch>()) {
                    (Some(p1), Some(p2)) => p1.tone_pitch() == p2.tone_pitch(),
                    _ => false,
                }
            } else {
                equal(p1, p2)
            };
            if same_pitch && !has_autosplit_end(Some(left_ev)) {
                let p = tup.tie;
                let end = tup.end_moment;

                // A tuple is made only for one of the two events.
                let cause = tup.tie_event.or(tup.tie_stream_event).expect("Head_event_tuple without a tie event");

                announce_end_grob(tr, p.grob(), cause.value())?;

                tie::set_head(p, LEFT, th)?;
                tie::set_head(p, RIGHT, h)?;

                let direction = cause.get_property(sym!("direction"));
                if Direction::is_scm(direction) {
                    p.set_property(sym!("direction"), Direction::from_value(direction).to_value())?;
                }

                self.ties.borrow_mut().push(p);
                self.heads_to_tie.borrow_mut().remove(i);
                found = true;
                // The other tied notes ending at the same moment
                // (assumed to have started together as well) must not
                // trigger an "unterminated tie" warning: `<c e g>~ g`.
                for other in self.heads_to_tie.borrow_mut().iter_mut().rev() {
                    if other.end_moment == end {
                        other.tie_from_chord_created = true;
                    }
                }
                break;
            }
        }
        Ok(found)
    }

    fn acknowledge_note_head(&self, tr: &'static Translator, i: GrobInfo) -> R<()> {
        let h = i.grob();

        self.now_heads.borrow_mut().push(h);

        if !self.tie_notehead(tr, h, false)? {
            self.tie_notehead(tr, h, true)?;
        }

        let ties: Vec<Spanner> = self.ties.borrow().clone();
        if !ties.is_empty() && self.tie_column.get().is_none() {
            self.tie_column.set(Some(make_spanner(tr, "TieColumn", ties[0].self_scm())?));
        }

        if let Some(column) = self.tie_column.get() {
            for tie in ties {
                tie_column::add_tie(column, tie)?;
            }
        }
        Ok(())
    }

    fn typeset_tie(&self, her: Spanner) -> R<()> {
        let mut left_head = tie::head(her, LEFT)?;
        let mut right_head = tie::head(her, RIGHT)?;

        if left_head.is_none() || right_head.is_none() {
            warn::warning("lonely tie", "");
            if left_head.is_none() {
                left_head = right_head;
            } else {
                right_head = left_head;
            }
        }

        // Upstream uses the heads unchecked; both are missing only for a
        // tie that never got a head.
        let (Some(left_head), Some(right_head)) = (left_head, right_head) else {
            return lilypot_scheme::error::misc(
                "Tie_engraver::typeset_tie",
                "tie ~a has no head at all: GNU LilyPond dereferences a null pointer",
                &[her.self_scm()],
            );
        };
        her.set_bound(LEFT, left_head.grob())?;
        her.set_bound(RIGHT, right_head.grob())
    }
}

fn listeners() -> Value {
    translator_listeners!(TieEngraver, "Tie_engraver";
        "tie" => listen_tie,
    )
}

impl TranslatorImpl for TieEngraver {
    fn class_name(&self) -> &'static str {
        "Tie_engraver"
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
        let table = engraver_acknowledgers!(TieEngraver, "Tie_engraver";
            "note_head" => acknowledge_note_head,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        let busy =
            self.event.get().is_some() || self.heads_to_tie.borrow().iter().any(|t| t.tie_event.is_some() || t.tie_stream_event.is_some());

        if busy {
            tr.context().set_property(sym!("tieMelismaBusy"), Value::TRUE)?;
        }
        Ok(())
    }

    fn start_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        if !self.heads_to_tie.borrow().is_empty() && !to_bool(tr.get_property(sym!("tieWaitForNote"))) {
            let now = tr.now_mom();
            let mut heads_to_tie = self.heads_to_tie.borrow_mut();
            let mut i = heads_to_tie.len();
            while i > 0 {
                i -= 1;
                if now > heads_to_tie[i].end_moment {
                    report_unterminated_tie(&heads_to_tie[i]);
                    heads_to_tie.remove(i);
                }
            }
        }

        let busy = !self.heads_to_tie.borrow().is_empty();
        tr.context().set_property(sym!("tieMelismaBusy"), Value::bool(busy))
    }

    fn process_acknowledged(&self, tr: &'static Translator) -> R<()> {
        let wait = to_bool(tr.get_property(sym!("tieWaitForNote")));
        if !self.ties.borrow().is_empty() {
            if !wait {
                self.report_all_unterminated();
            }

            let ties: Vec<Spanner> = self.ties.borrow().clone();
            for tie in ties {
                self.typeset_tie(tie)?;
            }

            self.ties.borrow_mut().clear();
            self.tie_column.set(None);
        }

        let mut new_heads_to_tie: Vec<HeadEventTuple> = Vec::new();

        let now_heads: Vec<&'static Grob> = self.now_heads.borrow().clone();
        for head in now_heads {
            // There may be no event, e.g. for an ambitus.
            let Some(left_ev) = head.event_cause()? else { continue };

            // Only real notes cause ties, not e.g. pitched trills.
            if !left_ev.in_event_class(sym!("note-event")) {
                continue;
            }

            let left_articulations = left_ev.get_property(sym!("articulations"));

            let mut tie_event: Option<&'static Prob> = None;
            let tie_stream_event = self.event.get();
            let mut s = left_articulations;
            while tie_event.is_none() && tie_stream_event.is_none() {
                let Some(p) = s.as_pair() else { break };
                s = p.cdr();
                let Some(ev) = as_stream_event(p.car()) else { continue };

                if ev.in_event_class(sym!("tie-event")) {
                    tie_event = Some(ev);
                }
            }

            if let Some(cause) = tie_event.or(tie_stream_event)
                && !has_autosplit_end(Some(left_ev))
            {
                self.event_processed.set(true);

                let tie = make_spanner(tr, "Tie", cause.value())?;
                let now = tr.now_mom();
                new_heads_to_tie.push(HeadEventTuple {
                    head,
                    end_moment: now + get_event_length_at(left_ev, now),
                    tie_stream_event,
                    tie_event,
                    tie,
                    tie_from_chord_created: false,
                });
            }
        }

        if !wait && !new_heads_to_tie.is_empty() {
            self.report_all_unterminated();
        }

        self.heads_to_tie.borrow_mut().extend(new_heads_to_tie);

        self.now_heads.borrow_mut().clear();
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        // The event is dropped only once it has been processed with at
        // least one appropriate note.
        if self.event_processed.get() {
            self.event.set(None);
        }

        self.event_processed.set(false);
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Tie_engraver", listeners(), TieEngraver::create);
}
