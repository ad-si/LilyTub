//! Articulations of notes inside and outside of chords (lily/articulations.cc,
//! lily/include/articulations.hh).

use lilypot_scheme::{Value, intern, sym};

use crate::prob::{Prob, as_stream_event};

/// `articulation_list`: for each note event its articulation of class
/// `articulation_name`, or `'()`.
///
/// Articulations entered inside a chord are stored on the note; those
/// entered outside of it come as events of their own, and are dealt out to
/// the notes in order, the last one serving all remaining notes.
pub fn articulation_list(note_events: &[&'static Prob], articulation_events: &[&'static Prob], articulation_name: &str) -> Value {
    let class_name = intern(articulation_name);
    let mut articulations = Vec::with_capacity(note_events.len());
    let mut j = 0;

    for event in note_events {
        // Elements that are no stream events are skipped, as
        // `ly_smob_list<Stream_event>` yields null pointers for them.
        let mut articulation_event =
            event.get_property(sym!("articulations")).iter().filter_map(as_stream_event).find(|art| art.in_event_class(class_name));

        if articulation_event.is_none() && j < articulation_events.len() {
            articulation_event = Some(articulation_events[j]);
            if j + 1 < articulation_events.len() {
                j += 1;
            }
        }
        articulations.push(articulation_event.map_or(Value::NIL, Prob::value));
    }

    Value::list(&articulations)
}

pub(crate) fn init() {}
