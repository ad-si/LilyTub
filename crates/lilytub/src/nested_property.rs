//! Nested association lists, as used for properties addressed by a path
//! such as `bound-details.left.text` (lily/nested-property.cc).

use lilytub_scheme::{R, Value, equal, eqv, number};

/// Copies the list cells from `list` up to (not including) `tail`, and
/// continues the copy with `new_tail`.
pub fn partial_list_copy(list: Value, tail: Value, new_tail: Value) -> Value {
    let mut items = Vec::new();
    let mut cur = list;
    while cur != tail {
        let Some(p) = cur.as_pair() else { break };
        items.push(p.car());
        cur = p.cdr();
    }
    Value::list_with_tail(&items, new_tail)
}

fn key_matches(entry_key: Value, key: Value) -> bool {
    // Symbols compare by identity, numbers and characters by value, and
    // everything else structurally (which is identity for immediates).
    if key.is_symbol() {
        entry_key == key
    } else if number::is_number(key) || key.as_char().is_some() {
        eqv(entry_key, key)
    } else {
        equal(entry_key, key)
    }
}

/// The tail of `alist` (before `based_on`) whose first entry has `key`.
pub fn assoc_tail(key: Value, alist: Value, based_on: Value) -> Option<Value> {
    let mut cur = alist;
    while cur != based_on {
        let p = cur.as_pair()?;
        if p.car().as_pair().is_some_and(|entry| key_matches(entry.car(), key)) {
            return Some(cur);
        }
        cur = p.cdr();
    }
    None
}

/// Drops the first entry for `key` from the cells between `alist` and
/// `alist_end`.
pub fn evict_from_alist(key: Value, alist: Value, alist_end: Value) -> Value {
    match assoc_tail(key, alist, alist_end) {
        Some(p) => partial_list_copy(alist, p, p.as_pair().expect("pair").cdr()),
        None => alist,
    }
}

/// A nested alist holding just `value` at `prop_path`.
pub fn nested_create_alist(prop_path: Value, value: Value) -> Value {
    match prop_path.as_pair() {
        None => value,
        Some(p) => Value::list(&[Value::cons(p.car(), nested_create_alist(p.cdr(), value))]),
    }
}

/// `alist` with `value` set at `prop_path` (ordered from outermost to
/// innermost key), without modifying the original.
pub fn nested_property_alist(alist: Value, prop_path: Value, value: Value) -> R<Value> {
    let key = prop_path.car()?;
    let rest = prop_path.cdr()?;
    if rest.is_pair() {
        return Ok(match assoc_tail(key, alist, Value::NIL) {
            None => Value::cons(Value::cons(key, nested_create_alist(rest, value)), alist),
            Some(tail) => {
                let p = tail.as_pair().expect("pair");
                let inner = nested_property_alist(p.car().cdr()?, rest, value)?;
                Value::cons(Value::cons(key, inner), partial_list_copy(alist, tail, p.cdr()))
            }
        });
    }
    Ok(Value::cons(Value::cons(key, value), alist))
}

/// The value at `prop_path` in a nested alist, or `fallback`.
pub fn nested_property(alist: Value, prop_path: Value, fallback: Value) -> Value {
    let mut alist = alist;
    for key in prop_path.iter() {
        match assoc_tail(key, alist, Value::NIL).and_then(|t| t.as_pair()).and_then(|p| p.car().as_pair()) {
            Some(entry) => alist = entry.cdr(),
            None => return fallback,
        }
    }
    alist
}

/// The tail of `alist` (before `based_on`) whose first entry has the
/// key `key`, compared by identity.
pub fn assq_tail(key: Value, alist: Value, based_on: Value) -> Option<Value> {
    let mut cur = alist;
    while cur != based_on {
        let p = cur.as_pair()?;
        if p.car().as_pair().is_some_and(|entry| entry.car() == key) {
            return Some(cur);
        }
        cur = p.cdr();
    }
    None
}

/// Converts the first `nested` nesting-related entries of a "nested
/// alist" into a plain alist.  Such a list, as built by `\override`,
/// may contain besides `(symbol . value)`:
/// `((symbol path ...) . value)` for a nested override, and
/// `(#t . entry)` / `(#f . entry)` for temporary overrides and reverts.
pub fn nalist_to_alist(nalist: Value, nested: i32) -> R<Value> {
    if nested == 0 {
        return Ok(nalist);
    }
    let mut nalist = nalist;
    let mut nested = nested;
    let mut copied: Vec<Value> = Vec::new();
    // Partial overrides seen so far: (key, entries newest first).
    let mut partials: Vec<(Value, Vec<Value>)> = Vec::new();
    while nested != 0 {
        let mut elt = nalist.car()?;
        nalist = nalist.cdr()?;
        let mut key = elt.car()?;
        if !key.is_symbol() {
            nested -= 1;
        }
        if key == Value::TRUE || key == Value::FALSE {
            if key == Value::FALSE {
                continue;
            }
            elt = elt.cdr()?;
            key = elt.car()?;
        }
        if let Some(path) = key.as_pair() {
            // Nested override: record it for its top-level key.
            match partials.iter_mut().find(|(k, _)| *k == path.car()) {
                Some((_, entries)) => entries.insert(0, elt),
                None => partials.insert(0, (path.car(), vec![elt])),
            }
            continue;
        }
        // Plain override: apply the partials known for it.
        match partials.iter().position(|(k, _)| *k == key) {
            Some(i) => {
                let (_, entries) = partials.remove(i);
                let mut value = elt.cdr()?;
                for pp in entries {
                    value = nested_property_alist(value, pp.car()?.cdr()?, pp.cdr()?)?;
                }
                copied.push(Value::cons(key, value));
            }
            None => copied.push(elt),
        }
    }
    // The remaining partials are unique, so they can be resolved against
    // the rest of the list and added without losing information.
    for (key, entries) in partials {
        let mut value = match assq_tail(key, nalist, Value::NIL) {
            Some(tail) => tail.car()?.cdr()?,
            None => Value::NIL,
        };
        for pp in entries {
            value = nested_property_alist(value, pp.car()?.cdr()?, pp.cdr()?)?;
        }
        copied.push(Value::cons(key, value));
    }
    Ok(Value::list_with_tail(&copied, nalist))
}
