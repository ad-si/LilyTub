//! Hash tables.
//!
//! As in Guile, the equivalence (`eq?`, `eqv?`, `equal?`) is chosen per
//! operation rather than per table.  Iteration follows insertion order so
//! that results never depend on heap addresses.

use std::cell::RefCell;
use std::hash::{Hash, Hasher};

use rustc_hash::{FxHashMap, FxHasher};

use crate::error::{self, R};
use crate::eval::apply;
use crate::value::{Object, V, Value, equal, eqv};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Eq,
    Eqv,
    Equal,
}

#[derive(Clone, Copy)]
struct Key {
    value: Value,
    mode: Mode,
}

fn hash_value<H: Hasher>(v: Value, mode: Mode, depth: u32, state: &mut H) {
    if mode == Mode::Eq {
        v.bits().hash(state);
        return;
    }
    match v.view() {
        V::Real(f) => {
            // Integral flonums are not eqv? to fixnums, so no need to unify.
            f.to_bits().hash(state);
        }
        V::Big(b) => b.hash(state),
        V::Ratio(r) => r.hash(state),
        V::Str(s) if mode == Mode::Equal => s.s.borrow().hash(state),
        V::Pair(p) if mode == Mode::Equal => {
            if depth < 6 {
                hash_value(p.car(), mode, depth + 1, state);
                hash_value(p.cdr(), mode, depth + 1, state);
            }
        }
        V::Vector(vec) if mode == Mode::Equal => {
            vec.len().hash(state);
            if depth < 6 {
                for item in vec.iter().take(8) {
                    hash_value(item, mode, depth + 1, state);
                }
            }
        }
        // Foreign objects may define structural equality; give all objects
        // of unknown structure one bucket per table when hashing by equal?.
        V::Foreign(_) if mode == Mode::Equal => 0u8.hash(state),
        _ => v.bits().hash(state),
    }
}

impl Hash for Key {
    fn hash<H: Hasher>(&self, state: &mut H) {
        hash_value(self.value, self.mode, 0, state);
    }
}

impl PartialEq for Key {
    fn eq(&self, other: &Key) -> bool {
        match self.mode {
            Mode::Eq => self.value == other.value,
            Mode::Eqv => eqv(self.value, other.value),
            Mode::Equal => equal(self.value, other.value),
        }
    }
}

impl Eq for Key {}

/// Stable hash of a value, as used by the `hash`/`hashq` procedures.
pub fn hash_of(v: Value, mode: Mode) -> u64 {
    let mut h = FxHasher::default();
    hash_value(v, mode, 0, &mut h);
    h.finish()
}

#[derive(Default)]
struct Inner {
    index: FxHashMap<Key, usize>,
    entries: Vec<Option<(Key, Value)>>,
    live: usize,
    /// A bit for each key added with `eq?` hashing, so that most `eq?`
    /// lookups of a key that is not in the table need not hash it; all
    /// bits once a key is added another way.
    eq_filter: u64,
}

/// The bit of `key` in `Inner::eq_filter`.
#[inline]
fn eq_filter_bit(key: Value) -> u64 {
    1 << (key.bits().wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 58)
}

impl Inner {
    /// Drops tombstones once they outnumber live entries.
    fn compact(&mut self) {
        if self.entries.len() < 32 || self.live * 2 > self.entries.len() {
            return;
        }
        let old = std::mem::take(&mut self.entries);
        self.index.clear();
        for (key, value) in old.into_iter().flatten() {
            self.index.insert(key, self.entries.len());
            self.entries.push(Some((key, value)));
        }
    }
}

pub struct HashTable {
    inner: RefCell<Inner>,
}

impl Object for HashTable {
    fn type_name(&self) -> &'static str {
        "hash-table"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str(&format!("#<hash-table {}/{}>", self.len(), self.len().max(31)));
    }
}

impl HashTable {
    pub fn len(&self) -> usize {
        self.inner.borrow().live
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, key: Value, mode: Mode) -> Option<Value> {
        let inner = self.inner.borrow();
        if mode == Mode::Eq && inner.eq_filter & eq_filter_bit(key) == 0 {
            return None;
        }
        let &i = inner.index.get(&Key { value: key, mode })?;
        inner.entries[i].map(|(_, v)| v)
    }

    pub fn set(&self, key: Value, value: Value, mode: Mode) {
        let mut inner = self.inner.borrow_mut();
        inner.eq_filter |= if mode == Mode::Eq { eq_filter_bit(key) } else { u64::MAX };
        let k = Key { value: key, mode };
        if let Some(&i) = inner.index.get(&k) {
            let stored = inner.entries[i].expect("live entry").0;
            inner.entries[i] = Some((stored, value));
        } else {
            let i = inner.entries.len();
            inner.entries.push(Some((k, value)));
            inner.index.insert(k, i);
            inner.live += 1;
        }
    }

