//! The calls from the grob code into other engine subsystems.
//!
//! Each function stands for exactly one upstream function the grob code
//! calls.  They started as seams raising "not implemented" while the
//! subsystems were being ported; now all of them delegate to the ports.

use lilytub_scheme::{R, Value};

use crate::geometry::{Axis, Interval, Offset};
use crate::output_def::OutputDef;
use crate::prob::Prob;
use crate::stencil::Stencil;

use super::system::ColumnXPositions;
use super::{Grob, Item, PaperColumn, System};

/// `Align_interface::get_pure_child_y_translation`.
pub fn align_interface_get_pure_child_y_translation(
  me: &Grob,
  child: &Grob,
  start: usize,
  end: usize,
) -> R<f64> {
  crate::layout::align_interface::get_pure_child_y_translation(
    me.me(),
    child.me(),
    start,
    end,
  )
}

/// `Align_interface::get_pure_minimum_translations`.
pub fn align_interface_get_pure_minimum_translations(
  me: &Grob,
  elems: &[&'static Grob],
  a: Axis,
  start: usize,
  end: usize,
) -> R<Vec<f64>> {
  crate::layout::align_interface::get_pure_minimum_translations(
    me.me(),
    elems,
    a,
    start,
    end,
  )
}

/// `Axis_group_interface::add_element`.
pub fn axis_group_interface_add_element(me: &Grob, e: &Grob) -> R<()> {
  crate::layout::axis_group_interface::add_element(me.me(), e.me())
}

/// `Axis_group_interface::begin_of_line_pure_height`.
pub fn axis_group_interface_begin_of_line_pure_height(
  me: &Grob,
  start: usize,
) -> R<Interval> {
  crate::layout::axis_group_interface::begin_of_line_pure_height(me.me(), start)
}

/// `Axis_group_interface::rest_of_line_pure_height`.
pub fn axis_group_interface_rest_of_line_pure_height(
  me: &Grob,
  start: usize,
  end: usize,
) -> R<Interval> {
  crate::layout::axis_group_interface::rest_of_line_pure_height(
    me.me(),
    start,
    end,
  )
}

/// `Axis_group_interface::height` (the callback `ly:axis-group-interface::height`).
pub fn axis_group_interface_height(smob: Value) -> R {
  crate::layout::axis_group_interface::height(smob)
}

/// `Break_alignment_interface::find_nonempty_break_align_group`.
pub fn break_alignment_interface_find_nonempty_break_align_group(
  me: Item,
  break_align_sym: Value,
) -> R<Option<&'static Grob>> {
  crate::layout::break_align_interface::find_nonempty_break_align_group(
    me,
    break_align_sym,
  )
}

/// `Hara_kiri_group_spanner::consider_suicide`.
pub fn hara_kiri_group_spanner_consider_suicide(me: &Grob) -> R<()> {
  crate::layout::hara_kiri_group_spanner::consider_suicide(me.me())
}

/// `Page_layout_problem::is_spaceable`.
pub fn page_layout_problem_is_spaceable(g: &Grob) -> R<bool> {
  crate::layout::page_layout_problem::is_spaceable(g.me())
}

/// `Paper_score::typeset_system`: registers a system with the paper score
/// and hands it the score's layout.
pub fn paper_score_typeset_system(pscore: Value, system: System) -> R<()> {
  match crate::paper_score::as_paper_score(pscore) {
    Some(ps) => {
      ps.typeset_system(system);
      Ok(())
    }
    None => crate::scm::type_error("typeset_system", 1, pscore, "Paper_score"),
  }
}

/// `Paper_score::get_break_ranks`: the ranks of the columns at which a
/// line may be broken, in ascending order.
pub fn paper_score_get_break_ranks(pscore: Value) -> R<std::rc::Rc<[usize]>> {
  match crate::paper_score::as_paper_score(pscore) {
    Some(ps) => ps.get_break_ranks(),
    None => crate::scm::type_error("get_break_ranks", 1, pscore, "Paper_score"),
  }
}

/// `Paper_score::get_break_indices`: for each break rank, the index of
/// its column in `get_columns`.
pub fn paper_score_get_break_indices(pscore: Value) -> R<std::rc::Rc<[usize]>> {
  match crate::paper_score::as_paper_score(pscore) {
    Some(ps) => ps.get_break_indices(),
    None => {
      crate::scm::type_error("get_break_indices", 1, pscore, "Paper_score")
    }
  }
}

/// `Paper_score::get_columns`.
pub fn paper_score_get_columns(pscore: Value) -> R<std::rc::Rc<[PaperColumn]>> {
  match crate::paper_score::as_paper_score(pscore) {
    Some(ps) => ps.get_columns(),
    None => crate::scm::type_error("get_columns", 1, pscore, "Paper_score"),
  }
}

