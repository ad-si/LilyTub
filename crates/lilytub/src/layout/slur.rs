//! Slurs (lily/slur.cc, lily/include/slur.hh).  The control points are
//! found in `slur_scoring.rs` (lily/slur-scoring.cc).

use lilytub_scheme::{R, Value, number, prim, sym};

use crate::font::text_interface;
use crate::geometry::minmax;
use crate::grob::{
    add_bound_item, chain_callback, chain_offset_callback, common_refpoint_of_array, core_proc, has_interface, scm_to_vsize,
};
use crate::grob::{extract_grob_set, robust_relative_extent};
use crate::layout::directional_element_interface::get_grob_direction;
use crate::layout::prelude::*;
use crate::layout::slur_scoring::{self, cxx_max, cxx_min, null_dereference};
use crate::layout::{font_interface, note_column, staff_symbol_referencer};
use crate::misc::contract;
use crate::unpure_pure::UnpurePureContainer;

/// `from_scm (x, vsize {0})`.
fn vsize_or_zero(v: Value) -> usize {
    if number::is_exact_integer(v) { scm_to_vsize(v).unwrap_or(0) } else { 0 }
}

/// `Slur::add_column`: `static void add_column (Spanner *me, Grob *col)`
pub fn add_column(me: Spanner, col: &'static Grob) -> R<()> {
    pointer_group_interface::add_grob(me.grob(), sym!("note-columns"), col)?;
    add_bound_item(me, col)
}

/// `Slur::add_extra_encompass`: `static void add_extra_encompass (Spanner *me, Grob *col)`
pub fn add_extra_encompass(me: Spanner, col: &'static Grob) -> R<()> {
    pointer_group_interface::add_grob(me.grob(), sym!("encompass-objects"), col)
}

/// `Slur::replace_breakable_encompass_objects`: `static void replace_breakable_encompass_objects (Grob *me)`
///
/// it would be better to do this at engraver level, but that is
/// fragile, as the breakable items are generated on staff level, at
/// which point slur starts and ends have to be tracked
pub fn replace_breakable_encompass_objects(me: &'static Grob) -> R<()> {
    let extra_objects = extract_grob_set(Some(me), sym!("encompass-objects"))?;
    let mut new_encompasses: Vec<&'static Grob> = Vec::new();

    for g in extra_objects {
        if g.internal_has_interface(sym!("separation-item-interface")) {
            let breakables = extract_grob_set(Some(g), sym!("elements"))?;
            for breakable in breakables {
                // if we encompass a separation-item that spans multiple staves,
                // we filter out the grobs that don't belong to our staff
                if me.common_refpoint(Some(breakable), Axis::Y) == me.get_y_parent()
                    && breakable.get_property(sym!("avoid-slur"))? == sym!("inside")
                {
                    new_encompasses.push(breakable);
                }
            }
        } else {
            new_encompasses.push(g);
        }
    }

    if let Some(a) = GrobArray::unsmob(me.get_object(sym!("encompass-objects"))?) {
        a.set_array(&new_encompasses);
    }
    Ok(())
}

