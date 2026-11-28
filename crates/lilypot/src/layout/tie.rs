//! Ties (lily/tie.cc, lily/include/tie.hh).

use lilypot_scheme::{R, Value, prim, sym};

use crate::grob::{extract_grob_set, has_interface};
use crate::layout::directional_element_interface::{get_grob_direction, set_grob_direction};
use crate::layout::prelude::*;
use crate::layout::slur::grob_interpret_markup;
use crate::layout::slur_scoring::null_dereference;
use crate::layout::tie_configuration::TieConfiguration;
use crate::layout::tie_details::TieDetails;
use crate::layout::tie_formatting_problem::TieFormattingProblem;
use crate::layout::{rhythmic_head, staff_symbol_referencer, stem};

/// `Tie::set_head`: `static void set_head (Spanner *, Direction, Grob *head)`
pub fn set_head(me: Spanner, d: Direction, h: &'static Grob) -> R<()> {
    me.set_bound(d, h)
}

/// `Tie::head`: `static Item *head (Spanner *, Direction)`
pub fn head(me: Spanner, d: Direction) -> R<Option<Item>> {
    let it = me.get_bound(d)?;
    Ok(if has_interface(it.map(Item::grob), sym!("note-head-interface")) { it } else { None })
}

/// `Tie::get_column_rank`: `static vsize get_column_rank (Spanner *, Direction)`
pub fn get_column_rank(me: Spanner, d: Direction) -> R<usize> {
    match me.get_bound(d)?.and_then(Item::get_column) {
        Some(column) => Ok(column.get_rank()),
        None => null_dereference("Tie::get_column_rank", "a bound of a tie that is in a column"),
    }
}

/// `Tie::get_position`: `static int get_position (Spanner *)`
pub fn get_position(me: Spanner) -> R<i32> {
    for d in [LEFT, RIGHT] {
        if let Some(h) = head(me, d)? {
            return Ok(staff_symbol_referencer::get_position(h.grob())?.round_ties_even() as i32);
        }
    }

    // TODO (upstream): this is theoretically possible for ties across more
    // than 2 systems.. We should look at the first broken copy.
    warn::programming_error("Tie without heads.  Suicide", "");
    me.suicide();
    Ok(0)
}

/// `Tie::less`: orders ties by their staff position.
pub fn less(a: Spanner, b: Spanner) -> R<bool> {
    Ok(get_position(a)? < get_position(b)?)
}

/// `Tie::get_default_dir`: `static Direction get_default_dir (Spanner *)`
///
/// Default:  Put the tie oppositie of the stem [Wanske p231]
///
/// In case of chords: Tie_column takes over
///
/// The direction of the Tie is more complicated (See [Ross] p136 and
/// further).
///
/// (what about linebreaks? )
pub fn get_default_dir(me: Spanner) -> R<Direction> {
    let mut stems: Drul<Option<Item>> = Drul::new(None, None);
    for d in [LEFT, RIGHT] {
        let mut one_head = head(me, d)?;
        if one_head.is_none() {
            let Some(neighbor) = me.broken_neighbor(d) else {
                return null_dereference("Tie::head", "the broken neighbor of a tie without note head");
            };
            one_head = head(neighbor, d)?;
        }

        let stem = match one_head {
            Some(one_head) => rhythmic_head::get_stem(one_head.grob())?,
            None => None,
        };
        stems[d] = match stem {
            Some(stem) if !stem::is_invisible(stem.grob())? => Some(stem),
            _ => None,
        };
    }

    match (stems[LEFT], stems[RIGHT]) {
        (Some(left), Some(right)) => {
            if get_grob_direction(left.grob())? == UP && get_grob_direction(right.grob())? == UP {
                return Ok(DOWN);
            }

            // And why not return UP if both stems are DOWN?

            // And when stems conflict, why fall directly through to using
            // neutral-direction without considering get_position (me)?
        }
        (Some(left), None) => return Ok(-get_grob_direction(left.grob())?),
        (None, Some(right)) => return Ok(-get_grob_direction(right.grob())?),
        (None, None) => {
            let p = get_position(me)?;
            if p != 0 {
                return Ok(Direction(p.signum()));
            }
        }
    }

    Ok(Direction::from_value(me.get_property(sym!("neutral-direction"))?))
}

/// Whether the grob is a tie column or a semi-tie column with ties.
fn is_column_with_ties(yparent: Option<&'static Grob>) -> R<bool> {
    let Some(yparent) = yparent else { return Ok(false) };
    Ok((yparent.internal_has_interface(sym!("tie-column-interface")) || yparent.internal_has_interface(sym!("semi-tie-column-interface")))
        && GrobArray::unsmob(yparent.get_object(sym!("ties"))?).is_some())
}

