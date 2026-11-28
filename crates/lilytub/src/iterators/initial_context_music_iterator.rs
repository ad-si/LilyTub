//! An iterator a bit like `Music_wrapper_iterator`, but the only thing it
//! does with the wrapped music is to set the initial context
//! (lily/initial-context-music-iterator.cc).

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, sym};

use crate::iterator_constructor;
use crate::moment::Moment;
use crate::music_iterator::{IteratorImpl, MusicIterator};
use crate::prob::as_music;

#[derive(Default)]
pub struct InitialContextMusicIterator {
    child_iter: Cell<Option<&'static MusicIterator>>,
}

impl IteratorImpl for InitialContextMusicIterator {
    fn class_name(&self) -> &'static str {
        "Initial_context_music_iterator"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn create_children(&self, it: &'static MusicIterator) -> R<()> {
        if let Some(m) = as_music(it.get_music().get_property(sym!("element"))) {
            self.child_iter.set(Some(it.create_child(m)?));
        }
        Ok(())
    }
    fn create_contexts(&self, it: &'static MusicIterator) -> R<()> {
        if let Some(child) = self.child_iter.get()
            && let Some(own) = it.get_own_context()
        {
            child.init_context(own)?;
            // Mission accomplished.
            it.set_own_context(child.get_context());
            child.quit()?;
            self.child_iter.set(None);
        }
        Ok(())
    }
    fn pending_moment(&self, _it: &'static MusicIterator) -> Moment {
        if self.child_iter.get().is_some() { Moment::ZERO } else { Moment::INFINITY }
    }
    fn do_quit(&self, _it: &'static MusicIterator) -> R<()> {
        match self.child_iter.get() {
            Some(child) => child.quit(),
            None => Ok(()),
        }
    }
}

pub(crate) fn init() {
    iterator_constructor!("ly:initial-context-music-iterator::constructor", InitialContextMusicIterator);
}
