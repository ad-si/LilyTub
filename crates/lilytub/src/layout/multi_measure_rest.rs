//! Rests that span a whole number of measures (lily/multi-measure-rest.cc,
//! lily/include/multi-measure-rest.hh).

use lilytub_scheme::module::core_ref;
use lilytub_scheme::{R, Value, error, prim, sym};

use crate::grob::add_bound_item;
use crate::grob::missing::{self, SpacingOptions};
use crate::layout::directional_element_interface::get_grob_direction;
use crate::layout::line_interface::{std_max, std_min};
use crate::layout::prelude::*;
use crate::layout::{font_interface, rest, staff_symbol_referencer};
use crate::misc::{contract, contract_sub_mul};
use crate::stencil::{filled_box, round_filled_box};

fn null_dereference<T>(function: &str, what: &str) -> R<T> {
    error::misc(function, "GNU LilyPond dereferences a null pointer for ~a", &[Value::str(what)])
}

fn spanner_arg(subr: &str, v: Value) -> R<Spanner> {
    match Spanner::unsmob(v) {
        Some(me) => Ok(me),
        None => type_error(subr, 1, v, "Spanner"),
    }
}

/// `scm_to_int`, as `from_scm<int>` without fallback applies it.
fn scm_to_int(v: Value) -> R<i32> {
    if let Some(n) = v.as_fixnum().and_then(|n| i32::try_from(n).ok()) {
        return Ok(n);
    }
    if number::is_exact_integer(v) {
        return error::scm_error(
            sym!("out-of-range"),
            "",
            "Value out of range ~S to< ~S: ~S",
            Value::list(&[Value::int(i64::from(i32::MIN)), Value::int(i64::from(i32::MAX)), v]),
            Value::list(&[v]),
        );
    }
    error::scm_error(
        sym!("wrong-type-arg"),
        "",
        "Wrong type (expecting ~A): ~S",
        Value::list(&[Value::str("exact integer"), v]),
        Value::list(&[v]),
    )
}

/// `Multi_measure_rest::add_column`: `static void add_column (Spanner *, Item *)`
pub fn add_column(me: Spanner, c: Item) -> R<()> {
    add_bound_item(me, c.grob())
}

/// `Multi_measure_rest::calculate_spacing_rods`: `static void calculate_spacing_rods (Spanner *me, Real length)`
pub fn calculate_spacing_rods(me: Spanner, length: f64) -> R<()> {
    const FUNCTION: &str = "Multi_measure_rest::calculate_spacing_rods";
    let mut length = length;
    let [Some(left), Some(right)] = me.get_bounds()? else {
        warn::programming_error("Multi measure rest seems misplaced.", "");
        return Ok(());
    };

    let lc = left.get_column();
    let rc = right.get_column();
    let Some(lc) = lc else {
        return null_dereference(FUNCTION, "a left bound that is in no column");
    };

    let mut spacing = Grob::unsmob(lc.get_object(sym!("spacing"))?);
    if spacing.is_none() {
        let Some(rc) = rc else {
            return null_dereference(FUNCTION, "a right bound that is in no column");
        };
        spacing = Grob::unsmob(rc.get_object(sym!("spacing"))?);
    }
    if spacing.is_some() {
        // Quirk: the options are read from the rest, not from the spacing
        // spanner.
        let options = SpacingOptions::init_from_grob(me.grob())?;
        let mlen = Moment::from_value(lc.get_property(sym!("measure-length"))?, Moment::from_main(Rational::from_int(1)));
        // C++ leaves the order of evaluation of the terms open.
        let extra_space = lc.get_property_real(sym!("full-measure-extra-space"), 0.0)?;
        let duration_space = options.get_duration_space(mlen.main_part)?;
        let space_increment = me.get_property_real(sym!("space-increment"), 0.0)?;
        let measure_count = me.get_property_int(sym!("measure-count"), 1)?;
        length += contract(space_increment, f64::from(measure_count).log2(), extra_space + duration_space);
    }

    length = contract(2.0, me.get_property_real(sym!("bound-padding"), 0.0)?, length);

    let minlen = me.get_property_real(sym!("minimum-length"), 0.0)?;

    let Some(rc) = rc else {
        return null_dereference(FUNCTION, "a right bound that is in no column");
    };
    let lb = lc.find_prebroken_piece(RIGHT);
    let rb = rc.find_prebroken_piece(LEFT);
    for li in [Some(lc), lb].into_iter().flatten() {
        for ri in [Some(rc), rb].into_iter().flatten() {
            let mut distance = std_max(PaperColumn::minimum_distance(li.grob(), ri.grob())? + length, minlen);
            missing::rod_add_to_cols(Some(li.item()), Some(ri.item()), &mut distance)?;
        }
    }
    Ok(())
}