    pub fn remove(&self, key: Value, mode: Mode) -> Option<Value> {
        let mut inner = self.inner.borrow_mut();
        let i = inner.index.remove(&Key { value: key, mode })?;
        let old = inner.entries[i].take();
        inner.live -= 1;
        inner.compact();
        old.map(|(_, v)| v)
    }

    pub fn clear(&self) {
        *self.inner.borrow_mut() = Inner::default();
    }

    /// Snapshot of all entries in insertion order.
    pub fn entries(&self) -> Vec<(Value, Value)> {
        self.inner.borrow().entries.iter().flatten().map(|(k, v)| (k.value, *v)).collect()
    }
}

pub fn make_table() -> Value {
    Value::foreign(HashTable { inner: RefCell::new(Inner::default()) })
}

pub fn as_table(v: Value) -> Option<&'static HashTable> {
    v.downcast::<HashTable>()
}

fn table(subr: &str, v: Value) -> R<&'static HashTable> {
    match as_table(v) {
        Some(t) => Ok(t),
        None => error::wrong_type_expecting(subr, 1, "hash-table", v),
    }
}

pub fn table_ref(t: Value, key: Value, mode: Mode) -> Option<Value> {
    as_table(t)?.get(key, mode)
}

pub fn table_set(t: Value, key: Value, value: Value, mode: Mode) {
    as_table(t).expect("hash table").set(key, value, mode);
}

fn handle(t: &HashTable, key: Value, mode: Mode) -> Value {
    // Handles are fresh pairs; mutating them does not write through.
    match t.get(key, mode) {
        Some(v) => Value::cons(key, v),
        None => Value::FALSE,
    }
}

