//! Port of lily/dot-column.cc (lily/include/dot-column.hh): groups dots so
//! that they form a column, and positions them so that they do not clash
//! with staff lines.

use lilytub_scheme::{R, Value, number, prim, sym};

use crate::cxx_sort;
use crate::grob::{core_proc, extract_grob_set, has_interface};
use crate::layout::directional_element_interface::get_grob_direction;
use crate::layout::dot_configuration::{DotConfiguration, DotPosition};
use crate::layout::dot_formatting_problem::DotFormattingProblem;
use crate::layout::prelude::*;
use crate::layout::staff_symbol_referencer::{assert_dir, null_dereference, scm_to_double};
use crate::layout::{axis_group_interface, side_position_interface, staff_symbol_referencer, stem};

/// `scm_to_size_t`.
fn scm_to_size_t(v: Value) -> R<usize> {
    match v.as_fixnum() {
        Some(n) => match usize::try_from(n) {
            Ok(n) => Ok(n),
            Err(_) => lilytub_scheme::error::scm_error(
                sym!("out-of-range"),
                "",
                "Value out of range ~S to< ~S: ~S",
                Value::list(&[Value::int(0), crate::grob::vsize_to_scm(usize::MAX), v]),
                Value::list(&[v]),
            ),
        },
        None => lilytub_scheme::error::scm_error(
            sym!("wrong-type-arg"),
            "",
            "Wrong type (expecting ~A): ~S",
            Value::list(&[Value::str("exact integer"), v]),
            Value::list(&[v]),
        ),
    }
}

/// `Dot_column::calc_positioning_done`, the Scheme callback `ly:dot-column::calc-positioning-done`.
pub fn calc_positioning_done(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_positioning_done", 1, smob, "Grob")?;

    // Trigger note collision resolution first, since that may kill off
    // dots when merging.
    if let Some(collision) = Grob::unsmob(me.get_object(sym!("note-collision"))?) {
        collision.get_property(sym!("positioning-done"))?;
    }

    me.set_property(sym!("positioning-done"), Value::TRUE)?;

    let mut dots = extract_grob_set(Some(me), sym!("dots"))?;

    let mut parent_stems: Vec<&'static Grob> = Vec::new();
    let mut ss = 0.0;

    let mut commonx: Option<&'static Grob> = Some(me);
    for dot in &dots {
        let Some(n) = dot.get_y_parent() else {
            return null_dereference("Dot_column::calc_positioning_done", "a dot without Y parent");
        };
        commonx = n.common_refpoint(commonx, Axis::X);

        if let Some(stem) = Grob::unsmob(n.get_object(sym!("stem"))?) {
            commonx = stem.common_refpoint(commonx, Axis::X);

            if stem::first_head(stem)? == Some(n) {
                parent_stems.push(stem);
            }
        }
    }

    let mut boxes: Vec<Box> = Vec::new();
    // Upstream collects the stems in a `std::unordered_set` and so visits
    // them in an order that depends on their addresses; here they are
    // visited in the order in which they were found.
    let mut stems: Vec<&'static Grob> = Vec::new();

    let support = extract_grob_set(Some(me), sym!("side-support-elements"))?;

    let mut base_x = Interval::EMPTY;
    for parent_stem in &parent_stems {
        let Some(head) = stem::first_head(parent_stem)? else {
            return null_dereference("Dot_column::calc_positioning_done", "a stem that lost its first head");
        };
        base_x.unite(head.extent(commonx, Axis::X)?);
    }

    // TODO upstream: could this be refactored using side-position-interface?
    for &s in &support {
        if ss == 0.0 {
            ss = staff_symbol_referencer::staff_space(s)?;
        }

        // The Y extent of a rest cannot be inspected: rest collisions
        // should wait until after line breaking.
        let mut y = Interval::EMPTY;
        if has_interface(Some(s), sym!("rest-interface")) {
            base_x.unite(s.extent(commonx, Axis::X)?);
            continue;
        } else if has_interface(Some(s), sym!("stem-interface")) {
            let positions = stem::head_positions(s)?;
            let dir = get_grob_direction(s)?;
            assert_dir(dir, "Dot_column::calc_positioning_done")?;
            let y1 = positions.at(-dir);
            let y2 = y1 + get_grob_direction(s)?.sign() * 7.0;

            y.add_point(y1);
            y.add_point(y2);

            if !stems.contains(&s) {
                stems.push(s);
            }
        } else if has_interface(Some(s), sym!("note-head-interface")) {
            y = Interval::new(-1.1, 1.1);
        } else {
            warn::programming_error("unknown grob in dot col support", "");
            continue;
        }

        y.translate(staff_symbol_referencer::get_position(s)?);

        let b = Box::new(s.extent(commonx, Axis::X)?, y);
        boxes.push(b);

        if let Some(stem) = Grob::unsmob(s.get_object(sym!("stem"))?)
            && !stems.contains(&stem)
        {
            stems.push(stem);
        }
    }

    for &stem in &stems {
        if let Some(flag) = stem::flag(stem)? {
            let commony = stem.common_refpoint(Some(flag), Axis::Y);
            let y = flag.extent(commony, Axis::Y)? * (2.0 / ss);
            let x = flag.extent(commonx, Axis::X)?;

            boxes.push(Box::new(x, y));
        }
    }

    // The pure positions are used below because this callback is called
    // before line breaking occurs.  Because the actual Y positions of dots
    // may be linked to that of beams (dots are attached to rests, which
    // are shifted to avoid beams), their pure Y positions must be used
    // instead.
    cxx_sort::sort_by(&mut dots, |a, b| staff_symbol_referencer::pure_position_less(a, b))?;

    let chord_dots_limit = me.get_property(sym!("chord-dots-limit"))?;
    if number::is_number(chord_dots_limit) {
        // Sort the dots by stem, then check for dots above the limit for
        // each stem.
        let mut dots_each_stem: Vec<Vec<&'static Grob>> = vec![Vec::new(); parent_stems.len()];
        for dot in &dots {
            let Some(note) = dot.get_y_parent() else {
                return null_dereference("Dot_column::calc_positioning_done", "a dot without Y parent");
            };
            if let Some(stem) = Grob::unsmob(note.get_object(sym!("stem"))?) {
                for (j, parent_stem) in parent_stems.iter().enumerate() {
                    if stem == *parent_stem {
                        dots_each_stem[j].push(dot);
                        break;
                    }
                }
            }
        }

        for (j, parent_stem) in parent_stems.iter().enumerate() {
            let chord = stem::head_positions(parent_stem)?;
            let total_room = ((chord.length() as usize) + 2 + scm_to_size_t(chord_dots_limit)?) / 2;
            let mut total_dots = dots_each_stem[j].len();
            // Remove excessive dots from the ends of the stem.
            let mut first_dot = 0;
            while total_dots > total_room {
                if (total_dots - total_room).is_multiple_of(2) {
                    dots_each_stem[j][first_dot].suicide();
                    first_dot += 1;
                } else {
                    dots_each_stem[j][first_dot + total_dots - 1].suicide();
                }
                total_dots -= 1;
            }
        }
    }

    for i in (0..dots.len()).rev() {
        if !dots[i].is_live() {
            dots.remove(i);
        } else {
            // Undo any fake translations that were done in `add_head`.
            dots[i].translate_axis(-dots[i].relative_coordinate(Some(me), Axis::X)?, Axis::X);
        }
    }

    let problem = DotFormattingProblem::new(&boxes, base_x);

    let mut cfg = DotConfiguration::new(&problem);
    for &dot in &dots {
        let mut dp = DotPosition { dot: Some(dot), ..DotPosition::default() };

        if let Some(note) = dot.get_y_parent() {
            if has_interface(Some(note), sym!("note-head-interface")) {
                dp.dir = Direction::from_value(dot.get_property(sym!("direction"))?);
            }

            dp.x_extent = note.extent(commonx, Axis::X)?;
        }

        let mut p = staff_symbol_referencer::pure_get_rounded_position(dot)?;

        // Icky, since this should go via a Staff_symbol_referencer offset
        // callback, but adding a dot overwrites Y-offset.
        p += dot.get_property_real(sym!("staff-position"), 0.0)? as i32;
        dp.pos = p;

        cfg.remove_collision(p)?;
        cfg.set(p, dp);
        if staff_symbol_referencer::on_line(dot, p)? && dot.get_property(sym!("style"))? != sym!("kievan") {
            cfg.remove_collision(p)?;
        }
    }

    for (&p, ent) in cfg.iter() {
        let Some(dot) = ent.dot else {
            return null_dereference("Dot_column::calc_positioning_done", "a dot position without a dot");
        };
        staff_symbol_referencer::pure_set_position(dot, f64::from(p))?;
    }

    let x_offset = cfg.x_offset();
    let my_x = me.relative_coordinate(commonx, Axis::X)?;
    let padding = me.get_property_real(sym!("padding"), 0.0)?;
    me.translate_axis(x_offset - my_x + padding, Axis::X);
    Ok(Value::TRUE)
}

