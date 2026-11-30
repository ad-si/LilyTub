//! Vaticana style Gregorian ligatures (lily/vaticana-ligature.cc,
//! lily/include/vaticana-ligature.hh).

use lilytub_scheme::{R, Value, error, prim, sym};

use crate::geometry::sign;
use crate::layout::gregorian_ligature::scm_to_int;
use crate::layout::line_interface::std_min;
use crate::layout::prelude::*;
use crate::layout::{font_interface, staff_symbol_referencer};
use crate::misc::contract;
use crate::stencil::{bezier_sandwich, blank, filled_box, round_filled_box};

/// Ligature context info (vaticana-ligature.hh), extending the values in
/// `gregorian_ligature`: this head is stacked on the previous one.
pub const STACKED_HEAD: i32 = 0x0100;

/// The layout of a grob, which upstream dereferences without a check.
fn layout_of(me: &'static Grob, function: &str) -> R<&'static OutputDef> {
    match me.layout() {
        Some(layout) => Ok(layout),
        None => error::misc(function, "grob ~a has no layout (it was not typeset in a system)", &[Value::string(me.name())]),
    }
}

fn blank_point() -> Stencil {
    blank(Box::new(Interval::new(0.0, 0.0), Interval::new(0.0, 0.0)))
}

/// `vaticana_brew_cauda`: the vertical line down from a head.
fn vaticana_brew_cauda(me: &'static Grob, pos: i32, delta_pitch: i32, thickness: f64, blotdiameter: f64) -> R<Stencil> {
    let mut delta_pitch = delta_pitch;
    let on_staffline = staff_symbol_referencer::on_line(me, pos)?;
    let above_staff = f64::from(pos) > staff_symbol_referencer::staff_span(me)?.at(UP);

    if delta_pitch > -1 {
        me.programming_error("flexa cauda: invalid delta_pitch; assuming -1");
        delta_pitch = -1;
    }
    let length = if on_staffline {
        if delta_pitch >= -1 {
            1.30
        } else if delta_pitch >= -2 {
            1.35
        } else {
            1.85
        }
    } else if delta_pitch >= -1 {
        if above_staff { 1.30 } else { 1.00 }
    } else if delta_pitch >= -2 {
        1.35
    } else if delta_pitch >= -3 {
        1.50
    } else {
        1.85
    };
    let cauda_box = Box::new(Interval::new(0.0, thickness), Interval::new(-length, 0.0));
    Ok(round_filled_box(cauda_box, blotdiameter))
}

/// `vaticana_brew_flexa`: the curved shape that joins two heads.
fn vaticana_brew_flexa(me: &'static Grob, solid: bool, line_thickness: f64) -> R<Stencil> {
    let staff_space = staff_symbol_referencer::staff_space(me)?;
    let mut stencil = Stencil::default();
    let right_height = 0.6 * staff_space;

    let flexa_height_scm = me.get_property(sym!("flexa-height"))?;
    let interval = if !flexa_height_scm.is_nil() {
        f64::from(scm_to_int(flexa_height_scm)?)
    } else {
        me.warning("Vaticana_ligature: flexa-height undefined; assuming 0");
        0.0
    };

    if interval >= 0.0 {
        me.warning("ascending vaticana style flexa");
    }

    let width = me.get_property_real(sym!("flexa-width"), 2.0)?;

    // Compensates the curve thickness, which appears to be smaller in the
    // steep section of the bend.
    let left_height = contract(std_min(0.12 * interval.abs(), 0.3), staff_space, right_height);

    // Compensates the optical illusion regarding the vertical position of
    // the left and right endings due to the curved shape.
    let ypos_correction = -0.1 * staff_space * sign(interval);
    let interval_correction = 0.2 * staff_space * sign(interval);
    let corrected_interval = contract(interval, staff_space, interval_correction);

    // The middle curve of the flexa shape.
    let curve = Bezier {
        control: [
            Offset::new(0.00 * width, 0.0),
            Offset::new(0.33 * width, corrected_interval / 2.0),
            Offset::new(0.66 * width, corrected_interval / 2.0),
            Offset::new(1.00 * width, corrected_interval / 2.0),
        ],
    };

    let mut top_curve = curve;
    let mut bottom_curve = curve;
    for i in 0..4 {
        // Fused (vector fmla) in the binary.
        let curve_thickness = 0.33 * contract(f64::from(3 - i), left_height, f64::from(i) * right_height);
        top_curve.control[i as usize] += Offset::new(0.0, 0.5 * curve_thickness);
        bottom_curve.control[i as usize] -= Offset::new(0.0, 0.5 * curve_thickness);
    }

    if solid {
        let solid_head = bezier_sandwich(top_curve, bottom_curve, 0.0);
        stencil.add_stencil(&solid_head);
    } else {
        // The outline.
        let mut inner_top_curve = top_curve;
        inner_top_curve.translate(Offset::new(0.0, -line_thickness));
        let top_edge = bezier_sandwich(top_curve, inner_top_curve, 0.0);
        stencil.add_stencil(&top_edge);

        let mut inner_bottom_curve = bottom_curve;
        inner_bottom_curve.translate(Offset::new(0.0, line_thickness));
        let bottom_edge = bezier_sandwich(bottom_curve, inner_bottom_curve, 0.0);
        stencil.add_stencil(&bottom_edge);

        // A filled box for the left edge stands out from the flexa shape
        // if the interval is big and the line thin; upstream keeps it for
        // want of a proper slope value.
        let left_edge_box = Box::new(Interval::new(0.0, line_thickness), Interval::new(-0.5 * left_height, 0.5 * left_height));
        let left_edge = filled_box(left_edge_box);
        stencil.add_stencil(&left_edge);

        let right_edge_box = Box::new(Interval::new(-line_thickness, 0.0), Interval::new(-0.5 * right_height, 0.5 * right_height));
        let mut right_edge = filled_box(right_edge_box);
        right_edge.translate_axis(width, Axis::X)?;
        right_edge.translate_axis(corrected_interval / 2.0, Axis::Y)?;
        stencil.add_stencil(&right_edge);
    }
    stencil.translate_axis(ypos_correction, Axis::Y)?;
    Ok(stencil)
}

/// `vaticana_brew_join`: the vertical line that joins two heads.
fn vaticana_brew_join(me: &'static Grob, delta_pitch: i32, join_thickness: f64, blotdiameter: f64) -> R<Stencil> {
    let staff_space = staff_symbol_referencer::staff_space(me)?;
    if delta_pitch == 0 {
        me.programming_error("Vaticana_ligature: zero join (delta_pitch == 0)");
        return Ok(blank_point());
    }
    let x_extent = Interval::new(0.0, join_thickness);
    let y_extent = if delta_pitch > 0 {
        // An ascending join.
        Interval::new(0.0, f64::from(delta_pitch) * 0.5 * staff_space)
    } else {
        // A descending join.
        Interval::new(f64::from(delta_pitch) * 0.5 * staff_space, 0.0)
    };
    let join_box = Box::new(x_extent, y_extent);
    Ok(round_filled_box(join_box, blotdiameter))
}

/// `vaticana_brew_primitive`: the stencil of one head of a ligature.
fn vaticana_brew_primitive(me: &'static Grob) -> R<Stencil> {
    let glyph_name_scm = me.get_property(sym!("glyph-name"))?;
    if glyph_name_scm.is_nil() {
        me.programming_error("Vaticana_ligature: undefined glyph-name -> ignoring grob");
        return Ok(blank_point());
    }

    // `from_scm<std::string>` asserts that it is given a string.
    let Some(glyph_name) = glyph_name_scm.as_string() else {
        return error::wrong_type("from_scm<std::string>", 1, glyph_name_scm);
    };

    let mut out;
    let thickness = me.get_property_real(sym!("thickness"), 1.0)?;

    let layout = layout_of(me, "vaticana_brew_primitive")?;
    let line_thickness = thickness * layout.get_dimension(sym!("line-thickness"))?;

    let blotdiameter = layout.get_dimension(sym!("blot-diameter"))?;

    let pos = staff_symbol_referencer::get_rounded_position(me)?;

    let delta_pitch_scm = me.get_property(sym!("delta-position"))?;
    let delta_pitch = if !delta_pitch_scm.is_nil() { scm_to_int(delta_pitch_scm)? } else { 0 };

    let head_x_offset = me.get_property_real(sym!("head-x-offset"), 0.0)?;

    let add_stem = me.get_property_bool(sym!("add-stem"))?;
    let add_cauda = me.get_property_bool(sym!("add-cauda"))?;
    let add_join = me.get_property_bool(sym!("add-join"))?;

    if glyph_name.is_empty() {
        // An empty head, typically the right side of a curved flexa
        // shape, which the associated left side head has typeset already.
        // All that may be left to do is to draw a vertical join to the
        // next head.
        let staff_space = staff_symbol_referencer::staff_space(me)?;
        let flexa_width = me.get_property_real(sym!("flexa-width"), 2.0)? * staff_space;
        out = blank(Box::new(Interval::new(0.0, 0.5 * flexa_width), Interval::new(0.0, 0.0)));
    } else if glyph_name == "flexa" {
        out = vaticana_brew_flexa(me, true, line_thickness)?;
    } else {
        out = font_interface::get_default_font(me)?.expect("font").find_by_name(&format!("noteheads.s{glyph_name}"));
    }
    out.translate_axis(head_x_offset, Axis::X)?;
    let head_width = out.extent(Axis::X).length();

    if add_cauda {
        let cauda = vaticana_brew_cauda(me, pos, delta_pitch, line_thickness, blotdiameter)?;
        out.add_stencil(&cauda);
    }

    if add_stem {
        let mut stem = vaticana_brew_cauda(me, pos, -1, line_thickness, blotdiameter)?;
        stem.translate_axis(head_width - line_thickness, Axis::X)?;
        out.add_stencil(&stem);
    }

    if add_join {
        let mut join = vaticana_brew_join(me, delta_pitch, line_thickness, blotdiameter)?;
        join.translate_axis(head_width - line_thickness, Axis::X)?;
        out.add_stencil(&join);
    }

    Ok(out)
}

/// `Vaticana_ligature::brew_ligature_primitive`, the Scheme callback `ly:vaticana-ligature::brew-ligature-primitive`.
pub fn brew_ligature_primitive(smob: Value) -> R {
    let me = assert_smob::<Grob>("brew_ligature_primitive", 1, smob, "Grob")?;
    Ok(vaticana_brew_primitive(me)?.to_value())
}

/// `Vaticana_ligature::print`, the Scheme callback `ly:vaticana-ligature::print`:
/// the ligature itself draws nothing.
pub fn print(_smob: Value) -> R {
    Ok(Value::NIL)
}

pub(crate) fn init() {
    prim!("ly:vaticana-ligature::brew-ligature-primitive", 1, 0, false, |a| brew_ligature_primitive(a[0]));
    prim!("ly:vaticana-ligature::print", 1, 0, false, |a| print(a[0]));
}
