//! Context definitions (`\context { ... }` in output definitions) and
//! context modifications (`\with { ... }`) (lily/context-def.cc,
//! lily/context-mod.cc, lily/acceptance-set.cc).

use std::cell::{Cell, RefCell};

use lilypot_scheme::{Object, R, Value, display_string, equal, intern, prim, sym};

use crate::input::Input;
use crate::ly_module;
use crate::output_def::OutputDef;
use crate::scm::{assert_smob, assert_type};
use crate::{smob_predicate, warn};

/// The child context types a context accepts; the default child, if any,
/// is kept first.
#[derive(Clone, Copy)]
pub struct AcceptanceSet {
    accepted: Value,
    default: Value,
}

fn delete(item: Value, list: Value) -> Value {
    let kept: Vec<Value> = list.iter().filter(|x| !equal(*x, item)).collect();
    Value::list(&kept)
}

impl AcceptanceSet {
    pub fn new() -> AcceptanceSet {
        AcceptanceSet { accepted: Value::NIL, default: Value::NIL }
    }

    pub fn shallow_copy(&self) -> AcceptanceSet {
        AcceptanceSet { accepted: Value::list(&self.accepted.list_to_vec().unwrap_or_default()), default: self.default }
    }

    pub fn list(&self) -> Value {
        self.accepted
    }

    pub fn default_child(&self) -> Value {
        self.default
    }

    pub fn has_default(&self) -> bool {
        !self.default.is_nil()
    }

    pub fn accept(&mut self, item: Value) {
        if equal(item, self.default) {
            return;
        }
        match self.accepted.as_pair() {
            // Keep the default child in front.
            Some(first) if !self.default.is_nil() => first.set_cdr(Value::cons(item, first.cdr())),
            _ => self.accepted = Value::cons(item, self.accepted),
        }
    }

    pub fn accept_default(&mut self, item: Value) {
        self.accepted = Value::cons(item, delete(item, self.accepted));
        self.default = item;
    }

    pub fn deny(&mut self, item: Value) {
        self.accepted = delete(item, self.accepted);
        if equal(item, self.default) {
            self.default = Value::NIL;
        }
    }
}

impl Default for AcceptanceSet {
    fn default() -> AcceptanceSet {
        AcceptanceSet::new()
    }
}

/// `Context::diagnostic_id`: a context type with optional id, for messages.
pub fn diagnostic_id(type_sym: Value, id: &str) -> String {
    let name = if type_sym.is_symbol() { display_string(type_sym) } else { "?".to_owned() };
    if id.is_empty() { name } else { format!("{name} = \"{id}\"") }
}

/// The definition of an interpretation context as given in the input.
pub struct ContextDef {
    translator_mods: Cell<Value>,
    acceptance: RefCell<AcceptanceSet>,
    property_ops: Cell<Value>,
    description: Cell<Value>,
    context_name: Cell<Value>,
    context_aliases: Cell<Value>,
    translator_group_type: Cell<Value>,
    input_location: Cell<Input>,
    grob_descriptions: Cell<Value>,
    this: Cell<Value>,
}

