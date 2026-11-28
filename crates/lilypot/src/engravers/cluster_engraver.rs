//! lily/cluster-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value, number, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item, make_spanner};
use crate::geometry::{Direction, LEFT, RIGHT, START};
use crate::grob::{Item, Spanner, add_bound_item, pointer_group_interface};
use crate::pitch::Pitch;
use crate::prob::Prob;
use crate::scm::to_i32;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::{engraver_acknowledgers, translator_listeners};

pub struct ClusterSpannerEngraver {
    cluster_notes: RefCell<Vec<&'static Prob>>,
    beacon: Cell<Option<Item>>,

    spanner: Cell<Option<Spanner>>,
    finished_spanner: Cell<Option<Spanner>>,
}

impl ClusterSpannerEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(ClusterSpannerEngraver {
            cluster_notes: RefCell::new(Vec::new()),
            beacon: Cell::new(None),
            spanner: Cell::new(None),
            finished_spanner: Cell::new(None),
        }))
    }

    fn typeset_grobs(&self) -> R<()> {
        if let Some(finished) = self.finished_spanner.get() {
            if finished.get_bound(RIGHT)?.is_none() {
                // Upstream passes a null left bound on without checking.
                let Some(left) = finished.get_bound(LEFT)? else {
                    return lilypot_scheme::error::misc("Cluster_spanner_engraver", "cluster spanner without left bound", &[]);
                };
                finished.set_bound(RIGHT, left.grob())?;
            }

            self.finished_spanner.set(None);
        }
        self.beacon.set(None);
        Ok(())
    }

    fn listen_cluster_note(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.cluster_notes.borrow_mut().push(ev);
        Ok(())
    }

    fn acknowledge_note_column(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        info.item_arg()?;
        if self.beacon.get().is_none() {
            self.finished_spanner.set(self.spanner.get());
            self.spanner.set(None);
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(ClusterSpannerEngraver, "Cluster_spanner_engraver";
        "cluster_note" => listen_cluster_note,
    )
}

impl TranslatorImpl for ClusterSpannerEngraver {
    fn class_name(&self) -> &'static str {
        "Cluster_spanner_engraver"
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
        let table = engraver_acknowledgers!(ClusterSpannerEngraver, "Cluster_spanner_engraver";
            "note_column" => acknowledge_note_column,
        );
        lookup_acknowledger(table, sym)
    }

    fn finalize(&self, _tr: &'static Translator) -> R<()> {
        self.typeset_grobs()?;
        self.finished_spanner.set(self.spanner.get());
        self.spanner.set(None);
        self.typeset_grobs()
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        let cluster_notes: Vec<&'static Prob> = self.cluster_notes.borrow().clone();
        if !cluster_notes.is_empty() {
            let c0scm = tr.get_property(sym!("middleCPosition"));

            let c0 = if number::is_number(c0scm) { to_i32(c0scm) } else { 0 };
            let mut pmax = i32::MIN;
            let mut pmin = i32::MAX;

            for note in &cluster_notes {
                let pit = note.get_property(sym!("pitch")).downcast::<Pitch>();

                let p = pit.map_or(0, |pit| pit.steps()) + c0;

                pmax = pmax.max(p);
                pmin = pmin.min(p);
            }

            let beacon = make_item(tr, "ClusterSpannerBeacon", cluster_notes[0].value())?;
            self.beacon.set(Some(beacon));
            beacon.set_property(sym!("positions"), Value::cons(Value::int(i64::from(pmin)), Value::int(i64::from(pmax))))?;
        }

        // A beacon exists only in a time step with cluster notes: the
        // first one is there to be the cause.
        if self.beacon.get().is_some() && self.spanner.get().is_none() {
            self.spanner.set(Some(make_spanner(tr, "ClusterSpanner", cluster_notes[0].value())?));
        }

        if let (Some(beacon), Some(spanner)) = (self.beacon.get(), self.spanner.get()) {
            add_bound_item(spanner, beacon.grob())?;
            pointer_group_interface::add_grob(spanner.grob(), sym!("columns"), beacon.grob())?;
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.typeset_grobs()?;
        self.cluster_notes.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Cluster_spanner_engraver", listeners(), ClusterSpannerEngraver::create);
}
