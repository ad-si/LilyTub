//! Combining callbacks of a property (lily/grob-closure.cc).

use lilytub_scheme::{R, Value, apply, sym};

use crate::geometry::Axis;
use crate::lily;

use super::{Grob, core_proc};

pub fn axis_offset_symbol(a: Axis) -> Value {
  if a == Axis::X {
    sym!("X-offset")
  } else {
    sym!("Y-offset")
  }
}

/// `ly:grob::x-parent-positioning` or `ly:grob::y-parent-positioning`.
pub fn axis_parent_positioning(a: Axis) -> Value {
  if a == Axis::X {
    core_proc!("ly:grob::x-parent-positioning")
  } else {
    core_proc!("ly:grob::y-parent-positioning")
  }
}

/// Replaces the offset callback `(orig-proc grob)` by
/// `(+ (proc grob) (orig-proc grob))`.
pub fn add_offset_callback(g: &Grob, proc: Value, a: Axis) -> R<()> {
  let sym = axis_offset_symbol(a);
  let data = g.get_property_data(sym);
  g.set_property(sym, apply(lily!("grob::offset-function"), &[proc, data])?)
}

/// Replaces the callback `(orig-proc grob)` of property `sym` by
/// `(proc grob (orig-proc grob))`.
pub fn chain_callback(g: &Grob, proc: Value, sym: Value) -> R<()> {
  let data = g.get_property_data(sym);
  g.set_property(sym, apply(lily!("grob::compose-function"), &[proc, data])?)
}

pub fn chain_offset_callback(g: &Grob, proc: Value, a: Axis) -> R<()> {
  chain_callback(g, proc, axis_offset_symbol(a))
}
