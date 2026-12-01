//! Arrays of grobs, the usual value of object properties such as
//! `elements` (lily/grob-array.cc, lily/grob-array-scheme.cc).

use std::cell::{Cell, Ref, RefCell, RefMut};
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

use lilytub_scheme::{Object, R, Value, apply, display_string, error, number, prim};

use crate::scm::{assert_smob, assert_type};
use crate::smob_predicate;
use crate::warn;

use super::interval_t::vsize_to_scm;
use super::{Grob, uniquify};

/// The grobs of an array.  Shared with the snapshots taken of it, which
/// are copied only when the array changes while one is alive: callbacks
/// read large arrays such as a system's `columns` far more often than
/// anything changes them.
type GrobVec = Rc<Vec<&'static Grob>>;

/// A snapshot of a grob array (`extract_grob_set`) that shares the
/// array's contents.  It reads like a `Vec`; changing it copies the
/// contents first, so the array itself never changes through it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GrobSet(GrobVec);

impl PartialEq<Vec<&'static Grob>> for GrobSet {
    fn eq(&self, other: &Vec<&'static Grob>) -> bool {
        *self.0 == *other
    }
}

impl GrobSet {
    pub fn into_vec(self) -> Vec<&'static Grob> {
        Rc::unwrap_or_clone(self.0)
    }
}

impl Deref for GrobSet {
    type Target = Vec<&'static Grob>;
    fn deref(&self) -> &Vec<&'static Grob> {
        &self.0
    }
}

impl DerefMut for GrobSet {
    fn deref_mut(&mut self) -> &mut Vec<&'static Grob> {
        Rc::make_mut(&mut self.0)
    }
}

impl From<Vec<&'static Grob>> for GrobSet {
    fn from(v: Vec<&'static Grob>) -> GrobSet {
        GrobSet(Rc::new(v))
    }
}

impl From<GrobSet> for Vec<&'static Grob> {
    fn from(s: GrobSet) -> Vec<&'static Grob> {
        s.into_vec()
    }
}

/// The owning iterator of a [`GrobSet`].
pub struct GrobSetIter {
    set: GrobVec,
    front: usize,
    back: usize,
}

impl Iterator for GrobSetIter {
    type Item = &'static Grob;
    fn next(&mut self) -> Option<&'static Grob> {
        if self.front == self.back {
            return None;
        }
        self.front += 1;
        Some(self.set[self.front - 1])
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.back - self.front, Some(self.back - self.front))
    }
}

impl DoubleEndedIterator for GrobSetIter {
    fn next_back(&mut self) -> Option<&'static Grob> {
        if self.front == self.back {
            return None;
        }
        self.back -= 1;
        Some(self.set[self.back])
    }
}

impl ExactSizeIterator for GrobSetIter {}

impl IntoIterator for GrobSet {
    type Item = &'static Grob;
    type IntoIter = GrobSetIter;
    fn into_iter(self) -> GrobSetIter {
        let back = self.0.len();
        GrobSetIter { set: self.0, front: 0, back }
    }
}

impl<'a> IntoIterator for &'a GrobSet {
    type Item = &'a &'static Grob;
    type IntoIter = std::slice::Iter<'a, &'static Grob>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

pub struct GrobArray {
    grobs: RefCell<GrobVec>,
    ordered: Cell<bool>,
    this: Cell<Value>,
}

impl GrobArray {
    /// A new, empty, ordered array.
    pub fn new() -> &'static GrobArray {
        let value =
            Value::foreign(GrobArray { grobs: RefCell::new(Rc::default()), ordered: Cell::new(true), this: Cell::new(Value::FALSE) });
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
        uniquify(Rc::make_mut(&mut self.grobs.borrow_mut()));
    }

    pub fn clear(&self) {
        Rc::make_mut(&mut self.grobs.borrow_mut()).clear();
    }

    pub fn add(&self, x: &'static Grob) {
        Rc::make_mut(&mut self.grobs.borrow_mut()).push(x);
    }

    pub fn set_array(&self, src: &[&'static Grob]) {
        *self.grobs.borrow_mut() = Rc::new(src.to_vec());
    }

    /// A snapshot of the contents.  Prefer this for loops that call back
    /// into Scheme or otherwise might touch the array.
    pub fn array(&self) -> Vec<&'static Grob> {
        self.grobs.borrow().to_vec()
    }

    /// A snapshot of the contents that shares them with the array until
    /// either changes.
    pub fn shared(&self) -> GrobSet {
        GrobSet(Rc::clone(&self.grobs.borrow()))
    }

    /// Direct read access; must not be held while the array may change.
    pub fn array_reference(&self) -> Ref<'_, Vec<&'static Grob>> {
        Ref::map(self.grobs.borrow(), |v| &**v)
    }

    /// Direct write access; must not be held across calls that may read
    /// the array.
    pub fn array_reference_mut(&self) -> RefMut<'_, Vec<&'static Grob>> {
        RefMut::map(self.grobs.borrow_mut(), Rc::make_mut)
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

/// `ly_scm2link_array`, sharing the array's contents.
pub fn ly_scm2link_array_shared(x: Value) -> GrobSet {
    GrobArray::unsmob(x).map_or_else(GrobSet::default, GrobArray::shared)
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
            lilytub_scheme::sym!("out-of-range"),
            "",
            "Value out of range ~S to< ~S: ~S",
            Value::list(&[Value::int(0), Value::int(i64::from(u32::MAX)), v]),
            Value::list(&[v]),
        ),
        _ => error::scm_error(
            lilytub_scheme::sym!("wrong-type-arg"),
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
                lilytub_scheme::sym!("out-of-range"),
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
