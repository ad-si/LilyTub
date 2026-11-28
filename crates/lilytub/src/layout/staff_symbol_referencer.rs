//! Port of lily/staff-symbol-referencer.cc and
//! lily/staff-symbol-referencer-scheme.cc
//! (lily/include/staff-symbol-referencer.hh): grobs whose Y position is
//! meant relative to a staff symbol.

use lilytub_scheme::{R, Value, error, number, prim, sym};

use crate::layout::prelude::*;
use crate::layout::staff_symbol;

// ---- conversions shared by the modules of this chunk -------------------------------

/// `from_scm<Real> (v)` without a fallback (`scm_to_double`): an error for
/// anything but a real number.
pub(crate) fn scm_to_double(v: Value) -> R<f64> {
    match number::to_f64(v) {
        Some(f) => Ok(f),
        None => error::scm_error(
            sym!("wrong-type-arg"),
            "",
            "Wrong type (expecting ~A): ~S",
            Value::list(&[Value::str("real number"), v]),
            Value::list(&[v]),
        ),
    }
}

/// `from_scm<int> (v)` without a fallback (`scm_to_int`): an error for
/// anything but an exact integer that fits.
pub(crate) fn scm_to_int(v: Value) -> R<i32> {
    if let Some(n) = v.as_fixnum() {
        return match i32::try_from(n) {
            Ok(n) => Ok(n),
            Err(_) => error::scm_error(
                sym!("out-of-range"),
                "",
                "Value out of range ~S to< ~S: ~S",
                Value::list(&[Value::int(i64::from(i32::MIN)), Value::int(i64::from(i32::MAX)), v]),
                Value::list(&[v]),
            ),
        };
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

/// `from_scm<int> (v, fallback)`: only an exact integer that fits counts.
pub(crate) fn to_int_or(v: Value, fallback: i32) -> i32 {
    v.as_fixnum().and_then(|n| i32::try_from(n).ok()).unwrap_or(fallback)
}

/// `from_scm_list<std::vector<Real>>`: the leading pairs of `s`, each
/// element converted with `scm_to_double`.
pub(crate) fn reals_from_list(s: Value) -> R<Vec<f64>> {
    let mut result = Vec::new();
    let mut s = s;
    while let Some(p) = s.as_pair() {
        result.push(scm_to_double(p.car())?);
        s = p.cdr();
    }
    Ok(result)
}

/// `to_scm_list` of reals.
pub(crate) fn reals_to_list(values: &[f64]) -> Value {
    let items: Vec<Value> = values.iter().map(|v| Value::real(*v)).collect();
    Value::list(&items)
}

/// `me->layout ()` where upstream dereferences it unchecked.
pub(crate) fn layout_of(me: &Grob) -> R<&'static OutputDef> {
    match me.layout() {
        Some(layout) => Ok(layout),
        None => error::misc("ly:grob-layout", "grob ~a has no layout (it was not typeset in a system)", &[Value::string(me.name())]),
    }
}

/// The error for a situation in which upstream dereferences a null pointer
/// (and crashes): `function` is the upstream function, `what` describes
/// the object that is missing.
pub(crate) fn null_dereference<T>(function: &str, what: &str) -> R<T> {
    error::misc(function, "~a: GNU LilyPond dereferences a null pointer for ~a", &[Value::str(function), Value::str(what)])
}

/// `LY_ASSERT_SMOB (Spanner, v, pos)`.
pub(crate) fn spanner_arg(subr: &str, pos: usize, v: Value) -> R<Spanner> {
    match Spanner::unsmob(v) {
        Some(sp) => Ok(sp),
        None => type_error(subr, pos, v, "Spanner"),
    }
}

/// `LY_ASSERT_SMOB (Item, v, pos)`.
pub(crate) fn item_arg(subr: &str, pos: usize, v: Value) -> R<Item> {
    match Item::unsmob(v) {
        Some(item) => Ok(item),
        None => type_error(subr, pos, v, "Item"),
    }
}

/// `ly_assoc_get (key, alist, default)`: the value of the first entry whose
/// key is `equal?` to `key`.
pub(crate) fn ly_assoc_get(key: Value, alist: Value, default: Value) -> R<Value> {
    assert_type(alist.is_pair() || alist.is_nil(), "ly_assoc_get", 2, alist, "list")?;
    Ok(match crate::general::assoc(key, alist).and_then(|h| h.as_pair()) {
        Some(p) => p.cdr(),
        None => default,
    })
}

/// `robust_list_ref (i, l)`: element `i` of `l`, or its last one; like
/// upstream, an error for an empty list.
pub(crate) fn robust_list_ref(i: i32, l: Value) -> R<Value> {
    let mut i = i;
    let mut l = l;
    loop {
        let more = i > 0;
        i -= 1;
        if !(more && l.cdr()?.is_pair()) {
            break;
        }
        l = l.cdr()?;
    }
    l.car()
}

/// `std::min` of C++, which differs from `f64::min` for NaN.
pub(crate) fn cxx_min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

/// `std::max` of C++, which differs from `f64::max` for NaN.
pub(crate) fn cxx_max(a: f64, b: f64) -> f64 {
    if a < b { b } else { a }
}

/// The check of `Drul_array::at` (and with it `Interval::operator[]`):
/// upstream asserts that the direction is not `CENTER`.
pub(crate) fn assert_dir(d: Direction, function: &str) -> R<()> {
    if d == CENTER {
        return error::misc(function, "~a: GNU LilyPond fails an assertion: direction is CENTER", &[Value::str(function)]);
    }
    Ok(())
}

/// `INT_MAX` as the end of a pure column range.
pub(crate) const INT_MAX: usize = i32::MAX as usize;

// ---- Staff_symbol_referencer --------------------------------------------------------

/// `Staff_symbol_referencer::ugly_hack`: `static bool ugly_hack (Grob *)`.
/// Upstream declares this function but defines it nowhere.
pub fn ugly_hack(me: &'static Grob) -> R<bool> {
    let _ = me;
    unported("Staff_symbol_referencer::ugly_hack")
}

/// `Staff_symbol_referencer::on_line`: `static bool on_line (Grob *, int)`
pub fn on_line(me: &'static Grob, pos: i32) -> R<bool> {
    match get_staff_symbol(me)? {
        Some(st) => staff_symbol::on_line(st, pos, true),
        None => Ok(false),
    }
}

/// `Staff_symbol_referencer::on_staff_line`: `static bool on_staff_line (Grob *, int)`
pub fn on_staff_line(me: &'static Grob, pos: i32) -> R<bool> {
    match get_staff_symbol(me)? {
        Some(st) => staff_symbol::on_line(st, pos, false),
        None => Ok(false),
    }
}

/// `Staff_symbol_referencer::get_staff_symbol`: `static Grob *get_staff_symbol (Grob *)`
pub fn get_staff_symbol(me: &'static Grob) -> R<Option<&'static Grob>> {
    Ok(Grob::unsmob(me.get_object(sym!("staff-symbol"))?))
}

/// `Staff_symbol_referencer::staff_space`: `static Real staff_space (Grob *)`
pub fn staff_space(me: &'static Grob) -> R<f64> {
    if let Some(st) = get_staff_symbol(me)? {
        return staff_symbol::staff_space(st);
    }
    Ok(1.0)
}

/// `Staff_symbol_referencer::line_thickness`: `static Real line_thickness (Grob *)`
pub fn line_thickness(me: &'static Grob) -> R<f64> {
    if let Some(st) = get_staff_symbol(me)? {
        return staff_symbol::get_line_thickness(st);
    }
    Ok(layout_of(me)?.get_dimension(sym!("line-thickness")))
}

/// `Staff_symbol_referencer::get_position`: `static Real get_position (Grob *)`
pub fn get_position(me: &'static Grob) -> R<f64> {
    internal_get_position(me, false)
}

/// `Staff_symbol_referencer::pure_get_position`: `static Real pure_get_position (Grob *)`
pub fn pure_get_position(me: &'static Grob) -> R<f64> {
    internal_get_position(me, true)
}

/// `Staff_symbol_referencer::internal_get_position`: `static Real internal_get_position (Grob *, bool)`
pub fn internal_get_position(me: &'static Grob, pure: bool) -> R<f64> {
    let p = 0.0;
    let st = get_staff_symbol(me)?;
    let c = st.and_then(|st| me.common_refpoint(Some(st), Axis::Y));
    if let (Some(st), Some(c)) = (st, c) {
        let my_y = if pure { me.pure_relative_y_coordinate(Some(c), 0, INT_MAX)? } else { me.relative_coordinate(Some(c), Axis::Y)? };
        let y = my_y - st.relative_coordinate(Some(c), Axis::Y)?;
        let space = staff_symbol::staff_space(st)?;
        return Ok(if space == 0.0 { 0.0 } else { 2.0 * y / space });
    } else if st.is_none() {
        return Ok(me.relative_coordinate(me.get_y_parent(), Axis::Y)? * 2.0);
    }
    me.get_property_real(sym!("staff-position"), p)
}

/// `Staff_symbol_referencer::extent_in_staff`: `static Interval extent_in_staff (Grob *)`
pub fn extent_in_staff(me: &'static Grob) -> R<Interval> {
    let st = get_staff_symbol(me)?;
    let c = st.and_then(|st| me.common_refpoint(Some(st), Axis::Y));

    let mut retval = Interval::EMPTY;
    if let (Some(st), Some(c)) = (st, c) {
        let ext = me.extent(Some(c), Axis::Y)?;
        let st_y = st.relative_coordinate(Some(c), Axis::Y)?;
        // `Interval - Real` translates both ends, the empty interval included.
        retval = Interval::new(ext.left - st_y, ext.right - st_y);
    }
    Ok(retval)
}

/// `Staff_symbol_referencer::get_rounded_position`: `static int get_rounded_position (Grob *)`
pub fn get_rounded_position(me: &'static Grob) -> R<i32> {
    Ok(get_position(me)?.round_ties_even() as i32)
}

/// `Staff_symbol_referencer::pure_get_rounded_position`: `static int pure_get_rounded_position (Grob *)`
pub fn pure_get_rounded_position(me: &'static Grob) -> R<i32> {
    Ok(pure_get_position(me)?.round_ties_even() as i32)
}

/// `Staff_symbol_referencer::callback`, the Scheme callback `ly:staff-symbol-referencer::callback`.
pub fn callback(smob: Value) -> R {
    let me = assert_smob::<Grob>("callback", 1, smob, "Grob")?;

    let pos = me.get_property(sym!("staff-position"))?;
    let mut off = 0.0;
    if number::is_number(pos) {
        let space = staff_space(me)?;
        off = scm_to_double(pos)? * space / 2.0;
    }

    Ok(Value::real(off))
}

/// `Staff_symbol_referencer::set_position`: `static void set_position (Grob *, Real)`
///
/// Sets the position relative to the centre of the staff symbol.  There
/// may be no staff yet, or there may be one and the grob may even have
/// been translated already, which is compensated for.
pub fn set_position(me: &'static Grob, p: f64) -> R<()> {
    internal_set_position(me, p, false)
}

/// `Staff_symbol_referencer::pure_set_position`: `static void pure_set_position (Grob *, Real)`
pub fn pure_set_position(me: &'static Grob, p: f64) -> R<()> {
    internal_set_position(me, p, true)
}

/// `Staff_symbol_referencer::internal_set_position`: `static void internal_set_position (Grob *, Real, bool)`
pub fn internal_set_position(me: &'static Grob, p: f64, pure: bool) -> R<()> {
    let st = get_staff_symbol(me)?;
    let mut oldpos = 0.0;
    if let Some(st) = st
        && me.common_refpoint(Some(st), Axis::Y).is_some()
    {
        oldpos = if pure { pure_get_position(me)? } else { get_position(me)? };
    }

    let ss = staff_space(me)?;
    me.translate_axis((p - oldpos) * ss * 0.5, Axis::Y);
    Ok(())
}

/// `Staff_symbol_referencer::staff_span`: `static Interval staff_span (Grob *)`
/// (upstream also accepts a null grob, which no caller passes).
pub fn staff_span(me: &'static Grob) -> R<Interval> {
    let mut result = Interval::EMPTY;
    if let Some(symb) = get_staff_symbol(me)? {
        result = staff_symbol::line_span(symb)?;
    }
    Ok(result)
}

/// `Staff_symbol_referencer::staff_radius`: `static Real staff_radius (Grob *)`
pub fn staff_radius(me: &'static Grob) -> R<f64> {
    // The line span is measured in pitch steps, not in staff spaces.
    Ok(staff_span(me)?.length() / 4.0)
}

/// `compare_position`: -1, 0 or 1.
pub fn compare_position(a: &'static Grob, b: &'static Grob) -> R<i32> {
    Ok(crate::geometry::sign(get_position(a)? - get_position(b)?) as i32)
}

/// `position_less`.
pub fn position_less(a: &'static Grob, b: &'static Grob) -> R<bool> {
    Ok(get_position(a)? < get_position(b)?)
}

/// `pure_position_less`.
pub fn pure_position_less(a: &'static Grob, b: &'static Grob) -> R<bool> {
    Ok(pure_get_position(a)? < pure_get_position(b)?)
}

pub(crate) fn init() {
    prim!("ly:staff-symbol-referencer::callback", 1, 0, false, |a| callback(a[0]));

    prim!("ly:grob-staff-position", 1, 0, false, |a| {
        let g = assert_smob::<Grob>("ly_grob_staff_position", 1, a[0], "Grob")?;
        let pos = get_position(g)?;
        if (pos.round_ties_even() - pos).abs() < 1e-6 {
            // `round_halfway_up`.
            Ok(Value::int((pos + 0.5).floor() as i32 as i64))
        } else {
            Ok(Value::real(pos))
        }
    });
    prim!("ly:position-on-line?", 2, 0, false, |a| {
        let g = assert_smob::<Grob>("ly_position_on_line_p", 1, a[0], "Grob")?;
        assert_type(number::is_number(a[1]), "ly_position_on_line_p", 2, a[1], "number")?;
        let pos = scm_to_int(a[1])?;
        Ok(Value::bool(on_line(g, pos)?))
    });
    prim!("ly:staff-symbol-line-thickness", 1, 0, false, |a| {
        let g = assert_smob::<Grob>("ly_staff_symbol_line_thickness", 1, a[0], "Grob")?;
        Ok(Value::real(line_thickness(g)?))
    });
    prim!("ly:staff-symbol-staff-space", 1, 0, false, |a| {
        let g = assert_smob::<Grob>("ly_staff_symbol_staff_space", 1, a[0], "Grob")?;
        Ok(Value::real(staff_space(g)?))
    });
    prim!("ly:staff-symbol-staff-radius", 1, 0, false, |a| {
        let g = assert_smob::<Grob>("ly_staff_symbol_staff_radius", 1, a[0], "Grob")?;
        Ok(Value::real(staff_radius(g)?))
    });
}