/// `Slur::auxiliary_acknowledge_extra_object`: `static void auxiliary_acknowledge_extra_object (Grob *, std::vector<Spanner *> &, std::vector<Spanner *> &)`
///
/// Used by Slur_engraver:: and Phrasing_slur_engraver::
pub fn auxiliary_acknowledge_extra_object(e: &'static Grob, slurs: &[Spanner], end_slurs: &[Spanner]) -> R<()> {
    if slurs.is_empty() && end_slurs.is_empty() {
        return Ok(());
    }

    let avoid = e.get_property(sym!("avoid-slur"))?;
    let slur = if !end_slurs.is_empty() && slurs.is_empty() { end_slurs[0] } else { slurs[0] };

    if e.internal_has_interface(sym!("tie-interface")) || avoid == sym!("inside") {
        for &s in slurs.iter().rev() {
            add_extra_encompass(s, e)?;
        }
        for &s in end_slurs.iter().rev() {
            add_extra_encompass(s, e)?;
        }
        e.set_object(sym!("slur"), slur.self_scm());
    } else if avoid == sym!("outside") || avoid == sym!("around") {
        chain_offset_callback(
            e,
            UnpurePureContainer::make(
                core_proc!("ly:slur::outside-slur-callback"),
                Some(core_proc!("ly:slur::pure-outside-slur-callback")),
            ),
            Axis::Y,
        )?;
        chain_callback(e, core_proc!("ly:slur::outside-slur-cross-staff"), sym!("cross-staff"))?;
        e.set_object(sym!("slur"), slur.self_scm());
    } else if avoid != sym!("ignore") {
        e.warning(&format!("Ignoring grob for slur: {}.  avoid-slur not set?", e.name()));
    }
    Ok(())
}

/// `Slur::get_curve`: `static Bezier get_curve (Grob *me)`
pub fn get_curve(me: &'static Grob) -> R<Bezier> {
    Ok(Bezier::from_value(me.get_property(sym!("control-points"))?))
}

/// `Slur::print`, the Scheme callback `ly:slur::print`.
pub fn print(smob: Value) -> R {
    let me = assert_smob::<Grob>("print", 1, smob, "Grob")?;
    let encompasses = extract_grob_set(Some(me), sym!("note-columns"))?;
    if encompasses.is_empty() {
        me.suicide();
        return Ok(Value::NIL);
    }

    let staff_thick = staff_symbol_referencer::line_thickness(me)?;
    let base_thick = staff_thick * me.get_property_real(sym!("thickness"), 1.0)?;
    let line_thick = staff_thick * me.get_property_real(sym!("line-thickness"), 1.0)?;

    let one = get_curve(me)?;

    let dash_definition = me.get_property(sym!("dash-definition"))?;
    let mut a = crate::stencil::slur(one, get_grob_direction(me)?.sign() * base_thick, line_thick, dash_definition)?;

    let annotation = me.get_property(sym!("annotation"))?;
    if annotation.is_string() {
        let tm = grob_interpret_markup(me, annotation)?;
        a.add_at_edge(Axis::Y, get_grob_direction(me)?, &tm, 1.0)?;
    }

    Ok(a.to_value())
}

/// `Text_interface::grob_interpret_markup`, which has no skeleton.
pub(crate) fn grob_interpret_markup(me: &'static Grob, markup: Value) -> R<Stencil> {
    let props = font_interface::text_font_alist_chain(me)?;
    let Some(layout) = me.layout() else {
        return null_dereference("Text_interface::grob_interpret_markup", "the layout of a grob");
    };
    text_interface::interpret_markup(layout, props, markup)
}

/// `Slur::calc_control_points`, the Scheme callback `ly:slur::calc-control-points`.
pub fn calc_control_points(smob: Value) -> R {
    slur_scoring::calc_control_points(smob)
}

/// `Slur::calc_direction`, the Scheme callback `ly:slur::calc-direction`.
pub fn calc_direction(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_direction", 1, smob, "Grob")?;
    let encompasses = extract_grob_set(Some(me), sym!("note-columns"))?;

    if encompasses.is_empty() {
        me.suicide();
        return Ok(Value::FALSE);
    }

    let mut d = DOWN;
    for col in encompasses {
        if !note_column::has_rests(col)? && note_column::dir(col)? == DOWN {
            d = UP;
            break;
        }
    }
    Ok(d.to_value())
}

