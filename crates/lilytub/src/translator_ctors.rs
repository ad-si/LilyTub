//! The registry of translator definitions (lily/translator-ctors.cc).
//!
//! A translator creator is either a native creator object, a Scheme
//! procedure taking a context, or a descriptive alist.

use std::cell::Cell;

use lilytub_scheme::{Value, error, hashtable, prim};

use crate::scm::assert_type;
use crate::warn;

thread_local! {
    /// name -> creator, and creator -> (name . description).
    static DICTS: Cell<Option<(Value, Value)>> = const { Cell::new(None) };
}

fn dicts() -> (Value, Value) {
  DICTS.with(|d| {
    d.get().unwrap_or_else(|| {
      let tables = (hashtable::make_table(), hashtable::make_table());
      d.set(Some(tables));
      tables
    })
  })
}

pub fn add_translator_creator(creator: Value, name: Value, description: Value) {
  let (dict, rev) = dicts();
  hashtable::table_set(dict, name, creator, hashtable::Mode::Eq);
  hashtable::table_set(
    rev,
    creator,
    Value::cons(name, description),
    hashtable::Mode::Eq,
  );
}

/// The creator registered under `name`; warns and returns `#f` if unknown.
pub fn get_translator_creator(name: Value) -> Value {
  match hashtable::table_ref(dicts().0, name, hashtable::Mode::Eq) {
    Some(v) if v.is_true() => v,
    _ => {
      warn::warning(
        &format!(
          "unknown translator: `{}'",
          name.symbol_name().unwrap_or("?")
        ),
        "",
      );
      Value::FALSE
    }
  }
}

/// `(name . description)` of a registered creator.
pub fn creator_info(creator: Value) -> Option<Value> {
  hashtable::table_ref(dicts().1, creator, hashtable::Mode::Eq)
    .filter(|v| v.is_pair())
}

pub(crate) fn init() {
  prim!("ly:get-all-translators", 0, 0, false, |_| {
    let entries = hashtable::as_table(dicts().0)
      .expect("hash table")
      .entries();
    Ok(Value::list(
      &entries
        .iter()
        .map(|(_, creator)| *creator)
        .collect::<Vec<_>>(),
    ))
  });
  prim!(
    "ly:translator-name",
    1,
    0,
    false,
    |a| match creator_info(a[0]) {
      Some(info) => info.car(),
      None => error::wrong_type_expecting(
        "ly_translator_name",
        1,
        "translator definition",
        a[0]
      ),
    }
  );
  prim!(
    "ly:translator-description",
    1,
    0,
    false,
    |a| match creator_info(a[0]) {
      Some(info) => info.cdr(),
      None => error::wrong_type_expecting(
        "ly_translator_description",
        1,
        "translator definition",
        a[0]
      ),
    }
  );
  prim!("ly:register-translator", 2, 1, false, |a| {
    if !(a[0].is_procedure() || a[0].is_pair()) {
      return error::wrong_type_expecting(
        "ly_register_translator",
        1,
        "translator creator",
        a[0],
      );
    }
    assert_type(
      a[1].is_symbol(),
      "ly_register_translator",
      2,
      a[1],
      "symbol",
    )?;
    let description = match a.get(2) {
      Some(&d) if !d.is_undefined() => {
        assert_type(
          d.list_len().is_some(),
          "ly_register_translator",
          3,
          d,
          "list",
        )?;
        d
      }
      _ => Value::NIL,
    };
    add_translator_creator(a[0], a[1], description);
    Ok(Value::UNSPECIFIED)
  });
}
