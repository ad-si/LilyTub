//! The spacing spanner: generates the springs and rods between the columns
//! of a score, and places the columns that take no part in the spacing
//! problem (lily/spacing-spanner.cc, lily/spacing-basic.cc,
//! lily/spacing-determine-loose-columns.cc, lily/spacing-loose-columns.cc;
//! lily/include/spacing-spanner.hh).
//!
//! `Spacing_spanner::default_bar_spacing` and
//! `Spacing_spanner::effective_shortest_duration` are declared in the
//! header, but defined nowhere upstream.

use lilytub_scheme::{R, Value, error, prim, sym};

use crate::grob::{ColumnXPositions, VPOS, extract_grob_set, get_root_system, has_interface, robust_relative_extent};
use crate::layout::prelude::*;
use crate::layout::rod::Rod;
use crate::layout::spacing_interface::{self, null_dereference};
use crate::layout::spacing_options::SpacingOptions;
use crate::layout::{break_align_interface, note_spacing, separation_item, spaceable_grob, staff_spacing};
use crate::misc::contract;
use crate::scm::is_rational;
use crate::spring::{max, merge_springs};

/// `std::min`: the result is `a` if either is NaN.
fn min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

// ---- lily/spacing-spanner.cc ---------------------------------------------------------------

/// `Spacing_spanner::get_columns`: the used columns the spanner covers.
pub fn get_columns(me: Spanner) -> R<Vec<PaperColumn>> {
    let Some(l_bound) = me.get_bound(LEFT)?.and_then(|b| b.grob().as_paper_column()) else {
        warn::programming_error("spanner's left bound is not a paper column", "");
        return Ok(Vec::new());
    };
    let Some(r_bound) = me.get_bound(RIGHT)?.and_then(|b| b.grob().as_paper_column()) else {
        warn::programming_error("spanner's right bound is not a paper column", "");
        return Ok(Vec::new());
    };
    let Some(root) = get_root_system(me.grob()) else {
        return null_dereference("Spacing_spanner::get_columns", "a spacing spanner whose Y ancestors do not end in a system");
    };
    root.used_columns_in_range(l_bound.get_rank(), r_bound.get_rank() + 1)
}

/// `Spacing_spanner::set_springs`, the Scheme callback `ly:spacing-spanner::set-springs`.
pub fn set_springs(smob: Value) -> R {
    // Upstream uses the spanner unchecked.
    let Some(me) = Spanner::unsmob(smob) else { return type_error("set_springs", 1, smob, "Spanner") };

    let mut options = SpacingOptions::new();
    options.init_from_grob(me.grob())?;
    let mut cols = get_columns(me)?;
    set_explicit_neighbor_columns(&cols)?;

    prune_loose_columns(me.grob(), &mut cols, &options)?;
    set_implicit_neighbor_columns(&cols)?;
    generate_springs(me.grob(), &cols, &options)?;

    Ok(Value::UNSPECIFIED)
}

/// `Spacing_spanner::calc_common_shortest_duration`, the Scheme callback
/// `ly:spacing-spanner::calc-common-shortest-duration`: the shortest
/// note that is also common in the piece, i.e. the most frequent among
/// the shortest notes of each measure.
pub fn calc_common_shortest_duration(grob: Value) -> R {
    // Upstream uses the spanner unchecked.
    let Some(me) = Spanner::unsmob(grob) else { return type_error("calc_common_shortest_duration", 1, grob, "Spanner") };

    let cols = get_columns(me)?;

    // Ascending in duration.
    let mut durations: Vec<Rational> = Vec::new();
    let mut counts: Vec<i32> = Vec::new();

    let mut shortest_in_measure = Rational::INFINITY;

    for col in &cols {
        let col = col.grob();
        if PaperColumn::is_musical(col)? {
            let when = col.get_property(sym!("when"))?;

            // Grace notes are ignored for the shortest notes.
            if let Some(when) = when.downcast::<Moment>()
                && !when.grace_part.is_zero()
            {
                continue;
            }

            let st = col.get_property(sym!("shortest-starter-duration"))?;
            let this_shortest = if is_rational(st) { to_rational(st) } else { Rational::INFINITY };
            if this_shortest < shortest_in_measure {
                shortest_in_measure = this_shortest;
            }
        } else if !shortest_in_measure.is_infinite() && PaperColumn::is_breakable(col)? {
            let mut j = 0;
            while j < durations.len() {
                if durations[j] > shortest_in_measure {
                    counts.insert(j, 1);
                    durations.insert(j, shortest_in_measure);
                    break;
                } else if durations[j] == shortest_in_measure {
                    counts[j] += 1;
                    break;
                }
                j += 1;
            }

            if durations.len() == j {
                durations.push(shortest_in_measure);
                counts.push(1);
            }

            shortest_in_measure = Rational::INFINITY;
        }
    }

    let mut max_idx = VPOS;
    let mut max_count = 0;
    for i in (0..durations.len()).rev() {
        if counts[i] >= max_count {
            max_idx = i;
            max_count = counts[i];
        }
    }

    let bsd = me.get_property(sym!("base-shortest-duration"))?;
    let mut d = Rational::new(1, 8);
    if let Some(m) = bsd.downcast::<Moment>() {
        d = m.main_part;
    }

    if max_idx != VPOS && durations[max_idx] < d {
        d = durations[max_idx];
    }

    Ok(Moment::from_main(d).to_value())
}

/// `Spacing_spanner::generate_pair_spacing`.
pub fn generate_pair_spacing(
    me: &'static Grob,
    left_col: PaperColumn,
    right_col: PaperColumn,
    after_right_col: Option<PaperColumn>,
    options: &SpacingOptions,
) -> R<()> {
    if PaperColumn::is_musical(left_col.grob())? {
        let mut floating_right = None;
        if !PaperColumn::is_musical(right_col.grob())?
            && (options.float_nonmusical_columns || right_col.get_property_bool(sym!("maybe-loose"))?)
            && let Some(after_right_col) = after_right_col
            && PaperColumn::is_musical(after_right_col.grob())?
        {
            floating_right = Some(after_right_col);
        }
        if let Some(after_right_col) = floating_right {
            // Upstream: "should generate rods to prevent collisions".
            musical_column_spacing(me, left_col, after_right_col, options)?;
            right_col.set_object(sym!("between-cols"), Value::cons(left_col.self_scm(), after_right_col.self_scm()));
        } else {
            musical_column_spacing(me, left_col, right_col, options)?;
        }

        if let Some(rb) = right_col.find_prebroken_piece(LEFT) {
            musical_column_spacing(me, left_col, rb, options)?;
        }
    } else {
        // That the right part is broken as well is rather rare, but it is
        // possible, e.g. with a single empty measure, or if one staff
        // finishes a tad earlier than the rest.
        let lb = left_col.item().find_prebroken_piece(RIGHT);
        let rb = right_col.item().find_prebroken_piece(LEFT);

        breakable_column_spacing(me, left_col.item(), right_col.item(), options)?;

        if let Some(lb) = lb {
            breakable_column_spacing(me, lb, right_col.item(), options)?;
        }

        if let Some(rb) = rb {
            breakable_column_spacing(me, left_col.item(), rb, options)?;
        }

        if let (Some(lb), Some(rb)) = (lb, rb) {
            breakable_column_spacing(me, lb, rb, options)?;
        }
    }
    Ok(())
}

