//! Turns absolute dynamics and (de)crescendi into dynamic spans and links
//! the notes to them (lily/dynamic-performer.cc).

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, apply, number, sym};

use crate::context::Context;
use crate::geometry::{CENTER, DOWN, Direction, Interval, START, UP, is_number_pair};
use crate::midi::audio::{AudioElementRef, AudioItemRef, AudioNote, AudioSpanDynamic};
use crate::misc::contract;
use crate::performer::{AudioElementInfo, announce_element};
use crate::prob::{Prob, assign_event_once};
use crate::scm::to_real;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::{translator_listeners, warn};

const SMALLER: Direction = Direction(-1);
const BIGGER: Direction = Direction(1);

// This performer queues a number of dynamic spans waiting for the following
// pattern before computing their volume levels.
//
//  1. the first (de)crescendo, followed by ...
//  2. zero or more spans that either change in the same direction as the
//     first or do not change, followed by ...
//  3. zero or more spans that either change in the opposite direction as the
//     first or do not change
//
// The search may be cut short by an absolute dynamic or the end of the
// context.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Waiting for a (de)crescendo.
    Initial,
    /// Enqueued the first span, gathering same-direction spans.
    Depart,
    /// Gathering opposite-direction spans.
    Return,
}

#[derive(Clone, Copy)]
struct UnfinishedSpan {
    dynamic: Option<&'static AudioSpanDynamic>,
    grow_dir: Direction,
}

impl UnfinishedSpan {
    const NONE: UnfinishedSpan = UnfinishedSpan { dynamic: None, grow_dir: CENTER };
}

#[derive(Default)]
struct DynamicQueue {
    spans: Vec<(&'static AudioSpanDynamic, Direction)>,
    /// Total duration of (de)crescendi (i.e. excluding fixed-volume spans).
    change_duration: f64,
    min_target_vol: f64,
    max_target_vol: f64,
}

impl DynamicQueue {
    fn clear(&mut self) {
        self.spans.clear();
        self.change_duration = 0.0;
    }

    fn push_back(&mut self, dynamic: &'static AudioSpanDynamic, grow_dir: Direction, min_target_vol: f64, max_target_vol: f64) {
        if grow_dir != CENTER {
            self.change_duration += dynamic.get_duration();
        }
        self.min_target_vol = min_target_vol;
        self.max_target_vol = max_target_vol;
        self.spans.push((dynamic, grow_dir));
    }

