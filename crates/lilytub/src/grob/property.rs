//! Storage and manipulation of grob properties (lily/grob-property.cc).
//!
//! The methods carry the names of upstream's access macros:
//! `get_property (g, "x")` is `g.get_property (sym! ("x"))`
//! (`internal_get_property`), and likewise `get_property_data`,
//! `get_pure_property`, `get_maybe_pure_property`, `set_property`,
//! `del_property`, `get_object` and `set_object`.

use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, apply, number, prim, sym, write_string};
use rustc_hash::FxHashMap;

use crate::general::assq;
use crate::geometry::{Direction, Interval, Offset};
use crate::grob_interface::check_interfaces_for_property;
use crate::nested_property::nested_property_alist;
use crate::program_option::{DEBUG_PROPERTY_CALLBACKS, DO_INTERNAL_TYPE_CHECKING, PROFILE_PROPERTY_ACCESSES};
use crate::scm::{to_bool, to_real};
use crate::type_check::type_check_assignment;
use crate::unpure_pure::UnpurePureContainer;
use crate::warn;

use super::{Grob, is_real_pair};

thread_local! {
    /// `(grob property callback)` for each callback that is running, with
    /// the innermost first; kept only under `-ddebug-property-callbacks`.
    static GROB_PROPERTY_CALLBACK_STACK: Cell<Value> = const { Cell::new(Value::NIL) };
}

/// The handle of each key of an alist, as `assq` would find it.
pub(super) type AlistIndex = FxHashMap<Value, Value>;

thread_local! {
    /// Indexes of the immutable property alists, by the alist.  A grob's
    /// immutable properties are the grob description of its context,
    /// shared by all grobs that the context creates until the next
    /// `\override`, and no code modifies them in place; the heap is never
    /// collected, so an alist is never replaced by another at the same
    /// address.
    static ALIST_INDEXES: RefCell<FxHashMap<Value, &'static AlistIndex>> = RefCell::new(FxHashMap::default());
}

/// The index of an immutable property alist (a pair).
fn immutable_alist_index(alist: Value) -> &'static AlistIndex {
    ALIST_INDEXES.with(|indexes| {
        *indexes.borrow_mut().entry(alist).or_insert_with(|| {
            let mut index = AlistIndex::default();
            for entry in alist.iter() {
                if let Some(p) = entry.as_pair() {
                    index.entry(p.car()).or_insert(entry);
                }
            }
            Box::leak(Box::new(index))
        })
    })
}

fn print_property_callback_stack() {
    for (frame, entry) in GROB_PROPERTY_CALLBACK_STACK.with(Cell::get).iter().enumerate() {
        let items = entry.list_to_vec().unwrap_or_default();
        let [grob, prop, callback] = items[..] else { continue };
        let name = Grob::unsmob(grob).map_or_else(String::new, Grob::name);
        warn::message(&format!("  {frame}: {name}.{} ({})", prop.symbol_name().unwrap_or(""), write_string(callback)), true, "");
    }
}

/// The argument check of the `ly:set-...-callback` procedures.  These hooks
/// exist only in builds configured with `--enable-checking`, which release
/// builds of LilyPond are not; like them, LilyTub warns and installs
/// nothing.
pub fn check_debug_callback(_cb: Value) -> Value {
    warn::warning("To use grob debug callbacks, configure with --enable-checking", "");
    Value::NIL
}

/// Which of a grob's association lists a value is stored in.
#[derive(Clone, Copy)]
enum Alist {
    Mutable,
    Object,
}

/// The bit of `key` in a key filter: the set of bits of the keys of an
/// alist, which tells for most keys that are not in the alist that they
/// are not, without walking it.
pub(super) fn key_bit(key: Value) -> u64 {
    1 << (key.bits().wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 58)
}

/// `assq` on an alist whose keys are all in `filter`.
fn filtered_assq(key: Value, alist: Value, filter: u64) -> Option<Value> {
    if filter & key_bit(key) == 0 { None } else { assq(key, alist) }
}

/// `scm_assq_set_x`: updates an entry in place, or adds one at the front.
fn assq_set_x(alist: Value, key: Value, value: Value, filter: u64) -> Value {
    match filtered_assq(key, alist, filter).and_then(|h| h.as_pair()) {
        Some(p) => {
            p.set_cdr(value);
            alist
        }
        None => Value::cons(Value::cons(key, value), alist),
    }
}

