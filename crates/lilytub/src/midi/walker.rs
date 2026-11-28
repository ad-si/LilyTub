//! Walks the audio items of a staff in time order and puts the MIDI events
//! they stand for on a track (lily/midi-walker.cc, flower/include/pqueue.hh).

use std::cmp::Ordering;

use super::audio::{AudioItemRef, AudioStaff, moment_to_real};
use super::chunk::MidiTrack;
use super::item::{MidiEndOfTrack, MidiItem, MidiNote, MidiNoteOff};

/// Priority queue using a (variable size) in-situ heap.
///
/// Elements that compare equal leave the queue in an order that depends on
/// how `std::push_heap` and `std::pop_heap` work, and that order ends up
/// in the MIDI file (notes of a chord that stop together).  The algorithms
/// below are those of LLVM's libc++, which the reference build uses.
/// GNU's libstdc++ pops in a different way, so LilyPond binaries built with
/// it order such events differently.
pub struct PQueue<T> {
    heap_array: Vec<T>,
    compare: fn(&T, &T) -> Ordering,
}

impl<T: Copy> PQueue<T> {
    pub fn new(compare: fn(&T, &T) -> Ordering) -> PQueue<T> {
        PQueue { heap_array: Vec::new(), compare }
    }

    /// Access a heap element.  Careful with this, as changing the priority
    /// breaks the invariants.
    pub fn get_mut(&mut self, i: usize) -> &mut T {
        &mut self.heap_array[i]
    }

    pub fn at(&self, i: usize) -> &T {
        &self.heap_array[i]
    }

    pub fn front(&self) -> &T {
        &self.heap_array[0]
    }

    pub fn size(&self) -> usize {
        self.heap_array.len()
    }

    fn greater(&self, e1: &T, e2: &T) -> bool {
        (self.compare)(e1, e2) == Ordering::Greater
    }

    /// Moves the last of the first `len` elements up to its place.
    fn sift_up(&mut self, len: usize) {
        if len > 1 {
            let mut last = len - 1;
            let mut parent = (len - 2) / 2;
            if self.greater(&self.heap_array[parent], &self.heap_array[last]) {
                let t = self.heap_array[last];
                loop {
                    self.heap_array[last] = self.heap_array[parent];
                    last = parent;
                    if parent == 0 {
                        break;
                    }
                    parent = (parent - 1) / 2;
                    if !self.greater(&self.heap_array[parent], &t) {
                        break;
                    }
                }
                self.heap_array[last] = t;
            }
        }
    }

    /// `std::push_heap`.
    pub fn insert(&mut self, v: T) {
        self.heap_array.push(v);
        self.sift_up(self.heap_array.len());
    }

    /// `std::pop_heap`: moves the smallest element to the end.  The hole
    /// it leaves travels down to a leaf, which the last element then fills
    /// before it is sifted up again (Floyd's method).
    fn pop_heap(&mut self) {
        let len = self.heap_array.len();
        if len > 1 {
            let top = self.heap_array[0];
            let mut hole = 0;
            let mut child = 0;
            loop {
                child = 2 * child + 1;
                if child + 1 < len && self.greater(&self.heap_array[child], &self.heap_array[child + 1]) {
                    // The right child exists and goes first.
                    child += 1;
                }
                self.heap_array[hole] = self.heap_array[child];
                hole = child;
                if child > (len - 2) / 2 {
                    break;
                }
            }
            let last = len - 1;
            if hole == last {
                self.heap_array[hole] = top;
            } else {
                self.heap_array[hole] = self.heap_array[last];
                self.heap_array[last] = top;
                self.sift_up(hole + 1);
            }
        }
    }

    pub fn delmin(&mut self) {
        assert!(self.size() != 0);
        self.pop_heap();
        self.heap_array.pop();
    }

    /// Removes and returns the smallest element.
    pub fn get(&mut self) -> T {
        assert!(self.size() != 0);
        self.pop_heap();
        self.heap_array.pop().expect("non-empty queue")
    }
}

/// The pending end of a note: `key` is the tick at which to stop it.
#[derive(Clone, Copy)]
pub struct MidiNoteEvent {
    pub val: MidiNoteOff,
    pub key: i32,
    /// Set when another queue entry has taken over stopping the note.
    pub ignore: bool,
}

pub fn compare(left: &MidiNoteEvent, right: &MidiNoteEvent) -> Ordering {
    left.key.cmp(&right.key)
}

/// Walk audio and output MIDI.
pub struct MidiWalker<'a> {
    track: &'a mut MidiTrack,
    percussion: bool,
    merge_unisons: bool,
    index: usize,
    items: Vec<AudioItemRef>,
    stop_note_queue: PQueue<MidiNoteEvent>,
    last_tick: i32,
}

