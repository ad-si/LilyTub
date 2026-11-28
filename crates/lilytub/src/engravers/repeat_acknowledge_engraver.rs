//! lily/repeat-acknowledge-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::prob::Prob;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

pub struct RepeatAcknowledgeEngraver {
    heard_volta_repeat_end: Cell<bool>,
    heard_volta_repeat_start: Cell<bool>,
}

impl RepeatAcknowledgeEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(RepeatAcknowledgeEngraver { heard_volta_repeat_end: Cell::new(false), heard_volta_repeat_start: Cell::new(false) }))
    }

    fn add_repeat_command(&self, tr: &'static Translator, new_cmd: Value) -> R<()> {
        let sym = sym!("repeatCommands");
        if let Some((where_, cmds)) = tr.context().where_defined(sym)
            // `ly_cheap_is_list`
            && (cmds.is_pair() || cmds.is_nil())
        {
            where_.set_property(sym, Value::cons(new_cmd, cmds))?;
        }
        Ok(())
    }

    fn listen_volta_repeat_end(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        if !self.heard_volta_repeat_end.get() {
            let count = ev.get_property(sym!("return-count")).as_fixnum().unwrap_or(0);
            if count >= 0 {
                self.heard_volta_repeat_end.set(true);
                self.add_repeat_command(tr, Value::list(&[sym!("end-repeat"), Value::int(count)]))?;
            }
        }
        Ok(())
    }

    fn listen_volta_repeat_start(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        if !self.heard_volta_repeat_start.get() {
            let count = ev.get_property(sym!("repeat-count")).as_fixnum().unwrap_or(0);
            if count >= 1 {
                self.heard_volta_repeat_start.set(true);
                self.add_repeat_command(tr, Value::list(&[sym!("start-repeat"), Value::int(count)]))?;
            }
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(RepeatAcknowledgeEngraver, "Repeat_acknowledge_engraver";
        "volta_repeat_end" => listen_volta_repeat_end,
        "volta_repeat_start" => listen_volta_repeat_start,
    )
}

impl TranslatorImpl for RepeatAcknowledgeEngraver {
    fn class_name(&self) -> &'static str {
        "Repeat_acknowledge_engraver"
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

    fn initialize(&self, tr: &'static Translator) -> R<()> {
        tr.context().set_property(sym!("repeatCommands"), Value::NIL)
    }

    fn start_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        let where_ = match tr.context().where_defined(sym!("repeatCommands")) {
            Some((where_, _)) => where_,
            None => tr.context(),
        };
        where_.set_property(sym!("repeatCommands"), Value::NIL)
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.heard_volta_repeat_end.set(false);
        self.heard_volta_repeat_start.set(false);
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Repeat_acknowledge_engraver", listeners(), RepeatAcknowledgeEngraver::create);
}
