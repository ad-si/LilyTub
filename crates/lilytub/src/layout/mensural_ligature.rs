//! Mensural ligatures (lily/mensural-ligature.cc,
//! lily/include/mensural-ligature.hh).

use lilytub_scheme::{R, Value, error, prim, sym};

use crate::geometry::sign;
use crate::layout::gregorian_ligature::scm_to_int;
use crate::layout::prelude::*;
use crate::layout::{font_interface, staff_symbol_referencer};
use crate::misc::{contract, contract_mul_sub};
use crate::stencil::{beam, blank, round_filled_box};

// The bits of the `primitive` property of a head in a ligature.
pub const MLP_NONE: i32 = 0x00;
/// A stem upwards on the left.
pub const MLP_UP: i32 = 0x01;
/// A stem downwards on the left.
pub const MLP_DOWN: i32 = 0x02;
/// A join or stem upwards on the right.
pub const MLP_JOIN_UP: i32 = 0x04;
/// A join or stem downwards on the right.
pub const MLP_JOIN_DOWN: i32 = 0x08;
pub const MLP_BREVIS: i32 = 0x10;
pub const MLP_LONGA: i32 = 0x20;
pub const MLP_MAXIMA: i32 = 0x40;
pub const MLP_FLEXA_BEGIN: i32 = 0x80;
pub const MLP_FLEXA_END: i32 = 0x100;
pub const MLP_STEM: i32 = MLP_UP | MLP_DOWN;
pub const MLP_RIGHT_STEM: i32 = MLP_JOIN_UP | MLP_JOIN_DOWN;
pub const MLP_SINGLE_HEAD: i32 = MLP_BREVIS | MLP_LONGA | MLP_MAXIMA;
pub const MLP_FLEXA: i32 = MLP_FLEXA_BEGIN | MLP_FLEXA_END;
pub const MLP_ANY: i32 = MLP_FLEXA | MLP_SINGLE_HEAD;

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

/// `brew_flexa`: one half of a flexa, i.e. the portion of a single note,
/// so that the two notes of a flexa can be coloured independently.
fn brew_flexa(me: &'static Grob, solid: bool, width: f64, thickness: f64, begin: bool) -> R<Stencil> {
    let mut width = width;
    let staff_space = staff_symbol_referencer::staff_space(me)?;

    // The horizontal lines of the flexa are as thick as those of the
    // neomensural brevis note head (see mf/parmesan-heads.mf).  Only the
    // thickness of the vertical lines is adjustable.
    let horizontal_line_thickness = staff_space * 0.35;

    let height = staff_space - horizontal_line_thickness;
    let mut stencil;
    let interval = me.get_property_real(sym!("flexa-interval"), 0.0)?;
    let slope = (interval / 2.0 * staff_space) / width;

    // Compensates the optical illusion regarding the vertical position of
    // the left and right endings due to the slope.
    let ypos_correction = -0.1 * staff_space * sign(slope);
    let slope_correction = 0.2 * staff_space * sign(slope);
    let corrected_slope = slope + slope_correction / width;
    let blotdiameter = layout_of(me, "brew_flexa")?.get_dimension(sym!("blot-diameter"))?;
    width = contract(2.0, blotdiameter, width);

    if solid {
        // A colorated flexa.
        stencil = beam(corrected_slope, width * 0.5, staff_space, blotdiameter);
    } else {
        // The outline.
        stencil = beam(corrected_slope, thickness, height, blotdiameter);
        if !begin {
            // One fused value, reused for both translations in the binary.
            let shift = contract_mul_sub(width, 0.5, thickness);
            stencil.translate_axis(shift, Axis::X)?;
            stencil.translate_axis(corrected_slope * shift, Axis::Y)?;
        }

        let mut bottom_edge = beam(corrected_slope, width * 0.5, horizontal_line_thickness, blotdiameter);
        bottom_edge.translate_axis(-0.5 * height, Axis::Y)?;
        stencil.add_stencil(&bottom_edge);

        let mut top_edge = beam(corrected_slope, width * 0.5, horizontal_line_thickness, blotdiameter);
        top_edge.translate_axis(0.5 * height, Axis::Y)?;
        stencil.add_stencil(&top_edge);
    }

    if begin {
        stencil.translate_axis(ypos_correction, Axis::Y)?;
    } else {
        stencil.translate_axis(contract_mul_sub(0.5, thickness, blotdiameter), Axis::X)?;

        stencil.translate_axis(interval / -4.0 * staff_space, Axis::Y)?;
    }

    stencil.translate_axis(-thickness, Axis::X)?;

    Ok(stencil)
}

