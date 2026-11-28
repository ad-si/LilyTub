//! lily/volta-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, apply, equal, number, sym, write_string};

use crate::context::Context;
use crate::engraver::{GrobInfo, announce_end_grob, lookup_acknowledger, make_spanner};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, LEFT, RIGHT, START, STOP};
use crate::grob::{Grob, Item, Spanner, add_bound_item};
use crate::layout::{axis_group_interface, side_position_interface, volta_bracket};
use crate::lily;
use crate::moment::Moment;
use crate::prob::Prob;
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;
use crate::warn;

/// The state of the volta spans at one depth of nested folded repeats.
struct VoltaLayer {
    start_ev: Cell<Option<&'static Prob>>,
    stop_prev_ev: Cell<Option<&'static Prob>>,
    /// To handle an empty bracket.
    stop_curr_ev: Cell<Option<&'static Prob>>,
    start_mom: Cell<Moment>,
    stop_mom: Cell<Moment>,
    bracket: Cell<Option<Spanner>>,
    end_bracket: Cell<Option<Spanner>>,
    spanner: Cell<Option<Spanner>>,
    text: Cell<Value>,
    start_bracket_this_timestep: Cell<bool>,
}

impl VoltaLayer {
    fn new() -> VoltaLayer {
        VoltaLayer {
            start_ev: Cell::new(None),
            stop_prev_ev: Cell::new(None),
            stop_curr_ev: Cell::new(None),
            start_mom: Cell::new(Moment::ZERO),
            stop_mom: Cell::new(Moment::ZERO),
            bracket: Cell::new(None),
            end_bracket: Cell::new(None),
            spanner: Cell::new(None),
            text: Cell::new(Value::NIL),
            start_bracket_this_timestep: Cell::new(false),
        }
    }
}

/// Creates volta spanners from volta span events and from the
/// `repeatCommands` property.
pub struct VoltaEngraver {
    /// Entry n is for the volta spans in the nth-deep folded repeat.
    /// Entry 0 is used for manual repeat commands, and if `\volta` appears
    /// at the top level, which is not expected, but easily written.
    layers: RefCell<Vec<VoltaLayer>>,
    acknowledged_bar_line: Cell<bool>,
    should_close_end: Cell<bool>,
}

fn are_volta_numbers_equal(a: &Prob, b: &Prob) -> bool {
    equal(a.get_property(sym!("volta-numbers")), b.get_property(sym!("volta-numbers")))
}

/// The error for a place where upstream dereferences a null pointer.
fn null_dereference<T>(function: &str, what: &str) -> R<T> {
    lilytub_scheme::error::misc(function, "~a: GNU LilyPond dereferences a null pointer", &[Value::str(what)])
}

