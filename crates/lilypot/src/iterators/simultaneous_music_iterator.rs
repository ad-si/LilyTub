//! Simultaneous music iteration: an iterator per element, all running
//! in parallel (lily/simultaneous-music-iterator.cc).

use std::any::Any;
use std::cell::RefCell;

use lilypot_scheme::{R, sym};

use super::min_moment;
use crate::iterator_constructor;
use crate::moment::Moment;
use crate::music_iterator::{IteratorImpl, MusicIterator};
use crate::prob::as_music;

#[derive(Default)]
pub struct SimultaneousMusicIterator {
    children_list: RefCell<Vec<&'static MusicIterator>>,
}

impl SimultaneousMusicIterator {
    /// A snapshot: the children may run code that walks or changes the
    /// list, so it is never kept borrowed across calls to them.
    pub fn get_children(&self) -> Vec<&'static MusicIterator> {
        self.children_list.borrow().clone()
    }

    fn child_at(&self, i: usize) -> Option<&'static MusicIterator> {
        self.children_list.borrow().get(i).copied()
    }

    /// Quits and removes the child at `i` if it is done; returns the index
    /// of the next child to look at.
    fn erase_if_done(&self, i: usize, child: &'static MusicIterator) -> R<usize> {
        if !child.ok() {
            child.quit()?;
            self.children_list.borrow_mut().remove(i);
            Ok(i)
        } else {
            Ok(i + 1)
        }
    }
}

impl IteratorImpl for SimultaneousMusicIterator {
    fn class_name(&self) -> &'static str {
        "Simultaneous_music_iterator"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn preorder_walk(&self, it: &'static MusicIterator, visit: &mut dyn FnMut(&'static MusicIterator)) {
        visit(it);
        for child in self.get_children() {
            child.preorder_walk(visit);
        }
    }
    fn create_children(&self, it: &'static MusicIterator) -> R<()> {
        self.children_list.borrow_mut().clear();
        for item in it.get_music().get_property(sym!("elements")).iter() {
            // The list is one of music: other things are skipped.
            if let Some(mus) = as_music(item) {
                let mi = it.create_child(mus)?;
                self.children_list.borrow_mut().push(mi);
            }
        }
        Ok(())
    }
    fn create_contexts(&self, it: &'static MusicIterator) -> R<()> {
        let my_context = it.get_context();
        let mut i = 0;
        while let Some(child) = self.child_at(i) {
            if let Some(c) = my_context {
                child.init_context(c)?;
            }
            // Why might a newly created iterator not be OK?  An example is
            // a Sequential_iterator with no elements.
            i = self.erase_if_done(i, child)?;
        }

        // Sequential_iterator follows its children into their contexts.
        // This iterator does not -- which one would it follow?  At least
        // avoid squatting in the Global context.
        it.descend_to_user_accessible_context()
    }
    fn process(&self, it: &'static MusicIterator, until: Moment) -> R<()> {
        // If we have some iterators with definite next moment and none of
        // them remain after processing, we take the iterators with
        // indefinite next moment along.  That makes sure that no
        // Lyric_combine_music_iterator will outstay its welcome.
        let finite = !it.pending_moment().main_part.is_infinite();
        let mut i = 0;
        while let Some(child) = self.child_at(i) {
            if child.run_always() || child.pending_moment() == until {
                child.process(until)?;
            }
            i = self.erase_if_done(i, child)?;
        }
        // If there were definite-ended iterators and all of them died, take
        // the rest of the iterators along with them.  They have likely lost
        // their reference iterators.  Basing this on the actual music
        // contexts is not reliable since something like
        //   \new Voice = blah {
        //     << \context Voice = blah { c4 d } \addlyrics { oh no } >> e f
        //   }
        // cannot wait for the death of context blah before ending the
        // simultaneous iterator.
        if finite && it.pending_moment().main_part.is_infinite() {
            for child in self.get_children() {
                child.quit()?;
            }
            self.children_list.borrow_mut().clear();
        }
        Ok(())
    }
    fn pending_moment(&self, _it: &'static MusicIterator) -> Moment {
        let mut next = Moment::INFINITY;
        for child in self.get_children() {
            next = min_moment(next, child.pending_moment());
        }
        next
    }
    fn run_always(&self, _it: &'static MusicIterator) -> bool {
        self.get_children().into_iter().any(MusicIterator::run_always)
    }
    fn do_quit(&self, _it: &'static MusicIterator) -> R<()> {
        for child in self.get_children() {
            child.quit()?;
        }
        Ok(())
    }
}

pub(crate) fn init() {
    iterator_constructor!("ly:simultaneous-music-iterator::constructor", SimultaneousMusicIterator);
}