/// `Multi_measure_rest::big_rest`: `static Stencil big_rest (Grob *, Real)`
///
/// A width of 0 gives the minimum size of the object.
pub fn big_rest(me: &'static Grob, width: f64) -> R<Stencil> {
    let thick_thick = me.get_property_real(sym!("thick-thickness"), 1.0)?;
    let hair_thick = me.get_property_real(sym!("hair-thickness"), 0.1)?;

    let ss = staff_symbol_referencer::staff_space(me)?;
    let Some(layout) = me.layout() else {
        return null_dereference("Multi_measure_rest::big_rest", "a grob without layout");
    };
    let slt = layout.get_dimension(sym!("line-thickness"))?;
    let y = slt * thick_thick / 2.0 * ss;
    let ythick = hair_thick * slt * ss;
    let b = Box::new(Interval::new(0.0, std_max(0.0, contract_sub_mul(width, 2.0, ythick))), Interval::new(-y, y));

    let blot = if width != 0.0 { 0.8 * std_min(y, ythick) } else { 0.0 };

    let mut m = filled_box(b);
    let yb = round_filled_box(Box::new(Interval::new(-0.5, 0.5) * ythick, Interval::new(-ss, ss)), blot);

    m.add_at_edge(Axis::X, RIGHT, &yb, 0.0)?;
    m.add_at_edge(Axis::X, LEFT, &yb, 0.0)?;

    m.align_to(Axis::X, LEFT.sign())?;

    Ok(m)
}

/// `calc_measure_duration_log`: the duration log of the rest symbol that
/// stands for one measure.
fn calc_measure_duration_log(me: Spanner) -> R<i32> {
    // Getting the measure length from a paper column is bogus in
    // polymetric scores (upstream issue 4633).
    let Some(left) = me.get_bound(LEFT)? else {
        return null_dereference("calc_measure_duration_log", "a missing left bound");
    };
    let sml = left.get_property(sym!("measure-length"))?;
    let ml = match sml.downcast::<Moment>() {
        Some(m) => m.main_part,
        None => Rational::from_int(1),
    };
    let duration = ml.to_f64();
    let exceptions = me.get_property(sym!("round-up-exceptions"))?;
    let key = Value::cons(Value::int(ml.numerator()), Value::int(ml.denominator()));
    let round_up = apply(core_ref("member"), &[key, exceptions])?.is_list() || me.get_property_bool(sym!("round-up-to-longer-rest"))?;
    // Initial values that are out of range.
    let mut closest_usable_duration_log = if round_up { -15 } else { 15 };
    let mut minimum_usable_duration_log = -15;
    let mut maximum_usable_duration_log = 15;
    let duration_logs_list = me.get_property(sym!("usable-duration-logs"))?;
    if duration_logs_list.is_nil() || !duration_logs_list.is_list() {
        warn::warning("usable-duration-logs must be a non-empty list.  Falling back to whole rests.", "");
        closest_usable_duration_log = 0;
    } else {
        for dur_log in duration_logs_list.iter() {
            let dur_log = scm_to_int(dur_log)?;
            if dur_log > minimum_usable_duration_log {
                minimum_usable_duration_log = dur_log;
            }
            if dur_log < maximum_usable_duration_log {
                maximum_usable_duration_log = dur_log;
            }
            let dur = 2.0_f64.powf(f64::from(-dur_log));
            if round_up {
                if duration <= dur && dur_log > closest_usable_duration_log {
                    closest_usable_duration_log = dur_log;
                }
            } else if duration >= dur && dur_log < closest_usable_duration_log {
                closest_usable_duration_log = dur_log;
            }
        }
    }

    if closest_usable_duration_log == 15 {
        closest_usable_duration_log = minimum_usable_duration_log;
    }
    if closest_usable_duration_log == -15 {
        closest_usable_duration_log = maximum_usable_duration_log;
    }

    Ok(closest_usable_duration_log)
}

