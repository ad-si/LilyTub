//! Listeners that record a pair of span events by their `span-direction`:
//! one for START and one for STOP (lily/include/span-event-listener.hh).

use std::cell::Cell;

use lilytub_scheme::sym;

use crate::geometry::{CENTER, Direction};
use crate::prob::{Prob, assign_event_once};

pub struct SpanEventListener {
    /// The START and the STOP event.
    events: [Cell<Option<&'static Prob>>; 2],
    /// Whether a second event for a direction is refused (with a warning
    /// if it differs) rather than replacing the first.
    once: bool,
}

impl SpanEventListener {
    /// Records the first START event and the first STOP event
    /// (`Unique_span_event_listener`).
    pub fn unique() -> SpanEventListener {
        SpanEventListener { events: [Cell::new(None), Cell::new(None)], once: true }
    }

    /// Records the most recent START and STOP events
    /// (`Last_span_event_listener`).
    pub fn last() -> SpanEventListener {
        SpanEventListener { events: [Cell::new(None), Cell::new(None)], once: false }
    }

    pub fn listen(&self, ev: &'static Prob) {
        let d = Direction::from_value(ev.get_property(sym!("span-direction")));
        if d == CENTER {
            ev.programming_error("event span-direction is not set");
            return;
        }
        let slot = &self.events[usize::from(d > CENTER)];
        if self.once {
            assign_event_once(slot, ev);
        } else {
            slot.set(Some(ev));
        }
    }

    /// Forgets everything.
    pub fn reset(&self) {
        self.events[0].set(None);
        self.events[1].set(None);
    }

    pub fn get_start(&self) -> Option<&'static Prob> {
        self.events[0].get()
    }

    pub fn get_stop(&self) -> Option<&'static Prob> {
        self.events[1].get()
    }

    /// Either event, preferring the stop event.
    pub fn get_stop_or_start(&self) -> Option<&'static Prob> {
        self.get_stop().or_else(|| self.get_start())
    }
}
