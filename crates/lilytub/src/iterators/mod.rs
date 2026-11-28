//! The music iterators of `lily/*-iterator.cc` that are derived from the
//! classes in `music_iterator.rs`, one module per upstream file, and the
//! helpers they share.

use lilytub_scheme::R;

use crate::context::Context;
use crate::moment::Moment;
use crate::prob::Prob;

pub mod alternative_sequence_iterator;
pub mod apply_context_iterator;
pub mod change_iterator;
pub mod context_handle;
pub mod context_specced_music_iterator;
pub mod event_chord_iterator;
pub mod fine_iterator;
pub mod grace_iterator;
pub mod initial_context_music_iterator;
pub mod lyric_combine_music_iterator;
pub mod part_combine_iterator;
pub mod percent_repeat_iterator;
pub mod property_iterator;
pub mod quote_iterator;
pub mod repeat_styler;
pub mod rhythmic_music_iterator;
pub mod sequential_iterator;
pub mod simultaneous_music_iterator;
pub mod tuplet_iterator;
pub mod volta_repeat_iterator;
pub mod volta_specced_music_iterator;

/// `std::min` for moments, which are only partially ordered in Rust:
/// the first argument wins a tie.
pub(crate) fn min_moment(a: Moment, b: Moment) -> Moment {
    if b < a { b } else { a }
}

/// `std::max` for moments: the first argument wins a tie.
pub(crate) fn max_moment(a: Moment, b: Moment) -> Moment {
    if a < b { b } else { a }
}

/// Pointer identity of two optional contexts.
pub(crate) fn same_context(a: Option<&'static Context>, b: Option<&'static Context>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => std::ptr::eq(x, y),
        (None, None) => true,
        _ => false,
    }
}

/// `Music::send_to_context`: converts the music to a stream event and
/// broadcasts it from the context.
pub(crate) fn send_to_context(m: &Prob, c: &Context) -> R<()> {
    let ev = m.to_event()?;
    c.event_source().broadcast(ev)
}

pub(crate) fn init() {
    sequential_iterator::init();
    simultaneous_music_iterator::init();
    event_chord_iterator::init();
    context_specced_music_iterator::init();
    property_iterator::init();
    change_iterator::init();
    apply_context_iterator::init();
    alternative_sequence_iterator::init();
    fine_iterator::init();
    grace_iterator::init();
    initial_context_music_iterator::init();
    lyric_combine_music_iterator::init();
    part_combine_iterator::init();
    percent_repeat_iterator::init();
    quote_iterator::init();
    rhythmic_music_iterator::init();
    tuplet_iterator::init();
    volta_repeat_iterator::init();
    volta_specced_music_iterator::init();
}
