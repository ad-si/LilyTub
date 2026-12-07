//! The registry of grob interfaces (lily/grob-interface.cc,
//! lily/grob-interface-scheme.cc).

use std::cell::Cell;

use lilytub_scheme::{R, Value, hashtable, intern, prim, sym};

use crate::grob::Grob;
use crate::grob_interface_data::INTERFACES;
use crate::scm::assert_type;
use crate::warn;

thread_local! {
    static ALL_IFACES: Cell<Option<Value>> = const { Cell::new(None) };
}

/// The hash table mapping interface names to `(name description properties)`.
pub fn all_interfaces() -> Value {
  ALL_IFACES.with(|t| {
    t.get().unwrap_or_else(|| {
      let table = hashtable::make_table();
      t.set(Some(table));
      table
    })
  })
}

pub fn internal_add_interface(
  name: Value,
  description: Value,
  properties: Value,
) {
  hashtable::table_set(
    all_interfaces(),
    name,
    Value::list(&[name, description, properties]),
    hashtable::Mode::Eq,
  );
}

/// Looks up an interface entry by name.
pub fn interface(name: Value) -> Option<Value> {
  hashtable::table_ref(all_interfaces(), name, hashtable::Mode::Eq)
}

/// Reports a programming error if none of the interfaces of `me` declares
/// the property `sym` (used under `-dcheck-internal-types`).
pub fn check_interfaces_for_property(me: &Grob, sym: Value) {
  if sym == sym!("meta") {
    // Looking up the grob's name for the message reads `meta` again.
    return;
  }

  let mut found = false;
  for iface_name in me.interfaces().iter() {
    if found {
      break;
    }
    let Some(iface) = interface(iface_name).filter(|entry| entry.is_true())
    else {
      warn::programming_error(
        &format!(
          "Unknown interface `{}'",
          iface_name.symbol_name().unwrap_or("")
        ),
        "",
      );
      continue;
    };

    // The entry is `(name description properties)`.
    let properties = iface.iter().nth(2).unwrap_or(Value::NIL);
    found = found || properties.iter().any(|property| property == sym);
  }

  if !found {
    warn::programming_error(
      &format!(
        "Grob `{}' has no interface for property `{}'",
        me.name(),
        sym.symbol_name().unwrap_or("")
      ),
      "",
    );
  }
}

pub(crate) fn init() {
  for (name, description, properties, _) in INTERFACES {
    let props: Vec<Value> = properties.iter().map(|p| intern(p)).collect();
    internal_add_interface(
      intern(name),
      Value::str(description),
      Value::list(&props),
    );
  }

  prim!("ly:add-interface", 3, 0, false, |a| -> R {
    assert_type(a[0].is_symbol(), "ly_add_interface", 1, a[0], "symbol")?;
    assert_type(a[1].is_string(), "ly_add_interface", 2, a[1], "string")?;
    assert_type(
      a[2].list_len().is_some(),
      "ly_add_interface",
      3,
      a[2],
      "list",
    )?;
    internal_add_interface(a[0], a[1], a[2]);
    Ok(Value::UNSPECIFIED)
  });
  prim!("ly:all-grob-interfaces", 0, 0, false, |_| Ok(
    all_interfaces()
  ));
}
