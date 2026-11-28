//! Ordering scripts by priority (lily/script-column.cc,
//! lily/include/script-column.hh).

use lilypot_scheme::{R, Value, prim, sym};

use crate::grob::{core_proc, extract_grob_set, has_interface};
use crate::layout::directional_element_interface::get_strict_grob_direction;
use crate::layout::prelude::*;
use crate::layout::{script_interface, side_position_interface};

/// `Script_column::add_side_positioned`
pub fn add_side_positioned(me: &'static Grob, script: &'static Grob) -> R<()> {
    let p = script.get_property(sym!("script-priority"))?;
    if !number::is_number(p) {
        return Ok(());
    }

    pointer_group_interface::add_grob(me, sym!("scripts"), script)?;
    script.set_object(sym!("script-column"), me.self_scm());
    Ok(())
}

/// `Script_column::row_before_line_breaking`, the Scheme callback `ly:script-column::row-before-line-breaking`.
pub fn row_before_line_breaking(smob: Value) -> R {
    let me = assert_smob::<Grob>("row_before_line_breaking", 1, smob, "Grob")?;
    let scripts = extract_grob_set(Some(me), sym!("scripts"))?;

    // Upstream keeps the scripts of each Y parent in a
    // `std::unordered_map<Grob *, ...>`, whose order of iteration depends
    // on the addresses of the grobs.  Here the parents come in the order
    // in which they are first met.
    let mut head_scripts_map: Vec<(Option<&'static Grob>, Vec<&'static Grob>)> = Vec::new();
    let mut affect_all_grobs: Vec<&'static Grob> = Vec::new();
    for sc in scripts {
        // Don't want to consider scripts horizontally next to notes.
        if has_interface(Some(sc), sym!("accidental-placement-interface")) || has_interface(Some(sc), sym!("arpeggio-interface")) {
            affect_all_grobs.push(sc);
        } else if sc.get_property_data(sym!("Y-offset")) != core_proc!("ly:side-position-interface::y-aligned-side") {
            let parent = sc.get_y_parent();
            match head_scripts_map.iter_mut().find(|(p, _)| *p == parent) {
                Some((_, grobs)) => grobs.push(sc),
                None => head_scripts_map.push((parent, vec![sc])),
            }
        }
    }

    for (_, grobs) in &head_scripts_map {
        let mut grobs = grobs.clone();

        // This isn't right in all cases, but in general a safe assumption.
        grobs.extend_from_slice(&affect_all_grobs);
        order_grobs(grobs)?;
    }

    Ok(Value::UNSPECIFIED)
}

/// `Script_column::before_line_breaking`, the Scheme callback `ly:script-column::before-line-breaking`.
pub fn before_line_breaking(smob: Value) -> R {
    let me = assert_smob::<Grob>("before_line_breaking", 1, smob, "Grob")?;
    let mut staff_sided: Vec<&'static Grob> = Vec::new();

    let scripts = extract_grob_set(Some(me), sym!("scripts"))?;
    for sc in scripts {
        // Don't want to consider scripts horizontally next to notes.
        if sc.is_live() && sc.get_property_data(sym!("X-offset")) != core_proc!("ly:side-position-interface::x-aligned-side") {
            staff_sided.push(sc);
        }
    }

    order_grobs(staff_sided)?;
    Ok(Value::UNSPECIFIED)
}

/// `scm_stable_sort_x` on a list with `ly:grob-script-priority-less`:
/// Guile's merge sort (`scm_merge_list_step` in libguile/sort.c, ported in
/// `lilypot_scheme::prims::sort`), which makes the comparisons in this
/// order.
fn stable_sort_by_script_priority(grobs: &mut [&'static Grob]) -> R<()> {
    let n = grobs.len();
    if n > 2 {
        let mid = n / 2;
        stable_sort_by_script_priority(&mut grobs[..mid])?;
        stable_sort_by_script_priority(&mut grobs[mid..])?;
        // `scm_merge_list_x`: the head of the second run goes first only
        // if it is less.
        let (a, b) = (grobs[..mid].to_vec(), grobs[mid..].to_vec());
        let (mut i, mut j) = (0, 0);
        while i < a.len() && j < b.len() {
            if script_interface::script_priority_less(b[j], a[i])? {
                grobs[i + j] = b[j];
                j += 1;
            } else {
                grobs[i + j] = a[i];
                i += 1;
            }
        }
        grobs[i + j..].copy_from_slice(if i < a.len() { &a[i..] } else { &b[j..] });
    } else if n == 2 && script_interface::script_priority_less(grobs[1], grobs[0])? {
        grobs.swap(0, 1);
    }
    Ok(())
}

/// `Script_column::order_grobs`: makes the scripts on each side of the
/// staff come out in the order of their `script-priority`, by making the
/// earlier ones support the later ones or by adjusting
/// `outside-staff-priority`.
pub fn order_grobs(grobs: Vec<&'static Grob>) -> R<()> {
    let mut scripts_drul: Drul<Vec<&'static Grob>> = Drul::new(Vec::new(), Vec::new());
    for g in grobs {
        let d = get_strict_grob_direction(g)?;

        scripts_drul[d].push(g);
    }

    for d in [DOWN, UP] {
        let ss = &mut scripts_drul[d];
        stable_sort_by_script_priority(ss)?;

        // The previous grob in the list, and its initial outside-staff-priority.
        let mut last: Option<&'static Grob> = None;
        let mut last_initial_outside_staff = Value::NIL;

        // Loop over all grobs in the script column (sorted by script-priority).
        for (idx, g) in ss.iter().copied().enumerate() {
            let initial_outside_staff = g.get_property(sym!("outside-staff-priority"))?;
            if let Some(last) = last {
                let last_outside_staff = last.get_property(sym!("outside-staff-priority"))?;
                if !number::is_number(last_outside_staff) {
                    // If outside-staff-priority is missing for the previous
                    // grob, all the scripts so far support the current grob.
                    for t in &ss[..idx] {
                        side_position_interface::add_support(g, t)?;
                    }
                } else if !number::is_number(initial_outside_staff)
                    || (to_real(initial_outside_staff, 0.0) - to_real(last_initial_outside_staff, 0.0)).abs() < 0.001
                {
                    // If outside-staff-priority is missing or equal to the
                    // original one of the previous grob, it becomes just
                    // higher than that of the previous grob, to preserve
                    // the ordering.
                    g.set_property(sym!("outside-staff-priority"), Value::real(to_real(last_outside_staff, 0.0) + 0.1))?;
                }
            }
            last = Some(g);
            last_initial_outside_staff = initial_outside_staff;
        }
    }
    Ok(())
}

pub(crate) fn init() {
    prim!("ly:script-column::before-line-breaking", 1, 0, false, |a| before_line_breaking(a[0]));
    prim!("ly:script-column::row-before-line-breaking", 1, 0, false, |a| row_before_line_breaking(a[0]));
    prim!("ly:grob-script-priority-less", 2, 0, false, |a| {
        const SUBR: &str = "ly_grob_script_priority_less";
        let i1 = assert_smob::<Grob>(SUBR, 1, a[0], "Grob")?;
        let i2 = assert_smob::<Grob>(SUBR, 2, a[1], "Grob")?;

        Ok(Value::from(script_interface::script_priority_less(i1, i2)?))
    });
}