/// `Multi_measure_rest::symbol_stencil`: `static Stencil symbol_stencil (Spanner *me, Real)`
pub fn symbol_stencil(me: Spanner, space: f64) -> R<Stencil> {
    let mut measure_count = 0;
    let m = me.get_property(sym!("measure-count"))?;
    if number::is_number(m) {
        measure_count = scm_to_int(m)?;
    }
    if measure_count <= 0 {
        return Ok(Stencil::default());
    }

    let limit = me.get_property(sym!("expand-limit"))?;
    if measure_count > scm_to_int(limit)? {
        let padding = 0.15;
        let mut s = big_rest(me.grob(), (1.0 - 2.0 * padding) * space)?;
        s.translate_axis(padding * space, Axis::X)?;
        Ok(s)
    } else {
        let musfont = font_interface::get_default_font(me.grob())?.expect("font");
        let mdl = calc_measure_duration_log(me)?;
        church_rest(me.grob(), musfont, measure_count, mdl, space)
    }
}

/// `Multi_measure_rest::church_rest`: `static Stencil church_rest (Grob *, Font_metric *, int, int, Real)`
pub fn church_rest(me: &'static Grob, musfont: &'static FontMetric, measure_count: i32, mdl: i32, space: f64) -> R<Stencil> {
    // Doubles are as exact as rationals here, since only simple, unscaled
    // durations are used for the representation, even in 10/6 time.
    let mut displayed_duration = f64::from(measure_count) * 2.0_f64.powf(f64::from(-mdl));
    let mut mols: Vec<Stencil> = Vec::new();
    let mut symbol_count = 0;
    let mut symbols_width = 0.0;
    let dir = get_grob_direction(me)?;

    let sp = me.get_property(sym!("staff-position"))?;
    let pos;

    let staff = staff_symbol_referencer::get_staff_symbol(me)?;
    let oneline = match staff {
        Some(staff) => {
            let line_positions = staff.get_property(sym!("line-positions"))?;
            match line_positions.list_len() {
                Some(len) => len < 2,
                None => return error::wrong_type("length", 1, line_positions),
            }
        }
        // Without a staff symbol the rests are printed on one (invisible) line.
        None => true,
    };

    if sp.is_nil() {
        // The longest rest symbol is the semibreve.
        if (1.0..2.0).contains(&displayed_duration) {
            pos = rest::staff_position_internal(me, 0, dir)? - if oneline { 0.0 } else { 2.0 };
        } else {
            pos = rest::staff_position_internal(me, 1, dir)?;
        }
        me.set_property(sym!("staff-position"), Value::real(pos))?;
    } else {
        pos = match number::to_f64(sp) {
            Some(pos) => pos,
            None => return error::wrong_type("", 1, sp),
        };
    }

    let mut dl = -3;
    while displayed_duration > 0.0 {
        let duration = 2.0_f64.powf(f64::from(-dl));

        if displayed_duration < duration {
            dl += 1;
            continue;
        }

        displayed_duration -= duration;

        let ss = staff_symbol_referencer::staff_space(me)?;
        let mut spi = rest::staff_position_internal(me, dl, dir)?;
        let mut r;
        if oneline && (dl == 0 || (dl < 0 && dir == CENTER)) {
            spi -= 2.0;
            r = musfont.find_by_name(&rest::glyph_name(me, dl, "", true, if dl == 0 { 0.0 } else { -2.0 })?);
        } else {
            r = musfont.find_by_name(&rest::glyph_name(me, dl, "", true, if dl == 0 { 2.0 } else { 0.0 })?);
        }
        if dl < 0 {
            let fs = 2.0_f64.powf(me.get_property_real(sym!("font-size"), 0.0)? / 6.0);
            r.translate_axis(contract(ss * 0.5, spi - pos, ss - fs), Axis::Y)?;
        } else {
            r.translate_axis(ss * 0.5 * (spi - pos), Axis::Y)?;
        }

        symbols_width += r.extent(Axis::X).length();
        mols.push(r);
        symbol_count += 1;
    }

    // When the symbols spread to the fullest extent, the outer padding is
    // this much bigger.
    let outer_padding_factor = 1.5;
    // The widest gap between symbols, limited by max-symbol-separation.
    let mut inner_padding = (space - symbols_width) / (2.0 * outer_padding_factor + f64::from(symbol_count - 1));
    if inner_padding < 0.0 {
        inner_padding = 1.0;
    }

    let max_separation = std_max(me.get_property_real(sym!("max-symbol-separation"), 8.0)?, 1.0);

    inner_padding = std_min(inner_padding, max_separation);

    let left_offset = contract_sub_mul(space - symbols_width, inner_padding, f64::from(symbol_count - 1)) / 2.0;

    // The list upstream conses up has the last symbol first.
    let mut mol = Stencil::default();
    for s in mols.iter().rev() {
        mol.add_at_edge(Axis::X, LEFT, s, inner_padding)?;
    }
    mol.align_to(Axis::X, LEFT.sign())?;
    mol.translate_axis(left_offset, Axis::X)?;

    Ok(mol)
}