/// `Tie::get_control_points`: `static SCM get_control_points (Grob *, Grob *, Tie_configuration const &, Tie_details const &)`
pub fn get_control_points(me: &'static Grob, common: Option<&'static Grob>, conf: &TieConfiguration, details: &TieDetails) -> R<Value> {
    let mut b = conf.get_transformed_bezier(details);
    b.translate(Offset::new(-me.relative_coordinate(common, Axis::X)?, 0.0));

    let mut controls = Value::NIL;
    for i in (0..4).rev() {
        if !b.control[i].is_sane() {
            warn::programming_error("Insane offset", "");
        }
        controls = Value::cons(b.control[i].to_value(), controls);
    }
    Ok(controls)
}

/// `Tie::get_default_control_points`: `static SCM get_default_control_points (Spanner *)`
pub fn get_default_control_points(me: Spanner) -> R<Value> {
    // Upstream computes a common reference point here that it does not use.
    let mut common = Some(me.grob());
    for d in [LEFT, RIGHT] {
        let Some(bound) = me.get_bound(d)? else {
            return null_dereference("Tie::get_default_control_points", "a bound of a tie");
        };
        common = bound.common_refpoint(common, Axis::X);
    }

    let mut problem = TieFormattingProblem::new();
    problem.from_tie(me)?;

    if !me.is_live() {
        return Ok(Value::NIL);
    }

    let conf = problem.generate_optimal_configuration()?;

    get_control_points(me.grob(), problem.common_x_refpoint(), &conf[0], &problem.details)
}

/// `Tie::print`, the Scheme callback `ly:tie::print`.
///
/// TODO (upstream): merge with Slur::print.
pub fn print(smob: Value) -> R {
    let me = assert_smob::<Grob>("print", 1, smob, "Grob")?;

    let mut cp = me.get_property(sym!("control-points"))?;

    let staff_thick = staff_symbol_referencer::line_thickness(me)?;
    let base_thick = staff_thick * me.get_property_real(sym!("thickness"), 1.0)?;
    let line_thick = staff_thick * me.get_property_real(sym!("line-thickness"), 1.0)?;

    let mut b = Bezier::default();
    for control in &mut b.control {
        match cp.as_pair() {
            Some(pair) => {
                *control = Offset::from_value(pair.car());
                cp = pair.cdr();
            }
            None => *control = Offset::new(0.0, 0.0),
        }
    }

    let dash_definition = me.get_property(sym!("dash-definition"))?;
    let mut a = crate::stencil::slur(b, get_grob_direction(me)?.sign() * base_thick, line_thick, dash_definition)?;

    let annotation = me.get_property(sym!("annotation"))?;
    if annotation.is_string() {
        let mut tm = grob_interpret_markup(me, annotation)?;
        tm.translate(Offset::new(b.control[3][Axis::X] + 0.5, b.control[0][Axis::Y] * 2.0))?;
        tm = tm.in_color(Value::list(&[Value::real(1.0), Value::real(0.0), Value::real(0.0), Value::real(1.0)]))?;

        // It would be nice if we could put this in a different layer,
        // but alas, this must be done with a Tie override.
        a.add_stencil(&tm);
    }

    Ok(a.to_value())
}

/// `Tie::calc_direction`, the Scheme callback `ly:tie::calc-direction`.
pub fn calc_direction(smob: Value) -> R {
    // In this method, Tie and Semi_tie require the same logic with different
    // types.
    let me = assert_smob::<Grob>("calc_direction", 1, smob, "Grob")?;
    let yparent = me.get_y_parent();
    if is_column_with_ties(yparent)? {
        let yparent = yparent.expect("a column with ties");
        // trigger positioning.
        yparent.get_property(sym!("positioning-done"))?;

        return Ok(me.get_property_data(sym!("direction")));
    }

    warn::programming_error("no Tie_column or Semi_tie_column.  Killing grob.", "");
    me.suicide();
    Ok(CENTER.to_value())
}

/// `Tie::calc_control_points`, the Scheme callback `ly:tie::calc-control-points`.
pub fn calc_control_points(smob: Value) -> R {
    let Some(me) = Spanner::unsmob(smob) else { return type_error("calc_control_points", 1, smob, "Spanner") };

    let yparent = me.get_y_parent();
    if is_column_with_ties(yparent)? {
        let yparent = yparent.expect("a column with ties");
        let ties = extract_grob_set(Some(yparent), sym!("ties"))?;
        if me.original().is_some() && ties.len() == 1 && Direction::from_value(me.get_property_data(sym!("direction"))) == CENTER {
            assert!(ties[0] == me.grob(), "Tie::calc_control_points: the only tie of the column of a tie is another tie");
            set_grob_direction(me.grob(), get_default_dir(me)?)?;
        }
        // trigger positioning.
        yparent.get_property(sym!("positioning-done"))?;
    }

    let mut cp = me.get_property_data(sym!("control-points"));
    if !cp.is_pair() {
        cp = get_default_control_points(me)?;
    }

    Ok(cp)
}

pub(crate) fn init() {
    prim!("ly:tie::print", 1, 0, false, |a| print(a[0]));
    prim!("ly:tie::calc-direction", 1, 0, false, |a| calc_direction(a[0]));
    prim!("ly:tie::calc-control-points", 1, 0, false, |a| calc_control_points(a[0]));
}
