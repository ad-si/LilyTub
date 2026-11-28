//! Clusters and cluster beacons (lily/cluster.cc, lily/include/cluster.hh).

use lilypot_scheme::{R, Value, error, prim, sym};

use crate::grob::{common_refpoint_of_array, extract_grob_set};
use crate::layout::prelude::*;
use crate::layout::staff_symbol_referencer;
use crate::stencil::{round_filled_box, round_polygon};

/// `brew_cluster_piece`: the shape of a cluster through the given points.
fn brew_cluster_piece(me: &'static Grob, bottom_points: &[Offset], top_points: &[Offset]) -> R<Stencil> {
    let blotdiameter = staff_symbol_referencer::staff_space(me)? / 2.0;

    let padding = me.get_property_real(sym!("padding"), 0.0)?;

    let vpadding = Offset::new(0.0, padding);
    let hpadding = Offset::new(0.5 * blotdiameter, 0.0);
    let hvpadding = 0.5 * hpadding + vpadding;

    let shape_scm = me.get_property(sym!("style"))?;
    let Some(shape) = shape_scm.symbol_name() else {
        warn::programming_error("ClusterSpanner.style should be defined as a symbol.", "");
        me.suicide();
        return Ok(Stencil::default());
    };

    let mut out = Stencil::default();
    let size = bottom_points.len();
    if size == 0 {
        warn::programming_error("no points provided", "");
    } else if shape == "leftsided-stairs" {
        for i in 0..size - 1 {
            let mut b = Box::default();
            b.add_point(bottom_points[i] - hvpadding);
            b.add_point(Offset::new(top_points[i + 1].x, top_points[i].y) + hvpadding);
            out.add_stencil(&round_filled_box(b, blotdiameter));
        }
    } else if shape == "rightsided-stairs" {
        for i in 0..size - 1 {
            let mut b = Box::default();
            b.add_point(Offset::new(bottom_points[i].x, bottom_points[i + 1].y) - hvpadding);
            b.add_point(top_points[i + 1] + hvpadding);
            out.add_stencil(&round_filled_box(b, blotdiameter));
        }
    } else if shape == "centered-stairs" {
        let mut left_xmid = bottom_points[0].x;
        for i in 0..size - 1 {
            let right_xmid = 0.5 * (bottom_points[i].x + bottom_points[i + 1].x);
            let mut b = Box::default();
            b.add_point(Offset::new(left_xmid, bottom_points[i].y) - hvpadding);
            b.add_point(Offset::new(right_xmid, top_points[i].y) + hvpadding);
            out.add_stencil(&round_filled_box(b, blotdiameter));
            left_xmid = right_xmid;
        }
        let right_xmid = bottom_points[size - 1].x;
        let mut b = Box::default();
        b.add_point(Offset::new(left_xmid, bottom_points[size - 1].y) - hvpadding);
        b.add_point(Offset::new(right_xmid, top_points[size - 1].y) + hvpadding);
        out.add_stencil(&round_filled_box(b, blotdiameter));
    } else if shape == "ramp" {
        let mut points = Vec::new();
        points.push(bottom_points[0] - vpadding + hpadding);
        for p in bottom_points.iter().take(size - 1).skip(1) {
            points.push(*p - vpadding);
        }
        points.push(bottom_points[size - 1] - vpadding - hpadding);
        points.push(top_points[size - 1] + vpadding - hpadding);
        if size >= 2 {
            for i in (1..=size - 2).rev() {
                points.push(top_points[i] + vpadding);
            }
        }
        points.push(top_points[0] + vpadding + hpadding);
        out.add_stencil(&round_polygon(&points, blotdiameter, -1.0, true)?);
    } else {
        me.warning(&format!("unknown cluster style `{shape}'"));
    }
    Ok(out)
}

/// `Cluster::calc_cross_staff`, the Scheme callback `ly:cluster::calc-cross-staff`.
pub fn calc_cross_staff(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_cross_staff", 1, smob, "Grob")?;

    let cols = extract_grob_set(Some(me), sym!("columns"))?;
    let commony = common_refpoint_of_array(&cols, Some(me), Axis::Y);

    Ok(Value::bool(commony != me.get_y_parent()))
}

/// `Cluster::print`, the Scheme callback `ly:cluster::print`.
pub fn print(smob: Value) -> R {
    let Some(me) = Spanner::unsmob(smob) else {
        return type_error("print", 1, smob, "Spanner");
    };
    let me_grob = me.grob();

    let left_bound = me.get_bound(LEFT)?;
    let right_bound = me.get_bound(RIGHT)?;

    // Upstream dereferences the left bound unchecked.
    let Some(left_bound) = left_bound else {
        return error::misc("Cluster::print", "cluster ~a has no left bound", &[Value::string(me_grob.name())]);
    };
    let commonx = left_bound.common_refpoint(right_bound.map(|b| b.grob()), Axis::X);

    let cols = extract_grob_set(Some(me_grob), sym!("columns"))?;
    if cols.is_empty() {
        me_grob.warning("junking empty cluster");
        me_grob.suicide();

        return Ok(Value::NIL);
    }

    let commonx = common_refpoint_of_array(&cols, commonx, Axis::X);
    let commony = common_refpoint_of_array(&cols, Some(me_grob), Axis::Y);
    let mut bottom_points = Vec::new();
    let mut top_points = Vec::new();

    let left_coord = left_bound.relative_coordinate(commonx, Axis::X)?;

    for col in &cols {
        let yext = col.extent(commony, Axis::Y)?;

        let x = col.relative_coordinate(commonx, Axis::X)? - left_coord;
        bottom_points.push(Offset::new(x, yext.at(DOWN)));
        top_points.push(Offset::new(x, yext.at(UP)));
    }

    // Across a line break the cluster anticipates the next pitches.
    if let Some(next) = me.broken_neighbor(RIGHT) {
        let next_cols = extract_grob_set(Some(next.grob()), sym!("columns"))?;
        if !next_cols.is_empty() {
            let next_commony = common_refpoint_of_array(&next_cols, Some(next.grob()), Axis::Y);
            let col = next_cols[0];

            let v = col.extent(next_commony, Axis::Y)?;
            // Upstream dereferences the right bound unchecked.
            let Some(right_bound) = right_bound else {
                return error::misc("Cluster::print", "cluster ~a has no right bound", &[Value::string(me_grob.name())]);
            };
            let x = right_bound.relative_coordinate(commonx, Axis::X)? - left_coord;

            bottom_points.push(Offset::new(x, v.at(DOWN)));
            top_points.push(Offset::new(x, v.at(UP)));
        }
    }

    let mut out = brew_cluster_piece(me_grob, &bottom_points, &top_points)?;
    out.translate_axis(-me_grob.relative_coordinate(commony, Axis::Y)?, Axis::Y)?;
    Ok(out.to_value())
}

/// `Cluster_beacon::height`, the Scheme callback `ly:cluster-beacon::height`
/// (the class is defined in lily/cluster.cc only).
pub fn beacon_height(g: Value) -> R {
    let me = assert_smob::<Grob>("height", 1, g, "Grob")?;
    let v = me.get_property_interval(sym!("positions"), Interval::new(0.0, 0.0))?;
    Ok((v * (staff_symbol_referencer::staff_space(me)? * 0.5)).to_value())
}

pub(crate) fn init() {
    prim!("ly:cluster::print", 1, 0, false, |a| print(a[0]));
    prim!("ly:cluster::calc-cross-staff", 1, 0, false, |a| calc_cross_staff(a[0]));
    prim!("ly:cluster-beacon::height", 1, 0, false, |a| beacon_height(a[0]));
}
