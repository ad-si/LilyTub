//! The GOOPS subset LilyPond uses (classes with slots, generic functions
//! dispatching on argument classes, methods extending primitives), and
//! SRFI-9 style records.

use std::cell::{Cell, RefCell};

use rustc_hash::FxHashMap;

use crate::compile::{Compiler, defrewrite};
use crate::error::{self, R};
use crate::eval::apply;
use crate::module::{core_ref, defvar};
use crate::syntax::{core_id as k, is_identifier, strip};
use crate::value::{Closure, Keyword, Object, Primitive, V, Value, intern};
use crate::{number, port, printer, sym};

pub struct SlotDef {
    name: Value,
    init_keyword: Value,
    init_value: Option<Value>,
    init_thunk: Option<Value>,
}

pub struct Class {
    pub name: Value,
    /// Class precedence list, starting with the class itself.
    cpl: RefCell<Vec<Value>>,
    slots: Vec<SlotDef>,
}

impl Object for Class {
    fn type_name(&self) -> &'static str {
        "class"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str("#<<class> ");
        out.push_str(&printer::display_string(self.name));
        out.push('>');
    }
}

pub struct Instance {
    pub class: Value,
    slots: Box<[Cell<Value>]>,
}

impl Object for Instance {
    fn type_name(&self) -> &'static str {
        "instance"
    }
    fn print(&self, out: &mut String, write: bool) {
        // Honour user-defined `write`/`display` methods.
        let this = self_value(self);
        let op = if write { "write" } else { "display" };
        if let Some(this) = this
            && let Some(method) = primitive_method(op, &[this, Value::FALSE]).or_else(|| primitive_method("write", &[this, Value::FALSE]))
        {
            let p = port::open_output_string();
            if apply(method, &[this, p]).is_ok() {
                out.push_str(&port::as_port(p).unwrap().buffer_contents().unwrap_or_default());
                return;
            }
        }
        let class_name = self.class.downcast::<Class>().map_or(String::new(), |c| printer::display_string(c.name));
        out.push_str(&format!("#<{class_name} {:x}>", self as *const Instance as usize));
    }
}

thread_local! {
    /// Instance address -> wrapping value, so that printing can dispatch.
    static INSTANCES: RefCell<FxHashMap<usize, Value>> = RefCell::new(FxHashMap::default());
    static BUILTIN_CLASSES: RefCell<FxHashMap<&'static str, Value>> = RefCell::new(FxHashMap::default());
    /// Methods added to primitive procedures, by primitive name.
    static PRIMITIVE_METHODS: RefCell<FxHashMap<&'static str, Vec<Method>>> = RefCell::new(FxHashMap::default());
}

fn self_value(instance: &Instance) -> Option<Value> {
    INSTANCES.with(|i| i.borrow().get(&(instance as *const Instance as usize)).copied())
}

#[derive(Clone)]
struct Method {
    specializers: Vec<Value>,
    rest: bool,
    proc: Value,
}

pub struct Generic {
    name: Value,
    methods: RefCell<Vec<Method>>,
    /// Called when no method applies; `#f` if none.
    default: Value,
    setter: Cell<Value>,
}

impl Object for Generic {
    fn type_name(&self) -> &'static str {
        "generic"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str(&format!("#<<generic> {} ({})>", printer::display_string(self.name), self.methods.borrow().len()));
    }
    fn apply(&self, this: Value, args: &[Value]) -> Option<R> {
        let chosen = select_method(&self.methods.borrow(), args);
        Some(match chosen {
            Some(proc) => apply(proc, args),
            None if self.default.is_true() => apply(self.default, args),
            None => error::scm_error(
                sym!("goops-error"),
                "",
                "No applicable method for ~S in call ~S",
                Value::list(&[this, Value::cons(self.name, Value::list(args))]),
                Value::FALSE,
            ),
        })
    }
    fn is_procedure(&self) -> bool {
        true
    }
}

fn make_class(name: &str, supers: &[Value], slots: Vec<SlotDef>) -> Value {
    let class = Value::foreign(Class { name: intern(name), cpl: RefCell::new(Vec::new()), slots });
    let mut cpl = vec![class];
    for &s in supers {
        if let Some(sc) = s.downcast::<Class>() {
            for &c in sc.cpl.borrow().iter() {
                if !cpl.contains(&c) {
                    cpl.push(c);
                }
            }
        }
    }
    // Keep the root class last.
    if let Some(top) = cpl.iter().position(|c| c.downcast::<Class>().is_some_and(|c| c.name == sym!("<top>")))
        && top != cpl.len() - 1
    {
        let t = cpl.remove(top);
        cpl.push(t);
    }
    *class.downcast::<Class>().unwrap().cpl.borrow_mut() = cpl;
    class
}

