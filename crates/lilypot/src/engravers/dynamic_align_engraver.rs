//! lily/dynamic-align-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_spanner};
use crate::engraver_acknowledgers;
use crate::geometry::{CENTER, Direction, LEFT, RIGHT, START};
use crate::grob::{Grob, Spanner};
use crate::layout::directional_element_interface::{get_grob_direction, set_grob_direction};
use crate::layout::{axis_group_interface, side_position_interface};
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::warn;

pub struct DynamicAlignEngraver {
    line: Cell<Option<Spanner>>,
    /// A spanner broken by hand; not used for new grobs.
    ended_line: Cell<Option<Spanner>>,
    current_dynamic_spanner: Cell<Option<Spanner>>,
    ended: RefCell<Vec<Spanner>>,
    started: RefCell<Vec<Spanner>>,
    scripts: RefCell<Vec<&'static Grob>>,
    support: RefCell<Vec<&'static Grob>>,

    /// Upstream keeps a set; only membership matters.
    running: RefCell<Vec<Spanner>>,
}

impl DynamicAlignEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(DynamicAlignEngraver {
            line: Cell::new(None),
            ended_line: Cell::new(None),
            current_dynamic_spanner: Cell::new(None),
            ended: RefCell::new(Vec::new()),
            started: RefCell::new(Vec::new()),
            scripts: RefCell::new(Vec::new()),
            support: RefCell::new(Vec::new()),
            running: RefCell::new(Vec::new()),
        }))
    }

    fn create_line_spanner(&self, tr: &'static Translator, cause: &'static Grob) -> R<Spanner> {
        match self.line.get() {
            Some(line) => Ok(line),
            None => {
                let line = make_spanner(tr, "DynamicLineSpanner", cause.self_scm())?;
                self.line.set(Some(line));
                Ok(line)
            }
        }
    }

    fn acknowledge_end_dynamic(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let sp = info.spanner_arg()?;
        self.ended.borrow_mut().push(sp);

        let Some(line) = self.line.get() else { return Ok(()) };

        // If the break flag is set, store the current spanner and let new
        // dynamics create a new spanner.
        let spanner_broken = self.current_dynamic_spanner.get() == Some(sp) && to_bool(sp.get_property(sym!("spanner-broken"))?);
        if spanner_broken {
            if self.ended_line.get().is_some() {
                warn::programming_error("already have a force-ended DynamicLineSpanner.", "");
            }
            self.ended_line.set(Some(line));
            self.line.set(None);
            self.current_dynamic_spanner.set(None);
        }
        Ok(())
    }

    fn acknowledge_footnote_spanner(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let parent = info.grob().get_y_parent();
        if let Some(line) = self.line.get()
            && parent.is_some_and(|parent| parent.internal_has_interface(sym!("dynamic-interface")))
        {
            axis_group_interface::add_element(line.grob(), info.grob())?;
        }
        Ok(())
    }

    fn acknowledge_rhythmic_head(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.support.borrow_mut().push(info.grob());
        Ok(())
    }

    fn acknowledge_stem(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.support.borrow_mut().push(info.grob());
        Ok(())
    }

    fn acknowledge_dynamic(&self, tr: &'static Translator, info: GrobInfo) -> R<()> {
        let cause = info.event_cause()?;
        // Check whether an existing line spanner has the same direction.
        if let Some(line) = self.line.get()
            && let Some(cause) = cause
        {
            let line_dir = get_grob_direction(line.grob())?;
            let grob_dir = Direction::from_value(cause.get_property(sym!("direction")));

            // If the new dynamic grob has an explicit direction that
            // differs from the current line spanner, break the spanner.
            if grob_dir != CENTER && line_dir != grob_dir {
                if self.ended_line.get().is_none() {
                    self.ended_line.set(Some(line));
                }
                self.line.set(None);
                self.current_dynamic_spanner.set(None);
            }
        }

        let line = self.create_line_spanner(tr, info.grob())?;
        if let Some(sp) = info.spanner() {
            self.started.borrow_mut().push(sp);
            self.current_dynamic_spanner.set(Some(sp));
        } else if info.item().is_some() {
            self.scripts.borrow_mut().push(info.grob());
        } else {
            info.grob().programming_error("unknown dynamic grob");
        }

        axis_group_interface::add_element(line.grob(), info.grob())?;

        if let Some(cause) = cause {
            let d = Direction::from_value(cause.get_property(sym!("direction")));
            if d != CENTER {
                set_grob_direction(line.grob(), d)?;
            }
        }
        Ok(())
    }

    fn set_spanner_bounds(&self, tr: &'static Translator, line: Option<Spanner>, end: bool) -> R<()> {
        let Some(line) = line else { return Ok(()) };

        for d in [LEFT, RIGHT] {
            if (d == LEFT && line.get_bound(LEFT)?.is_none()) || (end && d == RIGHT && line.get_bound(RIGHT)?.is_none()) {
                let spanners: Vec<Spanner> = if d == LEFT { self.started.borrow().clone() } else { self.ended.borrow().clone() };

                let bound: Option<&'static Grob>;
                if let Some(script) = self.scripts.borrow().first().copied() {
                    bound = Some(script);
                } else if let Some(first) = spanners.first() {
                    bound = first.get_bound(d)?.map(|b| b.grob());
                } else {
                    bound = Grob::unsmob(tr.get_property(sym!("currentMusicalColumn")));
                    warn::programming_error("started DynamicLineSpanner but have no left bound", "");
                }

                // Upstream passes a null bound on unchecked.
                let Some(bound) = bound else {
                    return lilypot_scheme::error::misc("Spanner::set_bound", "no grob to set as bound of a DynamicLineSpanner", &[]);
                };
                line.set_bound(d, bound)?;
            }
        }
        Ok(())
    }
}

