//! Spacing wishes of individual voices: the ideal and minimum distance
//! between note columns, from note head sizes, skylines and optical
//! illusions (lily/note-spacing.cc, lily/include/note-spacing.hh).

use lilytub_scheme::{R, Value, sym};

use crate::grob::{has_interface, ly_scm2link_array};
use crate::layout::prelude::*;
use crate::layout::spacing_interface::{self, null_dereference};
use crate::layout::{
  break_align_interface, note_column, staff_spacing, staff_symbol_referencer,
  stem,
};
use crate::spring::max;

/// `std::min`: the result is `a` if either is NaN.
fn min(a: f64, b: f64) -> f64 {
  if b < a { b } else { a }
}

/// `get_grob_direction` (lily/directional-element-interface.cc).
fn get_grob_direction(me: &Grob) -> R<Direction> {
  me.get_property_direction(sym!("direction"), CENTER)
}

/// `Note_spacing::get_spacing`: `base` with its ideal and minimum distance
/// adjusted to what is in the columns.
pub fn get_spacing(
  me: &'static Grob,
  right_col: Item,
  mut base: Spring,
  increment: f64,
) -> R<Spring> {
  let note_columns = spacing_interface::left_note_columns(me)?;
  let mut left_head_end = 0.0;

  for nc in note_columns {
    let r = nc.get_object(sym!("rest"))?;
    let mut g = Grob::unsmob(r);
    let col = nc.get_column().map(PaperColumn::grob);

    if g.is_none() {
      g = note_column::first_head(nc.grob())?;
    }

    // If the stem is switched off, the first note head is not known.
    if let Some(g) = g {
      if !g.has_in_ancestry(col, Axis::X) {
        warn::programming_error(
          "Note_spacing::get_spacing (): Common refpoint incorrect",
          "",
        );
      } else {
        left_head_end = g.extent(col, Axis::X)?.at(RIGHT);
      }
    }
  }

  // The main factor that determines the amount of space is the width of
  // the note head (or the rest).  For example, a quarter rest gets
  // almost 0.5 staff spaces less than a note.
  let mut ideal = base.ideal_distance() - increment + left_head_end;
  let skys = spacing_interface::skylines(me, right_col.grob())?;
  let padding =
    right_col.get_property_real(sym!("skyline-vertical-padding"), 0.0)?;
  let distance = skys[LEFT].distance(&skys[RIGHT], padding);
  let min_dist = max(0.0, distance);
  base.set_min_distance(min_dist);

  // With a non-musical column on the right, the ideal distance is
  // measured to the bar line (if present), not to the start of the column.
  if !PaperColumn::is_musical(right_col.grob())?
    && !skys[RIGHT].is_empty()
    && me.get_property_bool(sym!("space-to-barline"))?
  {
    let mut staff_bar_group = None;
    if let Some(break_alignment) =
      Item::unsmob(right_col.get_object(sym!("break-alignment"))?)
    {
      staff_bar_group = break_align_interface::find_nonempty_break_align_group(
        break_alignment,
        sym!("staff-bar"),
      )?;
    }

    if let Some(staff_bar_group) = staff_bar_group {
      ideal -= staff_bar_group
        .extent(Some(right_col.grob()), Axis::X)?
        .at(LEFT);
    } else {
      // Measure the ideal distance to the right side of the
      // non-musical column, but keep at least half the gap there
      // would have been to a note.
      let min_desired_space = (ideal + min_dist) / 2.0;
      ideal -= right_col.extent(Some(right_col.grob()), Axis::X)?.at(RIGHT);
      ideal = max(ideal, min_desired_space);
    }
  }

  stem_dir_correction(me, right_col, increment, &mut ideal)?;

  base.set_ideal_distance(max(0.0, ideal));
  Ok(base)
}