    /// Sets the starting and target volume for each span in the queue.
    /// The gain (loss) of any (de)crescendo is proportional to its share
    /// of the total time spent changing.
    fn set_volume(&self, start_vol: f64, target_vol: f64) {
        let gain = target_vol - start_vol;
        // Duration of (de)crescendi processed so far.
        let mut dur = 0.0;
        let mut vol = start_vol;
        for &(dynamic, grow_dir) in &self.spans {
            let prev_vol = vol;
            if grow_dir != CENTER {
                // Grant this (de)crescendo its portion of the gain.
                dur += dynamic.get_duration();
                vol = contract(gain, dur / self.change_duration, start_vol);
            }
            dynamic.set_volume(prev_vol, vol);
        }
    }
}

/// `Direction (double)`: the sign.
fn direction_of(x: f64) -> Direction {
    if x != 0.0 { Direction(if x.is_sign_negative() { -1 } else { 1 }) } else { CENTER }
}

/// `std::min`: the first argument unless the second is less.
fn min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

/// `std::max`: the first argument unless it is less than the second.
fn max(a: f64, b: f64) -> f64 {
    if a < b { b } else { a }
}

fn minmax(d: Direction, a: f64, b: f64) -> f64 {
    if d == UP { max(a, b) } else { min(a, b) }
}

/// Returns a volume which is reasonably distant from the given start and
/// end volumes in the given direction, for use as a peak volume in a
/// passage with a crescendo followed by a decrescendo (or vice versa).  If
/// the given volumes are equal, the returned volume is a also reasonable
/// target volume for a single (de)crescendo.
///
/// The given minimum and maximum volumes are the allowable dynamic range.
fn calc_departure_volume(depart_dir: Direction, start_vol: f64, end_vol: f64, min_vol: f64, max_vol: f64) -> f64 {
    if depart_dir == CENTER {
        return start_vol;
    }

    // Try to find a volume that is a minimum distance from the starting
    // and ending volumes.  If the endpoint volumes differ, the nearer one
    // is padded less than the farther one.
    //
    // Example: mf < ... > p.  The legacy behavior was to use a 25% of the
    // dynamic range for a (de)crescendo to an unspecified target, and this
    // tries to preserve that, but is not possible to use a 25% change for
    // both the crescendo and the decrescendo and meet the constraints of
    // this example.  The decrescendo is a greater change than the
    // crescendo.  Believing that 25% is already more than enough for
    // either, pad using 25% for the greater change and 7% for the lesser
    // change.
    const FAR_PADDING: f64 = 0.25;
    const NEAR_PADDING: f64 = 0.07;

    // If for some reason one of the endpoints is already below the
    // supposed minimum or maximum, just accept it.
    let min_vol = min(min(min_vol, start_vol), end_vol);
    let max_vol = max(max(max_vol, start_vol), end_vol);

    let vol_range = max_vol - min_vol;

    let near_vol = contract(depart_dir.sign() * NEAR_PADDING, vol_range, minmax(depart_dir, start_vol, end_vol));
    let far_vol = contract(depart_dir.sign() * FAR_PADDING, vol_range, minmax(-depart_dir, start_vol, end_vol));
    let depart_vol = minmax(depart_dir, near_vol, far_vol);
    max(min(depart_vol, max_vol), min_vol)
}

pub struct DynamicPerformer {
    notes: RefCell<Vec<&'static AudioNote>>,
    script_event: Cell<Option<&'static Prob>>,
    /// The START and the STOP event.
    span_events: [Cell<Option<&'static Prob>>; 2],
    next_grow_dir: Cell<Direction>,
    depart_dir: Cell<Direction>,
    open_span: Cell<UnfinishedSpan>,
    depart_queue: RefCell<DynamicQueue>,
    return_queue: RefCell<DynamicQueue>,
    state: Cell<State>,
}

impl DynamicPerformer {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(DynamicPerformer {
            notes: RefCell::new(Vec::new()),
            script_event: Cell::new(None),
            span_events: [Cell::new(None), Cell::new(None)],
            next_grow_dir: Cell::new(CENTER),
            depart_dir: Cell::new(CENTER),
            open_span: Cell::new(UnfinishedSpan::NONE),
            depart_queue: RefCell::new(DynamicQueue::default()),
            return_queue: RefCell::new(DynamicQueue::default()),
            state: Cell::new(State::Initial),
        }))
    }

