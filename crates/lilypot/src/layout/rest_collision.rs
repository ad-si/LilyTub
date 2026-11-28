//! Port of lily/rest-collision.cc (lily/include/rest-collision.hh): moves
//! ordinary rests (not multi-measure nor pitched rests) to avoid conflicts.

use lilypot_scheme::{R, Value, number, prim, sym};

use crate::cxx_sort;
use crate::grob::{chain_offset_callback, common_refpoint_of_array, core_proc, extract_grob_set, has_interface};
use crate::layout::directional_element_interface::get_grob_direction;
use crate::layout::prelude::*;
use crate::layout::staff_symbol_referencer::{assert_dir, cxx_max, null_dereference, scm_to_double};
use crate::layout::{note_column, rest, staff_symbol_referencer};
use crate::misc::contract;
use crate::unpure_pure::UnpurePureContainer;

/// `Rest_collision::force_shift_callback_rest`, the Scheme callback `ly:rest-collision::force-shift-callback-rest`.
pub fn force_shift_callback_rest(rest: Value, offset: Value) -> R {
    let rest_grob = assert_smob::<Grob>("force_shift_callback_rest", 1, rest, "Grob")?;
    let parent = rest_grob.get_x_parent();

    // Translate the rest: the result of this translation is needed later
    // on, while the offset probably still is 0/calculation-in-progress.
    if number::is_number(offset) {
        rest_grob.translate_axis(scm_to_double(offset)?, Axis::Y);
    }

    if let Some(parent) = parent
        && has_interface(Some(parent), sym!("note-column-interface"))
        && note_column::has_rests(parent)?
        && let Some(collision) = Grob::unsmob(parent.get_object(sym!("rest-collision"))?)
    {
        collision.get_property(sym!("positioning-done"))?;
    }

    Ok(Value::real(0.0))
}

/// `Rest_collision::add_column`: `static void add_column (Grob *me, Grob *)`
pub fn add_column(me: &'static Grob, p: &'static Grob) -> R<()> {
    pointer_group_interface::add_grob(me, sym!("elements"), p)?;

    p.set_object(sym!("rest-collision"), me.self_scm());

    if let Some(rest) = Grob::unsmob(p.get_object(sym!("rest"))?) {
        let callback = UnpurePureContainer::make(
            core_proc!("ly:rest-collision::force-shift-callback-rest"),
            Some(lily!("pure-chain-offset-callback")),
        );
        chain_offset_callback(rest, callback, Axis::Y)?;
    }
    Ok(())
}

/// `rest_shift_less`: orders rests by the horizontal shift of their note
/// columns.
fn rest_shift_less(r1: &'static Grob, r2: &'static Grob) -> R<bool> {
    let (Some(col1), Some(col2)) = (r1.get_x_parent(), r2.get_x_parent()) else {
        return null_dereference("rest_shift_less", "a rest without X parent");
    };
    note_column::shift_less(col1, col2)
}