/// `Slur::pure_height`, the Scheme callback `ly:slur::pure-height`.
pub fn pure_height(smob: Value, start_scm: Value, end_scm: Value) -> R {
    // Note that this estimation uses a rote add-on of 0.5 to the
    // highest encompassed note-head for a slur estimate.  This is,
    // in most cases, shorter than the actual slur.
    //
    // Ways to improve this could include:
    // -- adding extra height for scripts that avoid slurs on the inside
    // -- adding extra height for the "bulge" in a slur above a note head
    let me = assert_smob::<Grob>("pure_height", 1, smob, "Grob")?;
    let start = scm_to_vsize(start_scm)?;
    let end = scm_to_vsize(end_scm)?;
    let dir = get_grob_direction(me)?;

    let encompasses = extract_grob_set(Some(me), sym!("note-columns"))?;
    let mut ret = Interval::EMPTY;

    let parent = me.get_y_parent();
    let mut extremal_heights = Drul::new(f64::INFINITY, f64::NEG_INFINITY);
    if common_refpoint_of_array(&encompasses, Some(me), Axis::Y) != parent {
        // this could happen if, for example, we are a cross-staff slur.
        // in this case, we want to be ignored
        return Ok(Interval::EMPTY.to_value());
    }

    for col in &encompasses {
        let d = col.pure_y_extent(parent, start, end)?;
        if !d.is_empty() {
            if dir == CENTER {
                // Upstream fails an assertion when it indexes the interval.
                return null_dereference("Slur::pure_height", "the direction of a slur");
            }
            ret.add_point(d.at(dir));

            if extremal_heights[LEFT] == f64::INFINITY {
                extremal_heights[LEFT] = d.at(dir);
            }
            extremal_heights[RIGHT] = d.at(dir);
        }
    }

    if ret.is_empty() {
        return Ok(Interval::EMPTY.to_value());
    }

    let mut extremal_span = Interval::EMPTY;
    for d in [LEFT, RIGHT] {
        extremal_span.add_point(extremal_heights[d]);
    }
    *ret.at_mut(-dir) = minmax(dir, extremal_span.at(-dir), ret.at(-dir));

    // The +0.5 comes from the fact that we try to place a slur
    // 0.5 staff spaces from the note-head.
    // (see Slur_score_state.get_base_attachments ())
    ret.translate(0.5 * dir.sign());
    Ok(ret.to_value())
}

/// `Slur::height`, the Scheme callback `ly:slur::height`.
pub fn height(smob: Value) -> R {
    let me = assert_smob::<Grob>("height", 1, smob, "Grob")?;

    // FIXME (upstream) uncached
    let m = me.get_stencil()?;
    Ok(m.map_or(Interval::EMPTY, |m| m.extent(Axis::Y)).to_value())
}

/// `Slur::vertical_skylines`: upstream declares this callback in slur.hh
/// but defines it nowhere.
pub fn vertical_skylines(arg1: Value) -> R {
    let _ = arg1;
    unported("Slur::vertical_skylines")
}