impl ContextDef {
    pub fn new() -> &'static ContextDef {
        ContextDef::wrap(ContextDef {
            translator_mods: Cell::new(Value::NIL),
            acceptance: RefCell::new(AcceptanceSet::new()),
            property_ops: Cell::new(Value::NIL),
            description: Cell::new(Value::NIL),
            context_name: Cell::new(intern("")),
            context_aliases: Cell::new(Value::NIL),
            translator_group_type: Cell::new(Value::NIL),
            input_location: Cell::new(Input::default()),
            grob_descriptions: Cell::new(Value::NIL),
            this: Cell::new(Value::FALSE),
        })
    }

    fn wrap(def: ContextDef) -> &'static ContextDef {
        let value = Value::foreign(def);
        let def = value.downcast::<ContextDef>().expect("context definition");
        def.this.set(value);
        def
    }

    pub fn clone_def(&self) -> &'static ContextDef {
        ContextDef::wrap(ContextDef {
            translator_mods: Cell::new(self.translator_mods.get()),
            acceptance: RefCell::new(self.acceptance.borrow().shallow_copy()),
            property_ops: Cell::new(self.property_ops.get()),
            description: Cell::new(self.description.get()),
            context_name: Cell::new(self.context_name.get()),
            context_aliases: Cell::new(self.context_aliases.get()),
            translator_group_type: Cell::new(self.translator_group_type.get()),
            input_location: Cell::new(self.input_location.get()),
            grob_descriptions: Cell::new(self.grob_descriptions.get()),
            this: Cell::new(Value::FALSE),
        })
    }

    pub fn value(&self) -> Value {
        self.this.get()
    }

    pub fn origin(&self) -> Input {
        self.input_location.get()
    }

    pub fn set_origin(&self, input: Input) {
        self.input_location.set(input);
    }

    pub fn context_name(&self) -> Value {
        self.context_name.get()
    }

    pub fn property_ops(&self) -> Value {
        self.property_ops.get()
    }

    pub fn acceptance(&self) -> AcceptanceSet {
        *self.acceptance.borrow()
    }

    pub fn context_aliases(&self) -> Value {
        self.context_aliases.get()
    }

    pub fn translator_group_type(&self) -> Value {
        self.translator_group_type.get()
    }

    pub fn grob_descriptions(&self) -> Value {
        self.grob_descriptions.get()
    }

    /// Applies one modification `(tag argument ...)`.
    pub fn add_context_mod(&self, modification: Value) {
        let items = modification.list_to_vec().unwrap_or_default();
        let (Some(&tag), Some(&arg)) = (items.first(), items.get(1)) else {
            warn::programming_error("unknown context mod tag", "");
            return;
        };
        let tag_name = tag.symbol_name().unwrap_or("");
        match tag_name {
            "description" => return self.description.set(arg),
            "grob-descriptions" => return self.grob_descriptions.set(arg),
            _ => {}
        }
        // The other modifiers take symbols as argument.
        let sym = match arg.as_string() {
            Some(s) => intern(&s),
            None => arg,
        };
        match tag_name {
            "default-child" => self.acceptance.borrow_mut().accept_default(sym),
            "consists" | "remove" => self.translator_mods.set(Value::cons(Value::list(&[tag, sym]), self.translator_mods.get())),
            "accepts" => self.acceptance.borrow_mut().accept(sym),
            "denies" => self.acceptance.borrow_mut().deny(sym),
            "pop" | "push" | "assign" | "unset" | "apply" => self.property_ops.set(Value::cons(modification, self.property_ops.get())),
            "alias" => self.context_aliases.set(Value::cons(sym, self.context_aliases.get())),
            "translator-type" => self.translator_group_type.set(sym),
            "context-name" => self.context_name.set(sym),
            _ => warn::programming_error("unknown context mod tag", ""),
        }
    }

    /// The translators of the context: every `consists` that is not undone
    /// by a later `remove`, with `user_mod` applied after the definition's
    /// own modifications.  Later additions come first.
    pub fn translator_names(&self, user_mod: Value) -> Value {
        let mut mods: Vec<Value> = self.translator_mods.get().list_to_vec().unwrap_or_default();
        mods.reverse();
        mods.extend(user_mod.iter());
        let entries: Vec<(Value, Value)> = mods
            .iter()
            .filter_map(|m| {
                let items = m.list_to_vec()?;
                let arg = *items.get(1)?;
                let arg = match arg.as_string() {
                    Some(s) => intern(&s),
                    None => arg,
                };
                Some((items[0], arg))
            })
            .collect();
        // Index of the last effective `consists` of each translator.
        let mut added: Vec<(Value, usize)> = Vec::new();
        for (i, (tag, arg)) in entries.iter().enumerate() {
            if *tag == sym!("consists") {
                match added.iter_mut().find(|(name, _)| name == arg) {
                    Some(entry) => entry.1 = i,
                    None => added.push((*arg, i)),
                }
            } else if *tag == sym!("remove") {
                added.retain(|(name, _)| name != arg);
            }
        }
        let mut ret = Value::NIL;
        for (i, (tag, arg)) in entries.iter().enumerate() {
            if *tag == sym!("consists") && added.iter().any(|(name, index)| name == arg && *index == i) {
                ret = Value::cons(*arg, ret);
            }
        }
        ret
    }

    pub fn to_alist(&self) -> Value {
        let acceptance = self.acceptance.borrow();
        let mut ell = Value::NIL;
        let mut push = |key: &str, value: Value| ell = Value::cons(Value::cons(intern(key), value), ell);
        push("consists", self.translator_names(Value::NIL));
        push("description", self.description.get());
        push("aliases", self.context_aliases.get());
        push("accepts", acceptance.list());
        if acceptance.has_default() {
            push("default-child", acceptance.default_child());
        }
        push("property-ops", self.property_ops.get());
        push("context-name", self.context_name.get());
        if self.translator_group_type.get().is_symbol() {
            push("group-type", self.translator_group_type.get());
        }
        push("grob-descriptions", self.grob_descriptions.get());
        ell
    }

    pub fn lookup(&self, sym: Value) -> Option<Value> {
        Some(match sym.symbol_name()? {
            "default-child" => self.acceptance.borrow().default_child(),
            "consists" => self.translator_names(Value::NIL),
            "description" => self.description.get(),
            "aliases" => self.context_aliases.get(),
            "accepts" => self.acceptance.borrow().list(),
            "property-ops" => self.property_ops.get(),
            "context-name" => self.context_name.get(),
            "group-type" => self.translator_group_type.get(),
            "grob-descriptions" => self.grob_descriptions.get(),
            _ => return None,
        })
    }

    pub fn is_alias(&self, sym: Value) -> bool {
        if sym == sym!("Bottom") {
            return !self.acceptance.borrow().has_default();
        }
        sym == self.context_name.get() || self.context_aliases.get().iter().any(|a| a == sym)
    }

    /// Finds the chain of context definitions leading from a child of
    /// this context to one of type `type_sym`.  `accepted` is the list of
    /// child types the caller accepts.
    pub fn path_to_acceptable_context(&self, type_sym: Value, odef: &OutputDef, accepted: Value) -> Vec<&'static ContextDef> {
        let instantiable = find_context_def(odef, type_sym).is_some();
        let mut seen: Vec<*const ContextDef> = Vec::new();
        self.internal_path_to_acceptable_context(type_sym, instantiable, odef, accepted, &mut seen)
    }

    fn internal_path_to_acceptable_context(
        &self,
        type_sym: Value,
        instantiable: bool,
        odef: &OutputDef,
        accepted: Value,
        seen: &mut Vec<*const ContextDef>,
    ) -> Vec<&'static ContextDef> {
        let accepteds: Vec<&'static ContextDef> = accepted.iter().filter_map(|name| find_context_def(odef, name)).collect();
        // An instantiable leaf must match by name; otherwise an alias of
        // the requested type may stand in for it.
        for def in &accepteds {
            let valid = if instantiable { equal(def.context_name(), type_sym) } else { def.is_alias(type_sym) };
            if valid {
                return vec![def];
            }
        }
        seen.push(self as *const ContextDef);
        let mut best: Vec<&'static ContextDef> = Vec::new();
        let mut best_depth = usize::MAX;
        for def in &accepteds {
            if best_depth <= 1 {
                break;
            }
            if seen.contains(&(*def as *const ContextDef)) {
                continue;
            }
            let acc = def.acceptance.borrow().list();
            let mut result = def.internal_path_to_acceptable_context(type_sym, instantiable, odef, acc, seen);
            if !result.is_empty() && result.len() < best_depth {
                best_depth = result.len();
                result.insert(0, def);
                best = result;
            }
        }
        seen.pop();
        best
    }

    /// The chain of default children starting at `first_child_type`.
    pub fn path_to_bottom_context(odef: &OutputDef, first_child_type: Value) -> Vec<&'static ContextDef> {
        let mut path: Vec<&'static ContextDef> = Vec::new();
        let mut next = first_child_type;
        while next.is_symbol() {
            let Some(def) = find_context_def(odef, next) else {
                warn::warning(&format!("cannot create default child context: {}", diagnostic_id(next, "")), "");
                return Vec::new();
            };
            if path.iter().any(|p| std::ptr::eq(*p, def)) {
                warn::warning(&format!("default child context begins a cycle: {}", diagnostic_id(next, "")), "");
                return Vec::new();
            }
            path.push(def);
            next = def.acceptance.borrow().default_child();
        }
        path
    }
}