    fn span_event(&self, d: Direction) -> &Cell<Option<&'static Prob>> {
        &self.span_events[usize::from(d > CENTER)]
    }

    fn drive_state_machine(&self, next_grow_dir: Direction) -> bool {
        match self.state.get() {
            State::Initial => {
                if next_grow_dir != CENTER {
                    self.state.set(State::Depart);
                    self.depart_dir.set(next_grow_dir);
                }
            }
            State::Depart => {
                if next_grow_dir == -self.depart_dir.get() {
                    self.state.set(State::Return);
                }
            }
            State::Return => {
                if next_grow_dir == self.depart_dir.get() {
                    self.state.set(State::Depart);
                    return true;
                }
            }
        }
        false
    }

    fn close_and_enqueue_span(&self, tr: &'static Translator) -> R<()> {
        let open_span = self.open_span.get();
        match open_span.dynamic {
            None => warn::programming_error("no open dynamic span", ""),
            Some(dynamic) => {
                // Changing equalizer settings in the course of the
                // performance does not seem very likely.  This is a fig
                // leaf: Equalize these limit volumes now as the required
                // context properties are current.  Note that only the
                // limits at the end of the last span in the queue are kept.

                // Resist diminishing to silence.
                let min_target = self.equalize_volume(tr, 0.1)?;
                let max_target = self.equalize_volume(tr, AudioSpanDynamic::MAXIMUM_VOLUME)?;

                dynamic.set_end_moment(tr.now_mom());
                let dq = if self.state.get() == State::Return { &self.return_queue } else { &self.depart_queue };
                dq.borrow_mut().push_back(dynamic, open_span.grow_dir, min_target, max_target);
            }
        }
        self.open_span.set(UnfinishedSpan::NONE);
        Ok(())
    }

    /// Computes the volumes of the queued spans.  `next_vol < 0` means
    /// select a target dynamic based on growth direction.  Returns the
    /// actual next volume (computed if not provided).
    fn finish_queued_spans(&self, next_vol: f64) -> f64 {
        let mut depart_queue = self.depart_queue.borrow_mut();
        let Some(&(first, _)) = depart_queue.spans.first() else {
            warn::programming_error("no dynamic span to finish", "");
            return next_vol;
        };
        let start_vol = first.get_start_volume();
        let depart_dir = self.depart_dir.get();
        let mut return_queue = self.return_queue.borrow_mut();

        if return_queue.spans.is_empty() {
            let mut depart_vol = next_vol;

            // If the next dynamic is not specified or is inconsistent with
            // the direction of growth, choose a reasonable target.
            if next_vol < 0.0 || depart_dir != direction_of(next_vol - start_vol) {
                depart_vol =
                    calc_departure_volume(depart_dir, start_vol, start_vol, depart_queue.min_target_vol, depart_queue.max_target_vol);
            }

            depart_queue.set_volume(start_vol, depart_vol);
            depart_queue.clear();
            if next_vol >= 0.0 { next_vol } else { depart_vol }
        } else {
            // If the next dynamic is not specified, return to the starting
            // volume.
            let return_vol = if next_vol >= 0.0 { next_vol } else { start_vol };
            let depart_vol =
                calc_departure_volume(depart_dir, start_vol, return_vol, depart_queue.min_target_vol, depart_queue.max_target_vol);
            depart_queue.set_volume(start_vol, depart_vol);
            depart_queue.clear();
            return_queue.set_volume(depart_vol, return_vol);
            return_queue.clear();
            return_vol
        }
    }

    fn equalize_volume(&self, tr: &'static Translator, volume: f64) -> R<f64> {
        let mut volume = volume;
        // Properties override default equaliser setting.
        let min_volume = tr.get_property(sym!("midiMinimumVolume"));
        let max_volume = tr.get_property(sym!("midiMaximumVolume"));
        if number::is_number(min_volume) || number::is_number(max_volume) {
            let mut iv = Interval::new(AudioSpanDynamic::MINIMUM_VOLUME, AudioSpanDynamic::MAXIMUM_VOLUME);
            if number::is_number(min_volume) {
                *iv.at_mut(DOWN) = to_real(min_volume, 0.0);
            }
            if number::is_number(max_volume) {
                *iv.at_mut(UP) = to_real(max_volume, 0.0);
            }
            volume = contract(iv.length(), volume, iv.at(DOWN));
        } else {
            // Upstream: "urg, code duplication:: staff_performer".
            let mut s = tr.get_property(sym!("midiInstrument"));
            if !s.is_string() {
                s = tr.get_property(sym!("instrumentName"));
            }
            if !s.is_string() {
                s = Value::str("piano");
            }

            let eq = tr.get_property(sym!("instrumentEqualizer"));
            if eq.is_procedure() {
                s = apply(eq, &[s])?;
            }

            if is_number_pair(s) {
                let iv = Interval::from_value(s);
                volume = contract(iv.length(), volume, iv.at(DOWN));
            }
        }
        Ok(max(min(volume, AudioSpanDynamic::MAXIMUM_VOLUME), AudioSpanDynamic::MINIMUM_VOLUME))
    }

    fn look_up_absolute_volume(&self, tr: &'static Translator, dynamic_string: Value, default_value: f64) -> R<f64> {
        let proc = tr.get_property(sym!("dynamicAbsoluteVolumeFunction"));

        let mut svolume = Value::NIL;
        if proc.is_procedure() {
            svolume = apply(proc, &[dynamic_string])?;
        }

        Ok(if number::is_real(svolume) { to_real(svolume, default_value) } else { default_value })
    }

    fn listen_span(&self, r: &'static Prob, grow_dir: Direction) {
        let d = Direction::from_value(r.get_property(sym!("span-direction")));
        // Upstream asserts that the direction is set.
        if d == CENTER {
            return;
        }
        if assign_event_once(self.span_event(d), r) && d == START {
            self.next_grow_dir.set(grow_dir);
        }
    }

    fn listen_decrescendo(&self, _tr: &'static Translator, r: &'static Prob) -> R<()> {
        self.listen_span(r, SMALLER);
        Ok(())
    }

    fn listen_crescendo(&self, _tr: &'static Translator, r: &'static Prob) -> R<()> {
        self.listen_span(r, BIGGER);
        Ok(())
    }

    fn listen_absolute_dynamic(&self, _tr: &'static Translator, r: &'static Prob) -> R<()> {
        assign_event_once(&self.script_event, r);
        Ok(())
    }
}