fn builtin(name: &'static str) -> Value {
    BUILTIN_CLASSES.with(|b| b.borrow().get(name).copied()).unwrap_or_else(|| panic!("unknown builtin class {name}"))
}

fn define_builtin(name: &'static str, supers: &[&'static str]) -> Value {
    let supers: Vec<Value> = supers.iter().map(|s| builtin(s)).collect();
    let class = make_class(name, &supers, Vec::new());
    BUILTIN_CLASSES.with(|b| b.borrow_mut().insert(name, class));
    defvar(name, class);
    class
}

/// The class of objects of a Rust-defined type: `<TypeName>`.
pub fn foreign_class(type_name: &'static str) -> Value {
    let existing = BUILTIN_CLASSES.with(|b| b.borrow().get(type_name).copied());
    if let Some(c) = existing {
        return c;
    }
    let class = make_class(&format!("<{type_name}>"), &[builtin("<top>")], Vec::new());
    BUILTIN_CLASSES.with(|b| b.borrow_mut().insert(type_name, class));
    class
}

pub fn class_of(v: Value) -> Value {
    match v.view() {
        V::Int(_) | V::Big(_) => builtin("<integer>"),
        V::Ratio(_) => builtin("<fraction>"),
        V::Real(_) => builtin("<real>"),
        V::Complex(_) => builtin("<complex>"),
        V::Bool(_) => builtin("<boolean>"),
        V::Nil => builtin("<null>"),
        V::Char(_) => builtin("<char>"),
        V::Pair(_) => builtin("<pair>"),
        V::Sym(_) => builtin("<symbol>"),
        V::Keyword(_) => builtin("<keyword>"),
        V::Str(_) => builtin("<string>"),
        V::Vector(_) => builtin("<vector>"),
        V::Closure(_) | V::Prim(_) => builtin("<procedure>"),
        V::Foreign(obj) => {
            if let Some(instance) = v.downcast::<Instance>() {
                instance.class
            } else if v.downcast::<Class>().is_some() {
                builtin("<class>")
            } else if v.downcast::<Generic>().is_some() {
                builtin("<generic>")
            } else if obj.is_procedure() {
                builtin("<procedure>")
            } else {
                foreign_class(obj.type_name())
            }
        }
        _ => builtin("<top>"),
    }
}

fn is_a(v: Value, class: Value) -> bool {
    class_of(v).downcast::<Class>().is_some_and(|c| c.cpl.borrow().contains(&class))
}

/// Position of `specializer` in the precedence list of `arg`'s class.
fn specificity(arg: Value, specializer: Value) -> Option<usize> {
    class_of(arg).downcast::<Class>()?.cpl.borrow().iter().position(|c| *c == specializer)
}

fn select_method(methods: &[Method], args: &[Value]) -> Option<Value> {
    let mut best: Option<(Vec<usize>, Value)> = None;
    for m in methods {
        let n = m.specializers.len();
        if args.len() < n || (!m.rest && args.len() != n) {
            continue;
        }
        let Some(rank) = m.specializers.iter().zip(args).map(|(s, a)| specificity(*a, *s)).collect::<Option<Vec<usize>>>() else {
            continue;
        };
        match &best {
            Some((best_rank, _)) if *best_rank <= rank => {}
            _ => best = Some((rank, m.proc)),
        }
    }
    best.map(|(_, proc)| proc)
}

fn primitive_method(name: &str, args: &[Value]) -> Option<Value> {
    PRIMITIVE_METHODS.with(|p| {
        let p = p.borrow();
        let methods = p.get(name)?;
        // Arguments that only exist to pick the method (like the port of
        // `write`) may be placeholders, so match on the leading arguments.
        let mut best: Option<(Vec<usize>, Value)> = None;
        for m in methods {
            if m.specializers.len() != args.len() && !(m.rest && m.specializers.len() <= args.len()) {
                continue;
            }
            let rank: Option<Vec<usize>> = m
                .specializers
                .iter()
                .zip(args)
                .map(|(s, a)| if *s == builtin("<top>") { Some(usize::MAX) } else { specificity(*a, *s) })
                .collect();
            let Some(rank) = rank else { continue };
            // A method specialised only on <top> never overrides a primitive.
            if rank.iter().all(|r| *r == usize::MAX) {
                continue;
            }
            match &best {
                Some((best_rank, _)) if *best_rank <= rank => {}
                _ => best = Some((rank, m.proc)),
            }
        }
        best.map(|(_, proc)| proc)
    })
}

