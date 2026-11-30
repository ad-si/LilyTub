//! Port of lily/stem.cc (lily/include/stem.hh, lily/include/stem-info.hh).
//!
//! Several internal functions have a `calc_beam` argument.  It means: "if
//! set, acknowledge the fact that there is a beam and deal with it; if
//! not, give the measurements as if there were no beam".  Most pure
//! functions are called without `calc_beam`, the unpure ones with it.  The
//! only exception is `pure_height`, which calls `internal_pure_height` with
//! `calc_beam` set, in order to trigger the calculation of other pure
//! heights in case there is a beam; it passes false to `internal_height`
//! and `internal_pure_height` for all further iterations.

use lilytub_scheme::{R, Value, error, number, prim, sym};

use crate::cxx_sort;
use crate::grob::{common_refpoint_of_array, extract_grob_set, has_interface, robust_relative_extent};
use crate::layout::directional_element_interface::{get_grob_direction, get_strict_grob_direction};
use crate::layout::prelude::*;
use crate::layout::staff_symbol_referencer::{
    INT_MAX, assert_dir, cxx_max, cxx_min, item_arg, layout_of, ly_assoc_get, null_dereference, robust_list_ref, scm_to_double, scm_to_int,
    to_int_or,
};
use crate::layout::{beam, note_head, staff_symbol_referencer, stem_tremolo};
use crate::misc::{contract, contract_mul_sub, contract_sub_mul};
use crate::stencil::{self, as_stencil};

/// `Stem_info`: where the beam should and where it must at least be, seen
/// from one stem.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct StemInfo {
    pub dir: Direction,
    pub ideal_y: f64,
    pub shortest_y: f64,
}

impl Default for StemInfo {
    /// `Stem_info::Stem_info`.
    fn default() -> StemInfo {
        StemInfo { dir: CENTER, ideal_y: 0.0, shortest_y: 0.0 }
    }
}

impl StemInfo {
    /// `Stem_info::scale`.
    pub fn scale(&mut self, x: f64) {
        self.ideal_y *= x;
        self.shortest_y *= x;
    }
}

/// `int_list_to_slice`: the range of the numbers in a (possibly dotted) list.
fn int_list_to_slice(l: Value) -> R<Slice> {
    let mut s = Slice::empty();
    let mut l = l;
    while let Some(p) = l.as_pair() {
        if number::is_number(p.car()) {
            s.add_point(scm_to_int(p.car())?);
        }
        l = p.cdr();
    }
    Ok(s)
}

/// `Stem::set_beaming`: `static void set_beaming (Grob *, int, Direction d)`
pub fn set_beaming(me: &'static Grob, beam_count: i32, d: Direction) -> R<()> {
    let mut pair = me.get_property(sym!("beaming"))?;

    if !pair.is_pair() {
        pair = Value::cons(Value::NIL, Value::NIL);
        me.set_property(sym!("beaming"), pair)?;
    }

    // `index_get_cell` asserts a direction.
    assert_dir(d, "Stem::set_beaming")?;
    let cell = pair.as_pair().expect("beaming pair");
    let mut lst = if d == LEFT { cell.car() } else { cell.cdr() };
    if beam_count != 0 {
        for i in 0..beam_count {
            lst = Value::cons(Value::int(i64::from(i)), lst);
        }
    } else {
        lst = Value::FALSE;
    }

    if d == LEFT {
        cell.set_car(lst);
    } else {
        cell.set_cdr(lst);
    }
    Ok(())
}

/// `Stem::get_beaming`: `static int get_beaming (Grob *, Direction d)`
pub fn get_beaming(me: &'static Grob, d: Direction) -> R<i32> {
    let pair = me.get_property(sym!("beaming"))?;
    let Some(cell) = pair.as_pair() else { return Ok(0) };

    assert_dir(d, "Stem::get_beaming")?;
    let lst = if d == LEFT { cell.car() } else { cell.cdr() };
    if lst == Value::FALSE {
        return Ok(0);
    }

    // The list holds the vertical positions at which beams start or end
    // at this stem; `scm_length` fails for an improper list.
    match lst.list_to_vec() {
        Some(items) => Ok(items.len() as i32),
        None => error::wrong_type("length", 1, lst),
    }
}

/// `Stem::head_positions`: `static Interval head_positions (Grob *)`
pub fn head_positions(me: &'static Grob) -> R<Interval> {
    if head_count(me)? != 0 {
        let e = extremal_heads(me)?;
        let (Some(down), Some(up)) = (e[DOWN], e[UP]) else {
            return null_dereference("Stem::head_positions", "a missing extremal head");
        };
        // C++ leaves the order of the two calls open.
        let down_pos = staff_symbol_referencer::get_position(down)?;
        let up_pos = staff_symbol_referencer::get_position(up)?;
        return Ok(Interval::new(down_pos, up_pos));
    }
    Ok(Interval::EMPTY)
}

/// `Stem::chord_start_y`: `static Real chord_start_y (Grob *)`
pub fn chord_start_y(me: &'static Grob) -> R<f64> {
    if head_count(me)? != 0 {
        let Some(last) = last_head(me)? else {
            return null_dereference("Stem::chord_start_y", "the last head of a stem without direction");
        };
        return Ok(staff_symbol_referencer::get_position(last)? * staff_symbol_referencer::staff_space(me)? * 0.5);
    }

    Ok(0.0)
}

