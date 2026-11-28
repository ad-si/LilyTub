//! lily/tuplet-description.cc (lily/include/tuplet-description.hh)
//!
//! What the Tuplet_engraver knows about a running tuplet; published in
//! the context property `currentTupletDescription` for the beam
//! engravers, whose beaming patterns follow the tuplet structure.

use std::cell::Cell;

use lilytub_scheme::{Object, R, Value, error, number, sym};

use crate::grob::Spanner;
use crate::moment::Moment;
use crate::prob::Prob;
use crate::rational::Rational;
use crate::smob_predicate;

pub struct TupletDescription {
    pub event: &'static Prob,
    pub bracket: Cell<Option<Spanner>>,
    pub number: Cell<Option<Spanner>>,

    pub full_length: Cell<bool>,
    pub full_length_note: Cell<bool>,

    pub start_moment: Moment,
    pub stop_moment: Moment,

    pub parent: Cell<Option<&'static TupletDescription>>,

    pub numerator: u32,
    pub denominator: u32,

    this: Cell<Value>,
}

/// `from_scm<unsigned>` without a fallback (`scm_to_uint`).
pub(crate) fn scm_to_unsigned(v: Value) -> R<u32> {
    if !number::is_exact_integer(v) {
        return error::scm_error(
            sym!("wrong-type-arg"),
            "",
            "Wrong type (expecting ~A): ~S",
            Value::list(&[Value::str("exact integer"), v]),
            Value::list(&[v]),
        );
    }
    match v.as_fixnum().and_then(|n| u32::try_from(n).ok()) {
        Some(n) => Ok(n),
        None => error::scm_error(
            sym!("out-of-range"),
            "",
            "Value out of range ~S to< ~S: ~S",
            Value::list(&[Value::int(0), Value::int(i64::from(u32::MAX)), v]),
            Value::list(&[v]),
        ),
    }
}

impl TupletDescription {
    /// `Tuplet_description (Stream_event *, const Moment &)`: the tuplet
    /// started by the event at `now`.
    pub fn new(ev: &'static Prob, now: Moment) -> R<&'static TupletDescription> {
        let start_moment = now;
        let length = Moment::from_value(ev.get_property(sym!("length")), Moment::ZERO);
        // In grace time, a length in main time counts as grace time.
        let stop_moment = now
            + if !start_moment.grace_part.is_zero() && length.grace_part.is_zero() {
                Moment::new(Rational::ZERO, length.main_part)
            } else {
                length
            };
        let numerator = scm_to_unsigned(ev.get_property(sym!("numerator")))?;
        let denominator = scm_to_unsigned(ev.get_property(sym!("denominator")))?;

        let value = Value::foreign(TupletDescription {
            event: ev,
            bracket: Cell::new(None),
            number: Cell::new(None),
            full_length: Cell::new(false),
            full_length_note: Cell::new(false),
            start_moment,
            stop_moment,
            parent: Cell::new(None),
            numerator,
            denominator,
            this: Cell::new(Value::FALSE),
        });
        let tuplet = value.downcast::<TupletDescription>().expect("tuplet description");
        tuplet.this.set(value);
        Ok(tuplet)
    }

    /// `unsmob<Tuplet_description>`.
    pub fn unsmob(v: Value) -> Option<&'static TupletDescription> {
        v.downcast::<TupletDescription>()
    }

    pub fn self_scm(&self) -> Value {
        self.this.get()
    }

    /// Where the tuplet starts: in grace time if either end is in grace time.
    pub fn tuplet_start(&self) -> Rational {
        if !self.start_moment.grace_part.is_zero() || !self.stop_moment.grace_part.is_zero() {
            self.start_moment.grace_part
        } else {
            self.start_moment.main_part
        }
    }

    pub fn tuplet_stop(&self) -> Rational {
        if !self.start_moment.grace_part.is_zero() || !self.stop_moment.grace_part.is_zero() {
            self.stop_moment.grace_part
        } else {
            self.stop_moment.main_part
        }
    }

    pub fn tuplet_length(&self) -> Rational {
        self.tuplet_stop() - self.tuplet_start()
    }
}

/// `operator==`: the same time span, parent and ratio.
impl PartialEq for TupletDescription {
    fn eq(&self, other: &TupletDescription) -> bool {
        let same_parent = match (self.parent.get(), other.parent.get()) {
            (None, None) => true,
            (Some(a), Some(b)) => std::ptr::eq(a, b),
            _ => false,
        };
        self.start_moment == other.start_moment
            && self.stop_moment == other.stop_moment
            && same_parent
            && self.numerator == other.numerator
            && self.denominator == other.denominator
    }
}

impl Object for TupletDescription {
    fn type_name(&self) -> &'static str {
        "Tuplet_description"
    }
    fn equal(&self, other: Value) -> bool {
        other.downcast::<TupletDescription>().is_some_and(|t| t == self)
    }
}

pub(crate) fn init() {
    smob_predicate!("ly:tuplet-description?", TupletDescription);
}
