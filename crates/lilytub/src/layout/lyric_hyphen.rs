//! Hyphens between the syllables of lyrics (lily/lyric-hyphen.cc,
//! lily/include/lyric-hyphen.hh).

use lilytub_scheme::{R, Value, error, number, prim, sym};

use crate::grob::{get_root_system, missing};
use crate::layout::axis_group_interface;
use crate::layout::line_interface::std_max;
use crate::layout::prelude::*;
use crate::misc::{contract, contract_sub_mul};
use crate::stencil::round_filled_box;

fn null_dereference<T>(function: &str, what: &str) -> R<T> {
    error::misc(function, "GNU LilyPond dereferences a null pointer for ~a", &[Value::str(what)])
}

/// `scm_to_double`, as `from_scm<Real>` without fallback applies it.
fn scm_to_double(v: Value) -> R<f64> {
    match number::to_f64(v) {
        Some(f) => Ok(f),
        None => error::wrong_type("", 1, v),
    }
}

/// `Rod::bounds_protrusion` (lily/rod.cc) for a rod between two items:
/// how far the bounds protrude into the rod.
pub fn bounds_protrusion(left: Option<Item>, right: Option<Item>) -> R<f64> {
    let mut w = 0.0;
    for (d, item) in [(LEFT, left), (RIGHT, right)] {
        if let Some(item) = item {
            w = contract(-d.sign(), item.extent(Some(item.grob()), Axis::X)?.at(-d), w);
        }
    }
    Ok(w)
}

/// `Lyric_hyphen::set_spacing_rods`, the Scheme callback `ly:lyric-hyphen::set-spacing-rods`.
pub fn set_spacing_rods(smob: Value) -> R {
    let Some(me) = Spanner::unsmob(smob) else {
        return type_error("set_spacing_rods", 1, smob, "Spanner");
    };

    let root = get_root_system(me.grob());
    let [Some(left), Some(right)] = me.get_bounds()? else {
        return Ok(Value::UNSPECIFIED);
    };

    let Some(root) = root else {
        return null_dereference("Lyric_hyphen::set_spacing_rods", "a spanner whose Y ancestors do not end in a system");
    };
    let (Some(left_col), Some(right_col)) = (left.get_column(), right.get_column()) else {
        return null_dereference("System::broken_col_range", "a bound of a spanner that is in no column");
    };
    let cols = root.broken_col_range(left_col.item(), right_col.item())?;

    let mut distance = me.get_property_real(sym!("minimum-distance"), 0.0)?;
    distance += bounds_protrusion(Some(left), Some(right))?;
    missing::rod_add_to_cols(Some(left), Some(right), &mut distance)?;

    if let Some(last) = cols.last()
        && me.get_property_data(sym!("after-line-breaking")) == Value::TRUE
    {
        let after_break_left = last.find_prebroken_piece(RIGHT);
        let mut distance = me.get_property_real(sym!("length"), 0.5)?;
        distance = contract(me.get_property_real(sym!("padding"), 0.1)?, 2.0, distance);
        distance += bounds_protrusion(after_break_left, Some(right))?;
        missing::rod_add_to_cols(after_break_left, Some(right), &mut distance)?;
    }

    Ok(Value::UNSPECIFIED)
}