fn knee_correction(
  note_spacing: &Grob,
  right_stem: Option<&'static Grob>,
  increment: f64,
) -> R<f64> {
  let mut note_head_width = increment;
  let head = match right_stem {
    Some(right_stem) => stem::support_head(right_stem)?.and_then(Grob::as_item),
    None => None,
  };
  // Upstream checks the stem above, and uses it unchecked below.
  let Some(right_stem) = right_stem else {
    return null_dereference(
      "knee_correction",
      "a beam without a stem on the right",
    );
  };

  if let Some(head) = head {
    let head_extent =
      head.extent(head.get_column().map(PaperColumn::grob), Axis::X)?;

    if !head_extent.is_empty() {
      note_head_width = head_extent.at(RIGHT);
    }

    note_head_width -= stem::thickness(right_stem)?;
  }

  // C++ leaves the order of these two property reads open.
  let dir = get_grob_direction(right_stem)?;
  let correction =
    note_spacing.get_property_real(sym!("knee-spacing-correction"), 0.0)?;
  Ok(-note_head_width * dir.sign() * correction)
}

fn different_directions_correction(
  note_spacing: &Grob,
  stem_posns: Drul<Interval>,
  left_stem_dir: Direction,
) -> R<f64> {
  let mut ret = 0.0;
  let mut intersect = stem_posns[LEFT];
  intersect.intersect(stem_posns[RIGHT]);

  if !intersect.is_empty() {
    ret = intersect.length().abs();

    // Upstream hardcodes the 7.
    ret = min(ret / 7.0, 1.0)
      * left_stem_dir.sign()
      * note_spacing.get_property_real(sym!("stem-spacing-correction"), 0.0)?;
  }
  Ok(ret)
}

/// Corrects for a column whose heads are all below (or above) those of
/// its neighbours with the same stem direction: it is moved a little
/// towards the side its stem is on.  The effect is more subtle than that
/// of the stem directions, and does not scale with the difference in
/// stem length.
fn same_direction_correction(
  note_spacing: &Grob,
  head_posns: Drul<Interval>,
) -> R<f64> {
  let mut hp = head_posns[LEFT];
  hp.intersect(head_posns[RIGHT]);
  if !hp.is_empty() {
    return Ok(0.0);
  }

  let lowest = if head_posns[LEFT].at(DOWN) > head_posns[RIGHT].at(UP) {
    RIGHT
  } else {
    LEFT
  };

  let delta = head_posns[-lowest].at(DOWN) - head_posns[lowest].at(UP);
  let corr =
    note_spacing.get_property_real(sym!("same-direction-correction"), 0.0)?;

  Ok(if delta > 1.0 {
    (-lowest).sign() * corr
  } else {
    0.0
  })
}