/// `Slur::outside_slur_callback`, the Scheme callback `ly:slur::outside-slur-callback`.
pub fn outside_slur_callback(grob: Value, offset_scm: Value) -> R {
    let script = assert_smob::<Grob>("outside_slur_callback", 1, grob, "Grob")?;
    let Some(slur) = Grob::unsmob(script.get_object(sym!("slur"))?) else { return Ok(offset_scm) };

    let avoid = script.get_property(sym!("avoid-slur"))?;
    if avoid != sym!("outside") && avoid != sym!("around") {
        return Ok(offset_scm);
    }

    let dir = get_grob_direction(script)?;
    if dir == CENTER {
        return Ok(offset_scm);
    }

    let cx = script.common_refpoint(Some(slur), Axis::X);
    let cy = script.common_refpoint(Some(slur), Axis::Y);

    let mut curve = get_curve(slur)?;

    curve.translate(Offset::new(slur.relative_coordinate(cx, Axis::X)?, slur.relative_coordinate(cy, Axis::Y)?));

    let mut yext = robust_relative_extent(script, cy, Axis::Y)?;
    let xext = robust_relative_extent(script, cx, Axis::X)?;
    let slur_wid = Interval::new(curve.control[0][Axis::X], curve.control[3][Axis::X]);

    // cannot use is_empty because some 0-extent scripts
    // come up with TabStaffs.
    if xext.length() <= 0.0 || yext.length() <= 0.0 {
        return Ok(offset_scm);
    }

    let mut contains = false;
    for d in [LEFT, RIGHT] {
        contains |= slur_wid.contains(xext.at(d));
    }

    if !contains {
        return Ok(offset_scm);
    }

    let offset = to_real(offset_scm, 0.0);
    yext.translate(offset);

    // FIXME (upstream): slur property, script property?
    let slur_padding = script.get_property_real(sym!("slur-padding"), 0.0)?;
    yext.widen(slur_padding);

    let exts = [xext, yext];
    let mut do_shift = false;
    const EPS: f64 = 1.0e-5;
    if avoid == sym!("outside") {
        for d in [LEFT, RIGHT] {
            let x = minmax(-d, xext.at(d), contract(-d.sign(), EPS, curve.control[if d == LEFT { 0 } else { 3 }][Axis::X]));
            let y = curve.get_other_coordinate(Axis::X, x);
            do_shift = y == minmax(dir, yext.at(-dir), y);
            if do_shift {
                break;
            }
        }
    } else {
        'axes: for a in Axis::BOTH {
            for d in [LEFT, RIGHT] {
                let coords = curve.get_other_coordinates(a, exts[a as usize].at(d));
                for coord in coords {
                    do_shift = exts[a.other() as usize].contains(coord);
                    if do_shift {
                        break 'axes;
                    }
                }
            }
        }
    }

    let avoidance_offset = if do_shift {
        curve.minmax(
            Axis::X,
            cxx_max(xext.at(LEFT), curve.control[0][Axis::X] + EPS),
            cxx_min(xext.at(RIGHT), curve.control[3][Axis::X] - EPS),
            dir,
        ) - yext.at(-dir)
    } else {
        0.0
    };

    Ok(Value::real(offset + avoidance_offset))
}

/// `Slur::pure_outside_slur_callback`, the Scheme callback `ly:slur::pure-outside-slur-callback`.
pub fn pure_outside_slur_callback(grob: Value, start_scm: Value, end_scm: Value, offset_scm: Value) -> R {
    let start = vsize_or_zero(start_scm);
    let end = vsize_or_zero(end_scm);
    let script = assert_smob::<Grob>("pure_outside_slur_callback", 1, grob, "Grob")?;
    let Some(slur) = Grob::unsmob(script.get_object(sym!("slur"))?) else { return Ok(offset_scm) };

    let avoid = script.get_property(sym!("avoid-slur"))?;
    if avoid != sym!("outside") && avoid != sym!("around") {
        return Ok(offset_scm);
    }

    let offset = to_real(offset_scm, 0.0);
    let dir = get_grob_direction(script)?;
    Ok(Value::real(offset + dir.sign() * slur.pure_y_extent(Some(slur), start, end)?.length() / 4.0))
}

/// `Slur::outside_slur_cross_staff`, the Scheme callback `ly:slur::outside-slur-cross-staff`.
///
/// A callback that will be chained together with the original cross-staff
/// value of a grob that is placed 'outside or 'around a slur. This just says
/// that any grob becomes cross-staff if it is placed 'outside or 'around a
/// cross-staff slur.
pub fn outside_slur_cross_staff(smob: Value, previous: Value) -> R {
    if to_bool(previous) {
        return Ok(previous);
    }

    let me = assert_smob::<Grob>("outside_slur_cross_staff", 1, smob, "Grob")?;
    let Some(slur) = Grob::unsmob(me.get_object(sym!("slur"))?) else { return Ok(Value::FALSE) };

    slur.get_property(sym!("cross-staff"))
}

