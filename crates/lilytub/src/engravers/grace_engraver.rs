//! lily/grace-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, sym};

use crate::callback;
use crate::context::{Context, find_context_above};
use crate::context_property::GrobPropertyInfo;
use crate::listener::Listener;
use crate::moment::Moment;
use crate::scm::type_error;
use crate::translator::{Translator, TranslatorImpl, add_translator, translator_arg};
use crate::warn;

/// One override made for grace time: the context, the grob name and the
/// cell that cancels exactly this override.
type GraceSetting = (&'static Context, Value, Value);

pub struct GraceEngraver {
    last_moment: Cell<Moment>,
    /// In the order the overrides were made; upstream keeps a list with
    /// the newest first.
    grace_settings: RefCell<Vec<GraceSetting>>,
}

/// `GET_LISTENER (this, grace_change)`.
fn grace_change_listener(tr: &'static Translator) -> Value {
    Listener::make(
        callback!("Grace_engraver::grace_change", |target, _ev| {
            let tr = translator_arg("trampoline", 1, target)?;
            match tr.downcast::<GraceEngraver>() {
                // The iterator should usually come before process_music.
                Some(me) => me.consider_change_grace_settings(tr),
                None => type_error("trampoline", 1, target, "Grace_engraver"),
            }
        }),
        tr.value(),
    )
}

impl GraceEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(GraceEngraver { last_moment: Cell::new(-Moment::INFINITY), grace_settings: RefCell::new(Vec::new()) }))
    }

    fn consider_change_grace_settings(&self, tr: &'static Translator) -> R<()> {
        let now = tr.now_mom();
        if now.grace_part.is_zero() {
            let settings: Vec<GraceSetting> = std::mem::take(&mut *self.grace_settings.borrow_mut());
            for &(context, grob, cell) in settings.iter().rev() {
                GrobPropertyInfo::new(context, grob).matched_pop(cell);
            }
        } else if self.last_moment.get().grace_part.is_zero() {
            let settings = tr.get_property(sym!("graceSettings"));

            self.grace_settings.borrow_mut().clear();
            let mut s = settings;
            while let Some(p) = s.as_pair() {
                let entry = p.car();
                let context_name = entry.car()?;
                let grob = entry.cdr()?.car()?;
                let mut sym = entry.cdr()?.cdr()?.car()?;
                let val = entry.cdr()?.cdr()?.cdr()?.car()?;

                if !sym.is_pair() {
                    sym = Value::list(&[sym]);
                }

                match find_context_above(Some(tr.context()), context_name, "")? {
                    Some(c) => {
                        let cell = GrobPropertyInfo::new(c, grob).push(sym, val)?;
                        self.grace_settings.borrow_mut().push((c, grob, cell));
                    }
                    None => warn::programming_error(
                        &format!("cannot find context from graceSettings: {}", context_name.symbol_name().unwrap_or("")),
                        "",
                    ),
                }
                s = p.cdr();
            }
        }

        self.last_moment.set(now);
        Ok(())
    }
}

impl TranslatorImpl for GraceEngraver {
    fn class_name(&self) -> &'static str {
        "Grace_engraver"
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

    // In grace time at initialization, a GraceChange event from the grace
    // iterator is unlikely to come yet, so grace mode starts anyway.  The
    // downside is confusion with something like
    //
    //   \new Voice { \oneVoice \grace { c''8 8 } g'1 }
    //
    // where \grace executes its actions already before \oneVoice, causing
    // different stem directions.
    fn initialize(&self, tr: &'static Translator) -> R<()> {
        self.consider_change_grace_settings(tr)?;
        let d = tr.context().event_source();
        d.add_listener(grace_change_listener(tr), sym!("GraceChange"));
        Ok(())
    }

    // If the grace iterator has moved off to some other context, the
    // GraceChange event might not be seen here.  The settings still have
    // to change into or out of grace mode as appropriate.
    fn process_music(&self, tr: &'static Translator) -> R<()> {
        // In particular, this gets us out of grace mode again when the
        // connection to the iterator is lost.
        if self.last_moment.get() != tr.now_mom() {
            self.consider_change_grace_settings(tr)?;
        }
        Ok(())
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        let d = tr.context().event_source();
        d.remove_listener(grace_change_listener(tr), sym!("GraceChange"));
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Grace_engraver", Value::NIL, GraceEngraver::create);
}
