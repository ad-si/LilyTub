//! lily/beam.cc (lily/include/beam.hh)
//!
//! Notes:
//! - Stems run to the Y centre of the beam.
//! - `beam_translation` is the offset between the Y centres of adjoining beams.

use std::collections::BTreeMap;

use lilytub_scheme::{R, Value, error, number, prim, sym};

use crate::cxx_sort;
use crate::font::text_interface;
use crate::grob::{add_bound_item, common_refpoint_of_array, extract_grob_set, has_interface};
use crate::interval_set::IntervalSet;
use crate::layout::beam_quanting::BeamScoringProblem;
use crate::layout::beaming_pattern::BeamingPattern;
use crate::layout::directional_element_interface::{get_grob_direction, set_grob_direction};
use crate::layout::prelude::*;
use crate::layout::{axis_group_interface, font_interface, staff_symbol_referencer, stem};
use crate::misc::{contract, contract_mul_sub, contract_sub_mul};
use crate::scm::{index_get_cell, int_list_to_slice, robust_list_ref};
use crate::{geometry::is_number_pair, stencil};

/// `Beam_segment`: a horizontal stretch of one of the beams.
#[derive(Clone, Copy, Debug)]
pub struct BeamSegment {
    pub vertical_count: i32,
    pub horizontal: Interval,
}

impl Default for BeamSegment {
    fn default() -> BeamSegment {
        BeamSegment { vertical_count: 0, horizontal: Interval::EMPTY }
    }
}

/// `beam_segment_less`.
pub fn beam_segment_less(a: &BeamSegment, b: &BeamSegment) -> bool {
    a.horizontal.at(LEFT) < b.horizontal.at(LEFT)
}

/// `Beam_stem_end`: where a stem ends, and how much French beaming shortens it.
#[derive(Clone, Copy, Debug, Default)]
pub struct BeamStemEnd {
    pub stem_y: f64,
    pub french_beaming_stem_adjustment: f64,
}

/// `Beam_stem_segment`: a beamlet on one side of a stem.
#[derive(Clone, Copy)]
struct BeamStemSegment {
    stem: &'static Grob,
    width: f64,
    stem_x: f64,
    rank: usize,
    stem_index: usize,
    gapped: bool,
    dir: Direction,
    max_connect: i32,
}

// ---- small pieces of upstream's support code -----------------------------------------

/// `std::max` for doubles: the first argument unless it is less.
pub(crate) fn std_max(a: f64, b: f64) -> f64 {
    if a < b { b } else { a }
}

/// `std::min` for doubles: the first argument unless the second is less.
pub(crate) fn std_min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

/// `sign (x)` (flower/include/real.hh): unlike `crate::geometry::sign`,
/// not-a-number has the sign of its sign bit.
pub(crate) fn sign(x: f64) -> i32 {
    if x != 0.0 { if x.is_sign_negative() { -1 } else { 1 } } else { 0 }
}

/// `Direction (double)`: the sign of the number.
pub(crate) fn direction_of(x: f64) -> Direction {
    Direction(sign(x))
}

/// `Direction (int)`.
pub(crate) fn direction_of_int(x: i32) -> Direction {
    Direction(x.signum())
}

/// A direction that indexes an `Interval` or a `Slice`.  Upstream aborts
/// on an assertion if it is the centre.
pub(crate) fn nonzero(d: Direction, function: &str) -> R<Direction> {
    if d == CENTER {
        return error::misc(function, "~a: GNU LilyPond fails an assertion here: a direction is CENTER", &[Value::str(function)]);
    }
    Ok(d)
}

/// The error for a null pointer that upstream dereferences.
pub(crate) fn null_dereference<T>(function: &str, what: &str) -> R<T> {
    error::misc(function, "~a: GNU LilyPond dereferences a null pointer for ~a", &[Value::str(function), Value::str(what)])
}

/// `is_scm<Drul_array<Real>>`: a pair of reals.
pub(crate) fn is_real_pair(v: Value) -> bool {
    v.as_pair().is_some_and(|p| number::is_real(p.car()) && number::is_real(p.cdr()))
}

/// `from_scm (v, Drul_array (l, r))`.
pub(crate) fn drul_or(v: Value, fallback: Drul<f64>) -> Drul<f64> {
    match v.as_pair() {
        Some(p) if is_real_pair(v) => Drul::new(to_real(p.car(), 0.0), to_real(p.cdr(), 0.0)),
        _ => fallback,
    }
}

/// `from_scm (v, Interval (l, r))`.
pub(crate) fn interval_or(v: Value, fallback: Interval) -> Interval {
    if is_real_pair(v) { Interval::from_value(v) } else { fallback }
}

pub(crate) fn drul_to_value(d: Drul<f64>) -> Value {
    Value::cons(Value::real(d[LEFT]), Value::real(d[RIGHT]))
}

/// `scale_drul`.
pub(crate) fn scale_drul(dr: &mut Drul<f64>, x: f64) {
    dr[LEFT] *= x;
    dr[RIGHT] *= x;
}

/// `from_scm<int>` without a fallback (`scm_to_int`).
fn scm_to_int(v: Value) -> R<i32> {
    match v.as_fixnum().and_then(|n| i32::try_from(n).ok()) {
        Some(n) => Ok(n),
        None if number::is_exact_integer(v) => error::scm_error(
            sym!("out-of-range"),
            "",
            "Value out of range ~S to< ~S: ~S",
            Value::list(&[Value::int(i64::from(i32::MIN)), Value::int(i64::from(i32::MAX)), v]),
            Value::list(&[v]),
        ),
        None => error::scm_error(
            sym!("wrong-type-arg"),
            "",
            "Wrong type (expecting ~A): ~S",
            Value::list(&[Value::str("exact integer"), v]),
            Value::list(&[v]),
        ),
    }
}

/// `from_scm<double>` without a fallback (`scm_to_double`).
fn scm_to_double(v: Value) -> R<f64> {
    match number::to_f64(v) {
        Some(f) => Ok(f),
        None => error::wrong_type("", 1, v),
    }
}

/// `ly_assoc_get (key, alist, default)`.
fn ly_assoc_get(key: Value, alist: Value, default: Value) -> R {
    assert_type(alist.is_pair() || alist.is_nil(), "ly_assoc_get", 2, alist, "list")?;
    Ok(crate::general::assoc(key, alist).and_then(|h| h.as_pair()).map_or(default, |p| p.cdr()))
}

/// `Text_interface::grob_interpret_markup (Grob *, SCM)`.
pub(crate) fn grob_interpret_markup(me: &'static Grob, markup: Value) -> R<Stencil> {
    let props = font_interface::text_font_alist_chain(me)?;
    let Some(layout) = me.layout() else {
        return null_dereference("Text_interface::grob_interpret_markup", "the layout of a grob");
    };
    text_interface::interpret_markup(layout, props, markup)
}

/// The bound of a spanner, which upstream uses without a check.
pub(crate) fn bound(me: Spanner, d: Direction, function: &str) -> R<Item> {
    match me.get_bound(d)? {
        Some(b) => Ok(b),
        None => null_dereference(function, "a spanner bound"),
    }
}

