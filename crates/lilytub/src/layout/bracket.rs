//! Brackets with flared edges (lily/bracket.cc, lily/include/bracket.hh).

use lilytub_scheme::{R, Value, error, sym};

use crate::grob::common_refpoint_of_array;
use crate::layout::prelude::*;
use crate::layout::{axis_group_interface, line_interface};
use crate::misc::contract;

/// `Bracket::make_bracket`: `static Stencil make_bracket (Grob *me, Axis protrusion_axis, Offset dz, Drul_array<Real> height, Interval gap, Drul_array<Real> flare, Drul_array<Real> shorten)`
///
/// `me` supplies the line properties.  Fails for brackets shorter than
/// the flare, as upstream does.
pub fn make_bracket(
    me: &'static Grob,
    protrusion_axis: Axis,
    dz: Offset,
    height: Drul<f64>,
    gap: Interval,
    flare: Drul<f64>,
    shorten: Drul<f64>,
) -> R<Stencil> {
    let corners = Drul::new(Offset::new(0.0, 0.0), dz);

    let length = dz.length();
    let mut gap_corners = Drul::new(Offset::default(), Offset::default());

    let bracket_axis = protrusion_axis.other();

    let mut straight_corners = corners;

    for d in [LEFT, RIGHT] {
        straight_corners[d] += -d.sign() * shorten[d] / length * dz;
    }

    if !gap.is_empty() {
        for d in [LEFT, RIGHT] {
            gap_corners[d] = (dz * 0.5) + gap.at(d) / length * dz;
        }
    }

    let mut flare_corners = straight_corners;
    for d in [LEFT, RIGHT] {
        flare_corners[d][bracket_axis] = straight_corners[d][bracket_axis];
        flare_corners[d][protrusion_axis] += height[d];
        straight_corners[d][bracket_axis] = contract(-d.sign(), flare[d], straight_corners[d][bracket_axis]);
    }

    let mut m = Stencil::default();
    if !gap.is_empty() {
        for d in [LEFT, RIGHT] {
            m.add_stencil(&line_interface::line(me, straight_corners[d], gap_corners[d])?);
        }
    } else {
        m.add_stencil(&line_interface::line(me, straight_corners[LEFT], straight_corners[RIGHT])?);
    }

    // Quirk: this changes the style of the grob for good.
    if me.get_property(sym!("style"))? == sym!("dashed-line") && !me.get_property_bool(sym!("dashed-edge"))? {
        me.set_property(sym!("style"), sym!("line"))?;
    }
    for d in [LEFT, RIGHT] {
        m.add_stencil(&line_interface::line(me, straight_corners[d], flare_corners[d])?);
    }
    Ok(m)
}

/// `Bracket::make_axis_constrained_bracket`: `static Stencil make_axis_constrained_bracket (Grob *me, Real length, Axis a, Direction dir, Interval gap)`
///
/// A bracket along the X or the Y axis; an empty `gap` gives an unbroken
/// bracket.
pub fn make_axis_constrained_bracket(me: &'static Grob, length: f64, a: Axis, dir: Direction, gap: Interval) -> R<Stencil> {
    let mut edge_height = Drul::<f64>::from_value(me.get_property(sym!("edge-height"))?, Drul::new(1.0, 1.0));
    let mut flare = Drul::<f64>::from_value(me.get_property(sym!("bracket-flare"))?, Drul::new(0.0, 0.0));
    let mut shorten = Drul::<f64>::from_value(me.get_property(sym!("shorten-pair"))?, Drul::new(0.0, 0.0));
    let overshoot = Drul::<f64>::from_value(me.get_property(sym!("break-overshoot"))?, Drul::new(0.0, 0.0));

    // Make sure that it points in the correct direction.
    edge_height.scale(-dir.sign());

    let mut start = Offset::default();
    start[a] = length;

    let connect_to_other = Drul::<bool>::from_value(me.get_property(sym!("connect-to-neighbor"))?);

    for d in [LEFT, RIGHT] {
        if connect_to_other[d] {
            edge_height[d] = 0.0;
            flare[d] = 0.0;
            shorten[d] = -overshoot[d];
        }
    }

    make_bracket(me, a.other(), start, edge_height, gap, flare, shorten)
}

/// `Bracket::make_enclosing_bracket`: `static Stencil make_enclosing_bracket (Grob *me, Grob *refpoint, std::vector<Grob *> grobs, Axis a, Direction dir)`
///
/// An ungapped bracket along an axis that encloses a group of grobs, as
/// analysis brackets and figured bass brackets use.
pub fn make_enclosing_bracket(
    me: &'static Grob,
    refpoint: &'static Grob,
    grobs: Vec<&'static Grob>,
    a: Axis,
    dir: Direction,
) -> R<Stencil> {
    let common = common_refpoint_of_array(&grobs, Some(refpoint), a);
    // Deviation: `Axis_group_interface::relative_group_extent` takes a
    // reference point that is not optional here.
    let Some(common_grob) = common else {
        return error::misc(
            "Bracket::make_enclosing_bracket",
            "the grobs of bracket ~a have no common reference point",
            &[Value::string(me.name())],
        );
    };
    let ext = axis_group_interface::relative_group_extent(&grobs, Some(common_grob), a)?;

    if ext.is_empty() {
        me.programming_error("Can't enclose empty extents with bracket");
        Ok(Stencil::default())
    } else {
        let mut b = make_axis_constrained_bracket(me, ext.length(), a, dir, Interval::EMPTY)?;
        b.translate_axis(ext.at(LEFT) - refpoint.relative_coordinate(common, a)?, a)?;
        Ok(b)
    }
}

pub(crate) fn init() {}