fn set_column_rods(cols: &[PaperColumn], padding: f64) -> R<()> {
    // distances[i] is the distance between cols[i-1] and cols[i], and
    // overhangs[j] the amount by which cols[0 thru j] extend beyond
    // cols[j] when each column is placed as far to the left as possible.
    let mut distances = vec![0.0; cols.len()];
    let mut overhangs = vec![0.0; cols.len()];

    for i in 0..cols.len() {
        let r = cols[i];
        let rb = r.item().find_prebroken_piece(LEFT);

        if separation_item::is_empty(r.grob())? {
            let rb_is_empty = match rb {
                Some(rb) => separation_item::is_empty(rb.grob())?,
                None => true,
            };
            if rb_is_empty {
                continue;
            }
        }

        let skyp_scm = r.get_property(sym!("horizontal-skylines"))?;
        let skyp_ok = SkylinePair::is_scm(skyp_scm);
        let skyp = SkylinePair::from_value(skyp_scm)?;
        overhangs[i] = if skyp_ok { skyp[RIGHT].max_height() } else { 0.0 };

        if i == 0 {
            continue;
        }

        // min rather than max, because stickout will be negative if the
        // right-hand column sticks out a lot to the left.
        let stickout = min(
            if skyp_ok { skyp[LEFT].max_height() } else { 0.0 },
            separation_item::conditional_skyline(r.grob(), cols[i - 1].grob())?.max_height(),
        );

        let mut prev_distances = 0.0;

        // This inner loop is potentially quadratic.  But it only goes on
        // as long as there is a rod to insert, so it usually runs a
        // constant number of times per iteration of the outer loop.
        let mut j = i;
        while j > 0 {
            j -= 1;
            // cols[0 thru j] cannot reach cols[i]
            if overhangs[j] + padding <= prev_distances + distances[i] + stickout {
                break;
            }

            let l = cols[j];
            let lb = l.item().find_prebroken_piece(RIGHT);

            let mut dist = separation_item::set_distance(l.item(), r.item(), padding)?;
            distances[i] = max(distances[i], dist - prev_distances);

            if let Some(lb) = lb {
                dist = separation_item::set_distance(lb, r.item(), padding)?;
                // The left-broken version might reach more columns to the
                // right than the unbroken version, by extending farther
                // and/or nesting more closely.  Check this the first time
                // each lb is seen.
                if j == i - 1 {
                    overhangs[j] = max(overhangs[j], lb.extent(Some(lb.grob()), Axis::X)?.at(RIGHT) + distances[i] - dist);
                }
            }
            if let Some(rb) = rb {
                separation_item::set_distance(l.item(), rb, padding)?;
            }
            if let (Some(lb), Some(rb)) = (lb, rb) {
                separation_item::set_distance(lb, rb, padding)?;
            }

            prev_distances += distances[j];
        }
        overhangs[i] = max(overhangs[i], overhangs[i - 1] - distances[i]);
    }
    Ok(())
}

/// `Spacing_spanner::generate_springs`.
pub fn generate_springs(me: &'static Grob, cols: &[PaperColumn], options: &SpacingOptions) -> R<()> {
    // Upstream reads the first element of the vector unchecked.
    let Some(&first) = cols.first() else { return null_dereference("Spacing_spanner::generate_springs", "a score without columns") };
    let mut prev = first;
    for i in 1..cols.len() {
        let col = cols[i];
        let next = cols.get(i + 1).copied();

        generate_pair_spacing(me, prev, col, next, options)?;

        prev = col;
    }

    let padding = prev.get_property_real(sym!("padding"), 0.1)?;
    set_column_rods(cols, padding)
}

/// `Spacing_spanner::musical_column_spacing`: generates the spring
/// between the musical column `left_col` and `right_col`.
pub fn musical_column_spacing(me: &'static Grob, left_col: PaperColumn, right_col: PaperColumn, options: &SpacingOptions) -> R<()> {
    let mut spring = note_spacing(Some(me), left_col, right_col, options)?;

    if options.stretch_uniformly {
        spring.set_min_distance(0.0);
        spring.set_default_strength();
    } else {
        let mut springs = Vec::new();
        let wishes = extract_grob_set(Some(left_col.grob()), sym!("spacing-wishes"))?;

        for wish in wishes {
            // This should not really happen, but the ancient music code
            // messes up the spacing code.
            if spacing_interface::left_column(wish)? != Some(left_col) {
                continue;
            }

            let right_items = extract_grob_set(Some(wish), sym!("right-items"))?;
            let mut found_matching_column = false;
            for right_item in right_items {
                if let Some(it) = right_item.as_item()
                    && (Some(right_col) == it.get_column() || right_col.original() == it.get_column())
                {
                    found_matching_column = true;
                }
            }

            // This is probably a waste of time in the case of polyphonic music.
            if found_matching_column && has_interface(Some(wish), sym!("note-spacing-interface")) {
                let mut inc = options.increment;
                let gsp = Grob::unsmob(left_col.get_object(sym!("grace-spacing"))?);
                if let Some(gsp) = gsp
                    && !PaperColumn::when_mom(left_col.grob())?.grace_part.is_zero()
                {
                    let mut grace_opts = SpacingOptions::new();
                    grace_opts.init_from_grob(gsp)?;
                    inc = grace_opts.increment;
                }
                springs.push(note_spacing::get_spacing(wish, right_col.item(), spring, inc)?);
            }
        }

        if springs.is_empty() {
            if PaperColumn::is_musical(right_col.grob())? {
                // Without spacing wishes this probably is polyphonic
                // spacing of hemiolas: the minimum distance should be 0.
                spring.set_min_distance(0.0);
            }
        } else {
            spring = merge_springs(&springs);
        }
    }

    if !PaperColumn::when_mom(right_col.grob())?.grace_part.is_zero() && PaperColumn::when_mom(left_col.grob())?.grace_part.is_zero() {
        // Upstream: "Ugh. 0.8 is arbitrary."
        spring *= 0.8;
    }

    if options.packed {
        // In packed mode, notes are packed as tight as possible.  This
        // makes sense mostly in combination with ragged-right mode: the
        // notes are then printed at minimum distance.  Things are not
        // packed quite as tightly as possible: the next column may not
        // begin before this one ends.
        //
        // Upstream marks the ligature exception as a dirty hack: the
        // right thing would be to always include the extent of the
        // column, but the ligature engravers leave empty columns behind,
        // whose extent includes note heads that are not there.
        if PaperColumn::is_extraneous_column_from_ligature(left_col.grob())? {
            spring.set_ideal_distance(spring.min_distance());
        } else {
            spring.set_ideal_distance(max(left_col.extent(Some(left_col.grob()), Axis::X)?.at(RIGHT), spring.min_distance()));
        }

        spring.set_inverse_stretch_strength(1.0);
    }

    spaceable_grob::add_spring(left_col.grob(), right_col.grob(), spring)
}

/// `Spacing_spanner::fills_measure`: whether `col` fills the whole measure.
pub fn fills_measure(me: &'static Grob, left: Item, col: Item) -> R<bool> {
    const FUNCTION: &str = "Spacing_spanner::fills_measure";
    let Some(sys) = get_root_system(me) else {
        return null_dereference(FUNCTION, "a spacing spanner whose Y ancestors do not end in a system");
    };
    let Some(column) = col.get_column() else { return null_dereference(FUNCTION, "an item that is in no column") };
    let Some(next) = sys.column(column.get_rank() + 1)? else { return Ok(false) };

    if PaperColumn::is_musical(next.grob())?
        || PaperColumn::is_musical(left.grob())?
        || !PaperColumn::is_musical(col.grob())?
        || !PaperColumn::is_used(next.grob())?
    {
        return Ok(false);
    }

    let dt = PaperColumn::when_mom(next.grob())? - PaperColumn::when_mom(col.grob())?;

    let len = left.get_property(sym!("measure-length"))?;
    let Some(len) = len.downcast::<Moment>() else { return Ok(false) };

    // The measure length is not checked exactly, since ending measures
    // are often shortened due to pickups.
    Ok(dt.main_part > len.main_part / Rational::from_int(2) && (next.is_broken() || next.break_status_dir() != CENTER))
}

