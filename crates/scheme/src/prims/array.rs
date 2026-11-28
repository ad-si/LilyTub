//! Arrays: Guile's general n-dimensional arrays (`make-array` and friends),
//! including shared and typed arrays.
//!
//! As in Guile, vectors are rank-1 arrays, and `make-array` returns a plain
//! vector for a one-dimensional, zero-based, untyped array.  Every other
//! array is an [`Array`]: a view with bounds and strides onto a backing
//! vector, which `make-shared-array`, `transpose-array` and `array-cell-ref`
//! let several arrays share.  Strings and bytevectors are accepted as
//! rank-1 arrays where an array is read or written element by element.

use num_traits::ToPrimitive;

use crate::bytevector::{self, Bytevector};
use crate::error::{self, R};
use crate::eval::apply;
use crate::prims::proc_arg;
use crate::value::{Object, SString, V, Value, Vector, equal, intern};
use crate::{heap, number, prim};

// ---- element types ----------------------------------------------------------

/// The element type of an array: what `array-type` returns.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Elem {
    /// `#t`: any object.
    Any,
    Char,
    Bit,
    Vu8,
    U8,
    S8,
    U16,
    S16,
    U32,
    S32,
    U64,
    S64,
    F32,
    F64,
}

const ELEM_NAMES: [(Elem, &str); 13] = [
    (Elem::Char, "a"),
    (Elem::Bit, "b"),
    (Elem::Vu8, "vu8"),
    (Elem::U8, "u8"),
    (Elem::S8, "s8"),
    (Elem::U16, "u16"),
    (Elem::S16, "s16"),
    (Elem::U32, "u32"),
    (Elem::S32, "s32"),
    (Elem::U64, "u64"),
    (Elem::S64, "s64"),
    (Elem::F32, "f32"),
    (Elem::F64, "f64"),
];

impl Elem {
    fn arg(v: Value) -> R<Elem> {
        if v == Value::TRUE {
            return Ok(Elem::Any);
        }
        match v.symbol_name().and_then(|name| ELEM_NAMES.iter().find(|(_, n)| *n == name)) {
            Some((elem, _)) => Ok(*elem),
            None => error::wrong_type_expecting("make-generalized-vector", 1, "array type", v),
        }
    }

    /// The name used in the printed representation; empty for `#t`.
    fn name(self) -> &'static str {
        ELEM_NAMES.iter().find(|(elem, _)| *elem == self).map_or("", |(_, name)| name)
    }

    fn to_value(self) -> Value {
        if self == Elem::Any { Value::TRUE } else { intern(self.name()) }
    }

    fn int_range(self) -> Option<(i128, i128)> {
        let (bits, signed) = match self {
            Elem::U8 | Elem::Vu8 => (8, false),
            Elem::S8 => (8, true),
            Elem::U16 => (16, false),
            Elem::S16 => (16, true),
            Elem::U32 => (32, false),
            Elem::S32 => (32, true),
            Elem::U64 => (64, false),
            Elem::S64 => (64, true),
            _ => return None,
        };
        Some(if signed { (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1) } else { (0, (1i128 << bits) - 1) })
    }

    /// The representation of `v` as an element of this type.
    fn coerce(self, subr: &str, v: Value) -> R<Value> {
        match self {
            Elem::Any => Ok(v),
            Elem::Char if v.as_char().is_some() => Ok(v),
            Elem::Char => error::wrong_type_expecting(subr, 2, "character", v),
            Elem::Bit => Ok(Value::bool(v.is_true())),
            Elem::F32 | Elem::F64 => match number::to_f64(v) {
                Some(f) => Ok(Value::real(if self == Elem::F32 { f as f32 as f64 } else { f })),
                None => error::wrong_type_expecting(subr, 2, "real", v),
            },
            _ => {
                let (lo, hi) = self.int_range().expect("integer element type");
                let n = match v.view() {
                    V::Int(n) => Some(n as i128),
                    V::Big(b) => b.to_i128(),
                    _ => return error::wrong_type_expecting(subr, 2, "exact integer", v),
                };
                if n.is_some_and(|n| (lo..=hi).contains(&n)) { Ok(v) } else { error::out_of_range(subr, 2, v) }
            }
        }
    }

    /// The element a typed array holds when no fill value is given.
    fn zero(self) -> Value {
        match self {
            Elem::Any => Value::UNSPECIFIED,
            Elem::Char => Value::char('\0'),
            Elem::Bit => Value::FALSE,
            Elem::F32 | Elem::F64 => Value::real(0.0),
            _ => Value::fixnum(0),
        }
    }
}

