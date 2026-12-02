//! Core value representation.
//!
//! A [`Value`] is one tagged machine word:
//!
//! ```text
//! ...xxx1   fixnum (63-bit signed)
//! ...x000   pointer to a headered heap object
//! ...x010   pointer to a pair (no header)
//! ...x100   immediate; bits 3..8 select the kind, the rest is payload
//! ```
//!
//! All unsafe pointer handling is confined to this module and `heap`.

use std::any::TypeId;
use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::num::NonZeroU64;
use std::rc::Rc;

use num_bigint::BigInt;
use num_rational::BigRational;
use rustc_hash::FxHashMap;

use crate::compile::Lambda;
use crate::error::{self, R};
use crate::heap;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct Value(NonZeroU64, PhantomData<*const ()>);

const TAG_MASK: u64 = 0b111;
const TAG_OBJ: u64 = 0b000;
const TAG_PAIR: u64 = 0b010;
const TAG_IMM: u64 = 0b100;

const IMM_FALSE: u64 = 0;
const IMM_TRUE: u64 = 1;
const IMM_NIL: u64 = 2;
const IMM_UNSPECIFIED: u64 = 3;
const IMM_UNDEFINED: u64 = 4;
const IMM_EOF: u64 = 5;
const IMM_CHAR: u64 = 6;
const IMM_TAILCALL: u64 = 7;

pub const FIXNUM_MAX: i64 = (1 << 62) - 1;
pub const FIXNUM_MIN: i64 = -(1 << 62);

const fn imm(kind: u64, payload: u64) -> Value {
    // SAFETY: the tag bits make the word non-zero.
    Value(unsafe { NonZeroU64::new_unchecked(TAG_IMM | (kind << 3) | (payload << 8)) }, PhantomData)
}

/// Type tag stored in the header of non-pair heap objects.
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tag {
    Symbol = 1,
    Str,
    Flonum,
    Bignum,
    Ratio,
    Complex,
    Vector,
    Closure,
    Primitive,
    Variable,
    Keyword,
    Values,
    Foreign,
}

#[repr(C)]
struct Header {
    tag: Tag,
    _align: [u64; 0],
}

#[repr(C)]
struct Obj<T> {
    hdr: Header,
    data: T,
}

/// Built-in heap types with a dedicated tag.
pub trait Heap: Sized + 'static {
    const TAG: Tag;
}

macro_rules! heap_type {
    ($t:ty, $tag:ident) => {
        impl Heap for $t {
            const TAG: Tag = Tag::$tag;
        }
    };
}

#[repr(C, align(8))]
pub struct Pair {
    car: Cell<Value>,
    cdr: Cell<Value>,
}

impl Pair {
    #[inline]
    pub fn car(&self) -> Value {
        self.car.get()
    }
    #[inline]
    pub fn cdr(&self) -> Value {
        self.cdr.get()
    }
    #[inline]
    pub fn set_car(&self, v: Value) {
        self.car.set(v)
    }
    #[inline]
    pub fn set_cdr(&self, v: Value) {
        self.cdr.set(v)
    }
}

pub struct Symbol {
    pub name: &'static str,
    pub interned: bool,
}
heap_type!(Symbol, Symbol);

pub struct Keyword {
    pub symbol: Value,
}
heap_type!(Keyword, Keyword);

pub struct SString {
    pub s: RefCell<Text>,
}

/// The characters of a string.  A large substring shares the buffer of
/// the string it was taken from until either is modified: strings are
/// never freed, so copying, say, a whole font file for each glyph that is
/// looked up in it adds up (`svg-defs` in `output-svg.scm` does that).
pub enum Text {
    Owned(String),
    /// `ascii`: whether all of `buf` is ASCII, so that character and byte
    /// offsets coincide without scanning the text again.
    Shared {
        buf: Rc<str>,
        start: usize,
        end: usize,
        ascii: bool,
    },
}