/// `Stem::set_stem_positions`: `static void set_stem_positions (Grob *, Real, Real)`
pub fn set_stem_positions(me: &'static Grob, se: f64, fc: f64) -> R<()> {
    // todo: margins
    let d = get_grob_direction(me)?;

    let beam = Grob::unsmob(me.get_object(sym!("beam"))?);
    if d != CENTER && is_normal_stem(me)? {
        let hp = head_positions(me)?;
        let dir_again = get_grob_direction(me)?;
        assert_dir(dir_again, "Stem::set_stem_positions")?;
        if d.sign() * hp.at(dir_again) >= se * d.sign() {
            me.warning("weird stem size, check for narrow beams");
        }
    }

    // Trigger note collision mechanisms.
    let stem_beg = internal_calc_stem_begin_position(me, false)?;
    let staff_space = staff_symbol_referencer::staff_space(me)?;
    let half_space = staff_space * 0.5;

    assert_dir(d, "Stem::set_stem_positions")?;
    let mut height = Interval::EMPTY;
    *height.at_mut(-d) = stem_beg * half_space;
    *height.at_mut(d) = contract(se, half_space, beam_end_corrective(me)?);

    let stemlet_length = me.get_property_real(sym!("stemlet-length"), 0.0)?;
    let stemlet = stemlet_length > 0.0;

    let lh = get_reference_head(me)?;

    if lh.is_none() {
        match (stemlet, beam) {
            (true, Some(beam)) => {
                let beam_translation = beam::get_beam_translation(beam)?;
                let beam_thickness = beam::get_beam_thickness(beam)?;
                let multiplicity = beam_multiplicity(me)?;
                let multiplicity_length = if multiplicity.is_empty() { 0 } else { multiplicity.at(RIGHT) - multiplicity.at(LEFT) };
                let beam_count = multiplicity_length + 1;

                *height.at_mut(-d) = contract_sub_mul(
                    height.at(d),
                    d.sign(),
                    contract(0.5, beam_thickness, beam_translation * f64::from(0.max(beam_count - 1))) + stemlet_length,
                );
            }
            (false, Some(_)) => *height.at_mut(-d) = height.at(d),
            (true, None) => me.programming_error("Can't have a stemlet without a beam."),
            (false, None) => {}
        }
    }

    me.set_property(sym!("stem-begin-position"), Value::real(height.at(-d) * 2.0 / staff_space))?;
    me.set_property(sym!("length"), Value::real(height.length() * 2.0 / staff_space))?;
    if fc != 0.0 {
        me.set_property(sym!("french-beaming-stem-adjustment"), Value::real(fc))?;
    }
    Ok(())
}

/// `Stem::support_head`: `static Grob *support_head (Grob *)`
///
/// The note head that determines the horizontal shift for up-stems.
/// Triggers the direction.
pub fn support_head(me: &'static Grob) -> R<Option<&'static Grob>> {
    let heads = extract_grob_set(Some(me), sym!("note-heads"))?;
    if heads.len() == 1 {
        return Ok(Some(heads[0]));
    }

    let d = get_grob_direction(me)?;

    // The width of the part of a head that is inside the stem, i.e.,
    // leftward of an up-stem or rightward of a down-stem.
    let inside_width = |head: &'static Grob| -> R<f64> {
        let x_ext = head.extent(Some(head), Axis::X)?;
        let attach = internal_calc_stem_offset_from_head(me, head, false)?;
        assert_dir(d, "Stem::support_head")?;
        Ok((x_ext.at(-d) - attach).abs())
    };

    // Choose the head with the widest part inside the stem
    // (`std::max_element`: the first of equals).
    let Some(&first) = heads.first() else { return first_head(me) };
    let mut largest = first;
    for &head in &heads[1..] {
        if inside_width(largest)? < inside_width(head)? {
            largest = head;
        }
    }
    Ok(Some(largest))
}

/// `Stem::head_count`: `static vsize head_count (Grob *)`
pub fn head_count(me: &'static Grob) -> R<usize> {
    pointer_group_interface::count(me, sym!("note-heads"))
}

/// `Stem::first_head`: `static Grob *first_head (Grob *)`
///
/// The note head which forms one end of the stem.  Triggers the direction.
pub fn first_head(me: &'static Grob) -> R<Option<&'static Grob>> {
    let d = get_grob_direction(me)?;
    if d != CENTER {
        return Ok(extremal_heads(me)?[-d]);
    }
    Ok(None)
}

/// `Stem::last_head`: `static Grob *last_head (Grob *)`
///
/// The note head opposite to the first head.
pub fn last_head(me: &'static Grob) -> R<Option<&'static Grob>> {
    let d = get_grob_direction(me)?;
    if d != CENTER {
        return Ok(extremal_heads(me)?[d]);
    }
    Ok(None)
}

/// `Stem::extremal_heads_if`: `static Drul_array<Grob *> extremal_heads_if (Grob *me, bool (*predicate) (Grob *))`
///
/// (bottom head, top head), accepting only the heads that satisfy the
/// predicate; nothing if no head satisfies it.  `me` could be a NoteColumn
/// rather than a Stem.
pub fn extremal_heads_if(me: &'static Grob, predicate: impl Fn(&'static Grob) -> R<bool>) -> R<Drul<Option<&'static Grob>>> {
    let inf = i32::MAX;
    let mut extpos = Drul::new(inf, -inf);

    let mut exthead: Drul<Option<&'static Grob>> = Drul::new(None, None);
    let heads = extract_grob_set(Some(me), sym!("note-heads"))?;

    for n in heads {
        if !predicate(n)? {
            continue;
        }

        let p = staff_symbol_referencer::get_rounded_position(n)?;
        // Below the lowest note; of a unison, the FIRST one is taken.
        if p < extpos[DOWN] {
            exthead[DOWN] = Some(n);
            extpos[DOWN] = p;
        }
        // At or above the highest note; of a unison, the LAST one is taken.
        if p >= extpos[UP] {
            exthead[UP] = Some(n);
            extpos[UP] = p;
        }
    }
    Ok(exthead)
}