// ---- array objects and views ------------------------------------------------

/// One dimension: inclusive index bounds and the storage stride.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Dim {
    lbnd: i64,
    ubnd: i64,
    inc: i64,
}

impl Dim {
    fn len(&self) -> i64 {
        self.ubnd - self.lbnd + 1
    }

    fn is_empty(&self) -> bool {
        self.ubnd < self.lbnd
    }
}

/// An array that is not simply a vector.
pub struct Array {
    /// The backing vector.
    store: Value,
    ty: Elem,
    /// Storage position of the element at the lower bounds.
    base: i64,
    dims: &'static [Dim],
    /// Whether this is a typed vector in the sense of SRFI-4 (`#f64(1.0 2.0)`)
    /// rather than a general array that happens to have rank 1.
    typed_vector: bool,
}

impl Array {
    fn vector(&self) -> &'static Vector {
        self.store.get::<Vector>().expect("array storage is a vector")
    }

    fn print_dim(&self, k: usize, pos: i64, out: &mut String, write: bool) {
        let d = self.dims[k];
        out.push('(');
        for i in 0..d.len() {
            if i > 0 {
                out.push(' ');
            }
            let pos = pos + i * d.inc;
            if k + 1 == self.dims.len() {
                crate::printer::print(self.vector().get(pos as usize), out, write);
            } else {
                self.print_dim(k + 1, pos, out, write);
            }
        }
        out.push(')');
    }
}

fn is_whole_vector(store: &Vector, base: i64, dims: &[Dim]) -> bool {
    matches!(dims, [d] if base == 0 && d.lbnd == 0 && d.inc == 1 && d.len() == store.len() as i64)
}

impl Object for Array {
    fn type_name(&self) -> &'static str {
        "array"
    }

    /// Guile's syntax: `#2((1 2) (3 4))`, `#2f64@1@0((1.0 ...) ...)`, ...
    fn print(&self, out: &mut String, write: bool) {
        if self.typed_vector && self.ty == Elem::Bit {
            out.push_str("#*");
            out.extend(self.vector().iter().map(|bit| if bit.is_true() { '1' } else { '0' }));
            return;
        }
        out.push('#');
        if !self.typed_vector {
            out.push_str(&self.dims.len().to_string());
        }
        out.push_str(self.ty.name());
        // Lengths are only printed where the contents do not show them: when
        // a non-empty dimension follows an empty one.
        let print_lbnds = self.dims.iter().any(|d| d.lbnd != 0);
        let first_empty = self.dims.iter().position(Dim::is_empty).unwrap_or(self.dims.len());
        let print_lens = self.dims.iter().skip(first_empty).any(|d| !d.is_empty());
        if print_lbnds || print_lens {
            for d in self.dims {
                if print_lbnds {
                    out.push('@');
                    out.push_str(&d.lbnd.to_string());
                }
                if print_lens {
                    out.push(':');
                    out.push_str(&d.len().to_string());
                }
            }
        }
        if self.dims.is_empty() {
            out.push('(');
            crate::printer::print(self.vector().get(self.base as usize), out, write);
            out.push(')');
        } else {
            self.print_dim(0, self.base, out, write);
        }
    }

    fn equal(&self, other: Value) -> bool {
        let Some(other) = other.downcast::<Array>() else { return false };
        let same_shape =
            self.dims.len() == other.dims.len() && self.dims.iter().zip(other.dims).all(|(d, e)| d.lbnd == e.lbnd && d.ubnd == e.ubnd);
        if self.ty != other.ty || !same_shape {
            return false;
        }
        let (a, b) = (View::of_array(self), View::of_array(other));
        let mut same = true;
        let compared = walk(&[&a, &b], vec![a.base, b.base], |pos, _| {
            same = same && equal(a.get(pos[0]), b.get(pos[1]));
            Ok(())
        });
        compared.is_ok() && same
    }
}

