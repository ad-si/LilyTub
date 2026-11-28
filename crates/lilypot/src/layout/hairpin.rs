//! Hairpin crescendi and decrescendi (lily/hairpin.cc, lily/include/hairpin.hh).

use lilypot_scheme::{R, Value, error, prim, sym};

use crate::grob::{extract_grob_set, has_interface};
use crate::layout::directional_element_interface::get_grob_direction;
use crate::layout::line_interface::std_max;
use crate::layout::prelude::*;
use crate::layout::{axis_group_interface, line_interface, note_column, staff_symbol_referencer};
use crate::misc::{contract, contract_sub_mul};

/// `SMALLER` and `BIGGER`: the values of `grow-direction`.
const SMALLER: Direction = DOWN;
const BIGGER: Direction = UP;

/// The error for a situation in which upstream dereferences a null pointer.
fn null_dereference<T>(function: &str, what: &str) -> R<T> {
    error::misc(function, "~a: GNU LilyPond dereferences a null pointer for ~a", &[Value::str(function), Value::str(what)])
}

/// `sign (x)` of flower/include/real.hh: unlike `geometry::sign`, a NaN
/// has the sign of its sign bit.
fn sign(x: f64) -> i32 {
    if x != 0.0 { if x.is_sign_negative() { -1 } else { 1 } } else { 0 }
}

/// `Hairpin::span_bar_correction`: `static Real span_bar_correction (Spanner *me)`
///
/// Declared in the header, but upstream has no definition.
pub fn span_bar_correction(me: Spanner) -> R<f64> {
    let _ = me;
    unported("Hairpin::span_bar_correction")
}

/// `Hairpin::pure_height`, the Scheme callback `ly:hairpin::pure-height`.
pub fn pure_height(smob: Value, _start: Value, _end: Value) -> R {
    let me = assert_smob::<Grob>("pure_height", 1, smob, "Grob")?;
    let mut height = me.get_property_real(sym!("height"), 0.0)? * staff_symbol_referencer::staff_space(me)?;

    let thickness = me.get_property_real(sym!("thickness"), 1.0)? * staff_symbol_referencer::line_thickness(me)?;

    height += thickness / 2.0;
    Ok(Interval::new(-height, height).to_value())
}

/// `Hairpin::broken_bound_padding`, the Scheme callback `ly:hairpin::broken-bound-padding`.
pub fn broken_bound_padding(smob: Value) -> R {
    const FUNCTION: &str = "Hairpin::broken_bound_padding";
    // Upstream does not check the argument.
    let Some(me) = Spanner::unsmob(smob) else { return null_dereference(FUNCTION, "an argument that is not a spanner") };
    let me_grob = me.grob();
    let Some(r_bound) = me.get_bound(RIGHT)? else { return null_dereference(FUNCTION, "the right bound") };
    if r_bound.break_status_dir() != LEFT {
        me.warning("Asking for broken bound padding at a non-broken bound.");
        return Ok(Value::real(0.0));
    }

    let sys = me_grob.get_system()?;
    let Some(y_parent) = me.get_y_parent() else { return null_dereference(FUNCTION, "the Y parent") };
    let dir = get_grob_direction(y_parent)?;
    if dir == CENTER {
        return Ok(Value::real(0.0));
    }

    let my_vertical_axis_group = Grob::get_vertical_axis_group(Some(me_grob));
    let mut vertical_axis_groups: Drul<Option<&'static Grob>> = Drul::new(None, None);
    for d in [DOWN, UP] {
        vertical_axis_groups[d] = if d == dir {
            let Some(sys) = sys else { return null_dereference(FUNCTION, "the system") };
            // Deviation: the vertical axis group is not optional for
            // `System::get_neighboring_staff` here.
            let Some(group) = my_vertical_axis_group else { return null_dereference(FUNCTION, "the vertical axis group") };
            sys.get_neighboring_staff(d, group, me_grob.spanned_column_rank_interval()?)?
        } else {
            my_vertical_axis_group
        };
    }

    if vertical_axis_groups[dir].is_none() {
        return Ok(Value::real(0.0));
    }

    let mut span_bars: Drul<Option<&'static Grob>> = Drul::new(None, None);
    for d in [DOWN, UP] {
        let elts = extract_grob_set(vertical_axis_groups[d], sym!("elements"))?;
        for elt in elts.iter().rev() {
            if !elt.internal_has_interface(sym!("bar-line-interface")) {
                continue;
            }
            let Some(item) = elt.as_item() else { return null_dereference(FUNCTION, "a bar line that is not an item") };
            if item.break_status_dir() == LEFT {
                let hsb = elt.get_object(sym!("has-span-bar"))?;
                let Some(hsb) = hsb.as_pair() else { break };

                span_bars[d] = Grob::unsmob(if d == UP { hsb.car() } else { hsb.cdr() });
                break;
            }
        }

        if span_bars[d].is_none() {
            return Ok(Value::real(0.0));
        }
    }

    if span_bars[DOWN] != span_bars[UP] {
        return Ok(Value::real(0.0));
    }

    Ok(Value::real(me.get_property_real(sym!("bound-padding"), 0.5)? / 2.0))
}

