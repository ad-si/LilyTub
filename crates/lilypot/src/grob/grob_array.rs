//! Arrays of grobs, the usual value of object properties such as
//! `elements` (lily/grob-array.cc, lily/grob-array-scheme.cc).

use std::cell::{Cell, Ref, RefCell, RefMut};

use lilypot_scheme::{Object, R, Value, apply, display_string, error, number, prim};

use crate::scm::{assert_smob, assert_type};
use crate::smob_predicate;
use crate::warn;

use super::interval_t::vsize_to_scm;
use super::{Grob, uniquify};

pub struct GrobArray {
    grobs: RefCell<Vec<&'static Grob>>,
    ordered: Cell<bool>,
    this: Cell<Value>,
}

impl GrobArray {
    /// A new, empty, ordered array.
    pub fn new() -> &'static GrobArray {
        let value = Value::foreign(GrobArray { grobs: RefCell::new(Vec::new()), ordered: Cell::new(true), this: Cell::new(Value::FALSE) });
        let array = value.downcast::<GrobArray>().expect("grob array");
        array.this.set(value);
        array
    }

    /// `Grob_array::make_array`: the Scheme value of a new array.
    pub fn make_array() -> Value {
        GrobArray::new().self_scm()
    }

    /// `unsmob<Grob_array>`.
    pub fn unsmob(v: Value) -> Option<&'static GrobArray> {
        v.downcast::<GrobArray>()
    }

    pub fn self_scm(&self) -> Value {
        self.this.get()
    }

    /// A new array with the same contents.
    pub fn smobbed_copy(&self) -> Value {
        let copy = GrobArray::new();
        copy.set_array(&self.grobs.borrow());
        copy.ordered.set(self.ordered.get());
        copy.self_scm()
    }

    pub fn ordered(&self) -> bool {
        self.ordered.get()
    }

    pub fn set_ordered(&self, b: bool) {
        self.ordered.set(b);
    }

    /// The `i`th grob; panics if out of range, where upstream aborts.
    pub fn grob(&self, i: usize) -> &'static Grob {
        self.grobs.borrow()[i]
    }

    pub fn size(&self) -> usize {
        self.grobs.borrow().len()
    }

    pub fn empty(&self) -> bool {
        self.grobs.borrow().is_empty()
    }

    pub fn remove_duplicates(&self) {
        assert!(!self.ordered.get());
        uniquify(&mut self.grobs.borrow_mut());
    }

    pub fn clear(&self) {
        self.grobs.borrow_mut().clear();
    }

    pub fn add(&self, x: &'static Grob) {
        self.grobs.borrow_mut().push(x);
    }

    pub fn set_array(&self, src: &[&'static Grob]) {
        *self.grobs.borrow_mut() = src.to_vec();
    }

    /// A snapshot of the contents.  Prefer this for loops that call back
    /// into Scheme or otherwise might touch the array.
    pub fn array(&self) -> Vec<&'static Grob> {
        self.grobs.borrow().clone()
    }

    /// Direct read access; must not be held while the array may change.
    pub fn array_reference(&self) -> Ref<'_, Vec<&'static Grob>> {
        self.grobs.borrow()
    }

    /// Direct write access; must not be held across calls that may read
    /// the array.
    pub fn array_reference_mut(&self) -> RefMut<'_, Vec<&'static Grob>> {
        self.grobs.borrow_mut()
    }
}

impl Object for GrobArray {
    fn type_name(&self) -> &'static str {
        "Grob_array"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str("#<Grob_array");
        for g in self.grobs.borrow().iter() {
            out.push_str(&display_string(g.self_scm()));
            out.push(' ');
        }
        out.push('>');
    }
}

/// `ly_scm2link_array`: the grobs of a grob array value, or none.
pub fn ly_scm2link_array(x: Value) -> Vec<&'static Grob> {
    GrobArray::unsmob(x).map_or_else(Vec::new, GrobArray::array)
}

pub fn grob_list_to_grob_array(lst: Value) -> Value {
    let ga = GrobArray::new();
    let mut s = lst;
    while let Some(p) = s.as_pair() {
        match Grob::unsmob(p.car()) {
            Some(g) => ga.add(g),
            None => warn::warning("ly:grob-list->grob-array encountered a non-grob object", ""),
        }
        s = p.cdr();
    }
    if !s.is_nil() {
        warn::warning("ly:grob-list->grob-array expected a list", "");
    }
    ga.self_scm()
}

pub fn grob_array_to_list(array: &GrobArray) -> Value {
    let items: Vec<Value> = array.grobs.borrow().iter().map(|g| g.self_scm()).collect();
    Value::list(&items)
}

fn array_arg(subr: &str, pos: usize, v: Value) -> R<&'static GrobArray> {
    assert_smob::<GrobArray>(subr, pos, v, "Grob_array")
}

/// `scm_to_uint` as `ly:grob-array-ref` applies it to its index.
fn scm_to_uint(v: Value) -> R<u32> {
    match number::to_i64(v).filter(|_| number::is_exact(v)) {
        Some(n) if (0..=i64::from(u32::MAX)).contains(&n) => Ok(n as u32),
        _ if number::is_exact_integer(v) => error::scm_error(
            lilypot_scheme::sym!("out-of-range"),
            "",
            "Value out of range ~S to< ~S: ~S",
            Value::list(&[Value::int(0), Value::int(i64::from(u32::MAX)), v]),
            Value::list(&[v]),
        ),
        _ => error::scm_error(
            lilypot_scheme::sym!("wrong-type-arg"),
            "",
            "Wrong type (expecting ~A): ~S",
            Value::list(&[Value::str("exact integer"), v]),
            Value::list(&[v]),
        ),
    }
}

pub(crate) fn init() {
    smob_predicate!("ly:grob-array?", GrobArray);
    prim!("ly:grob-array-length", 1, 0, false, |a| Ok(vsize_to_scm(array_arg("ly_grob_array_length", 1, a[0])?.size())));
    prim!("ly:grob-array-ref", 2, 0, false, |a| {
        let me = array_arg("ly_grob_array_ref", 1, a[0])?;
        assert_type(number::is_integer(a[1]), "ly_grob_array_ref", 2, a[1], "integer")?;
        let i = scm_to_uint(a[1])? as usize;
        if i >= me.size() {
            let index = vsize_to_scm(i);
            return error::scm_error(
                lilypot_scheme::sym!("out-of-range"),
                "",
                "Value out of range: ~S",
                Value::list(&[index]),
                Value::list(&[index]),
            );
        }
        Ok(me.grob(i).self_scm())
    });
    prim!("ly:grob-array-filter", 2, 0, false, |a| {
        assert_type(a[0].is_procedure(), "ly_grob_array_filter", 1, a[0], "procedure")?;
        let src = array_arg("ly_grob_array_filter", 2, a[1])?;
        let dst = GrobArray::new();
        dst.set_ordered(src.ordered());
        for g in src.array() {
            if apply(a[0], &[g.self_scm()])?.is_true() {
                dst.add(g);
            }
        }
        Ok(dst.self_scm())
    });
    prim!("ly:grob-array->list", 1, 0, false, |a| Ok(grob_array_to_list(array_arg("ly_grob_array_2_list", 1, a[0])?)));
    prim!("ly:grob-list->grob-array", 1, 0, false, |a| Ok(grob_list_to_grob_array(a[0])));
}
