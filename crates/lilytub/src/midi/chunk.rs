//! The chunks of a Standard MIDI File: the header and the tracks
//! (lily/midi-chunk.cc).

use lilytub_scheme::R;

use super::item::{MidiItem, int2midi_varint_string};
use super::{be_u16, be_u32};

/// Timed MIDI event.
#[derive(Clone, Copy)]
pub struct MidiEvent {
    pub delta_ticks: i32,
    pub midi: MidiItem,
}

impl MidiEvent {
    pub fn new(delta_ticks: i32, midi: MidiItem) -> MidiEvent {
        MidiEvent { delta_ticks, midi }
    }

    pub fn to_bytes(&self) -> R<Vec<u8>> {
        let mut str = int2midi_varint_string(self.delta_ticks);
        str.extend(self.midi.to_bytes()?);
        Ok(str)
    }
}

/// The fixed parts of a chunk: its four-letter type, the data it starts
/// with and what follows the data.
#[derive(Default)]
pub struct MidiChunk {
    data_string: Vec<u8>,
    footer_string: Vec<u8>,
    header_string: Vec<u8>,
}

impl MidiChunk {
    pub fn set(&mut self, header_string: &[u8], data_string: &[u8], footer_string: &[u8]) {
        self.data_string = data_string.to_vec();
        self.footer_string = footer_string.to_vec();
        self.header_string = header_string.to_vec();
    }
}

/// Variable sized MIDI data: what the classes derived from `Midi_chunk`
/// have in common.
pub trait Chunk {
    fn chunk(&self) -> &MidiChunk;

    fn data_string(&self) -> R<Vec<u8>> {
        Ok(self.chunk().data_string.clone())
    }

    /// The whole chunk: type, length of the rest, data and footer
    /// (upstream's `to_string`).
    fn to_bytes(&self) -> R<Vec<u8>> {
        let chunk = self.chunk();
        let mut str = chunk.header_string.clone();
        let dat = self.data_string()?;
        let total = (dat.len() + chunk.footer_string.len()) as u32;
        str.extend(be_u32(total));
        str.extend(dat);
        str.extend(&chunk.footer_string);
        Ok(str)
    }
}

impl Chunk for MidiChunk {
    fn chunk(&self) -> &MidiChunk {
        self
    }
}

pub struct MidiHeader {
    chunk: MidiChunk,
}

impl MidiHeader {
    pub fn new(format: i32, tracks: i32, clocks_per_4: i32) -> MidiHeader {
        let mut str = be_u16(format as u16).to_vec();
        str.extend(be_u16(tracks as u16));
        str.extend(be_u16(clocks_per_4 as u16));

        let mut chunk = MidiChunk::default();
        chunk.set(b"MThd", &str, b"");
        MidiHeader { chunk }
    }
}

impl Chunk for MidiHeader {
    fn chunk(&self) -> &MidiChunk {
        &self.chunk
    }
}

pub struct MidiTrack {
    chunk: MidiChunk,
    pub number: i32,
    pub events: Vec<MidiEvent>,
}

impl MidiTrack {
    /// With `port`, the track starts by selecting the MIDI port with its
    /// own number.
    pub fn new(number: i32, port: bool) -> MidiTrack {
        let mut data_string = Vec::new();
        if port {
            data_string.extend([0x00, 0xff, 0x21, 0x01, number as u8]);
        }

        let mut chunk = MidiChunk::default();
        chunk.set(b"MTrk", &data_string, b"");
        MidiTrack { chunk, number, events: Vec::new() }
    }

    /// Appends an event.
    pub fn push_back(&mut self, delta_ticks: i32, midi: MidiItem) {
        assert!(delta_ticks >= 0);
        self.events.push(MidiEvent::new(delta_ticks, midi));
    }

    /// Adds an event, keeping the starts of notes behind everything else
    /// that happens at the same time.
    pub fn add(&mut self, delta_ticks: i32, midi: MidiItem) {
        assert!(delta_ticks >= 0);

        let mut e = MidiEvent::new(delta_ticks, midi);

        // Insertion position for the new event in the track.
        let mut position = self.events.len();
        if delta_ticks == 0 && (!midi.is_note() || midi.is_note_off()) {
            // If the new event occurs at the same time as the most recently
            // added one, and the event does not represent the start of a
            // note, insert the new event before all notes (if any) already
            // starting at this time.  This is to force notes to be started
            // only after all other events (such as changes in instruments)
            // which occur at the same time have taken effect.
            while position != 0 {
                let previous = position - 1;
                let previous_event = &mut self.events[previous];
                if !previous_event.midi.is_note() || previous_event.midi.is_note_off() {
                    // Found an event that does not represent the start of a
                    // note.  Exit the loop to insert the new event in the
                    // track after this event.
                    break;
                } else if previous_event.delta_ticks != 0 {
                    // Found the start of a new note with delta_ticks != 0.
                    // Prepare to insert the new event before this event,
                    // swapping the delta_ticks fields of the events to keep
                    // the sequence of deltas consistent.
                    e.delta_ticks = previous_event.delta_ticks;
                    previous_event.delta_ticks = 0;
                    position = previous;
                    break;
                }
                // Otherwise, the event in the track is the start of a note
                // occurring at the same time as the new event: continue
                // searching for the insertion position.
                position = previous;
            }
        }
        self.events.insert(position, e);
    }
}

impl Chunk for MidiTrack {
    fn chunk(&self) -> &MidiChunk {
        &self.chunk
    }

    fn data_string(&self) -> R<Vec<u8>> {
        let mut str = self.chunk.data_string.clone();
        for event in &self.events {
            str.extend(event.to_bytes()?);
        }
        Ok(str)
    }
}