/// `Multi_measure_rest::bar_width`: `static Interval bar_width (Spanner *me)`
pub fn bar_width(me: Spanner) -> R<Interval> {
    const FUNCTION: &str = "Multi_measure_rest::bar_width";
    let spacing_pair = me.get_property(sym!("spacing-pair"))?;
    let mut iv = Interval::EMPTY;

    for d in [LEFT, RIGHT] {
        let Some(bound) = me.get_bound(d)? else {
            return null_dereference(FUNCTION, "a missing bound");
        };
        let col = bound.get_column();

        let align_sym = match spacing_pair.as_pair() {
            Some(p) => {
                if d == LEFT {
                    p.car()
                } else {
                    p.cdr()
                }
            }
            None => sym!("staff-bar"),
        };
        let Some(col) = col else {
            return null_dereference(FUNCTION, "a bound that is in no column");
        };
        let coldim = PaperColumn::break_align_width(col.grob(), align_sym)?;

        *iv.at_mut(d) = coldim.at(-d);
    }

    Ok(iv)
}

/// `Multi_measure_rest::print`, the Scheme callback `ly:multi-measure-rest::print`.
pub fn print(smob: Value) -> R {
    let me = spanner_arg("print", smob)?;

    let sp_iv = bar_width(me)?;
    let space = sp_iv.length();

    let Some(left) = me.get_bound(LEFT)? else {
        return null_dereference("Multi_measure_rest::print", "a missing left bound");
    };
    let rx = left.relative_coordinate(None, Axis::X)?;
    // Stay clear of `sp_iv`: move a bit to the right if needed.
    let x_off = std_max(sp_iv.at(LEFT) - rx, 0.0);

    let mut mol = Stencil::default();
    mol.add_stencil(&symbol_stencil(me, space)?);

    mol.translate_axis(x_off, Axis::X)?;
    Ok(mol.to_value())
}

/// `Multi_measure_rest::height`, the Scheme callback `ly:multi-measure-rest::height`.
pub fn height(smob: Value) -> R {
    let me = spanner_arg("height", smob)?;

    // Something very large.
    let space = 1000000.0;
    let mut mol = Stencil::default();
    mol.add_stencil(&symbol_stencil(me, space)?);

    Ok(mol.extent(Axis::Y).to_value())
}

/// `Multi_measure_rest::set_spacing_rods`, the Scheme callback `ly:multi-measure-rest::set-spacing-rods`.
pub fn set_spacing_rods(smob: Value) -> R {
    let me = spanner_arg("set_spacing_rods", smob)?;
    let sym_width = symbol_stencil(me, 0.0)?.extent(Axis::X).length();
    calculate_spacing_rods(me, sym_width)?;

    Ok(Value::UNSPECIFIED)
}

/// `Multi_measure_rest::set_text_rods`, the Scheme callback `ly:multi-measure-rest::set-text-rods`.
pub fn set_text_rods(smob: Value) -> R {
    let me = spanner_arg("set_text_rods", smob)?;
    let stil = me.get_stencil()?;

    // Not cached.
    let len = match stil {
        Some(stil) if !stil.extent(Axis::X).is_empty() => stil.extent(Axis::X).length(),
        _ => 0.0,
    };
    calculate_spacing_rods(me, len)?;

    Ok(Value::UNSPECIFIED)
}

pub(crate) fn init() {
    prim!("ly:multi-measure-rest::print", 1, 0, false, |a| print(a[0]));
    prim!("ly:multi-measure-rest::height", 1, 0, false, |a| height(a[0]));
    prim!("ly:multi-measure-rest::set-spacing-rods", 1, 0, false, |a| set_spacing_rods(a[0]));
    prim!("ly:multi-measure-rest::set-text-rods", 1, 0, false, |a| set_text_rods(a[0]));
}
