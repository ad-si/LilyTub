//! Iterators of `\set`, `\unset`, `\override` and `\revert`
//! (lily/property-iterator.cc).

use std::any::Any;

use lilytub_scheme::prims::control::object_property;
use lilytub_scheme::{R, Value, sym};

use crate::iterator_constructor;
use crate::moment::Moment;
use crate::music_iterator::{IteratorImpl, MusicIterator, SimpleMusicIterator};
use crate::prob::Prob;
use crate::scm::to_bool;

/// There is no real processing to a property: just look up the context
/// and set the property.
#[derive(Default)]
pub struct PropertyIterator {
    base: SimpleMusicIterator,
}

impl IteratorImpl for PropertyIterator {
    fn class_name(&self) -> &'static str {
        "Property_iterator"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn base(&self) -> Option<&dyn IteratorImpl> {
        Some(&self.base)
    }
    fn process(&self, it: &'static MusicIterator, mom: Moment) -> R<()> {
        let o = it.get_context().expect("iterator without context");
        let m = it.get_music();

        o.send_stream_event(
            "SetProperty",
            Some(m.origin()),
            &[
                (sym!("symbol"), m.get_property(sym!("symbol"))),
                (sym!("value"), m.get_property(sym!("value"))),
                (sym!("once"), m.get_property(sym!("once"))),
            ],
        )?;

        self.base.process(it, mom)
    }
}

#[derive(Default)]
pub struct PropertyUnsetIterator {
    base: SimpleMusicIterator,
}

impl IteratorImpl for PropertyUnsetIterator {
    fn class_name(&self) -> &'static str {
        "Property_unset_iterator"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn base(&self) -> Option<&dyn IteratorImpl> {
        Some(&self.base)
    }
    fn process(&self, it: &'static MusicIterator, mom: Moment) -> R<()> {
        let o = it.get_context().expect("iterator without context");
        let m = it.get_music();

        o.send_stream_event(
            "UnsetProperty",
            Some(m.origin()),
            &[(sym!("symbol"), m.get_property(sym!("symbol"))), (sym!("once"), m.get_property(sym!("once")))],
        )?;

        self.base.process(it, mom)
    }
}

fn check_grob(mus: &Prob, sym: Value) -> bool {
    let g = to_bool(object_property(sym, sym!("is-grob?")));
    if !g {
        mus.warning(&format!("not a grob name, `{}'", sym.symbol_name().unwrap_or("")));
    }
    g
}

fn get_property_path(m: &Prob) -> Value {
    let eprop = m.get_property(sym!("grob-property"));
    if eprop.is_symbol() {
        return Value::list(&[eprop]);
    }
    m.get_property(sym!("grob-property-path"))
}

#[derive(Default)]
pub struct PushPropertyIterator {
    base: SimpleMusicIterator,
}

impl IteratorImpl for PushPropertyIterator {
    fn class_name(&self) -> &'static str {
        "Push_property_iterator"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn base(&self) -> Option<&dyn IteratorImpl> {
        Some(&self.base)
    }
    fn process(&self, it: &'static MusicIterator, m: Moment) -> R<()> {
        let music = it.get_music();
        let sym = music.get_property(sym!("symbol"));
        if check_grob(music, sym) {
            let grob_property_path = get_property_path(music);
            let val = music.get_property(sym!("grob-value"));
            let once = music.get_property(sym!("once"));
            let context = it.get_context().expect("iterator without context");

            if to_bool(music.get_property(sym!("pop-first"))) && !to_bool(once) {
                context.send_stream_event("Revert", it.origin(), &[(sym!("symbol"), sym), (sym!("property-path"), grob_property_path)])?;
            }

            context.send_stream_event(
                "Override",
                it.origin(),
                &[(sym!("symbol"), sym), (sym!("property-path"), grob_property_path), (sym!("once"), once), (sym!("value"), val)],
            )?;
        }
        self.base.process(it, m)
    }
}

#[derive(Default)]
pub struct PopPropertyIterator {
    base: SimpleMusicIterator,
}

impl IteratorImpl for PopPropertyIterator {
    fn class_name(&self) -> &'static str {
        "Pop_property_iterator"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn base(&self) -> Option<&dyn IteratorImpl> {
        Some(&self.base)
    }
    fn process(&self, it: &'static MusicIterator, mom: Moment) -> R<()> {
        let m = it.get_music();
        let sym = m.get_property(sym!("symbol"));

        if check_grob(m, sym) {
            let grob_property_path = get_property_path(m);
            let context = it.get_context().expect("iterator without context");

            context.send_stream_event(
                "Revert",
                Some(m.origin()),
                &[(sym!("symbol"), sym), (sym!("once"), m.get_property(sym!("once"))), (sym!("property-path"), grob_property_path)],
            )?;
        }
        self.base.process(it, mom)
    }
}

pub(crate) fn init() {
    iterator_constructor!("ly:pop-property-iterator::constructor", PopPropertyIterator);
    iterator_constructor!("ly:push-property-iterator::constructor", PushPropertyIterator);
    iterator_constructor!("ly:property-iterator::constructor", PropertyIterator);
    iterator_constructor!("ly:property-unset-iterator::constructor", PropertyUnsetIterator);
}