/// `Slur::calc_cross_staff`, the Scheme callback `ly:slur::calc-cross-staff`.
pub fn calc_cross_staff(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_cross_staff", 1, smob, "Grob")?;

    let cols = extract_grob_set(Some(me), sym!("note-columns"))?;
    let extras = extract_grob_set(Some(me), sym!("encompass-objects"))?;

    for &col in &cols {
        if let Some(s) = note_column::get_stem(col)?
            && s.get_property_bool(sym!("cross-staff"))?
        {
            return Ok(Value::TRUE);
        }
    }

    // the separation items are dealt with in replace_breakable_encompass_objects
    // so we can ignore them here
    let non_sep_extras: Vec<&'static Grob> =
        extras.into_iter().filter(|&g| !has_interface(Some(g), sym!("separation-item-interface"))).collect();

    let mut common = common_refpoint_of_array(&cols, Some(me), Axis::Y);
    common = common_refpoint_of_array(&non_sep_extras, common, Axis::Y);

    Ok(Value::bool(common != me.get_y_parent()))
}

pub(crate) fn init() {
    prim!("ly:slur::print", 1, 0, false, |a| print(a[0]));
    prim!("ly:slur::calc-control-points", 1, 0, false, |a| calc_control_points(a[0]));
    prim!("ly:slur::calc-direction", 1, 0, false, |a| calc_direction(a[0]));
    prim!("ly:slur::pure-height", 3, 0, false, |a| pure_height(a[0], a[1], a[2]));
    prim!("ly:slur::height", 1, 0, false, |a| height(a[0]));
    prim!("ly:slur::outside-slur-callback", 1, 1, false, |a| outside_slur_callback(a[0], a.get(1).copied().unwrap_or(Value::UNDEFINED)));
    prim!("ly:slur::pure-outside-slur-callback", 3, 1, false, |a| pure_outside_slur_callback(
        a[0],
        a[1],
        a[2],
        a.get(3).copied().unwrap_or(Value::UNDEFINED)
    ));
    prim!("ly:slur::outside-slur-cross-staff", 2, 0, false, |a| outside_slur_cross_staff(a[0], a[1]));
    prim!("ly:slur::calc-cross-staff", 1, 0, false, |a| calc_cross_staff(a[0]));
}

/// The functions that only engravers call, which Scheme cannot reach.
#[cfg(test)]
mod tests {
    use lilytub_scheme::{apply, eval, module};

    use super::*;
    use crate::layout::{tie, tie_column};

    fn with_runtime(body: impl FnOnce() -> R<()> + Send + 'static) {
        lilytub_scheme::run(move || {
            let data_dir = crate::boot::data_dir().expect("data directory");
            let result = crate::boot::init(&data_dir).and_then(|()| {
                module::set_current_module(crate::scm::lily_module());
                body()
            });
            if result.is_err() {
                panic!("{}", lilytub_scheme::report_error());
            }
        });
    }

    fn props(name: &str, class: &str, interfaces: &str, props: &str) -> R {
        eval::eval_str(&format!(
            "(append {props} '((meta . ((name . {name}) (classes . ({class})) (interfaces . (grob-interface {interfaces}))))))"
        ))
    }

    fn item(name: &str, interfaces: &str, properties: &str) -> R<Item> {
        Item::new(props(name, "Item", interfaces, properties)?)
    }

    fn spanner(name: &str, interfaces: &str, properties: &str) -> R<Spanner> {
        Spanner::new(props(name, "Spanner", interfaces, properties)?)
    }

    fn column(rank: usize) -> R<PaperColumn> {
        let column = PaperColumn::new(props("PaperColumn", "Paper_column", "paper-column-interface", "'()")?)?;
        column.set_rank(rank);
        Ok(column)
    }

    fn names(g: &Grob, sym: Value) -> R<Vec<String>> {
        Ok(extract_grob_set(Some(g), sym)?.into_iter().map(Grob::name).collect())
    }