pub(crate) fn init() {
    use crate::prim;

    prim!("make-hash-table", 0, 1, false, |_| Ok(make_table()));
    prim!("make-weak-key-hash-table", 0, 1, false, |_| Ok(make_table()));
    prim!("make-weak-value-hash-table", 0, 1, false, |_| Ok(make_table()));
    prim!("make-doubly-weak-hash-table", 0, 1, false, |_| Ok(make_table()));
    prim!("hash-table?", 1, 0, false, |a| Ok(Value::bool(as_table(a[0]).is_some())));
    prim!("hash-clear!", 1, 0, false, |a| {
        table("hash-clear!", a[0])?.clear();
        Ok(Value::UNSPECIFIED)
    });
    prim!("hash-count", 2, 0, false, |a| {
        let mut n = 0;
        for (k, v) in table("hash-count", a[1])?.entries() {
            if apply(a[0], &[k, v])?.is_true() {
                n += 1;
            }
        }
        Ok(Value::int(n))
    });

    macro_rules! family {
        ($ref:literal, $set:literal, $remove:literal, $get_handle:literal, $create_handle:literal, $mode:expr) => {
            prim!($ref, 2, 1, false, |a| {
                Ok(table($ref, a[0])?.get(a[1], $mode).unwrap_or_else(|| a.get(2).copied().unwrap_or(Value::FALSE)))
            });
            prim!($set, 3, 0, false, |a| {
                table($set, a[0])?.set(a[1], a[2], $mode);
                Ok(a[2])
            });
            prim!($remove, 2, 0, false, |a| {
                table($remove, a[0])?.remove(a[1], $mode);
                Ok(Value::UNSPECIFIED)
            });
            prim!($get_handle, 2, 0, false, |a| Ok(handle(table($get_handle, a[0])?, a[1], $mode)));
            prim!($create_handle, 3, 0, false, |a| {
                let t = table($create_handle, a[0])?;
                if t.get(a[1], $mode).is_none() {
                    t.set(a[1], a[2], $mode);
                }
                Ok(handle(t, a[1], $mode))
            });
        };
    }
    family!("hashq-ref", "hashq-set!", "hashq-remove!", "hashq-get-handle", "hashq-create-handle!", Mode::Eq);
    family!("hashv-ref", "hashv-set!", "hashv-remove!", "hashv-get-handle", "hashv-create-handle!", Mode::Eqv);
    family!("hash-ref", "hash-set!", "hash-remove!", "hash-get-handle", "hash-create-handle!", Mode::Equal);

    prim!("hash-fold", 3, 0, false, |a| {
        let mut acc = a[1];
        for (k, v) in table("hash-fold", a[2])?.entries() {
            acc = apply(a[0], &[k, v, acc])?;
        }
        Ok(acc)
    });
    prim!("hash-for-each", 2, 0, false, |a| {
        for (k, v) in table("hash-for-each", a[1])?.entries() {
            apply(a[0], &[k, v])?;
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("hash-for-each-handle", 2, 0, false, |a| {
        for (k, v) in table("hash-for-each-handle", a[1])?.entries() {
            apply(a[0], &[Value::cons(k, v)])?;
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("hash-map->list", 2, 0, false, |a| {
        let mut out = Vec::new();
        for (k, v) in table("hash-map->list", a[1])?.entries() {
            out.push(apply(a[0], &[k, v])?);
        }
        // Guile conses results onto the front.
        out.reverse();
        Ok(Value::list(&out))
    });
    prim!("hash", 2, 0, false, |a| {
        let size = crate::number::to_i64(a[1]).unwrap_or(1).max(1) as u64;
        Ok(Value::int((hash_of(a[0], Mode::Equal) % size) as i64))
    });
    prim!("hashq", 2, 0, false, |a| {
        let size = crate::number::to_i64(a[1]).unwrap_or(1).max(1) as u64;
        Ok(Value::int((hash_of(a[0], Mode::Eq) % size) as i64))
    });
    prim!("hashv", 2, 0, false, |a| {
        let size = crate::number::to_i64(a[1]).unwrap_or(1).max(1) as u64;
        Ok(Value::int((hash_of(a[0], Mode::Eqv) % size) as i64))
    });

    // hashx-*: user-supplied hash and assoc procedures.  Buckets are
    // association lists stored under the user hash value.
    const HASHX_SIZE: i64 = 31;
    fn hashx_bucket(a: &[Value], subr: &str) -> R<(&'static HashTable, Value, Value)> {
        let t = match as_table(a[2]) {
            Some(t) => t,
            None => return error::wrong_type_expecting(subr, 3, "hash-table", a[2]),
        };
        let index = apply(a[0], &[a[3], Value::int(HASHX_SIZE)])?;
        let bucket = t.get(index, Mode::Eqv).unwrap_or(Value::NIL);
        Ok((t, index, bucket))
    }
    prim!("hashx-get-handle", 4, 0, false, |a| {
        let (_, _, bucket) = hashx_bucket(a, "hashx-get-handle")?;
        apply(a[1], &[a[3], bucket])
    });
    prim!("hashx-ref", 4, 1, false, |a| {
        let (_, _, bucket) = hashx_bucket(a, "hashx-ref")?;
        let entry = apply(a[1], &[a[3], bucket])?;
        Ok(match entry.as_pair() {
            Some(p) => p.cdr(),
            None => a.get(4).copied().unwrap_or(Value::FALSE),
        })
    });
    prim!("hashx-set!", 5, 0, false, |a| {
        let (t, index, bucket) = hashx_bucket(a, "hashx-set!")?;
        let entry = apply(a[1], &[a[3], bucket])?;
        match entry.as_pair() {
            Some(p) => p.set_cdr(a[4]),
            None => t.set(index, Value::cons(Value::cons(a[3], a[4]), bucket), Mode::Eqv),
        }
        Ok(a[4])
    });
    prim!("hashx-create-handle!", 5, 0, false, |a| {
        let (t, index, bucket) = hashx_bucket(a, "hashx-create-handle!")?;
        let entry = apply(a[1], &[a[3], bucket])?;
        if entry.is_pair() {
            return Ok(entry);
        }
        let handle = Value::cons(a[3], a[4]);
        t.set(index, Value::cons(handle, bucket), Mode::Eqv);
        Ok(handle)
    });

    // (ice-9 hash-table)
    fn alist_to_table(alist: Value, mode: Mode) -> R {
        let t = make_table();
        let table = as_table(t).unwrap();
        // Earlier entries win, as with assoc.
        for entry in alist.iter() {
            let Some(p) = entry.as_pair() else { return error::wrong_type("alist->hash-table", 1, alist) };
            if table.get(p.car(), mode).is_none() {
                table.set(p.car(), p.cdr(), mode);
            }
        }
        Ok(t)
    }
    prim!("alist->hash-table", 1, 0, false, |a| alist_to_table(a[0], Mode::Equal));
    prim!("alist->hashq-table", 1, 0, false, |a| alist_to_table(a[0], Mode::Eq));
    prim!("alist->hashv-table", 1, 0, false, |a| alist_to_table(a[0], Mode::Eqv));
}
