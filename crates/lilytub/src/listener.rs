//! Listeners: procedures taking an event, made of a two-argument callback
//! and the target object it is curried with (lily/include/listener.hh,
//! lily/include/callback.hh).
//!
//! Unlike a closure, two listeners made of the same ingredients are equal,
//! which is what allows removing a listener from a dispatcher again.

use lilytub_scheme::{Object, R, Value, apply};

pub struct Listener {
    pub callback: Value,
    pub target: Value,
}

impl Listener {
    /// A listener calling `(callback target event)`.
    pub fn make(callback: Value, target: Value) -> Value {
        Value::foreign(Listener { callback, target })
    }

    pub fn same(&self, other: &Listener) -> bool {
        self.callback == other.callback && self.target == other.target
    }
}

impl Object for Listener {
    fn type_name(&self) -> &'static str {
        "Listener"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str("#<Listener>");
    }
    fn equal(&self, other: Value) -> bool {
        other.downcast::<Listener>().is_some_and(|o| self.same(o))
    }
    fn apply(&self, this: Value, args: &[Value]) -> Option<R> {
        let &[event] = args else {
            return Some(lilytub_scheme::error::wrong_num_args(this));
        };
        Some(apply(self.callback, &[self.target, event]).map(|_| Value::UNSPECIFIED))
    }
    fn is_procedure(&self) -> bool {
        true
    }
}

/// Whether two listener values are made of the same callback and target.
pub fn same_listener(a: Value, b: Value) -> bool {
    match (a.downcast::<Listener>(), b.downcast::<Listener>()) {
        (Some(x), Some(y)) => x.same(y),
        _ => a == b,
    }
}

/// A native two-argument callback `(target event)`, created once per use
/// site so that listeners built from it compare equal (upstream's
/// `MFP_WRAP` of a member function).
///
/// `$f` is a `fn(Value, Value) -> R<()>` receiving the target and the event.
#[macro_export]
macro_rules! callback {
    ($name:expr, $f:expr) => {{
        thread_local! {
            static CALLBACK: ::std::cell::Cell<Option<::lilytub_scheme::Value>> = const { ::std::cell::Cell::new(None) };
        }
        CALLBACK.with(|cache| match cache.get() {
            Some(v) => v,
            None => {
                let f: fn(::lilytub_scheme::Value, ::lilytub_scheme::Value) -> ::lilytub_scheme::R<()> = $f;
                let v = ::lilytub_scheme::prims::native($name, move |a| {
                    if a.len() != 2 {
                        return ::lilytub_scheme::error::misc($name, "expected a target and an event", &[]);
                    }
                    f(a[0], a[1])?;
                    Ok(::lilytub_scheme::Value::UNSPECIFIED)
                });
                cache.set(Some(v));
                v
            }
        })
    }};
}
