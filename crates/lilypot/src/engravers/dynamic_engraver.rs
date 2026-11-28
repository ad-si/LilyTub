//! lily/dynamic-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, intern, sym, write_string};

use crate::context::Context;
use crate::engraver::{GrobInfo, announce_end_grob, lookup_acknowledger, make_item, make_spanner};
use crate::engraver_acknowledgers;
use crate::font::text_interface;
use crate::geometry::{Direction, LEFT, RIGHT, START};
use crate::grob::pointer_group_interface::{self, extract_grob_set};
use crate::grob::{Grob, Item, Spanner};
use crate::prob::{Prob, assign_event_once};
use crate::span_event_listener::SpanEventListener;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;
use crate::warn;

pub struct DynamicEngraver {
    span_dynamic_listener: SpanEventListener,
    current_spanner: Cell<Option<Spanner>>,
    finished_spanner: Cell<Option<Spanner>>,

    script: Cell<Option<Item>>,
    script_event: Cell<Option<&'static Prob>>,
    end_new_spanner: Cell<bool>,
}

/// `Spanner::set_bound` with the grob of a context property; upstream
/// passes a null pointer on unchecked.
fn set_bound_to_column(sp: Spanner, d: Direction, column: Value) -> R<()> {
    match Grob::unsmob(column) {
        Some(column) => sp.set_bound(d, column),
        None => lilypot_scheme::error::misc("Spanner::set_bound", "no currentMusicalColumn to set as bound", &[]),
    }
}

