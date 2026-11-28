//! Turning the values of the MIDI context properties (`midiBalance`,
//! `midiPanPosition`, ...) into control changes
//! (lily/midi-cc-announcer.cc).

use lilypot_scheme::{Value, number};

use crate::input::Input;
use crate::scm::to_real;

use super::audio::{AudioControlChange, located_warning};

/// A context property that sets a MIDI control.
struct ControlSpec {
    /// The name of the LilyPond context property used to change the value
    /// of the MIDI control.
    context_property_name: &'static str,
    /// The bounds of the numeric range of the context property.
    range_min: f64,
    range_max: f64,
    /// The MIDI control number for setting the most significant 7 bits of
    /// the control value.
    msb_control_number: i32,
    /// The MIDI control number for setting the least significant 7 bits of
    /// the control value, if the control supports 14-bit ("fine")
    /// resolution.  Negative if the control supports only 7-bit ("coarse")
    /// resolution.
    lsb_control_number: i32,
}

const fn spec(
    context_property_name: &'static str,
    range_min: f64,
    range_max: f64,
    msb_control_number: i32,
    lsb_control_number: i32,
) -> ControlSpec {
    ControlSpec { context_property_name, range_min, range_max, msb_control_number, lsb_control_number }
}

const CONTROLS: [ControlSpec; 5] = [
    spec("midiBalance", -1.0, 1.0, 8, 40),
    spec("midiPanPosition", -1.0, 1.0, 10, 42),
    spec("midiExpression", 0.0, 1.0, 11, 43),
    spec("midiReverbLevel", 0.0, 1.0, 91, -1),
    spec("midiChorusLevel", 0.0, 1.0, 93, -1),
];

/// Rounds to the nearest integer; halfway cases go up, also negative ones.
fn round_halfway_up(x: f64) -> f64 {
    (x - 0.5).floor() + 1.0
}

/// Base for announcing MIDI control changes.  An implementation says where
/// the property values come from and what happens with the control changes.
pub trait MidiControlChangeAnnouncer {
    /// A location for warnings about out-of-range values (upstream passes
    /// it to the constructor).
    fn origin(&self) -> Option<Input> {
        None
    }

    /// The value of a context property; anything but a number if there is
    /// nothing to announce for it.
    fn get_property_value(&self, property_name: &str) -> Value;

    fn do_announce(&self, item: &'static AudioControlChange);

    /// Announces MIDI CC changes by creating new `AudioControlChange` events
    /// from them, and calling `do_announce` on each event.  Control change
    /// events will be created from every supported MIDI context property
    /// for which `get_property_value` returns a value that is compatible
    /// with the expected type of the context property's value.
    fn announce_control_changes(&self) {
        for spec in &CONTROLS {
            let value = self.get_property_value(spec.context_property_name);
            if !number::is_number(value) {
                continue;
            }
            let mut val = to_real(value, 0.0);
            if val >= spec.range_min && val <= spec.range_max {
                // Normalize the value to the 0.0 to 1.0 range.
                val = (val - spec.range_min) / (spec.range_max - spec.range_min);
                // Transform the normalized context property value into a
                // 14-bit or a 7-bit (non-negative) integer depending on the
                // MIDI control's resolution.  For directional value changes,
                // #CENTER will correspond to 0.5 exactly, and
                // round_halfway_up rounds upwards in case of doubt.  That
                // means that center position will round to 0x40 or 0x2000
                // by a hair's breadth.
                const FULL_FINE_SCALE: f64 = 0x3fff as f64;
                const FULL_COARSE_SCALE: f64 = 0x7f as f64;
                let fine_resolution = spec.lsb_control_number >= 0;
                let v = round_halfway_up(val * if fine_resolution { FULL_FINE_SCALE } else { FULL_COARSE_SCALE }) as i32;
                // Announce a control change for the most significant 7 bits
                // of the control value (and, if the control supports fine
                // resolution, for the least significant 7 bits as well).
                self.do_announce(AudioControlChange::new(spec.msb_control_number, if fine_resolution { v >> 7 } else { v }));
                if fine_resolution {
                    self.do_announce(AudioControlChange::new(spec.lsb_control_number, v & 0x7f));
                }
            } else {
                self.warn(&format!("ignoring out-of-range value change for MIDI property `{}'", spec.context_property_name));
            }
        }
    }

    fn warn(&self, message: &str) {
        located_warning(self.origin(), message);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    struct Announcer {
        property: &'static str,
        value: Value,
        announced: RefCell<Vec<(i32, i32)>>,
    }

    impl MidiControlChangeAnnouncer for Announcer {
        fn get_property_value(&self, property_name: &str) -> Value {
            if property_name == self.property { self.value } else { Value::NIL }
        }

        fn do_announce(&self, item: &'static AudioControlChange) {
            self.announced.borrow_mut().push((item.control, item.value));
        }
    }

    fn announce(property: &'static str, value: Value) -> Vec<(i32, i32)> {
        let announcer = Announcer { property, value, announced: RefCell::new(Vec::new()) };
        announcer.announce_control_changes();
        announcer.announced.into_inner()
    }

    #[test]
    fn rounding() {
        assert_eq!(round_halfway_up(-7.5), -7.0);
        assert_eq!(round_halfway_up(7.5), 8.0);
        assert_eq!(round_halfway_up(7.4), 7.0);
    }

    #[test]
    fn control_changes() {
        lilypot_scheme::run(|| {
            // The centre is 0x2000 by a hair's breadth.
            assert_eq!(announce("midiBalance", Value::int(0)), [(8, 0x40), (40, 0)]);
            assert_eq!(announce("midiPanPosition", Value::real(-1.0)), [(10, 0), (42, 0)]);
            assert_eq!(announce("midiPanPosition", Value::real(1.0)), [(10, 0x7f), (42, 0x7f)]);
            assert_eq!(announce("midiPanPosition", Value::real(-0.5)), [(10, 0x20), (42, 0)]);
            assert_eq!(announce("midiExpression", Value::real(0.5)), [(11, 0x40), (43, 0)]);
            assert_eq!(announce("midiReverbLevel", Value::real(0.3)), [(91, 38)]);
            assert_eq!(announce("midiChorusLevel", Value::int(1)), [(93, 0x7f)]);
            // Out of range and not a number.
            crate::warn::expect_warning("ignoring out-of-range value change for MIDI property `midiChorusLevel'");
            assert_eq!(announce("midiChorusLevel", Value::real(1.5)), []);
            assert_eq!(announce("midiChorusLevel", Value::TRUE), []);
            assert_eq!(announce("midiVolume", Value::real(0.5)), []);
        });
    }
}
