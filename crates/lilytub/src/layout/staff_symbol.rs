//! Port of lily/staff-symbol.cc (lily/include/staff-symbol.hh): the spanner
//! that draws the lines of a staff and defines the staff space.

use lilytub_scheme::{R, Value, apply, eval, module, number, prim, sym};

use crate::layout::prelude::*;
use crate::layout::staff_symbol_referencer::{layout_of, null_dereference, reals_from_list, reals_to_list, scm_to_double, spanner_arg};
use crate::misc::contract;
use crate::stencil;

/// `Staff_symbol::print`, the Scheme callback `ly:staff-symbol::print`.
pub fn print(smob: Value) -> R {
    let me = spanner_arg("print", 1, smob)?;
    let [Some(left), Some(right)] = me.get_bounds()? else {
        return null_dereference("Staff_symbol::print", "a staff symbol without bounds");
    };
    let bounds = Drul::new(left, right);
    let common = left.common_refpoint(Some(right.grob()), Axis::X);

    let mut span_points = Interval::new(0.0, 0.0);

    // For ragged-right without ragged staves, the width is simply set to
    // the line width.
    let mut t = layout_of(me.grob())?.get_dimension(sym!("line-thickness"))?;
    t *= me.get_property_real(sym!("thickness"), 1.0)?;

    for d in [LEFT, RIGHT] {
        let width_scm = me.get_property(sym!("width"))?;
        if d == RIGHT && number::is_number(width_scm) {
            // Not multiplied by the staff space: that would make aligning
            // staff symbols of different sizes to one right margin hell.
            *span_points.at_mut(RIGHT) = scm_to_double(width_scm)?;
        } else {
            let x = bounds[d];

            if x.extent(Some(x.grob()), Axis::X)?.is_empty() || (x.break_status_dir() != CENTER && me.broken_neighbor(d).is_some()) {
                *span_points.at_mut(d) = x.relative_coordinate(common, Axis::X)?;
            } else {
                // What the default implementation of to-barline does for
                // spanners is not in usefully recognizable shape by now,
                // so it is reimplemented.
                let where_ = if d == RIGHT { me.get_property(sym!("break-align-symbols"))? } else { sym!("break-alignment") };
                *span_points.at_mut(d) = PaperColumn::break_align_width(x.grob(), where_)?.at(d);
            }
        }

        *span_points.at_mut(d) -= d.sign() * t / 2.0;
    }

    let mut m = Stencil::default();

    let line_positions = reals_from_list(me.get_property(sym!("line-positions"))?)?;

    let my_x = me.relative_coordinate(common, Axis::X)?;
    let line = stencil::horizontal_line(Interval::new(span_points.left - my_x, span_points.right - my_x), t);

    let space = staff_space(me.grob())?;
    for p in line_positions {
        let mut b = line;
        b.translate_axis(p * 0.5 * space, Axis::Y)?;
        m.add_stencil(&b);
    }
    Ok(m.to_value())
}

/// `Staff_symbol::calc_line_positions`, the Scheme callback `ly:staff-symbol::calc-line-positions`.
pub fn calc_line_positions(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_line_positions", 1, smob, "Grob")?;
    let line_count = me.get_property_int(sym!("line-count"), 0)?;
    let height = f64::from(line_count - 1);
    // A negative count is a vector of absurd size upstream; here it is none.
    let values: Vec<f64> = (0..line_count).map(|i| height - f64::from(i * 2)).collect();
    Ok(reals_to_list(&values))
}

