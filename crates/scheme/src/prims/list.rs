//! Pairs, lists, association lists and vectors (R5RS, Guile core, SRFI-1),
//! plus a few small procedures from Guile's `boot-9`.
//!
//! The SRFI-1 procedures follow Guile 3.0's `srfi/srfi-1.scm`: the same
//! argument order for user-supplied equivalences, the same structure
//! sharing, and `wrong-type-arg` for improper lists.

use std::cell::Cell;

use rustc_hash::FxHashSet;

use crate::error::{self, R};
use crate::eval::apply;
use crate::number;
use crate::prims::{char_arg, index_arg, list_arg, native, opt_arg, proc_arg};
use crate::value::{Pair, V, Value, Values, Vector, equal, eqv, intern};
use crate::{prim, sym};

fn truthy(v: Value) -> bool {
    v.is_true()
}

// ---- helpers ----------------------------------------------------------------

/// Appends elements at the end of a list under construction.
struct ListBuilder {
    head: Value,
    last: Option<&'static Pair>,
}

impl ListBuilder {
    fn new() -> ListBuilder {
        ListBuilder { head: Value::NIL, last: None }
    }

    #[inline]
    fn push(&mut self, v: Value) {
        self.link(Value::cons(v, Value::NIL));
    }

    /// Appends an existing cell; its cdr is overwritten by the next append.
    #[inline]
    fn link(&mut self, cell: Value) {
        match self.last {
            Some(p) => p.set_cdr(cell),
            None => self.head = cell,
        }
        self.last = cell.as_pair();
    }

    /// Copies the cells from `from` up to, but not including, `to`.
    fn push_range(&mut self, from: Value, to: Value) {
        let mut cur = from;
        while cur != to {
            let Some(p) = cur.as_pair() else { break };
            self.push(p.car());
            cur = p.cdr();
        }
    }

    /// The finished list, ending in `tail`.
    fn finish(self, tail: Value) -> Value {
        match self.last {
            Some(p) => {
                p.set_cdr(tail);
                self.head
            }
            None => tail,
        }
    }
}

/// The pair `v`, as `car`/`cdr` in Guile's list traversals demand it.
#[inline]
fn pair(subr: &str, pos: usize, v: Value) -> R<&'static Pair> {
    match v.as_pair() {
        Some(p) => Ok(p),
        None => error::wrong_type(subr, pos, v),
    }
}

/// A non-negative element count or list index.
fn count_arg(subr: &str, pos: usize, v: Value) -> R<usize> {
    match v.as_fixnum() {
        Some(n) if n >= 0 => Ok(n as usize),
        Some(_) => error::out_of_range(subr, pos, v),
        None => error::wrong_type(subr, pos, v),
    }
}

/// An element equivalence: one of the built-in ones, compared natively, or a
/// Scheme procedure.
#[derive(Clone, Copy)]
enum Same {
    Eq,
    Eqv,
    Equal,
    Proc(Value),
}

thread_local! {
    static EQUIVALENCES: Cell<Option<[Value; 3]>> = const { Cell::new(None) };
}

impl Same {
    fn new(proc: Value) -> Same {
        let [eq, eqv, equal] = EQUIVALENCES.with(|c| match c.get() {
            Some(prims) => prims,
            None => {
                let prims = ["eq?", "eqv?", "equal?"].map(crate::module::core_ref);
                c.set(Some(prims));
                prims
            }
        });
        if proc == equal {
            Same::Equal
        } else if proc == eq {
            Same::Eq
        } else if proc == eqv {
            Same::Eqv
        } else {
            Same::Proc(proc)
        }
    }

    /// The optional equivalence argument at `idx`, defaulting to `equal?`.
    fn opt(args: &[Value], idx: usize) -> Same {
        opt_arg(args, idx).map_or(Same::Equal, Same::new)
    }

    /// Like [`Same::new`], but rejects non-procedures right away.
    fn checked(subr: &str, pos: usize, proc: Value) -> R<Same> {
        Ok(Same::new(proc_arg(subr, pos, proc)?))
    }

    /// The cheapest equivalence that compares `key` like this one does.
    fn for_key(self, key: Value) -> Same {
        match self {
            Same::Eqv | Same::Equal if is_atom(key) => Same::Eq,
            same => same,
        }
    }

    #[inline]
    fn test(self, a: Value, b: Value) -> R<bool> {
        Ok(match self {
            Same::Eq => a == b,
            Same::Eqv => eqv(a, b),
            Same::Equal => equal(a, b),
            Same::Proc(f) => apply(f, &[a, b])?.is_true(),
        })
    }
}

/// Whether `equal?` on `v` amounts to `eq?`.
fn is_atom(v: Value) -> bool {
    matches!(v.view(), V::Int(_) | V::Bool(_) | V::Nil | V::Char(_) | V::Sym(_) | V::Keyword(_) | V::Unspecified | V::Eof)
}

/// The cheapest predicate that compares `key` like `same` (`eqv` or `equal`)
/// does: searching for a symbol or a small integer only takes word
/// comparisons.
fn same_as(key: Value, same: fn(Value, Value) -> bool) -> fn(Value, Value) -> bool {
    if is_atom(key) { eq } else { same }
}

/// `length+`: `Ok(None)` for a circular list, `Err` for an improper one.
fn length_plus(lst: Value) -> Result<Option<usize>, ()> {
    let mut n = 0usize;
    let mut slow = lst;
    let mut fast = lst;
    while let Some(p) = fast.as_pair() {
        fast = p.cdr();
        n += 1;
        let Some(p) = fast.as_pair() else { break };
        fast = p.cdr();
        n += 1;
        slow = slow.as_pair().map_or(Value::NIL, Pair::cdr);
        if slow == fast {
            return Ok(None);
        }
    }
    if fast.is_nil() { Ok(Some(n)) } else { Err(()) }
}

/// Number of elements a multi-list `map` processes: the length of the
/// shortest list, where circular lists count as infinite.
fn shortest_len(subr: &str, lists: &[Value]) -> R<usize> {
    let mut len: Option<usize> = None;
    for (i, &l) in lists.iter().enumerate() {
        match length_plus(l) {
            Ok(Some(n)) => len = Some(len.map_or(n, |m| m.min(n))),
            Ok(None) => {}
            Err(()) => return error::wrong_type(subr, i + 2, l),
        }
    }
    match len {
        Some(n) => Ok(n),
        None => error::scm_error(
            sym!("wrong-type-arg"),
            subr,
            "Args do not contain a proper (finite) list: ~S",
            Value::list(&[Value::list(lists)]),
            Value::FALSE,
        ),
    }
}

/// Moves every cursor one element on, collecting the elements in `row`;
/// false once one of the lists has run out.
fn step(subr: &str, cursors: &mut [Value], row: &mut Vec<Value>) -> R<bool> {
    row.clear();
    if cursors.iter().any(|c| c.is_nil()) {
        return Ok(false);
    }
    for (i, cur) in cursors.iter_mut().enumerate() {
        let p = pair(subr, i + 2, *cur)?;
        row.push(p.car());
        *cur = p.cdr();
    }
    Ok(true)
}

/// Calls `each` with the result of applying `f` across `lists` (two or more).
fn map_lists(subr: &str, f: Value, lists: &[Value], mut each: impl FnMut(Value)) -> R<()> {
    let n = shortest_len(subr, lists)?;
    let mut cursors = lists.to_vec();
    let mut row = Vec::with_capacity(lists.len());
    for _ in 0..n {
        row.clear();
        for (i, cur) in cursors.iter_mut().enumerate() {
            let p = pair(subr, i + 2, *cur)?;
            row.push(p.car());
            *cur = p.cdr();
        }
        each(apply(f, &row)?);
    }
    Ok(())
}

/// Calls `each` with every result of a `map` call; `a` holds the procedure
/// and the lists.
fn map_each(subr: &str, a: &[Value], mut each: impl FnMut(Value)) -> R<()> {
    let f = proc_arg(subr, 1, a[0])?;
    if a.len() > 2 {
        return map_lists(subr, f, &a[1..], each);
    }
    let mut cur = a[1];
    while let Some(p) = cur.as_pair() {
        each(apply(f, &[p.car()])?);
        cur = p.cdr();
    }
    if cur.is_nil() { Ok(()) } else { error::wrong_type(subr, 2, a[1]) }
}

fn map(a: &[Value]) -> R {
    let mut out = ListBuilder::new();
    map_each("map", a, |v| out.push(v))?;
    Ok(out.finish(Value::NIL))
}

/// The results of a `map` call that are to be appended to each other.
fn map_to_vec(subr: &str, a: &[Value]) -> R<Vec<Value>> {
    let mut out = Vec::new();
    map_each(subr, a, |v| out.push(v))?;
    Ok(out)
}

fn mem(subr: &'static str, x: Value, lst: Value, same: fn(Value, Value) -> bool) -> R {
    let same = same_as(x, same);
    let mut cur = lst;
    while let Some(p) = cur.as_pair() {
        if same(x, p.car()) {
            return Ok(cur);
        }
        cur = p.cdr();
    }
    if cur.is_nil() { Ok(Value::FALSE) } else { error::wrong_type(subr, 2, lst) }
}