/// `Hairpin::print`, the Scheme callback `ly:hairpin::print`.
pub fn print(smob: Value) -> R {
    const FUNCTION: &str = "Hairpin::print";
    // Upstream does not check the argument.
    let Some(me) = Spanner::unsmob(smob) else { return null_dereference(FUNCTION, "an argument that is not a spanner") };
    let me_grob = me.grob();

    let s = me.get_property(sym!("grow-direction"))?;
    if !Direction::is_scm(s) {
        me.suicide();
        return Ok(Value::NIL);
    }

    let grow_dir = Direction::from_value(s);
    let padding = me.get_property_real(sym!("bound-padding"), 0.5)?;

    let (Some(left_bound), Some(right_bound)) = (me.get_bound(LEFT)?, me.get_bound(RIGHT)?) else {
        return null_dereference(FUNCTION, "a bound");
    };
    let bounds = Drul::new(left_bound, right_bound);
    let mut broken = Drul::new(false, false);
    for d in [LEFT, RIGHT] {
        broken[d] = bounds[d].break_status_dir() != CENTER;
    }

    if broken[RIGHT] {
        // Hairpin parts commit suicide in after-line-breaking if they
        // need not be drawn.
        match me.broken_neighbor(RIGHT) {
            Some(next) => {
                next.get_property(sym!("after-line-breaking"))?;
                broken[RIGHT] = next.is_live();
            }
            None => broken[RIGHT] = false,
        }
    }

    let common = bounds[LEFT].common_refpoint(Some(bounds[RIGHT].grob()), Axis::X);
    let mut x_points = Drul::new(0.0, 0.0);

    // The height and the thickness of the hairpin are used when making a
    // circled tip.  Anything but #f counts as a circled tip.
    let circled_tip = !me.get_property(sym!("circled-tip"))?.is_false();
    let height = me.get_property_real(sym!("height"), 0.2)? * staff_symbol_referencer::staff_space(me_grob)?;
    // 0.525 is still just a guess; `circle-radius` of scm/output-lib.scm
    // uses the same method.
    let rad = height * 0.525;
    let mut thick = 1.0;
    if circled_tip {
        thick = me.get_property_real(sym!("thickness"), 1.0)? * staff_symbol_referencer::line_thickness(me_grob)?;
    }
    let mut shorten = Drul::<f64>::from_value(me.get_property(sym!("shorten-pair"))?, Drul::new(0.0, 0.0));

    let mut endpoint_alignments = Drul::<f64>::from_value(me.get_property(sym!("endpoint-alignments"))?, Drul::new(-1.0, 1.0));

    for d in [LEFT, RIGHT] {
        let sanitized_alignment = sign(endpoint_alignments[d]);
        if endpoint_alignments[d] != f64::from(sanitized_alignment) {
            me.warning(&format!(
                "hairpin: '{:.6}' is not a valid direction for property 'endpoint-alignments', setting to '{}'",
                endpoint_alignments[d], sanitized_alignment
            ));
            endpoint_alignments[d] = f64::from(sanitized_alignment);
        }
    }

    for d in [LEFT, RIGHT] {
        let b = bounds[d];
        // Deviation: the reference point of
        // `Axis_group_interface::generic_bound_extent` is not optional here.
        let Some(common_grob) = common else { return null_dereference(FUNCTION, "the common X reference point of the bounds") };
        let e = axis_group_interface::generic_bound_extent(b.grob(), Some(common_grob), Axis::X)?;

        x_points[d] = b.relative_coordinate(common, Axis::X)?;
        if broken[d] {
            if d == LEFT {
                x_points[d] = e.at(-d) + padding;
            } else {
                let mut broken_bound_padding = me.get_property_real(sym!("broken-bound-padding"), 0.0)?;
                let chp = extract_grob_set(Some(me_grob), sym!("concurrent-hairpins"))?;
                for elt in chp {
                    let Some(span_elt) = elt.as_spanner() else {
                        return null_dereference(FUNCTION, "a concurrent hairpin that is not a spanner");
                    };
                    let Some(right) = span_elt.get_bound(RIGHT)? else {
                        return null_dereference(FUNCTION, "the right bound of a concurrent hairpin");
                    };
                    if right.break_status_dir() == LEFT {
                        broken_bound_padding =
                            std_max(broken_bound_padding, span_elt.get_property_real(sym!("broken-bound-padding"), 0.0)?);
                    }
                }
                x_points[d] = contract_sub_mul(x_points[d], d.sign(), broken_bound_padding);
            }
        } else if has_interface(Some(b.grob()), sym!("text-interface")) {
            if !e.is_empty() {
                x_points[d] = contract_sub_mul(e.at(-d), d.sign(), padding);
            }
        } else {
            let mut neighbor_found = false;
            let mut adjacent: Option<Spanner> = None;
            let neighbors = extract_grob_set(Some(me_grob), sym!("adjacent-spanners"))?;
            for neighbor in neighbors {
                // FIXME (upstream): this goes wrong with polyphonic notes
                // in other voices; it should look at the note columns of
                // the current staff or voice.
                adjacent = neighbor.as_spanner();
                if let Some(adj) = adjacent {
                    let Some(adj_bound) = adj.get_bound(-d)? else {
                        return null_dereference(FUNCTION, "a bound of an adjacent spanner");
                    };
                    if adj_bound.get_column() == b.get_column() {
                        neighbor_found = true;
                        break;
                    }
                }
            }

            if neighbor_found {
                if has_interface(adjacent.map(Spanner::grob), sym!("hairpin-interface")) {
                    if circled_tip && grow_dir != d {
                        // Back-to-back hairpins with a circle in the middle.
                        x_points[d] = contract(d.sign(), rad - thick / 2.0, e.center());
                        shorten[d] = 0.0;
                    } else {
                        // Hung on a paper column, the hairpin is not
                        // adjacent to a text dynamic and may move closer,
                        // with a little less padding.
                        x_points[d] = e.center() - d.sign() * padding / 3.0;
                    }
                } else if d == RIGHT {
                    // The neighbour is a dynamic text spanner.  A hairpin
                    // that ends on the text is padded as for text dynamics.
                    // d is RIGHT: folded to `e[LEFT] - padding` in the binary, not fused.
                    x_points[d] = e.at(-d) - d.sign() * padding;
                }
            } else {
                // End at the left edge of a rest.
                if d == RIGHT && has_interface(Some(b.grob()), sym!("note-column-interface")) && note_column::has_rests(b.grob())? {
                    x_points[d] = e.at(-d);
                } else {
                    // The endpoint alignment relative to the note column.
                    if endpoint_alignments[d] == 0.0 {
                        x_points[d] = e.center();
                    } else if endpoint_alignments[d] != d.sign() {
                        x_points[d] = e.at(-d);
                    } else {
                        x_points[d] = e.at(d);
                    }
                }

                if Item::is_non_musical(b.grob())? {
                    x_points[d] = contract_sub_mul(x_points[d], d.sign(), padding);
                }
            }
        }

        x_points[d] = contract_sub_mul(x_points[d], shorten[d], d.sign());
    }

    let mut width = x_points[RIGHT] - x_points[LEFT];

    if width < 0.0 {
        me.warning(if grow_dir == SMALLER { "decrescendo too small" } else { "crescendo too small" });
        width = 0.0;
    }

    // Like upstream's `Drul_array`, this asserts that the direction is
    // not `CENTER`.
    let continued = broken[-grow_dir];
    let continuing = broken[grow_dir];

    let (starth, endh) = if grow_dir == SMALLER {
        (if continuing { 2.0 * height / 3.0 } else { height }, if continued { height / 3.0 } else { 0.0 })
    } else {
        (if continued { height / 3.0 } else { 0.0 }, if continuing { 2.0 * height / 3.0 } else { height })
    };

    let mut x = 0.0;

    // Compensates for the size of the circle.
    let tip_dir = -grow_dir;
    if circled_tip && !broken[tip_dir] {
        if grow_dir == BIGGER {
            x = rad * 2.0;
        } else if grow_dir == SMALLER {
            width = contract_sub_mul(width, rad, 2.0);
        }
    }
    let mut mol = line_interface::line(me_grob, Offset::new(x, starth), Offset::new(width, endh))?;
    mol.add_stencil(&line_interface::line(me_grob, Offset::new(x, -starth), Offset::new(width, -endh))?);

    // Al niente and dal niente notation: a circle at the tip of the
    // (de)crescendo.
    if circled_tip {
        let extent = Box::new(Interval::new(-rad, rad), Interval::new(-rad, rad));

        let circle = Stencil::new(extent, Value::list(&[sym!("circle"), Value::real(rad), Value::real(thick), Value::FALSE]));

        // A broken hairpin does not get another circle.
        if !broken[tip_dir] {
            mol.add_at_edge(Axis::X, tip_dir, &circle, 0.0)?;
        }
    }

    mol.translate_axis(x_points[LEFT] - bounds[LEFT].relative_coordinate(common, Axis::X)?, Axis::X)?;
    Ok(mol.to_value())
}

pub(crate) fn init() {
    prim!("ly:hairpin::print", 1, 0, false, |a| print(a[0]));
    prim!("ly:hairpin::broken-bound-padding", 1, 0, false, |a| broken_bound_padding(a[0]));
    prim!("ly:hairpin::pure-height", 3, 0, false, |a| pure_height(a[0], a[1], a[2]));
}
