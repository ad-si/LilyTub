//! Translators defined in Scheme by an alist of callbacks
//! (lily/scheme-engraver.cc).  Despite the name they serve as performers
//! too: `is-midi` and `is-layout` in the definition say where they apply.

use std::any::Any;

use lilytub_scheme::hashtable::{self, Mode};
use lilytub_scheme::{R, Value, apply, sym};

use crate::general::assq;
use crate::geometry::{Direction, START};
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl};

pub struct SchemeEngraver {
    initialize_function: Option<Value>,
    finalize_function: Option<Value>,
    /// The per-timestep procedures, indexed like `TranslatorMethod`.
    methods: [Option<Value>; 5],
    /// Alist of `(event-class . procedure)`.
    per_instance_listeners: Value,
    /// Hash tables interface -> procedure, for announced and ended grobs.
    interface_acknowledger_hash: [Value; 2],
    must_be_last: bool,
    is_midi: bool,
    is_layout: bool,
}

/// `ly_assoc_get (symbol, defn, default)`.
fn assoc_get(symbol: Value, defn: Value, default: Value) -> Value {
    assq(symbol, defn).and_then(|entry| entry.as_pair()).map_or(default, |p| p.cdr())
}

fn lookup(symbol: Value, defn: Value) -> Value {
    assoc_get(symbol, defn, Value::FALSE)
}

/// The value for `symbol` if it is a procedure.
fn callable(symbol: Value, defn: Value) -> Option<Value> {
    Some(lookup(symbol, defn)).filter(|v| v.is_procedure())
}

fn init_acknowledgers(alist: Value) -> Value {
    let hash = hashtable::make_table();
    for entry in alist.iter() {
        if let Some(e) = entry.as_pair()
            && e.cdr().is_procedure()
            && e.car().is_symbol()
        {
            hashtable::table_set(hash, e.car(), e.cdr(), Mode::Eq);
        }
    }
    hash
}

impl SchemeEngraver {
    pub fn new(definition: Value) -> SchemeEngraver {
        let is_midi = to_bool(lookup(sym!("is-midi"), definition));
        let is_layout = to_bool(assoc_get(sym!("is-layout"), definition, Value::bool(!is_midi)));
        let mut listeners = Value::NIL;
        for entry in lookup(sym!("listeners"), definition).iter() {
            if let Some(e) = entry.as_pair()
                && e.cdr().is_procedure()
                && e.car().is_symbol()
            {
                listeners = Value::cons(Value::cons(e.car(), e.cdr()), listeners);
            }
        }
        let list_or_nil = |name: Value| assoc_get(name, definition, Value::NIL);
        SchemeEngraver {
            initialize_function: callable(sym!("initialize"), definition),
            finalize_function: callable(sym!("finalize"), definition),
            methods: [
                callable(sym!("start-translation-timestep"), definition),
                callable(sym!("stop-translation-timestep"), definition),
                callable(sym!("pre-process-music"), definition),
                callable(sym!("process-music"), definition),
                callable(sym!("process-acknowledged"), definition),
            ],
            per_instance_listeners: listeners,
            interface_acknowledger_hash: [
                init_acknowledgers(list_or_nil(sym!("acknowledgers"))),
                init_acknowledgers(list_or_nil(sym!("end-acknowledgers"))),
            ],
            must_be_last: to_bool(lookup(sym!("must-be-last"), definition)),
            is_midi,
            is_layout,
        }
    }

    fn call(&self, f: Option<Value>, tr: &'static Translator) -> R<()> {
        if let Some(f) = f {
            apply(f, &[tr.value()])?;
        }
        Ok(())
    }
}

impl TranslatorImpl for SchemeEngraver {
    fn class_name(&self) -> &'static str {
        "Scheme_engraver"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn must_be_last(&self) -> bool {
        self.must_be_last
    }
    fn is_engraver(&self) -> bool {
        true
    }
    fn is_midi(&self) -> bool {
        self.is_midi
    }
    fn is_layout(&self) -> bool {
        self.is_layout
    }
    fn initialize(&self, tr: &'static Translator) -> R<()> {
        self.call(self.initialize_function, tr)
    }
    fn finalize(&self, tr: &'static Translator) -> R<()> {
        self.call(self.finalize_function, tr)
    }
    fn start_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        self.call(self.methods[0], tr)
    }
    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        self.call(self.methods[1], tr)
    }
    fn pre_process_music(&self, tr: &'static Translator) -> R<()> {
        self.call(self.methods[2], tr)
    }
    fn process_music(&self, tr: &'static Translator) -> R<()> {
        self.call(self.methods[3], tr)
    }
    fn process_acknowledged(&self, tr: &'static Translator) -> R<()> {
        self.call(self.methods[4], tr)
    }
    fn listener_list(&self) -> Value {
        self.per_instance_listeners
    }
    fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
        let table = self.interface_acknowledger_hash[if start_end == START { 0 } else { 1 }];
        hashtable::table_ref(table, sym, Mode::Eq).unwrap_or(Value::UNDEFINED)
    }
}
