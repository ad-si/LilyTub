//! Property objects: `Prob` and its specialisations `Music` and
//! `Stream_event` (lily/prob.cc, lily/music.cc, lily/stream-event.cc).
//!
//! Upstream uses a C++ class hierarchy; here one type carries a kind tag,
//! so that `ly:prob?` holds for music and events just as it does there.

use std::cell::Cell;

use lilytub_scheme::prims::control::make_procedure_with_setter;
use lilytub_scheme::value::Vector;
use lilytub_scheme::{R, Value, apply, defvar, equal, module, prim, sym};

use crate::duration::Duration;
use crate::general::{assq, camel_case_to_lisp_identifier};
use crate::input::Input;
use crate::moment::Moment;
use crate::pitch::Pitch;
use crate::rational::Rational;
use crate::scm::{assert_smob, assert_type, to_bool, to_i32, to_rational, type_error};
use crate::{lily, program_option, warn};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProbKind {
    Prob,
    Music,
    StreamEvent,
}

pub struct Prob {
    kind: ProbKind,
    type_: Value,
    mutable: Cell<Value>,
    immutable: Cell<Value>,
    /// Music only.
    length_callback: Cell<Value>,
    start_callback: Cell<Value>,
    /// The Scheme object wrapping this prob (`self_scm`).
    this: Cell<Value>,
}

/// `scm_assq_set_x`: updates an entry in place, or adds one at the front.
fn assq_set(alist: Value, key: Value, value: Value) -> Value {
    match assq(key, alist).and_then(|h| h.as_pair()) {
        Some(p) => {
            p.set_cdr(value);
            alist
        }
        None => Value::cons(Value::cons(key, value), alist),
    }
}

/// `ly_deep_copy`: copies pairs and vectors recursively.
pub fn deep_copy(src: Value) -> Value {
    if src.is_pair() {
        let mut items = Vec::new();
        let mut cur = src;
        while let Some(p) = cur.as_pair() {
            items.push(deep_copy(p.car()));
            cur = p.cdr();
        }
        return Value::list_with_tail(&items, deep_copy(cur));
    }
    if let Some(vec) = src.get::<Vector>() {
        return Value::vector(vec.iter().map(deep_copy).collect());
    }
    src
}

/// Copies music objects found in a tree of pairs.
pub fn music_deep_copy(m: Value) -> Value {
    if let Some(mus) = as_music(m) {
        return mus.clone_prob();
    }
    if m.is_pair() {
        let mut items = Vec::new();
        let mut cur = m;
        while let Some(p) = cur.as_pair() {
            items.push(music_deep_copy(p.car()));
            cur = p.cdr();
        }
        return Value::list_with_tail(&items, music_deep_copy(cur));
    }
    m
}

/// Copies stream events found in a tree of pairs.
pub fn event_deep_copy(m: Value) -> Value {
    if let Some(ev) = as_stream_event(m) {
        return ev.clone_prob();
    }
    if let Some(p) = m.as_pair() {
        return Value::cons(event_deep_copy(p.car()), event_deep_copy(p.cdr()));
    }
    m
}

/// Sets `origin` on all music in a tree of pairs.
pub fn set_origin(m: Value, origin: Value) {
    let mut cur = m;
    while let Some(p) = cur.as_pair() {
        set_origin(p.car(), origin);
        cur = p.cdr();
    }
    if let Some(mus) = as_music(cur) {
        mus.set_property(sym!("origin"), origin);
    }
}

fn wrap(prob: Prob) -> &'static Prob {
    let value = Value::foreign(prob);
    let prob = value.downcast::<Prob>().expect("prob");
    prob.this.set(value);
    prob
}

