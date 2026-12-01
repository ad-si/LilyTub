//! Glue between Rust values and Scheme values, in the role of upstream's
//! `lily-guile.hh`: conversions (`from_scm` / `to_scm`), argument checks
//! (`LY_ASSERT_TYPE`, `LY_ASSERT_SMOB`) and access to `(lily)` variables.

use lilytub_scheme::value::Variable;
use lilytub_scheme::{Object, R, Value, error, intern, module, number};

use crate::rational::Rational;

/// `is_scm<Rational>`: an exact real number, or an infinity.
pub fn is_rational(v: Value) -> bool {
    number::is_exact(v) || v.as_f64_exact().is_some_and(f64::is_infinite)
}

/// `from_scm<Rational>`; the caller has checked [`is_rational`].
pub fn to_rational(v: Value) -> Rational {
    if let Some(f) = v.as_f64_exact() {
        return if f > 0.0 { Rational::INFINITY } else { -Rational::INFINITY };
    }
    match number::ratio_parts(v) {
        Some((n, d)) => Rational::new(n, d),
        None => Rational::NAN,
    }
}

/// `to_scm (Rational)`. A NaN (0/0) goes through `scm_divide (0, 0)`, which
/// throws `numerical-overflow`.
pub fn from_rational(r: Rational) -> R<Value> {
    if r.is_infinite() {
        return Ok(Value::real(if r.is_negative() { f64::NEG_INFINITY } else { f64::INFINITY }));
    }
    if r.is_nan() {
        return error::numerical_overflow("divide");
    }
    Ok(number::make_ratio(r.numerator(), r.denominator()))
}

/// `scm_is_integer`.
pub fn is_integer(v: Value) -> bool {
    number::is_integer(v)
}

pub fn to_i64(v: Value) -> i64 {
    number::to_i64(v).unwrap_or(0)
}

pub fn to_i32(v: Value) -> i32 {
    to_i64(v) as i32
}

/// `from_scm<int>` without a fallback (`scm_to_int`): anything but an
/// exact integer that fits is a Scheme error.
pub fn scm_to_int(v: Value) -> R<i32> {
    if !number::is_exact_integer(v) {
        return error::wrong_type_expecting("", 0, "exact integer", v);
    }
    match v.as_fixnum().and_then(|n| i32::try_from(n).ok()) {
        Some(n) => Ok(n),
        None => error::out_of_range("", 0, v),
    }
}

/// `index_get_cell`: the car of a pair for LEFT, the cdr otherwise.
pub fn index_get_cell(s: Value, d: crate::geometry::Direction) -> R {
    if d == crate::geometry::LEFT { s.car() } else { s.cdr() }
}

/// `robust_list_ref`: element `i` of the non-empty list `l`, or its last
/// element if the list is shorter.
pub fn robust_list_ref(mut i: i32, mut l: Value) -> R {
    while i > 0 && l.cdr()?.is_pair() {
        i -= 1;
        l = l.cdr()?;
    }
    l.car()
}

/// `int_list_to_slice`: the range of the numbers in a (possibly dotted) list.
pub fn int_list_to_slice(mut l: Value) -> crate::grob::Slice {
    let mut s = crate::grob::Slice::empty();
    while let Some(p) = l.as_pair() {
        if number::is_number(p.car()) {
            s.add_point(to_i32(p.car()));
        }
        l = p.cdr();
    }
    s
}

/// `from_scm<Real>` with a fallback.
pub fn to_real(v: Value, fallback: f64) -> f64 {
    number::to_f64(v).unwrap_or(fallback)
}

/// `from_scm<bool>`: only `#t` counts, as in upstream's `to_boolean`.
pub fn to_bool(v: Value) -> bool {
    v == Value::TRUE
}

/// Turns the name of a C++ function into the name of the Scheme procedure
/// it implements, e.g. `ly_music_set_property_x` into
/// `ly:music-set-property!` (`mangle_cxx_identifier`).  Names that are
/// already Scheme names are returned unchanged.
pub fn mangle_cxx_identifier(cxx_id: &str) -> String {
    if cxx_id.contains([':', '-', '?', '!']) || cxx_id.is_empty() {
        return cxx_id.to_owned();
    }
    let mut id = match cxx_id.strip_prefix("ly_") {
        Some(rest) => format!("ly:{rest}"),
        None => format!("ly:{}", cxx_id.to_lowercase()),
    };
    if let Some(stem) = id.strip_suffix("_p") {
        id = format!("{stem}?");
    } else if let Some(stem) = id.strip_suffix("_x") {
        id = format!("{stem}!");
    }
    id.replace("_less?", "<?").replace("_2_", "->").replace("__", "::").replace('_', "-")
}

/// Failure of `LY_ASSERT_TYPE`; `subr` is the C++ function name.
pub fn type_error<T>(subr: &str, pos: usize, v: Value, expected: &str) -> R<T> {
    error::wrong_type_expecting(&mangle_cxx_identifier(subr), pos, expected, v)
}