/// `Rest_collision::calc_positioning_done`, the Scheme callback `ly:rest-collision::calc-positioning-done`.
///
/// TODO upstream: look at horizontal-shift to determine the ordering
/// between rests for more than two voices.
pub fn calc_positioning_done(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_positioning_done", 1, smob, "Grob")?;

    me.set_property(sym!("positioning-done"), Value::TRUE)?;

    let elts = extract_grob_set(Some(me), sym!("elements"))?;

    let mut rests: Vec<&'static Grob> = Vec::new();
    let mut notes: Vec<&'static Grob> = Vec::new();

    for e in elts {
        if has_interface(Some(e), sym!("note-column-interface")) {
            if Grob::unsmob(e.get_object(sym!("rest"))?).is_some() {
                rests.push(e);
            } else {
                notes.push(e);
            }
        }
    }

    // Handle rest-rest and rest-note collisions.

    // No partners to collide with.
    if rests.len() + notes.len() < 2 {
        return Ok(Value::TRUE);
    }

    let staff_space = staff_symbol_referencer::staff_space(me)?;

    if notes.is_empty() {
        // Only rests.  This is incomplete: in case of an uneven number of
        // rests, the centre one should be centred on the staff.
        let mut ordered_rests: Drul<Vec<&'static Grob>> = Drul::new(Vec::new(), Vec::new());
        for &rcol in &rests {
            let Some(r) = note_column::get_rest(rcol)? else {
                return null_dereference("Rest_collision::calc_positioning_done", "a rest column that lost its rest");
            };

            let d = get_grob_direction(r)?;
            if d != CENTER {
                ordered_rests[d].push(r);
            } else {
                rests[0].warning("cannot resolve rest collision: rest direction not set");
            }
        }

        for d in [LEFT, RIGHT] {
            cxx_sort::sort_by(&mut ordered_rests[d], |a, b| rest_shift_less(a, b))?;
        }

        for d in [LEFT, RIGHT] {
            if ordered_rests[d].is_empty() {
                if ordered_rests[-d].len() > 1 {
                    ordered_rests[-d][0].warning("too many colliding rests");
                }

                return Ok(Value::TRUE);
            }
        }

        let mut common = common_refpoint_of_array(&ordered_rests[DOWN], Some(me), Axis::Y);
        common = common_refpoint_of_array(&ordered_rests[UP], common, Axis::Y);

        let last_down = ordered_rests[DOWN][ordered_rests[DOWN].len() - 1];
        let last_up = ordered_rests[UP][ordered_rests[UP].len() - 1];
        let mut diff = (last_down.extent(common, Axis::Y)?.at(UP) - last_up.extent(common, Axis::Y)?.at(DOWN)) / staff_space;

        if diff > 0.0 {
            let amount_down = (diff / 2.0).ceil() as i32;
            diff -= f64::from(amount_down);
            rest::translate(last_down, -2 * amount_down)?;
            if diff > 0.0 {
                rest::translate(last_up, 2 * (diff.ceil() as i32))?;
            }
        }

        for d in [LEFT, RIGHT] {
            for i in (0..ordered_rests[d].len() - 1).rev() {
                let last_y = ordered_rests[d][i + 1].extent(common, Axis::Y)?.at(d);
                let y = ordered_rests[d][i].extent(common, Axis::Y)?.at(-d);

                let diff = d.sign() * ((last_y - y) / staff_space);
                if diff > 0.0 {
                    let amount = (diff.ceil() as i32) * 2;
                    rest::translate(ordered_rests[d][i], d.0 * amount)?;
                }
            }
        }
    } else {
        // Rests and notes.

        // Count how many rests are moved.
        let mut rcount: Drul<i32> = Drul::new(0, 0);

        for &rcol in &rests {
            let Some(rest) = note_column::get_rest(rcol)? else {
                return null_dereference("Rest_collision::calc_positioning_done", "a rest column that lost its rest");
            };

            let mut dir = get_grob_direction(rest)?;
            if dir == CENTER {
                dir = note_column::dir(rcol)?;
            }

            // No translation is computed for pre-positioned rests, nor are
            // they counted for the "too many colliding rests" warning.
            if number::is_number(rest.get_property(sym!("staff-position"))?) {
                continue;
            }

            let common = common_refpoint_of_array(&notes, Some(rcol), Axis::Y);
            let restdim = rest.extent(common, Axis::Y)?;
            if restdim.is_empty() {
                continue;
            }

            let staff_space = staff_symbol_referencer::staff_space(rcol)?;
            let minimum_dist = me.get_property_real(sym!("minimum-distance"), 1.0)? * staff_space;

            let mut notedim = Interval::EMPTY;
            for &note in &notes {
                let same_column = || -> R<bool> {
                    let (Some(note_item), Some(rest_item)) = (note.as_item(), rest.as_item()) else {
                        return null_dereference("Rest_collision::calc_positioning_done", "a note column or rest that is not an item");
                    };
                    Ok(note_item.get_column() == rest_item.get_column())
                };
                // If the note has already happened (but it has a long
                // duration, so there is a collision), the stem is not
                // looked at: otherwise the rest gets shifted down a lot
                // and it looks bad.
                if note_column::dir(note)? == -dir || !same_column()? {
                    // Try not to look at the stem, as looking at a beamed
                    // note may trigger beam positioning prematurely.  This
                    // happens with dotted rests, which need Y positioning
                    // to compute X positioning.
                    match note_column::first_head(note)? {
                        Some(head) => notedim.unite(head.extent(common, Axis::Y)?),
                        None => warn::programming_error("Note_column without first_head()", ""),
                    }
                } else {
                    notedim.unite(note.extent(common, Axis::Y)?);
                }
            }

            assert_dir(dir, "Rest_collision::calc_positioning_done")?;
            let y = dir.sign() * cxx_max(0.0, contract((-dir).sign(), restdim.at(-dir), dir.sign() * notedim.at(dir)) + minimum_dist);

            // Move discretely by half spaces.
            let mut discrete_y = dir.0 * ((y / (0.5 * dir.sign() * staff_space)).ceil() as i32);

            let mut staff_span = staff_symbol_referencer::staff_span(rest)?;
            staff_span.widen(1.0);
            // Move by whole spaces inside the staff.
            if staff_span.contains(staff_symbol_referencer::get_position(rest)? + f64::from(discrete_y)) {
                discrete_y = dir.0 * (((f64::from(dir.0 * discrete_y) / 2.0).ceil() * 2.0) as i32);
            }

            rest::translate(rest, discrete_y)?;
            let moved_before = rcount[dir];
            rcount[dir] += 1;
            if moved_before != 0 {
                rest.warning("too many colliding rests");
            }
        }
    }
    Ok(Value::TRUE)
}

/// `Rest_collision::do_shift`: `static SCM do_shift (Grob *)`.
/// Upstream declares this function but defines it nowhere.
pub fn do_shift(me: &'static Grob) -> R<Value> {
    let _ = me;
    unported("Rest_collision::do_shift")
}

pub(crate) fn init() {
    prim!("ly:rest-collision::calc-positioning-done", 1, 0, false, |a| calc_positioning_done(a[0]));
    prim!("ly:rest-collision::force-shift-callback-rest", 1, 1, false, |a| force_shift_callback_rest(
        a[0],
        a.get(1).copied().unwrap_or(Value::UNDEFINED)
    ));
}