/// `Stem::extremal_heads`: `static Drul_array<Grob *> extremal_heads (Grob *)`
///
/// (bottom head, top head).
pub fn extremal_heads(me: &'static Grob) -> R<Drul<Option<&'static Grob>>> {
    extremal_heads_if(me, |_| Ok(true))
}

/// `Stem::extremal_heads`, the Scheme callback `ly:stem::extremal-heads`.
pub fn extremal_heads_callback(smob: Value) -> R {
    let me = item_arg("extremal_heads", 1, smob)?;
    let heads = extremal_heads(me.grob())?;
    Ok(Value::cons(heads[DOWN].map_or(Value::NIL, Grob::self_scm), heads[UP].map_or(Value::NIL, Grob::self_scm)))
}

/// `Stem::note_head_positions`: `static std::vector<int> note_head_positions (Grob *, bool filter = false)`
///
/// The staff positions, in ascending order.  With `filter`, only the main
/// column of note heads is included.
pub fn note_head_positions(me: &'static Grob, filter: bool) -> R<Vec<i32>> {
    let mut ps = Vec::new();
    let heads = extract_grob_set(Some(me), sym!("note-heads"))?;
    let xref = common_refpoint_of_array(&heads, Some(me), Axis::X);
    let filter_stemless = filter && is_invisible(me)?;

    for &n in heads.iter().rev() {
        if filter {
            // The main column can include smaller notes that are shifted to
            // align with normal notes: with Emmentaler, a quarter-note head
            // sharing an up-stem with a half-note head is offset by about
            // 0.0732, and a harmonic head centred on a normal whole note by
            // about 0.331.
            //
            // Limiting this check to whole-note harmonics is illogical, but
            // keeps the decisions of the note collision in other cases.
            let filter_centered = filter_stemless && n.get_property(sym!("style"))? == sym!("harmonic");
            let tolerated = if filter_centered { Interval::new(0.0, 0.375) } else { Interval::new(0.0, 0.0) };
            let x = n.relative_coordinate(xref, Axis::X)?;
            if !tolerated.contains(x) {
                continue;
            }
        }
        let p = staff_symbol_referencer::get_rounded_position(n)?;

        ps.push(p);
    }

    ps.sort();
    Ok(ps)
}

/// `Stem::add_head`: `static void add_head (Grob *me, Grob *n)`
pub fn add_head(me: &'static Grob, n: &'static Grob) -> R<()> {
    n.set_object(sym!("stem"), me.self_scm());

    if has_interface(Some(n), sym!("note-head-interface")) {
        pointer_group_interface::add_grob(me, sym!("note-heads"), n)?;
    } else if has_interface(Some(n), sym!("rest-interface")) {
        pointer_group_interface::add_grob(me, sym!("rests"), n)?;
    }
    Ok(())
}

/// `Stem::is_invisible`: `static bool is_invisible (Grob *)`
pub fn is_invisible(me: &'static Grob) -> R<bool> {
    if is_normal_stem(me)? {
        Ok(false)
    } else if head_count(me)? != 0 {
        Ok(true)
    } else {
        // Without note heads, stemlets might be wanted.
        Ok(0.0 == me.get_property_real(sym!("stemlet-length"), 0.0)?)
    }
}

/// `Stem::is_normal_stem`: `static bool is_normal_stem (Grob *)`
pub fn is_normal_stem(me: &'static Grob) -> R<bool> {
    if head_count(me)? == 0 {
        return Ok(false);
    }

    Ok(scm_to_int(me.get_property(sym!("duration-log"))?)? >= 1)
}

/// `Stem::pure_height`, the Scheme callback `ly:stem::pure-height`.
pub fn pure_height(smob: Value, _start: Value, _end: Value) -> R {
    let me = assert_smob::<Grob>("pure_height", 1, smob, "Grob")?;
    Ok(internal_pure_height(me, true)?.to_value())
}

/// `Stem::internal_pure_height`: `static Interval internal_pure_height (Grob *, bool)`
pub fn internal_pure_height(me: &'static Grob, calc_beam: bool) -> R<Interval> {
    if !is_normal_stem(me)? {
        return Ok(Interval::new(0.0, 0.0));
    }

    let beam = Grob::unsmob(me.get_object(sym!("beam"))?);

    let mut iv = internal_height(me, false)?;

    let Some(beam) = beam else { return Ok(iv) };
    if calc_beam {
        let mut overshoot = Interval::EMPTY;
        let dir = get_grob_direction(me)?;
        for d in [DOWN, UP] {
            *overshoot.at_mut(d) = if d == dir { dir.sign() * f64::INFINITY } else { iv.at(d) };
        }

        let mut heights: Vec<Interval> = Vec::new();
        let mut my_stems: Vec<&'static Grob> = Vec::new();
        let normal_stems = extract_grob_set(Some(beam), sym!("normal-stems"))?;
        for &stem in &normal_stems {
            if get_grob_direction(stem)? == dir {
                if stem != me {
                    heights.push(internal_pure_height(stem, false)?);
                } else {
                    heights.push(iv);
                }
                my_stems.push(stem);
            }
        }
        // Look for cross-staff effects.
        let mut coords: Vec<f64> = Vec::new();
        let common = common_refpoint_of_array(&my_stems, Some(me), Axis::Y);
        let mut min_pos = f64::INFINITY;
        let mut max_pos = f64::NEG_INFINITY;
        for (i, stem) in my_stems.iter().enumerate() {
            coords.push(stem.pure_relative_y_coordinate(common, 0, INT_MAX)?);
            min_pos = cxx_min(min_pos, coords[i]);
            max_pos = cxx_max(max_pos, coords[i]);
        }
        for (i, height) in heights.iter_mut().enumerate() {
            assert_dir(dir, "Stem::internal_pure_height")?;
            *height.at_mut(dir) += if dir == DOWN { coords[i] - max_pos } else { coords[i] - min_pos };
        }

        for height in &heights {
            iv.unite(*height);
        }

        for (i, stem) in my_stems.iter().enumerate() {
            cache_pure_height(stem, iv, heights[i])?;
        }
        iv.intersect(overshoot);
    }

    Ok(iv)
}

/// `Stem::cache_pure_height`: `static void cache_pure_height (Grob *, Interval, Interval)`
pub fn cache_pure_height(me: &'static Grob, iv: Interval, my_iv: Interval) -> R<()> {
    let mut iv = iv;
    let mut overshoot = Interval::EMPTY;
    let dir = get_grob_direction(me)?;
    for d in [DOWN, UP] {
        *overshoot.at_mut(d) = if d == dir { dir.sign() * f64::INFINITY } else { my_iv.at(d) };
    }

    iv.intersect(overshoot);
    let Some(item) = me.as_item() else {
        return null_dereference("Stem::cache_pure_height", "a stem that is not an item");
    };
    item.cache_pure_height(iv);
    Ok(())
}

/// `Stem::calc_stem_end_position`, the Scheme callback `ly:stem::calc-stem-end-position`.
pub fn calc_stem_end_position(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_stem_end_position", 1, smob, "Grob")?;
    Ok(Value::real(internal_calc_stem_end_position(me, true)?))
}

/// `Stem::pure_calc_stem_end_position`, the Scheme callback `ly:stem::pure-calc-stem-end-position`.
pub fn pure_calc_stem_end_position(smob: Value, _start: Value, _end: Value) -> R {
    let me = assert_smob::<Grob>("pure_calc_stem_end_position", 1, smob, "Grob")?;
    Ok(Value::real(internal_calc_stem_end_position(me, false)?))
}

/// `Stem::internal_calc_stem_end_position`: `static Real internal_calc_stem_end_position (Grob *, bool)`
pub fn internal_calc_stem_end_position(me: &'static Grob, calc_beam: bool) -> R<f64> {
    if head_count(me)? == 0 {
        return Ok(0.0);
    }

    let beam = get_beam(me)?;
    let ss = staff_symbol_referencer::staff_space(me)?;
    let dir = get_grob_direction(me)?;

    if let Some(beam) = beam
        && calc_beam
    {
        beam.get_property(sym!("quantized-positions"))?;
        let length = me.get_property_real(sym!("length"), 0.0)?;
        return Ok(contract(dir.sign(), me.get_property_real(sym!("stem-begin-position"), 0.0)?, length));
    }

    // WARNING: in half spaces.
    let details = me.get_property(sym!("details"))?;
    let durlog = duration_log(me)?;

    let staff_rad = staff_symbol_referencer::staff_radius(me)?;
    let mut length = 7.0;
    let s = ly_assoc_get(sym!("lengths"), details, Value::NIL)?;
    if s.is_pair() {
        let elem = robust_list_ref(durlog - 2, s)?;
        let len = match elem.as_pair() {
            Some(p) => {
                if dir == DOWN {
                    p.cdr()
                } else {
                    p.car()
                }
            }
            None => elem,
        };
        length = 2.0 * scm_to_double(len)?;
    }

    // Stems in unnatural (forced) direction should be shortened,
    // according to [Roush & Gourlay].
    let hp = head_positions(me)?;
    if dir != CENTER && dir.sign() * hp.at(dir) >= 0.0 {
        let sshorten = ly_assoc_get(sym!("stem-shorten"), details, Value::NIL)?;
        let scm_shorten = if sshorten.is_pair() { robust_list_ref((duration_log(me)? - 2).max(0), sshorten)? } else { Value::NIL };
        let shorten_property = 2.0 * to_real(scm_shorten, 0.0);
        // The change in length between full-size and shortened stems is
        // executed gradually; the "transition area" are the stems between
        // full-sized and fully shortened ones.
        let quarter_stem_length = 2.0 * scm_to_double(robust_list_ref(0, s)?)?;
        // The difference in length between consecutive stem lengths in the
        // transition area: the bigger the difference between full-sized
        // and shortened stems, the bigger the step (but not greater than
        // 1/2 and not smaller than 1/4).  The value 6 is heuristic; it
        // determines the steepness of the transition slope.
        let shortening_step = cxx_min(cxx_max(0.25, shorten_property / 6.0), 0.5);
        // Shortening of unflagged stems should begin on the first stem
        // that sticks more than 1 staff space (2 units) out of the staff.
        // Shortening of flagged stems begins at the same moment, but not
        // earlier than on the middle line note.
        let which_step = cxx_min(1.0, contract_sub_mul(quarter_stem_length, 2.0, staff_rad) - 2.0) + hp.at(dir).abs();
        let shorten = cxx_min(cxx_max(0.0, shortening_step * which_step), shorten_property);

        length -= shorten;
    }

    length *= me.get_property_real(sym!("length-fraction"), 1.0)?;

    // Tremolo stuff.
    let t_flag = Grob::unsmob(me.get_object(sym!("tremolo-flag"))?);
    if let Some(t_flag) = t_flag
        && (Grob::unsmob(me.get_object(sym!("beam"))?).is_none() || !calc_beam)
    {
        // Crude hack: add extra space if a tremolo flag is there.  This
        // cannot be done for the beam, as that would loop (the stencil of
        // the tremolo looks at the beam).
        let mut minlen = 1.0 + 2.0 * stem_tremolo::vertical_length(t_flag)? / ss;

        // The whole extent of the flag is not added, because the tremolo
        // and the flag can overlap partly; the beam translation is a good
        // approximation.
        if durlog >= 3 {
            let beam_trans = stem_tremolo::get_beam_translation(t_flag)?;
            // The obvious choice is (durlog - 2) here, but a bit more space is needed.
            minlen = contract(2.0 * (f64::from(durlog) - 1.5), beam_trans, minlen);

            // Up-stems need even a little more space to avoid collisions.
            // This needs to be in sync with the tremolo positioning code
            // in `Stem_tremolo::print`.
            if dir == UP {
                minlen += beam_trans;
            }
        }
        length = cxx_max(length, minlen + 1.0);
    }

    let mut stem_end = if dir != CENTER { contract(dir.sign(), length, hp.at(dir)) } else { 0.0 };

    let no_extend = me.get_property_bool(sym!("no-stem-extend"))?;
    if !no_extend && dir.sign() * stem_end < 0.0 {
        stem_end = 0.0;
    }

    Ok(stem_end)
}

/// `Stem::duration_log`: `static int duration_log (Grob *)`
///
/// The log of the duration (the number of hooks on the flag minus two).
pub fn duration_log(me: &'static Grob) -> R<i32> {
    let s = me.get_property(sym!("duration-log"))?;
    if number::is_number(s) { scm_to_int(s) } else { Ok(2) }
}

/// `Stem::calc_positioning_done`, the Scheme callback `ly:stem::calc-positioning-done`.
pub fn calc_positioning_done(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_positioning_done", 1, smob, "Grob")?;
    if head_count(me)? == 0 {
        return Ok(Value::TRUE);
    }

    me.set_property(sym!("positioning-done"), Value::TRUE)?;

    let mut heads = extract_grob_set(Some(me), sym!("note-heads"))?;
    cxx_sort::sort_by(&mut heads, |a, b| staff_symbol_referencer::position_less(a, b))?;
    let dir = get_strict_grob_direction(me)?;

    if dir < CENTER {
        heads.reverse();
    }

    let thick = thickness(me)?;

    // Align the other heads relative to the "support head".
    if heads.len() > 1 {
        let i_am_invisible = is_invisible(me)?;
        let Some(sup) = support_head(me)? else {
            return null_dereference("Stem::calc_positioning_done", "a stem without a support head");
        };
        let stem_offset = internal_calc_stem_offset_from_head(me, sup, false)?;
        for &h in &heads {
            if h == sup {
                // The calculations below would not move the support head
                // relative to itself.
                continue;
            }

            // In a whole-note chord, harmonic heads are centred on the
            // normal heads.  Otherwise, all heads are attached to the stem
            // as defined by the font.
            let amount = if i_am_invisible && h.get_property(sym!("style"))? == sym!("harmonic") {
                let sup_extent = sup.extent(Some(sup), Axis::X)?;
                let h_extent = h.extent(Some(h), Axis::X)?;
                sup_extent.center() - h_extent.center()
            } else {
                let h_offset = internal_calc_stem_offset_from_head(me, h, false)?;
                stem_offset - h_offset
            };

            // Empty heads can produce NaN.
            if !amount.is_nan() {
                h.translate_axis(amount, Axis::X);
            }
        }
    }

    let mut parity = true;
    let mut lastpos = staff_symbol_referencer::get_position(heads[0])?;
    let threshold = to_int_or(me.get_property(sym!("note-collision-threshold"))?, 1);
    for (i, &head) in heads.iter().enumerate().skip(1) {
        let p = staff_symbol_referencer::get_position(head)?;
        let dy = (lastpos - p).abs();

        // dy should always be 0.5, 0.0, 1.0, but there is a safety margin
        // for rounding errors.
        if dy < 0.1 + f64::from(threshold) {
            if parity {
                // The glyph's 'breapth' value is not included.
                let ell = head.extent(Some(head), Axis::X)?.right;

                let d = get_grob_direction(me)?;

                // Reversed heads (i.e., heads on the other side of the
                // stem) should be shifted by `ell - thickness`, but this
                // looks too crowded, so they are only shifted by
                // `ell - 0.5*thickness`.  Hence normal heads overlap the
                // stem by 100%, reversed heads only by 50%.
                let mut reverse_overlap = 0.5;

                // However, the first reverse head has to be shifted even
                // less if it has the same vertical position as the first
                // head, or there will be a gap because of the head slant
                // (issue 346).
                if i == 1 && dy < 0.1 {
                    reverse_overlap = 1.1;
                }

                if is_invisible(me)? {
                    if duration_log(me)? >= 0 {
                        // Semibreves are positioned considerably nearer, to
                        // be recognizable as part of the chord rather than
                        // being a parallel voice.
                        reverse_overlap = 2.0;
                    } else {
                        // Breves and longer are offset 'exactly' so that
                        // the vertical lines to the left and right of the
                        // note heads align, which the glyphs guarantee.
                        reverse_overlap = 0.0;
                    }
                }

                head.translate_axis(contract_sub_mul(ell, thick, reverse_overlap) * d.sign(), Axis::X);
            }
            parity = !parity;
        } else {
            parity = true;
        }

        lastpos = p;
    }

    Ok(Value::TRUE)
}

/// `Stem::calc_direction`, the Scheme callback `ly:stem::calc-direction`.
pub fn calc_direction(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_direction", 1, smob, "Grob")?;

    let dir;
    if let Some(beam) = Grob::unsmob(me.get_object(sym!("beam"))?) {
        // The beam's direction callback sets the directions of its stems.
        beam.get_property(sym!("direction"))?;
        dir = get_grob_direction(me)?;
    } else {
        let dd = me.get_property(sym!("default-direction"))?;
        dir = Direction::from_value(dd);
        if dir == CENTER {
            return me.get_property(sym!("neutral-direction"));
        }
    }

    Ok(dir.to_value())
}

/// `Stem::calc_default_direction`, the Scheme callback `ly:stem::calc-default-direction`.
pub fn calc_default_direction(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_default_direction", 1, smob, "Grob")?;

    let mut dir = CENTER;
    if head_count(me)? != 0 {
        let staff_center = 0.0;
        let hp = head_positions(me)?;
        let udistance = (UP.sign() * hp.at(UP) - staff_center) as i32;
        let ddistance = (DOWN.sign() * hp.at(DOWN) - staff_center) as i32;

        dir = Direction((ddistance - udistance).signum());
    }

    Ok(dir.to_value())
}

/// `Stem::height`, the Scheme callback `ly:stem::height`.
///
/// The height property is necessary to trigger quantized beam positions;
/// otherwise the height of the stencil would do.
pub fn height(smob: Value) -> R {
    let me = assert_smob::<Grob>("height", 1, smob, "Grob")?;
    Ok(internal_height(me, true)?.to_value())
}

/// `Stem::get_reference_head`: `static Grob *get_reference_head (Grob *)`
pub fn get_reference_head(me: &'static Grob) -> R<Option<&'static Grob>> {
    if me.get_property_bool(sym!("avoid-note-head"))? { last_head(me) } else { first_head(me) }
}

/// `Stem::beam_end_corrective`: `static Real beam_end_corrective (Grob *)`
pub fn beam_end_corrective(me: &'static Grob) -> R<f64> {
    let beam = Grob::unsmob(me.get_object(sym!("beam"))?);
    let mut dir = get_grob_direction(me)?;
    if let Some(beam) = beam {
        if dir == CENTER {
            warn::programming_error("no stem direction", "");
            dir = UP;
        }
        return Ok(dir.sign() * beam::get_beam_thickness(beam)? * 0.5);
    }
    Ok(0.0)
}

/// `Stem::internal_height`: `static Interval internal_height (Grob *, bool)`
pub fn internal_height(me: &'static Grob, calc_beam: bool) -> R<Interval> {
    let beam = get_beam(me)?;
    if !is_valid_stem(me)? && beam.is_none() {
        return Ok(Interval::EMPTY);
    }

    let dir = get_grob_direction(me)?;

    if let Some(beam) = beam
        && calc_beam
    {
        // Trigger set-stem-lengths.
        beam.get_property(sym!("quantized-positions"))?;
    }

    // If there is a beam but no stem, slope calculations depend on this
    // routine to return where the stem end /would/ be.
    if calc_beam && beam.is_none() && as_stencil(me.get_property(sym!("stencil"))?).is_none() {
        return Ok(Interval::EMPTY);
    }

    let y1_scm = if calc_beam {
        me.get_property(sym!("stem-begin-position"))?
    } else {
        me.get_pure_property(sym!("stem-begin-position"), 0, INT_MAX)?
    };
    let y1 = to_real(y1_scm, 0.0);

    let length_scm = if calc_beam { me.get_property(sym!("length"))? } else { me.get_pure_property(sym!("length"), 0, INT_MAX)? };
    let y2 = contract(dir.sign(), to_real(length_scm, 0.0), y1);

    let half_space = staff_symbol_referencer::staff_space(me)? * 0.5;

    let stem_y = Interval::new(cxx_min(y1, y2), cxx_max(y2, y1)) * half_space;

    Ok(stem_y)
}

/// `Stem::width`, the Scheme callback `ly:stem::width`.
pub fn width(e: Value) -> R {
    let me = assert_smob::<Grob>("width", 1, e, "Grob")?;

    let mut r;
    if is_invisible(me)? {
        r = Interval::EMPTY;
    } else {
        r = Interval::new(-1.0, 1.0);
        r *= thickness(me)? / 2.0;
    }

    Ok(r.to_value())
}

/// `Stem::thickness`: `static Real thickness (Grob *)`
pub fn thickness(me: &'static Grob) -> R<f64> {
    Ok(scm_to_double(me.get_property(sym!("thickness"))?)? * staff_symbol_referencer::line_thickness(me)?)
}

/// `Stem::calc_stem_begin_position`, the Scheme callback `ly:stem::calc-stem-begin-position`.
pub fn calc_stem_begin_position(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_stem_begin_position", 1, smob, "Grob")?;
    Ok(Value::real(internal_calc_stem_begin_position(me, true)?))
}

/// `Stem::pure_calc_stem_begin_position`, the Scheme callback `ly:stem::pure-calc-stem-begin-position`.
pub fn pure_calc_stem_begin_position(smob: Value, _start: Value, _end: Value) -> R {
    let me = assert_smob::<Grob>("pure_calc_stem_begin_position", 1, smob, "Grob")?;
    Ok(Value::real(internal_calc_stem_begin_position(me, false)?))
}

/// `Stem::internal_calc_stem_begin_position`: `static Real internal_calc_stem_begin_position (Grob *, bool)`
pub fn internal_calc_stem_begin_position(me: &'static Grob, calc_beam: bool) -> R<f64> {
    let beam = get_beam(me)?;
    let ss = staff_symbol_referencer::staff_space(me)?;
    if let Some(beam) = beam
        && calc_beam
    {
        beam.get_property(sym!("quantized-positions"))?;
        return me.get_property_real(sym!("stem-begin-position"), 0.0);
    }

    let Some(lh) = get_reference_head(me)? else { return Ok(0.0) };

    let mut pos = staff_symbol_referencer::get_position(lh)?;

    if let Some(head) = first_head(me)? {
        let head_height = head.extent(Some(head), Axis::Y)?;
        let mut y_attach = note_head::stem_attachment_coordinate(head, Axis::Y)?;

        y_attach = head_height.linear_combination(y_attach);
        // Empty heads give something infinite.
        if y_attach.is_finite() {
            pos += y_attach * 2.0 / ss;
        }
    }

    Ok(pos)
}

/// `Stem::pure_calc_length`, the Scheme callback `ly:stem::pure-calc-length`.
pub fn pure_calc_length(smob: Value, _start: Value, _end: Value) -> R {
    let me = assert_smob::<Grob>("pure_calc_length", 1, smob, "Grob")?;
    let beg = to_real(me.get_pure_property(sym!("stem-begin-position"), 0, INT_MAX)?, 0.0);
    let res = (internal_calc_stem_end_position(me, false)? - beg).abs();
    Ok(Value::real(res))
}

/// `Stem::calc_length`, the Scheme callback `ly:stem::calc-length`.
pub fn calc_length(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_length", 1, smob, "Grob")?;
    if Grob::unsmob(me.get_object(sym!("beam"))?).is_some() {
        me.programming_error("ly:stem::calc-length called but will not be used for beamed stem.");
        return Ok(Value::real(0.0));
    }

    let beg = me.get_property_real(sym!("stem-begin-position"), 0.0)?;
    let res = (internal_calc_stem_end_position(me, true)? - beg).abs();
    Ok(Value::real(res))
}

/// `Stem::is_valid_stem`: `static bool is_valid_stem (Grob *)`
/// (upstream also accepts a null grob, for which it answers false).
pub fn is_valid_stem(me: &'static Grob) -> R<bool> {
    // TODO upstream: make the stem start a direction?  This is required to
    // avoid stems passing in tablature chords.
    let lh = get_reference_head(me)?;
    let beam = Grob::unsmob(me.get_object(sym!("beam"))?);

    if lh.is_none() && beam.is_none() {
        return Ok(false);
    }

    if is_invisible(me)? {
        return Ok(false);
    }

    Ok(true)
}

/// `Stem::print`, the Scheme callback `ly:stem::print`.
pub fn print(smob: Value) -> R {
    let me = assert_smob::<Grob>("print", 1, smob, "Grob")?;
    if !is_valid_stem(me)? {
        return Ok(Value::NIL);
    }

    let dir = get_grob_direction(me)?;
    let y1 = me.get_property_real(sym!("stem-begin-position"), 0.0)?;
    let mut stem_length = me.get_property_real(sym!("length"), 0.0)?;
    let fb_stem_adjustment = me.get_property_real(sym!("french-beaming-stem-adjustment"), 0.0)?;

    let half_space = staff_symbol_referencer::staff_space(me)? * 0.5;

    // Shorten inner French beams (for printing).
    stem_length -= fb_stem_adjustment;
    let y2 = contract(dir.sign(), stem_length, y1);

    let mut stem_y = Interval::new(cxx_min(y1, y2), cxx_max(y2, y1)) * half_space;

    assert_dir(dir, "Stem::print")?;
    *stem_y.at_mut(dir) -= beam_end_corrective(me)?;

    let stem_width = thickness(me)?;
    let blot = layout_of(me)?.get_dimension(sym!("blot-diameter"))?;

    let b = Box::new(Interval::new(-stem_width / 2.0, stem_width / 2.0), stem_y);

    let mut mol = Stencil::default();
    let ss = stencil::round_filled_box(b, blot);
    mol.add_stencil(&ss);

    Ok(mol.to_value())
}

/// `Stem::internal_calc_stem_offset_from_head`: `static Real internal_calc_stem_offset_from_head (Grob *me, Grob *head, bool center_invisible = false)`
pub fn internal_calc_stem_offset_from_head(me: &'static Grob, head: &'static Grob, center_invisible: bool) -> R<f64> {
    let head_wid = head.extent(Some(head), Axis::X)?;

    // To align the notes associated with this stem (whether the stem is
    // visible or not), the attachment point specified by the font is always
    // used.  When finally setting the stem offset, an invisible stem is
    // centred on the support head because some things depend on that
    // (e.g., tremolo marks).
    let attach = if center_invisible && is_invisible(me)? { 0.0 } else { note_head::stem_attachment_coordinate(head, Axis::X)? };

    let real_attach = head_wid.linear_combination(attach);
    let mut r = if real_attach.is_nan() { 0.0 } else { real_attach };

    // If not centred: correct for the stem thickness.
    // The epsilon compensates rounding in the font.
    let epsilon = 1e-3;
    let style_scm = head.get_property(sym!("style"))?;
    let style = style_scm.symbol_name().unwrap_or("default");
    if attach.abs() > epsilon && style != "neomensural" && style != "petrucci" && style != "blackpetrucci" && style != "semipetrucci" {
        let d = get_grob_direction(me)?;
        let mut rule_thick = thickness(me)?;
        if style == "mensural" {
            rule_thick /= -2.0;
        }
        r = contract(-d.sign() * rule_thick, 0.5, r);
    }
    Ok(r)
}

/// `Stem::offset_callback`, the Scheme callback `ly:stem::offset-callback`.
///
/// Moves the stem to the right of the note head if it is up.
pub fn offset_callback(smob: Value) -> R {
    let me = assert_smob::<Grob>("offset_callback", 1, smob, "Grob")?;

    let rests = extract_grob_set(Some(me), sym!("rests"))?;
    if let Some(&rest) = rests.last() {
        let r = robust_relative_extent(rest, Some(rest), Axis::X)?.center();
        return Ok(Value::real(r));
    }

    if let Some(head) = support_head(me)? {
        return Ok(Value::real(internal_calc_stem_offset_from_head(me, head, true)?));
    }

    warn::programming_error("Weird stem.", "");
    Ok(Value::real(0.0))
}

/// `Stem::get_beam`: `static Spanner *get_beam (Grob *)`
pub fn get_beam(me: &'static Grob) -> R<Option<Spanner>> {
    Ok(Spanner::unsmob(me.get_object(sym!("beam"))?))
}

/// `Stem::get_stem_info`: `static Stem_info get_stem_info (Grob *)`
pub fn get_stem_info(me: &'static Grob) -> R<StemInfo> {
    let dir = get_grob_direction(me)?;

    let scm_info = me.get_property(sym!("stem-info"))?;
    let ideal_y = scm_to_double(scm_info.car()?)?;
    let shortest_y = scm_to_double(scm_info.cdr()?.car()?)?;
    Ok(StemInfo { dir, ideal_y, shortest_y })
}

/// `Stem::calc_stem_info`, the Scheme callback `ly:stem::calc-stem-info`.
pub fn calc_stem_info(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_stem_info", 1, smob, "Grob")?;

    let mut my_dir = get_grob_direction(me)?;
    if my_dir == CENTER {
        warn::programming_error("no stem dir set", "");
        my_dir = UP;
    }

    let staff_space = staff_symbol_referencer::staff_space(me)?;
    let beam = get_beam(me)?;

    if let Some(beam) = beam {
        beam.get_property(sym!("beaming"))?;
    }
    let Some(beam) = beam else {
        return null_dereference("Stem::calc_stem_info", "a stem without a beam");
    };
    let beam = beam.grob();

    let beam_translation = beam::get_beam_translation(beam)?;
    let beam_thickness = beam::get_beam_thickness(beam)?;
    let beam_count = beam::get_direction_beam_count(beam, my_dir)?;
    let length_fraction = me.get_property_real(sym!("length-fraction"), 1.0)?;

    // Simple standard stem length.
    let details = me.get_property(sym!("details"))?;
    let mut lengths = ly_assoc_get(sym!("beamed-lengths"), details, Value::NIL)?;

    let mut ideal_length = if lengths.is_pair() {
        // The stem only extends to the centre of the beam.
        contract_mul_sub(scm_to_double(robust_list_ref(beam_count - 1, lengths)?)? * staff_space, length_fraction, 0.5 * beam_thickness)
    } else {
        0.0
    };

    // Condition: sane minimum free stem length (chord to beams).
    lengths = ly_assoc_get(sym!("beamed-minimum-free-lengths"), details, Value::NIL)?;

    let ideal_minimum_free =
        if lengths.is_pair() { scm_to_double(robust_list_ref(beam_count - 1, lengths)?)? * staff_space * length_fraction } else { 0.0 };

    let mut height_of_my_trem = 0.0;
    let trem = Grob::unsmob(me.get_object(sym!("tremolo-flag"))?);
    if let Some(trem) = trem {
        // A bit of space is hacked in around the tremolo.
        height_of_my_trem = stem_tremolo::vertical_length(trem)? + beam_translation;
    }

    // It seems that also for the ideal minimum length, the maximum beam
    // count (for this direction) must be used:
    //   \score { \relative c'' { a8[ a32] } }
    // must be horizontal.
    let height_of_my_beams = contract(f64::from(beam_count - 1), beam_translation, beam_thickness);

    // The stem only extends to the centre of the beam.
    let ideal_minimum_length = contract_sub_mul(ideal_minimum_free + height_of_my_beams + height_of_my_trem, 0.5, beam_thickness);

    ideal_length = cxx_max(ideal_length, ideal_minimum_length);

    // Convert to a Y position, calculated for dir == UP; in staff positions.
    let note_start = head_positions(me)?.at(my_dir) * 0.5 * my_dir.sign() * staff_space;
    let mut ideal_y = note_start + ideal_length;

    // Conditions for the Y position: the lowest beam of an (UP) beam must
    // never be lower than the second staff line, and the highest one never
    // lower than the middle staff line, just as normal stems.  Not for
    // grace beams, and not for knees.
    let no_extend = me.get_property_bool(sym!("no-stem-extend"))?;
    let is_knee = beam.get_property_bool(sym!("knee"))?;
    if !no_extend && !is_knee {
        // The highest beam of an (UP) beam must never be lower than the
        // middle staff line.
        ideal_y = cxx_max(ideal_y, 0.0);
        // The lowest beam of an (UP) beam must never be lower than the
        // second staff line.
        ideal_y = cxx_max(ideal_y, -staff_space - beam_thickness + height_of_my_beams);
    }

    ideal_y -= beam.get_property_real(sym!("shorten"), 0.0)?;

    let bemfl = ly_assoc_get(sym!("beamed-extreme-minimum-free-lengths"), details, Value::NIL)?;

    let minimum_free =
        if bemfl.is_pair() { scm_to_double(robust_list_ref(beam_count - 1, bemfl)?)? * staff_space * length_fraction } else { 0.0 };

    // The stem only extends to the centre of the beam.
    let minimum_length = contract_sub_mul(cxx_max(minimum_free, height_of_my_trem) + height_of_my_beams, 0.5, beam_thickness);

    ideal_y *= my_dir.sign();
    let minimum_y = note_start + minimum_length;
    let shortest_y = minimum_y * my_dir.sign();

    Ok(Value::list(&[Value::real(ideal_y), Value::real(shortest_y)]))
}

/// `Stem::beam_multiplicity`: `static Slice beam_multiplicity (Grob *)`
pub fn beam_multiplicity(me: &'static Grob) -> R<Slice> {
    let beaming = me.get_property(sym!("beaming"))?;
    let mut le = int_list_to_slice(beaming.car()?)?;
    let ri = int_list_to_slice(beaming.cdr()?)?;
    le.unite(ri);
    Ok(le)
}

/// `Stem::is_cross_staff`: `static bool is_cross_staff (Grob *)`
pub fn is_cross_staff(me: &'static Grob) -> R<bool> {
    match Grob::unsmob(me.get_object(sym!("beam"))?) {
        Some(beam) => beam::is_cross_staff(beam),
        None => Ok(false),
    }
}

/// `Stem::calc_cross_staff`, the Scheme callback `ly:stem::calc-cross-staff`.
pub fn calc_cross_staff(smob: Value) -> R {
    // Upstream does not check the argument.
    let me = assert_smob::<Grob>("calc_cross_staff", 1, smob, "Grob")?;
    Ok(Value::bool(is_cross_staff(me)?))
}

/// `Stem::flag`: `static Grob *flag (Grob *)`
pub fn flag(me: &'static Grob) -> R<Option<&'static Grob>> {
    Ok(Grob::unsmob(me.get_object(sym!("flag"))?))
}

/// `Stem::get_default_dir`: `static Direction get_default_dir (Grob *)`.
/// Upstream declares this function but defines it nowhere.
pub fn get_default_dir(me: &'static Grob) -> R<Direction> {
    let _ = me;
    unported("Stem::get_default_dir")
}

/// `Stem::set_spacing_hints`: `static void set_spacing_hints (Grob *)`.
/// Upstream declares this function but defines it nowhere.
pub fn set_spacing_hints(me: &'static Grob) -> R<()> {
    let _ = me;
    unported("Stem::set_spacing_hints")
}

pub(crate) fn init() {
    prim!("ly:stem::extremal-heads", 1, 0, false, |a| extremal_heads_callback(a[0]));
    prim!("ly:stem::print", 1, 0, false, |a| print(a[0]));
    prim!("ly:stem::calc-default-direction", 1, 0, false, |a| calc_default_direction(a[0]));
    prim!("ly:stem::offset-callback", 1, 0, false, |a| offset_callback(a[0]));
    prim!("ly:stem::calc-direction", 1, 0, false, |a| calc_direction(a[0]));
    prim!("ly:stem::calc-length", 1, 0, false, |a| calc_length(a[0]));
    prim!("ly:stem::pure-calc-length", 3, 0, false, |a| pure_calc_length(a[0], a[1], a[2]));
    prim!("ly:stem::calc-stem-begin-position", 1, 0, false, |a| calc_stem_begin_position(a[0]));
    prim!("ly:stem::pure-calc-stem-begin-position", 3, 0, false, |a| pure_calc_stem_begin_position(a[0], a[1], a[2]));
    prim!("ly:stem::calc-stem-end-position", 1, 0, false, |a| calc_stem_end_position(a[0]));
    prim!("ly:stem::pure-calc-stem-end-position", 3, 0, false, |a| pure_calc_stem_end_position(a[0], a[1], a[2]));
    prim!("ly:stem::calc-stem-info", 1, 0, false, |a| calc_stem_info(a[0]));
    prim!("ly:stem::calc-positioning-done", 1, 0, false, |a| calc_positioning_done(a[0]));
    prim!("ly:stem::width", 1, 0, false, |a| width(a[0]));
    prim!("ly:stem::pure-height", 3, 0, false, |a| pure_height(a[0], a[1], a[2]));
    prim!("ly:stem::height", 1, 0, false, |a| height(a[0]));
    prim!("ly:stem::calc-cross-staff", 1, 0, false, |a| calc_cross_staff(a[0]));
}