/// `scm_assq_remove_x`: unlinks the first entry for `key`.
fn assq_remove_x(alist: Value, key: Value) -> Value {
    let mut prev: Option<&'static lilytub_scheme::value::Pair> = None;
    let mut cur = alist;
    while let Some(cell) = cur.as_pair() {
        if cell.car().as_pair().is_some_and(|entry| entry.car() == key) {
            return match prev {
                Some(p) => {
                    p.set_cdr(cell.cdr());
                    alist
                }
                None => cell.cdr(),
            };
        }
        prev = Some(cell);
        cur = cell.cdr();
    }
    alist
}

impl Grob {
    fn alist(&self, which: Alist) -> (&Cell<Value>, &Cell<u64>) {
        match which {
            Alist::Mutable => (&self.mutable_property_alist, &self.mutable_keys),
            Alist::Object => (&self.object_alist, &self.object_keys),
        }
    }

    /// `scm_assq_set_x` on one of the grob's alists.
    fn assq_set_on_alist(&self, which: Alist, sym: Value, v: Value) {
        let (alist, keys) = self.alist(which);
        alist.set(assq_set_x(alist.get(), sym, v, keys.get()));
        keys.set(keys.get() | key_bit(sym));
    }

    /// `instrumented_set_property`.  The modification callback it would
    /// call exists only in `--enable-checking` builds.
    pub fn instrumented_set_property(&self, sym: Value, v: Value, _file: &str, _line: u32, _fun: &str) -> R<()> {
        self.set_property(sym, v)
    }

    /// `(mutable-properties immutable-properties def)`.
    pub fn get_property_alist_chain(&self, def: Value) -> Value {
        Value::list(&[self.mutable_property_alist.get(), self.immutable_property_alist.get(), def])
    }

    /// The immutable properties: the alist the grob was made from.
    pub fn immutable_property_alist(&self) -> Value {
        self.immutable_property_alist.get()
    }

    /// The properties set on this grob in particular.
    pub fn mutable_property_alist(&self) -> Value {
        self.mutable_property_alist.get()
    }

    /// The object properties: links to other grobs.
    pub fn object_alist(&self) -> Value {
        self.object_alist.get()
    }

    /// `set_property` (`internal_set_property`): sets a mutable property.
    /// A dead grob ignores it.
    pub fn set_property(&self, sym: Value, v: Value) -> R<()> {
        self.internal_set_value_on_alist(Alist::Mutable, sym, v)
    }

    fn internal_set_value_on_alist(&self, which: Alist, sym: Value, v: Value) -> R<()> {
        if !self.is_live() {
            return Ok(());
        }

        if DO_INTERNAL_TYPE_CHECKING.with(Cell::get) {
            // Only diagnostics are wanted: the value is stored regardless.
            if !v.is_procedure() && v.downcast::<UnpurePureContainer>().is_none() && v != sym!("calculation-in-progress") {
                type_check_assignment(sym, v, sym!("backend-type?"))?;
            }
            check_interfaces_for_property(self, sym);
        }

        self.assq_set_on_alist(which, sym, v);
        Ok(())
    }

    /// `assq` on the immutable property alist.
    fn immutable_assq(&self, sym: Value) -> Option<Value> {
        let index = match self.immutable_index.get() {
            Some(index) => index,
            None => {
                let alist = self.immutable_property_alist.get();
                if !alist.is_pair() {
                    return None;
                }
                let index = immutable_alist_index(alist);
                self.immutable_index.set(Some(index));
                index
            }
        };
        index.get(&sym).copied()
    }

    /// `get_property_data` (`internal_get_property_data`): the value as it
    /// is stored, without running callbacks; `'()` if unset.
    pub fn get_property_data(&self, sym: Value) -> Value {
        if let Some(handle) = filtered_assq(sym, self.mutable_property_alist.get(), self.mutable_keys.get()).and_then(|h| h.as_pair()) {
            return handle.cdr();
        }

        let handle = self.immutable_assq(sym).and_then(|h| h.as_pair());

        if DO_INTERNAL_TYPE_CHECKING.with(Cell::get)
            && let Some(handle) = handle
        {
            let val = handle.cdr();
            if !val.is_procedure() && val.downcast::<UnpurePureContainer>().is_none() {
                // Deviation: an error thrown by a type predicate is dropped,
                // so that reading stored data cannot fail.
                let _ = type_check_assignment(sym, val, sym!("backend-type?"));
            }
            check_interfaces_for_property(self, sym);
        }

        handle.map_or(Value::NIL, |h| h.cdr())
    }

