//! Bytevectors (`(rnrs bytevectors)`).

use std::cell::RefCell;

use crate::error::{self, R};
use crate::value::{Object, Value};

pub struct Bytevector {
    pub bytes: RefCell<Vec<u8>>,
    /// An SRFI-4 `u8` vector, which Guile prints as `#u8(...)`; otherwise
    /// it is an ordinary bytevector.
    pub u8vector: bool,
}

impl Object for Bytevector {
    fn type_name(&self) -> &'static str {
        "bytevector"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str(if self.u8vector { "#u8(" } else { "#vu8(" });
        let bytes = self.bytes.borrow();
        let parts: Vec<String> = bytes.iter().map(u8::to_string).collect();
        out.push_str(&parts.join(" "));
        out.push(')');
    }
    fn equal(&self, other: Value) -> bool {
        other.downcast::<Bytevector>().is_some_and(|o| *o.bytes.borrow() == *self.bytes.borrow())
    }
}

pub fn make(bytes: Vec<u8>) -> Value {
    Value::foreign(Bytevector { bytes: RefCell::new(bytes), u8vector: false })
}

/// An SRFI-4 `u8` vector: a bytevector printed as `#u8(...)`.
pub fn make_u8vector(bytes: Vec<u8>) -> Value {
    Value::foreign(Bytevector { bytes: RefCell::new(bytes), u8vector: true })
}

pub fn as_bytevector(v: Value) -> Option<&'static Bytevector> {
    v.downcast::<Bytevector>()
}

fn bv(subr: &str, pos: usize, v: Value) -> R<&'static Bytevector> {
    match as_bytevector(v) {
        Some(b) => Ok(b),
        None => error::wrong_type_expecting(subr, pos, "bytevector", v),
    }
}

fn index(subr: &str, pos: usize, v: Value, len: usize) -> R<usize> {
    match v.as_fixnum() {
        Some(i) if i >= 0 && (i as usize) < len => Ok(i as usize),
        _ => error::out_of_range(subr, pos, v),
    }
}