/// `Spacing_spanner::breakable_column_spacing`: reads hints from `l` and
/// generates the spring from it to `r`.
pub fn breakable_column_spacing(me: &'static Grob, l: Item, r: Item, options: &SpacingOptions) -> R<()> {
    let mut springs = Vec::new();
    let mut spring;

    let mut full_measure_space = 0.0;
    if PaperColumn::is_musical(r.grob())? && l.break_status_dir() == CENTER && fills_measure(me, l, r)? {
        full_measure_space = l.get_property_real(sym!("full-measure-extra-space"), 1.0)?;
    }

    let dt = PaperColumn::when_mom(r.grob())? - PaperColumn::when_mom(l.grob())?;

    if dt == Moment::ZERO {
        let wishes = extract_grob_set(Some(l.grob()), sym!("spacing-wishes"))?;

        for wish in wishes {
            let Some(spacing_grob) = wish.as_item() else { continue };

            if !has_interface(Some(spacing_grob.grob()), sym!("staff-spacing-interface")) {
                continue;
            }

            // The column of the left one should be right, due to the
            // automatic pointer munging.  Upstream asserts it.
            if spacing_grob.get_column().map(PaperColumn::item) != Some(l) {
                return error::misc("Spacing_spanner::breakable_column_spacing", "assertion failed: spacing_grob->get_column () == l", &[]);
            }

            springs.push(staff_spacing::get_spacing(spacing_grob.grob(), r.grob(), full_measure_space)?);
        }
    }

    if springs.is_empty() {
        spring = standard_breakable_column_spacing(Some(me), l, r, options)?;
    } else {
        spring = merge_springs(&springs);
    }

    if !PaperColumn::when_mom(r.grob())?.grace_part.is_zero() {
        // Correct for grace notes.  Upstream: "Ugh. The 0.8 is arbitrary."
        spring *= 0.8;
    }

    if options.stretch_uniformly && l.break_status_dir() != RIGHT {
        spring.set_min_distance(0.0);
        spring.set_default_strength();
    }

    spaceable_grob::add_spring(l.grob(), r.grob(), spring)
}

// ---- lily/spacing-basic.cc -----------------------------------------------------------------
//
// LilyPond spaces by taking a simple-minded spacing algorithm, and adding
// subtle adjustments to that.  These are the simple-minded routines.

/// `Spacing_spanner::standard_breakable_column_spacing`: the
/// one-size-fits-all spacing, which does not take the spacing wishes
/// from one column to the next into account.  `me` is only used between
/// two breakable columns; upstream is called with a null pointer from
/// `set_loose_columns` for a column without spacing object.
pub fn standard_breakable_column_spacing(me: Option<&'static Grob>, l: Item, r: Item, options: &SpacingOptions) -> R<Spring> {
    let min_dist = max(0.0, PaperColumn::minimum_distance(l.grob(), r.grob())?);

    if PaperColumn::is_breakable(l.grob())? && PaperColumn::is_breakable(r.grob())? {
        let dt = l.get_property(sym!("measure-length"))?;
        let mut mlen = Moment::from_main(Rational::from_int(1));
        if let Some(dt) = dt.downcast::<Moment>() {
            mlen = *dt;
        }

        let Some(me) = me else {
            return null_dereference("Spacing_spanner::standard_breakable_column_spacing", "a column without spacing object");
        };
        let incr = me.get_property_real(sym!("spacing-increment"), 1.0)?;
        let space = incr * (mlen.main_part / options.global_shortest).to_f64() * 0.8;
        let mut spring = Spring::new(min_dist + space, min_dist);

        // By default, the spring would have an inverse stretch strength
        // of space + min_dist.  But stretchability should not scale with
        // min_dist, or else an empty first measure on a line (which has a
        // large min_dist because of the clef) would stretch much more
        // than an empty measure later in the line.
        spring.set_inverse_stretch_strength(space);
        return Ok(spring);
    }

    let dt = PaperColumn::when_mom(r.grob())? - PaperColumn::when_mom(l.grob())?;

    let ideal = if dt == Moment::ZERO {
        // In this case, Staff_spacing should handle the job; using dt
        // when it is 0 is silly.
        min_dist + 0.5
    } else {
        min_dist + options.get_duration_space(dt.main_part)
    };

    Ok(Spring::new(ideal, min_dist))
}

fn get_measure_length(column: PaperColumn) -> R<Moment> {
    let sys = column.get_x_parent();

    let cols = extract_grob_set(sys, sym!("columns"))?;

    let mut col_idx = column.get_rank();

    loop {
        // Upstream reads the array unchecked.
        let Some(col) = cols.get(col_idx) else {
            return null_dereference("get_measure_length", "a column whose rank is not an index into the columns of its parent");
        };
        if let Some(len) = col.get_property(sym!("measure-length"))?.downcast::<Moment>() {
            return Ok(*len);
        }
        if col_idx == 0 {
            break;
        }
        col_idx -= 1;
    }

    Ok(Moment::INFINITY)
}

/// `Spacing_spanner::note_spacing`: the basic spring from `lc` to `rc`,
/// based on duration alone.  `me` is not used.
pub fn note_spacing(_me: Option<&'static Grob>, lc: PaperColumn, rc: PaperColumn, options: &SpacingOptions) -> R<Spring> {
    let spd = lc.get_property(sym!("shortest-playing-duration"))?;
    let mut shortest_playing_len = if is_rational(spd) { to_rational(spd) } else { Rational::ZERO };
    if shortest_playing_len <= Rational::ZERO {
        warn::programming_error(&format!("cannot find a ruling note at: {}", PaperColumn::when_mom(lc.grob())?), "");
        shortest_playing_len = Rational::from_int(1);
    }

    let lwhen = PaperColumn::when_mom(lc.grob())?;
    let rwhen = PaperColumn::when_mom(rc.grob())?;

    let mut delta_t = rwhen - lwhen;

    // When toying with multi-measure rests, it is possible to have a
    // musical column on the left and a non-musical one on the right,
    // spanning several measures.
    {
        let mlen = get_measure_length(lc)?;
        if mlen < delta_t {
            delta_t = mlen;
        }

        // An extra safety measure, such that the length of a
        // multi-measure rest event does not cause havoc.
        if mlen.main_part < shortest_playing_len {
            shortest_playing_len = mlen.main_part;
        }
    }

    let mut ret = Spring::default();
    if !delta_t.main_part.is_zero() && lwhen.grace_part.is_zero() {
        // A spring of length and stiffness based on the controlling duration.
        let len = options.get_duration_space(shortest_playing_len);
        // The canonical note head width.
        let min = options.increment;

        // The portion of that spring proportional to the time between lc and rc.
        let fraction = (delta_t.main_part / shortest_playing_len).to_f64();
        ret = Spring::new(fraction * len, fraction * min);

        // Stretch proportional to the space between canonical bare note heads.
        ret.set_inverse_stretch_strength(fraction * max(0.1, len - min));
    } else if !delta_t.grace_part.is_zero() {
        let grace_spacing = Grob::unsmob(lc.get_object(sym!("grace-spacing"))?);
        if let Some(grace_spacing) = grace_spacing {
            let mut grace_opts = SpacingOptions::new();
            grace_opts.init_from_grob(grace_spacing)?;
            let len = grace_opts.get_duration_space(delta_t.grace_part);
            let min = grace_opts.increment;
            ret = Spring::new(len, min);
            // Grace notes should not stretch very much.
            ret.set_inverse_stretch_strength(grace_opts.increment / 2.0);
        } else {
            // Fall back on the old grace spacing: half that of the shortest note.
            ret = Spring::new(options.get_duration_space(options.global_shortest) / 2.0, options.increment / 2.0);
        }
    }

    Ok(ret)
}

// ---- lily/spacing-determine-loose-columns.cc -------------------------------------------------