    /// `get_property` (`internal_get_property`): the value of a property.
    /// A callback is run once and its result cached as mutable property.
    pub fn get_property(&self, sym: Value) -> R {
        let mut val = self.get_property_data(sym);

        if val == sym!("calculation-in-progress") {
            self.programming_error(&format!(
                "cyclic dependency: calculation-in-progress encountered for {}.{}",
                self.name(),
                sym.symbol_name().unwrap_or("")
            ));
            if DEBUG_PROPERTY_CALLBACKS.with(Cell::get) {
                warn::message("backtrace: ", true, "");
                print_property_callback_stack();
            }
        }

        if let Some(upc) = val.downcast::<UnpurePureContainer>() {
            val = upc.unpure_part();
        }

        if val.is_procedure() {
            val = self.try_callback_on_alist(Alist::Mutable, sym, val)?;
        }

        Ok(val)
    }

    /// `get_pure_property` (`internal_get_pure_property`): the estimate of
    /// a property for a line from column rank `start` to `end`.  Unlike
    /// `get_property`, this caches nothing, so use it with caution.
    pub fn get_pure_property(&self, sym: Value, start: usize, end: usize) -> R {
        let val = self.get_property_data(sym);
        if val.is_procedure() {
            return call_pure_function(val, &[self.self_scm()], start, end);
        }

        if let Some(upc) = val.downcast::<UnpurePureContainer>() {
            // A function that ignores `start` and `end` can be cached.
            if upc.is_unchanging() {
                return self.get_property(sym);
            }
            return call_pure_function(val, &[self.self_scm()], start, end);
        }

        Ok(val)
    }

    /// `get_maybe_pure_property` (`internal_get_maybe_pure_property`).
    pub fn get_maybe_pure_property(&self, sym: Value, pure: bool, start: usize, end: usize) -> R {
        if pure { self.get_pure_property(sym, start, end) } else { self.get_property(sym) }
    }

    fn try_callback_on_alist(&self, which: Alist, sym: Value, proc: Value) -> R {
        let marker = sym!("calculation-in-progress");
        // The marker reveals a cyclic call chain.  If the callback throws,
        // it stays in place, as it does upstream.
        self.assq_set_on_alist(which, sym, marker);

        let debug = DEBUG_PROPERTY_CALLBACKS.with(Cell::get);
        if debug {
            GROB_PROPERTY_CALLBACK_STACK.with(|stack| stack.set(Value::cons(Value::list(&[self.self_scm(), sym, proc]), stack.get())));
        }

        let value = apply(proc, &[self.self_scm()])?;

        if debug {
            GROB_PROPERTY_CALLBACK_STACK.with(|stack| stack.set(stack.get().as_pair().map_or(Value::NIL, |p| p.cdr())));
        }

        self.internal_set_value_on_alist(which, sym, value)?;

        Ok(value)
    }

    /// `set_object` (`internal_set_object`).  A dead grob ignores it.
    pub fn set_object(&self, s: Value, v: Value) {
        if !self.is_live() {
            return;
        }
        self.assq_set_on_alist(Alist::Object, s, v);
    }

    /// `del_property` (`internal_del_property`): removes a mutable property.
    pub fn del_property(&self, sym: Value) {
        self.mutable_property_alist.set(assq_remove_x(self.mutable_property_alist.get(), sym));
    }

    /// `get_object` (`internal_get_object`): the value of an object
    /// property, running a callback like `get_property` does; `'()` if unset.
    pub fn get_object(&self, sym: Value) -> R {
        if PROFILE_PROPERTY_ACCESSES.with(Cell::get) {
            crate::profile::note_property_access(crate::profile::LookupTable::Grob, sym)?;
        }

        if let Some(handle) = filtered_assq(sym, self.object_alist.get(), self.object_keys.get()).and_then(|h| h.as_pair()) {
            let mut val = handle.cdr();
            if val.is_procedure() {
                val = self.try_callback_on_alist(Alist::Object, sym, val)?;
            }
            return Ok(val);
        }

        Ok(Value::NIL)
    }

    /// A dead grob has lost its immutable properties.
    pub fn is_live(&self) -> bool {
        self.immutable_property_alist.get().is_pair()
    }

    pub fn internal_has_interface(&self, k: Value) -> bool {
        self.interfaces.get().iter().any(|i| i == k)
    }

    // ---- from_scm<T> (get_property (...), fallback) ------------------------------

    /// `from_scm<bool> (get_property (...))`: whether the value is `#t`.
    pub fn get_property_bool(&self, sym: Value) -> R<bool> {
        Ok(to_bool(self.get_property(sym)?))
    }

    /// `from_scm<Real> (get_property (...), fallback)`.
    pub fn get_property_real(&self, sym: Value, fallback: f64) -> R<f64> {
        Ok(to_real(self.get_property(sym)?, fallback))
    }