/// `make_paper_system`.
pub fn make_paper_system(immutable_init: Value) -> R<&'static Prob> {
  Ok(crate::paper_book::make_paper_system(immutable_init))
}

/// `paper_system_set_stencil`.
pub fn paper_system_set_stencil(prob: &Prob, s: Stencil) -> R<()> {
  crate::paper_book::paper_system_set_stencil(prob, s);
  Ok(())
}

/// `Rod::add_to_cols` for a rod between two items; may enlarge `distance`.
pub fn rod_add_to_cols(
  left: Option<Item>,
  right: Option<Item>,
  distance: &mut f64,
) -> R<()> {
  let mut rod = crate::layout::rod::Rod::new();
  rod.item_drul = crate::geometry::Drul::new(left, right);
  rod.distance = *distance;
  rod.add_to_cols()?;
  *distance = rod.distance;
  Ok(())
}

/// `Spacing_options`, with the constructor upstream's callers use.
pub struct SpacingOptions(pub crate::layout::spacing_options::SpacingOptions);

impl SpacingOptions {
  /// `Spacing_options::init_from_grob` on a default-constructed object.
  pub fn init_from_grob(me: &Grob) -> R<SpacingOptions> {
    let mut options = crate::layout::spacing_options::SpacingOptions::new();
    options.init_from_grob(me)?;
    Ok(SpacingOptions(options))
  }

  /// `Spacing_options::get_duration_space`.
  pub fn get_duration_space(&self, d: crate::rational::Rational) -> R<f64> {
    Ok(self.0.get_duration_space(d))
  }
}

/// `Separation_item::conditional_skyline` merged into the right column's
/// skyline, and the distance between both: the part of
/// `Paper_column::minimum_distance` that works on `Skyline` objects.
pub fn skyline_minimum_distance(
  left: &Grob,
  right: &Grob,
  left_skylines: Value,
  right_skylines: Value,
) -> R<f64> {
  use crate::geometry::{Drul, LEFT, RIGHT};
  use crate::skyline::{Skyline, SkylinePair};
  let mut skys = Drul::new(Skyline::new(RIGHT), Skyline::new(LEFT));
  for (d, sp_scm) in [(LEFT, left_skylines), (RIGHT, right_skylines)] {
    if SkylinePair::is_scm(sp_scm) {
      let sp = SkylinePair::from_value(sp_scm)?;
      skys[d] = sp[-d].clone();
    }
  }

  skys[RIGHT].merge(&crate::layout::separation_item::conditional_skyline(
    right.me(),
    left.me(),
  )?);

  Ok(skys[LEFT].distance(&skys[RIGHT], 0.0))
}

/// `Skyline_pair` from Scheme and `Skyline::to_points`, as
/// `Grob::get_print_stencil` uses them to draw a grob's skylines: the
/// outline points of both skylines along axis `a`, or nothing if the pair
/// is empty.
pub fn skyline_pair_to_points(
  skylines: Value,
  a: Axis,
) -> R<Option<[Vec<Offset>; 2]>> {
  use crate::geometry::{LEFT, RIGHT};
  use crate::skyline::SkylinePair;
  if !SkylinePair::is_scm(skylines) {
    return Ok(None);
  }
  let pair = SkylinePair::from_value(skylines)?;
  if pair.is_empty() {
    return Ok(None);
  }
  // The horizon of the skylines along `a` is the other axis.
  Ok(Some([
    pair[LEFT].to_points(a.other()),
    pair[RIGHT].to_points(a.other()),
  ]))
}

/// `skylines_from_stencil` (lily/stencil-integral.cc): the skylines of the
/// outline of a stencil along axis `a`, after rotating it by `rot`.
pub fn skylines_from_stencil(
  sten: Value,
  rot: Value,
  a: Axis,
) -> R<crate::skyline::SkylinePair> {
  crate::stencil_integral::skylines_from_stencil(sten, rot, a)
}

/// `set_loose_columns`.
pub fn set_loose_columns(which: System, posns: &ColumnXPositions) -> R<()> {
  crate::layout::spacing_spanner::set_loose_columns(which, posns)
}

/// `Staff_symbol_referencer::staff_space`.
pub fn staff_symbol_referencer_staff_space(g: &Grob) -> R<f64> {
  crate::layout::staff_symbol_referencer::staff_space(g.me())
}

/// `Text_interface::is_markup`.
pub fn text_interface_is_markup(x: Value) -> R<bool> {
  crate::font::text_interface::is_markup(x)
}

/// `Text_interface::interpret_markup`.
pub fn text_interface_interpret_markup(
  layout: &'static OutputDef,
  props: Value,
  markup: Value,
) -> R<Stencil> {
  crate::font::text_interface::interpret_markup(layout, props, markup)
}