impl Prob {
    /// A plain property object of the given type.
    pub fn new(type_: Value, immutable_init: Value) -> &'static Prob {
        wrap(Prob {
            kind: ProbKind::Prob,
            type_,
            mutable: Cell::new(Value::NIL),
            immutable: Cell::new(immutable_init),
            length_callback: Cell::new(Value::NIL),
            start_callback: Cell::new(Value::NIL),
            this: Cell::new(Value::FALSE),
        })
    }

    /// A music object with the given immutable properties.
    pub fn new_music(init: Value) -> &'static Prob {
        let m = wrap(Prob {
            kind: ProbKind::Music,
            type_: sym!("Music"),
            mutable: Cell::new(Value::NIL),
            immutable: Cell::new(init),
            length_callback: Cell::new(Value::NIL),
            start_callback: Cell::new(Value::NIL),
            this: Cell::new(Value::FALSE),
        });
        let length_callback = m.get_property(sym!("length-callback"));
        m.length_callback.set(if length_callback.is_procedure() {
            length_callback
        } else {
            module::core_ref("ly:music::duration-length-callback")
        });
        m.start_callback.set(m.get_property(sym!("start-callback")));
        m
    }

    /// A stream event of the given class list.
    pub fn new_stream_event(event_class: Value, immutable_props: Value) -> &'static Prob {
        wrap(Prob {
            kind: ProbKind::StreamEvent,
            type_: sym!("Stream_event"),
            mutable: Cell::new(Value::NIL),
            immutable: Cell::new(Value::cons(Value::cons(sym!("class"), event_class), immutable_props)),
            length_callback: Cell::new(Value::NIL),
            start_callback: Cell::new(Value::NIL),
            this: Cell::new(Value::FALSE),
        })
    }

    /// Copies the object: immutable properties are shared, mutable ones
    /// are copied deeply.  Returns the new object's Scheme value.
    pub fn clone_prob(&self) -> Value {
        let copy = wrap(Prob {
            kind: self.kind,
            type_: self.type_,
            mutable: Cell::new(Value::NIL),
            immutable: Cell::new(self.immutable.get()),
            length_callback: Cell::new(self.length_callback.get()),
            start_callback: Cell::new(self.start_callback.get()),
            this: Cell::new(Value::FALSE),
        });
        let mutable = self.mutable.get();
        copy.mutable.set(match self.kind {
            ProbKind::Prob => deep_copy(mutable),
            ProbKind::Music => music_deep_copy(mutable),
            ProbKind::StreamEvent => event_deep_copy(mutable),
        });
        copy.value()
    }

    pub fn value(&self) -> Value {
        self.this.get()
    }

    pub fn kind(&self) -> ProbKind {
        self.kind
    }

    pub fn prob_type(&self) -> Value {
        self.type_
    }

    pub fn class_name(&self) -> &'static str {
        match self.kind {
            ProbKind::Prob => "Prob",
            ProbKind::Music => "Music",
            ProbKind::StreamEvent => "Stream_event",
        }
    }

    pub fn property_alist(&self, mutable: bool) -> Value {
        if mutable { self.mutable.get() } else { self.immutable.get() }
    }

    /// Value of a property; the empty list if it is not set.
    pub fn get_property(&self, sym: Value) -> Value {
        if let Some(p) = assq(sym, self.mutable.get()).and_then(|h| h.as_pair()) {
            return p.cdr();
        }
        assq(sym, self.immutable.get()).and_then(|h| h.as_pair()).map_or(Value::NIL, |p| p.cdr())
    }

    pub fn get(&self, name: &str) -> Value {
        self.get_property(lilytub_scheme::intern(name))
    }

    pub fn set_property(&self, sym: Value, val: Value) {
        if self.kind == ProbKind::Music && program_option::DO_INTERNAL_TYPE_CHECKING.with(Cell::get) {
            // Only diagnostics are wanted here; the assignment proceeds.
            let _ = crate::type_check::type_check_assignment(sym, val, sym!("music-type?"));
        }
        self.mutable.set(assq_set(self.mutable.get(), sym, val));
    }

    pub fn set(&self, name: &str, val: Value) {
        self.set_property(lilytub_scheme::intern(name), val);
    }

    /// The `name` property if it is a symbol, else the class name.
    pub fn name(&self) -> String {
        match self.get_property(sym!("name")).symbol_name() {
            Some(n) => n.to_owned(),
            None => self.class_name().to_owned(),
        }
    }

    /// Location this object was created from; a dummy if unknown.
    pub fn origin(&self) -> Input {
        Input::from_value(self.get_property(sym!("origin"))).unwrap_or_default()
    }

    pub fn set_spot(&self, ip: Input) {
        self.set_property(sym!("origin"), ip.to_value());
    }

    pub fn warning(&self, s: &str) {
        self.origin().warning(s);
    }

    pub fn programming_error(&self, s: &str) {
        self.origin().programming_error(s);
    }

    // ---- music ---------------------------------------------------------

    /// Whether the music's `types` contain `kind`.
    pub fn is_music_type(&self, kind: Value) -> bool {
        self.get_property(sym!("types")).iter().any(|t| t == kind)
    }

    pub fn is_mus_type(&self, kind: &str) -> bool {
        self.is_music_type(lilytub_scheme::intern(kind))
    }

    pub fn get_length(&self) -> R<Moment> {
        if let Some(mom) = self.get_property(sym!("length")).downcast::<Moment>() {
            return Ok(*mom);
        }
        let callback = self.length_callback.get();
        if callback.is_procedure()
            && let Some(mom) = apply(callback, &[self.value()])?.downcast::<Moment>()
        {
            return Ok(*mom);
        }
        Ok(Moment::ZERO)
    }

    pub fn start_mom(&self) -> R<Moment> {
        let callback = self.start_callback.get();
        if callback.is_procedure()
            && let Some(mom) = apply(callback, &[self.value()])?.downcast::<Moment>()
        {
            return Ok(*mom);
        }
        Ok(Moment::ZERO)
    }

    fn generic_to_relative_octave(&self, last: Pitch) -> R<Pitch> {
        let mut last = last;
        let elt = self.get_property(sym!("element"));
        if let Some(old) = self.get_property(sym!("pitch")).downcast::<Pitch>() {
            let mut new_pit = old.to_relative_octave(last);
            let check = self.get_property(sym!("absolute-octave"));
            if lilytub_scheme::number::is_number(check) && new_pit.octave() != to_i32(check) {
                let expected = Pitch::new(to_i32(check), new_pit.notename(), new_pit.alteration());
                warn::warning(&format!("octave check failed; expected \"{expected}\", found: \"{new_pit}\""), "");
                new_pit = expected;
            }
            self.set_property(sym!("pitch"), new_pit.to_value());
            last = new_pit;
        }
        if let Some(m) = as_music(elt) {
            last = m.to_relative_octave(last)?;
        }
        music_list_to_relative(self.get_property(sym!("articulations")), last, true)?;
        music_list_to_relative(self.get_property(sym!("elements")), last, false)
    }

    /// Converts the pitches of this music to absolute ones, given the
    /// previous pitch; returns the pitch to continue from.
    pub fn to_relative_octave(&self, last: Pitch) -> R<Pitch> {
        let callback = self.get_property(sym!("to-relative-callback"));
        if callback.is_procedure() {
            let result = apply(callback, &[self.value(), last.to_value()])?;
            return match result.downcast::<Pitch>() {
                Some(p) => Ok(*p),
                None => type_error("to-relative-callback", 0, result, "Pitch"),
            };
        }
        self.generic_to_relative_octave(last)
    }

    /// Transposes all pitches in the mutable properties, in place.
    pub fn transpose(&self, delta: Pitch) -> R<()> {
        if to_bool(self.get_property(sym!("untransposable"))) {
            return Ok(());
        }
        for entry in self.mutable.get().iter() {
            let Some(e) = entry.as_pair() else { continue };
            let (prop, val) = (e.car(), e.cdr());
            if let Some(p) = val.downcast::<Pitch>() {
                let mut transposed = p.transposed(delta);
                if prop == sym!("tonic") {
                    transposed = Pitch::new(-1, transposed.notename(), transposed.alteration());
                }
                e.set_cdr(transposed.to_value());
            } else if prop == sym!("element") {
                if let Some(m) = val.downcast::<Prob>() {
                    m.transpose(delta)?;
                }
            } else if prop == sym!("elements") || prop == sym!("articulations") {
                for item in val.iter() {
                    if let Some(p) = item.downcast::<Prob>() {
                        p.transpose(delta)?;
                    }
                }
            } else if prop == sym!("pitch-alist") && val.is_pair() {
                e.set_cdr(transpose_key_alist(val, delta)?);
            }
        }
        Ok(())
    }

    /// Converts music to a stream event of the corresponding class.
    pub fn to_event(&self) -> R<&'static Prob> {
        let name = self.get_property(sym!("name"));
        let class_name = lilytub_scheme::intern(&camel_case_to_lisp_identifier(name.symbol_name().unwrap_or("")));
        if !self.is_music_type(class_name) {
            warn::programming_error("Not a music type", "");
        }
        let event_class = apply(lily!("ly:make-event-class"), &[class_name])?;
        let e = Prob::new_stream_event(event_class, self.mutable.get());
        let length = self.get_length()?;
        if !length.is_zero() {
            e.set_property(sym!("length"), length.to_value());
        }
        let articulations = e.get_property(sym!("articulations"));
        if articulations.is_pair() {
            let mut events = Vec::new();
            for art in articulations.iter() {
                if let Some(m) = as_music(art) {
                    events.push(m.to_event()?.value());
                }
            }
            e.set_property(sym!("articulations"), Value::list(&events));
        }
        e.set_property(sym!("music-cause"), self.value());
        Ok(e)
    }

    // ---- stream events ---------------------------------------------------

    pub fn in_event_class(&self, class_name: Value) -> bool {
        self.get_property(sym!("class")).iter().any(|c| c == class_name)
    }

    /// Copies transposable immutable properties to the mutable list.
    pub fn make_transposable(&self) {
        for entry in self.immutable.get().iter() {
            let Some(e) = entry.as_pair() else { continue };
            let (prop, val) = (e.car(), e.cdr());
            let transposable = val.downcast::<Pitch>().is_some()
                || (prop == sym!("element") && as_music(val).is_some())
                || (prop == sym!("elements") && val.is_pair())
                || (prop == sym!("pitch-alist") && val.is_pair());
            if transposable && assq(prop, self.mutable.get()).is_none() {
                self.mutable.set(Value::cons(Value::cons(prop, music_deep_copy(val)), self.mutable.get()));
            }
        }
    }
}