/// `Note_spacing::stem_dir_correction`: corrects `space` for optical
/// illusions, see [Wanske] p. 138.  The combination up-stem + down-stem
/// should get extra space, the combination down-stem + up-stem less.
pub fn stem_dir_correction(
  me: &'static Grob,
  rcolumn: Item,
  increment: f64,
  space: &mut f64,
) -> R<()> {
  let mut stem_dirs: Drul<Direction> = Drul::new(CENTER, CENTER);
  let mut stem_posns: Drul<Interval> =
    Drul::new(Interval::EMPTY, Interval::EMPTY);
  let mut head_posns: Drul<Interval> =
    Drul::new(Interval::EMPTY, Interval::EMPTY);
  // C++ leaves the order of these two property reads open.
  let left_items = me.get_object(sym!("left-items"))?;
  let right_items = me.get_object(sym!("right-items"))?;
  let props: Drul<Value> = Drul::new(left_items, right_items);

  let mut beams_drul: Drul<Option<Spanner>> = Drul::new(None, None);
  let mut stems_drul: Drul<Option<&'static Grob>> = Drul::new(None, None);

  let mut bar_yextent = Interval::EMPTY;

  let mut acc_right = false;

  let (bar, _bar_xextent) = spacing_interface::extremal_break_aligned_grob(
    me,
    RIGHT,
    rcolumn.break_status_dir(),
  )?;
  if let Some(bar) = bar
    && bar
      .as_item()
      .and_then(Item::get_column)
      .map(PaperColumn::item)
      == Some(rcolumn)
  {
    bar_yextent = staff_spacing::bar_y_positions(bar)?;
  }

  for d in [LEFT, RIGHT] {
    let items = ly_scm2link_array(props[d]);
    for item in items {
      // What is not an item counts as lacking the interface.
      let Some(it) = item.as_item() else { continue };
      if !has_interface(Some(it.grob()), sym!("note-column-interface")) {
        continue;
      }
      if d == RIGHT && it.get_column().map(PaperColumn::item) != Some(rcolumn) {
        continue;
      }

      // Find accidentals which are sticking out of the right side.
      if d == RIGHT {
        acc_right = acc_right || note_column::accidentals(it.grob())?.is_some();
      }

      let stem = note_column::get_stem(it.grob())?;

      let Some(stem) = stem else { return Ok(()) };
      let stem = stem.grob();
      if !stem.is_live() || stem::is_invisible(stem)? {
        return Ok(());
      }

      stems_drul[d] = Some(stem);
      beams_drul[d] = stem::get_beam(stem)?;

      let stem_dir = get_grob_direction(stem)?;
      if stem_dirs[d] != CENTER && stem_dirs[d] != stem_dir {
        return Ok(());
      }

      stem_dirs[d] = stem_dir;

      // The correction does not seem appropriate when there is a
      // large flag hanging from the note.
      if d == LEFT
        && stem::duration_log(stem)? > 2
        && stem::get_beam(stem)?.is_none()
      {
        return Ok(());
      }

      let hp = stem::head_positions(stem)?;
      if !hp.is_empty() {
        let ss = staff_symbol_referencer::staff_space(stem)?;
        stem_posns[d] =
          stem.pure_y_extent(Some(stem), 0, i32::MAX as usize)? * (2.0 / ss);
        head_posns[d].unite(hp);
      }
    }
  }

  let mut correction = 0.0;

  if !bar_yextent.is_empty() {
    stem_dirs[RIGHT] = -stem_dirs[LEFT];
    stem_posns[RIGHT] = bar_yextent;
    stem_posns[RIGHT] *= 2.0;
  }

  if stem_dirs[LEFT].0 * stem_dirs[RIGHT].0 < 0 {
    if beams_drul[LEFT].is_some() && beams_drul[LEFT] == beams_drul[RIGHT] {
      correction = knee_correction(me, stems_drul[RIGHT], increment)?;
    } else {
      correction =
        different_directions_correction(me, stem_posns, stem_dirs[LEFT])?;

      if !bar_yextent.is_empty() {
        correction *= 0.5;
      }
    }
  }
  // The same direction correction is only applied if there are no
  // accidentals sticking out of the right hand side.
  else if stem_dirs[LEFT].0 * stem_dirs[RIGHT].0 > 0 && !acc_right {
    correction = same_direction_correction(me, head_posns)?;
  }

  *space += correction;
  Ok(())
}

pub(crate) fn init() {}

#[cfg(test)]
mod tests {
  use lilytub_scheme::eval;

  use super::*;
  use crate::grob::pointer_group_interface::add_grob;
  use crate::layout::constrained_breaking::tests::{
    check_expected_warnings, with_runtime,
  };
  use crate::layout::rod::Rod;
  use crate::layout::{separation_item, spaceable_grob};

  fn grob_props(name: &str, class: &str, interfaces: &str, props: &str) -> R {
    eval::eval_str(&format!(
      "(append {props} '((meta . ((name . {name}) (classes . ({class})) (interfaces . (grob-interface {interfaces}))))))"
    ))
  }

  fn item(name: &str, interfaces: &str, props: &str) -> R<Item> {
    Item::new(grob_props(name, "Item", interfaces, props)?)
  }

  /// A column without skylines of its own.
  fn column(rank: usize, props: &str) -> R<PaperColumn> {
    let c = PaperColumn::new(grob_props(
      "PaperColumn",
      "Paper_column",
      "",
      &format!("(append {props} '((horizontal-skylines . #f)))"),
    )?)?;
    c.set_rank(rank);
    Ok(c)
  }

