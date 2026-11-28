//! Ottava brackets (lily/ottava-bracket.cc): the class `Ottava_bracket`.

use lilypot_scheme::{R, Value, error, prim, sym};

use crate::font::text_interface;
use crate::grob::{common_refpoint_of_array, extract_grob_set, has_interface, robust_relative_extent};
use crate::layout::directional_element_interface::get_grob_direction;
use crate::layout::line_interface::std_min;
use crate::layout::prelude::*;
use crate::layout::{axis_group_interface, bracket, rhythmic_head};
use crate::misc::contract_sub_mul;

/// The error for a situation in which upstream dereferences a null pointer.
fn null_dereference<T>(function: &str, what: &str) -> R<T> {
    error::misc(function, "~a: GNU LilyPond dereferences a null pointer for ~a", &[Value::str(function), Value::str(what)])
}

/// `Ottava_bracket::print`, the Scheme callback `ly:ottava-bracket::print`.
pub fn print(smob: Value) -> R {
    const FUNCTION: &str = "Ottava_bracket::print";
    // Upstream does not check the argument.
    let Some(me) = Spanner::unsmob(smob) else { return null_dereference(FUNCTION, "an argument that is not a spanner") };
    let me_grob = me.grob();
    let mut span_points = Interval::EMPTY;

    let [left_bound, right_bound] = me.get_bounds()?;
    let Some(left_bound) = left_bound else { return null_dereference(FUNCTION, "the left bound") };
    let mut common = left_bound.common_refpoint(right_bound.map(Item::grob), Axis::X);
    let Some(right_bound) = right_bound else { return null_dereference(FUNCTION, "the right bound") };
    let bounds = Drul::new(left_bound, right_bound);

    let mut broken = Drul::new(false, false);
    for d in [LEFT, RIGHT] {
        let b = bounds[d];
        broken[d] = b.break_status_dir() != CENTER;

        if has_interface(Some(b.grob()), sym!("note-column-interface")) {
            let heads = extract_grob_set(Some(b.grob()), sym!("note-heads"))?;
            common = common_refpoint_of_array(&heads, common, Axis::X);
            for h in heads {
                if let Some(dots) = rhythmic_head::get_dots(h)? {
                    common = dots.common_refpoint(common, Axis::X);
                }
            }
        }
    }

    let markup = me.get_property(sym!("text"))?;
    let mut text = Stencil::default();
    if text_interface::is_markup(markup)? {
        text = text_interface::grob_interpret_markup(me_grob, markup)?;
    }

    let mut shorten = Drul::<f64>::from_value(me.get_property(sym!("shorten-pair"))?, Drul::new(0.0, 0.0));

    for d in [LEFT, RIGHT] {
        let b = bounds[d];

        let mut ext = Interval::EMPTY;
        if has_interface(Some(b.grob()), sym!("note-column-interface")) {
            let heads = extract_grob_set(Some(b.grob()), sym!("note-heads"))?;
            for h in heads {
                ext.unite(h.extent(common, Axis::X)?);
                let dots = rhythmic_head::get_dots(h)?;

                if let Some(dots) = dots
                    && d == RIGHT
                {
                    ext.unite(dots.extent(common, Axis::X)?);
                }
            }
        }

        if ext.is_empty() {
            ext = robust_relative_extent(b.grob(), common, Axis::X)?;
        }

        if broken[d] {
            // Deviation: the reference point of
            // `Axis_group_interface::generic_bound_extent` is not optional here.
            let Some(common_grob) = common else { return null_dereference(FUNCTION, "the common X reference point of the bounds") };
            *span_points.at_mut(d) = axis_group_interface::generic_bound_extent(b.grob(), Some(common_grob), Axis::X)?.at(RIGHT);
            shorten[d] = 0.0;
        } else {
            *span_points.at_mut(d) = ext.at(d);
        }

        *span_points.at_mut(d) = contract_sub_mul(span_points.at(d), d.sign(), shorten[d]);
    }

    // 0.3 is about the italic correction.
    let text_size = if text.extent(Axis::X).is_empty() { 0.0 } else { text.extent(Axis::X).at(RIGHT) + 0.3 };

    *span_points.at_mut(LEFT) =
        std_min(span_points.at(LEFT), span_points.at(RIGHT) - text_size - me.get_property_real(sym!("minimum-length"), -1.0)?);

    let mut bracket_span_points = span_points;
    *bracket_span_points.at_mut(LEFT) += text_size;

    let mut edge_height = Drul::<f64>::from_value(me.get_property(sym!("edge-height"))?, Drul::new(1.0, 1.0));

    let flare = Drul::<f64>::from_value(me.get_property(sym!("bracket-flare"))?, Drul::new(0.0, 0.0));

    for d in [LEFT, RIGHT] {
        edge_height[d] *= -get_grob_direction(me_grob)?.sign();
        if broken[d] {
            edge_height[d] = 0.0;
        }
    }

    let mut b = Stencil::default();

    if !bracket_span_points.is_empty() && bracket_span_points.length() > 0.001 {
        b = bracket::make_bracket(
            me_grob,
            Axis::Y,
            Offset::new(bracket_span_points.length(), 0.0),
            edge_height,
            Interval::EMPTY,
            flare,
            Drul::new(0.0, 0.0),
        )?;
    }

    // The vertical lines should not take space: in tight situations the
    // `8' can even be centred directly below the note.
    b = Stencil::new(Box::new(b.extent(Axis::X), Interval::new(0.1, 0.1)), b.expr());

    b.translate_axis(bracket_span_points.at(LEFT), Axis::X)?;
    text.translate_axis(span_points.at(LEFT), Axis::X)?;
    text.align_to(Axis::Y, 0.0)?;
    b.add_stencil(&text);

    b.translate_axis(-me.relative_coordinate(common, Axis::X)?, Axis::X)?;

    Ok(b.to_value())
}

pub(crate) fn init() {
    prim!("ly:ottava-bracket::print", 1, 0, false, |a| print(a[0]));
}