    #[test]
    fn slur_columns_and_extra_objects() {
        with_runtime(|| {
            let slur = spanner("Slur", "slur-interface", "'((cross-staff . #t))")?;
            let other = spanner("PhrasingSlur", "slur-interface", "'()")?;
            let ending = spanner("EndingSlur", "slur-interface", "'()")?;
            for name in ["A", "B", "C"] {
                add_column(slur, item(name, "note-column-interface", "'()")?.grob())?;
            }
            assert_eq!(names(slur.grob(), sym!("note-columns"))?, ["A", "B", "C"]);
            // The right bound moves on with every column.
            assert_eq!(slur.get_bound(LEFT)?.map(|b| b.name()), Some("A".to_owned()));
            assert_eq!(slur.get_bound(RIGHT)?.map(|b| b.name()), Some("C".to_owned()));

            // No slurs: nothing happens, not even a warning.
            let lone = item("Lone", "", "'()")?;
            auxiliary_acknowledge_extra_object(lone.grob(), &[], &[])?;
            assert!(lone.get_object(sym!("slur"))?.is_nil());

            // Inside: every slur encompasses the object.
            let inside = item("Inside", "", "'((avoid-slur . inside))")?;
            auxiliary_acknowledge_extra_object(inside.grob(), &[slur, other], &[ending])?;
            for s in [slur, other, ending] {
                assert_eq!(names(s.grob(), sym!("encompass-objects"))?, ["Inside"]);
            }
            assert_eq!(Grob::unsmob(inside.get_object(sym!("slur"))?), Some(slur.grob()));
            // A tie is encompassed whatever its avoidance; with ending slurs
            // only, the first of them is the slur of the object.
            let tie = spanner("Tie", "tie-interface", "'()")?;
            auxiliary_acknowledge_extra_object(tie.grob(), &[], &[ending, other])?;
            assert_eq!(names(ending.grob(), sym!("encompass-objects"))?, ["Inside", "Tie"]);
            assert_eq!(names(slur.grob(), sym!("encompass-objects"))?, ["Inside"]);
            assert_eq!(Grob::unsmob(tie.get_object(sym!("slur"))?), Some(ending.grob()));

            // Outside and around: the object gets callbacks instead.
            for avoid in ["outside", "around"] {
                let script = item("Script", "", &format!("'((avoid-slur . {avoid}) (Y-offset . 1.5) (cross-staff . #f))"))?;
                auxiliary_acknowledge_extra_object(script.grob(), &[slur], &[])?;
                assert_eq!(names(slur.grob(), sym!("encompass-objects"))?, ["Inside"]);
                assert_eq!(Grob::unsmob(script.get_object(sym!("slur"))?), Some(slur.grob()));
                assert!(script.get_property_data(sym!("Y-offset")).downcast::<UnpurePureContainer>().is_some());
                assert!(script.get_property_data(sym!("cross-staff")).is_procedure());
                // The script takes the slur's being cross-staff.
                assert_eq!(script.get_property(sym!("cross-staff"))?, Value::TRUE);
                // Without extent the script keeps its offset.
                assert_eq!(to_real(script.get_property(sym!("Y-offset"))?, 0.0), 1.5);
            }

            // Ignored silently, or with a warning.
            let ignored = item("Ignored", "", "'((avoid-slur . ignore))")?;
            auxiliary_acknowledge_extra_object(ignored.grob(), &[slur], &[])?;
            assert!(ignored.get_object(sym!("slur"))?.is_nil());
            let unset = item("Unset", "", "'()")?;
            apply(eval::eval_str("ly:expect-warning")?, &[Value::str("Ignoring grob for slur: Unset.  avoid-slur not set?")])?;
            auxiliary_acknowledge_extra_object(unset.grob(), &[slur], &[])?;
            eval::eval_str("(ly:set-option 'warning-as-error #t) (ly:check-expected-warnings) (ly:set-option 'warning-as-error #f)")?;
            assert!(unset.get_object(sym!("slur"))?.is_nil());

            add_extra_encompass(slur, unset.grob())?;
            assert_eq!(names(slur.grob(), sym!("encompass-objects"))?, ["Inside", "Unset"]);
            Ok(())
        });
    }