/// The tail of `lst` starting at the first element `y` with `(same x y)`.
fn member(subr: &'static str, x: Value, lst: Value, same: Same) -> R {
    match same {
        Same::Eq => mem(subr, x, lst, eq),
        Same::Eqv => mem(subr, x, lst, eqv),
        Same::Equal => mem(subr, x, lst, equal),
        Same::Proc(f) => {
            let mut cur = lst;
            while !cur.is_nil() {
                let p = pair(subr, 2, cur)?;
                if truthy(apply(f, &[x, p.car()])?) {
                    return Ok(cur);
                }
                cur = p.cdr();
            }
            Ok(Value::FALSE)
        }
    }
}

/// Whether `lst` has an element `y` with `(same x y)`, or `(same y x)` when
/// `flipped`.
fn contains(subr: &'static str, x: Value, lst: Value, same: Same, flipped: bool) -> R<bool> {
    match same {
        Same::Proc(f) if flipped => {
            let mut cur = lst;
            while !cur.is_nil() {
                let p = pair(subr, 2, cur)?;
                if truthy(apply(f, &[p.car(), x])?) {
                    return Ok(true);
                }
                cur = p.cdr();
            }
            Ok(false)
        }
        _ => Ok(member(subr, x, lst, same)?.is_true()),
    }
}

/// `assq` and friends; `strict` also rejects improper tails.
fn ass(subr: &'static str, key: Value, alist: Value, same: fn(Value, Value) -> bool, strict: bool) -> R {
    let same = same_as(key, same);
    let mut cur = alist;
    while let Some(p) = cur.as_pair() {
        match p.car().as_pair() {
            Some(entry) => {
                if same(key, entry.car()) {
                    return Ok(p.car());
                }
            }
            None => return error::wrong_type_expecting(subr, 2, "association list", alist),
        }
        cur = p.cdr();
    }
    if strict && !cur.is_nil() {
        return error::wrong_type_expecting(subr, 2, "association list", alist);
    }
    Ok(Value::FALSE)
}

/// Guile's "sloppy" lookup behind `assq-ref` and friends: skips non-pair
/// elements and accepts any tail.
fn sloppy_ass(alist: Value, key: Value, same: fn(Value, Value) -> bool) -> Option<Value> {
    let same = same_as(key, same);
    let mut cur = alist;
    while let Some(p) = cur.as_pair() {
        if let Some(entry) = p.car().as_pair()
            && same(entry.car(), key)
        {
            return Some(p.car());
        }
        cur = p.cdr();
    }
    None
}

fn ass_ref(a: &[Value], same: fn(Value, Value) -> bool) -> R {
    Ok(sloppy_ass(a[0], a[1], same).and_then(Value::as_pair).map_or(Value::FALSE, Pair::cdr))
}

fn ass_set(a: &[Value], same: fn(Value, Value) -> bool) -> R {
    match sloppy_ass(a[0], a[1], same).and_then(Value::as_pair) {
        Some(entry) => {
            entry.set_cdr(a[2]);
            Ok(a[0])
        }
        None => Ok(Value::cons(Value::cons(a[1], a[2]), a[0])),
    }
}

fn ass_remove(a: &[Value], same: fn(Value, Value) -> bool) -> R {
    match sloppy_ass(a[0], a[1], same) {
        // Unlink the first cell holding the entry.
        Some(entry) => {
            let mut removed = false;
            let unlink = |v| {
                let hit = !removed && v == entry;
                removed |= hit;
                Ok(hit)
            };
            Ok(remove_in_place(a[0], unlink)?.0)
        }
        None => Ok(a[0]),
    }
}

fn rass(subr: &'static str, key: Value, alist: Value, same: Same) -> R {
    let same = same.for_key(key);
    let mut cur = alist;
    while !cur.is_nil() {
        let entry = pair(subr, 2, cur)?.car();
        if same.test(key, pair(subr, 2, entry)?.cdr())? {
            return Ok(entry);
        }
        cur = pair(subr, 2, cur)?.cdr();
    }
    Ok(Value::FALSE)
}

fn eq(a: Value, b: Value) -> bool {
    a == b
}

/// `append` with sharing of the last argument.
pub fn append(lists: &[Value]) -> R {
    let Some((&last, init)) = lists.split_last() else { return Ok(Value::NIL) };
    let mut out = ListBuilder::new();
    for (i, &l) in init.iter().enumerate() {
        let mut cur = l;
        while let Some(p) = cur.as_pair() {
            out.push(p.car());
            cur = p.cdr();
        }
        if !cur.is_nil() {
            return error::wrong_type("append", i + 1, l);
        }
    }
    Ok(out.finish(last))
}

/// The last pair of the non-empty list `lst`.
fn last_pair(subr: &str, lst: Value) -> R {
    pair(subr, 1, lst)?;
    let cdr = |v: Value| v.as_pair().map_or(Value::NIL, Pair::cdr);
    let (mut hare, mut tortoise) = (lst, lst);
    loop {
        for _ in 0..2 {
            let ahead = cdr(hare);
            if !ahead.is_pair() {
                return Ok(hare);
            }
            hare = ahead;
        }
        tortoise = cdr(tortoise);
        if hare == tortoise {
            return error::misc(subr, "Circular structure in position 1: ~S", &[lst]);
        }
    }
}

/// `append!`: links the argument lists together destructively.
fn append_in_place(lists: &[Value]) -> R {
    let mut result = Value::NIL;
    let mut last: Option<&'static Pair> = None;
    for (i, &arg) in lists.iter().enumerate() {
        match last {
            Some(p) => p.set_cdr(arg),
            None => result = arg,
        }
        if i + 1 < lists.len() && !arg.is_nil() {
            let end = pair("append!", i + 1, last_pair("append!", arg)?)?;
            if !end.cdr().is_nil() {
                return error::wrong_type("append!", i + 1, arg);
            }
            last = Some(end);
        }
    }
    Ok(result)
}

/// `reverse!`: reverses `lst` in place onto `tail`.
fn reverse_in_place(subr: &str, lst: Value, tail: Value) -> R {
    if !lst.is_list() {
        return error::wrong_type(subr, 1, lst);
    }
    let mut out = tail;
    let mut cur = lst;
    while let Some(p) = cur.as_pair() {
        let next = p.cdr();
        p.set_cdr(out);
        out = cur;
        cur = next;
    }
    Ok(out)
}

/// `c<path>r`, e.g. `cxr("addd", "cadddr", v)`; an error names `name`,
/// as Guile's (and libguile's `scm_cadddr` ...) do.
pub fn cxr(path: &'static str, name: &'static str, v: Value) -> R {
    let mut cur = v;
    for step in path.bytes().rev() {
        let Some(p) = cur.as_pair() else {
            return error::scm_error(
                sym!("wrong-type-arg"),
                name,
                "Wrong type (expecting ~A): ~S",
                Value::list(&[Value::str("pair"), cur]),
                Value::list(&[cur]),
            );
        };
        cur = if step == b'a' { p.car() } else { p.cdr() };
    }
    Ok(cur)
}

/// Element `n` of `lst`, for `first` ... `tenth`.
fn nth(subr: &'static str, lst: Value, n: usize) -> R {
    let mut cur = lst;
    for _ in 0..n {
        cur = pair(subr, 1, cur)?.cdr();
    }
    Ok(pair(subr, 1, cur)?.car())
}

/// `list-tail`.
fn list_drop(subr: &str, lst: Value, k: usize) -> R {
    let mut cur = lst;
    for _ in 0..k {
        match cur.as_pair() {
            Some(p) => cur = p.cdr(),
            None => return error::wrong_type(subr, 1, lst),
        }
    }
    Ok(cur)
}

/// `list-head`: a copy of the first `k` elements, and the rest.
fn list_take(subr: &str, lst: Value, k: usize) -> R<(Value, Value)> {
    let mut out = ListBuilder::new();
    let mut cur = lst;
    for _ in 0..k {
        match cur.as_pair() {
            Some(p) => {
                out.push(p.car());
                cur = p.cdr();
            }
            None => return error::wrong_type(subr, 1, lst),
        }
    }
    Ok((out.finish(Value::NIL), cur))
}

fn list_head(a: &[Value]) -> R {
    Ok(list_take("list-head", a[0], count_arg("list-head", 2, a[1])?)?.0)
}

fn list_tail(a: &[Value]) -> R {
    list_drop("list-tail", a[0], count_arg("list-tail", 2, a[1])?)
}

/// A fresh list of the elements of `lst` for which `keep` holds.
fn filter(subr: &str, lst: Value, mut keep: impl FnMut(Value) -> R<bool>) -> R {
    let mut out = ListBuilder::new();
    let mut cur = lst;
    while let Some(p) = cur.as_pair() {
        if keep(p.car())? {
            out.push(p.car());
        }
        cur = p.cdr();
    }
    if !cur.is_nil() {
        return error::wrong_type(subr, 2, lst);
    }
    Ok(out.finish(Value::NIL))
}

/// `lst` without the elements for which `reject` holds.  Like Guile's
/// `remove`, the result shares the longest unaffected tail with `lst`.
fn remove_shared(subr: &str, lst: Value, mut reject: impl FnMut(Value) -> R<bool>) -> R {
    let mut out = ListBuilder::new();
    let mut last_kept = lst;
    let mut cur = lst;
    while !cur.is_nil() {
        let p = pair(subr, 2, cur)?;
        let rejected = reject(p.car())?;
        let next = p.cdr();
        if rejected {
            out.push_range(last_kept, cur);
            last_kept = next;
        }
        cur = next;
    }
    Ok(out.finish(last_kept))
}