    /// `from_scm<int> (get_property (...), fallback)`.
    pub fn get_property_int(&self, sym: Value, fallback: i32) -> R<i32> {
        let v = self.get_property(sym)?;
        Ok(v.as_fixnum().and_then(|n| i32::try_from(n).ok()).unwrap_or(fallback))
    }

    /// `from_scm<Interval> (get_property (...), fallback)`.
    pub fn get_property_interval(&self, sym: Value, fallback: Interval) -> R<Interval> {
        let v = self.get_property(sym)?;
        Ok(if is_real_pair(v) { Interval::from_value(v) } else { fallback })
    }

    /// `from_scm<Offset> (get_property (...), fallback)`.
    pub fn get_property_offset(&self, sym: Value, fallback: Offset) -> R<Offset> {
        let v = self.get_property(sym)?;
        Ok(if is_real_pair(v) { Offset::from_value(v) } else { fallback })
    }

    /// `from_scm<Direction> (get_property (...), fallback)`; upstream's
    /// one-argument form falls back on `CENTER`.
    pub fn get_property_direction(&self, sym: Value, fallback: Direction) -> R<Direction> {
        let v = self.get_property(sym)?;
        Ok(if Direction::is_scm(v) { Direction::from_value(v) } else { fallback })
    }

    /// `from_scm<std::string> (get_property (...), fallback)`.
    pub fn get_property_string(&self, sym: Value, fallback: &str) -> R<String> {
        Ok(self.get_property(sym)?.as_string().unwrap_or_else(|| fallback.to_owned()))
    }
}

/// Evaluates `value` (plain data, or an unpure-pure container) for a line
/// from column rank `start` to `end`; `args` start with the grob.  A plain
/// procedure has no pure variant and gives `#f`.
pub fn call_pure_function(value: Value, args: &[Value], start: usize, end: usize) -> R {
    if let Some(upc) = value.downcast::<UnpurePureContainer>() {
        if upc.is_unchanging() {
            let unpure = upc.unpure_part();
            if unpure.is_procedure() {
                return apply(unpure, args);
            }
            return Ok(unpure);
        }

        let pure = upc.pure_part();
        if pure.is_procedure() {
            let mut call_args = vec![args[0], super::vsize_to_scm(start), super::vsize_to_scm(end)];
            call_args.extend_from_slice(&args[1..]);
            return apply(pure, &call_args);
        }
        return Ok(pure);
    }

    if !value.is_procedure() {
        return Ok(value);
    }

    Ok(Value::FALSE)
}

/// Sets the nested property `big_to_small` (a path of keys, outermost
/// first) of `me` (lily/nested-property.cc).
pub fn set_nested_property(me: &Grob, big_to_small: Value, value: Value) -> R<()> {
    let alist = me.get_property(big_to_small.car()?)?;
    let alist = nested_property_alist(alist, big_to_small.cdr()?, value)?;
    me.set_property(big_to_small.car()?, alist)
}

/// `from_scm<vsize>`: an exact non-negative integer.
pub fn scm_to_vsize(v: Value) -> R<usize> {
    if let Some(n) = v.as_fixnum() {
        return match usize::try_from(n) {
            Ok(n) => Ok(n),
            Err(_) => lilytub_scheme::error::scm_error(
                sym!("out-of-range"),
                "",
                "Value out of range ~S to< ~S: ~S",
                Value::list(&[Value::int(0), super::vsize_to_scm(usize::MAX), v]),
                Value::list(&[v]),
            ),
        };
    }
    if number::is_exact_integer(v) {
        // A bignum: within range only if it is positive and fits.
        let parsed = number::to_string_radix(v, 10).and_then(|s| s.parse::<usize>().ok());
        return match parsed {
            Some(n) => Ok(n),
            None => lilytub_scheme::error::scm_error(
                sym!("out-of-range"),
                "",
                "Value out of range ~S to< ~S: ~S",
                Value::list(&[Value::int(0), super::vsize_to_scm(usize::MAX), v]),
                Value::list(&[v]),
            ),
        };
    }
    lilytub_scheme::error::scm_error(
        sym!("wrong-type-arg"),
        "",
        "Wrong type (expecting ~A): ~S",
        Value::list(&[Value::str("exact integer"), v]),
        Value::list(&[v]),
    )
}

pub(crate) fn init() {
    prim!("ly:set-grob-modification-callback", 1, 0, false, |a| {
        check_debug_callback(a[0]);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:set-property-cache-callback", 1, 0, false, |a| {
        check_debug_callback(a[0]);
        Ok(Value::UNSPECIFIED)
    });
}