/// `Staff_symbol::ledger_positions`: `static std::vector<Real> ledger_positions (Grob *me, int pos, Item *head = 0)`
pub fn ledger_positions(me: &'static Grob, pos: i32, head: Option<Item>) -> R<Vec<f64>> {
    // Ledger positions can be overridden in the note head grob...
    if let Some(head) = head {
        let posns = head.get_property(sym!("ledger-positions"))?;
        if posns.is_pair() {
            return reals_from_list(posns);
        }
    }

    // ...or with a custom ledger positions function.
    let lp_function = me.get_property(sym!("ledger-positions-function"))?;
    if lp_function.is_pair() {
        let func = eval::eval_in_module(lp_function, module::current_module())?;
        if func.is_procedure() {
            return reals_from_list(apply(func, &[me.self_scm(), Value::int(i64::from(pos))])?);
        }
    }

    let ledger_positions = me.get_property(sym!("ledger-positions"))?;

    // `ledger-extra` can be overridden in the note head grob as well.
    let mut ledger_extra_scm = Value::NIL;
    if let Some(head) = head {
        ledger_extra_scm = head.get_property(sym!("ledger-extra"))?;
    }
    if ledger_extra_scm.is_nil() {
        ledger_extra_scm = me.get_property(sym!("ledger-extra"))?;
    }
    let ledger_extra = to_real(ledger_extra_scm, 0.0);

    let line_positions = reals_from_list(me.get_property(sym!("line-positions"))?)?;
    let mut values: Vec<f64> = Vec::new();

    if line_positions.is_empty() {
        return Ok(values);
    }

    let pos_real = f64::from(pos);

    // Find the staff line nearest to the note position.
    let mut nearest_line = 0.0;
    let mut line_dist = f64::INFINITY;

    for &p in &line_positions {
        let mut dist = (p - pos_real).abs();
        // Prefer values nearer to the middle staff line.
        if (p >= 0.0 && pos > 0 && p < pos_real) || (p <= 0.0 && pos < 0 && p > pos_real) {
            // `std::nextafter (dist, 0)`; `dist` is positive here.
            dist = if dist > 0.0 { dist.next_down() } else { dist };
        }
        if dist < line_dist {
            nearest_line = p;
            line_dist = dist;
        }
    }

    // Nothing to do for notes on a staff line and normal ledger lines.
    if line_dist == 0.0 && !ledger_positions.is_pair() && ledger_extra == 0.0 {
        return Ok(values);
    }

    let extra_dir = if pos_real - nearest_line > 0.0 {
        UP
    } else if pos_real - nearest_line < 0.0 {
        DOWN
    } else if nearest_line > 0.0 {
        UP
    } else {
        DOWN
    };

    // An interval that spans the vertical range of ledger lines, normally
    // from the nearest staff line to the note head.
    let mut extra_pos = contract(ledger_extra, extra_dir.sign(), pos_real);
    if (extra_pos - nearest_line) * extra_dir.sign() < 0.0 {
        extra_pos = nearest_line;
    }

    let mut ledger_fill = Interval::EMPTY;
    ledger_fill.add_point(nearest_line);
    ledger_fill.add_point(extra_pos);

    if ledger_positions.is_pair() {
        // Custom ledger positions via StaffSymbol.ledger-positions.
        let mut min_pos = f64::INFINITY;
        let mut max_pos = f64::NEG_INFINITY;
        let mut values2: Vec<f64> = Vec::new();

        // Find the extent of the ledger pattern.
        let mut s = ledger_positions;
        while let Some(sp) = s.as_pair() {
            let s2 = sp.car();
            if s2.is_pair() {
                let mut ss = s2;
                while let Some(ssp) = ss.as_pair() {
                    let current_ledger = scm_to_double(ssp.car())?;
                    if current_ledger > max_pos {
                        max_pos = current_ledger;
                    }
                    if current_ledger < min_pos {
                        min_pos = current_ledger;
                    }
                    ss = ssp.cdr();
                }
            } else {
                let current_ledger = scm_to_double(s2)?;
                if current_ledger > max_pos {
                    max_pos = current_ledger;
                }
                if current_ledger < min_pos {
                    min_pos = current_ledger;
                }
            }
            s = sp.cdr();
        }

        let cycle = max_pos - min_pos;

        // Fill the interval `ledger_fill` with ledger lines, starting at
        // a multiple of the pattern cycle length that is at the edge of
        // or below the `ledger_fill` range.
        let n = (ledger_fill.at(DOWN) - min_pos) / cycle;
        let multiple = n.floor() as i32;
        let mut offset = f64::from(multiple) * cycle;

        let mut s = ledger_positions;
        if !s.is_pair() || cycle < 0.1 {
            return Ok(values);
        }
        loop {
            let mut s2 = s.car()?;
            if number::is_number(s2) {
                let current = scm_to_double(s2)? + offset;
                if ledger_fill.contains(current) {
                    values.push(current);
                }
            } else {
                // Grouped ledger lines: either all are added or none.
                values2.clear();
                loop {
                    let current = scm_to_double(s2.car()?)? + offset;
                    values2.push(current);
                    s2 = s2.cdr()?;
                    if !s2.is_pair() {
                        break;
                    }
                }
                if values2.iter().any(|v| ledger_fill.contains(*v)) {
                    values.extend_from_slice(&values2);
                }
            }
            s = s.cdr()?;
            if !s.is_pair() {
                s = ledger_positions;
                offset += cycle;
            }
            if offset + min_pos <= ledger_fill.at(UP) {
                continue;
            }
            break;
        }
    } else {
        // Normal ledger lines.
        let bottom = ledger_fill.at(DOWN).ceil() as i32;
        let top = ledger_fill.at(UP).floor() as i32;
        let nearest = if nearest_line < 0.0 { nearest_line.floor() } else { nearest_line.ceil() };
        let odd_start = (nearest as i32) & 1;
        let odd_shift = i32::from((bottom & 1) != odd_start);
        let num_ledgers = (top - bottom + 2 - odd_shift) / 2;
        let mut value = bottom + odd_shift;
        for _ in 0..num_ledgers {
            values.push(f64::from(value));
            value += 2;
        }
    }

    // Remove all ledger lines that would fall on staff lines.
    let final_values: Vec<f64> = values.into_iter().filter(|v| !line_positions.contains(v)).collect();
    Ok(final_values)
}