/// Unlinks the cells of `lst` whose element satisfies `reject`.  Returns the
/// new head and the final (non-pair) tail.
fn remove_in_place(lst: Value, mut reject: impl FnMut(Value) -> R<bool>) -> R<(Value, Value)> {
    let mut head = lst;
    let mut prev: Option<&'static Pair> = None;
    let mut cur = lst;
    while let Some(p) = cur.as_pair() {
        if reject(p.car())? {
            match prev {
                Some(q) => q.set_cdr(p.cdr()),
                None => head = p.cdr(),
            }
        } else {
            prev = Some(p);
        }
        cur = p.cdr();
    }
    Ok((head, cur))
}

/// `remove!` and `delete!`: like [`remove_in_place`], for proper lists only.
fn remove_strict(subr: &str, lst: Value, reject: impl FnMut(Value) -> R<bool>) -> R {
    let (head, end) = remove_in_place(lst, reject)?;
    if end.is_nil() { Ok(head) } else { error::wrong_type(subr, 2, lst) }
}

/// The elements already seen by `delete-duplicates`.  Elements for which the
/// equivalence amounts to `eq?` are hashed, which makes the common cases
/// (symbols, small integers) linear instead of quadratic.
struct Seen {
    same: Same,
    atoms: FxHashSet<Value>,
    others: Vec<Value>,
}

impl Seen {
    fn new(same: Same) -> Seen {
        Seen { same, atoms: FxHashSet::default(), others: Vec::new() }
    }

    /// Whether an earlier element is the same as `item`; records `item`
    /// otherwise.  A procedure is called as `(same earlier item)`.
    fn check(&mut self, item: Value) -> R<bool> {
        let hashed = match self.same {
            Same::Eq => true,
            Same::Eqv | Same::Equal => is_atom(item),
            Same::Proc(_) => false,
        };
        if hashed {
            return Ok(!self.atoms.insert(item));
        }
        for &earlier in &self.others {
            if self.same.test(earlier, item)? {
                return Ok(true);
            }
        }
        self.others.push(item);
        Ok(false)
    }
}

/// `partition`: the elements satisfying `pred`, and the others.
fn partition(a: &[Value]) -> R {
    let (mut yes, mut no) = (ListBuilder::new(), ListBuilder::new());
    let mut cur = a[1];
    while !cur.is_nil() {
        let p = pair("partition", 2, cur)?;
        if truthy(apply(a[0], &[p.car()])?) {
            yes.push(p.car());
        } else {
            no.push(p.car());
        }
        cur = p.cdr();
    }
    Ok(Value::values(&[yes.finish(Value::NIL), no.finish(Value::NIL)]))
}

/// `partition!`: as `partition`, reusing the cells of the list.
fn partition_in_place(a: &[Value]) -> R {
    let (mut yes, mut no) = (ListBuilder::new(), ListBuilder::new());
    let mut cur = a[1];
    while !cur.is_nil() {
        let p = pair("partition!", 2, cur)?;
        let next = p.cdr();
        if truthy(apply(a[0], &[p.car()])?) {
            yes.link(cur);
        } else {
            no.link(cur);
        }
        cur = next;
    }
    Ok(Value::values(&[yes.finish(Value::NIL), no.finish(Value::NIL)]))
}

/// `span` and `break`: the longest prefix whose elements all give `wanted`
/// for `pred`, and the rest.
fn span(subr: &'static str, a: &[Value], wanted: bool) -> R {
    let pred = proc_arg(subr, 1, a[0])?;
    let mut out = ListBuilder::new();
    let mut cur = a[1];
    while !cur.is_nil() {
        let p = pair(subr, 2, cur)?;
        if truthy(apply(pred, &[p.car()])?) != wanted {
            break;
        }
        out.push(p.car());
        cur = p.cdr();
    }
    Ok(Value::values(&[out.finish(Value::NIL), cur]))
}

/// `span!` and `break!`: as [`span`], cutting the list in place.
fn span_in_place(subr: &'static str, a: &[Value], wanted: bool) -> R {
    let pred = proc_arg(subr, 1, a[0])?;
    let mut prev: Option<&'static Pair> = None;
    let mut cur = a[1];
    while !cur.is_nil() {
        let p = pair(subr, 2, cur)?;
        if truthy(apply(pred, &[p.car()])?) != wanted {
            return Ok(match prev {
                Some(q) => {
                    q.set_cdr(Value::NIL);
                    Value::values(&[a[1], cur])
                }
                None => Value::values(&[Value::NIL, a[1]]),
            });
        }
        prev = Some(p);
        cur = p.cdr();
    }
    Ok(Value::values(&[a[1], Value::NIL]))
}

/// `any` (`want` true) and `every` (`want` false) share their control flow:
/// stop at the first result whose truth value is `want`.
fn any_every(subr: &'static str, a: &[Value], want: bool) -> R {
    let pred = proc_arg(subr, 1, a[0])?;
    let mut result = Value::bool(!want);
    if a.len() == 2 {
        let mut cur = a[1];
        while !cur.is_nil() {
            let p = pair(subr, 2, cur)?;
            result = apply(pred, &[p.car()])?;
            if truthy(result) == want {
                break;
            }
            cur = p.cdr();
        }
        return Ok(result);
    }
    let mut cursors = a[1..].to_vec();
    let mut row = Vec::with_capacity(cursors.len());
    while step(subr, &mut cursors, &mut row)? {
        result = apply(pred, &row)?;
        if truthy(result) == want {
            break;
        }
    }
    Ok(result)
}

fn fold(a: &[Value]) -> R {
    let kons = proc_arg("fold", 1, a[0])?;
    let mut acc = a[1];
    match a.len() {
        3 => {
            if !a[2].is_list() {
                return error::wrong_type("fold", 3, a[2]);
            }
            let mut cur = a[2];
            while let Some(p) = cur.as_pair() {
                acc = apply(kons, &[p.car(), acc])?;
                cur = p.cdr();
            }
        }
        4 => {
            let n = shortest_len("fold", &a[2..])?;
            let (mut l1, mut l2) = (a[2], a[3]);
            for _ in 0..n {
                let (p1, p2) = (pair("fold", 3, l1)?, pair("fold", 4, l2)?);
                acc = apply(kons, &[p1.car(), p2.car(), acc])?;
                l1 = p1.cdr();
                l2 = p2.cdr();
            }
        }
        _ => {
            let mut cursors = a[2..].to_vec();
            let mut row = Vec::with_capacity(cursors.len() + 1);
            while step("fold", &mut cursors, &mut row)? {
                row.push(acc);
                acc = apply(kons, &row)?;
            }
        }
    }
    Ok(acc)
}

fn fold_right(a: &[Value]) -> R {
    let kons = proc_arg("fold-right", 1, a[0])?;
    let mut acc = a[1];
    if a.len() == 3 {
        for &item in list_arg("fold-right", 3, a[2])?.iter().rev() {
            acc = apply(kons, &[item, acc])?;
        }
        return Ok(acc);
    }
    // Guile reverses every list and walks the reversed lists in step, which
    // pairs up the *last* elements of lists of unequal length.
    let lists = a[2..].iter().enumerate().map(|(i, &l)| list_arg("fold-right", i + 3, l)).collect::<R<Vec<_>>>()?;
    let n = lists.iter().map(Vec::len).min().unwrap_or(0);
    let mut row = Vec::with_capacity(lists.len() + 1);
    for k in 1..=n {
        row.clear();
        row.extend(lists.iter().map(|l| l[l.len() - k]));
        row.push(acc);
        acc = apply(kons, &row)?;
    }
    Ok(acc)
}

fn filter_map(a: &[Value]) -> R {
    let f = proc_arg("filter-map", 1, a[0])?;
    let mut out = ListBuilder::new();
    if a.len() == 2 {
        let mut cur = a[1];
        while !cur.is_nil() {
            let p = pair("filter-map", 2, cur)?;
            let v = apply(f, &[p.car()])?;
            if truthy(v) {
                out.push(v);
            }
            cur = p.cdr();
        }
    } else {
        let mut cursors = a[1..].to_vec();
        let mut row = Vec::with_capacity(cursors.len());
        while step("filter-map", &mut cursors, &mut row)? {
            let v = apply(f, &row)?;
            if truthy(v) {
                out.push(v);
            }
        }
    }
    Ok(out.finish(Value::NIL))
}

/// `merge` and `merge!` (which relinks the cells of its arguments).
fn merge(subr: &'static str, a: &[Value], in_place: bool) -> R {
    let (mut x, mut y, less) = (a[0], a[1], a[2]);
    if x.is_nil() {
        return Ok(y);
    }
    if y.is_nil() {
        return Ok(x);
    }
    let Some(mut xn) = x.list_len() else { return error::wrong_type(subr, 1, x) };
    let Some(mut yn) = y.list_len() else { return error::wrong_type(subr, 2, y) };
    let mut out = ListBuilder::new();
    while xn > 0 && yn > 0 {
        let (px, py) = (pair(subr, 1, x)?, pair(subr, 2, y)?);
        let from_y = truthy(apply(less, &[py.car(), px.car()])?);
        let (cell, p) = if from_y { (y, py) } else { (x, px) };
        let next = p.cdr();
        if in_place {
            out.link(cell);
        } else {
            out.push(p.car());
        }
        if from_y {
            y = next;
            yn -= 1;
        } else {
            x = next;
            xn -= 1;
        }
    }
    Ok(out.finish(if xn > 0 { x } else { y }))
}