/// Where the elements of an array live.
#[derive(Clone, Copy)]
enum Store {
    Vector(&'static Vector),
    Str(&'static SString),
    Bytes(&'static Bytevector),
}

/// Uniform access to anything `array?` accepts.
struct View {
    store: Store,
    /// The array itself for vectors, strings and bytevectors; the backing
    /// vector for [`Array`] objects.
    root: Value,
    ty: Elem,
    base: i64,
    /// The single dimension of a vector, string or bytevector.
    own: [Dim; 1],
    dims: Option<&'static [Dim]>,
}

impl View {
    fn of(v: Value) -> Option<View> {
        let rank1 = |store: Store, ty: Elem, len: usize| {
            Some(View { store, root: v, ty, base: 0, own: [Dim { lbnd: 0, ubnd: len as i64 - 1, inc: 1 }], dims: None })
        };
        if let Some(vec) = v.get::<Vector>() {
            rank1(Store::Vector(vec), Elem::Any, vec.len())
        } else if let Some(array) = v.downcast::<Array>() {
            Some(View::of_array(array))
        } else if let Some(s) = v.get::<SString>() {
            rank1(Store::Str(s), Elem::Char, s.s.borrow().chars().count())
        } else if let Some(bv) = bytevector::as_bytevector(v) {
            rank1(Store::Bytes(bv), Elem::Vu8, bv.bytes.borrow().len())
        } else {
            None
        }
    }

    fn of_array(array: &Array) -> View {
        let unused = Dim { lbnd: 0, ubnd: -1, inc: 1 };
        View {
            store: Store::Vector(array.vector()),
            root: array.store,
            ty: array.ty,
            base: array.base,
            own: [unused],
            dims: Some(array.dims),
        }
    }

    fn arg(v: Value) -> R<View> {
        match View::of(v) {
            Some(view) => Ok(view),
            None => error::wrong_type_expecting("", 1, "array", v),
        }
    }

    fn dims(&self) -> &[Dim] {
        match self.dims {
            Some(dims) => dims,
            None => &self.own,
        }
    }

    /// Number of elements in the underlying storage.
    fn len(&self) -> usize {
        match self.store {
            Store::Vector(vec) => vec.len(),
            Store::Str(s) => s.s.borrow().chars().count(),
            Store::Bytes(bv) => bv.bytes.borrow().len(),
        }
    }

    /// The backing vector, for operations that create another view of it.
    fn shared_store(&self, subr: &str) -> R {
        match self.store {
            Store::Vector(_) => Ok(self.root),
            _ => error::wrong_type_expecting(subr, 1, "array backed by a vector", self.root),
        }
    }

    fn get(&self, pos: i64) -> Value {
        let pos = pos as usize;
        match self.store {
            Store::Vector(vec) => vec.get(pos),
            Store::Str(s) => s.s.borrow().chars().nth(pos).map_or(Value::UNSPECIFIED, Value::char),
            Store::Bytes(bv) => Value::int(bv.bytes.borrow()[pos] as i64),
        }
    }

    fn set(&self, subr: &str, pos: i64, v: Value) -> R<()> {
        let v = self.ty.coerce(subr, v)?;
        let pos = pos as usize;
        match self.store {
            Store::Vector(vec) => vec.set(pos, v),
            Store::Str(s) => {
                let c = v.as_char().expect("coerced to a character");
                let replaced: String = s.s.borrow().chars().enumerate().map(|(i, old)| if i == pos { c } else { old }).collect();
                *s.s.borrow_mut() = replaced.into();
            }
            Store::Bytes(bv) => bv.bytes.borrow_mut()[pos] = v.as_fixnum().expect("coerced to a byte") as u8,
        }
        Ok(())
    }

    /// Storage position of the element at `indices`.
    fn position(&self, indices: &[Value]) -> R<i64> {
        let dims = self.dims();
        if indices.len() != dims.len() {
            return error::misc("", "wrong number of indices, expecting ~A", &[Value::int(dims.len() as i64)]);
        }
        let mut pos = self.base;
        for (d, &index) in dims.iter().zip(indices) {
            pos += (index_arg(d, index)? - d.lbnd) * d.inc;
        }
        Ok(pos)
    }

    /// The contents as nested lists, from dimension `k` on.
    fn to_list(&self, k: usize, pos: i64) -> Value {
        let Some(d) = self.dims().get(k) else { return self.get(pos) };
        (0..d.len()).rev().fold(Value::NIL, |acc, i| Value::cons(self.to_list(k + 1, pos + i * d.inc), acc))
    }
}

/// An index into dimension `d`.
fn index_arg(d: &Dim, index: Value) -> R<i64> {
    match index.as_fixnum() {
        Some(i) if (d.lbnd..=d.ubnd).contains(&i) => Ok(i),
        Some(_) => error::scm_error(
            crate::sym!("out-of-range"),
            "",
            "Value out of range ~S to ~S: ~S",
            Value::list(&[Value::int(d.lbnd), Value::int(d.ubnd), index]),
            Value::list(&[index]),
        ),
        None => error::wrong_type_expecting("", 1, "exact integer", index),
    }
}

/// Visits the elements of `views[0]` in row-major order.  `f` receives the
/// storage position of the current element in every view, and its indices.
/// `start` holds the position of the first element in every view; for more
/// than one view it comes from [`conform`].
fn walk(views: &[&View], start: Vec<i64>, mut f: impl FnMut(&[i64], &[i64]) -> R<()>) -> R<()> {
    let dims = views[0].dims();
    if dims.iter().any(Dim::is_empty) {
        return Ok(());
    }
    let mut indices: Vec<i64> = dims.iter().map(|d| d.lbnd).collect();
    let mut pos = start;
    loop {
        f(&pos, &indices)?;
        // Advance like an odometer, the last index fastest.
        let mut k = dims.len();
        loop {
            if k == 0 {
                return Ok(());
            }
            k -= 1;
            if indices[k] < dims[k].ubnd {
                indices[k] += 1;
                for (p, v) in pos.iter_mut().zip(views) {
                    *p += v.dims()[k].inc;
                }
                break;
            }
            indices[k] = dims[k].lbnd;
            for (p, v) in pos.iter_mut().zip(views) {
                *p -= v.dims()[k].inc * (dims[k].len() - 1);
            }
        }
    }
}

/// An argument of an `array-map!`-like operation after the first array.
/// Guile reports a non-array as a shape mismatch unless the first array has
/// rank 1.
fn other_arg(subr: &str, first: &View, first_value: Value, v: Value) -> R<View> {
    match View::of(v) {
        Some(view) => Ok(view),
        None if first.dims().len() == 1 => View::arg(v),
        None => error::misc(subr, "array shape mismatch: ~S", &[first_value]),
    }
}

/// [`walk`] over a single array.
fn walk_one(view: &View, mut f: impl FnMut(i64, &[i64]) -> R<()>) -> R<()> {
    walk(&[view], vec![view.base], |pos, indices| f(pos[0], indices))
}

/// Checks that the arrays of an `array-map!`-like operation fit together,
/// and returns where [`walk`] starts in each of them.
///
/// This reproduces Guile's `scm_ramapc`.  Arrays of equal shape are simply
/// matched element by element.  Otherwise the other arrays must have the
/// rank of the first and, in general, cover its bounds, but Guile treats
/// the trailing axes along which the arrays are laid out contiguously as
/// one long axis that is matched by offset from each array's own lower
/// bound, not by index.  With `a` of shape `((1 2) (1 2))` and a 3x3 array
/// `b`, `(array-copy! a b)` therefore fills rows 1 to 2, but columns 0 to 1.
fn conform(subr: &str, views: &[&View], first: Value) -> R<Vec<i64>> {
    let mismatch = || error::misc(subr, "array shape mismatch: ~S", &[first]);
    let dims = views[0].dims();
    let rank = dims.len();
    // Axes from `roll` on are "unrolled" into one.
    let mut roll = rank.saturating_sub(1);
    let mut inc = dims.last().map_or(0, |d| d.inc);
    while roll > 0 {
        inc *= dims[roll].len();
        if inc != dims[roll - 1].inc {
            break;
        }
        roll -= 1;
    }
    for other in &views[1..] {
        let other = other.dims();
        if other.len() != rank {
            return mismatch();
        }
        let mut inc = other.last().map_or(0, |d| d.inc);
        let mut k = rank.saturating_sub(1);
        while k > roll {
            inc *= dims[k].len();
            if inc != other[k - 1].inc {
                roll = k;
                break;
            }
            k -= 1;
        }
        if dims.iter().zip(other).take(roll + 1).any(|(d0, d)| d0.lbnd < d.lbnd || d0.ubnd > d.ubnd) {
            return mismatch();
        }
    }
    let mut start = Vec::with_capacity(views.len());
    for view in views {
        let (mut pos, mut min, mut max) = (view.base, 0, 0);
        for (k, (d0, d)) in dims.iter().zip(view.dims()).enumerate() {
            if k < roll {
                pos += (d0.lbnd - d.lbnd) * d.inc;
            }
            let extent = (d0.len() - 1) * d.inc;
            min += extent.min(0);
            max += extent.max(0);
        }
        // Guile does not check the bounds of the unrolled axes.  Do not read
        // outside the array where it would.
        if !dims.iter().any(Dim::is_empty) && (pos + min < 0 || pos + max >= view.len() as i64) {
            return mismatch();
        }
        start.push(pos);
    }
    Ok(start)
}

/// Wraps a view of `store` as a Scheme value.  An untyped view of the whole
/// of a vector is that vector.
fn make(store: Value, ty: Elem, base: i64, dims: &[Dim]) -> Value {
    let vector = store.get::<Vector>().expect("array storage is a vector");
    if ty == Elem::Any && is_whole_vector(vector, base, dims) {
        return store;
    }
    let typed_vector = is_whole_vector(vector, base, dims);
    Value::foreign(Array { store, ty, base, dims: heap::alloc_slice(dims), typed_vector })
}

/// A new array with the given contents in row-major order.  One-dimensional,
/// zero-based character arrays are strings.
fn make_new(items: Vec<Value>, ty: Elem, dims: &[Dim]) -> Value {
    if ty == Elem::Char && matches!(dims, [d] if d.lbnd == 0) {
        return Value::string(items.iter().filter_map(|c| c.as_char()).collect());
    }
    make(Value::vector(items), ty, 0, dims)
}

/// Sets the strides of freshly allocated dimensions; returns the number of
/// elements.
fn lay_out(dims: &mut [Dim]) -> R<usize> {
    const MAX_ELEMENTS: i64 = 1 << 40;
    let mut size: i64 = 1;
    for d in dims.iter_mut().rev() {
        d.inc = size;
        size = match size.checked_mul(d.len()).filter(|size| *size <= MAX_ELEMENTS) {
            Some(size) => size,
            None => return error::misc("", "array too large", &[]),
        };
    }
    Ok(size as usize)
}

/// Dimension specifications as `make-array` takes them: a length, or a list
/// `(lower upper)` of inclusive bounds.
fn bounds_arg(specs: &[Value]) -> R<Vec<Dim>> {
    let integer = |v: Value| match v.as_fixnum() {
        Some(n) => Ok(n),
        None => error::wrong_type_expecting("", 1, "exact integer", v),
    };
    let mut dims = Vec::with_capacity(specs.len());
    for &spec in specs {
        let (lbnd, ubnd) = if number::is_number(spec) {
            let n = integer(spec)?;
            if n < 0 {
                return error::misc("", "negative array dimension ~a", &[spec]);
            }
            (0, n - 1)
        } else {
            let bounds = match spec.list_to_vec().as_deref() {
                Some(&[lo, hi]) => Some((integer(lo)?, integer(hi)?)),
                _ => None,
            };
            match bounds.filter(|(lo, hi)| *hi >= lo - 1) {
                Some(bounds) => bounds,
                None => return error::misc("", "bad array bound ~a", &[spec]),
            }
        };
        dims.push(Dim { lbnd, ubnd, inc: 1 });
    }
    Ok(dims)
}

fn make_array(subr: &str, ty: Elem, fill: Value, specs: &[Value]) -> R {
    let mut dims = bounds_arg(specs)?;
    let size = lay_out(&mut dims)?;
    let fill = if fill.is_unspecified() { ty.zero() } else { ty.coerce(subr, fill)? };
    Ok(make_new(vec![fill; size], ty, &dims))
}

/// `list->typed-array`.  `shape` is the rank, or a list with a lower bound
/// or a `(lower upper)` pair for every dimension; `contents` holds the
/// elements as nested lists.  This is also what the reader needs to build
/// array literals such as `#2((1 2) (3 4))` or `#1@1(a b c)`.
pub fn list_to_typed_array(ty: Value, shape: Value, contents: Value) -> R {
    const SUBR: &str = "list->typed-array";
    let ty = Elem::arg(ty)?;
    let length = |row: Value| match row.list_len() {
        Some(n) => Ok(n as i64),
        None => error::wrong_type("length", 1, row),
    };
    let mut specs = Vec::new();
    let mut row = contents;
    if number::is_number(shape) {
        let Some(rank) = shape.as_fixnum().filter(|rank| *rank >= 0) else { return error::out_of_range(SUBR, 2, shape) };
        for k in (0..rank).rev() {
            specs.push(Value::int(length(row)?));
            if k > 0 && !row.is_nil() {
                row = row.car()?;
            }
        }
    } else {
        let Some(lower_bounds) = shape.list_to_vec().filter(|bounds| !bounds.is_empty()) else { return error::wrong_type(SUBR, 2, shape) };
        for (k, &lbnd) in lower_bounds.iter().enumerate() {
            specs.push(match lbnd.as_fixnum() {
                Some(lo) => Value::list(&[lbnd, Value::int(lo + length(row)? - 1)]),
                None => lbnd,
            });
            if k + 1 < lower_bounds.len() {
                row = row.car()?;
            }
        }
    }
    let mut dims = bounds_arg(&specs)?;
    let mut items = vec![Value::UNSPECIFIED; lay_out(&mut dims)?];
    fill_from_list(ty, &dims, 0, 0, contents, &mut items)?;
    Ok(make_new(items, ty, &dims))
}

fn fill_from_list(ty: Elem, dims: &[Dim], k: usize, mut pos: i64, contents: Value, items: &mut [Value]) -> R<()> {
    let Some(d) = dims.get(k) else {
        items[pos as usize] = ty.coerce("list->typed-array", contents)?;
        return Ok(());
    };
    let mut missing = d.len();
    let mut cur = contents;
    while missing > 0
        && let Some(p) = cur.as_pair()
    {
        fill_from_list(ty, dims, k + 1, pos, p.car(), items)?;
        pos += d.inc;
        cur = p.cdr();
        missing -= 1;
    }
    let message = if !cur.is_nil() {
        "too many elements for array dimension ~a, want ~a"
    } else if missing != 0 {
        "too few elements for array dimension ~a, need ~a"
    } else {
        return Ok(());
    };
    error::misc("", message, &[Value::int(k as i64), Value::int(d.len())])
}

/// Elements of `views` at the given storage positions, as procedure arguments.
fn elements(views: &[&View], pos: &[i64], args: &mut Vec<Value>) {
    args.clear();
    args.extend(views.iter().zip(pos).map(|(view, &p)| view.get(p)));
}

// ---- primitives -------------------------------------------------------------

pub(crate) fn init() {
    prim!("array?", 1, 0, false, |a| Ok(Value::bool(View::of(a[0]).is_some())));
    prim!("make-array", 1, 0, true, |a| make_array("make-array", Elem::Any, a[0], &a[1..]));
    prim!("make-typed-array", 2, 0, true, |a| make_array("make-typed-array", Elem::arg(a[0])?, a[1], &a[2..]));
    prim!("list->array", 2, 0, false, |a| list_to_typed_array(Value::TRUE, a[0], a[1]));
    prim!("list->typed-array", 3, 0, false, |a| list_to_typed_array(a[0], a[1], a[2]));
    prim!("array-rank", 1, 0, false, |a| Ok(Value::int(View::arg(a[0])?.dims().len() as i64)));
    prim!("array-type", 1, 0, false, |a| Ok(View::arg(a[0])?.ty.to_value()));
    prim!("array-length", 1, 0, false, |a| match View::arg(a[0])?.dims().first() {
        Some(d) => Ok(Value::int(d.len())),
        None => error::wrong_type_expecting("", 1, "array of nonzero rank", a[0]),
    });
    prim!("array-dimensions", 1, 0, false, |a| {
        let view = View::arg(a[0])?;
        let dimension = |d: &Dim| if d.lbnd == 0 { Value::int(d.len()) } else { Value::list(&[Value::int(d.lbnd), Value::int(d.ubnd)]) };
        Ok(Value::list_from_iter(view.dims().iter().map(dimension)))
    });
    prim!("array-shape", 1, 0, false, |a| {
        let view = View::arg(a[0])?;
        Ok(Value::list_from_iter(view.dims().iter().map(|d| Value::list(&[Value::int(d.lbnd), Value::int(d.ubnd)]))))
    });
    prim!("array-ref", 1, 0, true, |a| {
        // Fast path: indexing a vector.
        if let (Some(vec), &[_, index]) = (a[0].get::<Vector>(), a)
            && let Some(i) = index.as_fixnum().filter(|i| (0..vec.len() as i64).contains(i))
        {
            return Ok(vec.get(i as usize));
        }
        // Fast path: an array backed by a vector, with the right number of
        // indices.
        if let Some(array) = a[0].downcast::<Array>()
            && array.dims.len() == a.len() - 1
        {
            let mut pos = array.base;
            for (d, &index) in array.dims.iter().zip(&a[1..]) {
                pos += (index_arg(d, index)? - d.lbnd) * d.inc;
            }
            return Ok(array.vector().get(pos as usize));
        }
        let view = View::arg(a[0])?;
        Ok(view.get(view.position(&a[1..])?))
    });
    prim!("array-set!", 2, 0, true, |a| {
        if let (Some(vec), &[_, value, index]) = (a[0].get::<Vector>(), a)
            && let Some(i) = index.as_fixnum().filter(|i| (0..vec.len() as i64).contains(i))
        {
            vec.set(i as usize, value);
            return Ok(Value::UNSPECIFIED);
        }
        let view = View::arg(a[0])?;
        view.set("array-set!", view.position(&a[2..])?, a[1])?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("array-in-bounds?", 1, 0, true, |a| {
        let view = View::arg(a[0])?;
        let (dims, indices) = (view.dims(), &a[1..]);
        // Like Guile, ignore surplus indices.
        if indices.len() < dims.len() {
            return error::wrong_num_args(Value::str("array-in-bounds?"));
        }
        let mut inside = true;
        for (d, &index) in dims.iter().zip(indices) {
            match index.as_fixnum() {
                Some(i) => inside &= (d.lbnd..=d.ubnd).contains(&i),
                None => return error::wrong_type_expecting("", 1, "exact integer", index),
            }
        }
        Ok(Value::bool(inside))
    });
    prim!("array->list", 1, 0, false, |a| {
        let view = View::arg(a[0])?;
        Ok(view.to_list(0, view.base))
    });
    prim!("array-fill!", 2, 0, false, |a| {
        let view = View::arg(a[0])?;
        walk_one(&view, |pos, _| view.set("array-fill!", pos, a[1]))?;
        Ok(Value::UNSPECIFIED)
    });
    // (array-copy! src dst)
    prim!("array-copy!", 2, 0, false, |a| {
        let src = View::arg(a[0])?;
        let dst = other_arg("array-copy!", &src, a[0], a[1])?;
        let views = [&src, &dst];
        walk(&views, conform("array-copy!", &views, a[0])?, |pos, _| dst.set("array-copy!", pos[1], src.get(pos[0])))?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("array-copy", 1, 0, false, |a| {
        let view = View::arg(a[0])?;
        let mut dims = view.dims().to_vec();
        let mut items = Vec::with_capacity(lay_out(&mut dims)?);
        walk_one(&view, |pos, _| {
            items.push(view.get(pos));
            Ok(())
        })?;
        Ok(make_new(items, view.ty, &dims))
    });
    // (array-map! dst proc src ...)
    prim!("array-map!", 2, 0, true, |a| {
        let dst = View::arg(a[0])?;
        let proc = proc_arg("array-map!", 2, a[1])?;
        let sources = a[2..].iter().map(|&v| other_arg("array-map!", &dst, a[0], v)).collect::<R<Vec<_>>>()?;
        let views: Vec<&View> = std::iter::once(&dst).chain(&sources).collect();
        let mut args = Vec::with_capacity(sources.len());
        walk(&views, conform("array-map!", &views, a[0])?, |pos, _| {
            elements(&views[1..], &pos[1..], &mut args);
            dst.set("array-map!", pos[0], apply(proc, &args)?)
        })?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("array-for-each", 2, 0, true, |a| {
        let proc = proc_arg("array-for-each", 1, a[0])?;
        let first = View::arg(a[1])?;
        let others = a[2..].iter().map(|&v| other_arg("array-for-each", &first, a[1], v)).collect::<R<Vec<_>>>()?;
        let views: Vec<&View> = std::iter::once(&first).chain(&others).collect();
        let mut args = Vec::with_capacity(views.len());
        walk(&views, conform("array-for-each", &views, a[1])?, |pos, _| {
            elements(&views, pos, &mut args);
            apply(proc, &args).map(|_| ())
        })?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("array-index-map!", 2, 0, false, |a| {
        let view = View::arg(a[0])?;
        let proc = proc_arg("array-index-map!", 2, a[1])?;
        let mut args = Vec::with_capacity(view.dims().len());
        walk_one(&view, |pos, indices| {
            args.clear();
            args.extend(indices.iter().map(|&i| Value::int(i)));
            view.set("array-index-map!", pos, apply(proc, &args)?)
        })?;
        Ok(Value::UNSPECIFIED)
    });
    // With fewer indices than dimensions, the result is a shared sub-array.
    prim!("array-cell-ref", 1, 0, true, |a| {
        let view = View::arg(a[0])?;
        let (dims, indices) = (view.dims(), &a[1..]);
        if indices.len() > dims.len() {
            let rank = Value::int(dims.len() as i64);
            return error::misc("array-cell-ref", "too many indices ~a for rank ~a", &[Value::list(indices), rank]);
        }
        if indices.is_empty() {
            return Ok(a[0]);
        }
        let mut pos = view.base;
        for (d, &index) in dims.iter().zip(indices) {
            pos += (index_arg(d, index)? - d.lbnd) * d.inc;
        }
        if indices.len() == dims.len() {
            return Ok(view.get(pos));
        }
        let store = view.shared_store("array-cell-ref")?;
        let dims = heap::alloc_slice(&dims[indices.len()..]);
        Ok(Value::foreign(Array { store, ty: view.ty, base: pos, dims, typed_vector: false }))
    });
    // (make-shared-array old mapfunc bound ...): the element of the new array
    // at some indices is the element of `old` at `(mapfunc index ...)`, which
    // must be an affine function.
    prim!("make-shared-array", 2, 0, true, |a| {
        const SUBR: &str = "make-shared-array";
        let old = View::arg(a[0])?;
        let mapfunc = proc_arg(SUBR, 2, a[1])?;
        let store = old.shared_store(SUBR)?;
        let mut dims = bounds_arg(&a[2..])?;
        if dims.iter().any(Dim::is_empty) {
            // An empty array has no elements to share.
            if dims.len() == 1 {
                dims[0] = Dim { lbnd: 0, ubnd: -1, inc: 1 };
            }
            lay_out(&mut dims)?;
            return Ok(make(Value::vector(Vec::new()), old.ty, 0, &dims));
        }
        let position = |indices: &[Value]| old.position(&apply(mapfunc, indices)?.list_to_vec().unwrap_or_default());
        let mut indices: Vec<Value> = dims.iter().map(|d| Value::int(d.lbnd)).collect();
        let base = position(&indices)?;
        // The stride of a dimension is how far one step along it moves in `old`.
        let (mut pos, mut min, mut max) = (base, base, base);
        for (k, d) in dims.iter_mut().enumerate() {
            if d.ubnd > d.lbnd {
                indices[k] = Value::int(d.lbnd + 1);
                d.inc = position(&indices)? - pos;
                pos += d.inc;
                let extent = (d.ubnd - d.lbnd) * d.inc;
                min += extent.min(0);
                max += extent.max(0);
            } else {
                d.inc = max - min + 1;
            }
        }
        let (mut old_min, mut old_max) = (old.base, old.base);
        for d in old.dims() {
            let extent = (d.ubnd - d.lbnd) * d.inc;
            old_min += extent.min(0);
            old_max += extent.max(0);
        }
        if min < old_min || max > old_max {
            return error::misc(SUBR, "mapping out of range", &[]);
        }
        Ok(make(store, old.ty, base, &dims))
    });
    // (transpose-array array dim ...): dimension k of `array` becomes
    // dimension `dim[k]` of the result; equal `dim`s select a diagonal.
    prim!("transpose-array", 1, 0, true, |a| {
        const SUBR: &str = "transpose-array";
        let view = View::arg(a[0])?;
        let (dims, axes) = (view.dims(), &a[1..]);
        let rank = dims.len();
        if axes.len() != rank {
            return error::wrong_num_args(Value::str(SUBR));
        }
        // Too large an axis leaves a gap, which is reported below.
        let max_axis = if rank < 2 { 0 } else { rank as i64 };
        let axis = |v: Value| match v.as_fixnum() {
            Some(i) if (0..=max_axis).contains(&i) => Ok(i as usize),
            Some(_) => error::out_of_range(SUBR, 2, v),
            None => error::wrong_type_expecting("", 1, "exact integer", v),
        };
        let axes = axes.iter().map(|&v| axis(v)).collect::<R<Vec<_>>>()?;
        if rank < 2 {
            return Ok(a[0]);
        }
        let mut result = vec![Dim { lbnd: 0, ubnd: -1, inc: 0 }; axes.iter().max().map_or(0, |max| max + 1)];
        let mut unset = result.len();
        let mut base = view.base;
        for (&s, &axis) in dims.iter().zip(&axes).rev() {
            let r = &mut result[axis];
            if r.is_empty() {
                *r = s;
                unset -= 1;
            } else {
                r.ubnd = r.ubnd.min(s.ubnd);
                if r.lbnd < s.lbnd {
                    base += (s.lbnd - r.lbnd) * r.inc;
                    r.lbnd = s.lbnd;
                }
                r.inc += s.inc;
            }
        }
        if unset > 0 {
            return error::misc(SUBR, "bad argument list", &[]);
        }
        let dims = heap::alloc_slice(&result);
        Ok(Value::foreign(Array { store: view.shared_store(SUBR)?, ty: view.ty, base, dims, typed_vector: false }))
    });
}