impl lilytub_scheme::Object for Prob {
    fn type_name(&self) -> &'static str {
        "Prob"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str("#<Prob: ");
        out.push_str(&lilytub_scheme::display_string(self.type_));
        out.push_str(" C++: ");
        out.push_str(self.class_name());
        out.push_str(&lilytub_scheme::write_string(self.mutable.get()));
        out.push_str(&lilytub_scheme::write_string(self.immutable.get()));
        out.push_str(" >\n");
    }
    fn equal(&self, other: Value) -> bool {
        // Designed so that copying preserves equality; `origin` is ignored.
        let Some(o) = other.downcast::<Prob>() else { return false };
        if self.kind != o.kind {
            return false;
        }
        let origin = sym!("origin");
        let skip = |mut l: Value| {
            while l.as_pair().and_then(|p| p.car().as_pair()).is_some_and(|e| e.car() == origin) {
                l = l.as_pair().unwrap().cdr();
            }
            l
        };
        for (mut a, mut b) in [(self.immutable.get(), o.immutable.get()), (self.mutable.get(), o.mutable.get())] {
            loop {
                a = skip(a);
                b = skip(b);
                match (a.as_pair(), b.as_pair()) {
                    (None, None) => break,
                    (Some(pa), Some(pb)) => {
                        let (Some(ea), Some(eb)) = (pa.car().as_pair(), pb.car().as_pair()) else { return false };
                        if ea.car() != eb.car() || !equal(ea.cdr(), eb.cdr()) {
                            return false;
                        }
                        a = pa.cdr();
                        b = pb.cdr();
                    }
                    _ => return false,
                }
            }
        }
        true
    }
}

