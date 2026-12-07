//! The semi-ties of a chord (lily/semi-tie-column.cc,
//! lily/include/semi-tie-column.hh).

use lilytub_scheme::{R, Value, prim, sym};

use crate::cxx_sort;
use crate::grob::{extract_grob_set, extract_item_set};
use crate::layout::directional_element_interface::set_grob_direction;
use crate::layout::prelude::*;
use crate::layout::tie_formatting_problem::TieFormattingProblem;
use crate::layout::{semi_tie, tie};

/// `Semi_tie_column::calc_positioning_done`, the Scheme callback `ly:semi-tie-column::calc-positioning-done`.
///
/// Cut & paste from tie-column.cc
pub fn calc_positioning_done(smob: Value) -> R {
  let me = assert_smob::<Grob>("calc_positioning_done", 1, smob, "Grob")?;

  me.set_property(sym!("positioning-done"), Value::TRUE)?;

  let mut lv_ties = extract_item_set(me, sym!("ties"))?;
  cxx_sort::sort_by(&mut lv_ties, |a, b| semi_tie::less(*a, *b))?;

  let mut problem = TieFormattingProblem::new();

  problem.from_semi_ties(
    &lv_ties,
    Direction::from_value(me.get_property(sym!("head-direction"))?),
  )?;

  let manual_configs = me.get_property(sym!("tie-configuration"))?;
  problem.set_manual_tie_configuration(manual_configs)?;

  let base = problem.generate_optimal_configuration()?;
  for (i, lv_tie) in lv_ties.iter().enumerate() {
    let cp = tie::get_control_points(
      lv_tie.grob(),
      problem.common_x_refpoint(),
      &base[i],
      &problem.details,
    )?;

    lv_tie.set_property(sym!("control-points"), cp)?;
    set_grob_direction(lv_tie.grob(), base[i].dir)?;

    problem.set_debug_scoring(&base)?;
  }

  Ok(Value::TRUE)
}

/// `Semi_tie_column::calc_head_direction`, the Scheme callback `ly:semi-tie-column::calc-head-direction`.
pub fn calc_head_direction(smob: Value) -> R {
  let me = assert_smob::<Grob>("calc_head_direction", 1, smob, "Grob")?;

  let ties = extract_grob_set(Some(me), sym!("ties"))?;
  let mut d = LEFT;
  for (i, tie) in ties.iter().enumerate() {
    let this_d =
      Direction::from_value(tie.get_property(sym!("head-direction"))?);
    if i > 0 && d != this_d {
      warn::programming_error(
        "all semi-ties in a semi-tie-column should have the same head-direction",
        "",
      );
      return Ok(d.to_value());
    }
    d = this_d;
  }
  Ok(d.to_value())
}

pub(crate) fn init() {
  prim!(
    "ly:semi-tie-column::calc-positioning-done",
    1,
    0,
    false,
    |a| calc_positioning_done(a[0])
  );
  prim!(
    "ly:semi-tie-column::calc-head-direction",
    1,
    0,
    false,
    |a| calc_head_direction(a[0])
  );
}