/// Whether `col` is fixed to its neighbours by some kind of spacing
/// constraint.  If in doubt, it is not loose: the spacing engine should
/// space for it, risking suboptimal spacing.
fn is_loose_column(l: PaperColumn, col: PaperColumn, r: PaperColumn, options: &SpacingOptions) -> R<bool> {
    if !col.get_property_bool(sym!("allow-loose-spacing"))? {
        return Ok(false);
    }

    if (options.float_nonmusical_columns || options.float_grace_columns) && !PaperColumn::when_mom(col.grob())?.grace_part.is_zero() {
        return Ok(true);
    }

    if PaperColumn::is_musical(col.grob())? {
        return Ok(false);
    }

    // A column without a proper neighbour should really be made loose,
    // but spacing it correctly is more than can be handled currently.
    // This happens when a clef change in one voice falls between two
    // notes of another: the column with the clef is really loose, and
    // should be attached right to the first column, but that is a lot of
    // work for such a borderline case.
    let Some(r_neighbor) = PaperColumn::unsmob(col.get_object(sym!("right-neighbor"))?) else { return Ok(false) };

    let Some(l_neighbor) = PaperColumn::unsmob(col.get_object(sym!("left-neighbor"))?) else { return Ok(false) };

    // A non-empty column (i.e. not \bar "") that is placed nicely in
    // series with its neighbour (i.e. no funny polyphonic stuff) is not
    // made loose.
    if l == l_neighbor && r == r_neighbor && col.extent(Some(col.grob()), Axis::X)?.length() > 0.0 {
        return Ok(false);
    }

    // Only declare loose if the bounds make a little sense.  This means
    // some cases (two isolated, consecutive clef changes) will not be
    // nicely folded.
    let is_sensible =
        |neighbor: PaperColumn| -> R<bool> { Ok(PaperColumn::is_musical(neighbor.grob())? || PaperColumn::is_breakable(neighbor.grob())?) };

    if !is_sensible(l_neighbor)? || !is_sensible(r_neighbor)? {
        return Ok(false);
    }

    // In any case, bar lines are not moved.
    if let Some(break_alignment) = Item::unsmob(col.get_object(sym!("break-alignment"))?) {
        let staff_bar_group = break_align_interface::find_nonempty_break_align_group(break_alignment, sym!("staff-bar"))?;
        if let Some(staff_bar_group) = staff_bar_group
            && staff_bar_group.extent(Some(staff_bar_group), Axis::X)?.length() > 0.0
        {
            return Ok(false);
        }
    }

    Ok(true)
}

/// `Spacing_spanner::set_distances_for_loose_col`: adds the rod that keeps
/// the neighbours of the loose column `c` far enough apart for it.
pub fn set_distances_for_loose_col(me: &'static Grob, c: &'static Grob, next_door: Drul<Option<Item>>, options: &SpacingOptions) -> R<()> {
    const FUNCTION: &str = "Spacing_spanner::set_distances_for_loose_col";
    let mut dists: Drul<f64> = Drul::new(0.0, 0.0);

    for d in [LEFT, RIGHT] {
        let lc = if d == LEFT { next_door[LEFT].map(Item::grob) } else { Some(c) }.and_then(Grob::as_paper_column);
        let rc = if d == LEFT { Some(c) } else { next_door[RIGHT].map(Item::grob) }.and_then(Grob::as_paper_column);

        let wishes = extract_grob_set(lc.map(PaperColumn::grob), sym!("spacing-wishes"))?;
        for sp in wishes.into_iter().rev() {
            if spacing_interface::left_column(sp)? != lc || spacing_interface::right_column(sp)? != rc {
                continue;
            }

            if has_interface(Some(sp), sym!("note-spacing-interface")) {
                // The note spacing should be taken from the musical columns.
                let (Some(lc), Some(rc)) = (lc, rc) else { return null_dereference(FUNCTION, "a neighbor that is not a paper column") };
                let base = note_spacing(Some(me), lc, rc, options)?;
                let spring = note_spacing::get_spacing(sp, rc.item(), base, options.increment)?;

                dists[d] = max(dists[d], spring.min_distance());
            } else if has_interface(Some(sp), sym!("staff-spacing-interface")) {
                let Some(rc) = rc else { return null_dereference(FUNCTION, "a neighbor that is not a paper column") };
                let spring = staff_spacing::get_spacing(sp, rc.grob(), 0.0)?;

                dists[d] = max(dists[d], spring.min_distance());
            } else {
                warn::programming_error("Subversive spacing wish", "");
            }
        }
    }

    let mut r = Rod::new();
    r.distance = dists[LEFT] + dists[RIGHT];
    r.item_drul = next_door;

    r.add_to_cols()
}

/// `Spacing_spanner::prune_loose_columns`: removes the columns that are
/// not tightly fitting from `cols`, and sets `between-cols` of each to the
/// columns it is in between.
pub fn prune_loose_columns(me: &'static Grob, cols: &mut Vec<PaperColumn>, options: &SpacingOptions) -> R<()> {
    // Upstream compacts the vector in place with a read and a write
    // pointer; the columns it reads are always the original ones.
    let mut kept = Vec::with_capacity(cols.len());
    let mut lastcol: Option<PaperColumn> = None;
    for rp in 0..cols.len() {
        let c = cols[rp];
        let next = cols.get(rp + 1).copied();

        let mut loose = match (lastcol, next) {
            (Some(lastcol), Some(next)) => is_loose_column(lastcol, c, next, options)?,
            _ => false,
        };

        // Breakable columns never get pruned; even if they are loose,
        // their broken pieces are not.  They are marked, however, so that
        // the spacing can take their mid-line looseness into account.
        if loose && PaperColumn::is_breakable(c.grob())? {
            loose = false;
            c.set_property(sym!("maybe-loose"), Value::TRUE)?;
        }
        // Unbreakable columns which only contain page labels never get
        // pruned either, or the labels would be lost before the system
        // can collect them: these columns are marked too.
        if !loose && !PaperColumn::is_breakable(c.grob())? && c.get_property(sym!("labels"))?.is_pair() {
            let elts = extract_grob_set(Some(c.grob()), sym!("elements"))?;
            if elts.is_empty() {
                c.set_property(sym!("maybe-loose"), Value::TRUE)?;
            }
        }

        if loose {
            let right_neighbor = Grob::unsmob(c.get_object(sym!("right-neighbor"))?);
            let left_neighbor = Grob::unsmob(c.get_object(sym!("left-neighbor"))?);

            // Either object can be missing if the score ends prematurely.
            match (left_neighbor, right_neighbor) {
                (Some(left_neighbor), Some(right_neighbor)) => {
                    c.set_object(sym!("between-cols"), Value::cons(left_neighbor.self_scm(), right_neighbor.self_scm()));

                    // Set distance constraints for loose columns.
                    let next_door = Drul::new(left_neighbor.as_item(), right_neighbor.as_item());

                    set_distances_for_loose_col(me, c.grob(), next_door, options)?;
                }
                _ => {
                    c.programming_error("Cannot determine neighbors for floating column.");
                    // A loose column has a column on either side.
                    let (Some(lastcol), Some(next)) = (lastcol, next) else { unreachable!("a loose column is neither first nor last") };
                    c.set_object(sym!("between-cols"), Value::cons(lastcol.self_scm(), next.self_scm()));
                }
            }
        } else {
            kept.push(c);
        }

        lastcol = Some(c);
    }

    *cols = kept;
    Ok(())
}

/// `Spacing_spanner::set_explicit_neighbor_columns`: sets the neighbouring
/// columns that the `spacing-wishes` determine.
pub fn set_explicit_neighbor_columns(cols: &[PaperColumn]) -> R<()> {
    const FUNCTION: &str = "Spacing_spanner::set_explicit_neighbor_columns";
    for col in cols {
        let wishes = extract_grob_set(Some(col.grob()), sym!("spacing-wishes"))?;
        for wish in wishes.iter().rev() {
            let Some(left_col) = wish.as_item().and_then(Item::get_column) else {
                return null_dereference(FUNCTION, "a spacing wish that is in no column");
            };
            let left_rank = left_col.get_rank();
            let mut min_right_rank = i32::MAX as usize;

            let right_items = extract_grob_set(Some(wish), sym!("right-items"))?;
            for right_item in right_items.iter().rev() {
                let Some(right_col) = right_item.as_item().and_then(Item::get_column) else {
                    return null_dereference(FUNCTION, "a right item that is in no column");
                };
                let right_rank = right_col.get_rank();

                if right_rank < min_right_rank {
                    left_col.set_object(sym!("right-neighbor"), right_col.self_scm());
                    min_right_rank = right_rank;
                }

                let old_left_neighbor = PaperColumn::unsmob(right_col.get_object(sym!("left-neighbor"))?);
                if old_left_neighbor.is_none_or(|old| left_rank > old.get_rank()) {
                    right_col.set_object(sym!("left-neighbor"), left_col.self_scm());
                }
            }
        }
    }
    Ok(())
}

