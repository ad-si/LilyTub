//! A reference to a context that counts as a client of it, keeping the
//! context alive (lily/context-handle.cc).
//!
//! The owner must reset the handle explicitly at the appropriate moment
//! during translation; upstream asserts that in the destructor, and there
//! are no destructors here.

use std::cell::Cell;

use crate::context::Context;

#[derive(Default)]
pub struct ContextHandle {
    context: Cell<Option<&'static Context>>,
}

impl ContextHandle {
    pub fn get(&self) -> Option<&'static Context> {
        self.context.get()
    }

    pub fn set(&self, c: Option<&'static Context>) {
        let old = self.context.get();
        if !super::same_context(old, c) {
            if let Some(old) = old {
                old.remove_client();
            }
            self.context.set(c);
            if let Some(new) = c {
                new.add_client();
            }
        }
    }

    pub fn reset(&self) {
        self.set(None);
    }
}
