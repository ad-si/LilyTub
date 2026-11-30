//! Port of lily/flag.cc: the `Flag` class, which upstream defines inside
//! the `.cc` file.  (There is a more flexible reimplementation in Scheme,
//! flag-styles.scm; upstream keeps both.)

use lilytub_scheme::{R, Value, prim, sym};

use crate::layout::directional_element_interface::get_grob_direction;
use crate::layout::note_head::default_font;
use crate::layout::prelude::*;
use crate::layout::staff_symbol_referencer::{INT_MAX, assert_dir, layout_of, null_dereference};
use crate::layout::{staff_symbol_referencer, stem};
use crate::stencil::as_stencil;

/// The stem: the X parent, which upstream dereferences unchecked.
fn stem_of(me: &'static Grob, function: &str) -> R<&'static Grob> {
    match me.get_x_parent() {
        Some(stem) => Ok(stem),
        None => null_dereference(function, "a flag without X parent"),
    }
}

/// `Flag::width`, the Scheme callback `ly:flag::width`.
pub fn width(smob: Value) -> R {
    let me = assert_smob::<Grob>("width", 1, smob, "Grob")?;
    let Some(sten) = as_stencil(me.get_property(sym!("stencil"))?) else {
        return Ok(Interval::new(0.0, 0.0).to_value());
    };

    let stem = stem_of(me, "Flag::width")?;

    // This reproduces a bad hard-coding that has been in the code for quite
    // some time: the bounding boxes of the flags are slightly off.
    let ext = sten.extent(Axis::X);
    let stem_right = stem.extent(Some(stem), Axis::X)?.at(RIGHT);
    Ok(Interval::new(ext.left - stem_right, ext.right - stem_right).to_value())
}

/// `Flag::glyph_name`, the Scheme callback `ly:flag::glyph-name`.
pub fn glyph_name(smob: Value) -> R {
    let me = assert_smob::<Grob>("glyph_name", 1, smob, "Grob")?;

    let stem = stem_of(me, "Flag::glyph_name")?;
    let d = get_grob_direction(stem)?;
    let log = stem::duration_log(stem)?;
    let flag_style_scm = me.get_property(sym!("style"))?;
    let flag_style = flag_style_scm.symbol_name().unwrap_or("");

    let staffline_offs = if flag_style == "mensural" {
        // Mensural notation: notes on staff lines use different flags than
        // notes between staff lines, so that flags are always vertically
        // aligned with the staff lines: the inner end of a flag always
        // touches a staff line.
        let ss = staff_symbol_referencer::staff_space(me)?;
        let stem_ext = stem.extent(Some(stem), Axis::Y)?;
        assert_dir(d, "Flag::glyph_name")?;
        let p = (stem_ext.at(d) * 2.0 / ss).round_ties_even() as i32;
        if staff_symbol_referencer::on_line(stem, p)? { "0" } else { "1" }
    } else {
        ""
    };

    let dir = if d == UP { 'u' } else { 'd' };
    let font_char = format!("{flag_style}{dir}{staffline_offs}{log}");
    Ok(Value::string(format!("flags.{font_char}")))
}

/// `Flag::print`, the Scheme callback `ly:flag::print`.
pub fn print(smob: Value) -> R {
    let me = assert_smob::<Grob>("print", 1, smob, "Grob")?;
    let stem = stem_of(me, "Flag::print")?;

    let d = get_grob_direction(stem)?;
    let flag_style_scm = me.get_property(sym!("style"))?;
    let flag_style = flag_style_scm.symbol_name().unwrap_or("");

    if flag_style == "no-flag" {
        return Ok(Stencil::default().to_value());
    }

    let dir = if d == UP { 'u' } else { 'd' };
    let fm = default_font(me)?;
    let font_char = me.get_property_string(sym!("glyph-name"), "")?;
    let mut flag = fm.find_by_name(&font_char);
    if flag.is_empty() {
        me.warning(&format!("flag `{font_char}' not found"));
    }

    // TODO upstream: maybe the property stroke-style should take different
    // values, e.g. "" (no stroke), "single" and "double"; currently it is
    // '() or "grace".
    let stroke_style_scm = me.get_property(sym!("stroke-style"))?;
    if let Some(stroke_style) = stroke_style_scm.as_string()
        && !stroke_style.is_empty()
    {
        let mut font_char = format!("{flag_style}{dir}{stroke_style}");
        let mut stroke = fm.find_by_name(&format!("flags.{font_char}"));
        if stroke.is_empty() {
            font_char = format!("{dir}{stroke_style}");
            stroke = fm.find_by_name(&format!("flags.{font_char}"));
        }
        if stroke.is_empty() {
            me.warning(&format!("flag stroke `{font_char}' not found"));
        } else {
            flag.add_stencil(&stroke);
        }
    }

    Ok(flag.to_value())
}

/// `Flag::pure_calc_y_offset`, the Scheme callback `ly:flag::pure-calc-y-offset`.
pub fn pure_calc_y_offset(smob: Value, _beg: Value, _end: Value) -> R {
    internal_calc_y_offset(smob, true)
}

/// `Flag::calc_y_offset`, the Scheme callback `ly:flag::calc-y-offset`.
pub fn calc_y_offset(smob: Value) -> R {
    internal_calc_y_offset(smob, false)
}

/// `Flag::internal_calc_y_offset`.
pub fn internal_calc_y_offset(smob: Value, pure: bool) -> R {
    let me = assert_smob::<Grob>("internal_calc_y_offset", 1, smob, "Grob")?;
    let stem = stem_of(me, "Flag::internal_calc_y_offset")?;
    let d = get_grob_direction(stem)?;

    let blot = layout_of(me)?.get_dimension(sym!("blot-diameter"))?;

    let stem_extent = if pure { stem.pure_y_extent(Some(stem), 0, INT_MAX)? } else { stem.extent(Some(stem), Axis::Y)? };

    if stem_extent.is_empty() {
        return Ok(Value::real(0.0));
    }
    assert_dir(d, "Flag::internal_calc_y_offset")?;
    Ok(Value::real(stem_extent.at(d) - d.sign() * blot / 2.0))
}

/// `Flag::calc_x_offset`, the Scheme callback `ly:flag::calc-x-offset`.
pub fn calc_x_offset(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_x_offset", 1, smob, "Grob")?;
    let stem = stem_of(me, "Flag::calc_x_offset")?;
    Ok(Value::real(stem.extent(Some(stem), Axis::X)?.at(RIGHT)))
}

pub(crate) fn init() {
    prim!("ly:flag::width", 1, 0, false, |a| width(a[0]));
    prim!("ly:flag::glyph-name", 1, 0, false, |a| glyph_name(a[0]));
    prim!("ly:flag::print", 1, 0, false, |a| print(a[0]));
    prim!("ly:flag::pure-calc-y-offset", 3, 0, false, |a| pure_calc_y_offset(a[0], a[1], a[2]));
    prim!("ly:flag::calc-y-offset", 1, 0, false, |a| calc_y_offset(a[0]));
    prim!("ly:flag::calc-x-offset", 1, 0, false, |a| calc_x_offset(a[0]));
}
