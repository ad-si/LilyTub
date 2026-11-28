//! MIDI output: everything between the performers and the bytes of a
//! `.midi` file.
//!
//! Performers describe what a score sounds like with audio elements
//! ([`audio`]) and collect them in a [`performance::Performance`].  Writing
//! the performance walks each staff's elements in time order ([`walker`]),
//! turns them into MIDI events ([`item`]) on a track ([`chunk`]) and writes
//! the tracks to a file ([`stream`]).

pub mod audio;
pub mod cc_announcer;
pub mod chunk;
pub mod item;
pub mod performance;
pub mod stream;
pub mod walker;

pub use audio::{
    AudioColumn, AudioControlChange, AudioElement, AudioElementRef, AudioInstrument, AudioItem, AudioItemRef, AudioKey, AudioNote,
    AudioPianoPedal, AudioSpanDynamic, AudioStaff, AudioTempo, AudioText, AudioTextType, AudioTimeSignature, PedalType, moment_to_real,
    moment_to_ticks,
};
pub use cc_announcer::MidiControlChangeAnnouncer;
pub use performance::Performance;

/// `String_convert::be_u16`: big-endian bytes.
fn be_u16(u: u16) -> [u8; 2] {
    u.to_be_bytes()
}

/// `String_convert::be_u32`.
fn be_u32(u: u32) -> [u8; 4] {
    u.to_be_bytes()
}

/// `String_convert::be_u24`: the low three bytes.
fn be_u24(u: u32) -> [u8; 3] {
    let [_, b2, b1, b0] = u.to_be_bytes();
    [b2, b1, b0]
}

pub(crate) fn init() {
    performance::init();
}

#[cfg(test)]
mod tests;