/// Warns that `new_ev` is discarded because `old_ev` was there first,
/// unless the two are equal.
pub fn warn_reassign_event_ptr(old_ev: &Prob, new_ev: &Prob) {
    if lilytub_scheme::equal(old_ev.value(), new_ev.value()) {
        return;
    }
    let class_name = |ev: &Prob| ev.get_property(sym!("class")).car().ok().and_then(|c| c.symbol_name()).unwrap_or("").to_owned();
    old_ev.warning(&format!("conflict with event: `{}'", class_name(old_ev)));
    new_ev.warning(&format!("discarding event: `{}'", class_name(new_ev)));
}

/// Assigns to `slot` at most once; returns whether it happened, and
/// warns (with some exceptions) about attempted reassignments.
pub fn assign_event_once(slot: &Cell<Option<&'static Prob>>, new_ev: &'static Prob) -> bool {
    match slot.get() {
        None => {
            slot.set(Some(new_ev));
            true
        }
        Some(old_ev) => {
            warn_reassign_event_ptr(old_ev, new_ev);
            false
        }
    }
}

pub fn as_prob(v: Value) -> Option<&'static Prob> {
    v.downcast::<Prob>()
}

/// `unsmob<Music>`.
pub fn as_music(v: Value) -> Option<&'static Prob> {
    v.downcast::<Prob>().filter(|p| p.kind == ProbKind::Music)
}