/// `Spacing_spanner::set_implicit_neighbor_columns`: sets the neighbours
/// of the columns that have none yet; only of musical columns and of
/// breakable non-musical ones.
pub fn set_implicit_neighbor_columns(cols: &[PaperColumn]) -> R<()> {
    for i in 0..cols.len() {
        let it = cols[i];
        if !PaperColumn::is_breakable(it.grob())? && !PaperColumn::is_musical(it.grob())? {
            continue;
        }

        if i > 0 && Grob::unsmob(it.get_object(sym!("left-neighbor"))?).is_none() {
            it.set_object(sym!("left-neighbor"), cols[i - 1].self_scm());
        }
        if i + 1 < cols.len() && Grob::unsmob(it.get_object(sym!("right-neighbor"))?).is_none() {
            it.set_object(sym!("right-neighbor"), cols[i + 1].self_scm());
        }
    }
    Ok(())
}

// ---- lily/spacing-loose-columns.cc -----------------------------------------------------------

/// `set_loose_columns`: drapes the loose columns of `posns` around the
/// columns given in their `between-cols`.
pub fn set_loose_columns(which: System, posns: &ColumnXPositions) -> R<()> {
    const FUNCTION: &str = "set_loose_columns";
    let loose_col_count = posns.loose_cols.len();
    if loose_col_count == 0 {
        return Ok(());
    }

    for col in &posns.loose_cols {
        col.set_system(Some(which));
    }

    for &loose_col in &posns.loose_cols {
        let mut loose = loose_col;

        let mut left: Option<PaperColumn> = None;
        let mut right: Option<PaperColumn> = None;

        let mut clique: Vec<PaperColumn> = Vec::new();
        loop {
            let between = loose.get_object(sym!("between-cols"))?;
            let Some(between) = between.as_pair() else { break };

            // If the line was broken at one of the loose columns, the
            // clique is split at that column.
            if loose.get_system().is_none() {
                break;
            }

            let le = PaperColumn::unsmob(between.car());
            let re = PaperColumn::unsmob(between.cdr());

            let (Some(le), Some(re)) = (le, re) else { break };

            if left.is_none() {
                let mut l = le;
                if l.get_system().is_none() {
                    // Upstream stores the null pointer and fails when it
                    // measures from the left end of the clique.
                    let Some(piece) = l.find_prebroken_piece(RIGHT) else {
                        return null_dereference(FUNCTION, "a column left of a loose column that is neither on the line nor broken");
                    };
                    l = piece;
                }
                left = Some(l);

                clique.push(l);
            }

            clique.push(loose);

            right = Some(re);
            loose = re;
        }

        let mut right = match right {
            Some(right) => right,
            None => {
                warn::programming_error("Can't attach loose column sensibly.  Attaching to end of system.", "");
                match which.get_bound(RIGHT)? {
                    Some(bound) => bound,
                    None => return null_dereference(FUNCTION, "a system without right bound"),
                }
            }
        };

        if right.get_system().is_some() {
            // do nothing
        } else if let Some(piece) = right.find_prebroken_piece(LEFT)
            && piece.get_system() == Some(which)
        {
            right = piece;
        } else {
            let Some(bound) = which.get_bound(RIGHT)? else { return null_dereference(FUNCTION, "a system without right bound") };
            if bound.get_rank() < right.get_rank() {
                right = bound;
            } else {
                let Some(&last) = clique.last() else { return null_dereference(FUNCTION, "an empty clique of loose columns") };
                last.programming_error("Loose column does not have right side to attach to.");
                let base_system = which.original();
                let mut j = last.get_rank() + 1;
                let end_rank = bound.get_rank();
                let base_cols = extract_grob_set(base_system.map(|s| s.grob()), sym!("columns"))?;
                while j < end_rank {
                    // Upstream reads the array unchecked.
                    let Some(base_col) = base_cols.get(j) else { return null_dereference(FUNCTION, "a column of the unbroken system") };
                    if base_col.get_system()? == Some(which)
                        && let Some(col) = base_col.as_paper_column()
                    {
                        right = col;
                    }
                    j += 1;
                }
            }
        }

        let common = right.common_refpoint(left.map(PaperColumn::grob), Axis::X);

        clique.push(right);

        // Two vectors keep track of the spacing of loose columns:
        // clique_spacing of ideal spaces, clique_tight_spacing of minimum
        // spaces.  Below, a scale factor is applied to the shifting of
        // loose columns that aims to preserve clique_spacing, but gets
        // closer to clique_tight_spacing as the space becomes smaller.
        // The rods placed for loose columns are tight (they use minimum
        // distances, see set_distances_for_loose_col), but other rods may
        // widen the distance, in which case the score should not be
        // crammed.
        let mut clique_spacing = vec![0.0];
        let mut clique_tight_spacing = vec![0.0];
        for j in 1..clique.len().saturating_sub(1) {
            let clique_col = clique[j].grob();

            let loose_col = clique[j];
            let next_col = clique[j + 1];

            let mut spacing = Grob::unsmob(clique_col.get_object(sym!("spacing"))?);
            if let Some(grace_spacing) = Grob::unsmob(clique_col.get_object(sym!("grace-spacing"))?) {
                spacing = Some(grace_spacing);
            }

            let mut options = SpacingOptions::new();
            match spacing {
                Some(spacing) => options.init_from_grob(spacing)?,
                None => warn::programming_error("Column without spacing object", ""),
            }

            let mut spring = Spring::default();
            if PaperColumn::is_musical(next_col.grob())? && PaperColumn::is_musical(loose_col.grob())? {
                match spacing {
                    Some(spacing) if has_interface(Some(spacing), sym!("note-spacing-interface")) => {
                        spring = note_spacing::get_spacing(spacing, next_col.item(), spring, options.increment)?;
                    }
                    _ => spring = note_spacing(spacing, loose_col, next_col, &options)?,
                }
            } else {
                spring = standard_breakable_column_spacing(spacing, loose_col.item(), next_col.item(), &options)?;
            }

            let mut base_note_space = spring.ideal_distance();
            let mut tight_note_space = spring.min_distance();

            let loose_col_horizontal_length = loose_col.extent(Some(loose_col.grob()), Axis::X)?.length();
            base_note_space = max(base_note_space, loose_col_horizontal_length);
            tight_note_space = max(tight_note_space, loose_col_horizontal_length);

            clique_spacing.push(base_note_space);
            clique_tight_spacing.push(tight_note_space);
        }

        let back = clique[clique.len() - 1];
        // C++ leaves the order of these two computations open.
        let permissible_distance =
            back.relative_coordinate(common, Axis::X)? - robust_relative_extent(clique[0].grob(), common, Axis::X)?.at(RIGHT);
        // Upstream computes the left edge of the right column here, and
        // never uses it.
        robust_relative_extent(back.grob(), common, Axis::X)?;
        let mut finished_right_column = back;

        let mut sum_tight_spacing = 0.0;
        let mut sum_spacing = 0.0;
        // Upstream: "currently a magic number - what would be a good grob
        // to hold this property?"
        let left_padding = 0.15;
        for j in 0..clique_spacing.len() {
            sum_tight_spacing += clique_tight_spacing[j];
            sum_spacing += clique_spacing[j];
        }
        let scale_factor =
            max(0.0, min(1.0, (permissible_distance - left_padding - sum_tight_spacing) / (sum_spacing - sum_tight_spacing)));
        // With a clique of one column upstream's counter wraps around
        // and it reads far outside the array.
        if clique.len() < 2 {
            return null_dereference(FUNCTION, "a loose column without columns to be in between of");
        }
        for j in (1..=clique.len() - 2).rev() {
            let clique_col = clique[j];

            let right_point = finished_right_column.relative_coordinate(common, Axis::X)?;

            let distance_to_next = contract(clique_spacing[j] - clique_tight_spacing[j], scale_factor, clique_tight_spacing[j]);

            let my_offset = right_point - distance_to_next;

            clique_col.translate_axis(my_offset - clique_col.relative_coordinate(common, Axis::X)?, Axis::X);

            finished_right_column = clique_col;
        }
    }
    Ok(())
}