fn vector_arg(subr: &str, pos: usize, v: Value) -> R<&'static Vector> {
    match v.get::<Vector>() {
        Some(vec) => Ok(vec),
        None => error::scm_error(
            sym!("wrong-type-arg"),
            subr,
            &format!("Wrong type argument in position {pos} (expecting vector): ~S"),
            Value::list(&[v]),
            Value::list(&[v]),
        ),
    }
}

/// The vector arguments of `vector-map` and `vector-for-each`, and their
/// common length.
fn vectors_arg(subr: &'static str, args: &[Value]) -> R<(Vec<&'static Vector>, usize)> {
    let vecs = args.iter().enumerate().map(|(i, &v)| vector_arg(subr, i + 2, v)).collect::<R<Vec<_>>>()?;
    let len = vecs[0].len();
    if vecs.iter().any(|v| v.len() != len) {
        return error::misc(subr, "Vectors of uneven length: ~S", &[Value::list(args)]);
    }
    Ok((vecs, len))
}

/// Copies `src[start..end]` to `dst[at..]`; the ranges may overlap.
fn vector_copy(dst: &Vector, at: usize, src: &Vector, start: usize, end: usize) {
    if std::ptr::eq(dst, src) && at > start {
        for i in (0..end - start).rev() {
            dst.set(at + i, src.get(start + i));
        }
    } else {
        for i in 0..end - start {
            dst.set(at + i, src.get(start + i));
        }
    }
}

// ---- registration -----------------------------------------------------------

pub(crate) fn init() {
    init_lists();
    init_srfi1();
    init_alists();
    init_vectors();
    init_sorting();
    init_misc();
}

fn init_lists() {
    prim!("cons", 2, 0, false, |a| Ok(Value::cons(a[0], a[1])));
    prim!("car", 1, 0, false, |a| match a[0].as_pair() {
        Some(p) => Ok(p.car()),
        None => error::scm_error(
            sym!("wrong-type-arg"),
            "car",
            "Wrong type argument in position 1 (expecting pair): ~S",
            Value::list(&[a[0]]),
            Value::list(&[a[0]]),
        ),
    });
    prim!("cdr", 1, 0, false, |a| match a[0].as_pair() {
        Some(p) => Ok(p.cdr()),
        None => error::scm_error(
            sym!("wrong-type-arg"),
            "cdr",
            "Wrong type argument in position 1 (expecting pair): ~S",
            Value::list(&[a[0]]),
            Value::list(&[a[0]]),
        ),
    });
    prim!("set-car!", 2, 0, false, |a| match a[0].as_pair() {
        Some(p) => {
            p.set_car(a[1]);
            Ok(Value::UNSPECIFIED)
        }
        None => error::wrong_type("set-car!", 1, a[0]),
    });
    prim!("set-cdr!", 2, 0, false, |a| match a[0].as_pair() {
        Some(p) => {
            p.set_cdr(a[1]);
            Ok(Value::UNSPECIFIED)
        }
        None => error::wrong_type("set-cdr!", 1, a[0]),
    });
    macro_rules! cxrs {
        ($($path:literal),*) => {
            $(prim!(concat!("c", $path, "r"), 1, 0, false, |a| cxr($path, concat!("c", $path, "r"), a[0]));)*
        };
    }
    cxrs!(
        "aa", "ad", "da", "dd", "aaa", "aad", "ada", "add", "daa", "dad", "dda", "ddd", "aaaa", "aaad", "aada", "aadd", "adaa", "adad",
        "adda", "addd", "daaa", "daad", "dada", "dadd", "ddaa", "ddad", "ddda", "dddd"
    );
    prim!("pair?", 1, 0, false, |a| Ok(Value::bool(a[0].is_pair())));
    prim!("null?", 1, 0, false, |a| Ok(Value::bool(a[0].is_nil())));
    prim!("list?", 1, 0, false, |a| Ok(Value::bool(a[0].is_list())));
    prim!("list", 0, 0, true, |a| Ok(Value::list(a)));
    prim!("cons*", 1, 0, true, |a| {
        let (last, init) = a.split_last().unwrap();
        Ok(Value::list_with_tail(init, *last))
    });
    prim!("make-list", 1, 1, false, |a| {
        let n = count_arg("make-list", 1, a[0])?;
        let fill = opt_arg(a, 1).unwrap_or(Value::NIL);
        Ok((0..n).fold(Value::NIL, |acc, _| Value::cons(fill, acc)))
    });
    prim!("length", 1, 0, false, |a| match a[0].list_len() {
        Some(n) => Ok(Value::int(n as i64)),
        None => error::wrong_type("length", 1, a[0]),
    });
    prim!("append", 0, 0, true, |a| append(a));
    prim!("append!", 0, 0, true, |a| append_in_place(a));
    prim!("reverse", 1, 0, false, |a| {
        let mut out = Value::NIL;
        let mut cur = a[0];
        while let Some(p) = cur.as_pair() {
            out = Value::cons(p.car(), out);
            cur = p.cdr();
        }
        if cur.is_nil() { Ok(out) } else { error::wrong_type("reverse", 1, a[0]) }
    });
    prim!("reverse!", 1, 1, false, |a| reverse_in_place("reverse!", a[0], opt_arg(a, 1).unwrap_or(Value::NIL)));
    prim!("list-ref", 2, 0, false, |a| {
        let Some(k) = a[1].as_fixnum().filter(|k| *k >= 0) else { return error::wrong_type("list-ref", 2, a[1]) };
        let mut cur = a[0];
        for _ in 0..k {
            match cur.as_pair() {
                Some(p) => cur = p.cdr(),
                None => return error::out_of_range("list-ref", 2, a[1]),
            }
        }
        match cur.as_pair() {
            Some(p) => Ok(p.car()),
            None => error::out_of_range("list-ref", 2, a[1]),
        }
    });
    prim!("list-set!", 3, 0, false, |a| {
        let mut cur = a[0];
        for _ in 0..count_arg("list-set!", 2, a[1])? {
            match cur.as_pair() {
                Some(p) => cur = p.cdr(),
                None => break,
            }
        }
        match cur.as_pair() {
            Some(p) => {
                p.set_car(a[2]);
                Ok(a[2])
            }
            None if cur.is_nil() => error::out_of_range("list-set!", 2, a[1]),
            None => error::wrong_type("list-set!", 1, a[0]),
        }
    });
    prim!("list-tail", 2, 0, false, list_tail);
    prim!("list-head", 2, 0, false, list_head);
    prim!("list-copy", 1, 0, false, |a| {
        let mut out = ListBuilder::new();
        let mut cur = a[0];
        while let Some(p) = cur.as_pair() {
            out.push(p.car());
            cur = p.cdr();
        }
        Ok(out.finish(cur))
    });
    prim!("last-pair", 1, 0, false, |a| if a[0].is_nil() { Ok(a[0]) } else { last_pair("last-pair", a[0]) });
    prim!("memq", 2, 0, false, |a| mem("memq", a[0], a[1], eq));
    prim!("memv", 2, 0, false, |a| mem("memv", a[0], a[1], eqv));
    prim!("member", 2, 1, false, |a| match opt_arg(a, 2) {
        None => mem("member", a[0], a[1], equal),
        Some(same) => member("member", a[0], a[1], Same::checked("member", 3, same)?),
    });
    prim!("delq", 2, 0, false, |a| filter("delq", a[1], |v| Ok(v != a[0])));
    prim!("delv", 2, 0, false, |a| {
        let same = same_as(a[0], eqv);
        filter("delv", a[1], |v| Ok(!same(v, a[0])))
    });
    prim!("delq!", 2, 0, false, |a| Ok(remove_in_place(a[1], |v| Ok(v == a[0]))?.0));
    prim!("delete", 2, 1, false, |a| {
        let same = Same::opt(a, 2).for_key(a[0]);
        remove_shared("delete", a[1], |v| same.test(a[0], v))
    });
    prim!("delete!", 2, 1, false, |a| {
        let same = Same::opt(a, 2).for_key(a[0]);
        remove_strict("delete!", a[1], |v| same.test(a[0], v))
    });
    prim!("filter", 2, 0, false, |a| {
        let pred = proc_arg("filter", 1, a[0])?;
        filter("filter", a[1], |v| Ok(truthy(apply(pred, &[v])?)))
    });
    prim!("filter!", 2, 0, false, |a| {
        let pred = proc_arg("filter!", 1, a[0])?;
        if !a[1].is_list() {
            return error::wrong_type("filter!", 2, a[1]);
        }
        Ok(remove_in_place(a[1], |v| Ok(!truthy(apply(pred, &[v])?)))?.0)
    });
    prim!("iota", 1, 2, false, |a| {
        let (count, start, step) = (a[0], opt_arg(a, 1).unwrap_or(Value::fixnum(0)), opt_arg(a, 2).unwrap_or(Value::fixnum(1)));
        let n = match number::to_i64(count) {
            Some(n) if n >= 0 => n,
            _ => return error::throw(sym!("wrong-type-arg"), Value::list(&[count])),
        };
        let exact = count.is_fixnum();
        let mut out = Value::NIL;
        for i in (0..n).rev() {
            let index = if exact { Value::int(i) } else { Value::real(i as f64) };
            out = Value::cons(number::add(start, number::mul(index, step)?)?, out);
        }
        Ok(out)
    });

    prim!("map", 2, 0, true, map);
    prim!("map-in-order", 2, 0, true, map);
    prim!("map!", 2, 0, true, map);
    prim!("for-each", 2, 0, true, |a| {
        map_each("for-each", a, |_| ())?;
        Ok(Value::UNSPECIFIED)
    });
}