fn arith_fallback(name: &'static str, args: &[Value]) -> Option<R> {
    let method = primitive_method(name, args)?;
    Some(apply(method, args))
}

/// Setter of a slot accessor, if `v` is one.
pub fn accessor_setter(v: Value) -> Option<Value> {
    let setter = v.downcast::<Generic>()?.setter.get();
    if setter.is_true() { Some(setter) } else { None }
}

/// `equal?` extension point for user-defined methods.
pub fn equal_fallback(a: Value, b: Value) -> bool {
    match primitive_method("equal?", &[a, b]) {
        Some(method) => apply(method, &[a, b]).is_ok_and(|v| v.is_true()),
        None => false,
    }
}

fn class_arg(subr: &str, pos: usize, v: Value) -> R<&'static Class> {
    match v.downcast::<Class>() {
        Some(c) => Ok(c),
        None => error::wrong_type_expecting(subr, pos, "class", v),
    }
}

fn slot_index(subr: &str, instance: &Instance, name: Value) -> R<usize> {
    let class = instance.class.downcast::<Class>().expect("class");
    match class.slots.iter().position(|s| s.name == name) {
        Some(i) => Ok(i),
        None => error::scm_error(
            sym!("goops-error"),
            subr,
            "No slot with name `~S' in object ~S",
            Value::list(&[name, instance.class]),
            Value::FALSE,
        ),
    }
}

fn instance_arg(subr: &str, v: Value) -> R<&'static Instance> {
    match v.downcast::<Instance>() {
        Some(i) => Ok(i),
        None => error::wrong_type_expecting(subr, 1, "instance", v),
    }
}

fn slot_ref(subr: &str, obj: Value, name: Value) -> R {
    let instance = instance_arg(subr, obj)?;
    let v = instance.slots[slot_index(subr, instance, name)?].get();
    if v.is_undefined() {
        return error::scm_error(sym!("goops-error"), subr, "Slot `~S' is unbound in object ~S", Value::list(&[name, obj]), Value::FALSE);
    }
    Ok(v)
}

fn slot_set(subr: &str, obj: Value, name: Value, value: Value) -> R {
    let instance = instance_arg(subr, obj)?;
    instance.slots[slot_index(subr, instance, name)?].set(value);
    Ok(Value::UNSPECIFIED)
}

fn make_instance(class_value: Value, initargs: &[Value]) -> R {
    let class = class_arg("make", 1, class_value)?;
    let mut slots = Vec::with_capacity(class.slots.len());
    for slot in &class.slots {
        let mut value = Value::UNDEFINED;
        if slot.init_keyword.is_true() {
            let mut i = 0;
            while i + 1 < initargs.len() {
                if initargs[i] == slot.init_keyword {
                    value = initargs[i + 1];
                    break;
                }
                i += 2;
            }
        }
        if value.is_undefined() {
            if let Some(v) = slot.init_value {
                value = v;
            } else if let Some(thunk) = slot.init_thunk {
                value = apply(thunk, &[])?;
            }
        }
        slots.push(Cell::new(value));
    }
    let value = Value::foreign(Instance { class: class_value, slots: slots.into_boxed_slice() });
    let instance = value.downcast::<Instance>().unwrap();
    INSTANCES.with(|i| i.borrow_mut().insert(instance as *const Instance as usize, value));
    Ok(value)
}

fn keyword_name(v: Value) -> Option<&'static str> {
    v.get::<Keyword>().and_then(|kw| kw.symbol.symbol_name())
}