impl TranslatorImpl for DynamicPerformer {
    fn class_name(&self) -> &'static str {
        "Dynamic_performer"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn is_layout(&self) -> bool {
        false
    }
    fn is_performer(&self) -> bool {
        true
    }
    fn listener_list(&self) -> Value {
        listeners()
    }

    fn acknowledge_audio_element(&self, _tr: &'static Translator, info: AudioElementInfo) -> R<()> {
        // Keep track of the notes played in this translation time step so
        // that they can be pointed to the current dynamic in
        // stop_translation_timestep.
        if let AudioElementRef::Item(AudioItemRef::Note(n)) = info.elem {
            self.notes.borrow_mut().push(n);
        }
        Ok(())
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        if self.open_span.get().dynamic.is_some() {
            self.close_and_enqueue_span(tr)?;
        }
        self.finish_queued_spans(-1.0);
        Ok(())
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        let mut volume = -1.0;
        let script_event = self.script_event.get();
        let (span_start, span_stop) = (self.span_events[0].get(), self.span_events[1].get());

        if let Some(script) = script_event {
            // Explicit dynamic.
            volume = self.look_up_absolute_volume(tr, script.get_property(sym!("text")), AudioSpanDynamic::DEFAULT_VOLUME)?;
            volume = self.equalize_volume(tr, volume)?;
        } else if self.open_span.get().dynamic.is_none() {
            // First time only.
            volume = self.equalize_volume(tr, AudioSpanDynamic::DEFAULT_VOLUME)?;
        }

        // End the current span at relevant points.
        if self.open_span.get().dynamic.is_some() && (span_start.is_some() || span_stop.is_some() || script_event.is_some()) {
            self.close_and_enqueue_span(tr)?;
            if script_event.is_some() {
                self.state.set(State::Initial);
                volume = self.finish_queued_spans(volume);
            }
        }

        // Start a new span so that some dynamic is always in effect.
        if self.open_span.get().dynamic.is_none() {
            if self.drive_state_machine(self.next_grow_dir.get()) {
                volume = self.finish_queued_spans(volume);
            }

            // If not known by now, use a default volume for robustness.
            if volume < 0.0 {
                volume = self.equalize_volume(tr, AudioSpanDynamic::DEFAULT_VOLUME)?;
            }

            let cause = span_start.or(script_event).or(span_stop);

            let dynamic = AudioSpanDynamic::new(tr.now_mom(), volume);
            self.open_span.set(UnfinishedSpan { dynamic: Some(dynamic), grow_dir: self.next_grow_dir.get() });
            announce_element(tr, AudioElementInfo::new(dynamic, cause));
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        // Link notes to the current dynamic.
        match self.open_span.get().dynamic {
            None => warn::programming_error("no current dynamic", ""),
            Some(dynamic) => {
                for note in self.notes.borrow().iter() {
                    note.dynamic.set(Some(dynamic));
                }
            }
        }
        self.notes.borrow_mut().clear();

        self.script_event.set(None);
        self.span_events[0].set(None);
        self.span_events[1].set(None);
        self.next_grow_dir.set(CENTER);
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(DynamicPerformer, "Dynamic_performer";
        "decrescendo" => listen_decrescendo,
        "crescendo" => listen_crescendo,
        "absolute_dynamic" => listen_absolute_dynamic,
    )
}

pub(crate) fn init() {
    add_translator("Dynamic_performer", listeners(), DynamicPerformer::create);
}
