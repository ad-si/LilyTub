//! Port of lily/rest.cc (lily/include/rest.hh).

use lilytub_scheme::{R, Value, number, prim, sym};

use crate::cxx_sort;
use crate::layout::directional_element_interface::get_grob_direction;
use crate::layout::note_head::default_font;
use crate::layout::prelude::*;
use crate::layout::staff_symbol_referencer;
use crate::layout::staff_symbol_referencer::{null_dereference, reals_from_list, scm_to_int, to_int_or};
use crate::stencil::as_stencil;

/// `Rest::y_offset_callback`, the Scheme callback `ly:rest::y-offset-callback`.
pub fn y_offset_callback(smob: Value) -> R {
    let me = assert_smob::<Grob>("y_offset_callback", 1, smob, "Grob")?;
    let duration_log = scm_to_int(me.get_property(sym!("duration-log"))?)?;
    let ss = staff_symbol_referencer::staff_space(me)?;

    let dir = get_grob_direction(me)?;
    Ok(Value::real(ss * 0.5 * staff_position_internal(me, duration_log, dir)?))
}

/// `Rest::staff_position_internal`: `static Real staff_position_internal (Grob *, int duration_log, Direction dir)`
/// (upstream also accepts a null grob, for which the position is 0).
pub fn staff_position_internal(me: &'static Grob, duration_log: i32, dir: Direction) -> R<f64> {
    let position_override = number::is_number(me.get_property(sym!("staff-position"))?);
    let mut pos;

    if position_override {
        pos = me.get_property_real(sym!("staff-position"), 0.0)?;

        // Semibreve rests are positioned one staff line off.
        if duration_log == 0 {
            return Ok(pos + 2.0);
        }

        // The client is trusted on good positioning; it would be tempting
        // to align rests longer than a quarter to staff lines, but custom
        // rest shapes may not need that sort of care.
        return Ok(pos);
    }

    // Only an exact integer counts as voiced position.
    let vpos = f64::from(dir.0 * to_int_or(me.get_property(sym!("voiced-position"))?, 0));
    pos = vpos;

    if duration_log > 1 {
        // Only half notes or longer want alignment with staff lines.
        return Ok(pos);
    }

    // A staff symbol is needed for actually aligning anything.
    let Some(staff) = staff_symbol_referencer::get_staff_symbol(me)? else { return Ok(pos) };

    let mut linepos = reals_from_list(staff.get_property(sym!("line-positions"))?)?;

    if linepos.is_empty() {
        return Ok(pos);
    }

    if linepos.len() == 1 && duration_log < 0 && get_grob_direction(me)? == CENTER {
        return Ok(linepos[0] - 2.0);
    }

    cxx_sort::sort_arithmetic(&mut linepos);

    // `std::upper_bound`: the index of the first line above `pos`.
    if duration_log == 0 {
        // Lower voice semibreve rests generally hang a line lower.
        if dir < CENTER {
            pos -= 2.0;
        }

        // A semibreve rest hangs from the next available line, except
        // when there is none.
        let it = linepos.partition_point(|&line| line <= pos);
        pos = if it != linepos.len() { linepos[it] } else { linepos[linepos.len() - 1] };
    } else {
        let mut it = linepos.partition_point(|&line| line <= pos);
        // `if (it != linepos.begin ()) --it;`
        it = it.saturating_sub(1);
        pos = linepos[it];
    }

    // Finished for the neutral position.
    if dir == CENTER {
        return Ok(pos);
    }

    // A voiced position is only used if it is on the proper side of the
    // neutral one.
    let neutral = staff_position_internal(me, duration_log, CENTER)?;

    if dir.sign() * (pos - neutral) > 0.0 { Ok(pos) } else { Ok(neutral + vpos) }
}

/// `Rest::calc_cross_staff`, the Scheme callback `ly:rest::calc-cross-staff`.
///
/// A rest might lie under a beam, in which case it should be cross-staff
/// if the beam is, because the rest's position depends on the formatting
/// of the beam.
pub fn calc_cross_staff(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_cross_staff", 1, smob, "Grob")?;
    let Some(stem) = Grob::unsmob(me.get_object(sym!("stem"))?) else {
        return Ok(Value::FALSE);
    };

    stem.get_property(sym!("cross-staff"))
}

/// `Rest::glyph_name`: `static std::string glyph_name (Grob *, int durlog, const std::string &style, bool try_ledgers, Real offset)`
pub fn glyph_name(me: &'static Grob, durlog: i32, style: &str, try_ledgers: bool, offset: f64) -> R<String> {
    let mut is_ledgered = false;
    if try_ledgers && (durlog == -1 || durlog == 0 || durlog == 1) {
        let pos = (staff_symbol_referencer::get_position(me)? + offset) as i32;
        // Half rests need a ledger if not lying on a staff line, whole
        // rests if not hanging from a staff line, breve rests if neither
        // lying on nor hanging from a staff line.
        is_ledgered =
            !staff_symbol_referencer::on_staff_line(me, pos)? && !(durlog == -1 && staff_symbol_referencer::on_staff_line(me, pos + 2)?);
    }

    let mut actual_style = style;

    if style == "mensural" || style == "neomensural" {
        // The ancient font does not provide ledgered rests; hence the "o"
        // suffix in the glyph name would be bogus.
        is_ledgered = false;

        // There are no 32th/64th/128th mensural/neomensural rests; these
        // revert to the default style.
        if durlog > 4 {
            actual_style = "";
        }
    }

    if (style == "classical" || style == "z") && durlog != 2 {
        // These styles differ from the default in quarter rests only.
        actual_style = "";
    }

    if style == "default" {
        // Some parts of LilyPond still prefer the style "default" over "".
        actual_style = "";
    }

    Ok(format!("rests.{durlog}{}{actual_style}", if is_ledgered { "o" } else { "" }))
}

