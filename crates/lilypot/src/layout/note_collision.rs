//! Port of lily/note-collision.cc (lily/include/note-collision.hh): handles
//! collisions between notes with different stem directions and horizontal
//! shifts.

use lilypot_scheme::{R, Value, equal, number, prim, sym};

use crate::cxx_sort;
use crate::grob::{core_proc, extract_grob_set, has_interface};
use crate::layout::prelude::*;
use crate::layout::staff_symbol_referencer::{cxx_max, null_dereference, scm_to_double, to_int_or};
use crate::layout::{axis_group_interface, note_column, rhythmic_head, side_position_interface, staff_symbol_referencer, stem};

/// `check_meshing_chords`: how far the up-stem column `clash_up` has to
/// move to the right of the down-stem column `clash_down`, in widths of a
/// note head; negative if the down-stem column goes to the right.
pub fn check_meshing_chords(me: &'static Grob, clash_up: &'static Grob, clash_down: &'static Grob) -> R<f64> {
    // Every note column should have a stem, but avoid a crash.
    if note_column::get_stem(clash_up)?.is_none() || note_column::get_stem(clash_down)?.is_none() {
        return Ok(0.0);
    }

    let (Some(stem_down), Some(stem_up)) = (note_column::get_stem(clash_down)?, note_column::get_stem(clash_up)?) else {
        return Ok(0.0);
    };
    let stems: Drul<&'static Grob> = Drul::new(stem_down.grob(), stem_up.grob());

    let fh_up = note_column::first_head(clash_up)?;
    let fh_down = note_column::first_head(clash_down)?;
    let sh_up = note_column::support_head(clash_up)?;
    let sh_down = note_column::support_head(clash_down)?;
    let (Some(sh_up), Some(sh_down)) = (sh_up, sh_down) else {
        return null_dereference("check_meshing_chords", "a note column without support head");
    };

    let extent_up = sh_up.extent(Some(sh_up), Axis::X)?;
    let extent_down = sh_down.extent(Some(sh_down), Axis::X)?;

    // The staff positions of all note heads on each stem.
    let mut ups = stem::note_head_positions(stems[UP], false)?;
    let mut dps = stem::note_head_positions(stems[DOWN], false)?;

    let threshold = to_int_or(me.get_property(sym!("note-collision-threshold"))?, 1);

    let (Some(&ups_first), Some(&dps_last)) = (ups.first(), dps.last()) else {
        return null_dereference("check_meshing_chords", "the note head positions of a stem without heads");
    };

    // Too far apart to collide.
    if ups_first > dps_last + threshold {
        return Ok(0.0);
    }

    // If the chords just 'touch' their extreme note heads, their stems can
    // be aligned.
    let mut touch = false;
    if ups_first >= dps_last
        && (dps.len() < 2 || ups_first > dps[dps.len() - 2] + threshold)
        && (ups.len() < 2 || ups[1] > dps_last + threshold)
    {
        touch = true;
    }

    // Filter out the 'o's in this configuration, since they have no part
    // in the collision.
    //
    //  |
    // x|o
    // x|o
    // x
    ups = stem::note_head_positions(stems[UP], true)?;
    dps = stem::note_head_positions(stems[DOWN], true)?;

    // Merge heads if the notes lie on the same line, or if the
    // "stem-up-note" is above the "stem-down-note".
    let mut merge_possible = !ups.is_empty() && !dps.is_empty() && ups[0] >= dps[0] && ups[ups.len() - 1] >= dps[dps.len() - 1];

    let (Some(fh_up), Some(fh_down)) = (fh_up, fh_down) else {
        return null_dereference("check_meshing_chords", "a note column without first head");
    };

    // Do not merge notes typeset in different style.
    // C++ leaves the order of the two property reads open.
    let style_up = fh_up.get_property(sym!("style"))?;
    let style_down = fh_down.get_property(sym!("style"))?;
    if !equal(style_up, style_down) {
        merge_possible = false;
    }

    let up_ball_type = rhythmic_head::duration_log(fh_up)?;
    let down_ball_type = rhythmic_head::duration_log(fh_down)?;

    // Do not merge whole notes (or longer, like breve, longa, maxima).
    if merge_possible && (up_ball_type <= 0 || down_ball_type <= 0) {
        merge_possible = false;
    }

    if merge_possible
        && rhythmic_head::dot_count(fh_up)? != rhythmic_head::dot_count(fh_down)?
        && !me.get_property_bool(sym!("merge-differently-dotted"))?
    {
        merge_possible = false;
    }

    // Different heads can only be merged if merge-differently-headed is set.
    if merge_possible && up_ball_type != down_ball_type && !me.get_property_bool(sym!("merge-differently-headed"))? {
        merge_possible = false;
    }

    // Quarter and half notes should never be merged, as this would make
    // them indistinguishable.
    //
    // TODO upstream: the stem duration does not tell the full story if the
    // heads themselves have been tweaked.
    if merge_possible
        && ((stem::duration_log(stems[UP])? == 1 && stem::duration_log(stems[DOWN])? == 2)
            || (stem::duration_log(stems[UP])? == 2 && stem::duration_log(stems[DOWN])? == 1))
    {
        merge_possible = false;
    }

    // In this case (distant half collide),
    //
    //    |
    //  x |
    // | x
    // |
    //
    // the note heads may be closer than in this case (close half collide):
    //
    //    |
    //    |
    //   x
    //  x
    // |
    // |
    let mut close_half_collide = false;
    let mut distant_half_collide = false;
    let mut full_collide = false;

    let (mut i, mut j) = (0, 0);
    while i < ups.len() && j < dps.len() {
        if ups[i] == dps[j] {
            full_collide = true;
        } else if (ups[i] - dps[j]).abs() <= threshold {
            merge_possible = false;
            if ups[i] > dps[j] {
                close_half_collide = true;
            } else {
                distant_half_collide = true;
            }
        } else if (ups[i] > dps[0] && ups[i] < dps[dps.len() - 1]) || (dps[j] > ups[0] && dps[j] < ups[ups.len() - 1]) {
            merge_possible = false;
        }

        if ups[i] < dps[j] {
            i += 1;
        } else if ups[i] > dps[j] {
            j += 1;
        } else {
            i += 1;
            j += 1;
        }
    }

    // A distant half collision is like a full one for wholes and longer.
    full_collide = full_collide
        || (close_half_collide && distant_half_collide)
        || (distant_half_collide && (up_ball_type <= 0 || down_ball_type <= 0));

    // Determine which chord goes on the left, and which goes right.  The
    // up-stem usually goes on the right, but if the chords just 'touch',
    // both stems can be put on a common vertical line.  In the presence of
    // collisions, right hand heads may obscure dots, so dotted heads go to
    // the right.
    let mut shift_amount: f64 = 1.0;
    let mut stem_to_stem = false;
    if (full_collide || ((close_half_collide || distant_half_collide) && me.get_property_bool(sym!("prefer-dotted-right"))?))
        && rhythmic_head::dot_count(fh_up)? < rhythmic_head::dot_count(fh_down)?
    {
        shift_amount = -1.0;
        if !touch {
            // Remember to leave clearance between the stems.
            stem_to_stem = true;
        }
    } else if touch {
        // An up-stem note on a line has a raised dot, so there is no risk
        // of collision.  Quirk kept from upstream: the staff symbol itself
        // is asked as if it were a grob on a staff.
        let is_on_staff_line = || -> R<bool> {
            let Some(staff) = staff_symbol_referencer::get_staff_symbol(me)? else { return Ok(false) };
            let Some(&lowest_up) = ups.first() else {
                return null_dereference("check_meshing_chords", "the main note head positions of a stem without heads");
            };
            staff_symbol_referencer::on_line(staff, lowest_up)
        };
        if (full_collide || (!is_on_staff_line()? && me.get_property_bool(sym!("prefer-dotted-right"))?))
            && rhythmic_head::dot_count(fh_up)? > rhythmic_head::dot_count(fh_down)?
        {
            touch = false;
        } else {
            shift_amount = -1.0;
        }
    }

    // The 'fa' shape note heads have a triangular shape, which is inverted
    // depending on the stem direction.  In case of a collision, one of them
    // should be removed so that the resulting note does not look like a
    // rectangular block.
    let fa_styles = me.get_property(sym!("fa-styles"))?;
    let up_style = fh_up.get_property(sym!("style"))?;
    let down_style = fh_down.get_property(sym!("style"))?;
    if merge_possible && fa_styles.iter().any(|s| s == up_style) && fa_styles.iter().any(|s| s == down_style) {
        // Compute which shape should be displayed.
        let d = me.get_property_direction(sym!("fa-merge-direction"), DOWN)?;

        // Hide the unwanted glyph.
        (if d == UP { fh_down } else { fh_up }).set_property(sym!("transparent"), Value::TRUE)?;

        // Adjust the starting point of the stem to get a smooth connection
        // between stem and glyph.
        let up_att = Offset::new(0.0, if d == UP { 0.5 } else { -1.0 });
        let down_att = Offset::new(0.0, if d == DOWN { -0.5 } else { 1.0 });
        fh_up.set_property(sym!("stem-attachment"), up_att.to_value())?;
        fh_down.set_property(sym!("stem-attachment"), down_att.to_value())?;
    }

    if merge_possible {
        shift_amount = 0.0;

        // If possible, no head is wiped.  Else, the shortest head is
        // wiped, or the head with the smallest amount of dots.  Note: when
        // merging different heads, the dots on the smaller one disappear;
        // and when merging identical heads, the dots on the down-stem head
        // disappear.
        let mut wipe_ball: Option<&'static Grob> = None;
        let mut dot_wipe_head = fh_up;

        // The user might have hidden one of the notes.  It was correct to
        // ignore that up to this point, since transparent grobs are
        // expected to affect layout; but now that one is to be eliminated,
        // it makes sense to be satisfied when one is already hidden.
        let visible_dot_count = |head: &'static Grob| -> R<i32> {
            match rhythmic_head::get_dots(head)? {
                Some(dots) if !dots.is_transparent()? => Ok(to_int_or(dots.get_property(sym!("dot-count"))?, 0)),
                _ => Ok(0),
            }
        };

        if up_ball_type == down_ball_type {
            if visible_dot_count(fh_down)? < visible_dot_count(fh_up)? {
                wipe_ball = Some(fh_down);
                dot_wipe_head = fh_down;
            } else if visible_dot_count(fh_down)? > visible_dot_count(fh_up)? {
                dot_wipe_head = fh_up;
                wipe_ball = Some(fh_up);
            } else {
                dot_wipe_head = fh_down;
            }
        } else if down_ball_type > up_ball_type {
            wipe_ball = Some(fh_down);
            dot_wipe_head = fh_down;
        } else if down_ball_type < up_ball_type {
            wipe_ball = Some(fh_up);
            dot_wipe_head = fh_up;
            // If the upper head is an eighth note or shorter, and the lower
            // head is a half note, shift by the difference between the
            // open and filled note head widths; otherwise the upper stem
            // would be misaligned slightly.
            if stem::duration_log(stems[DOWN])? == 1 && stem::duration_log(stems[UP])? >= 3 {
                shift_amount = (1.0 - extent_up.at(RIGHT) / extent_down.at(RIGHT)) * 0.5;
            }
        }

        if let Some(d) = Grob::unsmob(dot_wipe_head.get_object(sym!("dot"))?) {
            d.suicide();
        }

        if let Some(wipe_ball) = wipe_ball
            && wipe_ball.is_live()
        {
            wipe_ball.set_property(sym!("transparent"), Value::TRUE)?;
        }
    }
    // TODO upstream: these numbers are magic; a set of grob properties
    // should tune this behaviour.
    else if stem_to_stem {
        shift_amount *= 0.65;
    } else if touch {
        shift_amount *= 0.5;
    } else if close_half_collide {
        shift_amount *= 0.52;
    } else if full_collide {
        shift_amount *= 0.5;
    } else if distant_half_collide {
        shift_amount *= 0.4;
    }
    // The chords are meshing.
    else if rhythmic_head::dot_count(fh_up)? != 0 || rhythmic_head::dot_count(fh_down)? != 0 {
        shift_amount *= 0.1;
    } else {
        shift_amount *= 0.17;
    }

    // The offsets computed in this routine are multiplied, in
    // `calc_positioning_done`, by the width of the down-stem note.  The
    // shift required to clear collisions, however, depends on the extents
    // of the note heads on the sides that interfere.
    if shift_amount < 0.0 {
        // The down-stem shifts right.
        shift_amount *= (extent_up.at(RIGHT) - extent_down.at(LEFT)) / extent_down.length();
    } else {
        // The up-stem shifts right.
        shift_amount *= (extent_down.at(RIGHT) - extent_up.at(LEFT)) / extent_down.length();
    }

    // If any dotted notes ended up on the left, tell the dot column to
    // avoid the note heads on the right.
    if shift_amount < -1e-6 && rhythmic_head::dot_count(fh_up)? != 0 {
        let Some(d) = Grob::unsmob(fh_up.get_object(sym!("dot"))?) else {
            return null_dereference("check_meshing_chords", "a dotted head without dots");
        };
        if let Some(parent) = d.get_x_parent()
            && has_interface(Some(parent), sym!("dot-column-interface"))
        {
            side_position_interface::add_support(parent, fh_down)?;
        }
    } else if rhythmic_head::dot_count(fh_down)? != 0 {
        let Some(d) = Grob::unsmob(fh_down.get_object(sym!("dot"))?) else {
            return null_dereference("check_meshing_chords", "a dotted head without dots");
        };
        if let Some(parent) = d.get_x_parent()
            && has_interface(Some(parent), sym!("dot-column-interface"))
        {
            let stem = Grob::unsmob(fh_up.get_object(sym!("stem"))?);
            // Loop over all heads on an up-pointing stem to see if dots
            // need to clear any heads suspended on its right side.
            let heads = extract_grob_set(stem, sym!("note-heads"))?;
            for head in heads {
                side_position_interface::add_support(parent, head)?;
            }
        }
    }

    // In meshed chords with dots on the left, adjust the dot direction.
    if shift_amount > 1e-6 && rhythmic_head::dot_count(fh_down)? != 0 {
        let Some(dot_down) = Grob::unsmob(fh_down.get_object(sym!("dot"))?) else {
            return null_dereference("check_meshing_chords", "a dotted head without dots");
        };
        let col_down = dot_down.get_x_parent();
        let mut dir = UP;
        if rhythmic_head::dot_count(fh_up)? != 0 {
            let Some(dot_up) = Grob::unsmob(fh_up.get_object(sym!("dot"))?) else {
                return null_dereference("check_meshing_chords", "a dotted head without dots");
            };
            let col_up = dot_up.get_x_parent();
            if col_up == col_down {
                // Let the common DotColumn arrange the dots.
                dir = CENTER;
            } else {
                // Conform to the dot direction on the up-stem chord.
                dir = dot_up.get_property_direction(sym!("direction"), UP)?;
            }
        }
        if dir != CENTER {
            let stem = Grob::unsmob(fh_down.get_object(sym!("stem"))?);
            let heads = extract_grob_set(stem, sym!("note-heads"))?;
            for head in heads {
                if let Some(dot) = Grob::unsmob(head.get_object(sym!("dot"))?) {
                    dot.set_property(sym!("direction"), dir.to_value())?;
                }
            }
        }
    }

    Ok(shift_amount)
}

