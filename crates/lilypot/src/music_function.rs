//! Music functions: a signature of type predicates plus a procedure
//! (lily/music-function.cc).

use lilypot_scheme::{Object, R, Value, apply, error, prim, write_string};

use crate::input::Input;
use crate::prob::as_music;
use crate::scm::{assert_smob, assert_type, lily_fluid, type_error};
use crate::{smob_predicate, syntax};

pub struct MusicFunction {
    /// `(result-predicate argument-predicate ...)`; an entry may be a pair
    /// `(predicate . default)` for an optional argument.
    signature: Value,
    function: Value,
    this: std::cell::Cell<Value>,
}

/// Copies music and stamps it with the current location.
fn with_loc(arg: Value, location: Value, clone: bool) -> Value {
    let mut arg = arg;
    if let Some(m) = as_music(arg) {
        let music = if clone {
            arg = m.clone_prob();
            as_music(arg).expect("music copy")
        } else {
            m
        };
        if let Some(input) = Input::from_value(location) {
            music.set_spot(input);
        }
    }
    arg
}

impl MusicFunction {
    pub fn make(signature: Value, function: Value) -> Value {
        let v = Value::foreign(MusicFunction { signature, function, this: std::cell::Cell::new(Value::FALSE) });
        v.downcast::<MusicFunction>().expect("music function").this.set(v);
        v
    }

    pub fn signature(&self) -> Value {
        self.signature
    }

    pub fn function(&self) -> Value {
        self.function
    }

    /// Calls the function from Scheme: checks arguments against the
    /// signature, fills in defaults of skipped optional arguments, and
    /// checks the result.
    pub fn call(&self, args_in: &[Value]) -> R {
        let location = lily_fluid("%location");
        let result_spec = self.signature.car()?;
        let mut signature = self.signature.cdr()?;
        let mut rest = args_in;
        let mut args: Vec<Value> = Vec::new();
        while let (Some(&arg), Some(sig)) = (rest.first(), signature.as_pair()) {
            let pred = sig.car();
            match pred.as_pair() {
                None => {
                    if apply(pred, &[arg])?.is_false() {
                        apply(syntax!("argument-error"), &[Value::int(args.len() as i64 + 1), pred, arg])?;
                        let fallback = result_spec.as_pair().map_or(Value::FALSE, |p| p.cdr());
                        return Ok(with_loc(fallback, location, true));
                    }
                }
                Some(optional) => {
                    if apply(optional.car(), &[arg])?.is_false() {
                        // Skip this and all directly following optional
                        // arguments, using their defaults.
                        if arg.is_unspecified() {
                            rest = &rest[1..];
                        }
                        let mut pred = pred;
                        loop {
                            args.push(with_loc(pred.cdr()?, location, true));
                            signature = signature.cdr()?;
                            match signature.as_pair() {
                                Some(next) if next.car().is_pair() => pred = next.car(),
                                _ => break,
                            }
                        }
                        continue;
                    }
                }
            }
            signature = sig.cdr();
            args.push(arg);
            rest = &rest[1..];
        }
        while let Some(sig) = signature.as_pair() {
            let Some(optional) = sig.car().as_pair() else { break };
            args.push(with_loc(optional.cdr(), location, true));
            signature = sig.cdr();
        }
        if !rest.is_empty() || signature.is_pair() {
            return error::wrong_num_args(self.this.get());
        }
        let result = apply(self.function, &args)?;
        let pred = result_spec.as_pair().map_or(result_spec, |p| p.car());
        if apply(pred, &[result])?.is_true() {
            return Ok(with_loc(result, location, false));
        }
        apply(syntax!("music-function-call-error"), &[self.this.get(), result])
    }
}

impl Object for MusicFunction {
    fn type_name(&self) -> &'static str {
        "Music_function"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str(&format!("#<Music function {}>", write_string(self.function)));
    }
    fn apply(&self, _this: Value, args: &[Value]) -> Option<R> {
        Some(self.call(args))
    }
    fn is_procedure(&self) -> bool {
        true
    }
}

pub(crate) fn init() {
    smob_predicate!("ly:music-function?", MusicFunction);
    prim!("ly:music-function-extract", 1, 0, false, |a| {
        Ok(assert_smob::<MusicFunction>("ly_music_function_extract", 1, a[0], "Music_function")?.function())
    });
    prim!("ly:music-function-signature", 1, 0, false, |a| {
        Ok(assert_smob::<MusicFunction>("ly_music_function_signature", 1, a[0], "Music_function")?.signature())
    });
    prim!("ly:make-music-function", 2, 0, false, |a| {
        assert_type(a[0].is_list(), "ly_make_music_function", 1, a[0], "list")?;
        assert_type(a[1].is_procedure(), "ly_make_music_function", 2, a[1], "procedure")?;
        for (n, entry) in a[0].iter().enumerate() {
            let pred = entry.as_pair().map_or(entry, |p| p.car());
            if !pred.is_procedure() {
                return type_error("music-function", n, entry, "music function predicate");
            }
        }
        Ok(MusicFunction::make(a[0], a[1]))
    });
}
