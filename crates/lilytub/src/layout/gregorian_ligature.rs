//! Gregorian ligatures (lily/gregorian-ligature.cc,
//! lily/include/gregorian-ligature.hh).

use lilytub_scheme::{R, Value, error, number, sym};

use crate::layout::prelude::*;

// The prefixes a head of a ligature can have (`prefix-set`).
pub const VIRGA: i32 = 0x0001;
pub const STROPHA: i32 = 0x0002;
pub const INCLINATUM: i32 = 0x0004;
pub const AUCTUM: i32 = 0x0008;
pub const DESCENDENS: i32 = 0x0010;
pub const ASCENDENS: i32 = 0x0020;
pub const ORISCUS: i32 = 0x0040;
pub const QUILISMA: i32 = 0x0080;
pub const DEMINUTUM: i32 = 0x0100;
pub const CAVUM: i32 = 0x0200;
pub const LINEA: i32 = 0x0400;
/// The operator `\~`.
pub const PES_OR_FLEXA: i32 = 0x0800;

// How a head relates to its neighbours (`context-info`).
/// A head before `\~` in an ascending melody.
pub const PES_LOWER: i32 = 0x0001;
/// A head after `\~` in an ascending melody.
pub const PES_UPPER: i32 = 0x0002;
/// A head before `\~` in a descending melody.
pub const FLEXA_LEFT: i32 = 0x0004;
/// A head after `\~` in a descending melody.
pub const FLEXA_RIGHT: i32 = 0x0008;
/// The previous head was a deminutum.
pub const AFTER_DEMINUTUM: i32 = 0x0020;

/// `from_scm<int>` without a fallback (`scm_to_int`): an exact integer
/// that fits an `int`, else a Scheme error.
pub(crate) fn scm_to_int(v: Value) -> R<i32> {
    if let Some(n) = v.as_fixnum()
        && let Ok(n) = i32::try_from(n)
    {
        return Ok(n);
    }
    if number::is_exact_integer(v) {
        return error::scm_error(
            sym!("out-of-range"),
            "",
            "Value out of range ~S to< ~S: ~S",
            Value::list(&[Value::int(i64::from(i32::MIN)), Value::int(i64::from(i32::MAX)), v]),
            Value::list(&[v]),
        );
    }
    error::scm_error(
        sym!("wrong-type-arg"),
        "",
        "Wrong type (expecting ~A): ~S",
        Value::list(&[Value::str("exact integer"), v]),
        Value::list(&[v]),
    )
}

fn check_prefix(name: &str, mask: i32, prefix_set: i32, str: &mut String) {
    if prefix_set & mask != 0 {
        if !str.is_empty() {
            str.push_str(", ");
        }
        str.push_str(name);
    }
}

/// `Gregorian_ligature::prefixes_to_str`: `static std::string prefixes_to_str (Grob *)`
///
/// The names of the prefixes in the `prefix-set` of a head, for messages.
pub fn prefixes_to_str(me: &'static Grob) -> R<String> {
    let mut str = String::new();
    let prefix_set = scm_to_int(me.get_property(sym!("prefix-set"))?)?;
    check_prefix("virga", VIRGA, prefix_set, &mut str);
    check_prefix("stropha", STROPHA, prefix_set, &mut str);
    check_prefix("inclinatum", INCLINATUM, prefix_set, &mut str);
    check_prefix("auctum", AUCTUM, prefix_set, &mut str);
    check_prefix("descendens", DESCENDENS, prefix_set, &mut str);
    check_prefix("ascendens", ASCENDENS, prefix_set, &mut str);
    check_prefix("oriscus", ORISCUS, prefix_set, &mut str);
    check_prefix("quilisma", QUILISMA, prefix_set, &mut str);
    check_prefix("deminutum", DEMINUTUM, prefix_set, &mut str);
    check_prefix("cavum", CAVUM, prefix_set, &mut str);
    check_prefix("linea", LINEA, prefix_set, &mut str);
    Ok(str)
}

pub(crate) fn init() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_are_listed_in_upstream_order() {
        let mut str = String::new();
        let prefix_set = LINEA | VIRGA | DEMINUTUM | PES_OR_FLEXA;
        check_prefix("virga", VIRGA, prefix_set, &mut str);
        check_prefix("stropha", STROPHA, prefix_set, &mut str);
        check_prefix("deminutum", DEMINUTUM, prefix_set, &mut str);
        check_prefix("linea", LINEA, prefix_set, &mut str);
        assert_eq!(str, "virga, deminutum, linea");
    }
}