    #[test]
    fn tie_heads_and_tie_columns() {
        with_runtime(|| {
            let columns = [column(0)?, column(1)?, column(2)?];
            let head = |name: &str, column: PaperColumn| -> R<Item> {
                let h = item(name, "note-head-interface", "'()")?;
                h.set_x_parent(Some(column.grob()));
                Ok(h)
            };
            let (a, b, c) = (head("A", columns[0])?, head("B", columns[1])?, head("C", columns[2])?);
            let make_tie = |left: Item, right: Item| -> R<Spanner> {
                let t = spanner("Tie", "tie-interface", "'()")?;
                tie::set_head(t, LEFT, left.grob())?;
                tie::set_head(t, RIGHT, right.grob())?;
                Ok(t)
            };
            let late = make_tie(b, c)?;
            let early = make_tie(a, b)?;
            assert_eq!((tie::head(late, LEFT)?, tie::head(late, RIGHT)?), (Some(b), Some(c)));
            assert_eq!((tie::get_column_rank(late, LEFT)?, tie::get_column_rank(early, RIGHT)?), (1, 1));
            // A bound that is no note head is no head.
            let open = spanner("Tie", "tie-interface", "'()")?;
            open.set_bound(LEFT, columns[0].grob())?;
            assert_eq!(tie::head(open, LEFT)?, None);
            assert_eq!(tie::head(open, RIGHT)?, None);

            // The column takes the bounds of its first tie, and those of a
            // tie that starts earlier.
            let tc = spanner("TieColumn", "tie-column-interface", "'()")?;
            tie_column::add_tie(tc, late)?;
            assert_eq!((tc.get_bound(LEFT)?, tc.get_bound(RIGHT)?), (Some(b), Some(c)));
            assert_eq!(late.get_y_parent(), Some(tc.grob()));
            tie_column::add_tie(tc, early)?;
            assert_eq!((tc.get_bound(LEFT)?, tc.get_bound(RIGHT)?), (Some(a), Some(b)));
            let later = make_tie(b, c)?;
            tie_column::add_tie(tc, later)?;
            assert_eq!((tc.get_bound(LEFT)?, tc.get_bound(RIGHT)?), (Some(a), Some(b)));
            assert_eq!(extract_grob_set(Some(tc.grob()), sym!("ties"))?[..], [late.grob(), early.grob(), later.grob()]);
            // A tie that is in a tie column already stays there.
            let other = spanner("TieColumn", "tie-column-interface", "'()")?;
            tie_column::add_tie(other, late)?;
            assert_eq!(late.get_y_parent(), Some(tc.grob()));
            assert!(extract_grob_set(Some(other.grob()), sym!("ties"))?.is_empty());

            // `before-line-breaking` reads the ties as a property, which is
            // unset: the bounds stay.  Given such a list, it extends the
            // column to the right.  To the left the product of direction
            // and rank is unsigned, so that a tie from the column of rank 0
            // does not extend it.
            tie_column::before_line_breaking(tc.self_scm())?;
            assert_eq!((tc.get_bound(LEFT)?, tc.get_bound(RIGHT)?), (Some(a), Some(b)));
            tc.set_bound(LEFT, b.grob())?;
            tc.set_property(sym!("ties"), Value::list(&[later.self_scm(), early.self_scm()]))?;
            tie_column::before_line_breaking(tc.self_scm())?;
            assert_eq!((tc.get_bound(LEFT)?, tc.get_bound(RIGHT)?), (Some(b), Some(c)));
            tc.set_bound(LEFT, c.grob())?;
            tie_column::before_line_breaking(tc.self_scm())?;
            assert_eq!((tc.get_bound(LEFT)?, tc.get_bound(RIGHT)?), (Some(b), Some(c)));
            Ok(())
        });
    }
}
