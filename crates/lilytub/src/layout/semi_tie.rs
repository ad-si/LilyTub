//! Ties that are connected to a note head on one side only: laissez
//! vibrer and repeat ties (lily/semi-tie.cc, lily/include/semi-tie.hh).

use lilytub_scheme::{R, Value, prim, sym};

use crate::grob::has_interface;
use crate::layout::prelude::*;
use crate::layout::slur_scoring::null_dereference;
use crate::layout::staff_symbol_referencer;

/// `Semi_tie::get_column_rank`: `static vsize get_column_rank (Item *)`
pub fn get_column_rank(me: Item) -> R<usize> {
  match me.get_column() {
    Some(column) => Ok(column.get_rank()),
    None => {
      null_dereference("Semi_tie::get_column_rank", "the column of a semi-tie")
    }
  }
}

/// `Semi_tie::get_position`: `static int get_position (Item *)`
pub fn get_position(me: Item) -> R<i32> {
  let Some(head) = head(me)? else {
    return null_dereference(
      "Semi_tie::get_position",
      "the note head of a semi-tie",
    );
  };
  Ok(
    staff_symbol_referencer::get_position(head.grob())?.round_ties_even()
      as i32,
  )
}

/// `Semi_tie::less`: orders semi-ties by their staff position.
pub fn less(a: Item, b: Item) -> R<bool> {
  Ok(get_position(a)? < get_position(b)?)
}

/// `Semi_tie::head`: `static Item *head (Item *)`
pub fn head(me: Item) -> R<Option<Item>> {
  Ok(Item::unsmob(me.get_object(sym!("note-head"))?))
}

/// `Semi_tie::calc_control_points`, the Scheme callback `ly:semi-tie::calc-control-points`.
pub fn calc_control_points(smob: Value) -> R {
  let Some(me) = Item::unsmob(smob) else {
    return type_error("calc_control_points", 1, smob, "Item");
  };

  me.get_property(sym!("direction"))?;

  let yparent = me.get_y_parent();
  if has_interface(yparent, sym!("semi-tie-column-interface")) {
    // trigger positioning.
    yparent
      .expect("a grob with an interface")
      .get_property(sym!("positioning-done"))?;

    return Ok(me.get_property_data(sym!("control-points")));
  }

  warn::programming_error(
    "lv tie without Semi_tie_column.  Killing lv tie.",
    "",
  );
  me.suicide();
  Ok(Value::NIL)
}

pub(crate) fn init() {
  prim!("ly:semi-tie::calc-control-points", 1, 0, false, |a| {
    calc_control_points(a[0])
  });
}