impl TranslatorImpl for DynamicAlignEngraver {
    fn class_name(&self) -> &'static str {
        "Dynamic_align_engraver"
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
    fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
        let table = if start_end == START {
            engraver_acknowledgers!(DynamicAlignEngraver, "Dynamic_align_engraver";
                "dynamic" => acknowledge_dynamic,
                "rhythmic_head" => acknowledge_rhythmic_head,
                "stem" => acknowledge_stem,
                "footnote_spanner" => acknowledge_footnote_spanner,
            )
        } else {
            engraver_acknowledgers!(DynamicAlignEngraver, "Dynamic_align_engraver";
                "dynamic" => acknowledge_end_dynamic,
            )
        };
        lookup_acknowledger(table, sym)
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        let started: Vec<Spanner> = self.started.borrow().clone();
        let ended: Vec<Spanner> = self.ended.borrow().clone();
        for sp in &started {
            let mut running = self.running.borrow_mut();
            if !running.contains(sp) {
                running.push(*sp);
            }
        }
        for (i, sp) in ended.iter().enumerate() {
            let position = self.running.borrow().iter().position(|r| r == sp);
            match position {
                Some(position) => {
                    self.running.borrow_mut().remove(position);
                }
                // Quirk: upstream blames `started_[i]` for the i-th ended
                // spanner, reading beyond the vector if it is shorter.
                None => match started.get(i) {
                    Some(blamed) => blamed.programming_error("lost track of this dynamic spanner"),
                    None => {
                        return lilypot_scheme::error::misc(
                            "Dynamic_align_engraver::stop_translation_timestep",
                            "lost track of a dynamic spanner that did not start now",
                            &[],
                        );
                    }
                },
            }
        }

        let end = self.line.get().is_some() && self.running.borrow().is_empty();

        // Set the proper bounds for the current spanner and for a spanner
        // that is ended now.
        self.set_spanner_bounds(tr, self.ended_line.get(), true)?;
        self.set_spanner_bounds(tr, self.line.get(), end)?;
        // If the flag is set to break the spanner after the current child,
        // don't add any more support points (needed e.g. for style=none,
        // where the invisible spanner should NOT be shifted since we don't
        // have a line).
        let spanner_broken = match self.current_dynamic_spanner.get() {
            Some(sp) => to_bool(sp.get_property(sym!("spanner-broken"))?),
            None => false,
        };
        if let Some(line) = self.line.get()
            && !spanner_broken
        {
            let support: Vec<&'static Grob> = self.support.borrow().clone();
            for s in support {
                side_position_interface::add_support(line.grob(), s)?;
            }
        }

        if end {
            self.line.set(None);
        }

        self.ended_line.set(None);
        self.ended.borrow_mut().clear();
        self.started.borrow_mut().clear();
        self.scripts.borrow_mut().clear();
        self.support.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Dynamic_align_engraver", Value::NIL, DynamicAlignEngraver::create);
}