/// `internal_brew_primitive`: the stencil of one head of a ligature.
fn internal_brew_primitive(me: &'static Grob) -> R<Stencil> {
    let primitive_scm = me.get_property(sym!("primitive"))?;
    if primitive_scm.is_nil() {
        warn::programming_error("Mensural_ligature: undefined primitive -> ignoring grob", "");
        return Ok(blank_point());
    }
    let primitive = scm_to_int(primitive_scm)?;

    let mut thickness = 0.0;
    let mut width = 0.0;
    let mut flexa_width = 0.0;
    let staff_space = staff_symbol_referencer::staff_space(me)?;

    let style = me.get_property(sym!("style"))?;
    let black = style == sym!("blackpetrucci");
    let semi = style == sym!("semipetrucci");

    if primitive & MLP_ANY != 0 {
        thickness = me.get_property_real(sym!("thickness"), 0.13)?;
        width = me.get_property_real(sym!("head-width"), staff_space)? - thickness;
    }
    if primitive & MLP_FLEXA != 0 {
        flexa_width = me.get_property_real(sym!("flexa-width"), 2.0)? * staff_space;
    }

    let mut out;
    let note_shape = primitive & MLP_ANY;
    let fm = font_interface::get_default_font(me)?.expect("font");
    let mut color = "";
    if black {
        color = "black";
    }
    if semi {
        color = "semi";
    }

    match note_shape {
        MLP_NONE => return Ok(blank_point()),
        MLP_MAXIMA | MLP_LONGA | MLP_BREVIS => {
            let duration_log = match note_shape {
                MLP_MAXIMA => -3,
                MLP_LONGA => -2,
                _ => -1,
            };
            let suffix = format!("{duration_log}{color}{}mensural", if duration_log < -1 { "lig" } else { "" });
            let mut index = String::from("noteheads.s");
            out = fm.find_by_name(&format!("{index}r{suffix}"));
            if !out.is_empty() && !staff_symbol_referencer::on_line(me, me.get_property_int(sym!("staff-position"), 0)?)? {
                index.push('r');
            }
            out = fm.find_by_name(&format!("{index}{suffix}"));
        }
        MLP_FLEXA_BEGIN | MLP_FLEXA_END => {
            out = brew_flexa(me, black, flexa_width, thickness, note_shape == MLP_FLEXA_BEGIN)?;
        }
        _ => {
            warn::programming_error("Mensural_ligature: unexpected case fall-through", "");
            return Ok(blank_point());
        }
    }

    // The thickness, because the stem end of the glyph
    // "noteheads.sM2ligmensural" is round.
    let blotdiameter = thickness;
    // The length of a longa stem ought to be taken from the font.
    let longa_stem_length = 5;
    let stem_length = f64::from(longa_stem_length) * 0.5 * staff_space;

    if primitive & MLP_STEM != 0 {
        // Assume MLP_UP.
        let mut y_bottom = 0.0;
        let mut y_top = stem_length;

        if primitive & MLP_DOWN != 0 {
            y_bottom = -y_top;
            y_top = 0.0;
        }

        let x_extent = Interval::new(-thickness, 0.0);
        let y_extent = Interval::new(y_bottom, y_top);
        let join_box = Box::new(x_extent, y_extent);

        let join = round_filled_box(join_box, blotdiameter);
        out.add_stencil(&join);
    }

    let has_join = me.get_property_bool(sym!("add-join"))?;
    let has_right_stem = primitive & MLP_RIGHT_STEM != 0;
    if has_join || has_right_stem {
        let join_right = if has_join {
            scm_to_int(me.get_property(sym!("delta-position"))?)?
        } else if primitive & MLP_JOIN_UP != 0 {
            longa_stem_length
        } else {
            -longa_stem_length
        };
        if join_right != 0 {
            let mut y_top = f64::from(join_right) * 0.5 * staff_space;
            let mut y_bottom = 0.0;

            if y_top < 0.0 {
                y_bottom = y_top;
                y_top = 0.0;

                if has_join {
                    // If the previous note is longa-shaped, the joining
                    // line may hide the stem, so the join is made longer
                    // to serve as stem as well.
                    if primitive & (MLP_LONGA | MLP_JOIN_DOWN) != 0 {
                        y_bottom -= contract(0.25, blotdiameter, stem_length);
                    }

                    // Likewise if the next note has a left upward stem.
                    if primitive & MLP_JOIN_UP != 0 {
                        y_top = contract(0.25, blotdiameter, stem_length);
                    }
                }
            }

            let x_extent = Interval::new(width - thickness, width);
            let y_extent = Interval::new(y_bottom, y_top);
            let join_box = Box::new(x_extent, y_extent);
            let join = round_filled_box(join_box, blotdiameter);

            out.add_stencil(&join);
        } else {
            warn::programming_error("Mensural_ligature: (join_right == 0)", "");
        }
    }

    Ok(out)
}

/// `Mensural_ligature::brew_ligature_primitive`, the Scheme callback `ly:mensural-ligature::brew-ligature-primitive`.
pub fn brew_ligature_primitive(smob: Value) -> R {
    let me = assert_smob::<Grob>("brew_ligature_primitive", 1, smob, "Grob")?;
    Ok(internal_brew_primitive(me)?.to_value())
}

/// `Mensural_ligature::print`, the Scheme callback `ly:mensural-ligature::print`:
/// the ligature itself draws nothing.
pub fn print(_smob: Value) -> R {
    Ok(Value::NIL)
}

pub(crate) fn init() {
    prim!("ly:mensural-ligature::brew-ligature-primitive", 1, 0, false, |a| brew_ligature_primitive(a[0]));
    prim!("ly:mensural-ligature::print", 1, 0, false, |a| print(a[0]));
}