impl Text {
    /// Like `str::is_ascii`, but without scanning a text that shares an
    /// ASCII buffer.
    pub fn is_ascii(&self) -> bool {
        match self {
            Text::Shared { ascii: true, .. } => true,
            _ => str::is_ascii(self),
        }
    }

    /// The text, for modifying it; a shared buffer is copied first.
    pub fn to_mut(&mut self) -> &mut String {
        if let Text::Shared { buf, start, end, .. } = self {
            *self = Text::Owned(buf[*start..*end].to_owned());
        }
        match self {
            Text::Owned(s) => s,
            Text::Shared { .. } => unreachable!("unshared above"),
        }
    }

    /// The bytes `start..end` (on character boundaries) as a text that
    /// shares this one's buffer.
    pub fn share(&mut self, start: usize, end: usize) -> Text {
        if let Text::Owned(s) = self {
            let len = s.len();
            let ascii = s.is_ascii();
            *self = Text::Shared { buf: Rc::from(std::mem::take(s)), start: 0, end: len, ascii };
        }
        match self {
            Text::Shared { buf, start: base, ascii, .. } => {
                Text::Shared { buf: buf.clone(), start: *base + start, end: *base + end, ascii: *ascii }
            }
            Text::Owned(_) => unreachable!("shared above"),
        }
    }
}

impl std::ops::Deref for Text {
    type Target = str;
    fn deref(&self) -> &str {
        match self {
            Text::Owned(s) => s,
            Text::Shared { buf, start, end, .. } => &buf[*start..*end],
        }
    }
}

impl PartialEq for Text {
    fn eq(&self, other: &Text) -> bool {
        **self == **other
    }
}

impl From<String> for Text {
    fn from(s: String) -> Text {
        Text::Owned(s)
    }
}

impl std::fmt::Display for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self)
    }
}

impl std::fmt::Debug for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&**self, f)
    }
}
heap_type!(SString, Str);

pub struct Flonum(pub f64);
heap_type!(Flonum, Flonum);

pub struct Bignum(pub BigInt);
heap_type!(Bignum, Bignum);

pub struct Ratio(pub BigRational);
heap_type!(Ratio, Ratio);

pub struct Complex {
    pub re: f64,
    pub im: f64,
}
heap_type!(Complex, Complex);

pub struct Vector {
    pub items: Box<[Cell<Value>]>,
}
heap_type!(Vector, Vector);

impl Vector {
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub fn get(&self, i: usize) -> Value {
        self.items[i].get()
    }
    pub fn set(&self, i: usize, v: Value) {
        self.items[i].set(v)
    }
    pub fn iter(&self) -> impl Iterator<Item = Value> + '_ {
        self.items.iter().map(Cell::get)
    }
    pub fn to_vec(&self) -> Vec<Value> {
        self.iter().collect()
    }
}

/// A mutable cell: module variables and boxed lexical variables.
pub struct Variable {
    pub value: Cell<Value>,
}
heap_type!(Variable, Variable);

pub struct Values {
    pub vals: &'static [Value],
}
heap_type!(Values, Values);

pub type PrimFn = fn(&[Value]) -> R;

pub struct Primitive {
    pub name: &'static str,
    pub func: PrimFn,
    pub req: u16,
    pub opt: u16,
    pub rest: bool,
    pub props: Cell<Value>,
}
heap_type!(Primitive, Primitive);

/// A procedure made by `lambda`: its code and the values it captured.
/// Closures are the most numerous objects in Scheme-heavy code and are
/// never freed, so they are kept small: the number of captures is the
/// code's, and procedure properties live in a side table
/// (`prims::control`).
pub struct Closure {
    pub code: &'static Lambda,
    captures: std::ptr::NonNull<Value>,
}

impl Closure {
    /// `captures` must hold one value for each capture of `code`.
    pub fn new(code: &'static Lambda, captures: &'static [Value]) -> Closure {
        assert_eq!(captures.len(), code.captures.get().len(), "captures of a closure");
        let captures = if captures.is_empty() { std::ptr::NonNull::dangling() } else { std::ptr::NonNull::from(&captures[0]) };
        Closure { code, captures }
    }