fn init_srfi1() {
    prim!("xcons", 2, 0, false, |a| Ok(Value::cons(a[1], a[0])));
    prim!("first", 1, 0, false, |a| nth("first", a[0], 0));
    prim!("car+cdr", 1, 0, false, |a| {
        let p = pair("car", 1, a[0])?;
        Ok(Value::values(&[p.car(), p.cdr()]))
    });
    prim!("second", 1, 0, false, |a| nth("second", a[0], 1));
    prim!("third", 1, 0, false, |a| nth("third", a[0], 2));
    prim!("fourth", 1, 0, false, |a| nth("fourth", a[0], 3));
    prim!("fifth", 1, 0, false, |a| nth("fifth", a[0], 4));
    prim!("sixth", 1, 0, false, |a| nth("sixth", a[0], 5));
    prim!("seventh", 1, 0, false, |a| nth("seventh", a[0], 6));
    prim!("eighth", 1, 0, false, |a| nth("eighth", a[0], 7));
    prim!("ninth", 1, 0, false, |a| nth("ninth", a[0], 8));
    prim!("tenth", 1, 0, false, |a| nth("tenth", a[0], 9));
    prim!("last", 1, 0, false, |a| nth("last", last_pair("last", a[0])?, 0));
    prim!("list-tabulate", 2, 0, false, |a| {
        let Some(n) = number::to_i64(a[0]).filter(|n| *n >= 0) else { return error::wrong_type("list-tabulate", 1, a[0]) };
        let mut out = Value::NIL;
        for i in (0..n).rev() {
            out = Value::cons(apply(a[1], &[Value::int(i)])?, out);
        }
        Ok(out)
    });
    prim!("circular-list", 1, 0, true, |a| {
        let lst = Value::list(a);
        pair("circular-list", 1, last_pair("circular-list", lst)?)?.set_cdr(lst);
        Ok(lst)
    });
    prim!("length+", 1, 0, false, |a| match length_plus(a[0]) {
        Ok(Some(n)) => Ok(Value::int(n as i64)),
        Ok(None) => Ok(Value::FALSE),
        Err(()) => error::wrong_type("length+", 1, a[0]),
    });
    prim!("proper-list?", 1, 0, false, |a| Ok(Value::bool(a[0].is_list())));
    prim!("circular-list?", 1, 0, false, |a| Ok(Value::bool(matches!(length_plus(a[0]), Ok(None)))));
    prim!("dotted-list?", 1, 0, false, |a| Ok(Value::bool(length_plus(a[0]).is_err())));
    prim!("not-pair?", 1, 0, false, |a| Ok(Value::bool(!a[0].is_pair())));
    prim!("null-list?", 1, 0, false, |a| match length_plus(a[0]) {
        Ok(Some(_)) => Ok(Value::bool(a[0].is_nil())),
        Ok(None) => Ok(Value::FALSE),
        // Guile's (error "not a proper list in null-list?").
        Err(()) => error::scm_error(
            sym!("misc-error"),
            "",
            "~A",
            Value::list(&[Value::str("not a proper list in null-list?")]),
            Value::FALSE,
        ),
    });
    prim!("list=", 1, 0, true, |a| {
        let same = Same::checked("list=", 1, a[0])?;
        for w in a[1..].windows(2) {
            let (mut l, mut r) = (w[0], w[1]);
            loop {
                if l.is_nil() {
                    if !r.is_nil() {
                        return Ok(Value::FALSE);
                    }
                    break;
                }
                if r.is_nil() {
                    return Ok(Value::FALSE);
                }
                let (lp, rp) = (pair("car", 1, l)?, pair("car", 1, r)?);
                if !same.test(lp.car(), rp.car())? {
                    return Ok(Value::FALSE);
                }
                l = lp.cdr();
                r = rp.cdr();
            }
        }
        Ok(Value::TRUE)
    });

    prim!("take", 2, 0, false, list_head);
    prim!("drop", 2, 0, false, list_tail);
    prim!("take-right", 2, 0, false, |a| {
        let mut lead = list_drop("take-right", a[0], count_arg("take-right", 2, a[1])?)?;
        let mut lag = a[0];
        while let Some(p) = lead.as_pair() {
            lead = p.cdr();
            lag = pair("take-right", 1, lag)?.cdr();
        }
        Ok(lag)
    });
    prim!("drop-right", 2, 0, false, |a| {
        let mut lead = list_drop("drop-right", a[0], count_arg("drop-right", 2, a[1])?)?;
        let mut lag = a[0];
        let mut out = ListBuilder::new();
        while let Some(p) = lead.as_pair() {
            lead = p.cdr();
            let q = pair("drop-right", 1, lag)?;
            out.push(q.car());
            lag = q.cdr();
        }
        Ok(out.finish(Value::NIL))
    });
    prim!("take!", 2, 0, false, |a| {
        let k = count_arg("take!", 2, a[1])?;
        if k == 0 {
            return Ok(Value::NIL);
        }
        pair("take!", 1, list_drop("take!", a[0], k - 1)?)?.set_cdr(Value::NIL);
        Ok(a[0])
    });
    prim!("drop-right!", 2, 0, false, |a| {
        let tail = list_drop("drop-right!", a[0], count_arg("drop-right!", 2, a[1])?)?;
        if tail.is_nil() {
            return Ok(Value::NIL);
        }
        let mut prev = a[0];
        let mut tail = pair("drop-right!", 1, tail)?.cdr();
        while !tail.is_nil() {
            prev = pair("drop-right!", 1, prev)?.cdr();
            tail = pair("drop-right!", 1, tail)?.cdr();
        }
        if let Some(p) = prev.as_pair() {
            p.set_cdr(Value::NIL);
        }
        Ok(a[0])
    });
    prim!("split-at", 2, 0, false, |a| {
        let Some(k) = number::to_i64(a[1]) else { return error::wrong_type("split-at", 2, a[1]) };
        if k < 0 {
            return error::out_of_range("split-at", 2, a[1]);
        }
        let mut out = ListBuilder::new();
        let mut cur = a[0];
        for _ in 0..k {
            let p = pair("split-at", 1, cur)?;
            out.push(p.car());
            cur = p.cdr();
        }
        Ok(Value::values(&[out.finish(Value::NIL), cur]))
    });
    prim!("split-at!", 2, 0, false, |a| {
        let Some(k) = number::to_i64(a[1]) else { return error::wrong_type("split-at!", 2, a[1]) };
        if k < 0 {
            return error::out_of_range("split-at!", 2, a[1]);
        }
        if k == 0 {
            return Ok(Value::values(&[Value::NIL, a[0]]));
        }
        let mut cur = a[0];
        for _ in 1..k {
            cur = pair("cdr", 1, cur)?.cdr();
        }
        let last = pair("cdr", 1, cur)?;
        let rest = last.cdr();
        last.set_cdr(Value::NIL);
        Ok(Value::values(&[a[0], rest]))
    });
    prim!("take-while!", 2, 0, false, |a| {
        let pred = proc_arg("take-while!", 1, a[0])?;
        let mut prev: Option<&'static Pair> = None;
        let mut cur = a[1];
        while !cur.is_nil() {
            let p = pair("car", 1, cur)?;
            if !truthy(apply(pred, &[p.car()])?) {
                return Ok(match prev {
                    Some(prev) => {
                        prev.set_cdr(Value::NIL);
                        a[1]
                    }
                    None => Value::NIL,
                });
            }
            prev = Some(p);
            cur = p.cdr();
        }
        Ok(a[1])
    });
    prim!("take-while", 2, 0, false, |a| {
        let pred = proc_arg("take-while", 1, a[0])?;
        let mut out = ListBuilder::new();
        let mut cur = a[1];
        while !cur.is_nil() {
            let p = pair("take-while", 2, cur)?;
            if !truthy(apply(pred, &[p.car()])?) {
                break;
            }
            out.push(p.car());
            cur = p.cdr();
        }
        Ok(out.finish(Value::NIL))
    });
    prim!("drop-while", 2, 0, false, |a| {
        let pred = proc_arg("drop-while", 1, a[0])?;
        let mut cur = a[1];
        while !cur.is_nil() {
            let p = pair("drop-while", 2, cur)?;
            if !truthy(apply(pred, &[p.car()])?) {
                break;
            }
            cur = p.cdr();
        }
        Ok(cur)
    });
    prim!("span", 2, 0, false, |a| span("span", a, true));
    prim!("break", 2, 0, false, |a| span("break", a, false));
    prim!("span!", 2, 0, false, |a| span_in_place("span!", a, true));
    prim!("break!", 2, 0, false, |a| span_in_place("break!", a, false));
    prim!("partition", 2, 0, false, partition);
    prim!("partition!", 2, 0, false, partition_in_place);
    prim!("remove", 2, 0, false, |a| remove_shared("remove", a[1], |v| Ok(truthy(apply(a[0], &[v])?))));
    prim!("remove!", 2, 0, false, |a| remove_strict("remove!", a[1], |v| Ok(truthy(apply(a[0], &[v])?))));
    prim!("delete-duplicates", 1, 1, false, |a| {
        let mut seen = Seen::new(Same::opt(a, 1));
        remove_shared("delete-duplicates", a[0], |v| seen.check(v))
    });
    prim!("delete-duplicates!", 1, 1, false, |a| {
        let mut seen = Seen::new(Same::opt(a, 1));
        remove_strict("delete-duplicates!", a[0], |v| seen.check(v))
    });

    prim!("find", 2, 0, false, |a| {
        let pred = proc_arg("find", 1, a[0])?;
        let mut cur = a[1];
        while !cur.is_nil() {
            let p = pair("find", 2, cur)?;
            if truthy(apply(pred, &[p.car()])?) {
                return Ok(p.car());
            }
            cur = p.cdr();
        }
        Ok(Value::FALSE)
    });
    prim!("find-tail", 2, 0, false, |a| {
        let pred = proc_arg("find-tail", 1, a[0])?;
        let mut cur = a[1];
        while !cur.is_nil() {
            let p = pair("find-tail", 2, cur)?;
            if truthy(apply(pred, &[p.car()])?) {
                return Ok(cur);
            }
            cur = p.cdr();
        }
        Ok(Value::FALSE)
    });
    prim!("any", 2, 0, true, |a| any_every("any", a, true));
    prim!("every", 2, 0, true, |a| any_every("every", a, false));
    prim!("list-index", 2, 0, true, |a| {
        let pred = proc_arg("list-index", 1, a[0])?;
        let mut cursors = a[1..].to_vec();
        let mut row = Vec::with_capacity(cursors.len());
        let mut i = 0;
        while step("list-index", &mut cursors, &mut row)? {
            if truthy(apply(pred, &row)?) {
                return Ok(Value::int(i));
            }
            i += 1;
        }
        Ok(Value::FALSE)
    });
    prim!("count", 2, 0, true, |a| {
        let mut cursors = a[1..].to_vec();
        let mut row = Vec::with_capacity(cursors.len());
        let mut n = 0;
        while step("count", &mut cursors, &mut row)? {
            if truthy(apply(a[0], &row)?) {
                n += 1;
            }
        }
        Ok(Value::int(n))
    });

    prim!("fold", 3, 0, true, fold);
    prim!("fold-right", 3, 0, true, fold_right);
    prim!("pair-fold", 3, 0, true, |a| {
        let kons = proc_arg("pair-fold", 1, a[0])?;
        let mut acc = a[1];
        let mut cursors = a[2..].to_vec();
        // The tails are taken before KONS sees the pairs, which it may
        // modify.
        while !cursors.iter().any(|c| c.is_nil()) {
            let tails = cursors.iter().map(|&c| Ok(pair("cdr", 1, c)?.cdr())).collect::<R<Vec<_>>>()?;
            let mut row = std::mem::replace(&mut cursors, tails);
            row.push(acc);
            acc = apply(kons, &row)?;
        }
        Ok(acc)
    });
    prim!("pair-fold-right", 3, 0, true, |a| {
        let kons = proc_arg("pair-fold-right", 1, a[0])?;
        // Guile recurses down the lists before calling KONS from the last
        // pairs back.
        let mut rows = Vec::new();
        let mut cursors = a[2..].to_vec();
        while !cursors.iter().any(|c| c.is_nil()) {
            let tails = cursors.iter().map(|&c| Ok(pair("cdr", 1, c)?.cdr())).collect::<R<Vec<_>>>()?;
            rows.push(std::mem::replace(&mut cursors, tails));
        }
        let mut acc = a[1];
        for mut row in rows.into_iter().rev() {
            row.push(acc);
            acc = apply(kons, &row)?;
        }
        Ok(acc)
    });
    prim!("reduce", 3, 0, false, |a| {
        let f = proc_arg("reduce", 1, a[0])?;
        if a[2].is_nil() {
            return Ok(a[1]);
        }
        let first = pair("reduce", 3, a[2])?;
        fold(&[f, first.car(), first.cdr()])
    });
    prim!("reduce-right", 3, 0, false, |a| {
        let f = proc_arg("reduce-right", 1, a[0])?;
        if a[2].is_nil() {
            return Ok(a[1]);
        }
        let items = list_arg("reduce-right", 3, a[2])?;
        let (last, init) = items.split_last().expect("non-empty list");
        let mut acc = *last;
        for &item in init.iter().rev() {
            acc = apply(f, &[item, acc])?;
        }
        Ok(acc)
    });
    prim!("unfold", 4, 1, false, |a| {
        for (i, &f) in a[..3].iter().enumerate() {
            proc_arg("unfold", i + 1, f)?;
        }
        let tail_gen = opt_arg(a, 4).map(|f| proc_arg("unfold", 5, f)).transpose()?;
        let (stop, f, next) = (a[0], a[1], a[2]);
        let mut seed = a[3];
        let mut out = ListBuilder::new();
        while !truthy(apply(stop, &[seed])?) {
            // Guile computes the next seed before the element.
            let following = apply(next, &[seed])?;
            out.push(apply(f, &[seed])?);
            seed = following;
        }
        Ok(out.finish(match tail_gen {
            Some(tail_gen) => apply(tail_gen, &[seed])?,
            None => Value::NIL,
        }))
    });
    prim!("unfold-right", 4, 1, false, |a| {
        for (i, &f) in a[..3].iter().enumerate() {
            proc_arg("unfold-right", i + 1, f)?;
        }
        let (stop, f, next) = (a[0], a[1], a[2]);
        let mut seed = a[3];
        let mut out = opt_arg(a, 4).unwrap_or(Value::NIL);
        while !truthy(apply(stop, &[seed])?) {
            let following = apply(next, &[seed])?;
            out = Value::cons(apply(f, &[seed])?, out);
            seed = following;
        }
        Ok(out)
    });
    prim!("append-map", 2, 0, true, |a| append(&map_to_vec("append-map", a)?));
    prim!("append-map!", 2, 0, true, |a| append_in_place(&map_to_vec("append-map!", a)?));
    prim!("filter-map", 2, 0, true, filter_map);
    prim!("pair-for-each", 2, 0, true, |a| {
        let f = proc_arg("pair-for-each", 1, a[0])?;
        let mut cursors = a[1..].to_vec();
        while !cursors.iter().any(|c| c.is_nil()) {
            apply(f, &cursors)?;
            for (i, cur) in cursors.iter_mut().enumerate() {
                *cur = pair("pair-for-each", i + 2, *cur)?.cdr();
            }
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("concatenate", 1, 0, false, |a| append(&list_arg("concatenate", 1, a[0])?));
    prim!("concatenate!", 1, 0, false, |a| append_in_place(&list_arg("concatenate!", 1, a[0])?));
    prim!("append-reverse", 2, 0, false, |a| {
        let mut out = a[1];
        let mut cur = a[0];
        while let Some(p) = cur.as_pair() {
            out = Value::cons(p.car(), out);
            cur = p.cdr();
        }
        if cur.is_nil() { Ok(out) } else { error::wrong_type("append-reverse", 1, a[0]) }
    });
    prim!("append-reverse!", 2, 0, false, |a| reverse_in_place("append-reverse!", a[0], a[1]));
    prim!("zip", 1, 0, true, |a| {
        let mut cursors = a.to_vec();
        let mut row = Vec::with_capacity(cursors.len());
        let mut out = ListBuilder::new();
        while step("zip", &mut cursors, &mut row)? {
            out.push(Value::list(&row));
        }
        Ok(out.finish(Value::NIL))
    });
    prim!("unzip1", 1, 0, false, |a| {
        let mut out = ListBuilder::new();
        for item in list_arg("unzip1", 1, a[0])? {
            out.push(nth("unzip1", item, 0)?);
        }
        Ok(out.finish(Value::NIL))
    });
    prim!("unzip2", 1, 0, false, |a| {
        let (mut firsts, mut seconds) = (ListBuilder::new(), ListBuilder::new());
        for item in list_arg("unzip2", 1, a[0])? {
            firsts.push(nth("unzip2", item, 0)?);
            seconds.push(nth("unzip2", item, 1)?);
        }
        Ok(Value::values(&[firsts.finish(Value::NIL), seconds.finish(Value::NIL)]))
    });
    /// `unzip3` to `unzip5`: (map first l), (map second l) and so on, one
    /// list after the other.
    fn unzip(subr: &'static str, lst: Value, n: usize) -> R {
        let items = list_arg(subr, 1, lst)?;
        let mut columns = Vec::with_capacity(n);
        for k in 0..n {
            let mut column = ListBuilder::new();
            for &item in &items {
                column.push(nth(subr, item, k)?);
            }
            columns.push(column.finish(Value::NIL));
        }
        Ok(Value::values(&columns))
    }
    prim!("unzip3", 1, 0, false, |a| unzip("unzip3", a[0], 3));
    prim!("unzip4", 1, 0, false, |a| unzip("unzip4", a[0], 4));
    prim!("unzip5", 1, 0, false, |a| unzip("unzip5", a[0], 5));

    // Sets represented as lists.  A procedure `=` is always called with an
    // element of an earlier list first.
    prim!("lset-adjoin", 2, 0, true, |a| {
        let same = Same::checked("lset-adjoin", 1, a[0])?;
        let mut set = a[1];
        for &elt in &a[2..] {
            if !contains("lset-adjoin", elt, set, same, true)? {
                set = Value::cons(elt, set);
            }
        }
        Ok(set)
    });
    fn lset_union(a: &[Value]) -> R {
        let same = Same::checked("lset-union", 1, a[0])?;
        let mut set = Value::NIL;
        for &lst in &a[1..] {
            if lst.is_nil() || lst == set {
                continue;
            }
            if set.is_nil() {
                set = lst;
                continue;
            }
            if !lst.is_list() {
                return error::wrong_type("lset-union", 2, lst);
            }
            for elt in lst.iter() {
                if !contains("lset-union", elt, set, same, true)? {
                    set = Value::cons(elt, set);
                }
            }
        }
        Ok(set)
    }
    prim!("lset-union", 1, 0, true, lset_union);
    fn lset_intersection(a: &[Value]) -> R {
        let same = Same::checked("lset-intersection", 1, a[0])?;
        let mut out = ListBuilder::new();
        let mut cur = a[1];
        while !cur.is_nil() {
            let p = pair("lset-intersection", 2, cur)?;
            let mut in_all = true;
            for &other in &a[2..] {
                if !contains("lset-intersection", p.car(), other, same, false)? {
                    in_all = false;
                    break;
                }
            }
            if in_all {
                out.push(p.car());
            }
            cur = p.cdr();
        }
        Ok(out.finish(Value::NIL))
    }
    prim!("lset-intersection", 2, 0, true, lset_intersection);
    fn in_any(subr: &'static str, x: Value, lists: &[Value], same: Same) -> R<bool> {
        for &lst in lists {
            if contains(subr, x, lst, same, false)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
    prim!("lset-difference", 2, 0, true, |a| {
        let same = Same::checked("lset-difference", 1, a[0])?;
        if a[1].is_nil() || a.len() == 2 {
            return Ok(a[1]);
        }
        remove_shared("lset-difference", a[1], |x| in_any("lset-difference", x, &a[2..], same))
    });
    prim!("lset-difference!", 2, 0, true, |a| {
        let same = Same::checked("lset-difference!", 1, a[0])?;
        if a[1].is_nil() || a.len() == 2 {
            return Ok(a[1]);
        }
        remove_strict("lset-difference!", a[1], |x| in_any("lset-difference!", x, &a[2..], same))
    });
    fn lset_xor(a: &[Value]) -> R {
        let same = Same::checked("lset-xor", 1, a[0])?;
        let mut set = Value::NIL;
        for &lst in &a[1..] {
            // The elements of `lst` missing from the set so far, followed by
            // the elements of the set missing from `lst`.
            let mut out = ListBuilder::new();
            let mut cur = lst;
            while !cur.is_nil() {
                let p = pair("lset-xor", 2, cur)?;
                if !contains("lset-xor", p.car(), set, same, false)? {
                    out.push(p.car());
                }
                cur = p.cdr();
            }
            for elt in set.iter() {
                if !contains("lset-xor", elt, lst, same, false)? {
                    out.push(elt);
                }
            }
            set = out.finish(Value::NIL);
        }
        Ok(set)
    }
    prim!("lset-xor", 1, 0, true, lset_xor);
    /// `lset<=` and, with `both_ways`, `lset=`.
    fn lset_compare(subr: &'static str, a: &[Value], both_ways: bool) -> R {
        let same = Same::checked(subr, 1, a[0])?;
        for w in a[1..].windows(2) {
            let (left, right) = (w[0], w[1]);
            let mut cur = left;
            while !cur.is_nil() {
                let p = pair(subr, 2, cur)?;
                if !contains(subr, p.car(), right, same, false)? {
                    return Ok(Value::FALSE);
                }
                cur = p.cdr();
            }
            let mut cur = if both_ways { right } else { Value::NIL };
            while !cur.is_nil() {
                let p = pair(subr, 2, cur)?;
                if !contains(subr, p.car(), left, same, true)? {
                    return Ok(Value::FALSE);
                }
                cur = p.cdr();
            }
        }
        Ok(Value::TRUE)
    }
    prim!("lset<=", 1, 0, true, |a| lset_compare("lset<=", a, false));
    prim!("lset=", 1, 0, true, |a| lset_compare("lset=", a, true));
    /// The elements of the first list missing from some other list, and
    /// those in all of them, as two values.
    fn lset_diff_intersection(a: &[Value]) -> R {
        let same = Same::checked("lset-diff+intersection", 1, a[0])?;
        let (mut diff, mut inter) = (ListBuilder::new(), ListBuilder::new());
        let mut cur = a[1];
        while !cur.is_nil() {
            let p = pair("car", 1, cur)?;
            let mut appears = true;
            for &other in &a[2..] {
                if !contains("member", p.car(), other, same, false)? {
                    appears = false;
                    break;
                }
            }
            if appears { inter.push(p.car()) } else { diff.push(p.car()) }
            cur = p.cdr();
        }
        Ok(Value::values(&[diff.finish(Value::NIL), inter.finish(Value::NIL)]))
    }
    prim!("lset-diff+intersection", 2, 0, true, lset_diff_intersection);
    // Guile's linear-update variants check the equivalence and call the
    // plain ones.
    prim!("lset-union!", 1, 0, true, |a| {
        proc_arg("lset-union!", 1, a[0])?;
        lset_union(a)
    });
    prim!("lset-intersection!", 2, 0, true, |a| {
        proc_arg("lset-intersection!", 1, a[0])?;
        lset_intersection(a)
    });
    prim!("lset-xor!", 1, 0, true, |a| {
        proc_arg("lset-xor!", 1, a[0])?;
        lset_xor(a)
    });
    prim!("lset-diff+intersection!", 2, 0, true, |a| {
        proc_arg("lset-diff+intersection!", 1, a[0])?;
        lset_diff_intersection(a)
    });
}

fn init_alists() {
    prim!("assq", 2, 0, false, |a| ass("assq", a[0], a[1], eq, true));
    prim!("assv", 2, 0, false, |a| ass("assv", a[0], a[1], eqv, true));
    prim!("assoc", 2, 1, false, |a| match opt_arg(a, 2).map(|same| Same::checked("assoc", 3, same)) {
        None => ass("assoc", a[0], a[1], equal, false),
        Some(same) => match same? {
            Same::Eq => ass("assoc", a[0], a[1], eq, true),
            Same::Eqv => ass("assoc", a[0], a[1], eqv, true),
            Same::Equal => ass("assoc", a[0], a[1], equal, false),
            Same::Proc(f) => {
                let mut cur = a[1];
                while let Some(p) = cur.as_pair() {
                    let entry = pair("assoc", 2, p.car())?;
                    if truthy(apply(f, &[a[0], entry.car()])?) {
                        return Ok(p.car());
                    }
                    cur = p.cdr();
                }
                Ok(Value::FALSE)
            }
        },
    });
    prim!("acons", 3, 0, false, |a| Ok(Value::cons(Value::cons(a[0], a[1]), a[2])));
    prim!("alist-cons", 3, 0, false, |a| Ok(Value::cons(Value::cons(a[0], a[1]), a[2])));
    prim!("assq-ref", 2, 0, false, |a| ass_ref(a, eq));
    prim!("assv-ref", 2, 0, false, |a| ass_ref(a, eqv));
    prim!("assoc-ref", 2, 0, false, |a| ass_ref(a, equal));
    prim!("assq-set!", 3, 0, false, |a| ass_set(a, eq));
    prim!("assv-set!", 3, 0, false, |a| ass_set(a, eqv));
    prim!("assoc-set!", 3, 0, false, |a| ass_set(a, equal));
    prim!("assq-remove!", 2, 0, false, |a| ass_remove(a, eq));
    prim!("assv-remove!", 2, 0, false, |a| ass_remove(a, eqv));
    prim!("assoc-remove!", 2, 0, false, |a| ass_remove(a, equal));
    prim!("alist-copy", 1, 0, false, |a| {
        let mut out = ListBuilder::new();
        let mut cur = a[0];
        while !cur.is_nil() {
            let p = pair("alist-copy", 1, cur)?;
            let entry = pair("alist-copy", 1, p.car())?;
            out.push(Value::cons(entry.car(), entry.cdr()));
            cur = p.cdr();
        }
        Ok(out.finish(Value::NIL))
    });
    fn alist_delete(a: &[Value]) -> R {
        let same = match opt_arg(a, 2) {
            Some(same) => Same::checked("alist-delete", 3, same)?,
            None => Same::Equal,
        }
        .for_key(a[0]);
        let mut out = ListBuilder::new();
        let mut cur = a[1];
        while !cur.is_nil() {
            let p = pair("alist-delete", 2, cur)?;
            if !same.test(a[0], pair("alist-delete", 2, p.car())?.car())? {
                out.push(p.car());
            }
            cur = p.cdr();
        }
        Ok(out.finish(Value::NIL))
    }
    prim!("alist-delete", 2, 1, false, alist_delete);
    prim!("alist-delete!", 2, 1, false, alist_delete);
    prim!("rassq", 2, 0, false, |a| rass("rassq", a[0], a[1], Same::Eq));
    prim!("rassv", 2, 0, false, |a| rass("rassv", a[0], a[1], Same::Eqv));
    prim!("rassoc", 2, 1, false, |a| rass("rassoc", a[0], a[1], Same::opt(a, 2)));
}

fn init_vectors() {
    prim!("vector?", 1, 0, false, |a| Ok(Value::bool(a[0].is::<Vector>())));
    prim!("vector", 0, 0, true, |a| Ok(Value::vector(a.to_vec())));
    prim!("make-vector", 1, 1, false, |a| {
        let Some(n) = a[0].as_fixnum().filter(|n| *n >= 0) else { return error::wrong_type("make-vector", 1, a[0]) };
        Ok(Value::vector(vec![opt_arg(a, 1).unwrap_or(Value::UNSPECIFIED); n as usize]))
    });
    prim!("vector-length", 1, 0, false, |a| Ok(Value::int(vector_arg("vector-length", 1, a[0])?.len() as i64)));
    prim!("vector-ref", 2, 0, false, |a| {
        let vec = vector_arg("vector-ref", 1, a[0])?;
        match a[1].as_fixnum() {
            Some(i) if i >= 0 && (i as usize) < vec.len() => Ok(vec.get(i as usize)),
            Some(_) => error::scm_error(
                sym!("out-of-range"),
                "vector-ref",
                "Argument 2 out of range: ~S",
                Value::list(&[a[1]]),
                Value::list(&[a[1]]),
            ),
            None => error::wrong_type("vector-ref", 2, a[1]),
        }
    });
    prim!("vector-set!", 3, 0, false, |a| {
        let vec = vector_arg("vector-set!", 1, a[0])?;
        match a[1].as_fixnum() {
            Some(i) if i >= 0 && (i as usize) < vec.len() => {
                vec.set(i as usize, a[2]);
                Ok(Value::UNSPECIFIED)
            }
            Some(_) => error::out_of_range("vector-set!", 2, a[1]),
            None => error::wrong_type("vector-set!", 2, a[1]),
        }
    });
    prim!("vector->list", 1, 2, false, |a| {
        let vec = vector_arg("vector->list", 1, a[0])?;
        let start = match opt_arg(a, 1) {
            Some(v) => index_arg("vector->list", 2, v, vec.len())?,
            None => 0,
        };
        let end = match opt_arg(a, 2) {
            Some(v) => index_arg("vector->list", 3, v, vec.len())?,
            None => vec.len(),
        };
        Ok(Value::list(&vec.to_vec()[start..end.max(start)]))
    });
    prim!("list->vector", 1, 0, false, |a| Ok(Value::vector(list_arg("list->vector", 1, a[0])?)));
    prim!("vector-fill!", 2, 0, false, |a| {
        let vec = vector_arg("vector-fill!", 1, a[0])?;
        for i in 0..vec.len() {
            vec.set(i, a[1]);
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("vector-copy", 1, 2, false, |a| {
        let vec = vector_arg("vector-copy", 1, a[0])?;
        let start = match opt_arg(a, 1) {
            Some(v) => index_arg("vector-copy", 2, v, vec.len())?,
            None => 0,
        };
        let end = match opt_arg(a, 2) {
            Some(v) => index_arg("vector-copy", 3, v, vec.len())?,
            None => vec.len(),
        };
        Ok(Value::vector(vec.to_vec()[start..end.max(start)].to_vec()))
    });
    // (vector-copy! dst at src [start end])
    prim!("vector-copy!", 3, 2, false, |a| {
        let (dst, src) = (vector_arg("vector-copy!", 1, a[0])?, vector_arg("vector-copy!", 3, a[2])?);
        let at = index_arg("vector-copy!", 2, a[1], dst.len())?;
        let end = match opt_arg(a, 4) {
            Some(v) => index_arg("vector-copy!", 5, v, src.len())?,
            None => src.len(),
        };
        let start = match opt_arg(a, 3) {
            Some(v) => index_arg("vector-copy!", 4, v, end)?,
            None => 0,
        };
        if end - start > dst.len() - at {
            return error::out_of_range("vector-copy!", 2, a[1]);
        }
        vector_copy(dst, at, src, start, end);
        Ok(Value::UNSPECIFIED)
    });
    // (vector-move-left! src start end dst at): copies the leftmost element
    // first, whatever the overlap.
    prim!("vector-move-left!", 5, 0, false, |a| {
        let (src, dst) = (vector_arg("vector-move-left!", 1, a[0])?, vector_arg("vector-move-left!", 4, a[3])?);
        let end = index_arg("vector-move-left!", 3, a[2], src.len())?;
        let start = index_arg("vector-move-left!", 2, a[1], end)?;
        let at = index_arg("vector-move-left!", 5, a[4], dst.len())?;
        if end - start > dst.len() - at {
            return error::out_of_range("vector-move-left!", 5, a[4]);
        }
        for i in 0..end - start {
            dst.set(at + i, src.get(start + i));
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("vector-append", 0, 0, true, |a| {
        let mut items = Vec::new();
        for &v in a {
            match v.get::<Vector>() {
                Some(vec) => items.extend(vec.iter()),
                None => return error::misc("vector-append", "Wrong type argument (expecting vector): ~S", &[v]),
            }
        }
        Ok(Value::vector(items))
    });
    // R6RS/R7RS flavour: the procedure receives elements only, no index.
    prim!("vector-map", 2, 0, true, |a| {
        let (vecs, len) = vectors_arg("vector-map", &a[1..])?;
        let mut out = Vec::with_capacity(len);
        let mut row = Vec::with_capacity(vecs.len());
        for i in 0..len {
            row.clear();
            row.extend(vecs.iter().map(|v| v.get(i)));
            out.push(apply(a[0], &row)?);
        }
        Ok(Value::vector(out))
    });
    prim!("vector-for-each", 2, 0, true, |a| {
        let (vecs, len) = vectors_arg("vector-for-each", &a[1..])?;
        let mut row = Vec::with_capacity(vecs.len());
        for i in 0..len {
            row.clear();
            row.extend(vecs.iter().map(|v| v.get(i)));
            apply(a[0], &row)?;
        }
        Ok(Value::UNSPECIFIED)
    });
    // SRFI-43: (vector-binary-search vec value cmp [start end]), where
    // (cmp element value) is negative, zero or positive.
    prim!("vector-binary-search", 3, 2, false, |a| {
        const SUBR: &str = "vector-binary-search";
        let Some(vec) = a[0].get::<Vector>() else { return error::misc(SUBR, "Wrong type argument (expecting vector): ~S", &[a[0]]) };
        if !a[2].is_procedure() {
            return error::misc(SUBR, "Wrong type argument (expecting procedure): ~S", &[a[2]]);
        }
        let bound = |idx: usize, max: usize| match opt_arg(a, idx).map(|v| (v, v.as_fixnum())) {
            None => Ok(None),
            Some((_, Some(n))) if n >= 0 && n as usize <= max => Ok(Some(n as usize)),
            Some((v, _)) => error::misc(SUBR, "Invalid vector index: ~S", &[v]),
        };
        let mut hi = bound(4, vec.len())?.unwrap_or(vec.len());
        let mut lo = bound(3, hi)?.unwrap_or(0);
        while lo < hi {
            let mid = (lo + hi) / 2;
            let order = apply(a[2], &[vec.get(mid), a[1]])?;
            match number::sign(order) {
                Some(0) => return Ok(Value::int(mid as i64)),
                Some(1) => hi = mid,
                Some(_) => lo = mid + 1,
                None => return error::wrong_type(SUBR, 3, order),
            }
        }
        Ok(Value::FALSE)
    });
}

fn init_sorting() {
    prim!("merge", 3, 0, false, |a| merge("merge", a, false));
    prim!("merge!", 3, 0, false, |a| merge("merge!", a, true));
    prim!("sorted?", 2, 0, false, |a| {
        let items = if let Some(vec) = a[0].get::<Vector>() {
            vec.to_vec()
        } else if a[0].is_nil() || a[0].is_pair() {
            match a[0].list_to_vec() {
                Some(items) => items,
                None => return error::out_of_range("sorted?", 1, a[0]),
            }
        } else {
            return crate::prims::sort::not_an_array(a[0]);
        };
        for w in items.windows(2) {
            if truthy(apply(a[1], &[w[1], w[0]])?) {
                return Ok(Value::FALSE);
            }
        }
        Ok(Value::TRUE)
    });
}

// ---- small procedures from boot-9 -------------------------------------------

fn init_misc() {
    prim!("->bool", 1, 0, false, |a| Ok(Value::bool(truthy(a[0]))));
    prim!("and=>", 2, 0, false, |a| if truthy(a[0]) { apply(a[1], &[a[0]]) } else { Ok(Value::FALSE) });
    prim!("const", 1, 0, false, |a| {
        let value = a[0];
        Ok(native("const", move |_| Ok(value)))
    });
    prim!("negate", 1, 0, false, |a| {
        let proc = a[0];
        Ok(native("negate", move |args| Ok(Value::bool(!truthy(apply(proc, args)?)))))
    });
    prim!("compose", 1, 0, true, |a| {
        let Some((&innermost, outer)) = a.split_last().filter(|(_, outer)| !outer.is_empty()) else { return Ok(a[0]) };
        let outer = outer.to_vec();
        Ok(native("compose", move |args| {
            let mut result = apply(innermost, args)?;
            // Each procedure receives all the values the previous one returned.
            for &f in outer.iter().rev() {
                result = match result.get::<Values>() {
                    Some(values) => apply(f, values.vals)?,
                    None => apply(f, &[result])?,
                };
            }
            Ok(result)
        }))
    });
    prim!("symbol", 0, 0, true, |a| {
        let name = a.iter().enumerate().map(|(i, &c)| char_arg("symbol", i + 1, c)).collect::<R<String>>()?;
        Ok(intern(&name))
    });
    prim!("self-evaluating?", 1, 0, false, |a| {
        Ok(Value::bool(match a[0].view() {
            V::Nil | V::Pair(_) | V::Sym(_) | V::Variable(_) | V::Values(_) | V::Undefined => false,
            V::Foreign(_) => crate::port::as_port(a[0]).is_none(),
            _ => true,
        }))
    });
    prim!("nan", 0, 0, false, |_| Ok(Value::real(f64::NAN)));
    prim!("inf", 0, 0, false, |_| Ok(Value::real(f64::INFINITY)));
}