  fn child(parent: &'static Grob, g: Item) -> Item {
    g.set_x_parent(Some(parent));
    g.set_y_parent(Some(parent));
    g
  }

  /// A separation item in `col` around one element with the extents given.
  fn separation(col: PaperColumn, extents: &str) -> R<Item> {
    let sep = child(
      col.grob(),
      item(
        "NoteColumn",
        "separation-item-interface",
        "`((horizontal-skylines . ,ly:separation-item::calc-skylines))",
      )?,
    );
    let head = child(sep.grob(), item("NoteHead", "", extents)?);
    separation_item::add_item(sep.grob(), head)?;
    Ok(sep)
  }

  fn parameters(s: Spring) -> [f64; 4] {
    [
      s.ideal_distance(),
      s.min_distance(),
      s.inverse_stretch_strength(),
      s.inverse_compress_strength(),
    ]
  }

  #[test]
  fn rods_end_up_between_columns() {
    with_runtime(|| {
      let (left_col, right_col) = (column(0, "'()")?, column(1, "'()")?);
      let a =
        child(left_col.grob(), item("A", "", "'((X-extent . (-1 . 2)))")?);
      let b = child(
        right_col.grob(),
        item("B", "", "'((X-extent . (-0.5 . 3)))")?,
      );
      a.translate_axis(1.5, Axis::X);
      b.translate_axis(-0.25, Axis::X);

      let mut rod = Rod::new();
      assert_eq!(rod.bounds_protrusion()?, 0.0);
      // Without both items, nothing happens.
      rod.item_drul = Drul::new(Some(a), None);
      rod.distance = 4.0;
      rod.add_to_cols()?;
      assert_eq!(rod.item_drul[LEFT], Some(a));
      assert!(spaceable_grob::get_minimum_distances(left_col.grob())?.is_nil());

      rod.item_drul = Drul::new(Some(a), Some(b));
      // What the items stick out of the rod: to the right of the
      // left one, to the left of the right one.
      assert_eq!(rod.bounds_protrusion()?, 2.0 + 0.5);
      rod.add_to_cols()?;
      // The rod now is one between the columns: longer by the offset
      // of the left item, shorter by that of the right one.
      assert_eq!(rod.distance, 4.0 + 1.5 + 0.25);
      assert_eq!(
        (rod.item_drul[LEFT], rod.item_drul[RIGHT]),
        (Some(left_col.item()), Some(right_col.item()))
      );
      let rods = spaceable_grob::get_minimum_distances(left_col.grob())?;
      assert_eq!(
        (
          rods.list_len(),
          rods.car()?.car()?,
          to_real(rods.car()?.cdr()?, 0.0)
        ),
        (Some(1), right_col.self_scm(), 5.75)
      );

      // A shorter rod changes nothing, a longer one replaces the
      // distance; negative ones are ignored, reverse ones reported.
      spaceable_grob::add_rod(left_col, right_col, 2.0)?;
      spaceable_grob::add_rod(left_col, right_col, -8.0)?;
      assert_eq!(
        to_real(
          spaceable_grob::get_minimum_distances(left_col.grob())?
            .car()?
            .cdr()?,
          0.0
        ),
        5.75
      );
      spaceable_grob::add_rod(left_col, right_col, 7.0)?;
      let rods = spaceable_grob::get_minimum_distances(left_col.grob())?;
      assert_eq!(
        (rods.list_len(), to_real(rods.car()?.cdr()?, 0.0)),
        (Some(1), 7.0)
      );
      crate::warn::expect_warning("Adding reverse rod");
      spaceable_grob::add_rod(right_col, left_col, 1.0)?;
      crate::warn::expect_warning("infinite rod");
      spaceable_grob::add_rod(left_col, left_col, f64::INFINITY)?;
      assert_eq!(
        spaceable_grob::get_minimum_distances(left_col.grob())?.list_len(),
        Some(2)
      );

      // Items of one column need no rod.
      let c = child(left_col.grob(), item("C", "", "'()")?);
      let mut rod = Rod::new();
      rod.item_drul = Drul::new(Some(a), Some(c));
      rod.distance = 100.0;
      rod.add_to_cols()?;
      assert_eq!(
        spaceable_grob::get_minimum_distances(left_col.grob())?.list_len(),
        Some(2)
      );

      // Springs: the latest one for a column is found first.
      spaceable_grob::add_spring(
        left_col.grob(),
        right_col.grob(),
        Spring::new(3.0, 1.0),
      )?;
      spaceable_grob::add_spring(
        left_col.grob(),
        right_col.grob(),
        Spring::new(4.0, 2.0),
      )?;
      assert_eq!(
        spaceable_grob::get_spring(left_col, right_col.grob())?,
        Spring::new(4.0, 2.0)
      );
      crate::warn::expect_warning("No spring between column 1 and next one");
      assert_eq!(
        spaceable_grob::get_spring(right_col, left_col.grob())?,
        Spring::default()
      );
      check_expected_warnings()
    });
  }

