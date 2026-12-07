//! Positioning a grob on itself and on its parent
//! (lily/self-alignment-interface.cc, lily/include/self-alignment-interface.hh).
//!
//! The header's inline overloads `x_aligned_on_self (Grob *)`,
//! `y_aligned_on_self (Grob *)` and `pure_y_aligned_on_self (Grob *, vsize,
//! vsize)` are `aligned_on_self (me, axis, pure, start, end)` here.

use lilytub_scheme::{R, Value, prim, sym};

use crate::geometry::is_number_pair;
use crate::grob::{
  add_offset_callback, core_proc, has_interface, robust_relative_extent,
};
use crate::layout::axis_group_interface::{
  INT_MAX, null_dereference, vsize_or,
};
use crate::layout::prelude::*;

/// `Self_alignment_interface::y_aligned_on_self`, the Scheme callback `ly:self-alignment-interface::y-aligned-on-self`.
pub fn y_aligned_on_self(element: Value) -> R {
  let me = assert_smob::<Grob>("y_aligned_on_self", 1, element, "Grob")?;
  Ok(Value::real(aligned_on_self(me, Axis::Y, false, 0, 0)?))
}

/// `Self_alignment_interface::x_aligned_on_self`, the Scheme callback `ly:self-alignment-interface::x-aligned-on-self`.
pub fn x_aligned_on_self(element: Value) -> R {
  let me = assert_smob::<Grob>("x_aligned_on_self", 1, element, "Grob")?;
  Ok(Value::real(aligned_on_self(me, Axis::X, false, 0, 0)?))
}

/// `Self_alignment_interface::pure_y_aligned_on_self`, the Scheme callback `ly:self-alignment-interface::pure-y-aligned-on-self`.
pub fn pure_y_aligned_on_self(smob: Value, start: Value, end: Value) -> R {
  let me = assert_smob::<Grob>("pure_y_aligned_on_self", 1, smob, "Grob")?;
  Ok(Value::real(aligned_on_self(
    me,
    Axis::Y,
    true,
    vsize_or(start, 0),
    vsize_or(end, INT_MAX),
  )?))
}

fn self_alignment(me: &'static Grob, a: Axis) -> R {
  if a == Axis::X {
    me.get_property(sym!("self-alignment-X"))
  } else {
    me.get_property(sym!("self-alignment-Y"))
  }
}

/// `Self_alignment_interface::aligned_on_self`: the offset that puts the
/// point `self-alignment-X/Y` of the grob's extent on its reference point.
pub fn aligned_on_self(
  me: &'static Grob,
  a: Axis,
  pure: bool,
  start: usize,
  end: usize,
) -> R<f64> {
  let align = self_alignment(me, a)?;
  if number::is_number(align) {
    let ext = me.maybe_pure_extent(Some(me), a, pure, start, end)?;
    // An empty extent is no error: such grobs are simply not aligned.
    if !ext.is_empty() {
      return Ok(-ext.linear_combination(to_real(align, 0.0)));
    }
  }
  Ok(0.0)
}

/// `Self_alignment_interface::centered_on_self`
pub fn centered_on_self(me: &'static Grob, a: Axis) -> R<f64> {
  Ok(robust_relative_extent(me, Some(me), a)?.center())
}

/// The parent on axis `a`, which upstream takes for granted.
fn parent_or_error(
  me: &'static Grob,
  a: Axis,
  function: &str,
) -> R<&'static Grob> {
  match me.get_parent(a) {
    Some(p) => Ok(p),
    None => null_dereference(
      function,
      "the parent of a grob that is aligned on its parent",
    ),
  }
}

/// `Self_alignment_interface::centered_on_x_parent`, the Scheme callback `ly:self-alignment-interface::centered-on-x-parent`.
pub fn centered_on_x_parent(smob: Value) -> R {
  let me = assert_smob::<Grob>("centered_on_x_parent", 1, smob, "Grob")?;
  let parent = parent_or_error(
    me,
    Axis::X,
    "Self_alignment_interface::centered_on_x_parent",
  )?;
  Ok(Value::real(centered_on_self(parent, Axis::X)?))
}

/// `Self_alignment_interface::centered_on_y_parent`, the Scheme callback `ly:self-alignment-interface::centered-on-y-parent`.
pub fn centered_on_y_parent(smob: Value) -> R {
  let me = assert_smob::<Grob>("centered_on_y_parent", 1, smob, "Grob")?;
  let parent = parent_or_error(
    me,
    Axis::Y,
    "Self_alignment_interface::centered_on_y_parent",
  )?;
  Ok(Value::real(centered_on_self(parent, Axis::Y)?))
}