pub(crate) fn init() {
    prim!("ly:spacing-spanner::set-springs", 1, 0, false, |a| set_springs(a[0]));
    prim!("ly:spacing-spanner::calc-common-shortest-duration", 1, 0, false, |a| calc_common_shortest_duration(a[0]));
}

#[cfg(test)]
mod tests {
    use lilytub_scheme::eval;

    use super::*;
    use crate::grob::pointer_group_interface::{add_grob, get_grob_array};
    use crate::layout::constrained_breaking::tests::{check_expected_warnings, meta, with_runtime};
    use crate::output_def::OutputDef;
    use crate::paper_score::PaperScore;

    fn moment(n: i64, d: i64) -> Value {
        Moment::from_main(Rational::new(n, d)).to_value()
    }

    /// A grob of the class given, with `props` (Scheme source of an alist)
    /// and without skylines, so that the callback for them is not needed.
    fn props(name: &str, class: &str, interfaces: &str, props: &str) -> R {
        eval::eval_str(&format!(
            "(append {props} '((horizontal-skylines . #f) (meta . ((name . {name}) (classes . ({class})) (interfaces . (grob-interface {interfaces}))))))"
        ))
    }

    fn system() -> R<System> {
        let layout = OutputDef::new();
        let pscore = PaperScore::new(layout);
        let system = System::new(Value::list(&[meta("System", "System")?]))?;
        pscore.typeset_system(system);
        Ok(system)
    }

    /// A column with the next rank in `system`; `when` is its time in
    /// quarter notes, and a non-musical column is broken.
    fn column(system: System, musical: bool, when: i64, more: &str) -> R<PaperColumn> {
        let alist = if musical {
            format!("(append {more} '((used . #t) (shortest-starter-duration . 1/4)))")
        } else {
            format!("(append {more} '((non-musical . #t) (line-break-permission . allow)))")
        };
        let c = PaperColumn::new(props(if musical { "PaperColumn" } else { "NonMusicalPaperColumn" }, "Paper_column", "", &alist)?)?;
        let columns = get_grob_array(system.grob(), sym!("columns"))?;
        c.set_rank(columns.size());
        columns.add(c.grob());
        c.set_x_parent(Some(system.grob()));
        c.set_y_parent(Some(system.grob()));
        c.set_property(sym!("when"), moment(when, 4))?;
        if !musical {
            c.break_breakable_item(system)?;
        }
        Ok(c)
    }

    fn spring_to(from: PaperColumn, to: PaperColumn) -> R<Spring> {
        spaceable_grob::get_spring(from, to.grob())
    }

    /// The space of a quarter note where the eighth is the common shortest one.
    const QUARTER: f64 = (2.0 + 1.0) * 1.2;

    fn parameters(s: Spring) -> [f64; 4] {
        [s.ideal_distance(), s.min_distance(), s.inverse_stretch_strength(), s.inverse_compress_strength()]
    }

    /// Whether `Separation_item::conditional_skyline` can run: it needs
    /// `Accidental_placement::get_relevant_accidentals`, which is ported
    /// separately.
    fn conditional_skylines_work(col: PaperColumn) -> bool {
        separation_item::conditional_skyline(col.grob(), col.grob()).is_ok()
    }

    #[test]
    fn duration_space() {
        let mut options = SpacingOptions::new();
        assert_eq!((options.increment, options.shortest_duration_space, options.global_shortest), (1.2, 2.0, Rational::new(1, 8)));
        // Gourlay: each doubling of the duration adds one increment.
        assert_eq!(options.get_duration_space(Rational::new(1, 8)), 2.0 * 1.2);
        assert_eq!(options.get_duration_space(Rational::new(1, 4)), 3.0 * 1.2);
        assert_eq!(options.get_duration_space(Rational::new(3, 8)), (2.0 + 3.0_f64.log2()) * 1.2);
        // Shorter notes are spaced linearly.
        assert_eq!(options.get_duration_space(Rational::new(1, 16)), 1.5 * 1.2);
        assert_eq!(options.get_duration_space(Rational::new(1, 32)), 1.25 * 1.2);

        with_runtime(move || {
            let me = Spanner::new(props(
                "SpacingSpanner",
                "Spanner",
                "",
                "`((spacing-increment . 2) (shortest-duration-space . 1.5) (packed-spacing . #t) (uniform-stretching . yes) \
                 (strict-grace-spacing . #t) (common-shortest-duration . ,(ly:make-moment 0 1 1 16)))",
            )?)?;
            options.init_from_grob(me.grob())?;
            assert_eq!((options.increment, options.shortest_duration_space, options.global_shortest), (2.0, 1.5, Rational::new(1, 16)));
            // Only #t counts as true.
            assert!(options.packed && !options.stretch_uniformly && !options.float_nonmusical_columns && options.float_grace_columns);
            let plain = Spanner::new(props("SpacingSpanner", "Spanner", "", "'()")?)?;
            options.init_from_grob(plain.grob())?;
            assert_eq!((options.increment, options.shortest_duration_space, options.global_shortest), (1.0, 1.0, Rational::new(1, 8)));
            assert!(!options.packed && !options.float_grace_columns);
            Ok(())
        });
    }

    #[test]
    fn basic_note_spacing() {
        with_runtime(|| {
            let system = system()?;
            let options = SpacingOptions::new();
            let bar = column(system, false, 0, "`((measure-length . ,(ly:make-moment 3 4)))")?;
            let a = column(system, true, 0, "'((shortest-playing-duration . 1/4))")?;
            let b = column(system, true, 1, "'((shortest-playing-duration . 1/8))")?;
            let c = column(system, true, 3, "'((shortest-playing-duration . 1/2))")?;
            let far = column(system, true, 40, "'()")?;

            // A quarter note: one increment more than the common shortest eighth.
            assert_eq!(parameters(note_spacing(None, a, b, &options)?), [QUARTER, 1.2, QUARTER - 1.2, QUARTER - 1.2]);
            // Two quarters ruled by an eighth: four times the spring of an eighth.
            let s = note_spacing(None, b, c, &options)?;
            assert_eq!(parameters(s), [4.0 * 2.4, 4.0 * 1.2, 4.0 * 1.2, 4.0 * 1.2]);
            // The measure length limits the time and the ruling duration.
            let s = note_spacing(None, c, far, &options)?;
            let len = options.get_duration_space(Rational::new(1, 2));
            assert_eq!(parameters(s), [1.5 * len, 1.5 * 1.2, 1.5 * (len - 1.2), 1.5 * len - 1.5 * 1.2]);
            // No time in between: the spring is upstream's default one.
            assert_eq!(note_spacing(None, a, a, &options)?, Spring::default());
            // Without ruling note.
            crate::warn::expect_warning("cannot find a ruling note at: 10");
            let s = note_spacing(None, far, far, &options)?;
            assert_eq!(s, Spring::default());

            // Grace notes: with and without a GraceSpacing.
            let grace = column(system, true, 44, "'((shortest-playing-duration . 1/4))")?;
            grace.set_property(sym!("when"), Moment::new(Rational::from_int(11), Rational::new(-1, 8)).to_value())?;
            let main = column(system, true, 44, "'()")?;
            let s = note_spacing(None, grace, main, &options)?;
            assert_eq!(parameters(s), [1.2, 0.6, 1.2, 0.6]);
            let grace_spacing = Spanner::new(props(
                "GraceSpacing",
                "Spanner",
                "",
                "`((spacing-increment . 0.8) (shortest-duration-space . 1.6) (common-shortest-duration . ,(ly:make-moment 1 16)))",
            )?)?;
            grace.set_object(sym!("grace-spacing"), grace_spacing.self_scm());
            let s = note_spacing(None, grace, main, &options)?;
            assert_eq!(parameters(s), [(1.6 + 1.0) * 0.8, 0.8, 0.4, (1.6 + 1.0) * 0.8 - 0.8]);
            let _ = bar;
            check_expected_warnings()
        });
    }

