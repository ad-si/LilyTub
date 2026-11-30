//! Port of lily/stem-tremolo.cc (lily/include/stem-tremolo.hh): a beam
//! slashing a stem to indicate a tremolo.

use lilytub_scheme::{R, Value, prim, sym};

use crate::geometry::is_number_pair;
use crate::grob::has_interface;
use crate::layout::directional_element_interface::get_grob_direction;
use crate::layout::prelude::*;
use crate::layout::staff_symbol_referencer::{INT_MAX, assert_dir, layout_of, null_dereference, scm_to_double, to_int_or};
use crate::layout::{beam, note_collision, staff_symbol_referencer, stem};
use crate::misc::{contract, contract_sub_mul};
use crate::stencil;

/// The `stem` object where upstream dereferences it unchecked.
fn stem_of(me: &'static Grob, function: &str) -> R<&'static Grob> {
    match Grob::unsmob(me.get_object(sym!("stem"))?) {
        Some(stem) => Ok(stem),
        None => null_dereference(function, "a stem tremolo without a stem"),
    }
}

/// `Interval - Real`: both ends are moved, the empty interval included.
fn shifted(iv: Interval, by: f64) -> Interval {
    Interval::new(iv.left + -by, iv.right + -by)
}

/// `Slice::length () + 1` of the beam multiplicity of `stem`.
fn beam_count_of(stem: &'static Grob) -> R<i32> {
    let multiplicity = stem::beam_multiplicity(stem)?;
    let length = if multiplicity.is_empty() { 0 } else { multiplicity.at(RIGHT) - multiplicity.at(LEFT) };
    Ok(length + 1)
}

/// `Stem_tremolo::calc_cross_staff`, the Scheme callback `ly:stem-tremolo::calc-cross-staff`.
pub fn calc_cross_staff(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_cross_staff", 1, smob, "Grob")?;
    let stem = stem_of(me, "Stem_tremolo::calc_cross_staff")?;
    stem.get_property(sym!("cross-staff"))
}

/// `Stem_tremolo::calc_slope`, the Scheme callback `ly:stem-tremolo::calc-slope`.
pub fn calc_slope(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_slope", 1, smob, "Grob")?;
    let stem = stem_of(me, "Stem_tremolo::calc_slope")?;
    let beam = stem::get_beam(stem)?;

    let style = me.get_property(sym!("style"))?;

    if let Some(beam) = beam
        && style != sym!("constant")
    {
        let mut dy = 0.0;
        let s = beam.get_property(sym!("quantized-positions"))?;
        if is_number_pair(s) {
            dy = -scm_to_double(s.car()?)? + scm_to_double(s.cdr()?)?;
        }

        let s2 = beam::last_normal_stem(beam.grob())?;
        let s1 = beam::first_normal_stem(beam.grob())?;
        let (Some(s1), Some(s2)) = (s1, s2) else {
            return null_dereference("Stem_tremolo::calc_slope", "a beam without normal stems");
        };

        let common = s1.common_refpoint(Some(s2), Axis::X);
        let dx = s2.relative_coordinate(common, Axis::X)? - s1.relative_coordinate(common, Axis::X)?;

        Ok(Value::real(if dx != 0.0 { dy / dx } else { 0.0 }))
    } else {
        // Down-stems with flags should have more sloped tremolos (this
        // helps to avoid flag/stem collisions without making the stem very
        // long).
        let steep = stem::duration_log(stem)? >= 3 && get_grob_direction(me)? == DOWN && beam.is_none();
        Ok(Value::real(if steep { 0.40 } else { 0.25 }))
    }
}

/// `Stem_tremolo::calc_width`, the Scheme callback `ly:stem-tremolo::calc-width`.
pub fn calc_width(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_width", 1, smob, "Grob")?;
    let stem = Grob::unsmob(me.get_object(sym!("stem"))?);
    let dir = get_grob_direction(me)?;
    let Some(stem) = stem else {
        return null_dereference("Stem_tremolo::calc_width", "a stem tremolo without a stem");
    };
    let beam = stem::get_beam(stem)?.is_some();
    let flag = stem::duration_log(stem)? >= 3 && !beam;

    // Beamed stems and up-stems with flags have shorter tremolos.
    Ok(Value::real(if (dir == UP && flag) || beam { 1.0 } else { 1.5 }))
}

/// `Stem_tremolo::calc_shape`, the Scheme callback `ly:stem-tremolo::calc-shape`.
pub fn calc_shape(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_shape", 1, smob, "Grob")?;
    let stem = Grob::unsmob(me.get_object(sym!("stem"))?);
    let dir = get_grob_direction(me)?;
    let Some(stem) = stem else {
        return null_dereference("Stem_tremolo::calc_shape", "a stem tremolo without a stem");
    };
    let beam = stem::get_beam(stem)?.is_some();
    let flag = stem::duration_log(stem)? >= 3 && !beam;
    let style = me.get_property(sym!("style"))?;

    Ok(if style != sym!("constant") && ((dir == UP && flag) || beam) { sym!("rectangle") } else { sym!("beam-like") })
}

/// `Stem_tremolo::get_beam_translation`: `static Real get_beam_translation (Grob *me)`
pub fn get_beam_translation(me: &'static Grob) -> R<f64> {
    let stem = stem_of(me, "Stem_tremolo::get_beam_translation")?;
    let beam = stem::get_beam(stem)?;

    match beam {
        Some(beam) if beam.is_live() => beam::get_beam_translation(beam.grob()),
        _ => Ok(staff_symbol_referencer::staff_space(me)? * me.get_property_real(sym!("length-fraction"), 1.0)? * 0.81),
    }
}

/// `Stem_tremolo::raw_stencil`: `static Stencil raw_stencil (Grob *, Real slope, Direction stemdir)`
pub fn raw_stencil(me: &'static Grob, slope: f64, dir: Direction) -> R<Stencil> {
    let ss = staff_symbol_referencer::staff_space(me)?;
    let mut thick = me.get_property_real(sym!("beam-thickness"), 1.0)?;
    let mut width = me.get_property_real(sym!("beam-width"), 1.0)?;
    let blot = layout_of(me)?.get_dimension(sym!("blot-diameter"))?;
    let mut shape = me.get_property(sym!("shape"))?;
    if !shape.is_symbol() {
        shape = sym!("beam-like");
    }

    width *= ss;
    thick *= ss;

    let mut a = if shape == sym!("rectangle") {
        stencil::rotated_box(slope, width, thick, blot)?
    } else {
        stencil::beam(slope, width, thick, blot)
    };
    a.align_to(Axis::X, 0.0)?;
    a.align_to(Axis::Y, 0.0)?;

    let tremolo_flags = to_int_or(me.get_property(sym!("flag-count"))?, 0);
    if tremolo_flags == 0 {
        warn::programming_error("no tremolo flags", "");

        me.suicide();
        return Ok(Stencil::default());
    }

    let beam_translation = get_beam_translation(me)?;

    let mut mol = Stencil::default();
    for i in 0..tremolo_flags {
        let mut b = a;
        b.translate_axis(-(beam_translation * f64::from(i) * dir.sign()), Axis::Y)?;
        mol.add_stencil(&b);
    }
    Ok(mol)
}

/// `Stem_tremolo::pure_height`, the Scheme callback `ly:stem-tremolo::pure-height`.
pub fn pure_height(smob: Value, _start: Value, _end: Value) -> R {
    // Upstream does not check the argument.
    let Some(me) = Item::unsmob(smob) else {
        return type_error("pure_height", 1, smob, "Item");
    };
    let me = me.grob();

    // The real slope cannot be used, since it looks at the beam.
    let s1 = untranslated_stencil(me, 0.35)?;
    let Some(stem) = Item::unsmob(me.get_object(sym!("stem"))?) else {
        return Ok(s1.extent(Axis::Y).to_value());
    };
    let stem = stem.grob();

    let dir = get_grob_direction(me)?;

    if stem::get_beam(stem)?.is_none() {
        return Ok(s1.extent(Axis::Y).to_value());
    }

    let mut ph = stem.pure_y_extent(Some(stem), 0, INT_MAX)?;
    // This should not really happen but does.
    if ph.is_empty() {
        return Ok(s1.extent(Axis::Y).to_value());
    }

    let si = stem::get_stem_info(stem)?;
    assert_dir(dir, "Stem_tremolo::pure_height")?;
    *ph.at_mut(-dir) = si.shortest_y;
    // This should not really happen either.
    if ph.is_empty() {
        return Ok(s1.extent(Axis::Y).to_value());
    }

    let beam_count = beam_count_of(stem)?;
    let beam_translation = get_beam_translation(me)?;

    ph = shifted(ph, dir.sign() * f64::from(beam_count.max(1)) * beam_translation);
    // Quirk kept from upstream: this nullifies the previous line.
    ph = shifted(ph, ph.center());

    Ok(ph.to_value())
}

/// `Stem_tremolo::width`, the Scheme callback `ly:stem-tremolo::width`.
pub fn width(smob: Value) -> R {
    let me = assert_smob::<Grob>("width", 1, smob, "Grob")?;

    // The real slope cannot be used, since it looks at the beam.
    let s1 = untranslated_stencil(me, 0.35)?;

    Ok(s1.extent(Axis::X).to_value())
}

/// `Stem_tremolo::vertical_length`: `static Real vertical_length (Grob *me)`
pub fn vertical_length(me: &'static Grob) -> R<f64> {
    Ok(untranslated_stencil(me, 0.35)?.extent(Axis::Y).length())
}

/// `Stem_tremolo::untranslated_stencil`: `static Stencil untranslated_stencil (Grob *, Real slope)`
pub fn untranslated_stencil(me: &'static Grob, slope: f64) -> R<Stencil> {
    let Some(stem) = Grob::unsmob(me.get_object(sym!("stem"))?) else {
        warn::programming_error("no stem for stem-tremolo", "");
        return Ok(Stencil::default());
    };

    let dir = get_grob_direction(me)?;

    let whole_note = stem::duration_log(stem)? <= 0;

    // For a whole note, the tremolo is positioned relative to the note
    // head, so the stencil is aligned on the flag closest to the head.
    let stencil_dir = if whole_note { -dir } else { dir };
    raw_stencil(me, slope, stencil_dir)
}

/// `Stem_tremolo::calc_y_offset`, the Scheme callback `ly:stem-tremolo::calc-y-offset`.
pub fn calc_y_offset(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_y_offset", 1, smob, "Grob")?;
    Ok(Value::real(y_offset(me, false)?))
}

/// `Stem_tremolo::pure_calc_y_offset`, the Scheme callback `ly:stem-tremolo::pure-calc-y-offset`.
pub fn pure_calc_y_offset(smob: Value, _start: Value, _end: Value) -> R {
    let me = assert_smob::<Grob>("pure_calc_y_offset", 1, smob, "Grob")?;
    Ok(Value::real(y_offset(me, true)?))
}

/// `Stem_tremolo::calc_direction`, the Scheme callback `ly:stem-tremolo::calc-direction`.
pub fn calc_direction(smob: Value) -> R {
    // Upstream does not check the argument.
    let Some(me) = Item::unsmob(smob) else {
        return type_error("calc_direction", 1, smob, "Item");
    };
    let me = me.grob();

    let Some(stem) = Item::unsmob(me.get_object(sym!("stem"))?) else {
        return Ok(CENTER.to_value());
    };
    let stem = stem.grob();

    let mut stemdir = get_grob_direction(stem)?;

    let nhp = stem::note_head_positions(stem, false)?;
    // The stem direction is decided anew if there may be collisions with
    // other note heads in the staff.
    let Some(stem_parent) = stem.get_x_parent() else {
        return null_dereference("Stem_tremolo::calc_direction", "a stem without X parent");
    };
    let maybe_nc = stem_parent.get_x_parent();
    let whole_note = stem::duration_log(stem)? <= 0;
    if let Some(nc) = maybe_nc
        && whole_note
        && has_interface(Some(nc), sym!("note-collision-interface"))
    {
        let mut avoid_me = Drul::new(false, false);
        let all_nhps = note_collision::note_head_positions(nc)?;
        let (Some(&all_first), Some(&all_last), Some(&first), Some(&last)) = (all_nhps.first(), all_nhps.last(), nhp.first(), nhp.last())
        else {
            return null_dereference("Stem_tremolo::calc_direction", "note head positions of a stem or note collision without heads");
        };
        if all_first < first {
            avoid_me[DOWN] = true;
        }
        if all_last > last {
            avoid_me[UP] = true;
        }
        assert_dir(stemdir, "Stem_tremolo::calc_direction")?;
        if avoid_me[stemdir] {
            stemdir = -stemdir;
            if avoid_me[stemdir] {
                me.warning("Whole-note tremolo may collide with simultaneous notes.");
                stemdir = -stemdir;
            }
        }
    }
    Ok(stemdir.to_value())
}

/// `Stem_tremolo::y_offset`: `static Real y_offset (Grob *, bool pure)`
pub fn y_offset(me: &'static Grob, pure: bool) -> R<f64> {
    let Some(stem) = Item::unsmob(me.get_object(sym!("stem"))?) else {
        return Ok(0.0);
    };
    let stem = stem.grob();

    let dir = get_grob_direction(me)?;

    let beam = stem::get_beam(stem)?;
    let beam_translation = get_beam_translation(me)?;

    let beam_count = if beam.is_some() { beam_count_of(stem)? } else { 0 };

    if pure && beam.is_some() {
        let mut ph = stem.pure_y_extent(Some(stem), 0, INT_MAX)?;
        let si = stem::get_stem_info(stem)?;
        assert_dir(dir, "Stem_tremolo::y_offset")?;
        *ph.at_mut(-dir) = si.shortest_y;

        let end = shifted(ph, dir.sign() * f64::from(beam_count.max(1)) * beam_translation).at(dir);
        return Ok(contract_sub_mul(end, dir.sign() * 0.5, me.pure_y_extent(Some(me), 0, INT_MAX)?.length()));
    }

    assert_dir(dir, "Stem_tremolo::y_offset")?;
    let stem_end = if pure { stem.pure_y_extent(Some(stem), 0, INT_MAX)?.at(dir) } else { stem.extent(Some(stem), Axis::Y)?.at(dir) };
    let mut end_y =
        contract_sub_mul(stem_end, dir.sign() * f64::from(beam_count.max(1)), beam_translation) - stem::beam_end_corrective(stem)?;

    if beam.is_none() && stem::duration_log(stem)? >= 3 {
        end_y = contract_sub_mul(end_y, dir.sign() * f64::from(stem::duration_log(stem)? - 2), beam_translation);
        if dir == UP {
            end_y = contract_sub_mul(end_y, dir.sign() * beam_translation, 0.5);
        }
    }

    let whole_note = stem::duration_log(stem)? <= 0;
    if whole_note || end_y.is_infinite() {
        // The tremolo should not be positioned relative to the end of the
        // stem, since the stem is invisible.
        let ss = staff_symbol_referencer::staff_space(me)?;
        let nhp = stem::note_head_positions(stem, false)?;
        match (nhp.first(), nhp.last()) {
            (Some(&lowest), Some(&highest)) => {
                let note_head = f64::from(if dir == UP { highest } else { lowest }) * ss / 2.0;
                end_y = contract(dir.sign(), 1.5, note_head);
            }
            _ => {
                me.warning("stem tremolo has no note heads");
                end_y = 0.0;
            }
        }
    }

    Ok(end_y)
}

/// `Stem_tremolo::print`, the Scheme callback `ly:stem-tremolo::print`.
pub fn print(grob: Value) -> R {
    let me = assert_smob::<Grob>("print", 1, grob, "Grob")?;

    let s = untranslated_stencil(me, me.get_property_real(sym!("slope"), 0.25)?)?;
    Ok(s.to_value())
}

pub(crate) fn init() {
    prim!("ly:stem-tremolo::calc-cross-staff", 1, 0, false, |a| calc_cross_staff(a[0]));
    prim!("ly:stem-tremolo::calc-slope", 1, 0, false, |a| calc_slope(a[0]));
    prim!("ly:stem-tremolo::calc-width", 1, 0, false, |a| calc_width(a[0]));
    prim!("ly:stem-tremolo::calc-y-offset", 1, 0, false, |a| calc_y_offset(a[0]));
    prim!("ly:stem-tremolo::pure-calc-y-offset", 3, 0, false, |a| pure_calc_y_offset(a[0], a[1], a[2]));
    prim!("ly:stem-tremolo::print", 1, 0, false, |a| print(a[0]));
    prim!("ly:stem-tremolo::width", 1, 0, false, |a| width(a[0]));
    prim!("ly:stem-tremolo::calc-shape", 1, 0, false, |a| calc_shape(a[0]));
    prim!("ly:stem-tremolo::calc-direction", 1, 0, false, |a| calc_direction(a[0]));
    prim!("ly:stem-tremolo::pure-height", 3, 0, false, |a| pure_height(a[0], a[1], a[2]));
}