/// `unsmob<Stream_event>`.
pub fn as_stream_event(v: Value) -> Option<&'static Prob> {
    v.downcast::<Prob>().filter(|p| p.kind == ProbKind::StreamEvent)
}

pub fn music_arg(subr: &str, pos: usize, v: Value) -> R<&'static Prob> {
    match as_music(v) {
        Some(m) => Ok(m),
        None => type_error(subr, pos, v, "Music"),
    }
}

pub fn stream_event_arg(subr: &str, pos: usize, v: Value) -> R<&'static Prob> {
    match as_stream_event(v) {
        Some(e) => Ok(e),
        None => type_error(subr, pos, v, "Stream_event"),
    }
}

/// `(make-music sym)` from the `(lily)` module.
pub fn make_music_by_name(name: &str) -> R<&'static Prob> {
    let v = apply(lily!("make-music"), &[lilytub_scheme::intern(name)])?;
    music_arg("make-music", 0, v)
}

/// Makes each music in the list relative to the previous one; returns the
/// pitch of the first or of the last element.
pub fn music_list_to_relative(list: Value, p: Pitch, ret_first: bool) -> R<Pitch> {
    let mut first = p;
    let mut last = p;
    let mut count = 0;
    for item in list.iter() {
        if let Some(m) = as_music(item) {
            last = m.to_relative_octave(last)?;
            if count == 0 {
                first = last;
            }
            count += 1;
        }
    }
    Ok(if ret_first { first } else { last })
}

/// Transposes a key signature alist, whose keys are steps or
/// `(octave . step)` pairs.
pub fn transpose_key_alist(alist: Value, p: Pitch) -> R<Value> {
    let mut out = Vec::new();
    for entry in alist.iter() {
        let Some(e) = entry.as_pair() else { continue };
        let (key, alter) = (e.car(), e.cdr());
        if let Some(k) = key.as_pair() {
            let orig = Pitch::new(to_i32(k.car()), to_i32(k.cdr()), to_rational(alter)).transposed(p);
            let new_key = Value::cons(Value::int(orig.octave() as i64), Value::int(orig.notename() as i64));
            out.push(Value::cons(new_key, crate::scm::from_rational(orig.alteration())?));
        } else if lilytub_scheme::number::is_number(key) {
            let orig = Pitch::new(0, to_i32(key), to_rational(alter)).transposed(p);
            out.push(Value::cons(Value::int(orig.notename() as i64), crate::scm::from_rational(orig.alteration())?));
        }
    }
    Ok(Value::list(&out))
}

fn optional(a: &[Value], i: usize) -> Option<Value> {
    a.get(i).copied().filter(|v| !v.is_undefined())
}

fn prob_property(subr: &str, a: &[Value]) -> R {
    let prob = assert_smob::<Prob>(subr, 1, a[0], "Prob")?;
    assert_type(a[1].is_symbol(), subr, 2, a[1], "symbol")?;
    let value = prob.get_property(a[1]);
    Ok(if value.is_nil() { optional(a, 2).unwrap_or(Value::NIL) } else { value })
}

