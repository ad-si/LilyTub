//! The base class of lily/slur-engraver.cc (lily/include/slur-engraver.hh):
//! the state and the non-virtual member functions of `Slur_engraver`, which
//! `Phrasing_slur_engraver` inherits.
//!
//! Upstream 2.26.0 has no class of this name (older versions called the
//! shared base `Slur_proto_engraver`): `Phrasing_slur_engraver` derives
//! from `Slur_engraver` and overrides five virtual functions.  Here those
//! functions are the data of a [`SlurKind`], and both engravers embed a
//! [`SlurProtoEngraver`] made for their kind.

use std::cell::RefCell;

use lilypot_scheme::{R, Value, equal, error, intern, sym};

use crate::engraver::{GrobInfo, announce_end_grob, make_spanner_sym};
use crate::geometry::{CENTER, DOWN, Direction, LEFT, RIGHT, START, STOP, UP};
use crate::grob::{Grob, Spanner, extract_grob_set};
use crate::layout::slur;
use crate::prob::{Prob, as_stream_event};
use crate::scm::to_bool;
use crate::translator::Translator;

/// What the virtual functions of `Slur_engraver` return for a class.
pub struct SlurKind {
    /// `event_symbol ()`: the class of the articulations of a note that
    /// make slurs, e.g. `slur-event`.
    pub event_symbol: &'static str,
    /// `grob_symbol ()`, e.g. `Slur`.
    pub grob_symbol: &'static str,
    /// `object_name ()`, for messages, e.g. `slur`.
    pub object_name: &'static str,
    /// Whether `double_property ()` reads the context property
    /// `doubleSlurs` (`Slur_engraver`) or is false
    /// (`Phrasing_slur_engraver`).
    pub reads_double_slurs: bool,
    /// Whether `set_melisma ()` sets the context property `slurMelismaBusy`
    /// (`Slur_engraver`) or does nothing (`Phrasing_slur_engraver`).
    pub sets_melisma: bool,
}

impl SlurKind {
    /// `Slur_engraver` itself.
    pub const SLUR: SlurKind =
        SlurKind { event_symbol: "slur-event", grob_symbol: "Slur", object_name: "slur", reads_double_slurs: true, sets_melisma: true };
    /// `Phrasing_slur_engraver`.
    pub const PHRASING_SLUR: SlurKind = SlurKind {
        event_symbol: "phrasing-slur-event",
        grob_symbol: "PhrasingSlur",
        object_name: "phrasing slur",
        reads_double_slurs: false,
        sets_melisma: false,
    };
}

/// A slur event and, for a slur on a note inside a chord, that note's
/// event (`Slur_engraver::Event_info`).
#[derive(Clone, Copy)]
pub struct EventInfo {
    pub slur: &'static Prob,
    pub note: Option<&'static Prob>,
}

