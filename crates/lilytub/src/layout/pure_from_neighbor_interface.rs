//! Pure heights taken from the heights of neighbours
//! (lily/pure-from-neighbor-interface.cc, lily/include/pure-from-neighbor-interface.hh).

use lilytub_scheme::{R, Value, prim, sym};

use crate::grob::extract_grob_set;
use crate::layout::axis_group_interface;
use crate::layout::prelude::*;

/// `Pure_from_neighbor_interface::calc_pure_relevant_grobs`, the Scheme callback `ly:pure-from-neighbor-interface::calc-pure-relevant-grobs`.
pub fn calc_pure_relevant_grobs(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_pure_relevant_grobs", 1, smob, "Grob")?;
    // A broken piece takes the neighbours of its original, if that lives.
    let source = match me.original() {
        Some(original) if original.is_live() => original,
        _ => me,
    };
    let elts = extract_grob_set(Some(source), sym!("neighbors"))?;

    if let Some(a) = GrobArray::unsmob(me.get_object(sym!("neighbors"))?) {
        a.set_array(&elts);
    }

    axis_group_interface::internal_calc_pure_relevant_grobs(me, "neighbors")
}

pub(crate) fn init() {
    prim!("ly:pure-from-neighbor-interface::calc-pure-relevant-grobs", 1, 0, false, |a| calc_pure_relevant_grobs(a[0]));
}