    /// The columns of two bars: a quarter note, then two eighths.
    #[allow(clippy::type_complexity)]
    fn two_bars() -> R<(System, Spanner, [PaperColumn; 6])> {
        let system = system()?;
        let bar0 = column(system, false, 0, "`((measure-length . ,(ly:make-moment 1 4)))")?;
        let quarter = column(system, true, 0, "'((shortest-starter-duration . 1/4) (shortest-playing-duration . 1/4))")?;
        let bar1 = column(system, false, 1, "`((measure-length . ,(ly:make-moment 1 4)))")?;
        let eighth1 = column(system, true, 1, "'((shortest-starter-duration . 1/8) (shortest-playing-duration . 1/8))")?;
        let eighth2 = column(system, true, 1, "'((shortest-starter-duration . 1/8) (shortest-playing-duration . 1/8))")?;
        eighth2.set_property(sym!("when"), moment(3, 8))?;
        let bar2 = column(system, false, 2, "'()")?;

        let me = Spanner::new(props(
            "SpacingSpanner",
            "Spanner",
            "spacing-spanner-interface",
            "`((spacing-increment . 1.2) (shortest-duration-space . 2.0) \
             (common-shortest-duration . ,ly:spacing-spanner::calc-common-shortest-duration))",
        )?)?;
        me.set_y_parent(Some(system.grob()));
        me.set_bound(LEFT, bar0.grob())?;
        me.set_bound(RIGHT, bar2.grob())?;
        Ok((system, me, [bar0, quarter, bar1, eighth1, eighth2, bar2]))
    }

    #[test]
    fn common_shortest_duration() {
        with_runtime(|| {
            let (system, me, cols) = two_bars()?;
            assert_eq!(get_columns(me)?, cols);
            // One bar has a quarter as its shortest note, the other an
            // eighth: the shorter wins a tie.
            let common = |me: Spanner| -> R<Moment> { Ok(Moment::from_value(calc_common_shortest_duration(me.self_scm())?, Moment::ZERO)) };
            assert_eq!(common(me)?, Moment::from_main(Rational::new(1, 8)));
            // The most frequent one wins otherwise, but never a longer one
            // than base-shortest-duration.
            let third = column(system, true, 2, "'((shortest-starter-duration . 1/4))")?;
            let bar3 = column(system, false, 3, "'()")?;
            let fourth = column(system, true, 3, "'((shortest-starter-duration . 1/2))")?;
            let grace = column(system, true, 3, "'((shortest-starter-duration . 1/64))")?;
            grace.set_property(sym!("when"), Moment::new(Rational::from_int(1), Rational::new(-1, 8)).to_value())?;
            let bar4 = column(system, false, 5, "'()")?;
            let long = Spanner::new(props("SpacingSpanner", "Spanner", "", "'()")?)?;
            long.set_y_parent(Some(system.grob()));
            long.set_bound(LEFT, cols[0].grob())?;
            long.set_bound(RIGHT, bar4.grob())?;
            assert_eq!(get_columns(long)?.len(), 11);
            assert_eq!(common(long)?, Moment::from_main(Rational::new(1, 8)));
            long.set_property(sym!("base-shortest-duration"), moment(1, 2))?;
            assert_eq!(common(long)?, Moment::from_main(Rational::new(1, 4)));
            long.set_property(sym!("base-shortest-duration"), moment(1, 16))?;
            assert_eq!(common(long)?, Moment::from_main(Rational::new(1, 16)));
            let _ = (third, bar3, fourth);

            // A spanner without paper columns as bounds covers nothing.
            let unbound = Spanner::new(props("SpacingSpanner", "Spanner", "", "'()")?)?;
            crate::warn::expect_warning("spanner's left bound is not a paper column");
            assert!(get_columns(unbound)?.is_empty());
            check_expected_warnings()
        });
    }

    #[test]
    fn neighbors_and_loose_columns() {
        with_runtime(|| {
            let system = system()?;
            let options = SpacingOptions::new();
            let bar0 = column(system, false, 0, "'()")?;
            let note1 = column(system, true, 0, "'((shortest-playing-duration . 1/4))")?;
            // A clef change in the middle of the bar, in another voice than the notes.
            let clef = column(system, false, 1, "'((allow-loose-spacing . #t))")?;
            clef.set_property(sym!("line-break-permission"), Value::NIL)?;
            let note2 = column(system, true, 1, "'((shortest-playing-duration . 1/4))")?;
            let bar1 = column(system, false, 2, "'((allow-loose-spacing . #t) (labels . (here)))")?;
            let cols = vec![bar0, note1, clef, note2, bar1];

            // A wish of the first note that reaches over the clef.
            let wish = Item::new(props("NoteSpacing", "Item", "spacing-interface", "'()")?)?;
            wish.set_x_parent(Some(note1.grob()));
            let (head1, head2) = (Item::new(props("NoteColumn", "Item", "", "'()")?)?, Item::new(props("NoteColumn", "Item", "", "'()")?)?);
            head1.set_x_parent(Some(note1.grob()));
            head2.set_x_parent(Some(note2.grob()));
            add_grob(wish.grob(), sym!("left-items"), head1.grob())?;
            add_grob(wish.grob(), sym!("right-items"), head2.grob())?;
            add_grob(note1.grob(), sym!("spacing-wishes"), wish.grob())?;
            assert_eq!(spacing_interface::left_column(wish.grob())?, Some(note1));
            assert_eq!(spacing_interface::right_column(wish.grob())?, Some(note2));

            set_explicit_neighbor_columns(&cols)?;
            let neighbor = |c: PaperColumn, name: &str| -> R<Option<PaperColumn>> {
                Ok(PaperColumn::unsmob(c.get_object(lilytub_scheme::intern(name))?))
            };
            assert_eq!((neighbor(note1, "right-neighbor")?, neighbor(note2, "left-neighbor")?), (Some(note2), Some(note1)));
            assert_eq!((neighbor(clef, "left-neighbor")?, neighbor(note1, "left-neighbor")?), (None, None));

            // The clef has no neighbors: it stays, as does everything else.
            let mut pruned = cols.clone();
            prune_loose_columns(system.grob(), &mut pruned, &options)?;
            assert_eq!(pruned, cols);

            // The implicit neighbors are those in the list; the clef is
            // neither musical nor breakable and gets none.
            set_implicit_neighbor_columns(&cols)?;
            assert_eq!((neighbor(note1, "left-neighbor")?, neighbor(note1, "right-neighbor")?), (Some(bar0), Some(note2)));
            assert_eq!((neighbor(note2, "left-neighbor")?, neighbor(note2, "right-neighbor")?), (Some(note1), Some(bar1)));
            assert_eq!((neighbor(bar0, "left-neighbor")?, neighbor(bar0, "right-neighbor")?), (None, Some(note1)));
            assert_eq!((neighbor(clef, "left-neighbor")?, neighbor(clef, "right-neighbor")?), (None, None));

            // With neighbors that differ from the columns next to it, the
            // clef is loose: it is taken out and hung between them.  The
            // rod between the neighbors has no length without spacing
            // wishes between them and the clef.
            clef.set_object(sym!("left-neighbor"), note1.self_scm());
            clef.set_object(sym!("right-neighbor"), bar1.self_scm());
            let mut pruned = cols.clone();
            prune_loose_columns(system.grob(), &mut pruned, &options)?;
            assert_eq!(pruned, [bar0, note1, note2, bar1]);
            let between = clef.get_object(sym!("between-cols"))?;
            assert_eq!((between.car()?, between.cdr()?), (note1.self_scm(), bar1.self_scm()));
            let rods = spaceable_grob::get_minimum_distances(note1.grob())?;
            assert_eq!(rods.list_len(), Some(1));
            assert_eq!((rods.car()?.car()?, to_real(rods.car()?.cdr()?, -1.0)), (bar1.self_scm(), 0.0));
            // A breakable column is never pruned, but marked.
            assert!(!to_bool(bar1.get_property(sym!("maybe-loose"))?));
            bar1.set_object(sym!("left-neighbor"), note1.self_scm());
            bar1.set_object(sym!("right-neighbor"), note2.self_scm());
            let mut again = vec![bar0, note1, note2, bar1, note2];
            prune_loose_columns(system.grob(), &mut again, &options)?;
            assert_eq!(again.len(), 5);
            assert!(to_bool(bar1.get_property(sym!("maybe-loose"))?));
            Ok(())
        });
    }

