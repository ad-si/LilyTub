//! lily/tweak-engraver.cc

use std::any::Any;

use lilytub_scheme::{R, Value, intern, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::set_nested_property;
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct TweakEngraver;

impl TweakEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(TweakEngraver))
    }

    fn acknowledge_grob(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let mut ev = info.event_cause()?;
        let direct = ev.is_some();
        let mut grobname: Option<Value> = None;
        if !direct {
            ev = info.ultimate_event_cause()?;
        }
        if let Some(ev) = ev {
            // Each tweak conses an address and a value.  The address has
            // one of the following forms:
            // symbol -> direct tweak
            // (grob . symbol) -> targeted tweak
            // (#t . symbol-path) -> direct nested tweak
            // (grob . symbol-path) -> targeted nested tweak
            let mut s = ev.get_property(sym!("tweaks"));
            while let Some(p) = s.as_pair() {
                let address = p.car().car()?;
                let value = p.car().cdr()?;
                if let Some(address) = address.as_pair() {
                    if address.car().is_symbol() {
                        let name = *grobname.get_or_insert_with(|| intern(&info.grob().name()));
                        if address.car() == name {
                            if address.cdr().is_symbol() {
                                info.grob().set_property(address.cdr(), value)?;
                            } else {
                                set_nested_property(info.grob(), address.cdr(), value)?;
                            }
                        }
                    } else if direct {
                        set_nested_property(info.grob(), address.cdr(), value)?;
                    }
                } else if direct {
                    info.grob().set_property(address, value)?;
                }
                s = p.cdr();
            }
        }
        Ok(())
    }
}

impl TranslatorImpl for TweakEngraver {
    fn class_name(&self) -> &'static str {
        "Tweak_engraver"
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
        if start_end != START {
            return Value::UNDEFINED;
        }
        let table = engraver_acknowledgers!(TweakEngraver, "Tweak_engraver";
            "grob" => acknowledge_grob,
        );
        lookup_acknowledger(table, sym)
    }
}

pub(crate) fn init() {
    add_translator("Tweak_engraver", Value::NIL, TweakEngraver::create);
}