pub struct SlurProtoEngraver {
    kind: SlurKind,
    start_events: RefCell<Vec<EventInfo>>,
    stop_events: RefCell<Vec<EventInfo>>,
    /// The slurs starting (first) and ending (second) at a note of a
    /// chord, by note event; upstream's pair of multimaps, which keep
    /// entries with the same key in the order of insertion.
    note_slurs: [RefCell<Vec<(&'static Prob, Spanner)>>; 2],
    slurs: RefCell<Vec<Spanner>>,
    end_slurs: RefCell<Vec<Spanner>>,
    /// Objects that we need for formatting, e.g. scripts and ties.
    objects_to_acknowledge: RefCell<Vec<&'static Grob>>,
}

/// The index of a direction in `note_slurs`.
fn drul_index(d: Direction) -> usize {
    usize::from(d > CENTER)
}

impl SlurProtoEngraver {
    pub fn new(kind: SlurKind) -> SlurProtoEngraver {
        SlurProtoEngraver {
            kind,
            start_events: RefCell::new(Vec::new()),
            stop_events: RefCell::new(Vec::new()),
            note_slurs: [RefCell::new(Vec::new()), RefCell::new(Vec::new())],
            slurs: RefCell::new(Vec::new()),
            end_slurs: RefCell::new(Vec::new()),
            objects_to_acknowledge: RefCell::new(Vec::new()),
        }
    }

    pub fn kind(&self) -> &SlurKind {
        &self.kind
    }

    /// `double_property ()`
    pub fn double_property(&self, tr: &'static Translator) -> bool {
        self.kind.reads_double_slurs && to_bool(tr.get_property(sym!("doubleSlurs")))
    }

    /// `set_melisma (bool)`
    pub fn set_melisma(&self, tr: &'static Translator, m: bool) -> R<()> {
        if self.kind.sets_melisma {
            tr.context().set_property(sym!("slurMelismaBusy"), Value::bool(m))?;
        }
        Ok(())
    }

    /// A slur on an in-chord note is not actually announced as an event but
    /// rather produced by the note listener.
    pub fn listen_note_slur(&self, ev: &'static Prob, note: Option<&'static Prob>) {
        let d = Direction::from_value(ev.get_property(sym!("span-direction")));
        if d == START {
            self.start_events.borrow_mut().push(EventInfo { slur: ev, note });
        } else if d == STOP {
            self.stop_events.borrow_mut().push(EventInfo { slur: ev, note });
        } else {
            ev.warning(&format!("direction of {} invalid: {}", ev.name(), d.0));
        }
    }

    pub fn listen_slur(&self, ev: &'static Prob) {
        self.listen_note_slur(ev, None);
    }

    pub fn listen_note(&self, ev: &'static Prob) -> R<()> {
        let event_symbol = intern(self.kind.event_symbol);
        let mut arts = ev.get_property(sym!("articulations"));
        while let Some(p) = arts.as_pair() {
            arts = p.cdr();
            // Upstream uses the articulation without checking that it is an
            // event.
            let Some(art) = as_stream_event(p.car()) else {
                return error::misc("Slur_engraver::listen_note", "articulation is not a stream event", &[p.car()]);
            };
            if art.in_event_class(event_symbol) {
                self.listen_note_slur(art, Some(ev));
            }
        }
        Ok(())
    }

    pub fn acknowledge_note_column(&self, info: GrobInfo) -> R<()> {
        let e = info.item_arg()?.grob();
        let slurs: Vec<Spanner> = self.slurs.borrow().clone();
        for s in slurs.iter().rev() {
            slur::add_column(*s, e)?;
        }
        let end_slurs: Vec<Spanner> = self.end_slurs.borrow().clone();
        for s in end_slurs.iter().rev() {
            slur::add_column(*s, e)?;
        }
        // Now cater for slurs starting/ending at a notehead: those override
        // the column bounds
        if self.note_slurs[0].borrow().is_empty() && self.note_slurs[1].borrow().is_empty() {
            return Ok(());
        }
        let heads = extract_grob_set(Some(e), sym!("note-heads"))?;
        for head in heads.iter().rev() {
            if let Some(ev) = head.event_cause()? {
                for d in [LEFT, RIGHT] {
                    let matching: Vec<Spanner> = self.note_slurs[drul_index(d)]
                        .borrow()
                        .iter()
                        .filter(|(note, _)| std::ptr::eq(*note, ev))
                        .map(|(_, s)| *s)
                        .collect();
                    for s in matching {
                        s.set_bound(d, head)?;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn acknowledge_extra_object(&self, info: GrobInfo) {
        self.objects_to_acknowledge.borrow_mut().push(info.grob());
    }

    pub fn acknowledge_script(&self, info: GrobInfo) {
        if !info.grob().internal_has_interface(sym!("dynamic-interface")) {
            self.acknowledge_extra_object(info);
        }
    }

    pub fn finalize(&self) {
        for s in self.slurs.borrow().iter() {
            s.warning(&format!("unterminated {}", self.kind.object_name));
            s.suicide();
        }
        self.slurs.borrow_mut().clear();
    }

    /// Upstream also takes a grob to use as the cause when `evi` has no
    /// slur event, which never happens: an `Event_info` is only made for a
    /// slur event.
    pub fn create_slur(&self, tr: &'static Translator, spanner_id: Value, evi: EventInfo, dir: Direction, left_broken: bool) -> R<()> {
        // Looked up only when needed (upstream: "efficiency").
        let ccc = if left_broken { Grob::unsmob(tr.get_property(sym!("currentCommandColumn"))) } else { None };
        let set_left_bound = |slur: Spanner| -> R<()> {
            if left_broken {
                // Upstream uses the column without checking that there is
                // one.
                let Some(ccc) = ccc else {
                    return error::misc("Slur_engraver::create_slur", "no command column", &[]);
                };
                slur.set_bound(LEFT, ccc)?;
            }
            Ok(())
        };
        let grob_symbol = intern(self.kind.grob_symbol);
        let cause = evi.slur.value();
        let slur = make_spanner_sym(tr, grob_symbol, cause)?;
        slur.set_property(sym!("spanner-id"), spanner_id)?;
        if dir != CENTER {
            // `set_grob_direction`
            slur.set_property(sym!("direction"), dir.to_value())?;
        }
        set_left_bound(slur)?;
        self.slurs.borrow_mut().push(slur);
        if let Some(note) = evi.note {
            self.note_slurs[drul_index(START)].borrow_mut().push((note, slur));
        }

        if self.double_property(tr) {
            slur.set_property(sym!("direction"), DOWN.to_value())?;
            let slur = make_spanner_sym(tr, grob_symbol, cause)?;
            slur.set_property(sym!("spanner-id"), spanner_id)?;
            slur.set_property(sym!("direction"), UP.to_value())?;
            set_left_bound(slur)?;
            self.slurs.borrow_mut().push(slur);
            if let Some(note) = evi.note {
                self.note_slurs[drul_index(START)].borrow_mut().push((note, slur));
            }
        }
        Ok(())
    }

    /// Whether the start event `ev` with spanner id `id` should make a new
    /// slur.  `event_idx` is the index of the event in the list of start
    /// events, from which it is removed when it clashes with a slur that
    /// was running before this time step (one of the first `old_slurs`).
    pub fn can_create_slur(&self, id: Value, old_slurs: usize, event_idx: Option<usize>, ev: &'static Prob) -> R<bool> {
        let mut j = self.slurs.borrow().len();
        while j > 0 {
            j -= 1;
            let slur = self.slurs.borrow()[j];
            let updown = Direction::from_value(ev.get_property(sym!("direction")));

            // Check if we already have a slur with the same spanner-id.
            if equal(id, slur.get_property(sym!("spanner-id"))?) {
                if j < old_slurs {
                    // We already have an old slur, so give a warning and
                    // completely ignore the new slur.
                    ev.warning(&format!("already have {}", self.kind.object_name));
                    if let Some(event_idx) = event_idx {
                        self.start_events.borrow_mut().remove(event_idx);
                    }
                    return Ok(false);
                }

                // If this slur event has no direction, it will not
                // contribute anything new to the existing slur(s), so we can
                // ignore it.
                if updown == CENTER {
                    return Ok(false);
                }

                let Some(c) = slur.event_cause()? else {
                    slur.programming_error(&format!("{} without a cause", self.kind.object_name));
                    return Ok(true);
                };

                let slur_dir = Direction::from_value(c.get_property(sym!("direction")));

                // If the existing slur does not have a direction yet, we'd
                // rather take the new one.
                if slur_dir == CENTER {
                    slur.suicide();
                    self.slurs.borrow_mut().remove(j);
                    return Ok(true);
                }

                // If the existing slur has the same direction as ours, drop
                // ours
                if slur_dir == updown {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    pub fn try_to_end(&self, evi: EventInfo) -> R<bool> {
        let id = evi.slur.get_property(sym!("spanner-id"));

        // Find the slurs that are ended with this event (by checking the
        // spanner-id)
        let mut ended = false;
        let mut j = self.slurs.borrow().len();
        while j > 0 {
            j -= 1;
            let slur = self.slurs.borrow()[j];
            if equal(id, slur.get_property(sym!("spanner-id"))?) {
                ended = true;
                self.end_slurs.borrow_mut().push(slur);
                if let Some(note) = evi.note {
                    self.note_slurs[drul_index(STOP)].borrow_mut().push((note, slur));
                }
                self.slurs.borrow_mut().remove(j);
            }
        }
        Ok(ended)
    }

    pub fn process_music(&self, tr: &'static Translator) -> R<()> {
        let mut i = 0;
        while i < self.stop_events.borrow().len() {
            let evi = self.stop_events.borrow()[i];
            let id = evi.slur.get_property(sym!("spanner-id"));
            let ended = self.try_to_end(evi)?;
            if ended {
                // Ignore redundant stop events for this id
                let mut stop_events = self.stop_events.borrow_mut();
                let mut j = stop_events.len();
                loop {
                    j -= 1;
                    if j <= i {
                        break;
                    }
                    if equal(id, stop_events[j].slur.get_property(sym!("spanner-id"))) {
                        stop_events.remove(j);
                    }
                }
            } else {
                evi.slur.warning(&format!("cannot end {}", self.kind.object_name));
            }
            i += 1;
        }

        let old_slurs = self.slurs.borrow().len();
        let mut i = self.start_events.borrow().len();
        while i > 0 {
            i -= 1;
            let evi = self.start_events.borrow()[i];
            let ev = evi.slur;
            let id = ev.get_property(sym!("spanner-id"));
            let updown = Direction::from_value(ev.get_property(sym!("direction")));

            if self.can_create_slur(id, old_slurs, Some(i), ev)? {
                self.create_slur(tr, id, evi, updown, false)?;
            }
        }

        let busy = !self.slurs.borrow().is_empty();
        self.set_melisma(tr, busy)
    }

    pub fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        let end_slurs: Vec<Spanner> = self.end_slurs.borrow().clone();
        let slurs: Vec<Spanner> = self.slurs.borrow().clone();
        if let Some(g) = Grob::unsmob(tr.get_property(sym!("currentCommandColumn"))) {
            for s in &end_slurs {
                slur::add_extra_encompass(*s, g)?;
            }

            if self.start_events.borrow().is_empty() {
                for s in &slurs {
                    slur::add_extra_encompass(*s, g)?;
                }
            }
        }

        for s in &end_slurs {
            if s.get_bound(RIGHT)?.is_none() {
                // Upstream uses the column without checking that there is
                // one.
                let Some(col) = Grob::unsmob(tr.get_property(sym!("currentMusicalColumn"))) else {
                    return error::misc("Slur_engraver::stop_translation_timestep", "no musical column", &[]);
                };
                s.set_bound(RIGHT, col)?;
            }
            announce_end_grob(tr, s.grob(), Value::NIL)?;
        }

        let objects: Vec<&'static Grob> = self.objects_to_acknowledge.borrow().clone();
        for object in objects {
            slur::auxiliary_acknowledge_extra_object(object, &slurs, &end_slurs)?;
        }

        self.note_slurs[0].borrow_mut().clear();
        self.note_slurs[1].borrow_mut().clear();
        self.objects_to_acknowledge.borrow_mut().clear();
        self.end_slurs.borrow_mut().clear();
        self.start_events.borrow_mut().clear();
        self.stop_events.borrow_mut().clear();
        Ok(())
    }
}