/// `LY_ASSERT_TYPE`.
pub fn assert_type(ok: bool, subr: &str, pos: usize, v: Value, expected: &str) -> R<()> {
    if ok { Ok(()) } else { type_error(subr, pos, v, expected) }
}

/// `LY_ASSERT_SMOB`.
pub fn assert_smob<T: Object>(subr: &str, pos: usize, v: Value, expected: &str) -> R<&'static T> {
    match v.downcast::<T>() {
        Some(obj) => Ok(obj),
        None => type_error(subr, pos, v, expected),
    }
}

/// The `(lily)` module.
pub fn lily_module() -> Value {
    module::define_module(Value::list(&[intern("lily")]))
}

/// Finds the variable `name` in the `(lily)` module.
pub fn lily_variable(name: &str) -> Option<&'static Variable> {
    module::module_variable(lily_module(), intern(name)).and_then(|v| v.get::<Variable>())
}

/// Value of a `(lily)` module variable, like upstream's `Lily::name`
/// constants.  The variable is looked up once per call site.
#[macro_export]
macro_rules! lily {
    ($name:expr) => {{
        thread_local! {
            static VAR: ::std::cell::Cell<Option<&'static ::lilytub_scheme::value::Variable>> =
                const { ::std::cell::Cell::new(None) };
        }
        VAR.with(|cache| {
            if cache.get().is_none() {
                cache.set($crate::scm::lily_variable($name));
            }
            match cache.get() {
                Some(var) => var.value.get(),
                None => ::lilytub_scheme::Value::UNDEFINED,
            }
        })
    }};
}

/// Registers a type predicate such as `ly:moment?` for a Rust object type.
#[macro_export]
macro_rules! smob_predicate {
    ($name:expr, $ty:ty) => {
        ::lilytub_scheme::prim!($name, 1, 0, false, |a| Ok(::lilytub_scheme::Value::bool(a[0].downcast::<$ty>().is_some())))
    };
}

/// Finds (loading the module if necessary) the variable `name` in the
/// module whose name is given as space-separated symbols.
pub fn module_variable(module_path: &str, name: &str) -> Option<&'static Variable> {
    let path: Vec<Value> = module_path.split(' ').map(intern).collect();
    let m = module::resolve_module(Value::list(&path)).ok()?;
    module::module_variable(m, intern(name)).and_then(|v| v.get::<Variable>())
}

/// Value of a variable in a named Scheme module, looked up once per call
/// site; like upstream's `Syntax::name` and similar constants.
#[macro_export]
macro_rules! scm_var {
    ($module:expr, $name:expr) => {{
        thread_local! {
            static VAR: ::std::cell::Cell<Option<&'static ::lilytub_scheme::value::Variable>> =
                const { ::std::cell::Cell::new(None) };
        }
        VAR.with(|cache| {
            if cache.get().is_none() {
                cache.set($crate::scm::module_variable($module, $name));
            }
            match cache.get() {
                Some(var) => var.value.get(),
                None => ::lilytub_scheme::Value::UNDEFINED,
            }
        })
    }};
}

/// A procedure from `(lily ly-syntax-constructors)`.
#[macro_export]
macro_rules! syntax {
    ($name:expr) => {
        $crate::scm_var!("lily ly-syntax-constructors", $name)
    };
}

/// Value of the fluid `(lily)` binds to `name`, or `#f`.
pub fn lily_fluid(name: &str) -> Value {
    use lilytub_scheme::prims::control::Fluid;
    lily_variable(name).and_then(|var| var.value.get().downcast::<Fluid>()).map_or(Value::FALSE, |f| f.value.get())
}

/// Runs `body` with the fluid `(lily)` binds to `name` set to `value`.
pub fn with_lily_fluid<T>(name: &str, value: Value, body: impl FnOnce() -> T) -> T {
    use lilytub_scheme::prims::control::Fluid;
    let fluid = lily_variable(name).and_then(|var| var.value.get().downcast::<Fluid>());
    match fluid {
        Some(f) => {
            let saved = f.value.replace(value);
            let result = body();
            f.value.set(saved);
            result
        }
        None => body(),
    }
}

#[cfg(test)]
mod mangle_tests {
    use super::mangle_cxx_identifier;

    #[test]
    fn cxx_names_become_scheme_names() {
        assert_eq!(mangle_cxx_identifier("ly_assoc_get"), "ly:assoc-get");
        assert_eq!(mangle_cxx_identifier("ly_music_set_property_x"), "ly:music-set-property!");
        assert_eq!(mangle_cxx_identifier("ly_stream_event_p"), "ly:stream-event?");
        assert_eq!(mangle_cxx_identifier("ly_pitch_less_p"), "ly:pitch<?");
        assert_eq!(mangle_cxx_identifier("ly_number_2_string"), "ly:number->string");
        assert_eq!(mangle_cxx_identifier("ly_axis_group_interface__add_element"), "ly:axis-group-interface::add-element");
        assert_eq!(mangle_cxx_identifier("maximum_length_callback"), "ly:maximum-length-callback");
        assert_eq!(mangle_cxx_identifier("ly:parser-error"), "ly:parser-error");
    }
}
