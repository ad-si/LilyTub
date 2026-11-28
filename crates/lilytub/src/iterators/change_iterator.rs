//! Iterator of `\change`: moves the music of a scope to another context
//! (lily/change-iterator.cc).

use std::any::Any;

use lilytub_scheme::{R, sym};

use super::same_context;
use crate::context::{Context, find_context_near};
use crate::geometry::UP;
use crate::iterator_constructor;
use crate::moment::Moment;
use crate::music_iterator::{IteratorImpl, MusicIterator, SimpleMusicIterator};

#[derive(Default)]
pub struct ChangeIterator {
    base: SimpleMusicIterator,
}

fn change(it: &'static MusicIterator, source: &'static Context, target: &'static Context) -> R<()> {
    if same_context(it.get_context(), Some(source)) {
        // The iterator's immediate context is the one to be changed.  This
        // can't be done by pruning and grafting contexts; the iterator must
        // be changed to refer to the new context.
        it.substitute_context(source, target);
    } else {
        // The iterator's context might be a descendant of the one to be
        // changed.  Find the branch to prune, if any, and announce the
        // change.
        let mut branch = it.get_context();
        while let Some(b) = branch
            && let Some(parent) = b.get_parent()
        {
            if std::ptr::eq(parent, target) {
                // Already in its proper place.
                break;
            }
            if std::ptr::eq(parent, source) {
                b.send_stream_event("ChangeParent", it.origin(), &[(sym!("context"), target.value())])?;
                break;
            }
            branch = Some(parent);
        }
    }
    Ok(())
}

impl IteratorImpl for ChangeIterator {
    fn class_name(&self) -> &'static str {
        "Change_iterator"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn base(&self) -> Option<&dyn IteratorImpl> {
        Some(&self.base)
    }
    fn process(&self, it: &'static MusicIterator, m: Moment) -> R<()> {
        let music = it.get_music();
        let to_type = music.get_property(sym!("change-to-type"));
        let to_id = music.get_property(sym!("change-to-id")).as_string().unwrap_or_default();
        let context = it.get_context().expect("iterator without context");

        // Find the context to change from.
        match context.find_context(UP, to_type, "")? {
            Some(last) => {
                // Find the context to change to.
                match find_context_near(Some(context), to_type, &to_id)? {
                    Some(dest) => {
                        let scope = it.where_tagged(music.get_property(sym!("change-tag")));
                        let mut result = Ok(());
                        scope.preorder_walk(&mut |iter| {
                            if result.is_ok() {
                                result = change(iter, last, dest);
                            }
                        });
                        result?;
                    }
                    None => it.warning(&format!("cannot find context to change to: {}", Context::diagnostic_id(to_type, &to_id))),
                }
            }
            None => it.warning(&format!("cannot find context to change from: {}", Context::diagnostic_id(to_type, ""))),
        }

        self.base.process(it, m)
    }
}

pub(crate) fn init() {
    iterator_constructor!("ly:change-iterator::constructor", ChangeIterator);
}
