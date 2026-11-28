//! Type checking of property assignments (lily/lily-guile.cc,
//! lily/deprecated-property.cc).
//!
//! Every property symbol carries its type predicate as an object property
//! named after the property category: `backend-type?` for grob
//! properties, `music-type?` for music and `translation-type?` for
//! context properties.

use lilypot_scheme::prims::control::{ProcedureWithSetter, object_property, set_object_property};
use lilypot_scheme::{R, Value, apply, display_string, sym, write_string};

use crate::{lily, warn};

/// `write` output, abbreviated if it is very long.
pub fn print_scm_val(val: Value) -> String {
    let text = write_string(val);
    let chars: Vec<char> = text.chars().collect();
    if chars.len() > 200 {
        let head: String = chars[..100].iter().collect();
        let tail: String = chars[chars.len() - 100..].iter().collect();
        return format!("{head}\n :\n :\n{tail}");
    }
    text
}

fn value_type_check(sym: Value, val: Value, type_symbol: Value, type_predicate: Value) -> R<bool> {
    // '(), #f and *unspecified* always succeed.
    if val.is_nil() || val.is_false() || val.is_unspecified() {
        return Ok(true);
    }
    if type_symbol == sym!("backend-type?") {
        // A callback always succeeds for a grob property: it is not the
        // eventual value, just the function that computes it.
        if val.is_procedure() {
            return Ok(true);
        }
        // For an unpure-pure container both parts must have the right type.
        if let Some((unpure, pure)) = crate::unpure_pure::parts(val) {
            return Ok(
                value_type_check(sym, unpure, type_symbol, type_predicate)? && value_type_check(sym, pure, type_symbol, type_predicate)?
            );
        }
    }
    if apply(type_predicate, &[val])?.is_false() {
        let type_name = apply(lily!("type-name"), &[type_predicate])?;
        warn::warning(
            &format!(
                "the property '{}' must be of type '{}', ignoring invalid value '{}'",
                sym.symbol_name().unwrap_or(""),
                display_string(type_name),
                print_scm_val(val)
            ),
            "",
        );
        return Ok(false);
    }
    Ok(true)
}

/// Description of how to set a deprecated property:
/// `(old-type? old->new new-symbol warning)`, or `#f`.  Warns on first use.
fn deprecated_setter_desc(old_sym: Value, obj_prop: &ProcedureWithSetter) -> R {
    let desc = apply(obj_prop.procedure, &[old_sym])?;
    if desc.is_true() {
        let warned_key = sym!("warned-for-deprecated-access");
        if object_property(old_sym, warned_key).is_false() {
            set_object_property(old_sym, warned_key, Value::TRUE);
            let items = desc.list_to_vec().unwrap_or_default();
            let new_sym = items.get(2).copied().unwrap_or(Value::FALSE);
            match items.get(3).and_then(|w| w.as_string()) {
                Some(special) => warn::warning(&special, ""),
                None => warn::warning(
                    &format!(
                        "the property '{}' is deprecated; use '{}'",
                        old_sym.symbol_name().unwrap_or(""),
                        new_sym.symbol_name().unwrap_or("")
                    ),
                    "",
                ),
            }
        }
    }
    Ok(desc)
}

/// Description of how to read a deprecated property:
/// `(new-symbol new->old warning)`, or `#f`.  Warns on first use.
pub fn deprecated_getter_desc(old_sym: Value, obj_prop: Value) -> R {
    let Some(pws) = obj_prop.downcast::<ProcedureWithSetter>() else { return Ok(Value::FALSE) };
    let desc = apply(pws.procedure, &[old_sym])?;
    if desc.is_true() {
        let warned_key = sym!("warned-for-deprecated-access");
        if object_property(old_sym, warned_key).is_false() {
            set_object_property(old_sym, warned_key, Value::TRUE);
            let items = desc.list_to_vec().unwrap_or_default();
            let new_sym = items.first().copied().unwrap_or(Value::FALSE);
            match items.get(2).and_then(|w| w.as_string()) {
                Some(special) => warn::warning(&special, ""),
                None => warn::warning(
                    &format!(
                        "the property '{}' is deprecated; use '{}'",
                        old_sym.symbol_name().unwrap_or(""),
                        new_sym.symbol_name().unwrap_or("")
                    ),
                    "",
                ),
            }
        }
    }
    Ok(desc)
}

fn internal_type_check(sym: Value, val: Option<Value>, type_symbol: Value) -> R<(Value, Value)> {
    const FAILED: (Value, Value) = (Value::FALSE, Value::UNSPECIFIED);
    if !sym.is_symbol() {
        return Ok(FAILED);
    }
    let passthrough = val.unwrap_or(Value::UNDEFINED);
    let type_predicate = object_property(sym, type_symbol);
    if type_predicate.is_procedure() {
        return match val {
            Some(v) if !value_type_check(sym, v, type_symbol, type_predicate)? => Ok(FAILED),
            _ => Ok((sym, passthrough)),
        };
    }
    // Which object property describes deprecated properties of this
    // category (backend, music, translation)?
    let obj_prop = apply(lily!("deprecated-setter-object-property"), &[type_symbol])?;
    if let Some(pws) = obj_prop.downcast::<ProcedureWithSetter>() {
        let desc = deprecated_setter_desc(sym, pws)?;
        if desc.is_true() {
            let items = desc.list_to_vec().unwrap_or_default();
            let (Some(&old_type), Some(&old_to_new), Some(&new_sym)) = (items.first(), items.get(1), items.get(2)) else {
                return Ok(FAILED);
            };
            let Some(v) = val else {
                // No value to convert; just return the new symbol.
                return Ok((new_sym, passthrough));
            };
            // Check the value against the deprecated property's type,
            // convert it, then check the result against the new one.
            if value_type_check(sym, v, type_symbol, old_type)? {
                let new_val = apply(old_to_new, &[v])?;
                return internal_type_check(new_sym, Some(new_val), type_symbol);
            }
            return Ok(FAILED);
        }
    }
    warn::warning(&format!("the property '{}' does not exist (perhaps a typing error)", sym.symbol_name().unwrap_or("")), "");
    Ok(FAILED)
}

/// Checks an assignment.  Returns the property to assign (which differs
/// from `sym` for deprecated properties) and the possibly converted value;
/// the property is `#f` if the assignment must be ignored.
pub fn type_check_assignment(sym: Value, val: Value, type_symbol: Value) -> R<(Value, Value)> {
    internal_type_check(sym, Some(val), type_symbol)
}

/// Checks the removal of a property; returns the property to unset or `#f`.
pub fn type_check_unset(sym: Value, type_symbol: Value) -> R {
    Ok(internal_type_check(sym, None, type_symbol)?.0)
}