/// `Staff_symbol::staff_space`: `static Real staff_space (Grob *)`
pub fn staff_space(me: &'static Grob) -> R<f64> {
    let ss = layout_of(me)?.get_dimension(sym!("staff-space"))?;
    Ok(me.get_property_real(sym!("staff-space"), 1.0)? * ss)
}

/// `Staff_symbol::get_line_thickness`: `static Real get_line_thickness (Grob *)`
pub fn get_line_thickness(me: &'static Grob) -> R<f64> {
    let lt = layout_of(me)?.get_dimension(sym!("line-thickness"))?;
    Ok(me.get_property_real(sym!("thickness"), 1.0)? * lt)
}

/// `Staff_symbol::get_ledger_line_thickness`: `static Real get_ledger_line_thickness (Grob *)`
pub fn get_ledger_line_thickness(me: &'static Grob) -> R<f64> {
    let z = me.get_property_offset(sym!("ledger-line-thickness"), Offset::new(1.0, 0.1))?;
    // C++ leaves the order of the two calls open.
    let line_thickness = get_line_thickness(me)?;
    let space = staff_space(me)?;
    Ok(contract(z.x, line_thickness, z.y * space))
}

/// `Staff_symbol::height`, the Scheme callback `ly:staff-symbol::height`.
pub fn height(smob: Value) -> R {
    let me = assert_smob::<Grob>("height", 1, smob, "Grob")?;
    // In units of staff position.
    let mut y_ext = line_span(me)?;

    if !y_ext.is_empty() {
        // The line count is positive.  Convert staff positions to height...
        y_ext *= 0.5 * staff_space(me)?;

        // ...and account for the thickness of the top and bottom lines.
        let mut t = layout_of(me)?.get_dimension(sym!("line-thickness"))?;
        t *= me.get_property_real(sym!("thickness"), 1.0)?;
        y_ext.widen(t / 2.0);
    } else {
        y_ext = Interval::new(0.0, 0.0);
    }
    Ok(y_ext.to_value())
}

/// `Staff_symbol::on_line`: `static bool on_line (Grob *me, int pos, bool allow_ledger = true)`
pub fn on_line(me: &'static Grob, pos: i32, allow_ledger: bool) -> R<bool> {
    let pos_real = f64::from(pos);

    // Staff lines.
    let lines = reals_from_list(me.get_property(sym!("line-positions"))?)?;
    if lines.contains(&pos_real) {
        return Ok(true);
    }

    // Ledger lines.
    if allow_ledger {
        let ledgers = ledger_positions(me, pos, None)?;
        if ledgers.contains(&pos_real) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `Staff_symbol::line_span`: `static Interval line_span (Grob *)`
pub fn line_span(me: &'static Grob) -> R<Interval> {
    let line_positions = reals_from_list(me.get_property(sym!("line-positions"))?)?;

    // This stems from history: the span used to be computed from the
    // line count as [-(line-count) + 1, line-count - 1], which is the
    // empty interval [1, -1] for no lines.  Callers rely on it.
    if line_positions.is_empty() {
        return Ok(Interval::new(1.0, -1.0));
    }

    let mut iv = Interval::EMPTY;
    for p in line_positions {
        iv.add_point(p);
    }
    Ok(iv)
}

pub(crate) fn init() {
    prim!("ly:staff-symbol::calc-line-positions", 1, 0, false, |a| calc_line_positions(a[0]));
    prim!("ly:staff-symbol::print", 1, 0, false, |a| print(a[0]));
    prim!("ly:staff-symbol::height", 1, 0, false, |a| height(a[0]));
}