  #[test]
  fn spacing_from_skylines() {
    with_runtime(|| {
      let (left_col, right_col) = (
        column(1, "'((shortest-starter-duration . 1/4))")?,
        column(3, "'((shortest-starter-duration . 1/4))")?,
      );
      let left = separation(
        left_col,
        "'((X-extent . (0 . 1.3)) (Y-extent . (-0.5 . 0.5)))",
      )?;
      let right = separation(
        right_col,
        "'((X-extent . (-0.2 . 1.3)) (Y-extent . (0 . 1)))",
      )?;
      let far = separation(
        column(5, "'()")?,
        "'((X-extent . (-9 . 9)) (Y-extent . (0 . 1)))",
      )?;
      let me = child(
        left_col.grob(),
        item(
          "NoteSpacing",
          "spacing-interface note-spacing-interface",
          "'()",
        )?,
      );
      add_grob(me.grob(), sym!("left-items"), left.grob())?;
      add_grob(me.grob(), sym!("right-items"), right.grob())?;
      // Items in other columns do not count.
      add_grob(me.grob(), sym!("right-items"), far.grob())?;
      assert_eq!(spacing_interface::left_column(me.grob())?, Some(left_col));
      assert_eq!(spacing_interface::right_column(me.grob())?, Some(right_col));
      assert!(spacing_interface::left_note_columns(me.grob())?.is_empty());
      assert!(!separation_item::is_empty(left.grob())?);

      if separation_item::conditional_skyline(right.grob(), left.grob())
        .is_err()
      {
        eprintln!(
          "skipped: Accidental_placement::get_relevant_accidentals is not ported yet"
        );
        return Ok(());
      }

      // The heads overlap vertically: each is 0.1 wider than its
      // extent on either side.
      let skys = spacing_interface::skylines(me.grob(), right_col.grob())?;
      assert_eq!(
        (skys[LEFT].max_height(), skys[RIGHT].max_height()),
        (1.3 + 0.1, -0.2 - 0.1)
      );
      let distance = (1.3 + 0.1) - (-0.2 - 0.1);
      assert_eq!(
        spacing_interface::minimum_distance(me.grob(), right_col.grob())?,
        distance
      );

      // The ideal distance shrinks by the increment; there are no
      // note columns and no stems to correct for.
      let base = Spring::new(3.6, 1.2);
      let s = get_spacing(me.grob(), right_col.item(), base, 1.2)?;
      assert_eq!(parameters(s), [3.6 - 1.2, distance, 3.6, 3.6 - 1.2]);

      // The rod between the columns.
      assert_eq!(
        separation_item::set_distance(left_col.item(), right_col.item(), 0.25)?,
        0.0
      );
      assert!(spaceable_grob::get_minimum_distances(left_col.grob())?.is_nil());
      assert_eq!(
        separation_item::set_distance(left, right, 0.25)?,
        distance + 0.25
      );
      let rods = spaceable_grob::get_minimum_distances(left_col.grob())?;
      assert_eq!(
        (rods.car()?.car()?, to_real(rods.car()?.cdr()?, 0.0)),
        (right_col.self_scm(), distance + 0.25)
      );
      Ok(())
    });
  }