/// `me->get_bound (d)->common_refpoint (common, X_AXIS)`.  Quirk: for a
/// spanner without that bound, upstream calls the member function on a
/// null pointer, which does not crash and gives a null pointer: the
/// search for the common ancestor never touches `this`.
pub(crate) fn bound_common_refpoint(me: Spanner, d: Direction, common: Option<&'static Grob>) -> R<Option<&'static Grob>> {
    Ok(match me.get_bound(d)? {
        Some(b) => b.common_refpoint(common, Axis::X),
        None => None,
    })
}

/// A reference point for the functions of other modules that take a
/// `Grob *` they do not expect to be null.
pub(crate) fn refpoint(common: Option<&'static Grob>, function: &str) -> R<&'static Grob> {
    match common {
        Some(c) => Ok(c),
        None => null_dereference(function, "a common reference point"),
    }
}

// ---- Beam ----------------------------------------------------------------------------

/// `Beam::add_stem`: `static void add_stem (Grob *, Grob *)`
pub fn add_stem(me: &'static Grob, s: &'static Grob) -> R<()> {
    if stem::get_beam(s)?.is_some() {
        warn::programming_error("Stem already has beam", "");
        return Ok(());
    }

    pointer_group_interface::add_grob(me, sym!("stems"), s)?;
    s.set_object(sym!("beam"), me.self_scm());
    let Some(sp) = me.as_spanner() else { return null_dereference("Beam::add_stem", "a beam that is not a spanner") };
    if s.as_item().is_none() {
        return null_dereference("Beam::add_stem", "a stem that is not an item");
    }
    add_bound_item(sp, s)
}

/// `Beam::get_beam_thickness`: `static Real get_beam_thickness (Grob *me)`
pub fn get_beam_thickness(me: &'static Grob) -> R<f64> {
    Ok(me.get_property_real(sym!("beam-thickness"), 0.0)? * staff_symbol_referencer::staff_space(me)?)
}

/// `Beam::get_beam_translation`: the translation between two adjoining beams.
pub fn get_beam_translation(me: &'static Grob) -> R<f64> {
    let beam_count = get_beam_count(me)?;
    let staff_space = staff_symbol_referencer::staff_space(me)?;
    let line = staff_symbol_referencer::line_thickness(me)?;
    let beam_thickness = get_beam_thickness(me)?;
    let fract = me.get_property_real(sym!("length-fraction"), 1.0)?;

    // If fract != 1.0, as is the case for grace notes, the gap decreases
    // too: the thickness is divided by fract.
    Ok(if beam_count < 4 {
        (contract(2.0 * staff_space, fract, line * fract) - beam_thickness) / 2.0
    } else {
        (contract(3.0 * staff_space, fract, line * fract) - beam_thickness) / 3.0
    })
}

/// `Beam::get_beam_count`: the maximum beam count.
pub fn get_beam_count(me: &'static Grob) -> R<i32> {
    let mut m = 0;

    let stems = extract_grob_set(Some(me), sym!("stems"))?;
    for stem in stems {
        m = std::cmp::max(m, stem::beam_multiplicity(stem)?.length() + 1);
    }
    Ok(m)
}

/// `Beam::calc_normal_stems`, the Scheme callback `ly:beam::calc-normal-stems`.
pub fn calc_normal_stems(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_normal_stems", 1, smob, "Grob")?;

    let stems = extract_grob_set(Some(me), sym!("stems"))?;
    let val = GrobArray::make_array();
    let ga = GrobArray::unsmob(val).expect("grob array");
    for stem in stems {
        if stem::is_normal_stem(stem)? {
            ga.add(stem);
        }
    }

    Ok(val)
}

/// `Beam::calc_direction`, the Scheme callback `ly:beam::calc-direction`.
pub fn calc_direction(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_direction", 1, smob, "Grob")?;

    // Beams with less than two stems do not make much sense, but can
    // happen: r8[ c8 r8]
    let mut dir = CENTER;

    let count = normal_stem_count(me)?;
    if count < 2 {
        let stems = extract_grob_set(Some(me), sym!("stems"))?;
        if stems.is_empty() {
            me.warning("removing beam with no stems");
            me.suicide();

            return Ok(Value::UNSPECIFIED);
        } else {
            // There is no normal stem in chord tremolos.
            let stem = match first_normal_stem(me)? {
                Some(stem) => stem,
                None => stems[0],
            };

            if Direction::is_scm(stem.get_property_data(sym!("direction"))) {
                dir = Direction::from_value(stem.get_property_data(sym!("direction")));
            } else {
                dir = Direction::from_value(stem.get_property(sym!("default-direction"))?);
            }

            let heads = extract_grob_set(Some(stem), sym!("note-heads"))?;
            // Kievan heads with beams are placed down by default; doing it
            // here avoids warnings downstream.
            if !heads.is_empty() && heads[0].get_property(sym!("style"))? == sym!("kievan") && dir == CENTER {
                dir = DOWN;
            }
        }
    }

    if dir == CENTER {
        dir = get_default_dir(me)?;
    }

    if count >= 1 {
        consider_auto_knees(me)?;
    }

    set_stem_directions(me, dir)?;

    Ok(dir.to_value())
}

/// We want a maximal number of shared beams, but if there is a choice, we
/// take the one that is closest to the end of the stem.  This is for
/// situations like
///
/// ```text
///        x
///       |
///       |
///   |===|
///   |=
///   |
///  x
/// ```
fn position_with_maximal_common_beams(
    left_beaming: Value,
    right_beaming: Value,
    left_dir: Direction,
    right_dir: Direction,
    special_shift: bool,
) -> R<i32> {
    let lslice = int_list_to_slice(left_beaming.cdr()?);
    let left_dir = nonzero(left_dir, "position_with_maximal_common_beams")?;

    let mut best_count = 0;
    let mut best_start = 0;
    let mut i = lslice.at(-left_dir);
    while i.wrapping_sub(lslice.at(left_dir)).wrapping_mul(left_dir.0) <= 0 {
        let mut count = 0;
        let mut s = right_beaming.car()?;
        while let Some(p) = s.as_pair() {
            let beam_no = scm_to_int(p.car())?;
            let k = (-right_dir.0).wrapping_mul(beam_no).wrapping_add(i);
            // `ly_memv`, which also works with dotted lists.
            let kv = Value::int(i64::from(k));
            let mut l = left_beaming.cdr()?;
            while let Some(lp) = l.as_pair() {
                if lilytub_scheme::value::eqv(kv, lp.car()) {
                    count += 1;
                    break;
                }
                l = lp.cdr();
            }
            s = p.cdr();
        }

        // TODO upstream: consider flipping left_dir based on special_shift
        // instead of this conjunction and the calculation of the new beam
        // position in `calc_beaming`.
        if count > best_count || (count == best_count && !special_shift) {
            best_count = count;
            best_start = i;
        }
        i = i.wrapping_add(left_dir.0);
    }

    Ok(best_start)
}

/// `Beam::calc_beaming`, the Scheme callback `ly:beam::calc-beaming`.
pub fn calc_beaming(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_beaming", 1, smob, "Grob")?;

    let stems = extract_grob_set(Some(me), sym!("stems"))?;

    // When a kneed beam alternates stem directions, the previous slice of
    // the current direction (index 0) is remembered in case the current
    // stem is treated specially (see below).  The previous slice of the
    // opposite direction (index 1) shifts to index 0 for a later flip of
    // the direction.
    let mut first_slice_of_prev_dirs = [Slice::point(0), Slice::point(0)];

    let mut last_beaming = Value::cons(Value::NIL, Value::list(&[Value::int(0)]));
    let mut last_dir = CENTER;
    let mut last_right_beam_count = 0;
    for this_stem in stems {
        let this_beaming = this_stem.get_property(sym!("beaming"))?;
        if this_beaming.is_pair() {
            let this_dir = get_grob_direction(this_stem)?;

            // Gould (p. 316-317) allows beam corners when "outer notes of a
            // subdivision [have] opposite stem direction" and a "subdivided
            // group [occurs] at the end of main beam".  Without the special
            // shift, the old behaviour of "funky" beams that shift the main
            // beam step by step persists.
            let right_beaming = stem::get_beaming(this_stem, RIGHT)?;
            let mut special_shift = (this_dir.0 * last_dir.0) < 0
                // treat specially if the left side of the current stem is subdivided
                && last_right_beam_count >= stem::get_beaming(this_stem, LEFT)?
                // but not if the previous stem had a fractional beam
                && last_right_beam_count < right_beaming;
            let start_point = position_with_maximal_common_beams(
                last_beaming,
                this_beaming,
                if last_dir != CENTER { last_dir } else { this_dir },
                this_dir,
                special_shift,
            )?;
            if special_shift {
                special_shift = this_dir.0.wrapping_mul(first_slice_of_prev_dirs[0].at(this_dir).wrapping_sub(start_point)) > 0;
            }

            let mut new_slice = Slice::empty();
            for d in [LEFT, RIGHT] {
                new_slice.set_empty();
                let mut s = index_get_cell(this_beaming, d)?;
                while let Some(p) = s.as_pair() {
                    let beam_no = scm_to_int(p.car())?;
                    let new_beam_pos = if special_shift {
                        first_slice_of_prev_dirs[1].at(-this_dir).wrapping_add(this_dir.0.wrapping_mul(beam_no))
                    } else {
                        start_point.wrapping_sub(this_dir.0.wrapping_mul(beam_no))
                    };
                    new_slice.add_point(new_beam_pos);
                    p.set_car(Value::int(i64::from(new_beam_pos)));
                    s = p.cdr();
                }
            }

            if !new_slice.is_empty() && this_dir != CENTER && this_dir != last_dir {
                first_slice_of_prev_dirs = [first_slice_of_prev_dirs[1], new_slice];
            }

            // scm_ilength (...) > 0: a proper list that is not empty.
            if this_beaming.cdr()?.list_to_vec().is_some_and(|l| !l.is_empty()) {
                last_beaming = this_beaming;
                last_dir = this_dir;
                last_right_beam_count = right_beaming;
            }
        }
    }

    Ok(Value::NIL)
}

/// `Beam::get_accidentals`: the accidentals of the note heads of the last stem.
pub fn get_accidentals(me: &'static Grob) -> R<Vec<&'static Grob>> {
    let stems = extract_grob_set(Some(me), sym!("stems"))?;
    let mut accs = Vec::new();
    if let Some(last_stem) = stems.last() {
        let note_heads = extract_grob_set(Some(last_stem), sym!("note-heads"))?;
        for note_head in note_heads {
            if let Some(acc) = Grob::unsmob(note_head.get_object(sym!("accidental-grob"))?) {
                accs.push(acc);
            }
        }
    }
    Ok(accs)
}

/// `Beam::get_gaps`: `static Drul_array<Real> get_gaps (Grob *me, Grob *commonx)`.
/// `commonx` is null upstream for a beam without bounds.
pub fn get_gaps(me: &'static Grob, commonx: Option<&'static Grob>) -> R<Drul<f64>> {
    let stems = extract_grob_set(Some(me), sym!("stems"))?;
    let gap_length = me.get_property_real(sym!("gap"), 0.0)?;
    let mut gap_lengths = Drul::new(gap_length, gap_length);

    if !stems.is_empty() && stem::duration_log(stems[0])? <= 0 {
        let accs = get_accidentals(me)?;

        if !accs.is_empty() {
            let accs_ext = axis_group_interface::relative_group_extent(&accs, commonx, Axis::X)?;
            if !accs_ext.is_empty() {
                let accs_length = accs_ext.length();
                let acc_padding = me.get_property_real(sym!("accidental-padding"), 1.0)?;
                gap_lengths[RIGHT] += accs_length + acc_padding;
            }
        }
    }
    Ok(gap_lengths)
}

/// `Beam::tremolo_springs_and_rods`, the Scheme callback `ly:beam::tremolo-springs-and-rods`.
pub fn tremolo_springs_and_rods(smob: Value) -> R {
    let Some(me) = Spanner::unsmob(smob) else { return type_error("tremolo_springs_and_rods", 1, smob, "Spanner") };

    let stems = extract_grob_set(Some(me.grob()), sym!("stems"))?;

    if !stems.is_empty() {
        let accs = get_accidentals(me.grob())?;

        if !accs.is_empty() && stem::duration_log(stems[0])? <= 0 {
            Spanner::set_spacing_rods(smob)?;
        }
    }

    Ok(Value::UNSPECIFIED)
}

/// `Beam::calc_beam_segments`, the Scheme callback `ly:beam::calc-beam-segments`.
pub fn calc_beam_segments(smob: Value) -> R {
    const SUBR: &str = "Beam::calc_beam_segments";
    let Some(me) = Spanner::unsmob(smob) else { return type_error("calc_beam_segments", 1, smob, "Spanner") };
    // Ugh: this has the side effect that Stem.beaming gets correct.
    me.get_property(sym!("beaming"))?;

    let stems = extract_grob_set(Some(me.grob()), sym!("stems"))?;

    let mut commonx = common_refpoint_of_array(&stems, Some(me.grob()), Axis::X);
    for d in [LEFT, RIGHT] {
        commonx = bound_common_refpoint(me, d, commonx)?;
    }

    let gap_count = me.get_property_int(sym!("gap-count"), 0)?;
    let gap_lengths = get_gaps(me.grob(), commonx)?;

    // Ordered by beam rank, as std::map is.
    let mut stem_segments: BTreeMap<i32, Vec<BeamStemSegment>> = BTreeMap::new();
    let lt = staff_symbol_referencer::line_thickness(me.grob())?;

    // There are two concepts of "rank" here.  The beam rank is the
    // vertical position of the beam (larger numbers are closer to the
    // note heads).  `BeamStemSegment::rank` is the horizontal position of
    // the segment: it is incremented by two for each stem, and the
    // segment on the right side of the stem has a rank that is higher by
    // one than that of its neighbour to the left.
    let mut ranks = Slice::empty();
    for (i, &stem) in stems.iter().enumerate() {
        let stem_width = stem.get_property_real(sym!("thickness"), 1.0)? * lt;
        let stem_x = stem.relative_coordinate(commonx, Axis::X)?;
        let beaming = stem.get_property(sym!("beaming"))?;

        for d in [LEFT, RIGHT] {
            // Find the maximum and the minimum beam rank.  Since `ranks`
            // is never reset, the interval is smallest for the left
            // beamlet of the first stem and may grow afterwards (this only
            // affects the tremolo gaps).
            let mut s = index_get_cell(beaming, d)?;
            while let Some(p) = s.as_pair() {
                s = p.cdr();
                if !number::is_integer(p.car()) {
                    continue;
                }

                let beam_rank = scm_to_int(p.car())?;
                ranks.add_point(beam_rank);
            }

            let mut s = index_get_cell(beaming, d)?;
            while let Some(p) = s.as_pair() {
                s = p.cdr();
                if !number::is_integer(p.car()) {
                    continue;
                }

                let beam_rank = scm_to_int(p.car())?;
                let max_connect = stem.get_property_int(sym!("max-beam-connect"), 1000)?;

                let stem_dir = get_grob_direction(stem)?;

                let gapped = stem_dir.0 * beam_rank < (stem_dir.0 * ranks.at(nonzero(-stem_dir, SUBR)?) + gap_count);
                stem_segments.entry(beam_rank).or_default().push(BeamStemSegment {
                    stem,
                    width: stem_width,
                    stem_x,
                    rank: 2 * i + usize::from(d == RIGHT),
                    stem_index: i,
                    gapped,
                    dir: d,
                    max_connect,
                });
            }
        }
    }

    let break_overshoot = drul_or(me.get_property(sym!("break-overshoot"))?, Drul::new(-0.5, 0.0));

    let mut segments: Vec<BeamSegment> = Vec::new();
    for (&vertical_count, unsorted_segs) in &stem_segments {
        let mut segs = unsorted_segs.clone();
        cxx_sort::sort_by_less(&mut segs, |a, b| a.rank < b.rank);

        let mut current = BeamSegment::default();

        // Go over all segments of the current beam rank, merging adjacent
        // stem segments into one beam segment where appropriate.
        for j in 0..segs.len() {
            // `seg.dir` is the direction of the beam segment relative to
            // the stem (LEFT if it sticks out to the left of its stem),
            // whereas `event_dir` is the edge of the segment that is being
            // looked at: if both are equal, it is the edge that is
            // furthest from the stem.
            let seg = segs[j];
            for event_dir in [LEFT, RIGHT] {
                // on_line_bound: the segment is on the boundary of the whole beam.
                // on_beam_bound: it is on the boundary of the part of the
                // beam with the current beam rank.
                let on_line_bound = if seg.dir == LEFT { seg.stem_index == 0 } else { seg.stem_index == stems.len() - 1 };
                let on_beam_bound = if event_dir == LEFT { j == 0 } else { j == segs.len() - 1 };
                let inside_stem = if event_dir == LEFT { seg.stem_index > 0 } else { seg.stem_index + 1 < stems.len() };

                let event = on_beam_bound || {
                    let neighbor = segs[if event_dir == LEFT { j - 1 } else { j + 1 }];
                    seg.rank.abs_diff(neighbor.rank) > 1
                        || (vertical_count.wrapping_abs() >= seg.max_connect || vertical_count.wrapping_abs() >= neighbor.max_connect)
                };

                if !event {
                    // This edge is connected with the next segment in the
                    // direction of `event_dir`.  If the left edge is
                    // skipped here, the right edge of the previous segment
                    // has been skipped too: the conditions are symmetric.
                    continue;
                }

                current.vertical_count = vertical_count;
                *current.horizontal.at_mut(event_dir) = seg.stem_x;
                if seg.dir == event_dir {
                    // The edge that is furthest from its stem.
                    let line_bound = if on_line_bound { Some(bound(me, event_dir, SUBR)?) } else { None };
                    match line_bound {
                        Some(line_bound) if line_bound.break_status_dir() != CENTER => {
                            *current.horizontal.at_mut(event_dir) = contract(
                                event_dir.sign(),
                                break_overshoot[event_dir],
                                axis_group_interface::generic_bound_extent(line_bound.grob(), commonx, Axis::X)?.at(RIGHT),
                            );
                        }
                        _ => {
                            let stem = stems[seg.stem_index];
                            let beamlet_length = drul_or(stem.get_property(sym!("beamlet-default-length"))?, Drul::new(1.1, 1.1));
                            let max_proportion = drul_or(stem.get_property(sym!("beamlet-max-length-proportion"))?, Drul::new(0.75, 0.75));
                            let mut length = beamlet_length[seg.dir];

                            if inside_stem {
                                let neighbor_stem = stems[if event_dir == LEFT { seg.stem_index - 1 } else { seg.stem_index + 1 }];
                                let neighbor_stem_x = neighbor_stem.relative_coordinate(commonx, Axis::X)?;

                                length = std_min(length, (neighbor_stem_x - seg.stem_x).abs() * max_proportion[seg.dir]);
                            }
                            let h = current.horizontal.at_mut(event_dir);
                            *h = contract(event_dir.sign(), length, *h);
                        }
                    }
                } else {
                    // The edge that is closest to its stem: it touches the
                    // stem, unless there is a gap.
                    *current.horizontal.at_mut(event_dir) += event_dir.sign() * seg.width / 2.0;
                    if seg.gapped {
                        let h = current.horizontal.at_mut(event_dir);
                        *h = contract_sub_mul(*h, event_dir.sign(), gap_lengths[event_dir]);

                        if stem::is_invisible(seg.stem)? {
                            // For whole notes: the heads must not collide
                            // with the beams.
                            let heads = extract_grob_set(Some(seg.stem), sym!("note-heads"))?;

                            for head in heads {
                                *current.horizontal.at_mut(event_dir) = event_dir.sign()
                                    * std_min(
                                        event_dir.sign() * current.horizontal.at(event_dir),
                                        contract(
                                            event_dir.sign(),
                                            head.extent(commonx, Axis::X)?.at(-event_dir),
                                            -gap_lengths[event_dir] / 2.0,
                                        ),
                                    );
                            }
                        }
                    }
                }

                if event_dir == RIGHT {
                    segments.push(current);
                    current = BeamSegment::default();
                }
            }
        }
    }

    let mut segments_scm = Value::NIL;

    for segment in segments.iter().rev() {
        segments_scm = Value::cons(
            Value::list(&[
                Value::cons(sym!("vertical-count"), Value::int(i64::from(segment.vertical_count))),
                Value::cons(sym!("horizontal"), segment.horizontal.to_value()),
            ]),
            segments_scm,
        );
    }

    Ok(segments_scm)
}

/// `Beam::calc_x_positions`, the Scheme callback `ly:beam::calc-x-positions`.
pub fn calc_x_positions(smob: Value) -> R {
    let Some(me) = Spanner::unsmob(smob) else { return null_dereference("Beam::calc_x_positions", "an argument that is not a spanner") };
    let segments = me.get_property(sym!("beam-segments"))?;
    let mut x_positions = Interval::EMPTY;
    let mut s = segments;
    while let Some(p) = s.as_pair() {
        x_positions.unite(interval_or(ly_assoc_get(sym!("horizontal"), p.car(), Value::NIL)?, Interval::new(0.0, 0.0)));
        s = p.cdr();
    }

    // Beams without segments, e.g. one that unites two skips.
    // TODO upstream: should this issue a warning?
    if x_positions.is_empty() {
        let stems = extract_grob_set(Some(me.grob()), sym!("stems"))?;
        let common_x = common_refpoint_of_array(&stems, Some(me.grob()), Axis::X);
        for d in [LEFT, RIGHT] {
            *x_positions.at_mut(d) = me.relative_coordinate(common_x, Axis::X)?;
        }
    }
    Ok(x_positions.to_value())
}

/// `Beam::get_beam_segments (Grob *)`: the `beam-segments` property as structs.
pub fn get_beam_segments(me: &'static Grob) -> R<Vec<BeamSegment>> {
    let segments_scm = me.get_property(sym!("beam-segments"))?;
    let mut segments = Vec::new();
    let mut s = segments_scm;
    while let Some(p) = s.as_pair() {
        let segment = p.car();
        let vertical_count = ly_assoc_get(sym!("vertical-count"), segment, Value::NIL)?;
        let horizontal = ly_assoc_get(sym!("horizontal"), segment, Value::NIL)?;
        segments.push(BeamSegment {
            vertical_count: vertical_count.as_fixnum().and_then(|n| i32::try_from(n).ok()).unwrap_or(0),
            horizontal: interval_or(horizontal, Interval::new(0.0, 0.0)),
        });
        s = p.cdr();
    }

    Ok(segments)
}

/// `Beam::print`, the Scheme callback `ly:beam::print`.
pub fn print(grob: Value) -> R {
    const SUBR: &str = "Beam::print";
    let Some(me) = Spanner::unsmob(grob) else { return null_dereference(SUBR, "an argument that is not a spanner") };
    // TODO upstream: some callers use just common_refpoint_of_array, some
    // (here and in calc_beam_segments) add the bounds.
    let stems = extract_grob_set(Some(me.grob()), sym!("stems"))?;
    let mut commonx = common_refpoint_of_array(&stems, Some(me.grob()), Axis::X);
    for d in [LEFT, RIGHT] {
        commonx = bound_common_refpoint(me, d, commonx)?;
    }

    let segments = get_beam_segments(me.grob())?;

    if segments.is_empty() {
        return Ok(Value::NIL);
    }

    let Some(layout) = me.layout() else { return null_dereference(SUBR, "the layout of a grob") };
    let blot = layout.get_dimension(sym!("blot-diameter"))?;

    let posns = me.get_property(sym!("quantized-positions"))?;
    let span = me.get_property_interval(sym!("X-positions"), Interval::new(0.0, 0.0))?;
    let mut pos = if !is_number_pair(posns) {
        warn::programming_error("no beam positions?", "");
        Drul::new(0.0, 0.0)
    } else {
        Drul::new(scm_to_double(posns.car()?)?, scm_to_double(posns.cdr()?)?)
    };

    scale_drul(&mut pos, staff_symbol_referencer::staff_space(me.grob())?);

    let dy = pos[RIGHT] - pos[LEFT];
    let slope = if dy != 0.0 && span.length() != 0.0 { dy / span.length() } else { 0.0 };

    let beam_thickness = get_beam_thickness(me.grob())?;
    let beam_dy = get_beam_translation(me.grob())?;

    let feather_dir = Direction::from_value(me.get_property(sym!("grow-direction"))?);

    let placements = me.get_property_interval(sym!("normalized-endpoints"), Interval::new(0.0, 0.0))?;

    let mut the_beam = Stencil::default();
    // Quirk: upstream uses a vertical count as an index into the segments.
    let extreme = (if segments[0].vertical_count == 0 { segments[0].vertical_count } else { segments[segments.len() - 1].vertical_count })
        as isize as usize;

    for i in 0..segments.len() {
        let mut local_slope = slope;
        // Makes the local slope proportional to the ratio of the length of
        // this beam to the total length.
        if feather_dir != CENTER {
            local_slope +=
                f64::from(feather_dir.0.wrapping_mul(segments[i].vertical_count)) * beam_dy * placements.length() / span.length();
        }

        let mut b = stencil::beam(local_slope, segments[i].horizontal.length(), beam_thickness, blot);

        b.translate_axis(segments[i].horizontal.at(LEFT), Axis::X)?;
        let multiplier = if feather_dir != CENTER { placements.at(LEFT) } else { 1.0 };

        let mut weights = Interval::new(1.0 - multiplier, multiplier);

        if feather_dir != LEFT {
            weights.swap();
        }

        // Two translations are needed: the normal one and that of the
        // lowest segment.
        let idx = [i, extreme];
        let mut translations = [0.0; 2];

        for j in 0..2 {
            // Upstream reads beyond the end of the vector if the index is
            // too large; that is harmless unless the beam is feathered,
            // since the weight is 0 then.
            let segment = segments.get(idx[j]).copied().unwrap_or(BeamSegment { vertical_count: 0, horizontal: Interval::new(0.0, 0.0) });
            translations[j] = contract(
                beam_dy,
                f64::from(segment.vertical_count),
                contract(slope, segment.horizontal.at(LEFT) - span.center(), (pos[LEFT] + pos[RIGHT]) / 2.0),
            );
        }

        let mut weighted_average = contract(translations[0], weights.at(LEFT), translations[1] * weights.at(RIGHT));

        // Tricky.  The manipulation of `weighted_average` below ensures
        // that beams with a RIGHT grow direction start from the position
        // of the lowest segment at 0, and that this error decreases over
        // the course of the beam.  Something with a LEFT grow direction,
        // on the other hand, always starts in the correct place but
        // progressively accrues error at broken places.  This shifts beams
        // up given where they are in the total span length (controlled by
        // `multiplier`).
        let factor = Interval::new(multiplier, 1.0 - multiplier).linear_combination(feather_dir.sign());

        if segments[0].vertical_count < 0 && feather_dir != CENTER {
            let n = (segments.len() - 1) as f64;
            weighted_average = contract(beam_dy * n, factor, weighted_average);
        }

        b.translate_axis(weighted_average, Axis::Y)?;

        the_beam.add_stencil(&b);
    }

    let annotation = me.get_property(sym!("annotation"))?;
    if annotation.is_string() {
        let stems = extract_grob_set(Some(me.grob()), sym!("stems"))?;

        // This prints the demerits of the beam.
        let stem_dir = if !stems.is_empty() { Direction::from_value(stems[0].get_property(sym!("direction"))?) } else { UP };

        let mut score = grob_interpret_markup(me.grob(), annotation)?;

        if !score.is_empty() {
            score.translate_axis(me.relative_coordinate(commonx, Axis::X)?, Axis::X)?;
            the_beam.add_at_edge(Axis::Y, stem_dir, &score, 1.0)?;
        }
    }

    the_beam.translate_axis(-me.relative_coordinate(commonx, Axis::X)?, Axis::X)?;
    Ok(the_beam.to_value())
}

/// `Beam::get_default_dir`: `static Direction get_default_dir (Grob *)`
pub fn get_default_dir(me: &'static Grob) -> R<Direction> {
    let stems = extract_grob_set(Some(me), sym!("stems"))?;

    let mut extremes = Drul::new(0.0, 0.0);
    for s in &stems {
        let positions = stem::head_positions(s)?;
        for d in [DOWN, UP] {
            if direction_of(positions.at(d)) == d {
                extremes[d] = d.sign() * std_max(d.sign() * positions.at(d), d.sign() * extremes[d]);
            }
        }
    }

    let mut total = Drul::new(0i32, 0i32);
    let mut count = Drul::new(0i32, 0i32);

    let mut force_dir = false;
    for s in &stems {
        let mut stem_dir;
        let stem_dir_scm = s.get_property_data(sym!("direction"));
        if Direction::is_scm(stem_dir_scm) {
            stem_dir = Direction::from_value(stem_dir_scm);
            force_dir = true;
        } else {
            stem_dir = Direction::from_value(s.get_property(sym!("default-direction"))?);
        }

        if stem_dir == CENTER {
            stem_dir = Direction::from_value(s.get_property(sym!("neutral-direction"))?);
        }

        if stem_dir != CENTER {
            count[stem_dir] += 1;
            total[stem_dir] =
                total[stem_dir].wrapping_add(std::cmp::max((-stem_dir.sign() * stem::head_positions(s)?.at(-stem_dir)) as i32, 0));
        }
    }

    if !force_dir {
        if extremes[UP].abs() > -extremes[DOWN] {
            return Ok(DOWN);
        } else if extremes[UP] < -extremes[DOWN] {
            return Ok(UP);
        }
    }

    let d = direction_of_int(count[UP] - count[DOWN]);
    if d != CENTER {
        return Ok(d);
    }
    if count[UP] != 0 && count[DOWN] != 0 {
        let d = direction_of_int(total[UP] / count[UP] - total[DOWN] / count[DOWN]);
        if d != CENTER {
            return Ok(d);
        }
    }
    let d = direction_of_int(total[UP].wrapping_sub(total[DOWN]));
    if d != CENTER {
        return Ok(d);
    }
    Ok(Direction::from_value(me.get_property(sym!("neutral-direction"))?))
}

/// `Beam::set_stem_directions`: sets all stems without a forced direction
/// to the direction of the beam.
pub fn set_stem_directions(me: &'static Grob, d: Direction) -> R<()> {
    let stems = extract_grob_set(Some(me), sym!("stems"))?;

    for s in stems {
        let forcedir = s.get_property_data(sym!("direction"));
        if Direction::from_value(forcedir) == CENTER {
            set_grob_direction(s, d)?;
        }
    }
    Ok(())
}

/// `Beam::consider_auto_knees`.
///
/// Only horizontal beams are tried for knees.  No reliable detection of
/// anything else is possible here, since the funky-beaming settings and
/// the X distances (slopes!) are not known.  People who want sloped knee
/// beams set the directions manually.
pub fn consider_auto_knees(me: &'static Grob) -> R<()> {
    let scm = me.get_property(sym!("auto-knee-gap"))?;
    if !number::is_number(scm) {
        return Ok(());
    }

    let stems = extract_grob_set(Some(me), sym!("normal-stems"))?;

    let common = common_refpoint_of_array(&stems, Some(me), Axis::Y);
    let staff_space = staff_symbol_referencer::staff_space(me)?;

    let mut head_extents_array: Vec<Interval> = Vec::new();
    for stem in &stems {
        let mut head_extents = Interval::EMPTY;
        if stem::head_count(stem)? != 0 {
            head_extents = stem::head_positions(stem)?;
            head_extents.widen(1.0);
            head_extents *= staff_space * 0.5;

            // The Y position of the beam could be subtracted, but a
            // constant shift has no influence on the stem directions.
            head_extents.translate(stem.pure_relative_y_coordinate(common, 0, i32::MAX as usize)?);

            if Direction::from_value(stem.get_property_data(sym!("direction"))) != CENTER {
                let stemdir = nonzero(Direction::from_value(stem.get_property(sym!("direction"))?), "Beam::consider_auto_knees")?;
                *head_extents.at_mut(-stemdir) = -stemdir.sign() * f64::INFINITY;
            }
        }
        head_extents_array.push(head_extents);
    }

    let mut max_gap = Interval::EMPTY;
    let mut max_gap_len = 0.0;

    let allowed_regions = IntervalSet::interval_union(head_extents_array.clone()).complement().intervals().to_vec();
    for gap in allowed_regions.iter().rev() {
        // The outer gaps are not knees.
        if gap.at(LEFT).is_infinite() || gap.at(RIGHT).is_infinite() {
            continue;
        }

        if gap.length() >= max_gap_len {
            max_gap_len = gap.length();
            max_gap = *gap;
        }
    }

    let beam_translation = get_beam_translation(me)?;
    let beam_thickness = get_beam_thickness(me)?;
    let beam_count = get_beam_count(me)?;
    let height_of_beams = contract(f64::from(beam_count - 1), beam_translation, beam_thickness / 2.0);
    let threshold = scm_to_double(scm)? + height_of_beams;

    if max_gap_len > threshold {
        for (j, stem) in stems.iter().enumerate() {
            let mut head_extents = head_extents_array[j];

            let d = if head_extents.center() < max_gap.center() { UP } else { DOWN };

            stem.set_property(sym!("direction"), d.to_value())?;

            head_extents.intersect(max_gap);
            if !(head_extents.is_empty() || head_extents.length() < 1e-6) {
                return error::misc(
                    "Beam::consider_auto_knees",
                    "GNU LilyPond fails the assertion `head_extents.is_empty () || head_extents.length () < 1e-6'",
                    &[],
                );
            }
        }
    }
    Ok(())
}

/// `Beam::calc_stem_shorten`, the Scheme callback `ly:beam::calc-stem-shorten`.
pub fn calc_stem_shorten(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_stem_shorten", 1, smob, "Grob")?;

    // Shortening looks silly for cross-staff beams.
    if to_bool(me.get_property(sym!("knee"))?) {
        return Ok(Value::int(0));
    }

    let forced_fraction = forced_stem_count(me)? as f64 / normal_stem_count(me)? as f64;

    let beam_count = get_beam_count(me)?;

    let shorten_list = me.get_property(sym!("beamed-stem-shorten"))?;
    if shorten_list.is_nil() {
        return Ok(Value::int(0));
    }

    let staff_space = staff_symbol_referencer::staff_space(me)?;

    let shorten_elt = robust_list_ref(beam_count - 1, shorten_list)?;
    let mut shorten = scm_to_double(shorten_elt)? * staff_space;

    shorten *= forced_fraction;

    if shorten != 0.0 {
        return Ok(Value::real(shorten));
    }

    Ok(Value::real(0.0))
}

/// `Beam::quanting`, the Scheme callback `ly:beam::quanting`.
pub fn quanting(smob: Value, ys_scm: Value, align_broken_intos: Value) -> R {
    let me = assert_smob::<Grob>("quanting", 1, smob, "Grob")?;
    let ys = drul_or(ys_scm, Drul::new(f64::INFINITY, f64::NEG_INFINITY));
    let cbs = to_bool(align_broken_intos);

    let problem = BeamScoringProblem::new(me, ys, cbs)?;
    let ys = problem.solve()?;

    Ok(drul_to_value(ys))
}

/// `Beam::calc_stem_y`: where the stem `stem` ends, given the Y positions
/// `pos` of the beam at `xl` and `xr`.  The Y position is relative to the
/// stem.  For French beaming, the amount by which the stem is shortened is
/// returned as well.  `common` holds the reference points for both axes.
#[allow(clippy::too_many_arguments)]
pub fn calc_stem_y(
    me: &'static Grob,
    stem: &'static Grob,
    common: [Option<&'static Grob>; 2],
    xl: f64,
    xr: f64,
    feather_dir: Direction,
    pos: Interval,
    french_count: i32,
) -> R<BeamStemEnd> {
    let beam_translation = get_beam_translation(me)?;
    let stem_dir = get_grob_direction(stem)?;

    let dx = xr - xl;
    let relx = if dx != 0.0 { (stem.relative_coordinate(common[Axis::X as usize], Axis::X)? - xl) / dx } else { 0.0 };
    let xdir = contract_mul_sub(2.0, relx, 1.0);

    let mut stem_y = pos.linear_combination(xdir);

    let mut beam_slice = stem::beam_multiplicity(stem)?;
    if beam_slice.is_empty() {
        beam_slice = Slice::new(0, 0);
    }
    let beam_multiplicity = Interval::new(f64::from(beam_slice.at(LEFT)), f64::from(beam_slice.at(RIGHT)));

    // feather dir = 1 , relx 0->1 : factor 0 -> 1
    // feather dir = 0 , relx 0->1 : factor 1 -> 1
    // feather dir = -1, relx 0->1 : factor 1 -> 0
    let mut feather_factor = 1.0;
    if feather_dir > CENTER {
        feather_factor = relx;
    } else if feather_dir < CENTER {
        feather_factor = 1.0 - relx;
    }

    stem_y = contract(feather_factor * beam_translation, beam_multiplicity.at(nonzero(stem_dir, "Beam::calc_stem_y")?), stem_y);
    let id = me.relative_coordinate(common[Axis::Y as usize], Axis::Y)? - stem.relative_coordinate(common[Axis::Y as usize], Axis::Y)?;

    Ok(BeamStemEnd {
        stem_y: stem_y + id,
        // The shortening of the stem for French beaming.
        french_beaming_stem_adjustment: f64::from(french_count) * beam_translation * feather_factor,
    })
}

/// `Beam::set_stem_lengths`, the Scheme callback `ly:beam::set-stem-lengths`.
///
/// Hmm.  At this time, beam position and slope are determined.  Maybe
/// stem directions and lengths should be set relative to the chord's
/// position of the beam.
pub fn set_stem_lengths(smob: Value) -> R {
    let me = assert_smob::<Grob>("set_stem_lengths", 1, smob, "Grob")?;

    // Trigger callbacks.
    me.get_property(sym!("direction"))?;
    me.get_property(sym!("beaming"))?;

    let posns = me.get_property(sym!("positions"))?;

    let stems = extract_grob_set(Some(me), sym!("stems"))?;
    if stems.is_empty() {
        return Ok(posns);
    }

    let common = [common_refpoint_of_array(&stems, Some(me), Axis::X), common_refpoint_of_array(&stems, Some(me), Axis::Y)];

    let staff_space = staff_symbol_referencer::staff_space(me)?;
    let pos = {
        let mut p = drul_or(posns, Drul::new(0.0, 0.0));
        scale_drul(&mut p, staff_space);
        Interval::new(p[LEFT], p[RIGHT])
    };

    let mut gap = false;
    let mut thick = 0.0;
    if me.get_property_int(sym!("gap-count"), 0)? != 0 {
        gap = true;
        thick = get_beam_thickness(me)?;
    }

    let x_span = me.get_property_interval(sym!("X-positions"), Interval::new(0.0, 0.0))?;
    let feather_dir = Direction::from_value(me.get_property(sym!("grow-direction"))?);

    for s in stems {
        let french = to_bool(s.get_property(sym!("french-beaming"))?);
        let mut french_count = 0;
        if french {
            // The number of beams by which the stem is shortened in French
            // beaming: the intersection of the left and right beaming.
            let beaming = s.get_property(sym!("beaming"))?;
            let mut le = int_list_to_slice(beaming.car()?);
            let ri = int_list_to_slice(beaming.cdr()?);
            le.intersect(ri);
            french_count = le.length();
        }
        let stem_end = calc_stem_y(me, s, common, x_span.at(LEFT), x_span.at(RIGHT), feather_dir, pos, french_count)?;
        let mut stem_y = stem_end.stem_y;
        let fb_stem_adjustment = stem_end.french_beaming_stem_adjustment;
        // Make the stems go up to the end of the beam.  This does not
        // matter for normal beams, but tremolo beams look silly otherwise.
        if gap && !stem::is_invisible(s)? {
            stem_y = contract(thick * 0.5, get_grob_direction(s)?.sign(), stem_y);
        }

        // Invisible stems get positions too, so that tuplet brackets have
        // a reference point for sloping.
        stem::set_stem_positions(s, 2.0 * stem_y / staff_space, 2.0 * fb_stem_adjustment / staff_space)?;
    }

    Ok(posns)
}

/// `Beam::set_beaming`: `static void set_beaming (Grob *, Beaming_pattern const *)`
pub fn set_beaming(me: &'static Grob, beaming: &BeamingPattern) -> R<()> {
    let stems = extract_grob_set(Some(me), sym!("stems"))?;

    for i in 0..stems.len() {
        // Don't overwrite user settings.
        for d in [LEFT, RIGHT] {
            let stem = stems[i];
            let beaming_prop = stem.get_property(sym!("beaming"))?;
            if beaming_prop.is_nil() || index_get_cell(beaming_prop, d)?.is_nil() {
                let mut count = beaming.beamlet_count(i, d);
                if i > 0 && i + 1 < stems.len() && stem::is_invisible(stem)? {
                    count = std::cmp::min(count, beaming.beamlet_count(i, -d));
                }

                if ((i == 0 && d == LEFT) || (i == stems.len() - 1 && d == RIGHT))
                    && stems.len() > 1
                    && to_bool(me.get_property(sym!("clip-edges"))?)
                {
                    count = 0;
                }

                stem::set_beaming(stem, count as i32, d)?;
            }
        }
    }
    Ok(())
}

/// `Beam::forced_stem_count`: `static vsize forced_stem_count (Grob *)`
pub fn forced_stem_count(me: &'static Grob) -> R<usize> {
    let stems = extract_grob_set(Some(me), sym!("normal-stems"))?;

    let mut f = 0;
    for s in stems {
        // Those boundaries could count as half a forced stem, but they
        // count fully for now.
        let defdir = Direction::from_value(s.get_property(sym!("default-direction"))?);

        if stem::chord_start_y(s)?.abs() > 0.1 && defdir != CENTER && get_grob_direction(s)? != defdir {
            f += 1;
        }
    }
    Ok(f)
}

/// `Beam::normal_stem_count`: `static vsize normal_stem_count (Grob *)`
pub fn normal_stem_count(me: &'static Grob) -> R<usize> {
    Ok(extract_grob_set(Some(me), sym!("normal-stems"))?.len())
}

/// `Beam::first_normal_stem`: `static Grob *first_normal_stem (Grob *)`
pub fn first_normal_stem(me: &'static Grob) -> R<Option<&'static Grob>> {
    Ok(extract_grob_set(Some(me), sym!("normal-stems"))?.first().copied())
}

/// `Beam::last_normal_stem`: `static Grob *last_normal_stem (Grob *)`
pub fn last_normal_stem(me: &'static Grob) -> R<Option<&'static Grob>> {
    Ok(extract_grob_set(Some(me), sym!("normal-stems"))?.last().copied())
}

/// `Beam::rest_collision_callback`, the Scheme callback `ly:beam::rest-collision-callback`.
pub fn rest_collision_callback(smob: Value, prev_offset: Value) -> R {
    const SUBR: &str = "Beam::rest_collision_callback";
    let prev_offset = if number::is_number(prev_offset) { prev_offset } else { Value::int(0) };

    let rest = assert_smob::<Grob>("rest_collision_callback", 1, smob, "Grob")?;
    if number::is_number(rest.get_property(sym!("staff-position"))?) {
        return Ok(prev_offset);
    }

    let Some(stem) = Grob::unsmob(rest.get_object(sym!("stem"))?) else { return Ok(prev_offset) };

    let beam = match Grob::unsmob(stem.get_object(sym!("beam"))?) {
        Some(beam) if has_interface(Some(beam), sym!("beam-interface")) && normal_stem_count(beam)? != 0 => beam,
        _ => return Ok(prev_offset),
    };

    let common_y = rest.common_refpoint(Some(beam), Axis::Y);

    let mut pos = drul_or(beam.get_property(sym!("positions"))?, Drul::new(0.0, 0.0));

    for dir in [LEFT, RIGHT] {
        pos[dir] += beam.relative_coordinate(common_y, Axis::Y)?;
    }

    let staff_space = staff_symbol_referencer::staff_space(rest)?;

    scale_drul(&mut pos, staff_space);

    let dy = pos[RIGHT] - pos[LEFT];

    let stems = extract_grob_set(Some(beam), sym!("stems"))?;
    let common = common_refpoint_of_array(&stems, Some(beam), Axis::X);

    let x_span = beam.get_property_interval(sym!("X-positions"), Interval::new(0.0, 0.0))?;
    let x0 = x_span.at(LEFT);
    let dx = x_span.length();
    let slope = if dy != 0.0 && dx != 0.0 { dy / dx } else { 0.0 };

    let d = get_grob_direction(stem)?;
    let stem_y = contract(stem.relative_coordinate(common, Axis::X)? - x0, slope, pos[LEFT]);

    let beam_translation = get_beam_translation(beam)?;
    let beam_thickness = get_beam_thickness(beam)?;

    // TODO upstream: this is not strictly correct for 16th knee beams.
    let beam_count = stem::beam_multiplicity(stem)?.length() + 1;

    let height_of_my_beams = contract(f64::from(beam_count - 1), beam_translation, beam_thickness / 2.0);
    let beam_y = contract_sub_mul(stem_y, d.sign(), height_of_my_beams);

    let offset = to_real(prev_offset, 0.0);
    let mut rest_extent = rest.extent(Some(rest), Axis::Y)?;
    rest_extent.translate(offset + rest.parent_relative(common_y, Axis::Y)?);

    let d = nonzero(d, SUBR)?;
    let rest_dim = rest_extent.at(d);
    let minimum_distance =
        staff_space * (stem.get_property_real(sym!("stemlet-length"), 0.0)? + rest.get_property_real(sym!("minimum-distance"), 0.0)?);

    let mut shift = d.sign() * std_min(d.sign() * (contract_sub_mul(beam_y, d.sign(), minimum_distance) - rest_dim), 0.0);

    shift /= staff_space;

    // Always move discretely by half spaces.
    shift = (shift * 2.0).abs().ceil() / 2.0 * f64::from(sign(shift));

    let mut staff_span = staff_symbol_referencer::staff_span(rest)?;
    staff_span *= staff_space / 2.0;

    // Inside the staff, move by whole spaces.
    if staff_span.contains(contract(staff_space, shift, rest_extent.at(d)))
        || staff_span.contains(contract(staff_space, shift, rest_extent.at(-d)))
    {
        shift = shift.abs().ceil() * f64::from(sign(shift));
    }

    Ok(Value::real(contract(staff_space, shift, offset)))
}

/// `Beam::pure_rest_collision_callback`, the Scheme callback
/// `ly:beam::pure-rest-collision-callback`: estimates the position of a
/// rest under a beam from the average position of its neighbouring heads.
pub fn pure_rest_collision_callback(smob: Value, _start: Value, _end: Value, prev_offset: Value) -> R {
    const SUBR: &str = "Beam::pure_rest_collision_callback";
    let prev_offset = if number::is_number(prev_offset) { prev_offset } else { Value::int(0) };

    let me = assert_smob::<Grob>("pure_rest_collision_callback", 1, smob, "Grob")?;
    let Some(stem) = Grob::unsmob(me.get_object(sym!("stem"))?) else { return Ok(prev_offset) };
    let beam = match Grob::unsmob(stem.get_object(sym!("beam"))?) {
        Some(beam) if normal_stem_count(beam)? != 0 && Direction::is_scm(beam.get_property_data(sym!("direction"))) => beam,
        _ => return Ok(prev_offset),
    };

    let ss = staff_symbol_referencer::staff_space(me)?;

    let stems = extract_grob_set(Some(beam), sym!("stems"))?;
    let mut my_stems: Vec<&'static Grob> = Vec::new();
    let mut idx = None;

    for s in stems {
        if stem::head_count(s)? != 0 || s == stem {
            my_stems.push(s);
        }

        if s == stem {
            idx = Some(my_stems.len() - 1);
        }
    }

    let (left, right) = match idx {
        None => return Ok(prev_offset),
        Some(_) if my_stems.len() == 1 => return Ok(prev_offset),
        Some(0) => (my_stems[1], my_stems[1]),
        Some(idx) if idx == my_stems.len() - 1 => (my_stems[idx - 1], my_stems[idx - 1]),
        Some(idx) => (my_stems[idx - 1], my_stems[idx + 1]),
    };

    // Estimate the closest beam to be four positions away from the heads,
    let beamdir = nonzero(get_grob_direction(beam)?, SUBR)?;
    let mut beam_pos =
        contract(4.0, beamdir.sign(), (stem::head_positions(left)?.at(beamdir) + stem::head_positions(right)?.at(beamdir)) / 2.0); // four staff positions
    // and that the closest beam never crosses the staff centre by more than two positions.
    beam_pos = std_max(-2.0, beam_pos * beamdir.sign()) * beamdir.sign();

    let minimum_distance =
        ss * (stem.get_property_real(sym!("stemlet-length"), 0.0)? + me.get_property_real(sym!("minimum-distance"), 0.0)?);
    let mut offset = contract_sub_mul(beam_pos * ss / 2.0, minimum_distance, beamdir.sign()) - me.extent(Some(me), Axis::Y)?.at(beamdir);
    let previous = to_real(prev_offset, 0.0);

    // Always move by a whole number of staff spaces, always away from the beam.
    offset = contract(std_min(0.0, (offset - previous) / ss * beamdir.sign()).floor() * ss, beamdir.sign(), previous);

    Ok(Value::real(offset))
}

/// `Beam::is_cross_staff`: `static bool is_cross_staff (Grob *)`
pub fn is_cross_staff(me: &'static Grob) -> R<bool> {
    let stems = extract_grob_set(Some(me), sym!("stems"))?;
    let staff_symbol = staff_symbol_referencer::get_staff_symbol(me)?;
    for s in stems {
        if staff_symbol_referencer::get_staff_symbol(s)? != staff_symbol {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `Beam::calc_cross_staff`, the Scheme callback `ly:beam::calc-cross-staff`.
pub fn calc_cross_staff(smob: Value) -> R {
    let Some(me) = Grob::unsmob(smob) else { return null_dereference("Beam::calc_cross_staff", "an argument that is not a grob") };
    Ok(Value::bool(is_cross_staff(me)?))
}

/// `Beam::get_direction_beam_count`: `static int get_direction_beam_count (Grob *me, Direction d)`
pub fn get_direction_beam_count(me: &'static Grob, d: Direction) -> R<i32> {
    let stems = extract_grob_set(Some(me), sym!("stems"))?;
    let mut bc = 0;

    for stem in stems.iter().rev() {
        // Should invisible stems be taken into account?
        if get_grob_direction(stem)? == d {
            bc = std::cmp::max(bc, stem::beam_multiplicity(stem)?.length() + 1);
        }
    }

    Ok(bc)
}

/// `Beam::set_stemlens`: declared in beam.hh, but defined nowhere upstream.
pub fn set_stemlens(me: &'static Grob) -> R<()> {
    let _ = me;
    unported("Beam::set_stemlens")
}

/// `Beam::connect_beams`: declared in beam.hh, but defined nowhere upstream.
pub fn connect_beams(me: &'static Grob) -> R<()> {
    let _ = me;
    unported("Beam::connect_beams")
}

/// `Beam::set_stem_shorten`: declared in beam.hh, but defined nowhere upstream.
pub fn set_stem_shorten(me: &'static Grob) -> R<()> {
    let _ = me;
    unported("Beam::set_stem_shorten")
}

pub(crate) fn init() {
    prim!("ly:beam::rest-collision-callback", 1, 1, false, |a| rest_collision_callback(
        a[0],
        a.get(1).copied().unwrap_or(Value::UNDEFINED)
    ));
    prim!("ly:beam::pure-rest-collision-callback", 3, 1, false, |a| pure_rest_collision_callback(
        a[0],
        a[1],
        a[2],
        a.get(3).copied().unwrap_or(Value::UNDEFINED)
    ));
    prim!("ly:beam::print", 1, 0, false, |a| print(a[0]));
    prim!("ly:beam::calc-beaming", 1, 0, false, |a| calc_beaming(a[0]));
    prim!("ly:beam::calc-stem-shorten", 1, 0, false, |a| calc_stem_shorten(a[0]));
    prim!("ly:beam::calc-direction", 1, 0, false, |a| calc_direction(a[0]));
    prim!("ly:beam::calc-normal-stems", 1, 0, false, |a| calc_normal_stems(a[0]));
    prim!("ly:beam::set-stem-lengths", 1, 0, false, |a| set_stem_lengths(a[0]));
    prim!("ly:beam::calc-cross-staff", 1, 0, false, |a| calc_cross_staff(a[0]));
    prim!("ly:beam::tremolo-springs-and-rods", 1, 0, false, |a| tremolo_springs_and_rods(a[0]));
    prim!("ly:beam::calc-beam-segments", 1, 0, false, |a| calc_beam_segments(a[0]));
    prim!("ly:beam::quanting", 3, 0, false, |a| quanting(a[0], a[1], a[2]));
    prim!("ly:beam::calc-x-positions", 1, 0, false, |a| calc_x_positions(a[0]));
}