/// `Dot_column::add_head`: `static void add_head (Grob *dotcol, Grob *rh)`
pub fn add_head(me: &'static Grob, head: &'static Grob) -> R<()> {
    if let Some(d) = Grob::unsmob(head.get_object(sym!("dot"))?) {
        side_position_interface::add_support(me, head)?;

        pointer_group_interface::add_grob(me, sym!("dots"), d)?;
        d.set_property(sym!("Y-offset"), core_proc!("ly:grob::x-parent-positioning"))?;
        // Dot formatting requests the Y-offset, which for rests may
        // trigger post-linebreak callbacks.  On the other hand, the correct
        // X-offset of the dots is needed for horizontal collision
        // avoidance.  The translation here is undone in
        // `calc_positioning_done`, where the X-offset is done properly.
        if has_interface(Some(head), sym!("rest-interface")) {
            let length = head.extent(Some(head), Axis::X)?.length();
            d.translate_axis(length + scm_to_double(me.get_property(sym!("padding"))?)?, Axis::X);
        } else {
            d.set_property(sym!("X-offset"), core_proc!("ly:grob::x-parent-positioning"))?;
        }
        axis_group_interface::add_element(me, d)?;
    }
    Ok(())
}

/// `Dot_column::side_position`: declared in the header as a Scheme
/// callback, but upstream defines it nowhere.  The same holds for
/// `Dot_column::compare`, which therefore has no counterpart here.
pub fn side_position(arg1: Value) -> R {
    let _ = arg1;
    unported("Dot_column::side_position")
}

pub(crate) fn init() {
    prim!("ly:dot-column::calc-positioning-done", 1, 0, false, |a| calc_positioning_done(a[0]));
}
