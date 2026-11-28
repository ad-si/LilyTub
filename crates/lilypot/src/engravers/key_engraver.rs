//! lily/key-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, equal, sym};

use crate::context::{Context, break_allowed};
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::general::assoc;
use crate::geometry::{Direction, START};
use crate::grob::Item;
use crate::pitch::Pitch;
use crate::prob::{Prob, assign_event_once};
use crate::rational::Rational;
use crate::scm::{is_rational, to_bool, to_rational};
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

pub struct KeyEngraver {
    key_event: Cell<Option<&'static Prob>>,
    item: Cell<Option<Item>>,
    cancellation: Cell<Option<Item>>,
}

/// `from_scm<Rational> (v)` without a fallback: Guile raises an error for
/// anything but an exact number or an infinity.
fn rational_arg(v: Value) -> R<Rational> {
    if is_rational(v) { Ok(to_rational(v)) } else { lilypot_scheme::error::wrong_type("numerator", 1, v) }
}

impl KeyEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(KeyEngraver { key_event: Cell::new(None), item: Cell::new(None), cancellation: Cell::new(None) }))
    }

    fn create_key(&self, tr: &'static Translator, is_default: bool) -> R<()> {
        let cause = || self.key_event.get().map_or(Value::NIL, Prob::value);
        let item = match self.item.get() {
            Some(item) => item,
            None => {
                let item = make_item(tr, "KeySignature", cause())?;
                self.item.set(Some(item));

                // middleCClefPosition rather than middleCPosition: cue
                // notes with a different clef modify middleCPosition, but
                // the key signature should still be printed at the
                // original position.
                item.set_property(sym!("c0-position"), tr.get_property(sym!("middleCClefPosition")))?;

                let last = tr.get_property(sym!("lastKeyAlterations"));
                let key = tr.get_property(sym!("keyAlterations"));

                if (to_bool(tr.get_property(sym!("printKeyCancellation"))) || key.is_nil()) && last != key {
                    let mut restore = Value::NIL;
                    let mut s = last;
                    while let Some(p) = s.as_pair() {
                        let new_alter_pair = assoc(p.car().car()?, key);
                        let old_alter_scm = p.car().cdr()?;
                        let old_alter = if is_rational(old_alter_scm) { to_rational(old_alter_scm) } else { Rational::ZERO };
                        let cancel = match new_alter_pair {
                            None => true,
                            Some(new_alter_pair) => (rational_arg(new_alter_pair.cdr()?)? - old_alter) * old_alter < Rational::ZERO,
                        };
                        if cancel {
                            restore = Value::cons(p.car(), restore);
                        }
                        s = p.cdr();
                    }

                    if restore.is_pair() {
                        let cancellation = make_item(tr, "KeyCancellation", cause())?;
                        self.cancellation.set(Some(cancellation));

                        cancellation.set_property(sym!("alteration-alist"), restore)?;
                        cancellation.set_property(sym!("c0-position"), tr.get_property(sym!("middleCClefPosition")))?;
                    }
                }

                let reversed = key.iter().fold(Value::NIL, |acc, x| Value::cons(x, acc));
                item.set_property(sym!("alteration-alist"), reversed)?;
                item
            }
        };

        if !is_default {
            let visibility = tr.get_property(sym!("explicitKeySignatureVisibility"));
            item.set_property(sym!("break-visibility"), visibility)?;
            item.set_property(sym!("non-default"), Value::TRUE)?;
        }
        Ok(())
    }

    fn listen_key_change(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        // Do this only once, just to be on the safe side.
        if assign_event_once(&self.key_event, ev) {
            self.read_event(tr, ev)?;
        }
        Ok(())
    }

    fn acknowledge_clef(&self, tr: &'static Translator, _info: GrobInfo) -> R<()> {
        let c = tr.get_property(sym!("createKeyOnClefChange"));
        if to_bool(c) {
            self.create_key(tr, false)?;
        }
        Ok(())
    }

    fn read_event(&self, tr: &'static Translator, r: &'static Prob) -> R<()> {
        let p = r.get_property(sym!("pitch-alist"));
        if !p.is_pair() {
            return Ok(());
        }

        // Newest first, as upstream's list is built.
        let mut accs = Value::NIL;

        let mut alist: Vec<Value> = p.iter().collect();
        let order = tr.get_property(sym!("keyAlterationOrder"));
        let mut s = order;
        while let Some(sp) = s.as_pair() {
            if alist.is_empty() {
                break;
            }
            if let Some(&head) = alist.iter().find(|&&entry| equal(sp.car(), entry)) {
                accs = Value::cons(head, accs);
                alist.retain(|&entry| !equal(head, entry));
            }
            s = sp.cdr();
        }

        if !alist.is_empty() {
            let mut warn = false;
            for &entry in &alist {
                if !rational_arg(entry.cdr()?)?.is_zero() {
                    warn = true;
                    accs = Value::cons(entry, accs);
                }
            }

            if warn {
                r.warning("Incomplete keyAlterationOrder for key signature");
            }
        }

        let alterations = accs.iter().fold(Value::NIL, |acc, x| Value::cons(x, acc));
        tr.context().set_property(sym!("keyAlterations"), alterations)?;
        tr.context().set_property(sym!("tonic"), r.get_property(sym!("tonic")))
    }
}

fn listeners() -> Value {
    translator_listeners!(KeyEngraver, "Key_engraver";
        "key_change" => listen_key_change,
    )
}

impl TranslatorImpl for KeyEngraver {
    fn class_name(&self) -> &'static str {
        "Key_engraver"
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
        let table = engraver_acknowledgers!(KeyEngraver, "Key_engraver";
            "clef" => acknowledge_clef,
        );
        lookup_acknowledger(table, sym)
    }

    fn initialize(&self, tr: &'static Translator) -> R<()> {
        tr.context().set_property(sym!("keyAlterations"), Value::NIL)?;
        tr.context().set_property(sym!("lastKeyAlterations"), Value::NIL)?;

        tr.context().set_property(sym!("tonic"), Pitch::default().to_value())
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        // Efficiency: no KeySignature is created where it would not be
        // visible anyway.
        if break_allowed(tr.context()) {
            self.create_key(tr, true)?;
        }

        if self.key_event.get().is_some() || tr.get_property(sym!("lastKeyAlterations")) != tr.get_property(sym!("keyAlterations")) {
            self.create_key(tr, false)?;
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        self.item.set(None);
        tr.context().set_property(sym!("lastKeyAlterations"), tr.get_property(sym!("keyAlterations")))?;
        self.cancellation.set(None);
        self.key_event.set(None);
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Key_engraver", listeners(), KeyEngraver::create);
}