fn add_method(target: Value, name: Value, method: Method) -> R {
    if let Some(g) = target.downcast::<Generic>() {
        let mut methods = g.methods.borrow_mut();
        methods.retain(|m| !(m.specializers == method.specializers && m.rest == method.rest));
        methods.push(method);
        return Ok(target);
    }
    if let Some(p) = target.get::<Primitive>() {
        PRIMITIVE_METHODS.with(|pm| {
            let mut pm = pm.borrow_mut();
            let methods = pm.entry(p.name).or_default();
            methods.retain(|m| !(m.specializers == method.specializers && m.rest == method.rest));
            methods.push(method);
        });
        return Ok(target);
    }
    let default = if target.is_procedure() { target } else { Value::FALSE };
    Ok(Value::foreign(Generic { name, methods: RefCell::new(vec![method]), default, setter: Cell::new(Value::FALSE) }))
}

// ---- records ----------------------------------------------------------------

pub struct RecordType {
    name: Value,
    fields: Vec<Value>,
}

impl Object for RecordType {
    fn type_name(&self) -> &'static str {
        "record-type"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str(&format!("#<record-type {}>", printer::display_string(self.name)));
    }
}

pub struct Record {
    rtd: Value,
    fields: Box<[Cell<Value>]>,
}

impl Object for Record {
    fn type_name(&self) -> &'static str {
        "record"
    }
    fn print(&self, out: &mut String, _write: bool) {
        let rtd = self.rtd.downcast::<RecordType>().expect("record type");
        let name = printer::display_string(rtd.name);
        out.push_str("#<");
        out.push_str(name.trim_start_matches('<').trim_end_matches('>'));
        for (field, value) in rtd.fields.iter().zip(self.fields.iter()) {
            out.push_str(&format!(" {}: {}", printer::display_string(*field), printer::write_string(value.get())));
        }
        out.push('>');
    }
    fn equal(&self, other: Value) -> bool {
        other.downcast::<Record>().is_some_and(|o| {
            o.rtd == self.rtd && self.fields.iter().zip(o.fields.iter()).all(|(a, b)| crate::value::equal(a.get(), b.get()))
        })
    }
}

fn rtd_arg(subr: &str, v: Value) -> R<&'static RecordType> {
    match v.downcast::<RecordType>() {
        Some(r) => Ok(r),
        None => error::wrong_type_expecting(subr, 1, "record type", v),
    }
}

fn field_index(subr: &str, rtd: &RecordType, field: Value) -> R<usize> {
    match rtd.fields.iter().position(|f| *f == field) {
        Some(i) => Ok(i),
        None => error::misc(subr, "no such field: ~S", &[field]),
    }
}

// ---- syntax -----------------------------------------------------------------

fn l(items: &[Value]) -> Value {
    Value::list(items)
}

fn quote(v: Value) -> Value {
    l(&[k("quote"), v])
}

fn existing(name: Value) -> Value {
    l(&[k("if"), l(&[core_ref("defined?"), quote(name)]), name, Value::FALSE])
}

fn r_define_class(_: &Compiler, x: Value) -> R<Value> {
    let Some(items) = x.list_to_vec().filter(|i| i.len() >= 3) else { return error::syntax("bad define-class", strip(x)) };
    let name = items[1];
    let mut supers = vec![core_ref("list")];
    supers.extend(items[2].list_to_vec().unwrap_or_default());
    let mut slot_specs = vec![core_ref("list")];
    let mut extra = Vec::new();
    let mut i = 3;
    while i < items.len() {
        let spec = items[i];
        if spec.is::<Keyword>() {
            // Class options such as #:metaclass are ignored.
            i += 2;
            continue;
        }
        i += 1;
        let parts = if is_identifier(spec) { vec![spec] } else { spec.list_to_vec().unwrap_or_default() };
        let Some(&slot) = parts.first() else { return error::syntax("bad slot definition", strip(spec)) };
        let mut out = vec![core_ref("list"), quote(slot)];
        let mut j = 1;
        while j + 1 < parts.len() {
            let value = parts[j + 1];
            match keyword_name(parts[j]) {
                Some("init-value") | Some("init-keyword") | Some("init-thunk") => {
                    out.push(parts[j]);
                    out.push(value);
                }
                Some("init-form") => {
                    out.push(crate::keyword_str("init-thunk"));
                    out.push(l(&[k("lambda"), Value::NIL, value]));
                }
                Some(kind @ ("accessor" | "getter" | "setter")) => {
                    let helper = core_ref("%define-accessor");
                    extra.push(l(&[
                        k("define"),
                        value,
                        l(&[helper, quote(value), existing(value), name, quote(slot), quote(intern(kind))]),
                    ]));
                }
                _ => {}
            }
            j += 2;
        }
        slot_specs.push(l(&out));
    }
    let mut forms = vec![k("begin"), l(&[k("define"), name, l(&[core_ref("%make-class"), quote(name), l(&supers), l(&slot_specs)])])];
    forms.extend(extra);
    Ok(l(&forms))
}