/// `Note_collision_interface::calc_positioning_done`, the Scheme callback `ly:note-collision-interface::calc-positioning-done`.
pub fn calc_positioning_done(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_positioning_done", 1, smob, "Grob")?;
    me.set_property(sym!("positioning-done"), Value::TRUE)?;

    let clash_groups = get_clash_groups(me)?;

    for d in [UP, DOWN] {
        for column in clash_groups[d].iter().rev() {
            // Trigger positioning.
            column.extent(Some(me), Axis::X)?;
        }
    }

    let mut autos = automatic_shift(me, &clash_groups)?;
    let mut hand = forced_shift(me)?;

    let mut wid = 0.0;
    for d in [UP, DOWN] {
        if let Some(&h) = clash_groups[d].first()
            && let Some(sh) = note_column::support_head(h)?
        {
            wid = sh.extent(Some(h), Axis::X)?.length();
        }
    }

    let mut done: Vec<&'static Grob> = Vec::new();
    let mut left_most = 0.0;
    let mut amounts: Vec<f64> = Vec::new();
    while let Some(p) = hand.as_pair() {
        let entry = p.car();
        let Some(s) = Grob::unsmob(entry.car()?) else {
            return null_dereference("Note_collision_interface::calc_positioning_done", "a forced shift without grob");
        };
        let amount = scm_to_double(entry.cdr()?)? * wid;

        done.push(s);
        amounts.push(amount);
        hand = p.cdr();
    }
    while let Some(p) = autos.as_pair() {
        let entry = p.car();
        let Some(s) = Grob::unsmob(entry.car()?) else {
            return null_dereference("Note_collision_interface::calc_positioning_done", "an automatic shift without grob");
        };
        let amount = scm_to_double(entry.cdr()?)? * wid;

        if !done.contains(&s) {
            done.push(s);
            amounts.push(amount);
            if amount < left_most {
                left_most = amount;
            }
        }
        autos = p.cdr();
    }

    for (grob, amount) in done.iter().zip(&amounts) {
        grob.translate_axis(amount - left_most, Axis::X);
    }

    Ok(Value::TRUE)
}

