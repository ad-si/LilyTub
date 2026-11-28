//! lily/ligature-engraver.cc (lily/include/ligature-engraver.hh)
//!
//! The abstract `Ligature_engraver` is the general framework for ligatures
//! of any kind.  It handles the start and stop events and collects the
//! note heads in between, but leaves creating the ligature spanner and
//! typesetting it to a concrete engraver.
//!
//! Upstream's concrete engravers derive from the class.  Here a concrete
//! engraver embeds a [`LigatureEngraver`] (through a
//! `CoherentLigatureEngraver`, for the engravers that produce a single
//! connected object of fixed width), implements [`LigatureEngraverImpl`]
//! for the pure virtual functions, and forwards its translator methods,
//! its `ligature` listener and its acknowledgers for `rest` and
//! `ligature_head` to the methods of the same name here, passing itself
//! where the base class calls a virtual function.

use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, sym};

use crate::engraver::{GrobInfo, non_null};
use crate::geometry::{LEFT, RIGHT};
use crate::grob::{Grob, Item, Spanner};
use crate::moment::Moment;
use crate::prob::Prob;
use crate::span_event_listener::SpanEventListener;
use crate::translator::Translator;

/// The pure virtual functions of `Ligature_engraver`.
pub trait LigatureEngraverImpl {
    fn create_ligature_spanner(&self, tr: &'static Translator) -> R<Spanner>;
    fn typeset_ligature(&self, tr: &'static Translator, ligature: Spanner, primitives: &[Item]) -> R<()>;
}

/// The state of `Ligature_engraver`.
pub struct LigatureEngraver {
    /// The stencil callback the heads of a ligature get; `()` for none.
    pub brew_ligature_primitive_proc: Cell<Value>,
    /// The concrete engravers register its listener (`listen_ligature`).
    pub ligature_listener: SpanEventListener,

    ligature: Cell<Option<Spanner>>,
    primitives: RefCell<Vec<Item>>,

    finished_ligature: Cell<Option<Spanner>>,
    finished_primitives: RefCell<Vec<Item>>,

    /// The moment where the ligature started.
    ligature_start_mom: Cell<Moment>,

    last_bound: Cell<Option<&'static Grob>>,
}

impl Default for LigatureEngraver {
    fn default() -> LigatureEngraver {
        LigatureEngraver::new()
    }
}

impl LigatureEngraver {
    pub fn new() -> LigatureEngraver {
        LigatureEngraver {
            brew_ligature_primitive_proc: Cell::new(Value::NIL),
            ligature_listener: SpanEventListener::unique(),
            ligature: Cell::new(None),
            primitives: RefCell::new(Vec::new()),
            finished_ligature: Cell::new(None),
            finished_primitives: RefCell::new(Vec::new()),
            ligature_start_mom: Cell::new(Moment::ZERO),
            last_bound: Cell::new(None),
        }
    }

    /// `ADD_DELEGATE_LISTENER (ligature)` of the concrete engravers.
    pub fn listen_ligature(&self, ev: &'static Prob) {
        self.ligature_listener.listen(ev);
    }

    pub fn pre_process_music(&self, tr: &'static Translator) -> R<()> {
        if self.ligature.get().is_some() && self.ligature_listener.get_stop().is_none() {
            tr.find_score_context()?.set_property(sym!("forbidBreak"), Value::TRUE)?;
        }
        Ok(())
    }

    pub fn process_music(&self, tr: &'static Translator, derived: &dyn LigatureEngraverImpl) -> R<()> {
        if let Some(ender) = self.ligature_listener.get_stop() {
            let Some(ligature) = self.ligature.get() else {
                ender.warning("cannot find start of ligature");
                return Ok(());
            };

            match self.last_bound.get() {
                None => ender.warning("no right bound"),
                Some(last_bound) => ligature.set_bound(RIGHT, last_bound)?,
            }

            let primitives = std::mem::take(&mut *self.primitives.borrow_mut());
            *self.finished_primitives.borrow_mut() = primitives;
            self.finished_ligature.set(Some(ligature));
            self.ligature.set(None);
        }
        self.last_bound.set(Grob::unsmob(tr.get_property(sym!("currentMusicalColumn"))));

        if let Some(starter) = self.ligature_listener.get_start() {
            if let Some(ligature) = self.ligature.get() {
                starter.warning("already have a ligature");
                ligature.warning("ligature was started here");
                return Ok(());
            }

            let ligature = derived.create_ligature_spanner(tr)?;
            self.ligature.set(Some(ligature));

            match Grob::unsmob(tr.get_property(sym!("currentMusicalColumn"))) {
                None => starter.warning("no left bound"),
                Some(bound) => ligature.set_bound(LEFT, bound)?,
            }

            self.ligature_start_mom.set(tr.now_mom());

            // TODO upstream: dump cause into make_item/spanner.
            // announce_grob (ligature_, starter->self_scm ());
        }
        Ok(())
    }

    pub fn stop_translation_timestep(&self, tr: &'static Translator, derived: &dyn LigatureEngraverImpl) -> R<()> {
        if let Some(finished_ligature) = self.finished_ligature.get() {
            let finished_primitives: Vec<Item> = self.finished_primitives.borrow().clone();
            if finished_primitives.is_empty() {
                finished_ligature.programming_error("Ligature_engraver::stop_translation_timestep (): junking empty ligature");
            } else {
                derived.typeset_ligature(tr, finished_ligature, &finished_primitives)?;
                self.finished_primitives.borrow_mut().clear();
            }
            self.finished_ligature.set(None);
        }

        self.ligature_listener.reset();
        Ok(())
    }

    pub fn finalize(&self, tr: &'static Translator, derived: &dyn LigatureEngraverImpl) -> R<()> {
        if let Some(finished_ligature) = self.finished_ligature.get() {
            let finished_primitives: Vec<Item> = self.finished_primitives.borrow().clone();
            derived.typeset_ligature(tr, finished_ligature, &finished_primitives)?;
            self.finished_primitives.borrow_mut().clear();
            self.finished_ligature.set(None);
        }
        if let Some(ligature) = self.ligature.get() {
            ligature.warning("unterminated ligature");
            ligature.suicide();
        }
        Ok(())
    }

    /// Virtual upstream, but no engraver overrides it.
    pub fn current_ligature(&self) -> Option<Spanner> {
        self.ligature.get()
    }

    /// `acknowledge_ligature_head (Grob_info_t<Item>)`.
    pub fn acknowledge_ligature_head(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let item = info.item_arg()?;
        if self.ligature.get().is_some() {
            self.primitives.borrow_mut().push(item);
            let proc = self.brew_ligature_primitive_proc.get();
            if !proc.is_nil() {
                item.set_property(sym!("stencil"), proc)?;
            }
        }
        Ok(())
    }

    pub fn acknowledge_rest(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        if let Some(ligature) = self.ligature.get() {
            let cause = non_null(info.event_cause()?, "Ligature_engraver::acknowledge_rest", "the event of a rest")?;
            cause.warning("ignoring rest: ligature may not contain rest");
            ligature.warning("ligature was started here");
            // TODO upstream: maybe better should stop ligature here rather
            // than ignoring the rest?
        }
        Ok(())
    }
}
