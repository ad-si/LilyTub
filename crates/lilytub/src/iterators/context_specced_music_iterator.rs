//! Iterator of `\context` and `\new`: finds or creates the context for
//! the wrapped music (lily/context-specced-music-iterator.cc).

use std::any::Any;

use lilytub_scheme::{R, sym};

use crate::context::Context;
use crate::geometry::{CENTER, DOWN, Direction};
use crate::iterator_constructor;
use crate::music_iterator::{IteratorImpl, MusicIterator, MusicWrapperIterator};
use crate::scm::to_bool;

#[derive(Default)]
pub struct ContextSpeccedMusicIterator {
    base: MusicWrapperIterator,
}

impl IteratorImpl for ContextSpeccedMusicIterator {
    fn class_name(&self) -> &'static str {
        // Upstream does not override the class name.
        self.base.class_name()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn base(&self) -> Option<&dyn IteratorImpl> {
        Some(&self.base)
    }
    fn create_contexts(&self, it: &'static MusicIterator) -> R<()> {
        // Change context in the wrapper before creating contexts for the
        // wrapped iterators.
        let music = it.get_music();
        let ct = music.get_property(sym!("context-type"));
        let c_id = music.get_property(sym!("context-id")).as_string().unwrap_or_default();
        let ops = music.get_property(sym!("property-operations"));
        let dir = Direction::from_value(music.get_property(sym!("search-direction")));
        let own = it.get_own_context().expect("iterator without context");

        let a = if to_bool(music.get_property(sym!("create-new"))) {
            let a = own.create_unique_context(dir, ct, &c_id, ops)?;
            if a.is_none() {
                it.warning(&format!("cannot create context: {}", Context::diagnostic_id(ct, &c_id)));
            }
            a
        } else {
            let a = own.find_create_context(dir, ct, &c_id, ops)?;
            if a.is_some() {
                // Success.
            } else if dir == CENTER {
                it.warning(&format!("cannot find or create context: {}", Context::diagnostic_id(ct, &c_id)));
            } else if dir == DOWN {
                // Upstream does not warn: warnings in regression tests would
                // be pretty common otherwise.
            } else {
                // Though we called find_create_context, UP mode just
                // searches existing contexts.
                it.warning(&format!("cannot find context: {}", Context::diagnostic_id(ct, &c_id)));
            }
            a
        };

        if a.is_some() {
            it.set_own_context(a);
        }

        self.base.create_contexts(it)
    }
}

pub(crate) fn init() {
    iterator_constructor!("ly:context-specced-music-iterator::constructor", ContextSpeccedMusicIterator);
}
