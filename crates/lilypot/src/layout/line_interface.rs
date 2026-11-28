//! Generic line objects (lily/line-interface.cc, lily/include/line-interface.hh)
//! and `ly:line-interface::line` (lily/line-interface-scheme.cc).

use std::cell::Cell;

use lilypot_scheme::{R, Value, error, prim, sym};

use crate::grob::missing;
use crate::layout::prelude::*;
use crate::layout::{font_interface, staff_symbol_referencer};
use crate::misc::{contract, contract_mul_sub, contract_sub_mul};
use crate::program_option::STRICT_INFINITY_CHECKING;
use crate::stencil::round_polygon;

/// `std::max`: unlike `f64::max`, the result is `a` if either is NaN.
pub fn std_max(a: f64, b: f64) -> f64 {
    if a < b { b } else { a }
}

/// `std::min`: unlike `f64::min`, the result is `a` if either is NaN.
pub fn std_min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

/// `Line_interface::line`: `static Stencil line (Grob *me, Offset from, Offset to)`
pub fn line(me: &'static Grob, from: Offset, to: Offset) -> R<Stencil> {
    let thick = staff_symbol_referencer::line_thickness(me)? * me.get_property_real(sym!("thickness"), 1.0)?;

    let style = me.get_property(sym!("style"))?;
    if style == sym!("zigzag") {
        return make_zigzag_line(me, from, to);
    } else if style == sym!("trill") {
        return make_trill_line(me, from, to);
    } else if style == sym!("none") {
        return Ok(Stencil::default());
    }

    if style == sym!("dashed-line") || style == sym!("dotted-line") {
        let fraction = if style == sym!("dotted-line") { 0.0 } else { me.get_property_real(sym!("dash-fraction"), 0.4)? };

        let fraction = std_min(std_max(fraction, 0.0), 1.0);
        let mut period = staff_symbol_referencer::staff_space(me)? * me.get_property_real(sym!("dash-period"), 1.0)?;

        if period <= 0.0 {
            return Ok(Stencil::default());
        }

        let len = (to - from).length();
        // Dashed lines should begin and end with a dash, so there is one
        // more dash than there are full periods (dash plus whitespace).
        let full_period_count = (contract_sub_mul(len, period, fraction) / period).round_ties_even() as i32;
        let full_period_count = full_period_count.max(0);
        if full_period_count > 0 {
            period = len / (fraction + f64::from(full_period_count));
        }
        make_dashed_line(thick, from, to, period, fraction)
    } else {
        make_line(thick, from, to)
    }
}

/// `Line_interface::make_zigzag_line`: `static Stencil make_zigzag_line (Grob *me, Offset from, Offset to)`
pub fn make_zigzag_line(me: &'static Grob, from: Offset, to: Offset) -> R<Stencil> {
    let dz = to - from;

    let mut thick = staff_symbol_referencer::line_thickness(me)?;
    thick *= me.get_property_real(sym!("thickness"), 1.0)?;

    let staff_space = staff_symbol_referencer::staff_space(me)?;

    let mut w = me.get_property_real(sym!("zigzag-width"), 1.0)? * staff_space;
    let count = (dz.length() / w).ceil() as i32;
    w = dz.length() / f64::from(count);

    let l = me.get_property_real(sym!("zigzag-length"), 1.0)? * w;
    let h = if l > w / 2.0 { contract_mul_sub(l, l, w * w / 4.0).sqrt() } else { 0.0 };

    let rotation_factor = dz.direction();

    let mut points = [Offset::new(0.0, -h / 2.0), Offset::new(w / 2.0, h / 2.0), Offset::new(w, -h / 2.0)];
    for p in &mut points {
        *p = *p * rotation_factor;
    }

    let mut squiggle = make_line(thick, points[0], points[1])?;
    squiggle.add_stencil(&make_line(thick, points[1], points[2])?);

    let mut total = Stencil::default();
    for i in 0..count {
        let mut moved_squiggle = squiggle;
        moved_squiggle.translate(from + Offset::new(f64::from(i) * w, 0.0) * rotation_factor)?;
        total.add_stencil(&moved_squiggle);
    }

    Ok(total)
}