impl DynamicEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(DynamicEngraver {
            span_dynamic_listener: SpanEventListener::unique(),
            current_spanner: Cell::new(None),
            finished_spanner: Cell::new(None),
            script: Cell::new(None),
            script_event: Cell::new(None),
            end_new_spanner: Cell::new(false),
        }))
    }

    fn listen_absolute_dynamic(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        assign_event_once(&self.script_event, ev);
        Ok(())
    }

    fn listen_break_dynamic_span(&self, _tr: &'static Translator, _ev: &'static Prob) -> R<()> {
        // Case 1: there is a start dynamic event already: the break applies
        //         to the new spanner (created later), so set a flag.
        // Case 2: no new spanner, but a spanner is active: break it now.
        if self.span_dynamic_listener.get_start().is_some() {
            self.end_new_spanner.set(true);
        } else if let Some(current) = self.current_spanner.get() {
            current.set_property(sym!("spanner-broken"), Value::TRUE)?;
        }
        Ok(())
    }

    fn listen_span_dynamic(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.span_dynamic_listener.listen(ev);
        Ok(())
    }

    fn get_property_setting(&self, tr: &'static Translator, evt: &Prob, evprop: Value, ctxprop: &str) -> Value {
        let mut spanner_type = evt.get_property(evprop);
        if spanner_type.is_nil() {
            spanner_type = tr.get_property(intern(ctxprop));
        }
        spanner_type
    }

    fn get_spanner_type(&self, ev: &Prob) -> R<String> {
        let mut type_ = String::new();
        let start_sym = ev.get_property(sym!("class")).car()?;

        if start_sym == sym!("decrescendo-event") {
            type_.push_str("decrescendo");
        } else if start_sym == sym!("crescendo-event") {
            type_.push_str("crescendo");
        } else {
            warn::programming_error("unknown dynamic spanner type", "");
        }

        Ok(type_)
    }

    fn acknowledge_note_column(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        info.item_arg()?;
        if let Some(script) = self.script.get()
            && script.get_x_parent().is_none()
        {
            let heads = extract_grob_set(Some(info.grob()), sym!("note-heads"))?;
            // Spacing constraints may require dynamics to be attached to
            // rests, so check for a rest if this note column has no note
            // heads.
            let x_parent = if !heads.is_empty() { Some(info.grob()) } else { Grob::unsmob(info.grob().get_object(sym!("rest"))?) };
            if let Some(x_parent) = x_parent {
                script.set_x_parent(Some(x_parent));
            }
        }

        if let Some(current) = self.current_spanner.get()
            && current.get_bound(LEFT)?.is_none()
        {
            current.set_bound(LEFT, info.grob())?;
        }
        if let Some(finished) = self.finished_spanner.get()
            && finished.get_bound(RIGHT)?.is_none()
        {
            finished.set_bound(RIGHT, info.grob())?;
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(DynamicEngraver, "Dynamic_engraver";
        "absolute_dynamic" => listen_absolute_dynamic,
        "break_dynamic_span" => listen_break_dynamic_span,
        "span_dynamic" => listen_span_dynamic,
    )
}

impl TranslatorImpl for DynamicEngraver {
    fn class_name(&self) -> &'static str {
        "Dynamic_engraver"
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
        let table = engraver_acknowledgers!(DynamicEngraver, "Dynamic_engraver";
            "note_column" => acknowledge_note_column,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if let Some(current) = self.current_spanner.get() {
            let ender = self.span_dynamic_listener.get_stop().or(self.script_event.get()).or(self.span_dynamic_listener.get_start());

            if let Some(ender) = ender {
                self.finished_spanner.set(Some(current));
                announce_end_grob(tr, current.grob(), ender.value())?;
                self.current_spanner.set(None);
            }
        }

        if let Some(starter) = self.span_dynamic_listener.get_start() {
            let start_type = self.get_spanner_type(starter)?;
            let cresc_type = self.get_property_setting(tr, starter, sym!("span-type"), &format!("{start_type}Spanner"));

            let current;
            if cresc_type == sym!("text") {
                current = make_spanner(tr, "DynamicTextSpanner", starter.value())?;
                self.current_spanner.set(Some(current));

                let text = self.get_property_setting(tr, starter, sym!("span-text"), &format!("{start_type}Text"));
                if text_interface::is_markup(text)? {
                    current.set_property(sym!("text"), text)?;
                }
                // If the line of a text spanner is hidden, end the
                // alignment spanner early: this allows dynamics to be
                // spaced individually instead of being linked together.
                if current.get_property(sym!("style"))? == sym!("none") {
                    current.set_property(sym!("spanner-broken"), Value::TRUE)?;
                }
            } else {
                if cresc_type != sym!("hairpin") {
                    let as_string = write_string(cresc_type);
                    starter.warning(&format!("unknown crescendo style: {as_string}\ndefaulting to hairpin."));
                }
                current = make_spanner(tr, "Hairpin", starter.value())?;
                self.current_spanner.set(Some(current));
            }
            // A break-dynamic-span event right after the start dynamic
            // breaks the new spanner immediately.
            if self.end_new_spanner.get() {
                current.set_property(sym!("spanner-broken"), Value::TRUE)?;
                self.end_new_spanner.set(false);
            }
            if let Some(finished) = self.finished_spanner.get() {
                if finished.internal_has_interface(sym!("hairpin-interface")) {
                    pointer_group_interface::add_grob(finished.grob(), sym!("adjacent-spanners"), current.grob())?;
                }
                if current.internal_has_interface(sym!("hairpin-interface")) {
                    pointer_group_interface::add_grob(current.grob(), sym!("adjacent-spanners"), finished.grob())?;
                }
            }
        }

        if let Some(script_event) = self.script_event.get() {
            let script = make_item(tr, "DynamicText", script_event.value())?;
            self.script.set(Some(script));
            script.set_property(sym!("text"), script_event.get_property(sym!("text")))?;

            if let Some(finished) = self.finished_spanner.get() {
                finished.set_bound(RIGHT, script.grob())?;
            }
            if let Some(current) = self.current_spanner.get() {
                current.set_bound(LEFT, script.grob())?;
            }
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        if let Some(finished) = self.finished_spanner.get()
            && finished.get_bound(RIGHT)?.is_none()
        {
            set_bound_to_column(finished, RIGHT, tr.get_property(sym!("currentMusicalColumn")))?;
        }

        if let Some(current) = self.current_spanner.get()
            && current.get_bound(LEFT)?.is_none()
        {
            set_bound_to_column(current, LEFT, tr.get_property(sym!("currentMusicalColumn")))?;
        }
        self.script.set(None);
        self.script_event.set(None);
        self.span_dynamic_listener.reset();
        self.finished_spanner.set(None);
        self.end_new_spanner.set(false);
        Ok(())
    }

    fn finalize(&self, _tr: &'static Translator) -> R<()> {
        if self.current_spanner.get().is_some_and(|current| !current.is_live()) {
            self.current_spanner.set(None);
        }

        if let Some(current) = self.current_spanner.get() {
            // Upstream reads the class of the cause unchecked.
            let Some(event) = current.event_cause()? else {
                return lilypot_scheme::error::misc("Dynamic_engraver::finalize", "dynamic spanner without event cause", &[]);
            };
            current.warning(&format!("unterminated {}", self.get_spanner_type(event)?));
            current.suicide();
            self.current_spanner.set(None);
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Dynamic_engraver", listeners(), DynamicEngraver::create);
}