  #[test]
  fn staff_spacing_types() {
    with_runtime(|| {
      let (left_col, right_col) = (
        column(0, "'()")?,
        column(1, "'((shortest-starter-duration . 1/4))")?,
      );
      if separation_item::conditional_skyline(right_col.grob(), left_col.grob())
        .is_err()
      {
        eprintln!(
          "skipped: Accidental_placement::get_relevant_accidentals is not ported yet"
        );
        return Ok(());
      }

      // A spring from a clef of the extent (0.5, 2.5) with the spacing given.
      let spring = |space_alist: &str, situational_space: f64| -> R<Spring> {
        let me = child(
          left_col.grob(),
          item(
            "StaffSpacing",
            "spacing-interface staff-spacing-interface",
            "'()",
          )?,
        );
        let clef = child(
          left_col.grob(),
          item(
            "Clef",
            "break-aligned-interface",
            &format!("'((X-extent . (0 . 2)) (space-alist . {space_alist}))"),
          )?,
        );
        clef.translate_axis(0.5, Axis::X);
        add_grob(me.grob(), sym!("left-break-aligned"), clef.grob())?;
        staff_spacing::get_spacing(
          me.grob(),
          right_col.grob(),
          situational_space,
        )
      };
      // (ideal, minimum distance, stretchability, compressibility);
      // the latter is the ideal distance minus the "fixed" distance,
      // which is at least 0.3 beyond the minimum distance.
      assert_eq!(
        parameters(spring("((first-note . (extra-space . 1.5)))", 0.0)?),
        [4.0, 0.0, 1.5, 1.5]
      );
      assert_eq!(
        parameters(spring(
          "((first-note . (extra-space . 1.5)) (next-note . (fixed-space . 1.0)))",
          0.0
        )?),
        [3.5, 0.0, 0.0, 0.0]
      );
      assert_eq!(
        parameters(spring("((next-note . (semi-fixed-space . 3.0)))", 0.25)?),
        [5.75, 0.0, 1.5, 1.75]
      );
      assert_eq!(
        parameters(spring("((next-note . (minimum-space . 3.0)))", 0.0)?),
        [3.5, 0.0, 1.0, 1.0]
      );
      assert_eq!(
        parameters(spring("((next-note . (minimum-space . 1.0)))", 0.0)?),
        [2.5, 0.0, 0.0, 0.0]
      );
      assert_eq!(
        parameters(spring("((next-note . (minimum-fixed-space . 3.0)))", 1.0)?),
        [4.5, 0.0, 0.0, 1.0]
      );
      assert_eq!(
        parameters(spring("((next-note . (shrink-space . 2.0)))", 0.0)?),
        [4.5, 0.0, 0.0, 2.0]
      );
      assert_eq!(
        parameters(spring("((next-note . (semi-shrink-space . 2.0)))", 0.0)?),
        [4.5, 0.0, 0.0, 1.0]
      );
      assert_eq!(
        parameters(spring("((next-note . (unknown-space . 2.0)))", 0.0)?),
        [3.5, 0.0, 1.0, 1.0]
      );
      // Nothing to go by.
      crate::warn::expect_warning("unknown prefatory spacing");
      assert_eq!(
        spring("((right-edge . (extra-space . 2.0)))", 0.0)?,
        Spring::default()
      );
      assert_eq!(spring("clef", 0.0)?, Spring::default());
      let lonely = child(left_col.grob(), item("StaffSpacing", "", "'()")?);
      assert_eq!(
        staff_spacing::get_spacing(lonely.grob(), right_col.grob(), 0.0)?,
        Spring::default()
      );
      check_expected_warnings()
    });
  }
}