    #[test]
    fn springs_of_two_bars() {
        with_runtime(|| {
            let (_system, me, cols) = two_bars()?;
            let [bar0, quarter, bar1, eighth1, eighth2, bar2] = cols;
            let options = {
                let mut options = SpacingOptions::new();
                options.init_from_grob(me.grob())?;
                options
            };
            assert_eq!(options.global_shortest, Rational::new(1, 8));

            // Between musical columns, and from a musical column to a bar
            // and to its piece at the end of a line.
            musical_column_spacing(me.grob(), quarter, bar1, &options)?;
            generate_pair_spacing(me.grob(), eighth1, eighth2, Some(bar2), &options)?;
            generate_pair_spacing(me.grob(), eighth2, bar2, None, &options)?;
            assert_eq!(parameters(spring_to(quarter, bar1)?), [QUARTER, 1.2, QUARTER - 1.2, QUARTER - 1.2]);
            // Without spacing wishes the minimum distance between musical columns is 0.
            assert_eq!(parameters(spring_to(eighth1, eighth2)?), [2.4, 0.0, 1.2, 1.2]);
            assert_eq!(parameters(spring_to(eighth2, bar2)?), [2.4, 1.2, 1.2, 1.2]);
            let end = bar2.find_prebroken_piece(LEFT).expect("broken");
            assert_eq!(parameters(spring_to(eighth2, end)?), [2.4, 1.2, 1.2, 1.2]);
            assert!(fills_measure(me.grob(), bar0.item(), quarter.item())?);
            assert!(!fills_measure(me.grob(), bar1.item(), eighth1.item())?);
            assert!(!fills_measure(me.grob(), bar1.item(), eighth2.item())?);

            // Uniform stretching and packed spacing.
            let uniform = SpacingOptions { stretch_uniformly: true, ..options };
            musical_column_spacing(me.grob(), quarter, eighth1, &uniform)?;
            assert_eq!(parameters(spring_to(quarter, eighth1)?), [QUARTER, 0.0, QUARTER, QUARTER]);
            let packed = SpacingOptions { packed: true, ..options };
            quarter.set_property(sym!("X-extent"), Interval::new(-0.5, 2.0).to_value())?;
            musical_column_spacing(me.grob(), quarter, eighth2, &packed)?;
            assert_eq!(parameters(spring_to(quarter, eighth2)?), [2.0, 0.0, 1.0, QUARTER - 1.2]);

            if !conditional_skylines_work(bar0) {
                eprintln!("skipped: Accidental_placement::get_relevant_accidentals is not ported yet");
                return Ok(());
            }

            // The whole spacing spanner: `set_springs` adds to the springs above.
            let (_system, me, cols) = two_bars()?;
            let [bar0, quarter, bar1, eighth1, eighth2, bar2] = cols;
            assert!(set_springs(me.self_scm())?.is_unspecified());
            let start = |c: PaperColumn| c.find_prebroken_piece(RIGHT).expect("broken");
            let end = |c: PaperColumn| c.find_prebroken_piece(LEFT).expect("broken");
            // From a bar to the first note there is no time: half a staff
            // space, as long as no staff spacing says otherwise.
            for (from, to) in [(bar0, quarter), (start(bar0), quarter), (bar1, eighth1), (start(bar1), eighth1)] {
                assert_eq!(parameters(spring_to(from, to)?), [0.5, 0.0, 0.5, 0.5]);
            }
            for (from, to) in [(quarter, bar1), (quarter, end(bar1))] {
                assert_eq!(parameters(spring_to(from, to)?), [QUARTER, 1.2, QUARTER - 1.2, QUARTER - 1.2]);
            }
            assert_eq!(parameters(spring_to(eighth1, eighth2)?), [2.4, 0.0, 1.2, 1.2]);
            for (from, to) in [(eighth2, bar2), (eighth2, end(bar2))] {
                assert_eq!(parameters(spring_to(from, to)?), [2.4, 1.2, 1.2, 1.2]);
            }
            // Empty columns need no rods.
            for c in cols {
                assert!(spaceable_grob::get_minimum_distances(c.grob())?.is_nil());
            }
            // Every column knows its neighbors.
            assert_eq!(PaperColumn::unsmob(eighth1.get_object(sym!("left-neighbor"))?), Some(bar1));
            assert_eq!(PaperColumn::unsmob(eighth1.get_object(sym!("right-neighbor"))?), Some(eighth2));

            // Between breakable columns the measure length rules.
            let s = standard_breakable_column_spacing(Some(me.grob()), bar0.item(), bar1.item(), &options)?;
            assert_eq!(parameters(s), [1.2 * 2.0 * 0.8, 0.0, 1.2 * 2.0 * 0.8, 1.2 * 2.0 * 0.8]);
            let s = standard_breakable_column_spacing(None, bar1.item(), eighth2.item(), &options)?;
            assert_eq!(parameters(s), [2.4, 0.0, 2.4, 2.4]);
            Ok(())
        });
    }

    #[test]
    fn loose_columns_are_draped_between_their_neighbors() {
        with_runtime(|| {
            let root = system()?;
            let left = column(root, true, 0, "'()")?;
            let loose = column(root, true, 1, "'((shortest-playing-duration . 1/4))")?;
            let right = column(root, true, 2, "'()")?;
            loose.set_object(sym!("between-cols"), Value::cons(left.self_scm(), right.self_scm()));
            left.set_system(Some(root));
            right.set_system(Some(root));
            left.translate_axis(10.0, Axis::X);

            let posns = |cols: &[PaperColumn], loose_cols: &[PaperColumn]| ColumnXPositions {
                cols: cols.to_vec(),
                loose_cols: loose_cols.to_vec(),
                ..ColumnXPositions::default()
            };

            // Nothing to do without loose columns.
            set_loose_columns(root, &posns(&[left, right], &[]))?;
            assert_eq!(loose.get_system(), None);

            // With room, the loose column keeps the ideal distance of a
            // quarter note to its right neighbor.
            right.translate_axis(30.0, Axis::X);
            crate::warn::expect_warning("Column without spacing object");
            set_loose_columns(root, &posns(&[left, right], &[loose]))?;
            assert_eq!(loose.get_system(), Some(root));
            let close = |x: f64, expected: f64| assert!((x - expected).abs() < 1e-12, "{x} is not {expected}");
            close(loose.relative_coordinate(Some(root.grob()), Axis::X)?, 30.0 - QUARTER);

            // Without, the distance shrinks towards the minimum distance:
            // of the 2 available, 0.15 are padding and 1.2 the minimum;
            // the rest is 0.65 of the 2.4 between minimum and ideal.
            right.translate_axis(-18.0, Axis::X);
            crate::warn::expect_warning("Column without spacing object");
            set_loose_columns(root, &posns(&[left, right], &[loose]))?;
            let scale = (2.0 - 0.15 - 1.2) / (QUARTER - 1.2);
            close(loose.relative_coordinate(Some(root.grob()), Axis::X)?, 12.0 - (1.2 + (QUARTER - 1.2) * scale));

            // Even less, and it is the minimum distance.
            right.translate_axis(-1.5, Axis::X);
            crate::warn::expect_warning("Column without spacing object");
            set_loose_columns(root, &posns(&[left, right], &[loose]))?;
            close(loose.relative_coordinate(Some(root.grob()), Axis::X)?, 10.5 - 1.2);
            check_expected_warnings()
        });
    }
}
