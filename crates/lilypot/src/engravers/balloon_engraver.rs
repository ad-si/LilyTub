//! lily/balloon-engraver.cc

use std::any::Any;
use std::cell::RefCell;

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_sticky};
use crate::geometry::{Direction, START};
use crate::prob::{Prob, as_stream_event};
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::{engraver_acknowledgers, translator_listeners};

pub struct BalloonEngraver {
    events: RefCell<Vec<&'static Prob>>,
}

impl BalloonEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(BalloonEngraver { events: RefCell::new(Vec::new()) }))
    }

    fn listen_annotate_output(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.events.borrow_mut().push(ev);
        Ok(())
    }

    fn acknowledge_grob(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let cause = info.event_cause()?;
        // The balloon is made by the engraver of its host, so that it is
        // announced from the host's context.
        let eng = info.origin_engraver();

        let arts = cause.map_or(Value::NIL, |c| c.get_property(sym!("articulations")));
        let mut s = arts;
        while let Some(p) = s.as_pair() {
            let e_scm = p.car();
            // Upstream dereferences the event without checking.
            let Some(e) = as_stream_event(e_scm) else {
                return lilypot_scheme::error::misc("Balloon_engraver", "articulation is not a stream event", &[]);
            };
            if e.in_event_class(sym!("annotate-output-event")) {
                make_sticky(eng, "BalloonText", info.grob(), e_scm)?;
            }
            s = p.cdr();
        }

        let events: Vec<&'static Prob> = self.events.borrow().clone();
        for ev in events {
            // Upstream's ly_symbol2string requires a symbol.
            let symbol = ev.get_property(sym!("symbol"));
            let Some(name) = symbol.symbol_name() else {
                return lilypot_scheme::error::misc("Balloon_engraver", "the symbol of an annotate-output-event is not a symbol", &[]);
            };
            if info.grob().name() == name {
                make_sticky(eng, "BalloonText", info.grob(), ev.value())?;
            }
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(BalloonEngraver, "Balloon_engraver";
        "annotate_output" => listen_annotate_output,
    )
}

impl TranslatorImpl for BalloonEngraver {
    fn class_name(&self) -> &'static str {
        "Balloon_engraver"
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
        let table = engraver_acknowledgers!(BalloonEngraver, "Balloon_engraver";
            "grob" => acknowledge_grob,
        );
        lookup_acknowledger(table, sym)
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.events.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Balloon_engraver", listeners(), BalloonEngraver::create);
}