/// `Lyric_hyphen::print`, the Scheme callback `ly:lyric-hyphen::print`.
pub fn print(smob: Value) -> R {
    const FUNCTION: &str = "Lyric_hyphen::print";
    // Upstream does not check the argument.
    let Some(me) = Spanner::unsmob(smob) else {
        return null_dereference(FUNCTION, "an argument that is not a spanner");
    };
    let [Some(left), Some(right)] = me.get_bounds()? else {
        return null_dereference(FUNCTION, "a missing bound");
    };
    let bounds = Drul::new(left, right);

    if left.break_status_dir() != CENTER {
        let Some(right_col) = right.get_column() else {
            return null_dereference(FUNCTION, "a right bound that is in no column");
        };
        if PaperColumn::when_mom(left.grob())? == PaperColumn::when_mom(right_col.grob())?
            && !me.get_property_bool(sym!("after-line-breaking"))?
        {
            return Ok(Value::NIL);
        }
    }

    let common = left.common_refpoint(Some(right.grob()), Axis::X);
    // Deviation: `Axis_group_interface::generic_bound_extent` takes a
    // reference point that is not optional here.
    let Some(common_grob) = common else {
        return error::misc(FUNCTION, "the bounds of hyphen ~a have no common reference point", &[Value::string(me.name())]);
    };

    let mut span_points = Interval::EMPTY;

    for d in [LEFT, RIGHT] {
        let iv = axis_group_interface::generic_bound_extent(bounds[d].grob(), Some(common_grob), Axis::X)?;

        *span_points.at_mut(d) = if iv.is_empty() { bounds[d].relative_coordinate(common, Axis::X)? } else { iv.at(-d) };
    }

    let Some(layout) = me.layout() else {
        return null_dereference(FUNCTION, "a grob without layout");
    };
    let lt = layout.get_dimension(sym!("line-thickness"))?;
    let th = me.get_property_real(sym!("thickness"), 1.0)? * lt;
    let font_size_step = me.get_property_real(sym!("font-size"), 0.0)?;
    let h = me.get_property_real(sym!("height"), 0.5)? * 2.0_f64.powf(font_size_step / 6.0);

    let mut dash_period = me.get_property_real(sym!("dash-period"), 1.0)?;
    let mut dash_length = me.get_property_real(sym!("length"), 0.5)?;
    let padding = me.get_property_real(sym!("padding"), 0.1)?;
    let whiteout = me.get_property_real(sym!("whiteout"), -1.0)?;
    let mut whiteout_color_rgba = [1.0, 1.0, 1.0, 1.0];
    let mut whiteout_color_string = String::new();
    let whiteout_color = me.get_property(sym!("whiteout-color"))?;
    if let Some(s) = whiteout_color.as_string() {
        whiteout_color_string = s;
    } else if whiteout_color.is_pair() {
        whiteout_color_rgba[0] = scm_to_double(whiteout_color.car()?)?;
        whiteout_color_rgba[1] = scm_to_double(whiteout_color.cdr()?.car()?)?;
        whiteout_color_rgba[2] = scm_to_double(whiteout_color.cdr()?.cdr()?.car()?)?;
        let rest = whiteout_color.cdr()?.cdr()?.cdr()?;
        whiteout_color_rgba[3] = if rest.is_pair() { scm_to_double(rest.car()?)? } else { 1.0 };
    }

    if dash_period < dash_length {
        dash_period = 1.5 * dash_length;
    }

    let l = span_points.length();

    let mut n = (l / dash_period - 0.5).ceil() as i32;
    if n <= 0 {
        n = 1;
    }

    if l < contract(2.0, padding, dash_length) && right.break_status_dir() == CENTER {
        let minimum_length = me.get_property_real(sym!("minimum-length"), 0.3)?;
        dash_length = std_max(contract_sub_mul(l, 2.0, padding), minimum_length);
    }

    let mut space_left = contract_sub_mul(l - dash_length, f64::from(n - 1), dash_period);

    // If there is not enough space, the hyphen disappears, but not at the
    // end of the line.
    if space_left < 0.0 && right.break_status_dir() == CENTER {
        return Ok(Value::NIL);
    }

    space_left = std_max(space_left, 0.0);

    let b = Box::new(Interval::new(0.0, dash_length), Interval::new(h, h + th));
    let dash_mol = round_filled_box(b, 0.8 * lt);

    let mut total = Stencil::default();
    for i in 0..n {
        let mut m = dash_mol;
        m.translate_axis(contract(f64::from(i), dash_period, span_points.at(LEFT)) + space_left / 2.0, Axis::X)?;
        total.add_stencil(&m);
        if whiteout > 0.0 {
            let c = Box::new(
                Interval::new(0.0, contract(2.0 * whiteout, lt, dash_length)),
                Interval::new(contract_sub_mul(h, whiteout, lt), contract(whiteout, lt, h + th)),
            );
            let mut w = round_filled_box(c, 0.8 * lt);
            if !whiteout_color_string.is_empty() {
                w = w.in_color(Value::str(&whiteout_color_string))?;
            } else {
                w = w.in_color(Value::list(&whiteout_color_rgba.map(Value::real)))?;
            }
            w.translate_axis(
                contract_sub_mul(contract(f64::from(i), dash_period, span_points.at(LEFT)) + space_left / 2.0, whiteout, lt),
                Axis::X,
            )?;
            total.add_stencil(&w);
        }
    }

    total.translate_axis(-me.relative_coordinate(common, Axis::X)?, Axis::X)?;
    Ok(total.to_value())
}

pub(crate) fn init() {
    prim!("ly:lyric-hyphen::set-spacing-rods", 1, 0, false, |a| set_spacing_rods(a[0]));
    prim!("ly:lyric-hyphen::print", 1, 0, false, |a| print(a[0]));
}