fn prob_set_property(subr: &str, a: &[Value]) -> R {
    let prob = assert_smob::<Prob>(subr, 1, a[0], "Prob")?;
    assert_type(a[1].is_symbol(), subr, 2, a[1], "symbol")?;
    prob.set_property(a[1], optional(a, 2).unwrap_or(Value::UNSPECIFIED));
    Ok(Value::UNSPECIFIED)
}

/// Origin argument of `ly:music-deep-copy` and `ly:set-origin!`: a
/// location, or music whose location is used.
fn origin_arg(subr: &str, origin: Value) -> R<Option<Value>> {
    let origin = match as_music(origin) {
        Some(m) => m.get_property(sym!("origin")),
        None => origin,
    };
    if origin.is_false() || origin.is_nil() {
        return Ok(None);
    }
    assert_smob::<Input>(subr, 2, origin, "Input")?;
    Ok(Some(origin))
}

pub(crate) fn init() {
    // ---- prob ------------------------------------------------------------
    prim!("ly:prob?", 1, 0, false, |a| Ok(Value::bool(as_prob(a[0]).is_some())));
    let prob_set = prim!("ly:prob-set-property!", 2, 1, false, |a| prob_set_property("ly_prob_set_property_x", a));
    let prob_get = prim!("ly:prob-property", 2, 1, false, |a| prob_property("ly_prob_property", a));
    defvar("ly:prob-property", make_procedure_with_setter(prob_get, prob_set));
    prim!("ly:prob-property?", 2, 0, false, |a| {
        Ok(Value::bool(prob_property("ly_prob_property", &[a[0], a[1], Value::FALSE])? == Value::TRUE))
    });
    prim!("ly:prob-type?", 2, 0, false, |a| Ok(Value::bool(as_prob(a[0]).is_some_and(|p| p.prob_type() == a[1]))));
    prim!("ly:make-prob", 2, 0, true, |a| {
        let prob = Prob::new(a[0], a[1]);
        for &[key, value] in a[2..].as_chunks::<2>().0 {
            prob.set_property(key, value);
        }
        Ok(prob.value())
    });
    prim!("ly:prob-mutable-properties", 1, 0, false, |a| {
        Ok(assert_smob::<Prob>("ly_prob_mutable_properties", 1, a[0], "Prob")?.property_alist(true))
    });
    prim!("ly:prob-immutable-properties", 1, 0, false, |a| {
        Ok(assert_smob::<Prob>("ly_prob_immutable_properties", 1, a[0], "Prob")?.property_alist(false))
    });

    // ---- music -----------------------------------------------------------
    prim!("ly:music::duration-length-callback", 1, 0, false, |a| {
        let me = music_arg("ly:music::duration-length-callback", 1, a[0])?;
        let length = me.get_property(sym!("duration")).downcast::<Duration>().map_or(Rational::ZERO, Duration::length);
        Ok(Moment::from_main(length).to_value())
    });
    prim!("ly:music-length", 1, 0, false, |a| Ok(music_arg("ly_music_length", 1, a[0])?.get_length()?.to_value()));
    let music_set = prim!("ly:music-set-property!", 3, 0, false, |a| {
        music_arg("ly_music_set_property_x", 1, a[0])?;
        prob_set_property("ly_prob_set_property_x", a)
    });
    let music_get = prim!("ly:music-property", 2, 1, false, |a| {
        music_arg("ly_music_property", 1, a[0])?;
        prob_property("ly_prob_property", a)
    });
    defvar("ly:music-property", make_procedure_with_setter(music_get, music_set));
    prim!("ly:music-start", 1, 0, false, |a| Ok(music_arg("ly_music_start", 1, a[0])?.start_mom()?.to_value()));
    prim!("ly:make-music", 1, 0, false, |a| Ok(Prob::new_music(a[0]).value()));
    prim!("ly:music?", 1, 0, false, |a| Ok(Value::bool(as_music(a[0]).is_some())));
    prim!("ly:event?", 1, 0, false, |a| Ok(Value::bool(as_music(a[0]).is_some_and(|m| m.is_mus_type("post-event")))));
    prim!("ly:music-mutable-properties", 1, 0, false, |a| { Ok(music_arg("ly_music_mutable_properties", 1, a[0])?.property_alist(true)) });
    prim!("ly:music-list?", 1, 0, false, |a| Ok(Value::bool(a[0].is_list() && a[0].iter().all(|m| as_music(m).is_some()))));
    prim!("ly:music-deep-copy", 1, 1, false, |a| {
        let copy = music_deep_copy(a[0]);
        if let Some(origin) = optional(a, 1)
            && let Some(location) = origin_arg("ly_music_deep_copy", origin)?
        {
            set_origin(copy, location);
        }
        Ok(copy)
    });
    prim!("ly:set-origin!", 1, 1, false, |a| {
        let origin = match optional(a, 1) {
            Some(o) => o,
            None => apply(module::core_ref("fluid-ref"), &[lily!("%location")])?,
        };
        if let Some(location) = origin_arg("ly_set_origin_x", origin)? {
            set_origin(a[0], location);
        }
        Ok(a[0])
    });
    prim!("ly:music-transpose", 2, 0, false, |a| {
        let m = music_arg("ly_music_transpose", 1, a[0])?;
        let p = assert_smob::<Pitch>("ly_music_transpose", 2, a[1], "Pitch")?;
        m.transpose(*p)?;
        Ok(a[0])
    });
    prim!("ly:make-music-relative!", 2, 0, false, |a| {
        let m = music_arg("ly_make_music_relative_x", 1, a[0])?;
        let start = *assert_smob::<Pitch>("ly_make_music_relative_x", 2, a[1], "Pitch")?;
        Ok(m.to_relative_octave(start)?.to_value())
    });
    prim!("ly:music-duration-length", 1, 0, false, |a| {
        let m = music_arg("ly_music_duration_length", 1, a[0])?;
        let len = match m.get_property(sym!("duration")).downcast::<Duration>() {
            Some(d) => Moment::from_main(d.length()),
            None => {
                warn::programming_error("music has no duration", "");
                Moment::ZERO
            }
        };
        Ok(len.to_value())
    });
    prim!("ly:music-duration-compress", 2, 0, false, |a| {
        let m = music_arg("ly_music_duration_compress", 1, a[0])?;
        let factor = assert_smob::<Moment>("ly_music_duration_compress", 2, a[1], "Moment")?;
        if let Some(d) = m.get_property(sym!("duration")).downcast::<Duration>() {
            m.set_property(sym!("duration"), d.compressed(factor.main_part).to_value());
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:transpose-key-alist", 2, 0, false, |a| {
        let p = *assert_smob::<Pitch>("ly_transpose_key_alist", 2, a[1], "Pitch")?;
        transpose_key_alist(a[0], p)
    });

    // ---- stream events ---------------------------------------------------
    prim!("ly:stream-event?", 1, 0, false, |a| Ok(Value::bool(as_stream_event(a[0]).is_some())));
    prim!("ly:make-stream-event", 1, 1, false, |a| {
        assert_type(a[0].is_pair(), "ly_make_stream_event", 1, a[0], "pair")?;
        let props = optional(a, 1).unwrap_or(Value::NIL);
        assert_type(props.is_pair() || props.is_nil(), "ly_make_stream_event", 2, props, "list")?;
        Ok(Prob::new_stream_event(a[0], props).value())
    });
    prim!("ly:event-property", 2, 1, false, |a| {
        stream_event_arg("ly_event_property", 1, a[0])?;
        prob_property("ly_prob_property", a)
    });
    prim!("ly:event-set-property!", 3, 0, false, |a| {
        stream_event_arg("ly_event_set_property_x", 1, a[0])?;
        prob_set_property("ly_prob_set_property_x", a)
    });
    prim!("ly:event-deep-copy", 1, 0, false, |a| Ok(event_deep_copy(a[0])));
}