/// `Self_alignment_interface::aligned_on_x_parent`, the Scheme callback `ly:self-alignment-interface::aligned-on-x-parent`.
pub fn aligned_on_x_parent(smob: Value) -> R {
  let me = assert_smob::<Grob>("aligned_on_x_parent", 1, smob, "Grob")?;
  Ok(Value::real(aligned_on_parent(me, Axis::X)?))
}

/// `Self_alignment_interface::aligned_on_y_parent`, the Scheme callback `ly:self-alignment-interface::aligned-on-y-parent`.
pub fn aligned_on_y_parent(smob: Value) -> R {
  let me = assert_smob::<Grob>("aligned_on_y_parent", 1, smob, "Grob")?;
  Ok(Value::real(aligned_on_parent(me, Axis::Y)?))
}

/// `Self_alignment_interface::aligned_on_parent`: the offset that puts
/// the point `self-alignment-X/Y` of the grob's extent on the point
/// `parent-alignment-X/Y` of its parent's extent.
pub fn aligned_on_parent(me: &'static Grob, a: Axis) -> R<f64> {
  let him = me.get_parent(a);
  let mut he;
  if has_interface(him, sym!("paper-column-interface"))
    && let Some(him) = him
  {
    // PaperColumn extents are not reliable (they depend on size and
    // alignment of the column's children), so the combined note heads
    // are aligned on instead.  Without note heads, as happens for
    // lyrics without `associatedVoice`, a placeholder extent is used
    // (regtest `paper-column-grob-alignment.ly`).
    he =
      PaperColumn::get_interface_extent(him, sym!("note-column-interface"), a)?;
    if he.is_empty() && a == Axis::X {
      let ext = him.get_property(sym!("X-alignment-extent"))?;
      if is_number_pair(ext) {
        he = Interval::from_value(ext);
      }
    }
  } else if me.get_property_bool(sym!("X-align-on-main-noteheads"))?
    && has_interface(him, sym!("note-column-interface"))
  {
    let him =
      parent_or_error(me, a, "Self_alignment_interface::aligned_on_parent")?;
    he = Interval::from_value(him.get_property(sym!("main-extent"))?);
  } else {
    let him =
      parent_or_error(me, a, "Self_alignment_interface::aligned_on_parent")?;
    he = him.extent(Some(him), a)?;
  }

  let self_align = self_alignment(me, a)?;

  let mut par_align = if a == Axis::X {
    me.get_property(sym!("parent-alignment-X"))?
  } else {
    me.get_property(sym!("parent-alignment-Y"))?
  };

  if par_align.is_nil() {
    par_align = self_align;
  }

  let mut x = 0.0;
  let ext = me.extent(Some(me), a)?;

  // An empty extent is no error: such grobs are simply not aligned.
  if number::is_number(self_align) && !ext.is_empty() {
    x -= ext.linear_combination(to_real(self_align, 0.0));
  }

  if number::is_number(par_align) && !he.is_empty() {
    x += he.linear_combination(to_real(par_align, 0.0));
  }

  Ok(x)
}

/// `Self_alignment_interface::set_aligned_on_parent`
pub fn set_aligned_on_parent(me: &'static Grob, a: Axis) -> R<()> {
  let proc = if a == Axis::X {
    core_proc!("ly:self-alignment-interface::aligned-on-x-parent")
  } else {
    core_proc!("ly:self-alignment-interface::aligned-on-y-parent")
  };
  add_offset_callback(me, proc, a)
}

pub(crate) fn init() {
  prim!(
    "ly:self-alignment-interface::x-aligned-on-self",
    1,
    0,
    false,
    |a| x_aligned_on_self(a[0])
  );
  prim!(
    "ly:self-alignment-interface::y-aligned-on-self",
    1,
    0,
    false,
    |a| y_aligned_on_self(a[0])
  );
  prim!(
    "ly:self-alignment-interface::pure-y-aligned-on-self",
    3,
    0,
    false,
    |a| pure_y_aligned_on_self(a[0], a[1], a[2])
  );
  prim!(
    "ly:self-alignment-interface::centered-on-x-parent",
    1,
    0,
    false,
    |a| centered_on_x_parent(a[0])
  );
  prim!(
    "ly:self-alignment-interface::centered-on-y-parent",
    1,
    0,
    false,
    |a| centered_on_y_parent(a[0])
  );
  prim!(
    "ly:self-alignment-interface::aligned-on-x-parent",
    1,
    0,
    false,
    |a| aligned_on_x_parent(a[0])
  );
  prim!(
    "ly:self-alignment-interface::aligned-on-y-parent",
    1,
    0,
    false,
    |a| aligned_on_y_parent(a[0])
  );
}
