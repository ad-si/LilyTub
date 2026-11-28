//! lily/caesura-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, apply, equal, sym, write_string};

use crate::context::Context;
use crate::cxx_sort;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engravers::script_engraver::make_script_from_event;
use crate::general::{assoc, assq};
use crate::geometry::{CENTER, Direction, START};
use crate::grob::Item;
use crate::layout::{breathing_sign, script_interface};
use crate::prob::{Prob, as_stream_event, assign_event_once};
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::{engraver_acknowledgers, translator_listeners};

pub struct CaesuraEngraver {
    caesura_ev: Cell<Option<&'static Prob>>,

    /// An optional BreathingSign notating the caesura.
    breathing_sign: Cell<Option<Item>>,
    /// Optional CaesuraScripts.
    scripts: RefCell<Vec<Item>>,
    /// Any BarLine observed.
    bar_line: Cell<Option<Item>>,
    /// The X-parent of the grobs this engraver has created (if there is
    /// one).
    x_parent: Cell<Option<Item>>,
    observations_changed: Cell<bool>,

    /// Cached caesuraType context property value.
    caesura_type: Cell<Value>,
    /// Cached caesuraTypeTransform context property value.
    caesura_type_transform: Cell<Value>,

    /// The requested breathing sign type; #f for none.
    conf_breathing_sign_type: Cell<Value>,
    /// Symbol list of the requested script types.
    conf_script_types: Cell<Value>,
    /// Symbol list of allowed articulations.
    conf_artic_types: Cell<Value>,

    /// Symbol list describing the user-provided articulations.
    user_artic_types: Cell<Value>,
}

/// `scm_assq_ref`.
fn assq_ref(alist: Value, key: Value) -> Value {
    assq(key, alist).and_then(|e| e.as_pair()).map_or(Value::FALSE, |p| p.cdr())
}

/// `scm_memq`, which insists on a proper list unless it finds the element.
fn memq(x: Value, list: Value) -> R<bool> {
    let mut rest = list;
    while let Some(pair) = rest.as_pair() {
        if pair.car() == x {
            return Ok(true);
        }
        rest = pair.cdr();
    }
    if rest.is_nil() { Ok(false) } else { lilytub_scheme::error::wrong_type_expecting("memq", 2, "list", list) }
}

fn same_item(a: Option<Item>, b: Option<Item>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => std::ptr::eq(a.grob(), b.grob()),
        (None, None) => true,
        _ => false,
    }
}