impl Object for ContextDef {
    fn type_name(&self) -> &'static str {
        "Context_def"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str(&format!("#<Context_def {} {}>", display_string(self.context_name.get()), self.origin().location_string()));
    }
}

pub fn as_context_def(v: Value) -> Option<&'static ContextDef> {
    v.downcast::<ContextDef>()
}

/// Stores a context definition in an output definition under its name.
pub fn assign_context_def(odef: &OutputDef, def: &ContextDef) {
    odef.set_variable(def.context_name(), def.value());
}

/// The context definition called `name` in an output definition.
pub fn find_context_def(odef: &OutputDef, name: Value) -> Option<&'static ContextDef> {
    odef.lookup_variable(name).and_then(as_context_def)
}

/// Modifications for an interpretation context as given in the input.
pub struct ContextMod {
    /// Most recent first.
    mods: Cell<Value>,
}

impl ContextMod {
    pub fn new() -> Value {
        Value::foreign(ContextMod { mods: Cell::new(Value::NIL) })
    }

    /// From a list of modifications in application order.
    pub fn from_list(mod_list: Value) -> Value {
        let mut items = mod_list.list_to_vec().unwrap_or_default();
        items.reverse();
        Value::foreign(ContextMod { mods: Cell::new(Value::list(&items)) })
    }