/// `Line_interface::make_trill_line`: `static Stencil make_trill_line (Grob *me, Offset from, Offset to)`
pub fn make_trill_line(me: &'static Grob, from: Offset, to: Offset) -> R<Stencil> {
    let mut dz = to - from;
    for a in Axis::BOTH {
        if dz[a].is_infinite() || dz[a].is_nan() || dz[a].abs() > 1e6 {
            warn::programming_error(&format!("Improbable offset for stencil: {:.6} staff space\nSetting to zero.", dz[a]), "");
            dz[a] = 0.0;
            if STRICT_INFINITY_CHECKING.with(Cell::get) {
                return error::misc("make_trill_line", "Improbable offset.", &[]);
            }
        }
    }

    let fm = font_interface::get_default_font(me)?.expect("font");

    let mut elt = fm.find_by_name("scripts.trill_element");
    elt.align_to(Axis::Y, 0.0)?;
    let elt_ext = elt.extent(Axis::X);
    let elt_len = elt_ext.length();
    // The real length of the trill element, so as not to exceed the
    // length allotted to the line: the element sticks out of its bounding
    // box so that two elements blend when concatenated.
    let skyp = missing::skylines_from_stencil(elt.to_value(), Value::NIL, Axis::Y)?;
    let elt_true_ext = Interval::new(skyp[LEFT].max_height(), skyp[RIGHT].max_height());
    let elt_true_len = elt_true_ext.length();
    if elt_true_len <= 0.0 {
        warn::programming_error("can't find scripts.trill_element", "");
        return Ok(elt);
    }
    // There is always at least one trill element, even if the allotted
    // space does not allow it.
    let mut line = elt;
    line.translate_axis(-elt_true_ext.at(LEFT), Axis::X)?;
    let mut total_len = elt_true_len;
    let delta = dz.length() - total_len;
    if delta > 0.0 {
        // The first element takes its true length; each further one only
        // adds `elt_len` because of the overlap.
        let num_extra_elements = (delta / elt_len) as usize;
        for _ in 0..num_extra_elements {
            line.add_at_edge(Axis::X, RIGHT, &elt, 0.0)?;
        }
        total_len = contract(num_extra_elements as f64, elt_len, total_len);
    }
    let expr = line.expr();
    let b = line.extent_box();
    let new_b = Box::new(Interval::new(0.0, total_len), b[Axis::Y]);
    let mut new_line = Stencil::new(new_b, expr);

    new_line.rotate_degrees(dz.angle_degrees(), Offset::new(-1.0, 0.0));
    new_line.translate(from)?;

    Ok(new_line)
}

/// `Line_interface::make_dashed_line`: `static Stencil make_dashed_line (Real th, Offset from, Offset to, Real, Real)`
pub fn make_dashed_line(th: f64, from: Offset, to: Offset, dash_period: f64, dash_fraction: f64) -> R<Stencil> {
    let dash_fraction = std_min(std_max(dash_fraction, 0.0), 1.0);
    let on = dash_fraction * dash_period;
    let off = std_max(0.0, dash_period - on);

    let at = Value::list(&[
        sym!("dashed-line"),
        Value::real(th),
        Value::real(on),
        Value::real(off),
        Value::real(to.x - from.x),
        Value::real(to.y - from.y),
        Value::real(0.0),
    ]);

    let mut b = Box::default();
    b.add_point(Offset::new(0.0, 0.0));
    b.add_point(to - from);

    b.x.widen(th / 2.0);
    b.y.widen(th / 2.0);

    let mut m = Stencil::new(b, at);
    m.translate(from)?;
    Ok(m)
}

/// `Line_interface::make_line`: `static Stencil make_line (Real th, Offset from, Offset to)`
pub fn make_line(th: f64, from: Offset, to: Offset) -> R<Stencil> {
    Ok(crate::stencil::make_line(th, from, to))
}

/// `Line_interface::make_arrow`: `static Stencil make_arrow (Offset beg, Offset end, Real thick, Real length, Real width)`
pub fn make_arrow(beg: Offset, end: Offset, thick: f64, length: f64, width: f64) -> R<Stencil> {
    let dir = (end - beg).direction();
    let mut points = [Offset::new(0.0, 0.0), Offset::new(-length, width), Offset::new(-length, -width)];

    for p in &mut points {
        *p = *p * dir + end;
    }

    round_polygon(&points, thick, -1.0, true)
}

/// `Line_interface::arrows`: `static Stencil arrows (Grob *me, Offset from, Offset to, bool from_arrow, bool to_arrow)`
pub fn arrows(me: &'static Grob, from: Offset, to: Offset, from_arrow: bool, to_arrow: bool) -> R<Stencil> {
    let mut a = Stencil::default();
    if from_arrow || to_arrow {
        let thick = staff_symbol_referencer::line_thickness(me)? * me.get_property_real(sym!("thickness"), 1.0)?;
        let ss = staff_symbol_referencer::staff_space(me)?;

        let len = me.get_property_real(sym!("arrow-length"), 1.3 * ss)?;
        let wid = me.get_property_real(sym!("arrow-width"), 0.5 * ss)?;

        if to_arrow {
            a.add_stencil(&make_arrow(from, to, thick, len, wid)?);
        }

        if from_arrow {
            a.add_stencil(&make_arrow(to, from, thick, len, wid)?);
        }
    }

    Ok(a)
}

pub(crate) fn init() {
    prim!("ly:line-interface::line", 5, 0, false, |a| {
        const SUBR: &str = "ly_line_interface__line";
        let me = assert_smob::<Grob>(SUBR, 1, a[0], "Grob")?;
        for (i, v) in a.iter().enumerate().skip(1) {
            assert_type(number::is_number(*v), SUBR, i + 1, *v, "number")?;
        }

        let from = Offset::new(to_real(a[1], 0.0), to_real(a[2], 0.0));
        let to = Offset::new(to_real(a[3], 0.0), to_real(a[4], 0.0));

        Ok(line(me, from, to)?.to_value())
    });
}