impl CaesuraEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(CaesuraEngraver {
            caesura_ev: Cell::new(None),
            breathing_sign: Cell::new(None),
            scripts: RefCell::new(Vec::new()),
            bar_line: Cell::new(None),
            x_parent: Cell::new(None),
            observations_changed: Cell::new(false),
            caesura_type: Cell::new(Value::NIL),
            caesura_type_transform: Cell::new(Value::NIL),
            conf_breathing_sign_type: Cell::new(Value::UNDEFINED),
            conf_script_types: Cell::new(Value::UNDEFINED),
            conf_artic_types: Cell::new(Value::UNDEFINED),
            user_artic_types: Cell::new(Value::NIL),
        }))
    }

    fn listen_caesura(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        assign_event_once(&self.caesura_ev, ev);
        Ok(())
    }

    fn acknowledge_bar_line(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let item = info.item_arg()?;
        if self.caesura_ev.get().is_none() || self.bar_line.get().is_some() {
            return Ok(());
        }

        if !item.internal_has_interface(sym!("span-bar-interface")) {
            self.bar_line.set(Some(item));
            self.observations_changed.set(true);
        }
        Ok(())
    }

    /// Whether the configuration changed.
    fn evaluate_caesura_type(&self, tr: &'static Translator) -> R<bool> {
        let articulations_sym = sym!("articulations");

        let mut props = self.caesura_type.get();
        // Add the user's articulations to the caesuraType value.
        props = Value::cons(Value::cons(articulations_sym, self.user_artic_types.get()), props);
        // Pass caesuraType through the transform function, if it is set.
        let transform = self.caesura_type_transform.get();
        if transform.is_procedure() {
            let obs = if self.bar_line.get().is_some() { Value::list(&[sym!("bar-line")]) } else { Value::NIL };

            props = apply(transform, &[tr.context().value(), props, obs])?;
        }

        let b_type = assq_ref(props, sym!("breath"));
        let s_types = assoc(sym!("scripts"), props).and_then(|e| e.as_pair()).map_or(Value::NIL, |p| p.cdr());
        let a_types = assq_ref(props, articulations_sym);

        if equal(b_type, self.conf_breathing_sign_type.get())
            && equal(s_types, self.conf_script_types.get())
            && equal(a_types, self.conf_artic_types.get())
        {
            return Ok(false); // no change
        }

        self.conf_breathing_sign_type.set(b_type);
        self.conf_script_types.set(s_types);
        self.conf_artic_types.set(a_types);
        Ok(true)
    }

    fn choose_x_parent(&self) -> Option<Item> {
        // The breathing sign is more important because we created it.
        self.breathing_sign.get().or(self.bar_line.get())
    }

    fn make_or_remake_grobs(&self, tr: &'static Translator) -> R<()> {
        let articulations_sym = sym!("articulations");

        let ev = self.caesura_ev.get().expect("grobs are only made for a caesura event");

        let b_type = self.conf_breathing_sign_type.get();
        let s_types = self.conf_script_types.get();
        let a_types = self.conf_artic_types.get();

        // Discard the old grobs.

        self.x_parent.set(None);

        if let Some(breathing_sign) = self.breathing_sign.take() {
            breathing_sign.suicide();
        }

        for scr in self.scripts.take() {
            scr.suicide();
        }

        // Create new grobs.

        if b_type.is_symbol() {
            let breathing_sign = make_item(tr, "BreathingSign", ev.value())?;
            self.breathing_sign.set(Some(breathing_sign));
            breathing_sign::set_breath_properties(breathing_sign.grob(), tr.context(), b_type)?;
        }

        let x_parent = self.choose_x_parent();
        self.x_parent.set(x_parent);

        let mut scr_i: usize = 0; // count scripts for make_script_from_event

        for s_type in s_types.iter() {
            if !s_type.is_symbol() {
                ev.programming_error(&format!("caesura script type must be a symbol: {}", write_string(s_type)));
                continue;
            }

            let scr = make_item(tr, "CaesuraScript", ev.value())?;
            make_script_from_event(scr.grob(), tr.context(), s_type, scr_i)?;
            if let Some(x_parent) = x_parent {
                scr.set_x_parent(Some(x_parent.grob()));
            }

            self.scripts.borrow_mut().push(scr);
            scr_i += 1;
        }

        for art in ev.get_property(articulations_sym).iter() {
            // Upstream wonders whether this should be a programming error.
            let Some(art) = as_stream_event(art) else { continue };

            let a_type = art.get_property(sym!("articulation-type"));

            // caesuraTypeTransform may have narrowed the set of acceptable
            // articulations.  Check whether this one is allowed.
            if !memq(a_type, a_types)? {
                continue;
            }

            let scr = make_item(tr, "CaesuraScript", art.value())?;
            make_script_from_event(scr.grob(), tr.context(), a_type, scr_i)?;
            if let Some(x_parent) = x_parent {
                scr.set_x_parent(Some(x_parent.grob()));
            }

            // The event may override the default direction of the script.
            let dir_sym = sym!("direction");
            let d = Direction::from_value(art.get_property(dir_sym));
            if d != CENTER {
                scr.set_property(dir_sym, d.to_value())?;
            }

            self.scripts.borrow_mut().push(scr);
            scr_i += 1;
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(CaesuraEngraver, "Caesura_engraver";
        "caesura" => listen_caesura,
    )
}

impl TranslatorImpl for CaesuraEngraver {
    fn class_name(&self) -> &'static str {
        "Caesura_engraver"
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
        let table = engraver_acknowledgers!(CaesuraEngraver, "Caesura_engraver";
            "bar_line" => acknowledge_bar_line,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if let Some(caesura_ev) = self.caesura_ev.get() {
            self.caesura_type.set(tr.get_property(sym!("caesuraType")));
            self.caesura_type_transform.set(tr.get_property(sym!("caesuraTypeTransform")));

            // Form a symbol list describing the user-provided
            // articulations.
            {
                let mut types = self.user_artic_types.get();
                for art in caesura_ev.get_property(sym!("articulations")).iter() {
                    // Upstream dereferences the articulation without
                    // checking that it is an event.
                    let Some(art) = as_stream_event(art) else {
                        return lilytub_scheme::error::misc("Caesura_engraver", "articulation of a caesura is not an event", &[]);
                    };
                    let a_type = art.get_property(sym!("articulation-type"));
                    if a_type.is_symbol() {
                        types = Value::cons(a_type, types);
                    }
                }

                let mut reversed = Value::NIL;
                for a_type in types.iter() {
                    reversed = Value::cons(a_type, reversed);
                }
                self.user_artic_types.set(reversed);
            }

            let type_changed = self.evaluate_caesura_type(tr)?;
            if type_changed {
                self.make_or_remake_grobs(tr)?;
            }
        }
        Ok(())
    }

    fn process_acknowledged(&self, tr: &'static Translator) -> R<()> {
        if self.caesura_ev.get().is_none() {
            return Ok(());
        }

        let type_changed = self.observations_changed.get() && self.evaluate_caesura_type(tr)?;
        self.observations_changed.set(false);

        if type_changed || !same_item(self.x_parent.get(), self.choose_x_parent()) {
            self.make_or_remake_grobs(tr)?;
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        // Script_column will set the outside-staff-priority of every script
        // after the first, so we set the first.
        if !self.scripts.borrow().is_empty() {
            // To determine which articulation will be first, we must sort
            // them as Script_column will.
            // TODO upstream: there must be a better way -- and this still
            // doesn't match Script_column if some scripts are UP and some
            // are DOWN, though that should not be a problem for traditional
            // caesura engraving.
            let mut scripts: Vec<Item> = self.scripts.borrow().clone();
            cxx_sort::stable_sort_by(&mut scripts, true, |a, b| script_interface::script_priority_less(a.grob(), b.grob()))?;
            scripts[0].set_property(sym!("outside-staff-priority"), Value::int(0))?;
        }

        self.caesura_ev.set(None);

        self.breathing_sign.set(None);
        self.scripts.borrow_mut().clear();
        self.bar_line.set(None);
        self.x_parent.set(None);
        self.observations_changed.set(false);

        self.caesura_type.set(Value::NIL);
        self.caesura_type_transform.set(Value::NIL);

        self.conf_breathing_sign_type.set(Value::UNDEFINED);
        self.conf_script_types.set(Value::UNDEFINED);
        self.conf_artic_types.set(Value::UNDEFINED);

        self.user_artic_types.set(Value::NIL);
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Caesura_engraver", listeners(), CaesuraEngraver::create);
}