impl<'a> MidiWalker<'a> {
    pub fn new(audio_staff: &AudioStaff, track: &'a mut MidiTrack, start_tick: i32) -> MidiWalker<'a> {
        let mut items = audio_staff.audio_items.borrow().clone();
        // The sort is stable: items of one moment keep the order in which
        // they were added to the staff.
        items.sort_by(|a, b| a.item().column().when().compare(b.item().column().when()));
        MidiWalker {
            track,
            percussion: audio_staff.percussion.get(),
            merge_unisons: audio_staff.merge_unisons.get(),
            index: 0,
            items,
            stop_note_queue: PQueue::new(compare),
            // Scores that begin with grace notes start at negative times.
            // This is OK - MIDI output doesn't use absolute ticks, only
            // differences.
            last_tick: start_tick,
        }
    }

    pub fn finalize(&mut self, end_tick: i32) {
        self.do_stop_notes(i32::MAX);

        let delta_ticks = if end_tick >= self.last_tick { end_tick - self.last_tick } else { 0 };
        self.track.push_back(delta_ticks, MidiItem::EndOfTrack(MidiEndOfTrack));
    }

    /// Find out if start_note event is needed, and do it if needed.
    fn do_start_note(&mut self, note: MidiNote) {
        let ptr = self.items[self.index];
        assert!(matches!(ptr, AudioItemRef::Note(n) if std::ptr::eq(n, note.audio)));
        let now_ticks = ptr.item().column().ticks();

        let mut stop_ticks = (moment_to_real(note.audio.length_mom.get()) * f64::from(384 * 4)) as i32 + now_ticks;
        let mut start = true;
        for i in 0..self.stop_note_queue.size() {
            let queued = *self.stop_note_queue.at(i);
            // if this pitch already in queue, and is not already ignored
            if !queued.ignore && queued.val.get_semitone_pitch() == note.get_semitone_pitch() {
                let queued_ticks = queued.val.note.audio.item.column().ticks();
                // If the two notes started at the same time, or option is set,
                if now_ticks == queued_ticks || self.merge_unisons {
                    // merge them.
                    if queued.key < stop_ticks {
                        let e = MidiNoteEvent { val: queued.val, key: stop_ticks, ignore: false };
                        self.stop_note_queue.get_mut(i).ignore = true;
                        self.stop_note_queue.insert(e);
                    }
                    start = false;
                    break;
                } else {
                    // A note was played that interruped a played note.
                    // Stop the old note, and continue to the greatest moment
                    // between the two.
                    if queued.key > stop_ticks {
                        stop_ticks = queued.key;
                    }
                    self.output_event(now_ticks, MidiItem::NoteOff(queued.val));
                    self.stop_note_queue.get_mut(i).ignore = true;
                    break;
                }
            }
        }

        if start {
            let e = MidiNoteEvent { val: MidiNoteOff::new(&note), key: stop_ticks, ignore: false };
            self.stop_note_queue.insert(e);
            self.output_event(now_ticks, MidiItem::Note(note));
        }
    }

    fn do_stop_notes(&mut self, max_ticks: i32) {
        while self.stop_note_queue.size() != 0 && self.stop_note_queue.front().key <= max_ticks {
            let e = self.stop_note_queue.get();
            if e.ignore {
                continue;
            }

            self.output_event(e.key, MidiItem::NoteOff(e.val));
        }
    }

    fn output_event(&mut self, now_ticks: i32, l: MidiItem) {
        let mut delta_ticks = now_ticks - self.last_tick;
        self.last_tick = now_ticks;

        // this is not correct, but at least it doesn't crash when you
        // start with graces
        if delta_ticks < 0 {
            crate::warn::programming_error("Going back in MIDI time.", "");
            delta_ticks = 0;
        }

        self.track.add(delta_ticks, l);
    }

    pub fn process(&mut self) {
        let audio = self.items[self.index];
        let col = audio.item().column();
        self.do_stop_notes(col.ticks());

        if let Some(midi) = self.get_midi(audio) {
            if let MidiItem::Note(note) = midi {
                // A note that was tied to an earlier one has no length left.
                if !note.audio.length_mom.get().is_zero() {
                    self.do_start_note(note);
                }
            } else {
                self.output_event(audio.item().column().ticks(), midi);
            }
        }
    }

    fn get_midi(&self, i: AudioItemRef) -> Option<MidiItem> {
        let mut mi = MidiItem::get_midi(i);
        if self.percussion
            && let Some(channel) = mi.as_mut().and_then(MidiItem::channel_mut)
        {
            *channel = 9;
        }
        mi
    }

    pub fn ok(&self) -> bool {
        self.index < self.items.len()
    }

    /// Upstream's `operator++`.
    pub fn next(&mut self) {
        assert!(self.ok());
        self.index += 1;
    }
}