/// `Note_collision_interface::get_clash_groups`: `static Drul_array<std::vector<Grob *>> get_clash_groups (Grob *me)`
///
/// The note columns with stems down and with stems up, each group ordered
/// by horizontal shift.
pub fn get_clash_groups(me: &'static Grob) -> R<Drul<Vec<&'static Grob>>> {
    let mut clash_groups: Drul<Vec<&'static Grob>> = Drul::new(Vec::new(), Vec::new());

    let elements = extract_grob_set(Some(me), sym!("elements"))?;
    for se in elements {
        if has_interface(Some(se), sym!("note-column-interface")) {
            if note_column::dir(se)? == CENTER {
                se.programming_error("note-column has no direction");
            } else {
                let d = note_column::dir(se)?;
                // Upstream indexes with the second answer unchecked.
                if d == CENTER {
                    return null_dereference("Note_collision_interface::get_clash_groups", "a note column that lost its direction");
                }
                clash_groups[d].push(se);
            }
        }
    }

    for d in [UP, DOWN] {
        cxx_sort::sort_by(&mut clash_groups[d], |a, b| note_column::shift_less(a, b))?;
    }

    Ok(clash_groups)
}

/// `Note_collision_interface::automatic_shift`: `static SCM automatic_shift (Grob *, Drul_array<std::vector<Grob *>>)`
///
/// This complicated routine moves note columns around horizontally to
/// ensure that notes do not clash.  The result is an alist from note
/// column to shift, in widths of a note head.
pub fn automatic_shift(me: &'static Grob, clash_groups: &Drul<Vec<&'static Grob>>) -> R<Value> {
    let mut tups = Value::NIL;

    let mut extents: Drul<Vec<Slice>> = Drul::new(Vec::new(), Vec::new());
    let mut extent_union: Drul<Slice> = Drul::new(Slice::empty(), Slice::empty());
    let mut stems: Drul<Vec<Option<&'static Grob>>> = Drul::new(Vec::new(), Vec::new());
    for d in [UP, DOWN] {
        for &column in &clash_groups[d] {
            let mut s = note_column::head_positions_interval(column)?;
            *s.at_mut(LEFT) = s.at(LEFT).wrapping_sub(1);
            *s.at_mut(RIGHT) = s.at(RIGHT).wrapping_add(1);

            extents[d].push(s);
            extent_union[d].unite(s);
            stems[d].push(note_column::get_stem(column)?.map(|stem| stem.grob()));
        }
    }

    let inner_offset = match (clash_groups[UP].first(), clash_groups[DOWN].first()) {
        (Some(&up), Some(&down)) => check_meshing_chords(me, up, down)?,
        _ => 0.0,
    };

    // `Stem::is_valid_stem`, which answers false for a missing stem.
    let is_valid_stem = |s: Option<&'static Grob>| -> R<bool> {
        match s {
            Some(s) => stem::is_valid_stem(s),
            None => Ok(false),
        }
    };

    // Do the horizontal shifts of each direction.
    //
    //  |
    // x||
    //  x||
    //   x|
    let mut offsets: Drul<Vec<f64>> = Drul::new(Vec::new(), Vec::new());
    for d in [UP, DOWN] {
        let mut offset = inner_offset;
        let mut shifts: Vec<i32> = Vec::new();
        for i in 0..clash_groups[d].len() {
            let col = clash_groups[d][i];
            let sh = col.get_property(sym!("horizontal-shift"))?;
            shifts.push(to_int_or(sh, 0));

            if i == 0 {
                offset = inner_offset;
            } else {
                let explicit_shift = number::is_number(sh);
                if !explicit_shift {
                    col.warning("this Voice needs a \\voiceXx or \\shiftXx setting");
                }

                if explicit_shift && shifts[i] == shifts[i - 1] {
                    // Match the offset of the previous note column.
                } else if extents[d][i].at(UP) > extents[d][i - 1].at(DOWN) && extents[d][i].at(DOWN) < extents[d][i - 1].at(UP) {
                    // Fully clear the heads of the previous note column.
                    offset += 1.0;
                } else if d.0.wrapping_mul(extents[d][i].at(-d)) >= d.0.wrapping_mul(extents[d][i - 1].at(d)) {
                    // The previous note column is crossed.
                    offset += if is_valid_stem(stems[d][i - 1])? { 1.0 } else { 0.5 };
                } else if is_valid_stem(stems[d][i])? {
                    offset += 0.5;
                }

                // Check whether the opposite-stemmed voices are crossed.
                if d.0.wrapping_mul(extents[d][i].at(-d)) < d.0.wrapping_mul(extent_union[-d].at(d)) {
                    offset = cxx_max(offset, 0.5);
                }
                if !extents[-d].is_empty()
                    && extents[d][i].at(UP) > extents[-d][0].at(DOWN)
                    && extents[d][i].at(DOWN) < extents[-d][0].at(UP)
                {
                    offset = cxx_max(offset, 1.0);
                }
            }
            offsets[d].push(d.sign() * offset);
        }
    }

    // See input/regression/dot-up-voice-collision.ly.
    for i in 0..clash_groups[UP].len() {
        let g = clash_groups[UP][i];
        if let Some(dc) = note_column::dot_column(g)? {
            for &later_stem in &stems[UP][i + 1..] {
                let Some(stem) = later_stem else {
                    return null_dereference("Note_collision_interface::automatic_shift", "a note column without stem");
                };
                side_position_interface::add_support(dc, stem)?;
            }
        }
    }

    for d in [UP, DOWN] {
        for i in 0..clash_groups[d].len() {
            tups = Value::cons(Value::cons(clash_groups[d][i].self_scm(), Value::real(offsets[d][i])), tups);
        }
    }

    Ok(tups)
}

