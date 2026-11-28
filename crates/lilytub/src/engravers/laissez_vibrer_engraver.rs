//! lily/laissez-vibrer-engraver.cc
//! (lily/include/laissez-vibrer-engraver.hh)
//!
//! Upstream's `Repeat_tie_engraver` derives from `Laissez_vibrer_engraver`
//! and overrides three virtual functions that name its event class and its
//! grobs.  Here these are the data of a [`SemiTieKind`]; an engraver of
//! the derived class embeds a [`LaissezVibrerEngraver`] made with its own
//! kind and forwards its listener, its acknowledger and
//! `stop_translation_timestep` to it.

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, intern, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::{Grob, pointer_group_interface};
use crate::prob::{Prob, as_stream_event, assign_event_once};
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

/// What the virtual functions of `Laissez_vibrer_engraver` return.
pub struct SemiTieKind {
    /// `is_my_event_class`: the event class of the articulations of a
    /// chord that make a tie, e.g. `laissez-vibrer-event`.
    pub event_class: &'static str,
    /// `make_my_tie`: the grob name of the tie.
    pub tie: &'static str,
    /// `make_my_column`: the grob name of the tie column.
    pub column: &'static str,
}

pub const LAISSEZ_VIBRER: SemiTieKind =
    SemiTieKind { event_class: "laissez-vibrer-event", tie: "LaissezVibrerTie", column: "LaissezVibrerTieColumn" };

/// `Laissez_vibrer_engraver`, also as the base of `Repeat_tie_engraver`.
pub struct LaissezVibrerEngraver {
    kind: &'static SemiTieKind,
    event: Cell<Option<&'static Prob>>,
    lv_column: Cell<Option<&'static Grob>>,
    lv_ties: RefCell<Vec<&'static Grob>>,
}

impl LaissezVibrerEngraver {
    pub fn new(kind: &'static SemiTieKind) -> LaissezVibrerEngraver {
        LaissezVibrerEngraver { kind, event: Cell::new(None), lv_column: Cell::new(None), lv_ties: RefCell::new(Vec::new()) }
    }

    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(LaissezVibrerEngraver::new(&LAISSEZ_VIBRER)))
    }

    pub fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.event.set(None);
        self.lv_column.set(None);
        self.lv_ties.borrow_mut().clear();
        Ok(())
    }

    pub fn listen_laissez_vibrer(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        assign_event_once(&self.event, ev);
        Ok(())
    }

    fn is_my_event_class(&self, ev: &Prob) -> bool {
        ev.in_event_class(intern(self.kind.event_class))
    }

    pub fn acknowledge_note_head(&self, tr: &'static Translator, inf: GrobInfo) -> R<()> {
        // The heard event is for all note heads; an individual event is
        // for just a single note head (attached as an articulation inside
        // a chord).
        let mut tie_ev = self.event.get();
        let note_ev = inf.event_cause()?;
        if tie_ev.is_none()
            && let Some(note_ev) = note_ev
            && note_ev.in_event_class(sym!("note-event"))
        {
            let articulations = note_ev.get_property(sym!("articulations"));
            tie_ev = articulations.iter().filter_map(as_stream_event).find(|ev| self.is_my_event_class(ev));
        }

        let Some(tie_ev) = tie_ev else { return Ok(()) };

        let cause = tie_ev.value();

        let lv_tie = make_item(tr, self.kind.tie, cause)?.grob();

        let lv_column = match self.lv_column.get() {
            Some(lv_column) => lv_column,
            None => {
                let lv_column = make_item(tr, self.kind.column, lv_tie.self_scm())?.grob();
                self.lv_column.set(Some(lv_column));
                lv_column
            }
        };

        lv_tie.set_object(sym!("note-head"), inf.grob().self_scm());

        pointer_group_interface::add_grob(lv_column, sym!("ties"), lv_tie)?;

        let direction = tie_ev.get_property(sym!("direction"));
        if Direction::is_scm(direction) {
            lv_tie.set_property(sym!("direction"), Direction::from_value(direction).to_value())?;
        }

        lv_tie.set_y_parent(Some(lv_column));

        self.lv_ties.borrow_mut().push(lv_tie);
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(LaissezVibrerEngraver, "Laissez_vibrer_engraver";
        "laissez_vibrer" => listen_laissez_vibrer,
    )
}

impl TranslatorImpl for LaissezVibrerEngraver {
    fn class_name(&self) -> &'static str {
        "Laissez_vibrer_engraver"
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
        let table = engraver_acknowledgers!(LaissezVibrerEngraver, "Laissez_vibrer_engraver";
            "note_head" => acknowledge_note_head,
        );
        lookup_acknowledger(table, sym)
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        LaissezVibrerEngraver::stop_translation_timestep(self, tr)
    }
}

pub(crate) fn init() {
    add_translator("Laissez_vibrer_engraver", listeners(), LaissezVibrerEngraver::create);
}
