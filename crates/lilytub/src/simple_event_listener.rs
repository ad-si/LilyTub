//! A listener that records that an event has been heard
//! (lily/include/simple-event-listener.hh).

use std::cell::Cell;

use crate::prob::Prob;

/// `Boolean_event_listener`.
#[derive(Default)]
pub struct BooleanEventListener {
    heard: Cell<bool>,
}

impl BooleanEventListener {
    pub fn new() -> BooleanEventListener {
        BooleanEventListener::default()
    }

    pub fn listen(&self, _ev: &'static Prob) {
        self.heard.set(true);
    }

    pub fn heard(&self) -> bool {
        self.heard.get()
    }

    pub fn reset(&self) {
        self.heard.set(false);
    }

    pub fn set_heard(&self, b: bool) {
        self.heard.set(b);
    }
}