fn r_define_method(_: &Compiler, x: Value) -> R<Value> {
    // (define-method (name (arg class) arg ... . rest) body ...)
    let Some(items) = x.list_to_vec().filter(|i| i.len() >= 3) else { return error::syntax("bad define-method", strip(x)) };
    let Some(head) = items[1].as_pair() else { return error::syntax("bad define-method", strip(x)) };
    let name = head.car();
    let mut formals = Vec::new();
    let mut specializers = vec![core_ref("list")];
    let mut cur = head.cdr();
    while let Some(p) = cur.as_pair() {
        match p.car().list_to_vec() {
            Some(spec) if spec.len() == 2 => {
                formals.push(spec[0]);
                specializers.push(spec[1]);
            }
            _ => {
                formals.push(p.car());
                specializers.push(k("<top>"));
            }
        }
        cur = p.cdr();
    }
    let has_rest = !cur.is_nil();
    let lambda = Value::cons(k("lambda"), Value::cons(Value::list_with_tail(&formals, cur), l(&items[2..])));
    // `(setter accessor)` as a method name is not needed by LilyPond.
    if !is_identifier(name) {
        return error::syntax("unsupported define-method target", strip(x));
    }
    Ok(l(&[
        k("define"),
        name,
        l(&[core_ref("%define-method"), quote(name), existing(name), l(&specializers), Value::bool(has_rest), lambda]),
    ]))
}

fn r_define_generic(_: &Compiler, x: Value) -> R<Value> {
    let Some(items) = x.list_to_vec().filter(|i| i.len() == 2) else { return error::syntax("bad define-generic", strip(x)) };
    Ok(l(&[k("define"), items[1], l(&[core_ref("%make-generic"), quote(items[1]), existing(items[1])])]))
}

