//! Arpeggio signs, chord brackets and chord slurs (lily/arpeggio.cc,
//! lily/include/arpeggio.hh).

use lilytub_scheme::{R, Value, error, prim, sym};

use crate::bezier::slur_shape;
use crate::grob::extract_grob_set;
use crate::layout::prelude::*;
use crate::layout::{font_interface, staff_symbol_referencer, stem};
use crate::misc::contract_sub_mul;

fn get_squiggle(me: &'static Grob) -> R<Stencil> {
    let fm = font_interface::get_default_font(me)?.expect("font");
    Ok(fm.find_by_name("scripts.arpeggio"))
}

/// The layout of a grob, which upstream dereferences without a check.
fn layout_of(me: &'static Grob, function: &str) -> R<&'static OutputDef> {
    match me.layout() {
        Some(layout) => Ok(layout),
        None => error::misc(function, "grob ~a has no layout (it was not typeset in a system)", &[Value::string(me.name())]),
    }
}

/// `Arpeggio::get_common_y`: `static Grob *get_common_y (Grob *)`
pub fn get_common_y(me: &'static Grob) -> R<Option<&'static Grob>> {
    let mut common = Some(me);

    let stems = extract_grob_set(Some(me), sym!("stems"))?;
    for stem in stems {
        // Upstream dereferences `common` unchecked.
        let Some(c) = common else {
            return error::misc(
                "Arpeggio::get_common_y",
                "the stems of arpeggio ~a have no common reference point",
                &[Value::string(me.name())],
            );
        };
        common = c.common_refpoint(staff_symbol_referencer::get_staff_symbol(stem)?, Axis::Y);
    }

    Ok(common)
}

/// `Arpeggio::calc_cross_staff`, the Scheme callback `ly:arpeggio::calc-cross-staff`.
pub fn calc_cross_staff(grob: Value) -> R {
    let me = assert_smob::<Grob>("calc_cross_staff", 1, grob, "Grob")?;

    let stems = extract_grob_set(Some(me), sym!("stems"))?;
    let mut vag = None;

    for (i, stem) in stems.into_iter().enumerate() {
        if i == 0 {
            vag = Grob::get_vertical_axis_group(Some(stem));
        } else if vag != Grob::get_vertical_axis_group(Some(stem)) {
            return Ok(Value::TRUE);
        }
    }

    Ok(Value::FALSE)
}

/// `Arpeggio::calc_positions`, the Scheme callback `ly:arpeggio::calc-positions`.
pub fn calc_positions(grob: Value) -> R {
    let me = assert_smob::<Grob>("calc_positions", 1, grob, "Grob")?;
    let common = get_common_y(me)?;

    // Using stems is not very convenient: this goes wrong in the
    // vicinity of a collision.
    let mut heads = Interval::EMPTY;
    let my_y = me.relative_coordinate(common, Axis::Y)?;

    let stems = extract_grob_set(Some(me), sym!("stems"))?;
    for stem in stems {
        let ss = staff_symbol_referencer::get_staff_symbol(stem)?;
        let mut iv = stem::head_positions(stem)?;
        iv *= staff_symbol_referencer::staff_space(me)? / 2.0;
        let staff_y = match ss {
            Some(ss) => ss.relative_coordinate(common, Axis::Y)?,
            None => 0.0,
        };
        heads.unite(iv + staff_y + -my_y);
    }

    heads *= 1.0 / staff_symbol_referencer::staff_space(me)?;

    Ok(heads.to_value())
}

/// `Arpeggio::print`, the Scheme callback `ly:arpeggio::print`.
pub fn print(smob: Value) -> R {
    let me = assert_smob::<Grob>("print", 1, smob, "Grob")?;
    let ss = staff_symbol_referencer::staff_space(me)?;
    let mut heads = me.get_property_interval(sym!("positions"), Interval::EMPTY)? * ss;

    if heads.is_empty() {
        if me.get_property_bool(sym!("transparent"))? {
            // This is part of a cross-staff or cross-voice span arpeggio,
            // which depends on its children to prevent collisions: make
            // `heads` large enough for a single trill element.
            heads.unite(get_squiggle(me)?.extent(Axis::Y));
        } else {
            me.warning("no heads for arpeggio found?");
            me.suicide();
            return Ok(Value::NIL);
        }
    }

    // Adjust the lower position to include the note head in the interval.
    *heads.at_mut(DOWN) -= 0.5;

    // At least two wiggles (or a wiggle plus an arrow head).
    if heads.length() < 1.5 * ss {
        heads.widen(0.5 * ss);
    }

    let ad = me.get_property(sym!("arpeggio-direction"))?;
    let mut dir = CENTER;
    if Direction::is_scm(ad) {
        dir = Direction::from_value(ad);
    }

    let mut mol = Stencil::default();
    let squiggle = get_squiggle(me)?;

    // Compensates for the rounding error that may occur when a chord
    // reaches the centre line and would add an extra squiggle.  The
    // value is appreciably larger than the rounding error, but small
    // enough not to interfere with smaller staff sizes.
    let epsilon = 1e-3;

    let mut arrow = Stencil::default();
    if dir != CENTER {
        let fm = font_interface::get_default_font(me)?.expect("font");
        arrow = fm.find_by_name(&format!("scripts.arpeggio.arrow.{}", dir.0));
        *heads.at_mut(dir) = contract_sub_mul(heads.at(dir), dir.sign(), arrow.extent(Axis::Y).length());
    }

    while mol.extent(Axis::Y).length() + epsilon < heads.length() {
        mol.add_at_edge(Axis::Y, UP, &squiggle, 0.0)?;
    }

    mol.translate_axis(heads.at(LEFT), Axis::Y)?;
    if dir != CENTER {
        mol.add_at_edge(Axis::Y, dir, &arrow, 0.0)?;
    }

    Ok(mol.to_value())
}

/// `Arpeggio::width`, the Scheme callback `ly:arpeggio::width`.
///
/// A callback of its own, because `print` triggers a vertical alignment
/// if the arpeggio is cross-staff.
pub fn width(smob: Value) -> R {
    let me = assert_smob::<Grob>("width", 1, smob, "Grob")?;
    Ok(get_squiggle(me)?.extent(Axis::X).to_value())
}

/// `Arpeggio::pure_height`, the Scheme callback `ly:arpeggio::pure-height`.
pub fn pure_height(smob: Value, _start: Value, _end: Value) -> R {
    let me = assert_smob::<Grob>("pure_height", 1, smob, "Grob")?;
    if me.get_property_bool(sym!("cross-staff"))? {
        return Ok(Interval::EMPTY.to_value());
    }

    Grob::stencil_height(smob)
}

/// `Chord_bracket::print`: `static Stencil print (Grob *, Interval y_extent)`
///
/// A bracket with the given Y extent.
pub fn print_(me: &'static Grob, y_extent: Interval) -> R<Stencil> {
    let thickness =
        layout_of(me, "Chord_bracket::print")?.get_dimension(sym!("line-thickness"))? * me.get_property_real(sym!("thickness"), 1.0)?;
    let side = me.get_property_direction(sym!("direction"), LEFT)?;
    let width = me.get_property_real(sym!("protrusion"), 0.4)?;
    Ok(crate::stencil::bracket(Axis::Y, y_extent, thickness, width * -side.sign(), thickness))
}

/// `Chord_bracket::print`, the Scheme callback `ly:chord-bracket::print`:
/// a vertical bracket to the left of a chord.
pub fn print_callback(smob: Value) -> R {
    let me = assert_smob::<Grob>("print", 1, smob, "Grob")?;
    let mut y_extent = me.get_property_interval(sym!("positions"), Interval::EMPTY)?;
    y_extent.widen(0.75);
    y_extent *= staff_symbol_referencer::staff_space(me)?;
    Ok(print_(me, y_extent)?.to_value())
}

/// `Chord_bracket::width`, the Scheme callback `ly:chord-bracket::width`.
pub fn width_callback(smob: Value) -> R {
    let me = assert_smob::<Grob>("width", 1, smob, "Grob")?;
    // A dummy Y extent avoids triggering vertical alignment before line
    // breaking.
    let y_extent = Interval::new(0.0, 1.0);
    let x_extent = print_(me, y_extent)?.extent(Axis::X);
    Ok(x_extent.to_value())
}

/// `Chord_slur::print`: `static Stencil print (Grob *, Interval positions)`
pub fn print__(me: &'static Grob, positions: Interval) -> R<Stencil> {
    let dash_definition = me.get_property(sym!("dash-definition"))?;
    let ss = staff_symbol_referencer::staff_space(me)?;
    let mut heads = positions * staff_symbol_referencer::staff_space(me)?;

    let layout = layout_of(me, "Chord_slur::print")?;
    let lt = layout.get_dimension(sym!("line-thickness"))? * me.get_property_real(sym!("line-thickness"), 1.0)?;
    let th = layout.get_dimension(sym!("line-thickness"))? * me.get_property_real(sym!("thickness"), 1.0)?;
    let side = me.get_property_direction(sym!("direction"), LEFT)?;

    // Adjust the lower position to include the note head in the interval.
    *heads.at_mut(DOWN) -= 0.5;

    // Avoid chord slurs that are too short for small intervals.
    if heads.length() < 1.5 * ss {
        heads.widen(0.5 * ss);
    } else if heads.length() < 2.0 * ss {
        heads.widen(0.25 * ss);
    }

    let sp = 0.5 * ss;
    let dy = heads.length() - sp;

    let height_limit = 1.5;
    let ratio = 0.33;
    let mut curve = slur_shape(dy, height_limit, ratio * -side.sign());
    curve.rotate(90.0);

    let mut mol = crate::stencil::slur(curve, th, lt, dash_definition)?;
    mol.translate_axis(heads.at(LEFT) + 1.5 * sp / 2.0, Axis::Y)?;
    Ok(mol)
}

/// `Chord_slur::print`, the Scheme callback `ly:chord-slur::print`.
pub fn print_callback_(smob: Value) -> R {
    let me = assert_smob::<Grob>("print", 1, smob, "Grob")?;
    let positions = me.get_property_interval(sym!("positions"), Interval::EMPTY)?;
    Ok(print__(me, positions)?.to_value())
}

/// `Chord_slur::width`, the Scheme callback `ly:chord-slur::width`.
pub fn width_callback_(smob: Value) -> R {
    let me = assert_smob::<Grob>("width", 1, smob, "Grob")?;

    // A surrogate slur appears instead of this one, but does not control
    // horizontal spacing itself.
    let surrogate = Grob::unsmob(me.get_object(sym!("vertically-spanning-surrogate"))?);

    // Without a cross-staff situation the width comes from the stencil.
    // Making a cross-staff stencil here would trigger vertical alignment
    // before line breaking.
    if surrogate.is_none() && !me.get_property_bool(sym!("cross-staff"))? {
        return Grob::stencil_width(smob);
    }

    // A surrogate slur that is not cross-staff (it may be just
    // cross-voice) has no trouble calculating its actual width.
    if let Some(surrogate) = surrogate
        && !surrogate.get_property_bool(sym!("cross-staff"))?
    {
        return Grob::stencil_width(surrogate.self_scm());
    }

    // A cross-staff situation.  A dummy height avoids triggering vertical
    // alignment before line breaking; it is large to aim for the worst
    // case, as the stencil code limits the curvature of the slur.
    let positions = Interval::new(0.0, 100.0);
    let x_extent = print__(me, positions)?.extent(Axis::X);
    Ok(x_extent.to_value())
}

pub(crate) fn init() {
    prim!("ly:arpeggio::print", 1, 0, false, |a| print(a[0]));
    prim!("ly:arpeggio::calc-positions", 1, 0, false, |a| calc_positions(a[0]));
    prim!("ly:arpeggio::calc-cross-staff", 1, 0, false, |a| calc_cross_staff(a[0]));
    prim!("ly:arpeggio::width", 1, 0, false, |a| width(a[0]));
    prim!("ly:arpeggio::pure-height", 3, 0, false, |a| pure_height(a[0], a[1], a[2]));
    prim!("ly:chord-bracket::print", 1, 0, false, |a| print_callback(a[0]));
    prim!("ly:chord-bracket::width", 1, 0, false, |a| width_callback(a[0]));
    prim!("ly:chord-slur::print", 1, 0, false, |a| print_callback_(a[0]));
    prim!("ly:chord-slur::width", 1, 0, false, |a| width_callback_(a[0]));
}
