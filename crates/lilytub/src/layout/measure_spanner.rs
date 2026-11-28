//! Brackets aligned to one or several measures (lily/measure-spanner.cc,
//! lily/include/measure-spanner.hh).

use lilytub_scheme::{R, Value, error, prim, sym};

use crate::font::text_interface;
use crate::layout::bracket::make_axis_constrained_bracket;
use crate::layout::directional_element_interface::get_grob_direction;
use crate::layout::prelude::*;

fn null_dereference<T>(what: &str) -> R<T> {
    error::misc("Measure_spanner::print", "GNU LilyPond dereferences a null pointer for ~a", &[Value::str(what)])
}

/// `Measure_spanner::calc_connect_to_neighbors`, declared in the header as
/// Scheme callback but defined nowhere upstream.
pub fn calc_connect_to_neighbors(arg1: Value) -> R {
    let _ = arg1;
    unported("Measure_spanner::calc_connect_to_neighbors")
}

/// `Measure_spanner::print`, the Scheme callback `ly:measure-spanner::print`.
pub fn print(smob: Value) -> R {
    // Upstream does not check the argument.
    let Some(me) = Spanner::unsmob(smob) else {
        return null_dereference("an argument that is not a spanner");
    };
    let mut mol = Stencil::default();
    let mut brack = Stencil::default();

    let txt = me.get_property(sym!("text"))?;
    let visible = me.get_property(sym!("bracket-visibility"))?;

    let [Some(left), Some(right)] = me.get_bounds()? else {
        return null_dereference("a missing bound");
    };
    let bounds = Drul::new(left, right);

    let common_x = left.common_refpoint(Some(right.grob()), Axis::X);

    let mut x_points = Drul::new(0.0, 0.0);
    let sp = me.get_property(sym!("spacing-pair"))?;

    for d in [LEFT, RIGHT] {
        let align_syms = match sp.as_pair() {
            Some(p) => {
                if d == LEFT {
                    p.car()
                } else {
                    p.cdr()
                }
            }
            None => sym!("staff-bar"),
        };
        x_points[d] = PaperColumn::break_align_width(bounds[d].grob(), align_syms)?.at(-d);
    }

    let mut bracket_text = Stencil::default();
    let mut gap_iv = Interval::EMPTY;

    if text_interface::is_markup(txt)? {
        bracket_text = text_interface::grob_interpret_markup(me.grob(), txt)?;
        bracket_text.align_to(Axis::X, CENTER.sign())?;
        let stil_y_ext = bracket_text.extent(Axis::Y);
        bracket_text.translate_axis((x_points[RIGHT] - x_points[LEFT]) / 2.0, Axis::X)?;
        bracket_text.translate_axis(-stil_y_ext.at(UP) / 2.0, Axis::Y)?;
        let gap = bracket_text.extent(Axis::X).length();
        gap_iv = Interval::new(-0.5, 0.5) * gap;
        gap_iv.widen(0.6);
    }

    if visible.is_true() {
        brack =
            make_axis_constrained_bracket(me.grob(), x_points[RIGHT] - x_points[LEFT], Axis::X, get_grob_direction(me.grob())?, gap_iv)?;
    }

    if !bracket_text.is_empty() {
        brack.add_stencil(&bracket_text);
    }

    mol.add_stencil(&brack);
    let me_coord = me.relative_coordinate(common_x, Axis::X)?;
    mol.translate_axis(x_points[LEFT] - me_coord, Axis::X)?;
    Ok(mol.to_value())
}

pub(crate) fn init() {
    prim!("ly:measure-spanner::print", 1, 0, false, |a| print(a[0]));
}