/// `Rest::brew_internal_stencil`: `static SCM brew_internal_stencil (Grob *, bool)`
pub fn brew_internal_stencil(me: &'static Grob, ledgered: bool) -> R<Value> {
    let durlog_scm = me.get_property(sym!("duration-log"))?;
    if !number::is_number(durlog_scm) {
        return Ok(Stencil::default().to_value());
    }

    let durlog = scm_to_int(durlog_scm)?;

    let style_scm = me.get_property(sym!("style"))?;
    let style = style_scm.symbol_name().unwrap_or("default");

    let fm = default_font(me)?;
    let font_char = glyph_name(me, durlog, style, ledgered, 0.0)?;
    let mut out = fm.find_by_name(&font_char);
    if out.is_empty() {
        me.warning(&format!("rest `{font_char}' not found"));
    }

    if durlog < 0 {
        let fs = 2f64.powf(me.get_property_real(sym!("font-size"), 0.0)? / 6.0);
        let ss = staff_symbol_referencer::staff_space(me)?;
        out.translate_axis(ss - fs, Axis::Y)?;
    }

    Ok(out.to_value())
}

/// `Rest::translate`: `static void translate (Grob *me, int dy)`
///
/// Translates the rest vertically by `dy`, but only if it does not have
/// `staff-position` set.
pub fn translate(me: &'static Grob, dy: i32) -> R<()> {
    if !number::is_number(me.get_property(sym!("staff-position"))?) {
        me.translate_axis(f64::from(dy) * staff_symbol_referencer::staff_space(me)? / 2.0, Axis::Y);
        let Some(p) = me.get_y_parent() else {
            return null_dereference("Rest::translate", "a rest without Y parent");
        };
        p.flush_extent_cache(Axis::Y);
    }
    Ok(())
}

/// The grob argument of the callbacks that upstream does not check.
fn unchecked_grob_arg(subr: &str, smob: Value) -> R<&'static Grob> {
    assert_smob::<Grob>(subr, 1, smob, "Grob")
}

/// `Rest::print`, the Scheme callback `ly:rest::print`.
pub fn print(smob: Value) -> R {
    brew_internal_stencil(unchecked_grob_arg("print", smob)?, true)
}

/// `Rest::width`, the Scheme callback `ly:rest::width`.
///
/// The callback is needed: the real stencil has ledgers depending on the
/// Y position, which is known only after line breaking.
pub fn width(smob: Value) -> R {
    generic_extent_callback(unchecked_grob_arg("width", smob)?, Axis::X)
}

/// `Rest::height`, the Scheme callback `ly:rest::height`.
pub fn height(smob: Value) -> R {
    generic_extent_callback(unchecked_grob_arg("height", smob)?, Axis::Y)
}

/// `Rest::generic_extent_callback`: `static SCM generic_extent_callback (Grob *, Axis)`
pub fn generic_extent_callback(me: &'static Grob, a: Axis) -> R<Value> {
    // No ledgers for the width: ledgers depend on the Y position, which
    // depends on the rest collision, which depends on the stem size, which
    // depends on the beam slope of the opposite note column.  Consequence:
    // too small extents and potential collisions with ledgered rests.
    let m = brew_internal_stencil(me, a != Axis::X)?;
    let stencil = as_stencil(m).expect("the stencil of a rest");
    Ok(stencil.extent(a).to_value())
}

/// `Rest::pure_height`, the Scheme callback `ly:rest::pure-height`.
pub fn pure_height(smob: Value, _start: Value, _end: Value) -> R {
    let me = assert_smob::<Grob>("pure_height", 1, smob, "Grob")?;
    let m = brew_internal_stencil(me, false)?;
    let stencil = as_stencil(m).expect("the stencil of a rest");
    Ok(stencil.extent(Axis::Y).to_value())
}

pub(crate) fn init() {
    prim!("ly:rest::y-offset-callback", 1, 0, false, |a| y_offset_callback(a[0]));
    prim!("ly:rest::calc-cross-staff", 1, 0, false, |a| calc_cross_staff(a[0]));
    prim!("ly:rest::print", 1, 0, false, |a| print(a[0]));
    prim!("ly:rest::width", 1, 0, false, |a| width(a[0]));
    prim!("ly:rest::height", 1, 0, false, |a| height(a[0]));
    prim!("ly:rest::pure-height", 3, 0, false, |a| pure_height(a[0], a[1], a[2]));
}