impl VoltaEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        // At least one layer is needed for manual repeat commands; others
        // are made as needed.
        Ok(Box::new(VoltaEngraver {
            layers: RefCell::new(vec![VoltaLayer::new()]),
            acknowledged_bar_line: Cell::new(false),
            should_close_end: Cell::new(false),
        }))
    }

    fn listen_dal_segno(&self, _tr: &'static Translator, _ev: &'static Prob) -> R<()> {
        self.should_close_end.set(true);
        Ok(())
    }

    fn listen_fine(&self, _tr: &'static Translator, _ev: &'static Prob) -> R<()> {
        self.should_close_end.set(true);
        Ok(())
    }

    fn listen_volta_span(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        // `from_scm<size_t>` with a fallback of 0.
        let layer_no = ev.get_property(sym!("volta-depth")).as_fixnum().and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
        if layer_no >= self.layers.borrow().len() {
            self.layers.borrow_mut().resize_with(layer_no + 1, VoltaLayer::new);
        }
        let layers = self.layers.borrow();
        let layer = &layers[layer_no];

        // The same repeat structure in several voices is common, so
        // simultaneous events are ignored; some consistency checks catch
        // likely errors.
        let dir = Direction::from_value(ev.get_property(sym!("span-direction")));
        if dir == START {
            match layer.start_ev.get() {
                None => layer.start_ev.set(Some(ev)),
                Some(start_ev) => {
                    if !are_volta_numbers_equal(start_ev, ev) {
                        if layer.stop_curr_ev.get().is_some() {
                            // A zero-duration volta span was seen before,
                            // and now a new span starts: discard the old
                            // one.  It was not discarded on receipt of its
                            // stop event so that a final zero-duration
                            // span can be forced to appear by overriding
                            // VoltaBracket.musical-length.
                            layer.start_ev.set(Some(ev));
                            layer.stop_curr_ev.set(None);
                        } else {
                            // The volta numbers might not be obvious if
                            // the source has the legacy \alternative
                            // syntax with implied \volta.
                            let nums = write_string(ev.get_property(sym!("volta-numbers")));
                            ev.warning(&format!("discarding conflicting volta numbers: {nums}"));
                        }
                    }
                }
            }
        } else if dir == STOP {
            if layer.start_ev.get().is_some_and(|start_ev| are_volta_numbers_equal(start_ev, ev)) {
                // A simultaneous start and stop with the same volta spec
                // can come from a zero-duration alternative.
                layer.stop_curr_ev.set(Some(ev));
            } else if layer.stop_prev_ev.get().is_none() {
                // If the current bracket was created by an event,
                // unrelated stop events, recognised by their different
                // volta numbers, are ignored.  They might arise from
                // differences in grace notes among elements of
                // simultaneous music (issue #34): at the earliest grace
                // time the current bracket ends, and events for it which
                // arrive at a later grace time must not end a different
                // bracket.  They might also arise from other incongruous
                // repeat structure in simultaneous music.
                let accept_event = match layer.bracket.get() {
                    // Lacking the information required to filter.
                    None => true,
                    Some(bracket) => match bracket.event_cause()? {
                        None => true,
                        Some(bracket_start_ev) => are_volta_numbers_equal(bracket_start_ev, ev),
                    },
                };

                if accept_event {
                    layer.stop_prev_ev.set(Some(ev));
                }
            }
        } else {
            ev.programming_error("invalid direction of volta-span-event");
        }
        Ok(())
    }

    fn acknowledge_bar_line(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let item = info.item_arg()?;
        self.acknowledged_bar_line.set(true);

        for layer in self.layers.borrow().iter() {
            if let Some(bracket) = layer.bracket.get() {
                volta_bracket::add_bar(bracket, item, LEFT)?;
            }
            if let Some(end_bracket) = layer.end_bracket.get() {
                volta_bracket::add_bar(end_bracket, item, RIGHT)?;
            }

            if let Some(spanner) = layer.spanner.get() {
                side_position_interface::add_support(spanner.grob(), item.grob())?;
            }
        }

        // Certain bar lines make volta brackets hook down at the end; see
        // allow-volta-hook in bar-line.scm.
        if !self.should_close_end.get() {
            let glyph = item.get_property(sym!("glyph-left"))?;
            self.should_close_end.set(!to_bool(apply(lily!("volta-bracket::calc-hook-visibility"), &[glyph])?));
        }
        Ok(())
    }

    fn process_layer(&self, tr: &'static Translator, layer_no: usize, layer: &VoltaLayer) -> R<()> {
        // Ignore events for trivial repeats (when configured).
        for ppev in [&layer.start_ev, &layer.stop_prev_ev, &layer.stop_curr_ev] {
            let Some(ev) = ppev.get() else { continue };

            let rep_count = ev.get_property(sym!("repeat-count")).as_fixnum().unwrap_or(1);
            if rep_count < 2 && !to_bool(tr.get_property(sym!("printTrivialVoltaRepeats"))) {
                ppev.set(None);
            }
        }

        let mut manual_start = false;
        let mut manual_end = false;
        // Manual repeat commands.
        if layer_no == 0 {
            let repeat_commands = tr.get_property(sym!("repeatCommands"));
            for c in repeat_commands.iter() {
                if let Some(c) = c.as_pair()
                    && c.car() == sym!("volta")
                    && let Some(rest) = c.cdr().as_pair()
                {
                    let label = rest.car();
                    if label == Value::FALSE {
                        manual_end = true;
                    } else {
                        manual_start = true;
                        layer.text.set(label);
                    }
                }
            }
        }

        let mut end = manual_end || layer.stop_prev_ev.get().is_some();
        if !end && layer.bracket.get().is_some() {
            if layer.stop_mom.get() < Moment::INFINITY {
                // VoltaBracket.musical-length was specified: check it and
                // disregard voltaBracketMusicalLength.
                end = tr.now_mom() >= layer.stop_mom.get();
            } else {
                let volta_bracket_musical_length = Moment::from_value(tr.get_property(sym!("voltaBracketMusicalLength")), Moment::INFINITY);
                end = volta_bracket_musical_length <= tr.now_mom() - layer.start_mom.get();
            }
        }

        let start_bracket_this_timestep = 'start: {
            // Is there a reason to start a bracket?
            if !(manual_start || layer.start_ev.get().is_some()) {
                break 'start false;
            }

            // Without a current bracket, or if it stops here, a new one
            // can start without trouble.
            let Some(bracket) = layer.bracket.get().filter(|_| !end) else { break 'start true };

            // There is reason to start a new bracket, but no clear reason
            // to stop the current one.  Differences in grace notes among
            // elements of simultaneous music make volta events arrive in
            // more than one time step (issue #34).  The current bracket is
            // not split just for this.
            if layer.start_mom.get().main_part == tr.now_mom().main_part {
                // Comparing the volta specs gives confidence that this is
                // grace synchronisation rather than incongruous repeat
                // structure.  Brackets made manually (repeatCommands)
                // have no volta numbers, only markup, and are not fixed
                // blindly.
                if let Some(start_ev) = layer.start_ev.get()
                    && let Some(prev_ev) = bracket.event_cause()?
                    && are_volta_numbers_equal(prev_ev, start_ev)
                {
                    // Probably issue #34: do not start a new bracket.
                    break 'start false;
                }
            }

            true
        };
        layer.start_bracket_this_timestep.set(start_bracket_this_timestep);

        if start_bracket_this_timestep
            && !end
            && let Some(bracket) = layer.bracket.get()
        {
            bracket.warning("already have a VoltaBracket; ending it prematurely");
            end = true;
        }

        if end {
            if let Some(bracket) = layer.bracket.get() {
                layer.end_bracket.set(Some(bracket));
                layer.bracket.set(None);
            } else if manual_end {
                // FIXME upstream: be more verbose?
                warn::warning("no VoltaBracket to end", "");
            }
        }

        if start_bracket_this_timestep {
            layer.start_mom.set(tr.now_mom());
            layer.stop_mom.set(Moment::INFINITY);
            let cause = layer.start_ev.get().map_or(Value::NIL, Prob::value);
            let bracket = make_spanner(tr, "VoltaBracket", cause)?;
            layer.bracket.set(Some(bracket));

            let spanner = match layer.spanner.get() {
                Some(spanner) => spanner,
                None => {
                    let spanner = make_spanner(tr, "VoltaBracketSpanner", cause)?;
                    layer.spanner.set(Some(spanner));
                    // The outside-staff-priority sets the vertical order
                    // of the layers.
                    if layer_no != 0 {
                        let sym = sym!("outside-staff-priority");
                        let pri = spanner.get_property(sym)?;
                        spanner.set_property(sym, number::sub(pri, Value::int(layer_no as i64))?)?;
                    }
                    spanner
                }
            };

            axis_group_interface::add_element(spanner.grob(), bracket.grob())?;
        }
        Ok(())
    }

    fn stop_layer(&self, tr: &'static Translator, layer: &VoltaLayer, ci: Option<Item>) -> R<()> {
        if layer.start_bracket_this_timestep.get() {
            let bracket = layer.bracket.get().expect("a bracket was started in this time step");
            layer.stop_mom.set(layer.start_mom.get() + Moment::from_value(bracket.get_property(sym!("musical-length"))?, Moment::INFINITY));

            // The bracket is cancelled if it will not end during a future
            // time step.
            if layer.stop_mom.get() <= layer.start_mom.get() {
                // Should upstream warn if VoltaBracket.musical-length was
                // negative?
                bracket.suicide();
                layer.bracket.set(None);
                layer.start_bracket_this_timestep.set(false);
            } else if layer.stop_mom.get() < Moment::INFINITY {
                // VoltaBracket.musical-length is valid; use it.
                tr.find_global_context().add_moment_to_process(layer.stop_mom.get());
            } else if layer.stop_curr_ev.get().is_some() {
                // VoltaBracket.musical-length is unlimited, so the bracket
                // continues until the end of the alternative or until
                // voltaBracketMusicalLength applies; but the current
                // alternative is empty.
                bracket.suicide();
                layer.bracket.set(None);
                layer.start_bracket_this_timestep.set(false);
            }
        }

        if layer.start_bracket_this_timestep.get() {
            let bracket = layer.bracket.get().expect("a bracket was started in this time step");
            // An explicit label from repeatCommands.
            if !layer.text.get().is_nil() {
                bracket.set_property(sym!("text"), layer.text.get())?;
            }

            if let Some(start_ev) = layer.start_ev.get() {
                let nums = start_ev.get_property(sym!("volta-numbers"));
                bracket.set_property(sym!("volta-numbers"), nums)?;
            }

            layer.start_bracket_this_timestep.set(false);
        }

        if let Some(end_bracket) = layer.end_bracket.get() {
            if !self.acknowledged_bar_line.get() {
                let Some(ci) = ci else {
                    return null_dereference("Volta_engraver::stop_translation_timestep", "currentCommandColumn is not an item");
                };
                add_bound_item(end_bracket, ci.grob())?;
            }

            if let Some(spanner) = layer.spanner.get() {
                let Some(bound) = end_bracket.get_bound(RIGHT)? else {
                    return null_dereference("Volta_engraver::stop_translation_timestep", "VoltaBracket without a right bound");
                };
                spanner.set_bound(RIGHT, bound.grob())?;
            }

            if layer.bracket.get().is_none() {
                let staves_found = tr.get_property(sym!("stavesFound"));
                for g in staves_found.iter() {
                    // Upstream passes on both pointers unchecked.
                    let (Some(spanner), Some(g)) = (layer.spanner.get(), Grob::unsmob(g)) else {
                        return null_dereference(
                            "Volta_engraver::stop_translation_timestep",
                            "no VoltaBracketSpanner, or no grob in stavesFound",
                        );
                    };
                    side_position_interface::add_support(spanner.grob(), g)?;
                }

                layer.spanner.set(None);
            }

            // TODO upstream: with nested repeats, is there a case in which
            // one layer should have an end hook and the other should not?
            if !self.should_close_end.get() {
                let eh_sym = sym!("edge-height");
                let eh = end_bracket.get_property(eh_sym)?;
                // `from_scm<Drul_array<Real>>` with a fallback.
                let (front, back) = match eh.as_pair() {
                    Some(p) if number::is_real(p.car()) && number::is_real(p.cdr()) => {
                        (number::to_f64(p.car()).unwrap_or(2.0), number::to_f64(p.cdr()).unwrap_or(2.0))
                    }
                    _ => (2.0, 2.0),
                };
                if back != 0.0 {
                    end_bracket.set_property(eh_sym, Value::cons(Value::real(front), Value::real(0.0)))?;
                }
            }

            announce_end_grob(tr, end_bracket.grob(), Value::NIL)?;
            layer.end_bracket.set(None);
        }

        if let Some(bracket) = layer.bracket.get()
            && bracket.get_bound(LEFT)?.is_none()
        {
            let Some(ci) = ci else {
                return null_dereference("Volta_engraver::stop_translation_timestep", "currentCommandColumn is not an item");
            };
            bracket.set_bound(LEFT, ci.grob())?;
        }

        if let Some(spanner) = layer.spanner.get()
            && let Some(bracket) = layer.bracket.get()
            && spanner.get_bound(LEFT)?.is_none()
        {
            let Some(bound) = bracket.get_bound(LEFT)? else {
                return null_dereference("Volta_engraver::stop_translation_timestep", "VoltaBracket without a left bound");
            };
            spanner.set_bound(LEFT, bound.grob())?;
        }

        layer.start_ev.set(None);
        layer.stop_prev_ev.set(None);
        layer.stop_curr_ev.set(None);
        layer.text.set(Value::NIL);
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(VoltaEngraver, "Volta_engraver";
        "dal_segno" => listen_dal_segno,
        "fine" => listen_fine,
        "volta_span" => listen_volta_span,
    )
}

// TODO upstream: should attach volta to paper-column if no bar is found.
impl TranslatorImpl for VoltaEngraver {
    fn class_name(&self) -> &'static str {
        "Volta_engraver"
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
        let table = engraver_acknowledgers!(VoltaEngraver, "Volta_engraver";
            "bar_line" => acknowledge_bar_line,
        );
        lookup_acknowledger(table, sym)
    }

    fn finalize(&self, _tr: &'static Translator) -> R<()> {
        self.layers.borrow_mut().clear();
        Ok(())
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        let layers = self.layers.borrow();
        for (layer_no, layer) in layers.iter().enumerate() {
            self.process_layer(tr, layer_no, layer)?;
        }
        Ok(())
    }

    fn start_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.acknowledged_bar_line.set(false);
        self.should_close_end.set(false);
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        let ci = Item::unsmob(tr.get_property(sym!("currentCommandColumn")));

        let layers = self.layers.borrow();
        for layer in layers.iter() {
            self.stop_layer(tr, layer, ci)?;
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Volta_engraver", listeners(), VoltaEngraver::create);
}
