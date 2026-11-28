//! A single accidental (lily/accidental.cc, lily/include/accidental-interface.hh).

use lilytub_scheme::{R, Value, prim, sym};

use crate::layout::axis_group_interface::null_dereference;
use crate::layout::font_interface;
use crate::layout::prelude::*;
use crate::stencil::as_stencil;

/// Seam to `skylines_from_stencil` of lily/stencil-integral.cc, which has
/// no skeleton: the skylines along axis `a` of the stencil `sten`, rotated
/// as the grob property `rotation` (`rot`) says.
fn skylines_from_stencil(sten: Value, rot: Value, a: Axis) -> R<SkylinePair> {
    crate::stencil_integral::skylines_from_stencil(sten, rot, a)
}

/// `Font_interface::get_default_font (me)`, which upstream takes for granted.
fn default_font(me: &'static Grob, function: &str) -> R<&'static FontMetric> {
    match font_interface::get_default_font(me)? {
        Some(font) => Ok(font),
        None => null_dereference(function, "the default font of an accidental"),
    }
}

/// `parenthesize`
fn parenthesize(me: &'static Grob, mut m: Stencil) -> R<Stencil> {
    let font = default_font(me, "parenthesize")?;
    let open = font.find_by_name("accidentals.leftparen");
    let close = font.find_by_name("accidentals.rightparen");

    m.add_at_edge(Axis::X, LEFT, &open, 0.0)?;
    m.add_at_edge(Axis::X, RIGHT, &close, 0.0)?;

    Ok(m)
}

/// `Accidental_interface::horizontal_skylines`, the Scheme callback `ly:accidental-interface::horizontal-skylines`.
pub fn horizontal_skylines(smob: Value) -> R {
    let me = assert_smob::<Grob>("horizontal_skylines", 1, smob, "Grob")?;
    if !me.is_live() {
        return Ok(SkylinePair::new().to_value());
    }

    let Some(my_stencil) = as_stencil(me.get_property(sym!("stencil"))?) else {
        return Ok(SkylinePair::new().to_value());
    };

    let mut sky = skylines_from_stencil(my_stencil.to_value(), me.get_property(sym!("rotation"))?, Axis::Y)?;

    let parenthesized = me.get_property(sym!("parenthesized"))?;

    let glyph_name = me.get_property_string(sym!("glyph-name"), "")?;

    if (glyph_name == "accidentals.flat" || glyph_name == "accidentals.flatflat") && !to_bool(parenthesized) {
        // A bit more padding for the right of the stem: the stem is
        // raised horizontally to a bit less than the average horizontal
        // "height" of the entire glyph.  This brings flats closer to
        // double flats, which looks better (MS opinion), and should work
        // for all fonts where the flat is not completely bizarre.
        let left = my_stencil.extent(Axis::X).at(LEFT);
        let right = my_stencil.extent(Axis::X).at(RIGHT) * 0.375;
        let boxes = [Box::new(Interval::new(left, right), my_stencil.extent(Axis::Y))];
        let merge_with_me = Skyline::from_boxes(&boxes, Axis::Y, RIGHT);
        sky[RIGHT].merge(&merge_with_me);
    }
    Ok(sky.to_value())
}

/// `Accidental_interface::height`, the Scheme callback `ly:accidental-interface::height`.
pub fn height(smob: Value) -> R {
    let me = assert_smob::<Grob>("height", 1, smob, "Grob")?;
    let tie = Grob::unsmob(me.get_object(sym!("tie"))?);

    if tie.is_some() && !me.get_property_bool(sym!("forced"))? && me.get_property_bool(sym!("hide-tied-accidental-after-break"))? {
        return Ok(Interval::EMPTY.to_value());
    }

    Grob::stencil_height(smob)
}

/// `Accidental_interface::remove_tied`, the Scheme callback `ly:accidental-interface::remove-tied`.
pub fn remove_tied(smob: Value) -> R {
    let me = assert_smob::<Grob>("remove_tied", 1, smob, "Grob")?;
    let tie = Grob::unsmob(me.get_object(sym!("tie"))?);

    if let Some(tie) = tie
        && !me.get_property_bool(sym!("forced"))?
        && (me.get_property_bool(sym!("hide-tied-accidental-after-break"))? || tie.original().is_none())
    {
        me.suicide();
    }

    Ok(Value::UNSPECIFIED)
}

/// `Accidental_interface::print`, the Scheme callback `ly:accidental-interface::print`.
pub fn print(smob: Value) -> R {
    let me = assert_smob::<Grob>("print", 1, smob, "Grob")?;
    let fm = default_font(me, "Accidental_interface::print")?;
    let glyph_name = me.get_property_string(sym!("glyph-name"), "")?;
    let mut st = fm.find_by_name(&glyph_name);
    if st.is_empty() {
        me.warning(&format!("cannot find glyph {glyph_name}"));
    }

    if me.get_property_bool(sym!("restore-first"))? {
        // This isn't correct for ancient accidentals, but they don't use
        // double flats/sharps anyway.
        let acc = fm.find_by_name("accidentals.natural");

        if acc.is_empty() {
            me.warning("natural alteration glyph not found");
        } else {
            st.add_at_edge(Axis::X, LEFT, &acc, 0.1)?;
        }
    }

    if me.get_property_bool(sym!("parenthesized"))? {
        st = parenthesize(me, st)?;
    }

    Ok(st.to_value())
}

pub(crate) fn init() {
    prim!("ly:accidental-interface::print", 1, 0, false, |a| print(a[0]));
    prim!("ly:accidental-interface::horizontal-skylines", 1, 0, false, |a| horizontal_skylines(a[0]));
    prim!("ly:accidental-interface::height", 1, 0, false, |a| height(a[0]));
    prim!("ly:accidental-interface::remove-tied", 1, 0, false, |a| remove_tied(a[0]));
}