    pub fn captures(&self) -> &'static [Value] {
        // SAFETY: `new` checked that the arena slice the pointer comes
        // from has this length (the code's captures are fixed once it is
        // compiled, which is before any closure of it exists); arena
        // memory is never freed or moved.
        unsafe { std::slice::from_raw_parts(self.captures.as_ptr(), self.code.captures.get().len()) }
    }
}
heap_type!(Closure, Closure);

/// Rust-defined object types ("smobs" in Guile terms).
pub trait Object: 'static {
    /// Name used by the default printer: `#<name>`.
    fn type_name(&self) -> &'static str;

    /// Prints the object; `write` distinguishes `write` from `display`.
    fn print(&self, out: &mut String, write: bool) {
        let _ = write;
        out.push_str("#<");
        out.push_str(self.type_name());
        out.push('>');
    }

    /// `equal?` on two objects of this type that are not `eq?`.
    fn equal(&self, other: Value) -> bool {
        let _ = other;
        false
    }

    /// Applies the object as a procedure; `None` if it is not applicable.
    fn apply(&self, this: Value, args: &[Value]) -> Option<R> {
        let _ = (this, args);
        None
    }

    /// Whether `procedure?` holds.
    fn is_procedure(&self) -> bool {
        false
    }
}

struct ForeignVTable {
    type_id: TypeId,
    as_dyn: unsafe fn(*const u8) -> &'static dyn Object,
}

#[repr(C)]
struct ForeignObj<T> {
    hdr: Header,
    vt: &'static ForeignVTable,
    value: T,
}

struct VtFor<T>(PhantomData<T>);

impl<T: Object> VtFor<T> {
    const VT: ForeignVTable = ForeignVTable { type_id: TypeId::of::<T>(), as_dyn: foreign_as_dyn::<T> };
}

/// # Safety
/// `p` must point to a live `ForeignObj<T>`.
unsafe fn foreign_as_dyn<T: Object>(p: *const u8) -> &'static dyn Object {
    unsafe { &(*(p as *const ForeignObj<T>)).value }
}