    /// `smobbed_copy`.
    pub fn copy(&self) -> Value {
        Value::foreign(ContextMod { mods: Cell::new(self.mods.get()) })
    }

    pub fn add_context_mod(&self, modification: Value) {
        self.mods.set(Value::cons(modification, self.mods.get()));
    }

    pub fn add_context_mods(&self, mods: Value) {
        for m in mods.iter() {
            self.add_context_mod(m);
        }
    }

    /// The modifications in application order.
    pub fn get_mods(&self) -> Value {
        let mut items = self.mods.get().list_to_vec().unwrap_or_default();
        items.reverse();
        Value::list(&items)
    }
}

impl Object for ContextMod {
    fn type_name(&self) -> &'static str {
        "Context_mod"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str(&format!("#<Context_mod {}>", display_string(self.get_mods())));
    }
}

pub fn as_context_mod(v: Value) -> Option<&'static ContextMod> {
    v.downcast::<ContextMod>()
}

fn optional(a: &[Value], i: usize) -> Option<Value> {
    a.get(i).copied().filter(|v| !v.is_undefined())
}

fn output_def_arg(subr: &str, v: Value) -> R<&'static OutputDef> {
    assert_smob::<OutputDef>(subr, 1, v, "Output_def")
}

pub(crate) fn init() {
    smob_predicate!("ly:context-def?", ContextDef);
    smob_predicate!("ly:context-mod?", ContextMod);
    prim!("ly:context-def-lookup", 2, 1, false, |a| {
        let def = assert_smob::<ContextDef>("ly_context_def_lookup", 1, a[0], "Context_def")?;
        assert_type(a[1].is_symbol(), "ly_context_def_lookup", 2, a[1], "symbol")?;
        let res = def.lookup(a[1]).unwrap_or(Value::NIL);
        Ok(match optional(a, 2) {
            Some(default) if res.is_nil() => default,
            _ => res,
        })
    });
    prim!("ly:context-def-modify", 2, 0, false, |a| {
        let orig = assert_smob::<ContextDef>("ly_context_def_modify", 1, a[0], "Context_def")?;
        let cm = assert_smob::<ContextMod>("ly_context_def_modify", 2, a[1], "Context_mod")?;
        let def = orig.clone_def();
        for m in cm.get_mods().iter() {
            def.add_context_mod(m);
        }
        Ok(def.value())
    });
    prim!("ly:get-context-mods", 1, 0, false, |a| {
        Ok(assert_smob::<ContextMod>("ly_get_context_mods", 1, a[0], "Context_mod")?.get_mods())
    });
    prim!("ly:add-context-mod", 2, 0, false, |a| {
        assert_smob::<ContextMod>("ly_add_context_mod", 1, a[0], "Context_mod")?.add_context_mod(a[1]);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:make-context-mod", 0, 1, false, |a| match optional(a, 0) {
        Some(mod_list) => {
            assert_type(mod_list.is_pair() || mod_list.is_nil(), "ly_make_context_mod", 1, mod_list, "list")?;
            Ok(ContextMod::from_list(mod_list))
        }
        None => Ok(ContextMod::new()),
    });

    // Parts of the output definition interface that need context definitions.
    prim!("ly:output-description", 1, 0, false, |a| {
        let odef = output_def_arg("ly_output_description", a[0])?;
        let mut ell = Value::NIL;
        for entry in ly_module::module_to_alist(odef.scope()).iter() {
            let Some(e) = entry.as_pair() else { continue };
            if let Some(def) = as_context_def(e.cdr())
                && e.car() == def.context_name()
            {
                ell = Value::cons(Value::cons(e.car(), def.to_alist()), ell);
            }
        }
        Ok(ell)
    });
    prim!("ly:output-find-context-def", 1, 1, false, |a| {
        let odef = output_def_arg("ly_output_find_context_def", a[0])?;
        let wanted = optional(a, 1);
        if let Some(name) = wanted {
            assert_type(name.is_symbol(), "ly_output_find_context_def", 2, name, "symbol")?;
        }
        let mut ell = Value::NIL;
        for entry in ly_module::module_to_alist(odef.scope()).iter() {
            let Some(e) = entry.as_pair() else { continue };
            if let Some(def) = as_context_def(e.cdr())
                && e.car() == def.context_name()
                && wanted.is_none_or(|name| def.is_alias(name))
            {
                ell = Value::cons(entry, ell);
            }
        }
        Ok(ell)
    });
}