pub(crate) fn init() {
    use crate::prim;

    define_builtin("<top>", &[]);
    define_builtin("<object>", &["<top>"]);
    define_builtin("<class>", &["<object>"]);
    define_builtin("<generic>", &["<object>"]);
    define_builtin("<number>", &["<top>"]);
    define_builtin("<complex>", &["<number>"]);
    define_builtin("<real>", &["<complex>"]);
    define_builtin("<fraction>", &["<real>"]);
    define_builtin("<integer>", &["<real>"]);
    define_builtin("<boolean>", &["<top>"]);
    define_builtin("<char>", &["<top>"]);
    define_builtin("<list>", &["<top>"]);
    define_builtin("<pair>", &["<list>"]);
    define_builtin("<null>", &["<list>"]);
    define_builtin("<symbol>", &["<top>"]);
    define_builtin("<keyword>", &["<top>"]);
    define_builtin("<string>", &["<top>"]);
    define_builtin("<vector>", &["<top>"]);
    define_builtin("<procedure>", &["<top>"]);
    define_builtin("<hashtable>", &["<top>"]);
    number::set_arith_fallback(arith_fallback);

    defrewrite("define-class", r_define_class);
    defrewrite("define-method", r_define_method);
    defrewrite("define-generic", r_define_generic);

    // (%make-class name supers ((slot option value ...) ...))
    prim!("%make-class", 3, 0, false, |a| {
        let supers = a[1].list_to_vec().unwrap_or_default();
        let mut slots: Vec<SlotDef> = Vec::new();
        for s in &supers {
            for inherited in &class_arg("define-class", 2, *s)?.slots {
                if !slots.iter().any(|x| x.name == inherited.name) {
                    slots.push(SlotDef {
                        name: inherited.name,
                        init_keyword: inherited.init_keyword,
                        init_value: inherited.init_value,
                        init_thunk: inherited.init_thunk,
                    });
                }
            }
        }
        for spec in a[2].iter() {
            let parts = spec.list_to_vec().unwrap_or_default();
            let mut def = SlotDef { name: parts[0], init_keyword: Value::FALSE, init_value: None, init_thunk: None };
            let mut i = 1;
            while i + 1 < parts.len() {
                match keyword_name(parts[i]) {
                    Some("init-value") => def.init_value = Some(parts[i + 1]),
                    Some("init-keyword") => def.init_keyword = parts[i + 1],
                    Some("init-thunk") => def.init_thunk = Some(parts[i + 1]),
                    _ => {}
                }
                i += 2;
            }
            slots.retain(|x| x.name != def.name);
            slots.push(def);
        }
        let supers = if supers.is_empty() { vec![builtin("<object>")] } else { supers };
        Ok(make_class(a[0].symbol_name().unwrap_or("<anonymous>"), &supers, slots))
    });
    // (%define-accessor name existing class slot kind)
    prim!("%define-accessor", 5, 0, false, |a| {
        let (name, class, slot) = (a[0], a[2], a[3]);
        let kind = a[4].symbol_name().unwrap_or("accessor");
        let getter = crate::prims::native("slot-getter", move |args| match args {
            [obj] => slot_ref("slot-ref", *obj, slot),
            _ => error::misc("slot-ref", "expected one argument", &[]),
        });
        let setter = crate::prims::native("slot-setter", move |args| match args {
            [obj, value] => slot_set("slot-set!", *obj, slot, *value),
            _ => error::misc("slot-set!", "expected two arguments", &[]),
        });
        if kind == "setter" {
            return add_method(a[1], name, Method { specializers: vec![class, builtin("<top>")], rest: false, proc: setter });
        }
        let generic = add_method(a[1], name, Method { specializers: vec![class], rest: false, proc: getter })?;
        if kind == "accessor"
            && let Some(g) = generic.downcast::<Generic>()
        {
            let setter_generic =
                add_method(g.setter.get(), name, Method { specializers: vec![class, builtin("<top>")], rest: false, proc: setter })?;
            g.setter.set(setter_generic);
        }
        Ok(generic)
    });
    // (%define-method name existing specializers rest? procedure)
    prim!("%define-method", 5, 0, false, |a| {
        let specializers = a[2].list_to_vec().unwrap_or_default();
        for s in &specializers {
            class_arg("define-method", 1, *s)?;
        }
        if let Some(c) = a[4].get::<Closure>()
            && c.code.name.get().is_false()
        {
            c.code.name.set(a[0]);
        }
        add_method(a[1], a[0], Method { specializers, rest: a[3].is_true(), proc: a[4] })
    });
    prim!("%make-generic", 2, 0, false, |a| {
        if a[1].downcast::<Generic>().is_some() {
            return Ok(a[1]);
        }
        let default = if a[1].is_procedure() { a[1] } else { Value::FALSE };
        Ok(Value::foreign(Generic { name: a[0], methods: RefCell::new(Vec::new()), default, setter: Cell::new(Value::FALSE) }))
    });
    prim!("make", 1, 0, true, |a| make_instance(a[0], &a[1..]));
    prim!("make-instance", 1, 0, true, |a| make_instance(a[0], &a[1..]));
    prim!("slot-ref", 2, 0, false, |a| slot_ref("slot-ref", a[0], a[1]));
    prim!("slot-set!", 3, 0, false, |a| slot_set("slot-set!", a[0], a[1], a[2]));
    prim!("slot-bound?", 2, 0, false, |a| {
        let instance = instance_arg("slot-bound?", a[0])?;
        Ok(Value::bool(!instance.slots[slot_index("slot-bound?", instance, a[1])?].get().is_undefined()))
    });
    prim!("slot-exists?", 2, 0, false, |a| {
        let instance = instance_arg("slot-exists?", a[0])?;
        let class = instance.class.downcast::<Class>().expect("class");
        Ok(Value::bool(class.slots.iter().any(|s| s.name == a[1])))
    });
    prim!("class-of", 1, 0, false, |a| Ok(class_of(a[0])));
    prim!("is-a?", 2, 0, false, |a| {
        class_arg("is-a?", 2, a[1])?;
        Ok(Value::bool(is_a(a[0], a[1])))
    });
    prim!("class-name", 1, 0, false, |a| Ok(class_arg("class-name", 1, a[0])?.name));
    prim!("class-slots", 1, 0, false, |a| {
        Ok(Value::list(&class_arg("class-slots", 1, a[0])?.slots.iter().map(|s| Value::list(&[s.name])).collect::<Vec<_>>()))
    });
    prim!("class-direct-supers", 1, 0, false, |a| {
        let cpl = class_arg("class-direct-supers", 1, a[0])?.cpl.borrow();
        Ok(Value::list(&cpl.iter().skip(1).take(1).copied().collect::<Vec<_>>()))
    });
    prim!("class-precedence-list", 1, 0, false, |a| Ok(Value::list(&class_arg("class-precedence-list", 1, a[0])?.cpl.borrow())));
    prim!("instance?", 1, 0, false, |a| Ok(Value::bool(a[0].downcast::<Instance>().is_some())));
    prim!("generic-function-name", 1, 0, false, |a| match a[0].downcast::<Generic>() {
        Some(g) => Ok(g.name),
        None => error::wrong_type("generic-function-name", 1, a[0]),
    });

    prim!("make-record-type", 2, 1, false, |a| {
        Ok(Value::foreign(RecordType { name: a[0], fields: a[1].list_to_vec().unwrap_or_default() }))
    });
    prim!("record-constructor", 1, 1, false, |a| {
        let rtd_value = a[0];
        let rtd = rtd_arg("record-constructor", rtd_value)?;
        let positions: Vec<usize> = match a.get(1) {
            Some(names) => {
                let mut out = Vec::new();
                for name in names.iter() {
                    out.push(field_index("record-constructor", rtd, name)?);
                }
                out
            }
            None => (0..rtd.fields.len()).collect(),
        };
        let nfields = rtd.fields.len();
        Ok(crate::prims::native("record-constructor", move |args| {
            if args.len() != positions.len() {
                return error::misc("record-constructor", "wrong number of arguments to record constructor", &[]);
            }
            let fields: Vec<Cell<Value>> = (0..nfields).map(|_| Cell::new(Value::FALSE)).collect();
            for (pos, value) in positions.iter().zip(args) {
                fields[*pos].set(*value);
            }
            Ok(Value::foreign(Record { rtd: rtd_value, fields: fields.into_boxed_slice() }))
        }))
    });
    prim!("record-predicate", 1, 0, false, |a| {
        let rtd = a[0];
        rtd_arg("record-predicate", rtd)?;
        Ok(crate::prims::native("record-predicate", move |args| {
            Ok(Value::bool(args.first().and_then(|v| v.downcast::<Record>()).is_some_and(|r| r.rtd == rtd)))
        }))
    });
    prim!("record-accessor", 2, 0, false, |a| {
        let rtd = a[0];
        let index = field_index("record-accessor", rtd_arg("record-accessor", rtd)?, a[1])?;
        Ok(crate::prims::native("record-accessor", move |args| match args.first().and_then(|v| v.downcast::<Record>()) {
            Some(r) if r.rtd == rtd => Ok(r.fields[index].get()),
            _ => error::wrong_type("record-accessor", 1, args.first().copied().unwrap_or(Value::FALSE)),
        }))
    });
    prim!("record-modifier", 2, 0, false, |a| {
        let rtd = a[0];
        let index = field_index("record-modifier", rtd_arg("record-modifier", rtd)?, a[1])?;
        Ok(crate::prims::native("record-modifier", move |args| match (args.first().and_then(|v| v.downcast::<Record>()), args.get(1)) {
            (Some(r), Some(value)) if r.rtd == rtd => {
                r.fields[index].set(*value);
                Ok(Value::UNSPECIFIED)
            }
            _ => error::wrong_type("record-modifier", 1, args.first().copied().unwrap_or(Value::FALSE)),
        }))
    });
    prim!("record?", 1, 0, false, |a| Ok(Value::bool(a[0].downcast::<Record>().is_some())));
    prim!("record-type-descriptor", 1, 0, false, |a| match a[0].downcast::<Record>() {
        Some(r) => Ok(r.rtd),
        None => error::wrong_type("record-type-descriptor", 1, a[0]),
    });
    prim!("record-type-name", 1, 0, false, |a| Ok(rtd_arg("record-type-name", a[0])?.name));
    prim!("record-type-fields", 1, 0, false, |a| Ok(Value::list(&rtd_arg("record-type-fields", a[0])?.fields)));
    prim!("%record-ref", 2, 0, false, |a| match (a[0].downcast::<Record>(), a[1].as_fixnum()) {
        (Some(r), Some(i)) if (i as usize) < r.fields.len() => Ok(r.fields[i as usize].get()),
        _ => error::wrong_type("%record-ref", 1, a[0]),
    });
    prim!("%record-is-a?", 2, 0, false, |a| Ok(Value::bool(a[0].downcast::<Record>().is_some_and(|r| r.rtd == a[1]))));
}