/// `Note_collision_interface::forced_shift`: `static SCM forced_shift (Grob *)`
pub fn forced_shift(me: &'static Grob) -> R<Value> {
    let mut tups = Value::NIL;

    let elements = extract_grob_set(Some(me), sym!("elements"))?;
    for se in elements {
        let force = se.get_property(sym!("force-hshift"))?;
        if number::is_number(force) {
            tups = Value::cons(Value::cons(se.self_scm(), force), tups);
        }
    }
    Ok(tups)
}

/// `Note_collision_interface::add_column`: `static void add_column (Grob *me, Grob *ncol)`
pub fn add_column(me: &'static Grob, ncol: &'static Grob) -> R<()> {
    ncol.set_property(sym!("X-offset"), core_proc!("ly:grob::x-parent-positioning"))?;
    axis_group_interface::add_element(me, ncol)
}

/// `Note_collision_interface::note_head_positions`: `static std::vector<int> note_head_positions (Grob *me)`
pub fn note_head_positions(me: &'static Grob) -> R<Vec<i32>> {
    let mut out = Vec::new();
    let elts = extract_grob_set(Some(me), sym!("elements"))?;
    for elt in elts {
        if let Some(stem) = Grob::unsmob(elt.get_object(sym!("stem"))?) {
            let nhp = stem::note_head_positions(stem, false)?;
            out.extend(nhp);
        }
    }

    out.sort();
    Ok(out)
}

pub(crate) fn init() {
    prim!("ly:note-collision-interface::calc-positioning-done", 1, 0, false, |a| calc_positioning_done(a[0]));
}