pub(crate) fn init() {
    use crate::prim;

    prim!("bytevector?", 1, 0, false, |a| Ok(Value::bool(as_bytevector(a[0]).is_some())));
    prim!("make-bytevector", 1, 1, false, |a| {
        let Some(n) = a[0].as_fixnum().filter(|n| *n >= 0) else { return error::wrong_type("make-bytevector", 1, a[0]) };
        let fill = a.get(1).and_then(|v| v.as_fixnum()).unwrap_or(0) as u8;
        Ok(make(vec![fill; n as usize]))
    });
    prim!("bytevector", 0, 0, true, |a| {
        let mut bytes = Vec::with_capacity(a.len());
        for (i, v) in a.iter().enumerate() {
            match v.as_fixnum() {
                Some(b) if (0..=255).contains(&b) => bytes.push(b as u8),
                _ => return error::wrong_type("bytevector", i + 1, *v),
            }
        }
        Ok(make(bytes))
    });
    prim!("bytevector-length", 1, 0, false, |a| Ok(Value::int(bv("bytevector-length", 1, a[0])?.bytes.borrow().len() as i64)));
    prim!("bytevector-u8-ref", 2, 0, false, |a| {
        let b = bv("bytevector-u8-ref", 1, a[0])?.bytes.borrow();
        let i = index("bytevector-u8-ref", 2, a[1], b.len())?;
        Ok(Value::int(b[i] as i64))
    });
    prim!("bytevector-s8-ref", 2, 0, false, |a| {
        let b = bv("bytevector-s8-ref", 1, a[0])?.bytes.borrow();
        let i = index("bytevector-s8-ref", 2, a[1], b.len())?;
        Ok(Value::int(b[i] as i8 as i64))
    });
    prim!("bytevector-u8-set!", 3, 0, false, |a| {
        let mut b = bv("bytevector-u8-set!", 1, a[0])?.bytes.borrow_mut();
        let i = index("bytevector-u8-set!", 2, a[1], b.len())?;
        match a[2].as_fixnum() {
            Some(v) if (0..=255).contains(&v) => b[i] = v as u8,
            _ => return error::out_of_range("bytevector-u8-set!", 3, a[2]),
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("bytevector->u8-list", 1, 0, false, |a| {
        let b = bv("bytevector->u8-list", 1, a[0])?.bytes.borrow();
        Ok(Value::list_from_iter(b.iter().map(|&x| Value::int(x as i64)).collect::<Vec<_>>()))
    });
    prim!("u8-list->bytevector", 1, 0, false, |a| {
        let mut bytes = Vec::new();
        for v in a[0].iter() {
            match v.as_fixnum() {
                Some(b) if (0..=255).contains(&b) => bytes.push(b as u8),
                _ => return error::wrong_type("u8-list->bytevector", 1, a[0]),
            }
        }
        Ok(make(bytes))
    });
    prim!("bytevector-copy", 1, 2, false, |a| {
        let b = bv("bytevector-copy", 1, a[0])?.bytes.borrow();
        let start = a.get(1).and_then(|v| v.as_fixnum()).unwrap_or(0).clamp(0, b.len() as i64) as usize;
        let end = a.get(2).and_then(|v| v.as_fixnum()).unwrap_or(b.len() as i64).clamp(start as i64, b.len() as i64) as usize;
        Ok(make(b[start..end].to_vec()))
    });
    prim!("bytevector-append", 0, 0, true, |a| {
        let mut bytes = Vec::new();
        for (i, v) in a.iter().enumerate() {
            bytes.extend_from_slice(&bv("bytevector-append", i + 1, *v)?.bytes.borrow());
        }
        Ok(make(bytes))
    });
    prim!("bytevector-fill!", 2, 0, false, |a| {
        let fill = a[1].as_fixnum().unwrap_or(0) as u8;
        bv("bytevector-fill!", 1, a[0])?.bytes.borrow_mut().fill(fill);
        Ok(Value::UNSPECIFIED)
    });
    prim!("bytevector=?", 2, 0, false, |a| {
        Ok(Value::bool(*bv("bytevector=?", 1, a[0])?.bytes.borrow() == *bv("bytevector=?", 2, a[1])?.bytes.borrow()))
    });
    prim!("string->utf8", 1, 0, false, |a| match a[0].as_string() {
        Some(s) => Ok(make(s.into_bytes())),
        None => error::wrong_type("string->utf8", 1, a[0]),
    });
    prim!("utf8->string", 1, 0, false, |a| {
        Ok(Value::string(String::from_utf8_lossy(&bv("utf8->string", 1, a[0])?.bytes.borrow()).into_owned()))
    });
    prim!("string->bytevector", 2, 1, false, |a| match a[0].as_string() {
        Some(s) => Ok(make(s.into_bytes())),
        None => error::wrong_type("string->bytevector", 1, a[0]),
    });
    prim!("bytevector->string", 2, 1, false, |a| {
        Ok(Value::string(String::from_utf8_lossy(&bv("bytevector->string", 1, a[0])?.bytes.borrow()).into_owned()))
    });

    fn uint_ref(subr: &'static str, a: &[Value], size: usize, signed: bool) -> R {
        let b = bv(subr, 1, a[0])?.bytes.borrow();
        let Some(i) = a[1].as_fixnum().filter(|i| *i >= 0 && (*i as usize) + size <= b.len()) else {
            return error::out_of_range(subr, 2, a[1]);
        };
        let little = a.get(2).and_then(|e| e.symbol_name()) != Some("big");
        let mut value: u64 = 0;
        for k in 0..size {
            let byte = b[i as usize + if little { size - 1 - k } else { k }];
            value = (value << 8) | byte as u64;
        }
        if signed {
            let shift = 64 - 8 * size as u32;
            Ok(Value::int(((value << shift) as i64) >> shift))
        } else {
            Ok(Value::int(value as i64))
        }
    }
    prim!("bytevector-u16-ref", 3, 0, false, |a| uint_ref("bytevector-u16-ref", a, 2, false));
    prim!("bytevector-s16-ref", 3, 0, false, |a| uint_ref("bytevector-s16-ref", a, 2, true));
    prim!("bytevector-u32-ref", 3, 0, false, |a| uint_ref("bytevector-u32-ref", a, 4, false));
    prim!("bytevector-s32-ref", 3, 0, false, |a| uint_ref("bytevector-s32-ref", a, 4, true));
    prim!("bytevector-u16-native-ref", 2, 0, false, |a| uint_ref("bytevector-u16-native-ref", a, 2, false));
    prim!("bytevector-u32-native-ref", 2, 0, false, |a| uint_ref("bytevector-u32-native-ref", a, 4, false));
}