/// Decoded view of a value, for pattern matching.
#[derive(Clone, Copy)]
pub enum V {
    Int(i64),
    Bool(bool),
    Nil,
    Unspecified,
    Undefined,
    Eof,
    Char(char),
    Pair(&'static Pair),
    Sym(&'static Symbol),
    Keyword(&'static Keyword),
    Str(&'static SString),
    Real(f64),
    Big(&'static BigInt),
    Ratio(&'static BigRational),
    Complex(&'static Complex),
    Vector(&'static Vector),
    Closure(&'static Closure),
    Prim(&'static Primitive),
    Variable(&'static Variable),
    Values(&'static Values),
    Foreign(&'static dyn Object),
}

impl Value {
    pub const FALSE: Value = imm(IMM_FALSE, 0);
    pub const TRUE: Value = imm(IMM_TRUE, 0);
    pub const NIL: Value = imm(IMM_NIL, 0);
    pub const UNSPECIFIED: Value = imm(IMM_UNSPECIFIED, 0);
    /// Marks unbound variables and omitted optional arguments.
    pub const UNDEFINED: Value = imm(IMM_UNDEFINED, 0);
    pub const EOF: Value = imm(IMM_EOF, 0);
    /// Returned by the evaluator to request a pending tail call.
    pub(crate) const TAILCALL: Value = imm(IMM_TAILCALL, 0);

    #[inline]
    pub const fn bits(self) -> u64 {
        self.0.get()
    }

    #[inline]
    fn from_ptr<T>(p: &'static T, tag: u64) -> Value {
        let addr = p as *const T as u64;
        debug_assert!(addr & TAG_MASK == 0 && addr != 0);
        // SAFETY: references are never null.
        Value(unsafe { NonZeroU64::new_unchecked(addr | tag) }, PhantomData)
    }

    // ---- constructors ----------------------------------------------------

    #[inline]
    pub const fn fixnum(n: i64) -> Value {
        debug_assert!(n >= FIXNUM_MIN && n <= FIXNUM_MAX);
        // SAFETY: the low bit is set.
        Value(unsafe { NonZeroU64::new_unchecked(((n as u64) << 1) | 1) }, PhantomData)
    }

    #[inline]
    pub fn int(n: i64) -> Value {
        if (FIXNUM_MIN..=FIXNUM_MAX).contains(&n) { Value::fixnum(n) } else { Value::alloc(Bignum(BigInt::from(n))) }
    }

    #[inline]
    pub const fn bool(b: bool) -> Value {
        if b { Value::TRUE } else { Value::FALSE }
    }

    #[inline]
    pub const fn char(c: char) -> Value {
        imm(IMM_CHAR, c as u64)
    }

    #[inline]
    pub fn real(f: f64) -> Value {
        Value::alloc(Flonum(f))
    }

    #[inline]
    pub fn cons(car: Value, cdr: Value) -> Value {
        Value::from_ptr(heap::alloc(Pair { car: Cell::new(car), cdr: Cell::new(cdr) }), TAG_PAIR)
    }

    pub fn str(s: &str) -> Value {
        Value::string(s.to_owned())
    }

    pub fn string(s: String) -> Value {
        Value::alloc(SString { s: RefCell::new(Text::Owned(s)) })
    }

    pub fn text(t: Text) -> Value {
        Value::alloc(SString { s: RefCell::new(t) })
    }

    pub fn vector(items: Vec<Value>) -> Value {
        Value::alloc(Vector { items: items.into_iter().map(Cell::new).collect() })
    }

    pub fn variable(v: Value) -> Value {
        Value::alloc(Variable { value: Cell::new(v) })
    }

    /// Multiple values; a single value is returned as itself.
    pub fn values(vals: &[Value]) -> Value {
        if vals.len() == 1 { vals[0] } else { Value::alloc(Values { vals: heap::alloc_slice(vals) }) }
    }

    pub fn list(items: &[Value]) -> Value {
        Value::list_with_tail(items, Value::NIL)
    }

    pub fn list_with_tail(items: &[Value], tail: Value) -> Value {
        items.iter().rev().fold(tail, |acc, &v| Value::cons(v, acc))
    }

    pub fn list_from_iter<I>(iter: I) -> Value
    where
        I: IntoIterator<Item = Value>,
        I::IntoIter: DoubleEndedIterator,
    {
        iter.into_iter().rev().fold(Value::NIL, |acc, v| Value::cons(v, acc))
    }

    #[inline]
    pub fn alloc<T: Heap>(data: T) -> Value {
        Value::from_ptr(heap::alloc(Obj { hdr: Header { tag: T::TAG, _align: [] }, data }), TAG_OBJ)
    }

    /// Wraps a Rust object.
    pub fn foreign<T: Object>(value: T) -> Value {
        const { assert!(align_of::<T>() <= 8) };
        let obj = heap::alloc(ForeignObj { hdr: Header { tag: Tag::Foreign, _align: [] }, vt: &VtFor::<T>::VT, value });
        Value::from_ptr(obj, TAG_OBJ)
    }

    // ---- predicates and accessors ----------------------------------------

    #[inline]
    pub const fn is_fixnum(self) -> bool {
        self.0.get() & 1 == 1
    }

    #[inline]
    pub const fn as_fixnum(self) -> Option<i64> {
        if self.is_fixnum() { Some((self.0.get() as i64) >> 1) } else { None }
    }

    #[inline]
    pub const fn is_false(self) -> bool {
        self.0.get() == Value::FALSE.0.get()
    }

    #[inline]
    pub const fn is_true(self) -> bool {
        !self.is_false()
    }

    #[inline]
    pub const fn is_nil(self) -> bool {
        self.0.get() == Value::NIL.0.get()
    }

    #[inline]
    pub const fn is_undefined(self) -> bool {
        self.0.get() == Value::UNDEFINED.0.get()
    }

    #[inline]
    pub const fn is_unspecified(self) -> bool {
        self.0.get() == Value::UNSPECIFIED.0.get()
    }

    #[inline]
    pub(crate) const fn is_tailcall(self) -> bool {
        self.0.get() == Value::TAILCALL.0.get()
    }

    #[inline]
    pub const fn is_pair(self) -> bool {
        self.0.get() & TAG_MASK == TAG_PAIR
    }

    #[inline]
    pub fn as_pair(self) -> Option<&'static Pair> {
        if self.is_pair() {
            // SAFETY: pair-tagged words always point at a live arena `Pair`.
            Some(unsafe { &*((self.0.get() & !TAG_MASK) as *const Pair) })
        } else {
            None
        }
    }

    #[inline]
    fn obj_tag(self) -> Option<Tag> {
        if self.0.get() & TAG_MASK == TAG_OBJ {
            // SAFETY: object-tagged words point at a live arena object that
            // starts with a `Header`.
            Some(unsafe { (*(self.0.get() as *const Header)).tag })
        } else {
            None
        }
    }

    #[inline]
    pub fn get<T: Heap>(self) -> Option<&'static T> {
        if self.obj_tag() == Some(T::TAG) {
            // SAFETY: the tag identifies the payload type.
            Some(unsafe { &(*(self.0.get() as *const Obj<T>)).data })
        } else {
            None
        }
    }

    #[inline]
    pub fn is<T: Heap>(self) -> bool {
        self.obj_tag() == Some(T::TAG)
    }

    /// Downcasts a foreign object.
    #[inline]
    pub fn downcast<T: Object>(self) -> Option<&'static T> {
        if self.obj_tag() != Some(Tag::Foreign) {
            return None;
        }
        // SAFETY: foreign objects share the `hdr, vt` prefix; the payload
        // type is checked through the vtable's `TypeId`.
        unsafe {
            let obj = self.0.get() as *const ForeignObj<T>;
            if (*obj).vt.type_id == TypeId::of::<T>() { Some(&(*obj).value) } else { None }
        }
    }

    pub fn as_object(self) -> Option<&'static dyn Object> {
        if self.obj_tag() != Some(Tag::Foreign) {
            return None;
        }
        // SAFETY: as in `downcast`; `as_dyn` was instantiated for the
        // payload type of this very object.
        unsafe {
            let obj = self.0.get() as *const ForeignObj<()>;
            Some(((*obj).vt.as_dyn)(obj as *const u8))
        }
    }

    pub fn view(self) -> V {
        let bits = self.0.get();
        if bits & 1 == 1 {
            return V::Int((bits as i64) >> 1);
        }
        match bits & TAG_MASK {
            TAG_PAIR => V::Pair(self.as_pair().unwrap()),
            TAG_IMM => match (bits >> 3) & 0x1f {
                IMM_FALSE => V::Bool(false),
                IMM_TRUE => V::Bool(true),
                IMM_NIL => V::Nil,
                IMM_UNSPECIFIED => V::Unspecified,
                IMM_EOF => V::Eof,
                IMM_CHAR => V::Char(char::from_u32((bits >> 8) as u32).unwrap_or('\u{fffd}')),
                _ => V::Undefined,
            },
            _ => match self.obj_tag().expect("object tag") {
                Tag::Symbol => V::Sym(self.get().unwrap()),
                Tag::Str => V::Str(self.get().unwrap()),
                Tag::Flonum => V::Real(self.get::<Flonum>().unwrap().0),
                Tag::Bignum => V::Big(&self.get::<Bignum>().unwrap().0),
                Tag::Ratio => V::Ratio(&self.get::<Ratio>().unwrap().0),
                Tag::Complex => V::Complex(self.get().unwrap()),
                Tag::Vector => V::Vector(self.get().unwrap()),
                Tag::Closure => V::Closure(self.get().unwrap()),
                Tag::Primitive => V::Prim(self.get().unwrap()),
                Tag::Variable => V::Variable(self.get().unwrap()),
                Tag::Keyword => V::Keyword(self.get().unwrap()),
                Tag::Values => V::Values(self.get().unwrap()),
                Tag::Foreign => V::Foreign(self.as_object().unwrap()),
            },
        }
    }

    #[inline]
    pub fn is_symbol(self) -> bool {
        self.is::<Symbol>()
    }

    #[inline]
    pub fn is_string(self) -> bool {
        self.is::<SString>()
    }

    pub fn as_char(self) -> Option<char> {
        match self.view() {
            V::Char(c) => Some(c),
            _ => None,
        }
    }

    /// Name of a symbol.
    pub fn symbol_name(self) -> Option<&'static str> {
        self.get::<Symbol>().map(|s| s.name)
    }

    /// Copy of a string's contents.
    pub fn as_string(self) -> Option<String> {
        self.get::<SString>().map(|s| s.s.borrow().to_owned())
    }

    /// Runs `f` on a string's contents without copying.
    pub fn with_str<T>(self, f: impl FnOnce(&str) -> T) -> Option<T> {
        self.get::<SString>().map(|s| f(&s.s.borrow()))
    }

    pub fn as_f64_exact(self) -> Option<f64> {
        self.get::<Flonum>().map(|f| f.0)
    }

    pub fn is_procedure(self) -> bool {
        match self.obj_tag() {
            Some(Tag::Closure | Tag::Primitive) => true,
            Some(Tag::Foreign) => self.as_object().is_some_and(|o| o.is_procedure()),
            _ => false,
        }
    }

    // ---- pairs and lists -------------------------------------------------

    #[inline]
    pub fn car(self) -> R {
        match self.as_pair() {
            Some(p) => Ok(p.car()),
            None => error::wrong_type("car", 1, self),
        }
    }

    #[inline]
    pub fn cdr(self) -> R {
        match self.as_pair() {
            Some(p) => Ok(p.cdr()),
            None => error::wrong_type("cdr", 1, self),
        }
    }

    /// Iterates over the elements of a list, stopping at the first non-pair.
    pub fn iter(self) -> ListIter {
        ListIter(self)
    }

    /// Length of a proper list; `None` for improper or circular lists.
    pub fn list_len(self) -> Option<usize> {
        let mut n = 0usize;
        let mut slow = self;
        let mut fast = self;
        while let Some(p) = fast.as_pair() {
            fast = p.cdr();
            n += 1;
            let Some(p) = fast.as_pair() else { break };
            fast = p.cdr();
            n += 1;
            slow = slow.as_pair().unwrap().cdr();
            if slow == fast {
                return None;
            }
        }
        if fast.is_nil() { Some(n) } else { None }
    }

    pub fn is_list(self) -> bool {
        self.list_len().is_some()
    }

    /// Elements of a proper list.
    pub fn list_to_vec(self) -> Option<Vec<Value>> {
        let mut out = Vec::new();
        let mut cur = self;
        while let Some(p) = cur.as_pair() {
            out.push(p.car());
            cur = p.cdr();
        }
        if cur.is_nil() { Some(out) } else { None }
    }
}

pub struct ListIter(Value);

impl ListIter {
    /// The not yet consumed tail.
    pub fn rest(&self) -> Value {
        self.0
    }
}

impl Iterator for ListIter {
    type Item = Value;
    #[inline]
    fn next(&mut self) -> Option<Value> {
        let p = self.0.as_pair()?;
        self.0 = p.cdr();
        Some(p.car())
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Value {
        Value::bool(b)
    }
}

impl From<i64> for Value {
    fn from(n: i64) -> Value {
        Value::int(n)
    }
}

impl From<f64> for Value {
    fn from(f: f64) -> Value {
        Value::real(f)
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Value {
        Value::str(s)
    }
}

impl std::fmt::Debug for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&crate::printer::write_string(*self))
    }
}

// ---- symbols and keywords -------------------------------------------------

thread_local! {
    static SYMBOLS: RefCell<FxHashMap<&'static str, Value>> = RefCell::new(FxHashMap::default());
    static KEYWORDS: RefCell<FxHashMap<Value, Value>> = RefCell::new(FxHashMap::default());
    static GENSYM_COUNTER: Cell<u64> = const { Cell::new(0) };
}

/// Returns the interned symbol named `name`.
pub fn intern(name: &str) -> Value {
    SYMBOLS.with(|table| {
        if let Some(&v) = table.borrow().get(name) {
            return v;
        }
        let name = heap::alloc_str(name);
        let v = Value::alloc(Symbol { name, interned: true });
        table.borrow_mut().insert(name, v);
        v
    })
}

/// Creates a fresh symbol that is not `eq?` to any other.
pub fn make_uninterned(name: &str) -> Value {
    Value::alloc(Symbol { name: heap::alloc_str(name), interned: false })
}

pub fn gensym(prefix: &str) -> Value {
    let n = GENSYM_COUNTER.with(|c| {
        c.set(c.get() + 1);
        c.get()
    });
    make_uninterned(&format!("{prefix}{n}"))
}

/// Returns the keyword `#:name` for a symbol.
pub fn keyword(symbol: Value) -> Value {
    KEYWORDS.with(|table| *table.borrow_mut().entry(symbol).or_insert_with(|| Value::alloc(Keyword { symbol })))
}

pub fn keyword_str(name: &str) -> Value {
    keyword(intern(name))
}

/// Interned symbol with a per-call-site cache.
#[macro_export]
macro_rules! sym {
    ($name:expr) => {{
        thread_local! {
            static CACHE: ::std::cell::Cell<Option<$crate::Value>> = const { ::std::cell::Cell::new(None) };
        }
        CACHE.with(|c| match c.get() {
            Some(v) => v,
            None => {
                let v = $crate::intern($name);
                c.set(Some(v));
                v
            }
        })
    }};
}

// ---- equivalence ----------------------------------------------------------

/// Flonums are `eqv?` if they have the same bits or are both NaN.
fn real_eqv(x: f64, y: f64) -> bool {
    x.to_bits() == y.to_bits() || (x.is_nan() && y.is_nan())
}

pub fn eqv(a: Value, b: Value) -> bool {
    if a == b {
        return true;
    }
    // Only numbers of the same type can be eqv without being eq.
    match (a.obj_tag(), b.obj_tag()) {
        (Some(x), Some(y)) if x == y => {}
        _ => return false,
    }
    match (a.view(), b.view()) {
        (V::Real(x), V::Real(y)) => real_eqv(x, y),
        (V::Big(x), V::Big(y)) => x == y,
        (V::Ratio(x), V::Ratio(y)) => x == y,
        (V::Complex(x), V::Complex(y)) => real_eqv(x.re, y.re) && real_eqv(x.im, y.im),
        _ => false,
    }
}

pub fn equal(a: Value, b: Value) -> bool {
    let (mut a, mut b) = (a, b);
    loop {
        if a == b {
            return true;
        }
        // Values of different types are never equal: only pairs (which
        // have no object tag) and objects of the same type need a look.
        if !(a.is_pair() && b.is_pair()) {
            match (a.obj_tag(), b.obj_tag()) {
                (Some(x), Some(y)) if x == y => {}
                _ => return false,
            }
        }
        match (a.view(), b.view()) {
            (V::Pair(x), V::Pair(y)) => {
                if !equal(x.car(), y.car()) {
                    return false;
                }
                a = x.cdr();
                b = y.cdr();
            }
            (V::Str(x), V::Str(y)) => return *x.s.borrow() == *y.s.borrow(),
            (V::Vector(x), V::Vector(y)) => {
                return x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| equal(p, q));
            }
            (V::Foreign(x), V::Foreign(_)) => return x.equal(b),
            _ => return eqv(a, b),
        }
    }
}
