//! Unpure-pure containers: a property value with one variant for use
//! after line breaking ("unpure") and one that estimates it beforehand
//! ("pure") (lily/unpure-pure-container.cc).

use lilytub_scheme::prims::control::procedure_name;
use lilytub_scheme::prims::native;
use lilytub_scheme::{Object, R, Value, apply, display_string, error, prim};

use crate::scm::assert_smob;
use crate::smob_predicate;

pub struct UnpurePureContainer {
    unpure: Value,
    /// Absent when the pure variant is derived from the unpure one.
    pure: Option<Value>,
}

impl UnpurePureContainer {
    pub fn make(unpure: Value, pure: Option<Value>) -> Value {
        // A non-procedure value serves as its own pure variant.
        let pure = if pure.is_none() && !unpure.is_procedure() { Some(unpure) } else { pure };
        Value::foreign(UnpurePureContainer { unpure, pure })
    }

    pub fn unpure_part(&self) -> Value {
        self.unpure
    }

    pub fn is_unchanging(&self) -> bool {
        self.pure.is_none()
    }

    /// The pure variant; when none was given, a procedure that calls the
    /// unpure one while dropping the `start` and `end` arguments.
    pub fn pure_part(&self) -> Value {
        match self.pure {
            Some(p) => p,
            None => {
                let unpure = self.unpure;
                native("unpure-pure-call", move |args| {
                    // (grob start end . rest) -> (unpure grob . rest)
                    if args.len() < 3 {
                        return error::wrong_num_args(unpure);
                    }
                    let mut call_args = vec![args[0]];
                    call_args.extend_from_slice(&args[3..]);
                    apply(unpure, &call_args)
                })
            }
        }
    }
}

/// Both parts of a container, if `v` is one.
pub fn parts(v: Value) -> Option<(Value, Value)> {
    v.downcast::<UnpurePureContainer>().map(|c| (c.unpure_part(), c.pure_part()))
}

impl Object for UnpurePureContainer {
    fn type_name(&self) -> &'static str {
        "Unpure_pure_container"
    }
    fn print(&self, out: &mut String, _write: bool) {
        let part = |v: Value| {
            if v.is_procedure() {
                let name = procedure_name(v);
                if name.is_symbol() {
                    return display_string(name);
                }
            }
            display_string(v)
        };
        out.push_str("#<unpure-pure-container ");
        out.push_str(&part(self.unpure));
        if let Some(p) = self.pure {
            out.push(' ');
            out.push_str(&part(p));
        }
        out.push_str(" >");
    }
}

/// `ly:pure-call`: evaluates `data` for the systems between two columns.
pub fn pure_call(data: Value, grob: Value, start: Value, end: Value, rest: &[Value]) -> R {
    let mut data = data;
    if let Some(upc) = data.downcast::<UnpurePureContainer>() {
        if upc.is_unchanging() {
            data = upc.unpure_part();
        } else {
            data = upc.pure_part();
            if data.is_procedure() {
                let mut args = vec![grob, start, end];
                args.extend_from_slice(rest);
                return apply(data, &args);
            }
            return Ok(data);
        }
    }
    if data.is_procedure() {
        let mut args = vec![grob];
        args.extend_from_slice(rest);
        return apply(data, &args);
    }
    Ok(data)
}

/// `ly:unpure-call`.
pub fn unpure_call(data: Value, grob: Value, rest: &[Value]) -> R {
    let data = match data.downcast::<UnpurePureContainer>() {
        Some(upc) => upc.unpure_part(),
        None => data,
    };
    if data.is_procedure() {
        let mut args = vec![grob];
        args.extend_from_slice(rest);
        return apply(data, &args);
    }
    Ok(data)
}

pub(crate) fn init() {
    smob_predicate!("ly:unpure-pure-container?", UnpurePureContainer);
    prim!("ly:make-unpure-pure-container", 1, 1, false, |a| {
        Ok(UnpurePureContainer::make(a[0], a.get(1).copied().filter(|v| !v.is_undefined())))
    });
    prim!("ly:unpure-pure-container-unpure-part", 1, 0, false, |a| {
        Ok(assert_smob::<UnpurePureContainer>("ly_unpure_pure_container_unpure_part", 1, a[0], "Unpure_pure_container")?.unpure_part())
    });
    prim!("ly:unpure-pure-container-pure-part", 1, 0, false, |a| {
        Ok(assert_smob::<UnpurePureContainer>("ly_unpure_pure_container_pure_part", 1, a[0], "Unpure_pure_container")?.pure_part())
    });
    prim!("ly:pure-call", 4, 0, true, |a| pure_call(a[0], a[1], a[2], a[3], &a[4..]));
    prim!("ly:unpure-call", 2, 0, true, |a| unpure_call(a[0], a[1], &a[2..]));
}
