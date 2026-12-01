//! Interpretation contexts (lily/context.cc, lily/context-scheme.cc,
//! lily/context-handle.cc) and the global context at the top of the tree
//! (lily/global-context.cc, lily/global-context-scheme.cc).
//!
//! `Global_context` is a subclass of `Context` upstream; here a context
//! carries the extra state in `global`.

use std::cell::{Cell, RefCell};

use lilytub_scheme::hashtable::{self, Mode};
use lilytub_scheme::value::Keyword;
use lilytub_scheme::{Object, R, Value, apply, display_string, intern, prim, sym, write_string};

use crate::context_def::{AcceptanceSet, ContextDef, as_context_def, find_context_def};
use crate::context_property::{GrobProperties, GrobPropertyInfo, apply_property_operations};
use crate::dispatcher::Dispatcher;
use crate::duration::Duration;
use crate::geometry::{CENTER, DOWN, Direction, UP};
use crate::input::Input;
use crate::listener::Listener;
use crate::moment::Moment;
use crate::music_iterator::MusicIterator;
use crate::output_def::{OutputDef, as_output_def};
use crate::prob::{Prob, as_stream_event, music_arg};
use crate::rational::{Rational, euclidean_remainder};
use crate::scm::{assert_type, to_bool, to_i32, to_rational, type_error};
use crate::translator_group::{TranslatorGroup, recurse_over_translators};
use crate::type_check::{deprecated_getter_desc, type_check_assignment, type_check_unset};
use crate::{callback, lily, time_tracer, warn};

/// State of the global context.
struct GlobalData {
    output_def: &'static OutputDef,
    /// Extra moments to process, besides those the music asks for.
    extra_moments: RefCell<Vec<Moment>>,
    prev_mom: Cell<Moment>,
    now_mom: Cell<Moment>,
}

pub struct Context {
    me: Cell<Value>,
    parent: Cell<Option<&'static Context>>,
    context_list: Cell<Value>,
    /// The global time at which this context was added to the tree.  The
    /// default keeps the global context, which is never added in that
    /// sense, in line with `parent.init_mom <= child.init_mom`.
    init_mom: Cell<Moment>,
    /// How many context handles (of iterators) point to this context.
    client_count: Cell<i32>,
    /// Used by `create_context` to receive the announcement of the child.
    infant_event: Cell<Option<&'static Prob>>,
    /// The `Context_def` used.
    definition: Cell<Value>,
    /// Additions to the definition, given by `\with`.
    definition_mods: Cell<Value>,
    /// Hash table of the properties set in this context.
    properties: Value,
    acceptance: RefCell<AcceptanceSet>,
    /// Whether this context may take in a descendant whose path to it is
    /// not fully specified; true for Score-like contexts, to avoid
    /// creating duplicates of them.
    adopts: bool,
    aliases: Cell<Value>,
    implementation: Cell<Option<&'static TranslatorGroup>>,
    id_string: RefCell<String>,
    /// Events reported in this context are sent here.
    event_source: &'static Dispatcher,
    /// Events reported to this context or any context below are sent here.
    events_below: &'static Dispatcher,
    global: Option<GlobalData>,
}

impl Object for Context {
    fn type_name(&self) -> &'static str {
        "Context"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str("#<");
        out.push_str(self.class_name());
        if let Some(d) = as_context_def(self.definition.get()) {
            out.push(' ');
            out.push_str(&display_string(d.context_name()));
        }
        let id = self.id_string.borrow();
        if !id.is_empty() {
            out.push('=');
            out.push_str(&id);
        }
        out.push(' ');
        out.push_str(&display_string(self.context_list.get()));
        out.push_str(" >");
    }
}

pub fn as_context(v: Value) -> Option<&'static Context> {
    v.downcast::<Context>()
}

/// `LY_ASSERT_SMOB (Context, v, pos)`.
pub fn context_arg(subr: &str, pos: usize, v: Value) -> R<&'static Context> {
    match as_context(v) {
        Some(c) => Ok(c),
        None => type_error(subr, pos, v, "Context"),
    }
}

/// `LY_ASSERT_SMOB (Global_context, v, pos)`.
pub fn global_context_arg(subr: &str, pos: usize, v: Value) -> R<&'static Context> {
    match as_context(v).filter(|c| c.is_global()) {
        Some(c) => Ok(c),
        None => type_error(subr, pos, v, "Global_context"),
    }
}

fn event_context(target: Value) -> R<&'static Context> {
    context_arg("listener", 1, target)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FindMode {
    FindCreate,
    FindOnly,
    CreateOnly,
}

impl Context {
    fn alloc(cdef: &'static ContextDef, ops: Value, global: Option<GlobalData>) -> R<&'static Context> {
        let mut acceptance = cdef.acceptance().shallow_copy();
        for op in ops.iter() {
            let tag = op.car()?;
            if tag == sym!("accepts") {
                acceptance.accept(intern(&op.cdr()?.car()?.as_string().unwrap_or_default()));
            } else if tag == sym!("denies") {
                acceptance.deny(intern(&op.cdr()?.car()?.as_string().unwrap_or_default()));
            } else if tag == sym!("default-child") {
                acceptance.accept_default(intern(&op.cdr()?.car()?.as_string().unwrap_or_default()));
            }
        }
        // TODO upstream: set this with "\adopts ##t" in the ly code.
        let type_sym = cdef.translator_group_type();
        let adopts = type_sym == sym!("Score_engraver") || type_sym == sym!("Score_performer");
        let v = Value::foreign(Context {
            me: Cell::new(Value::FALSE),
            parent: Cell::new(None),
            context_list: Cell::new(Value::NIL),
            init_mom: Cell::new(-Moment::INFINITY),
            client_count: Cell::new(0),
            infant_event: Cell::new(None),
            definition: Cell::new(cdef.value()),
            definition_mods: Cell::new(ops),
            properties: hashtable::make_table(),
            acceptance: RefCell::new(acceptance),
            adopts,
            aliases: Cell::new(cdef.context_aliases()),
            implementation: Cell::new(None),
            id_string: RefCell::new(String::new()),
            event_source: Dispatcher::new(),
            events_below: Dispatcher::new(),
            global,
        });
        let c = v.downcast::<Context>().expect("context");
        c.me.set(v);
        Ok(c)
    }

    /// Creates the global context for an output definition
    /// (`Global_context::Global_context`).
    pub fn new_global(odef: &'static OutputDef, cdef: &'static ContextDef) -> R<&'static Context> {
        let minus_infinity = Moment::from_main(-Rational::INFINITY);
        let global = GlobalData {
            output_def: odef,
            extra_moments: RefCell::new(Vec::new()),
            prev_mom: Cell::new(minus_infinity),
            now_mom: Cell::new(minus_infinity),
        };
        let g = Context::alloc(cdef, Value::NIL, Some(global))?;
        // Only the most basic things are needed to bootstrap the tree.
        g.event_source.add_listener(listener!(g, "Context::create_context_from_event", create_context_from_event), sym!("CreateContext"));
        g.event_source.add_listener(listener!(g, "Global_context::prepare", prepare), sym!("Prepare"));
        g.events_below.register_as_listener(g.event_source);
        apply_property_operations(g, reverse(cdef.property_ops()))?;

        // FIXME upstream: missing with \partCombine/\autoChange.
        let defs = odef.lookup_variable(sym!("property-defaults")).unwrap_or(Value::NIL);
        for keyval in cdef.grob_descriptions().iter() {
            let alist = Value::list_with_tail(&keyval.cdr()?.list_to_vec().unwrap_or_default(), defs);
            g.set_property(keyval.car()?, GrobProperties::make(alist, Value::NIL))?;
        }
        Ok(g)
    }

    pub fn value(&self) -> Value {
        self.me.get()
    }

    pub fn is_global(&self) -> bool {
        self.global.is_some()
    }

    pub fn class_name(&self) -> &'static str {
        if self.is_global() { "Global_context" } else { "Context" }
    }

    /// E.g. "mel" in `\context Voice = mel ...`.
    pub fn id_string(&self) -> String {
        self.id_string.borrow().clone()
    }

    pub fn children_contexts(&self) -> Value {
        self.context_list.get()
    }

    pub fn children(&self) -> Vec<&'static Context> {
        self.children_iter().collect()
    }

    /// The child contexts, walking the list as upstream does rather than
    /// copying it.
    pub fn children_iter(&self) -> impl Iterator<Item = &'static Context> + use<> {
        self.context_list.get().iter().filter_map(as_context)
    }

    pub fn event_source(&self) -> &'static Dispatcher {
        self.event_source
    }

    pub fn events_below(&self) -> &'static Dispatcher {
        self.events_below
    }

    pub fn get_definition(&self) -> Value {
        self.definition.get()
    }

    pub fn context_def(&self) -> &'static ContextDef {
        as_context_def(self.definition.get()).expect("context definition")
    }

    pub fn get_definition_mods(&self) -> Value {
        self.definition_mods.get()
    }

    pub fn implementation(&self) -> Option<&'static TranslatorGroup> {
        self.implementation.get()
    }

    pub fn set_implementation(&self, tg: Option<&'static TranslatorGroup>) {
        self.implementation.set(tg);
    }

    pub fn get_parent(&self) -> Option<&'static Context> {
        self.parent.get()
    }

    /// The creation time of this context: what `now_mom` returned when it
    /// was added to the tree and its translators were initialised.
    pub fn init_mom(&self) -> Moment {
        self.init_mom.get()
    }

    /// The global context is not accessible to the user.
    pub fn is_accessible_to_user(&self) -> bool {
        !self.is_global()
    }

    pub fn get_output_def(&self) -> &'static OutputDef {
        find_top_context(self).global.as_ref().expect("the top context is the global context").output_def
    }

    /// The current translation timestep; it is the same throughout the tree.
    pub fn now_mom(&self) -> Moment {
        match &find_top_context(self).global {
            Some(g) => g.now_mom.get(),
            None => Moment::ZERO,
        }
    }

    // Context handles (lily/context-handle.cc).

    pub fn client_count(&self) -> i32 {
        self.client_count.get()
    }

    pub(crate) fn add_client(&self) {
        self.client_count.set(self.client_count.get() + 1);
    }

    pub(crate) fn remove_client(&self) {
        self.client_count.set(self.client_count.get() - 1);
    }

    pub fn is_removable(&self) -> bool {
        self.context_list.get().is_nil() && self.client_count.get() == 0 && !self.parent.get().is_some_and(Context::is_global)
    }

    /// Finalises and removes the contexts below this one that nothing
    /// refers to any more.
    pub fn check_removal(&'static self) -> R<()> {
        // Removing a context takes it out of our list, so snapshot it.
        for ctx in self.children() {
            ctx.check_removal()?;
            if ctx.is_removable() {
                recurse_over_translators(ctx, &|tr| tr.finalize(), &|tg| tg.finalize(), UP)?;
                ctx.send_stream_event("RemoveContext", None, &[])?;
            }
        }
        Ok(())
    }

    pub fn add_context(&'static self, child: &'static Context) {
        let mut items = self.context_list.get().list_to_vec().unwrap_or_default();
        items.push(child.value());
        self.context_list.set(Value::list(&items));
        child.parent.set(Some(self));
        child.init_mom.set(self.now_mom());
        self.events_below.register_as_listener(child.events_below);
    }

    /// True if this context has the given type and id.  `()` as type and
    /// "" as id are wildcards.
    pub fn matches(&self, type_sym: Value, id: &str) -> bool {
        if !id.is_empty() && *self.id_string.borrow() != id {
            return false;
        }
        type_sym.is_nil() || self.is_alias(type_sym)
    }

    /// The recursive find-or-create traversal at the core of `\context`
    /// and `\new`.  A direction of UP does not descend, DOWN does not
    /// ascend, CENTER does not limit the walk.  `n` is the name of the
    /// context; in find-only mode `()` is a wildcard.
    fn core_find(&'static self, mode: FindMode, dir: Direction, n: Value, id: &str, ops: Value) -> R<Option<&'static Context>> {
        let allow_create = mode != FindMode::FindOnly;
        let allow_find = mode != FindMode::CreateOnly;
        let walk_down = dir != UP;
        let walk_up = dir != DOWN;

        if allow_find && self.matches(n, id) {
            return Ok(Some(self));
        }
        if walk_down && allow_find {
            // Searching below in recursive calls can find contexts beyond
            // those visible looking just down and up from the start.
            for c in self.children() {
                if let Some(found) = c.core_find(FindMode::FindOnly, DOWN, n, id, Value::NIL)? {
                    return Ok(Some(found));
                }
            }
        }
        if walk_down && allow_create {
            let path = self.path_to_acceptable_context(n);
            if !path.is_empty() {
                // TODO upstream: one intermediate id for all cases?
                let intermediate_id = if allow_find { "" } else { "\\new" };
                return self.create_hierarchy(&path, intermediate_id, id, ops);
            }
        }
        if walk_up && let Some(parent) = self.parent.get() {
            return parent.core_find(mode, dir, n, id, ops);
        }
        Ok(None)
    }

    /// All of `find` except the check that the context is accessible.
    fn unchecked_find(&'static self, mode: FindMode, dir: Direction, n: Value, id: &str, ops: Value) -> R<Option<&'static Context>> {
        let allow_create = mode != FindMode::FindOnly;
        let allow_find = mode != FindMode::CreateOnly;

        if allow_find && dir == CENTER {
            // Search everything in and below this context first, then the
            // path to the top, before more distantly related contexts.
            if let Some(c) = self.core_find(FindMode::FindOnly, DOWN, n, id, Value::NIL)? {
                return Ok(Some(c));
            }
            if let Some(c) = self.core_find(FindMode::FindOnly, UP, n, id, Value::NIL)? {
                return Ok(Some(c));
            }
        }
        if allow_create && n.is_symbol() {
            self.core_find(mode, dir, n, id, ops)
        } else if allow_find {
            self.core_find(FindMode::FindOnly, dir, n, id, Value::NIL)
        } else {
            Ok(None)
        }
    }

    fn find(&'static self, mode: FindMode, dir: Direction, n: Value, id: &str, ops: Value) -> R<Option<&'static Context>> {
        Ok(self.unchecked_find(mode, dir, n, id, ops)?.filter(|c| c.is_accessible_to_user()))
    }

    /// Like `find_create_context` without the possibility of finding an
    /// existing context.
    pub fn create_unique_context(&'static self, dir: Direction, name: Value, id: &str, ops: Value) -> R<Option<&'static Context>> {
        self.find(FindMode::CreateOnly, dir, name, id, ops)
    }

    /// Like `find_create_context` without the possibility of creating a
    /// new context.
    pub fn find_context(&'static self, dir: Direction, name: Value, id: &str) -> R<Option<&'static Context>> {
        self.find(FindMode::FindOnly, dir, name, id, Value::NIL)
    }

    /// Finds the first context with the given name and id, or creates one
    /// with the given operations.  Search order: this context, an existing
    /// descendant, an ancestor (nearest first), a new descendant, an
    /// existing or new descendant of an ancestor.  DOWN skips the
    /// ancestors, UP the descendants.
    pub fn find_create_context(&'static self, dir: Direction, name: Value, id: &str, ops: Value) -> R<Option<&'static Context>> {
        self.find(FindMode::FindCreate, dir, name, id, ops)
    }

    fn acknowledge_infant(&self, sev: Value) -> R<()> {
        self.infant_event.set(as_stream_event(sev));
        Ok(())
    }

    /// A finalization that restores the current state of a property.
    fn make_revert_finalization(&self, sym: Value) -> Value {
        match self.here_defined(sym) {
            Some(val) => Value::list(&[lily_proc("ly:context-set-property!"), self.value(), sym, val]),
            None => Value::list(&[lily_proc("ly:context-unset-property"), self.value(), sym]),
        }
    }

    fn add_global_finalization(&self, x: Value) -> R<()> {
        find_global_context(self).add_finalization(x)
    }

    fn set_property_from_event(&self, sev: Value) -> R<()> {
        let Some(ev) = as_stream_event(sev) else { return Ok(()) };
        let sym = ev.get_property(sym!("symbol"));
        if sym.is_symbol() {
            let val = ev.get_property(sym!("value"));
            let (sym, val) = type_check_assignment(sym, val, sym!("translation-type?"))?;
            if sym.is_symbol() {
                if to_bool(ev.get_property(sym!("once"))) {
                    self.add_global_finalization(self.make_revert_finalization(sym))?;
                }
                // Bypassing set_property avoids repeating the checks.
                hashtable::table_set(self.properties, sym, val, Mode::Eq);
            }
        }
        Ok(())
    }

    fn unset_property_from_event(&self, sev: Value) -> R<()> {
        let Some(ev) = as_stream_event(sev) else { return Ok(()) };
        let sym = type_check_unset(ev.get_property(sym!("symbol")), sym!("translation-type?"))?;
        if sym.is_symbol() {
            if to_bool(ev.get_property(sym!("once"))) {
                self.add_global_finalization(self.make_revert_finalization(sym))?;
            }
            hashtable::as_table(self.properties).expect("hash table").remove(sym, Mode::Eq);
        }
        Ok(())
    }

    /// Creates a new context from a CreateContext event and announces it
    /// with an AnnounceNewContext event sent to this context.
    fn create_context_from_event(&'static self, sev: Value) -> R<()> {
        let Some(ev) = as_stream_event(sev) else { return Ok(()) };
        let id = ev.get_property(sym!("id")).as_string().unwrap_or_default();
        let ops = ev.get_property(sym!("ops"));
        let type_scm = ev.get_property(sym!("type"));

        let path = self.path_to_acceptable_context(type_scm);
        if path.len() != 1 {
            warn::programming_error(
                &format!("Invalid CreateContext event: Cannot create {} context", type_scm.symbol_name().unwrap_or("")),
                "",
            );
            return Ok(());
        }
        let cdef = path[0];
        let new_context = Context::alloc(cdef, ops, None)?;
        *new_context.id_string.borrow_mut() = id;

        // The new context is the first to hear its own events, so
        // events_below is registered only after these listeners.
        let source = new_context.event_source;
        source.add_listener(listener!(new_context, "Context::create_context_from_event", create_context_from_event), sym!("CreateContext"));
        source.add_listener(listener!(new_context, "Context::remove_context", remove_context), sym!("RemoveContext"));
        source.add_listener(listener!(new_context, "Context::change_parent", change_parent), sym!("ChangeParent"));
        source.add_listener(listener!(new_context, "Context::set_property_from_event", set_property_from_event), sym!("SetProperty"));
        source.add_listener(listener!(new_context, "Context::unset_property_from_event", unset_property_from_event), sym!("UnsetProperty"));

        new_context.events_below.register_as_listener(new_context.event_source);
        self.add_context(new_context);

        // This cannot move before add_context, because \override
        // operations require the context to be in the hierarchy.
        apply_property_operations(new_context, reverse(cdef.property_ops()))?;
        apply_property_operations(new_context, ops)?;
        self.send_stream_event("AnnounceNewContext", None, &[(sym!("context"), new_context.value()), (sym!("creator"), sev)])
    }

    pub fn path_to_acceptable_context(&self, name: Value) -> Vec<&'static ContextDef> {
        let odef = self.get_output_def();
        let acceptance = self.acceptance.borrow();
        if name == sym!("Bottom") {
            return ContextDef::path_to_bottom_context(odef, acceptance.default_child());
        }
        self.context_def().path_to_acceptable_context(name, odef, acceptance.list())
    }

    pub fn create_context(&'static self, cdef: &'static ContextDef, id: &str, ops: Value) -> R<Option<&'static Context>> {
        self.infant_event.set(None);
        // The CreateContext event creates the context and announces it
        // with another event, which is caught here to find the result.
        let listener = listener!(self, "Context::acknowledge_infant", acknowledge_infant);
        self.event_source.add_listener(listener, sym!("AnnounceNewContext"));
        let sent = self.send_stream_event(
            "CreateContext",
            None,
            &[(sym!("ops"), ops), (sym!("type"), cdef.context_name()), (sym!("id"), Value::str(id))],
        );
        self.event_source.remove_listener(listener, sym!("AnnounceNewContext"));
        sent?;

        let infant = self.infant_event.get().and_then(|ev| as_context(ev.get_property(sym!("context"))));
        match infant {
            Some(c) if c.get_parent().is_some_and(|p| std::ptr::eq(p, self)) => Ok(Some(c)),
            _ => {
                warn::programming_error("create_context: can't locate newly created context", "");
                Ok(None)
            }
        }
    }

    /// Creates a context at the end of `path` below this one, with
    /// `leaf_id` and `leaf_operations`.  Intermediate contexts are reused
    /// (if configured to adopt new descendants) or created with
    /// `intermediate_id` and no operations.  Returns `None` on failure;
    /// contexts created up to that point continue to exist.
    fn create_hierarchy(
        &'static self,
        path: &[&'static ContextDef],
        intermediate_id: &str,
        leaf_id: &str,
        leaf_operations: Value,
    ) -> R<Option<&'static Context>> {
        let mut leaf = self;
        let Some((last, intermediate)) = path.split_last() else { return Ok(Some(leaf)) };
        for (i, cdef) in intermediate.iter().enumerate() {
            let child_name = cdef.context_name();
            let grandchild_name = path[i + 1].context_name();
            leaf = match leaf.find_child_to_adopt_grandchild(child_name, grandchild_name) {
                Some(c) => c,
                None => match leaf.create_context(cdef, intermediate_id, Value::NIL)? {
                    Some(c) => c,
                    None => return Ok(None),
                },
            };
        }
        leaf.create_context(last, leaf_id, leaf_operations)
    }

    /// An existing child of exactly the given type (not an alias) that
    /// will adopt the given type of grandchild.
    fn find_child_to_adopt_grandchild(&self, child_name: Value, grandchild_name: Value) -> Option<&'static Context> {
        self.children()
            .into_iter()
            .find(|c| c.adopts && c.context_name_symbol() == child_name && c.path_to_acceptable_context(grandchild_name).len() == 1)
    }

    pub fn is_bottom_context(&self) -> bool {
        !self.acceptance.borrow().has_default()
    }

    pub fn get_default_interpreter(&'static self, id: &str) -> R<&'static Context> {
        if self.is_bottom_context() && (id.is_empty() || id == *self.id_string.borrow()) {
            return Ok(self);
        }
        // This goes straight to creating a new hierarchy even if there
        // might be an existing path to a bottom context.
        let name = sym!("Bottom");
        if let Some(c) = self.create_unique_context(CENTER, name, id, Value::NIL)? {
            return Ok(c);
        }
        warn::warning(&format!("cannot find or create context: {}", Context::diagnostic_id(name, id)), "");
        Ok(self)
    }

    /// Concretely: if this context is Global, find or create a Score.
    pub fn get_user_accessible_interpreter(&'static self) -> R<Option<&'static Context>> {
        if self.is_accessible_to_user() {
            return Ok(Some(self));
        }
        let path = ContextDef::path_to_bottom_context(self.get_output_def(), self.acceptance.borrow().default_child());
        let mut c = self;
        for cdef in path {
            match c.find_create_context(DOWN, cdef.context_name(), "", Value::NIL)? {
                Some(next) if next.is_accessible_to_user() => return Ok(Some(next)),
                Some(next) => c = next,
                None => return Ok(None),
            }
        }
        Ok(None)
    }

    // Properties.

    /// The context at or above this one that defines `sym`, with the value.
    pub fn where_defined(&'static self, sym: Value) -> Option<(&'static Context, Value)> {
        let mut c = self;
        loop {
            if let Some(v) = c.here_defined(sym) {
                return Some((c, v));
            }
            c = c.parent.get()?;
        }
    }

    /// The value of `sym` if it is set in this very context.
    pub fn here_defined(&self, sym: Value) -> Option<Value> {
        hashtable::table_ref(self.properties, sym, Mode::Eq)
    }

    /// The value of a property, searching enclosing contexts; `()` when
    /// it is not set.
    pub fn get_property(&self, sym: Value) -> Value {
        let mut c = self;
        loop {
            if let Some(v) = c.here_defined(sym) {
                return v;
            }
            match c.parent.get() {
                Some(p) => c = p,
                None => return Value::NIL,
            }
        }
    }

    pub fn properties_as_alist(&self) -> Value {
        let mut alist = Value::NIL;
        for (k, v) in hashtable::as_table(self.properties).expect("hash table").entries() {
            alist = Value::cons(Value::cons(k, v), alist);
        }
        alist
    }

    pub fn set_property(&self, sym: Value, val: Value) -> R<()> {
        let (sym, val) = type_check_assignment(sym, val, sym!("translation-type?"))?;
        if sym.is_symbol() {
            hashtable::table_set(self.properties, sym, val, Mode::Eq);
        }
        Ok(())
    }

    pub fn unset_property(&self, sym: Value) -> R<()> {
        let sym = type_check_unset(sym, sym!("translation-type?"))?;
        if sym.is_symbol() {
            hashtable::as_table(self.properties).expect("hash table").remove(sym, Mode::Eq);
        }
        Ok(())
    }

    /// Creates a stream event of the given type with the given properties
    /// and broadcasts it from this context (`send_stream_event`).
    pub fn send_stream_event(&self, event_type: &str, origin: Option<Input>, props: &[(Value, Value)]) -> R<()> {
        let class = apply(lily!("ly:make-event-class"), &[intern(event_type)])?;
        let e = Prob::new_stream_event(class, Value::NIL);
        if let Some(origin) = origin {
            e.set_spot(origin);
        }
        for &(prop, val) in props {
            e.set_property(prop, val);
        }
        self.event_source.broadcast(e)
    }

    pub fn is_alias(&self, sym: Value) -> bool {
        if sym == sym!("Bottom") {
            return self.is_bottom_context();
        }
        sym == self.context_name_symbol() || self.aliases.get().iter().any(|a| a == sym)
    }

    pub fn add_alias(&self, sym: Value) {
        self.aliases.set(Value::cons(sym, self.aliases.get()));
    }

    fn change_parent(&'static self, sev: Value) -> R<()> {
        let Some(to) = as_stream_event(sev).and_then(|ev| as_context(ev.get_property(sym!("context")))) else { return Ok(()) };
        self.disconnect_from_parent();
        to.add_context(self);
        Ok(())
    }

    fn remove_context(&'static self, _sev: Value) -> R<()> {
        // Upstream: the translator group should listen to RemoveContext
        // events by itself.
        if let Some(tg) = self.implementation() {
            tg.disconnect_from_context()?;
        }
        self.disconnect_from_parent();
        Ok(())
    }

    pub fn disconnect_from_parent(&self) {
        let Some(parent) = self.parent.get() else { return };
        parent.events_below.unregister_as_listener(self.events_below);
        let remaining: Vec<Value> = parent.context_list.get().iter().filter(|c| *c != self.value()).collect();
        parent.context_list.set(Value::list(&remaining));
        self.parent.set(None);
    }

    pub fn context_name_symbol(&self) -> Value {
        self.context_def().context_name()
    }

    pub fn context_name(&self) -> String {
        self.context_name_symbol().symbol_name().unwrap_or("").to_owned()
    }

    /// Formatted identification for log messages.
    pub fn diagnostic_id(name: Value, id: &str) -> String {
        let mut result = write_string(name);
        if !id.is_empty() {
            result.push_str(" = ");
            result.push_str(id);
        }
        result
    }

    // The global context.

    fn global(&self) -> &GlobalData {
        self.global.as_ref().expect("global context")
    }

    pub fn add_moment_to_process(&self, m: Moment) {
        let g = self.global();
        if m < g.now_mom.get() {
            warn::programming_error("trying to freeze in time", "");
        }
        let mut pq = g.extra_moments.borrow_mut();
        if !pq.contains(&m) {
            pq.push(m);
        }
    }

    /// The earliest moment among `w` and the extra moments that are due.
    pub fn sneaky_insert_extra_moment(&self, mut w: Moment) -> Moment {
        let mut pq = self.global().extra_moments.borrow_mut();
        while let Some(i) = (0..pq.len()).min_by(|&a, &b| pq[a].compare(pq[b])) {
            if pq[i] > w {
                break;
            }
            w = pq.remove(i);
        }
        w
    }

    pub fn get_moments_left(&self) -> usize {
        self.global().extra_moments.borrow().len()
    }

    fn prepare(&self, sev: Value) -> R<()> {
        let Some(mom) = as_stream_event(sev).and_then(|ev| ev.get_property(sym!("moment")).downcast::<Moment>()) else {
            return Ok(());
        };
        let g = self.global();
        let prev = g.prev_mom.get();
        if prev.main_part.is_infinite() && prev < Moment::ZERO {
            g.prev_mom.set(*mom);
        } else {
            g.prev_mom.set(g.now_mom.get());
        }
        g.now_mom.set(*mom);
        Ok(())
    }

    pub fn previous_moment(&self) -> Moment {
        self.global().prev_mom.get()
    }

    fn get_score_context(&self) -> Option<&'static Context> {
        self.context_list.get().as_pair().and_then(|p| as_context(p.car()))
    }

    /// The output (a `Music_output`) of the score context.
    pub fn get_output(&self) -> Value {
        match self.get_score_context() {
            Some(c) => c.get_property(sym!("output")),
            None => Value::NIL,
        }
    }

    /// Interprets `music`: steps through time, letting the iterators
    /// report events and the translators process them.  Returns whether
    /// there was any music.
    pub fn iterate(&'static self, music: &'static Prob, force_found_music: bool) -> R<bool> {
        let _slice = time_tracer::log_scope("Translate");
        let started = std::time::Instant::now();
        let g = self.global();

        let iter = MusicIterator::create_top_iterator(music)?;
        let mut found_music = force_found_music;
        if !force_found_music {
            let len = iter.music_get_length() - iter.music_start_mom();
            found_music = !len.is_zero() && iter.ok();
        }

        if found_music {
            g.prev_mom.set(Moment::new(-Rational::INFINITY, g.prev_mom.get().grace_part));
            g.now_mom.set(Moment::new(-Rational::INFINITY, g.now_mom.get().grace_part));

            let mut final_mom = iter.music_get_length();
            if final_mom.main_part.is_infinite() {
                // The top-level music is LyricCombineMusic or similar,
                // whose iterator cannot be trusted to terminate the loop.
                music.warning("cannot determine music length");
                final_mom = Moment::ZERO;
            }

            // At least one full pass, to initialise contexts even if the
            // iterator has nothing to process.
            self.add_moment_to_process(Moment::ZERO);
            let mut first = true;
            loop {
                let mut w = iter.pending_moment();
                let ok = w < Moment::INFINITY || iter.run_always();
                w = self.sneaky_insert_extra_moment(w);
                if w > final_mom {
                    break;
                }
                if w == g.prev_mom.get() {
                    warn::programming_error("Moment is not increasing.  Aborting interpretation.", "");
                    break;
                }
                self.send_stream_event("Prepare", None, &[(sym!("moment"), w.to_value())])?;
                if first {
                    iter.init_context(self)?;
                }
                if ok {
                    iter.process(w)?;
                }
                self.send_stream_event("OneTimeStep", None, &[])?;
                self.apply_finalizations()?;
                self.check_removal()?;
                first = false;
            }
            iter.quit()?;
            self.check_removal()?;
            self.send_stream_event("Finish", None, &[])?;
        }
        warn::debug_output(&format!("elapsed time: {:.2} seconds", started.elapsed().as_secs_f64()), true, "");
        Ok(found_music)
    }

    pub fn apply_finalizations(&self) -> R<()> {
        let list = self.get_property(sym!("finalizations"));
        self.set_property(sym!("finalizations"), Value::NIL)?;
        for entry in list.iter() {
            let args = entry.cdr()?.list_to_vec().unwrap_or_default();
            apply(entry.car()?, &args)?;
        }
        Ok(())
    }

    /// Adds a `(procedure arg ...)` list to run before the next time step.
    pub fn add_finalization(&self, x: Value) -> R<()> {
        let list = self.get_property(sym!("finalizations"));
        self.set_property(sym!("finalizations"), Value::cons(x, list))
    }
}

/// `GET_LISTENER (context, method)`: a listener calling a `Context` method.
macro_rules! listener {
    ($target:expr, $name:literal, $method:ident) => {
        Listener::make(callback!($name, |target, ev| event_context(target)?.$method(ev)), $target.value())
    };
}
use listener;

fn reverse(list: Value) -> Value {
    let mut items = list.list_to_vec().unwrap_or_default();
    items.reverse();
    Value::list(&items)
}

/// A procedure of the core module by name (the `ly_..._proc` variables).
fn lily_proc(name: &str) -> Value {
    lilytub_scheme::module::core_ref(name)
}

/// The ancestor without a parent, starting the search at `where_`.
pub fn find_top_context(where_: &Context) -> &Context {
    let mut top = where_;
    while let Some(p) = top.parent.get() {
        top = p;
    }
    top
}

/// The global context above `where_`.  Upstream aborts if there is none;
/// that can only be a programming error.
pub fn find_global_context(where_: &Context) -> &Context {
    let top = find_top_context(where_);
    if !top.is_global() {
        warn::programming_error("no global context", "");
        panic!("no global context");
    }
    top
}

pub fn find_context_above(where_: Option<&'static Context>, type_sym: Value, id: &str) -> R<Option<&'static Context>> {
    match where_ {
        Some(c) => c.find_context(UP, type_sym, id),
        None => Ok(None),
    }
}

pub fn find_context_below(where_: Option<&'static Context>, type_sym: Value, id: &str) -> R<Option<&'static Context>> {
    match where_ {
        Some(c) => c.find_context(DOWN, type_sym, id),
        None => Ok(None),
    }
}

pub fn find_context_near(where_: Option<&'static Context>, type_sym: Value, id: &str) -> R<Option<&'static Context>> {
    match where_ {
        Some(c) => c.find_context(CENTER, type_sym, id),
        None => Ok(None),
    }
}

/// Applies `visit` to the context and then to all contexts below it.
pub fn preorder_walk(context: &'static Context, visit: &mut dyn FnMut(&'static Context)) {
    visit(context);
    for child in context.children() {
        preorder_walk(child, visit);
    }
}

pub fn measure_length(context: &Context) -> Rational {
    // TODO upstream: consider changing the default to infinity.
    let v = context.get_property(sym!("measureLength"));
    if crate::scm::is_rational(v) { to_rational(v) } else { Rational::from_int(1) }
}

/// The Euclidean remainder of `position` after division by `length`; the
/// grace part is not modified.
pub fn measure_position_of(context: &Context, mut position: Moment, length: Rational) -> Moment {
    // The property infrastructure should prevent measureLength <= 0, but
    // the length might come from elsewhere.
    if length.is_zero() {
        warn::programming_error("cannot divide by zero measure length", "");
        position.main_part = Rational::ZERO;
        return position;
    }
    // A negative measurePosition is the effect of \partial; the Euclidean
    // remainder suits things that should work as if they complete the
    // latter part of a measure (e.g. automatic beaming).
    if length.is_finite() {
        position.main_part = euclidean_remainder(position.main_part, length);
    } else if position.main_part < Rational::ZERO {
        // Senza misura with \partial: the position from the start of the
        // piece is the sanest fallback.
        return context.now_mom();
    }
    position
}

/// Like `measure_position_of`, for the current `measurePosition`.
pub fn measure_position_with_length(context: &Context, length: Rational) -> Moment {
    let position = Moment::from_value(context.get_property(sym!("measurePosition")), Moment::ZERO);
    measure_position_of(context, position, length)
}

/// The current measure position within the current measure length.
pub fn measure_position(context: &Context) -> Moment {
    measure_position_with_length(context, measure_length(context))
}

/// Like `measure_position`, in terms of the nominal meter when
/// `meterScalingFactor` aligns the measures of a polymeter.
pub fn scaled_measure_position(context: &Context, scaled_measure_length: Rational) -> Moment {
    let f = context.get_property(sym!("meterScalingFactor"));
    let factor = if crate::scm::is_rational(f) { to_rational(f) } else { Rational::from_int(1) };
    let actual_len = scaled_measure_length * factor;
    let actual_pos = measure_position_with_length(context, actual_len);
    Moment::new(actual_pos.main_part / factor, actual_pos.grace_part / factor)
}

/// The moment where a note of duration `dur` happening now will end.
pub fn note_end_mom(context: &Context, dur: Option<&Duration>) -> Moment {
    let now = context.now_mom();
    let dur_length = dur.map_or(Rational::ZERO, Duration::length);
    if now.grace_part < Rational::ZERO {
        Moment::new(now.main_part, now.grace_part + dur_length)
    } else {
        Moment::new(now.main_part + dur_length, Rational::ZERO)
    }
}

pub fn measure_number(context: &Context) -> i32 {
    let barnum = context.get_property(sym!("internalBarNumber"));
    let mut bn = if crate::scm::is_integer(barnum) { to_i32(barnum) } else { 0 };
    let mp = Moment::from_value(context.get_property(sym!("measurePosition")), Moment::ZERO);
    if mp.main_part < Rational::ZERO {
        bn -= 1;
    }
    bn
}

/// Sets `middleCPosition` from the clef (or cue clef) position and the
/// offset (`set_middle_C` in lily/pitch.cc).
pub fn set_middle_c(c: &Context) -> R<()> {
    let int_property = |name: Value| {
        let v = c.get_property(name);
        if crate::scm::is_integer(v) { to_i32(v) } else { 0 }
    };
    let mut clef_pos = int_property(sym!("middleCClefPosition"));
    let offset = int_property(sym!("middleCOffset"));
    // middleCCuePosition overrides the clef.
    if lilytub_scheme::number::is_number(c.get_property(sym!("middleCCuePosition"))) {
        clef_pos = int_property(sym!("middleCCuePosition"));
    }
    c.set_property(sym!("middleCPosition"), Value::int((clef_pos + offset) as i64))
}

/// Whether a melisma is in progress in the context: in all of its
/// children if it has any, else by its own `melismaBusyProperties`.
pub fn melisma_busy(tr: &Context) -> bool {
    let children = tr.children();
    if !children.is_empty() {
        return children.into_iter().all(melisma_busy);
    }
    tr.get_property(sym!("melismaBusyProperties")).iter().any(|prop| to_bool(tr.get_property(prop)))
}

pub fn check_repeat_count_visibility(context: &Context, count: Value) -> R<bool> {
    let proc = context.get_property(sym!("repeatCountVisibility"));
    Ok(proc.is_procedure() && to_bool(apply(proc, &[count, context.value()])?))
}

/// A break is allowed if nothing prevented it or the user asked for it.
pub fn break_allowed(ctx: &Context) -> bool {
    !to_bool(ctx.get_property(sym!("forbidBreak"))) || to_bool(ctx.get_property(sym!("forceBreak")))
}

/// Like `where_defined`, also trying the new name of a deprecated
/// property and converting its value back.
fn where_defined_with_deprecation_check(ctx: &'static Context, sym: Value) -> R<Option<(&'static Context, Value)>> {
    if let Some(found) = ctx.where_defined(sym) {
        return Ok(Some(found));
    }
    let desc = deprecated_getter_desc(sym, lily!("deprecated-translation-getter-description"))?;
    if desc.is_false() {
        return Ok(None);
    }
    // desc is (newSymbol new->old-value-function)
    let new_sym = desc.car()?;
    match ctx.where_defined(new_sym) {
        Some((c, val)) => {
            let new_to_old = desc.cdr()?.car()?;
            Ok(Some((c, apply(new_to_old, &[val])?)))
        }
        None => Ok(None),
    }
}

fn keyword_name(v: Value) -> Option<&'static str> {
    v.get::<Keyword>().and_then(|k| k.symbol.symbol_name())
}

pub(crate) fn init() {
    prim!("ly:context?", 1, 0, false, |a| Ok(Value::bool(as_context(a[0]).is_some())));
    crate::smob_predicate!("ly:grob-properties?", GrobProperties);

    prim!("ly:context-alias?", 2, 0, false, |a| {
        let tr = context_arg("ly_context_alias_p", 1, a[0])?;
        assert_type(a[1].is_symbol(), "ly_context_alias_p", 2, a[1], "symbol")?;
        Ok(Value::bool(tr.is_alias(a[1])))
    });
    prim!("ly:context-current-moment", 1, 0, false, |a| Ok(context_arg("ly_context_current_moment", 1, a[0])?.now_mom().to_value()));
    prim!("ly:context-id", 1, 0, false, |a| Ok(Value::string(context_arg("ly_context_id", 1, a[0])?.id_string())));
    prim!("ly:context-name", 1, 0, false, |a| Ok(context_arg("ly_context_name", 1, a[0])?.context_name_symbol()));
    prim!("ly:context-grob-definition", 2, 0, false, |a| {
        let tr = context_arg("ly_context_grob_definition", 1, a[0])?;
        assert_type(a[1].is_symbol(), "ly_context_grob_definition", 2, a[1], "symbol")?;
        GrobPropertyInfo::new(tr, a[1]).updated()
    });
    prim!("ly:context-pushpop-property", 3, 1, false, |a| {
        let tg = context_arg("ly_context_pushpop_property", 1, a[0])?;
        assert_type(a[1].is_symbol(), "ly_context_pushpop_property", 2, a[1], "symbol")?;
        assert_type(a[2].is_symbol(), "ly_context_pushpop_property", 3, a[2], "symbol")?;
        let val = a.get(3).copied().filter(|v| !v.is_undefined());
        crate::context_property::execute_pushpop_property(tg, a[1], a[2], val)?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:context-matched-pop-property", 3, 0, false, |a| {
        let tg = context_arg("ly_context_matched_pop_property", 1, a[0])?;
        assert_type(a[1].is_symbol(), "ly_context_matched_pop_property", 2, a[1], "symbol")?;
        GrobPropertyInfo::new(tg, a[1]).matched_pop(a[2]);
        Ok(Value::UNSPECIFIED)
    });
    let set_property = prim!("ly:context-set-property!", 3, 0, false, |a| {
        let tr = context_arg("ly_context_set_property_x", 1, a[0])?;
        assert_type(a[1].is_symbol(), "ly_context_set_property_x", 2, a[1], "symbol")?;
        tr.set_property(a[1], a[2])?;
        Ok(Value::UNSPECIFIED)
    });
    let get_property = prim!("ly:context-property", 2, 0, true, |a| {
        let t = context_arg("ly_context_property", 1, a[0])?;
        assert_type(a[1].is_symbol(), "ly_context_property", 2, a[1], "symbol")?;
        let mut rest = &a[2..];
        // An optional non-keyword value to return for a `()` property.
        let mut null_alternative_value = Value::NIL;
        if let Some(&first) = rest.first()
            && keyword_name(first).is_none()
        {
            null_alternative_value = first;
            rest = &rest[1..];
        }
        let mut default_value = null_alternative_value;
        let mut search_ancestors = Value::TRUE;
        let mut i = 0;
        while i < rest.len() {
            let (key, val) = (rest[i], rest.get(i + 1).copied());
            match (keyword_name(key), val) {
                (Some("default"), Some(v)) => default_value = v,
                (Some("search-ancestors?"), Some(v)) => search_ancestors = v,
                (Some(_), Some(_)) => {
                    return lilytub_scheme::error::scm_error(
                        sym!("keyword-argument-error"),
                        "ly:context-property",
                        "Unrecognized keyword",
                        Value::NIL,
                        Value::list(&[key]),
                    );
                }
                (Some(_), None) => {
                    return lilytub_scheme::error::scm_error(
                        sym!("keyword-argument-error"),
                        "ly:context-property",
                        "Keyword argument has no value",
                        Value::NIL,
                        Value::list(&[key]),
                    );
                }
                (None, _) => {
                    return lilytub_scheme::error::scm_error(
                        sym!("keyword-argument-error"),
                        "ly:context-property",
                        "Invalid keyword",
                        Value::NIL,
                        Value::list(&[key]),
                    );
                }
            }
            i += 2;
        }
        let mut found = where_defined_with_deprecation_check(t, a[1])?;
        if search_ancestors.is_false() && found.is_some_and(|(c, _)| !std::ptr::eq(c, t)) {
            found = None;
        }
        Ok(match found {
            Some((_, result)) if !result.is_nil() => result,
            Some(_) => null_alternative_value,
            None => default_value,
        })
    });
    lilytub_scheme::defvar("ly:context-property", lilytub_scheme::prims::control::make_procedure_with_setter(get_property, set_property));
    prim!("ly:context-property-where-defined", 2, 1, false, |a| {
        let tr = context_arg("ly_context_property_where_defined", 1, a[0])?;
        assert_type(a[1].is_symbol(), "ly_context_property_where_defined", 2, a[1], "symbol")?;
        Ok(match where_defined_with_deprecation_check(tr, a[1])? {
            Some((c, _)) => c.value(),
            None => a.get(2).copied().filter(|v| !v.is_undefined()).unwrap_or(Value::NIL),
        })
    });
    prim!("ly:context-unset-property", 2, 0, false, |a| {
        let tr = context_arg("ly_context_unset_property", 1, a[0])?;
        assert_type(a[1].is_symbol(), "ly_context_unset_property", 2, a[1], "symbol")?;
        tr.unset_property(a[1])?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:context-parent", 1, 0, false, |a| {
        Ok(context_arg("ly_context_parent", 1, a[0])?.get_parent().map_or(Value::FALSE, Context::value))
    });
    // A copy, so that the internal list cannot be tampered with.
    prim!("ly:context-children", 1, 0, false, |a| {
        Ok(Value::list(&context_arg("ly_context_children", 1, a[0])?.children_contexts().list_to_vec().unwrap_or_default()))
    });
    prim!("ly:context-find", 2, 0, false, |a| {
        let tr = context_arg("ly_context_find", 1, a[0])?;
        assert_type(a[1].is_symbol(), "ly_context_find", 2, a[1], "symbol")?;
        Ok(find_context_above(Some(tr), a[1], "")?.map_or(Value::FALSE, Context::value))
    });
    prim!("ly:context-event-source", 1, 0, false, |a| Ok(context_arg("ly_context_event_source", 1, a[0])?.event_source().value()));
    prim!("ly:context-events-below", 1, 0, false, |a| Ok(context_arg("ly_context_events_below", 1, a[0])?.events_below().value()));
    prim!("ly:context-output-def", 1, 0, false, |a| Ok(context_arg("ly_context_output_def", 1, a[0])?.get_output_def().value()));

    // lily/pitch-scheme.cc
    prim!("ly:set-middle-C!", 1, 0, false, |a| {
        set_middle_c(context_arg("ly_set_middle_C_x", 1, a[0])?)?;
        Ok(Value::UNSPECIFIED)
    });
    // lily/context-mod-scheme.cc
    prim!("ly:context-mod-apply!", 2, 0, false, |a| {
        let c = context_arg("ly_context_mod_apply_x", 1, a[0])?;
        let Some(cm) = crate::context_def::as_context_mod(a[1]) else {
            return type_error("ly_context_mod_apply_x", 2, a[1], "Context_mod");
        };
        apply_property_operations(c, cm.get_mods())?;
        Ok(Value::UNSPECIFIED)
    });

    // lily/global-context-scheme.cc
    prim!("ly:context-schedule-moment", 2, 0, false, |a| {
        let ctx = context_arg("ly_context_schedule_moment", 1, a[0])?;
        let Some(mom) = a[1].downcast::<Moment>() else { return type_error("ly_context_schedule_moment", 2, a[1], "Moment") };
        find_global_context(ctx).add_moment_to_process(*mom);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:format-output", 1, 0, false, |a| {
        let g = global_context_arg("ly_format_output", 1, a[0])?;
        let output = g.get_output();
        crate::music_output::process(output)?;
        Ok(output)
    });
    prim!("ly:make-global-translator", 1, 0, false, |a| {
        let g = global_context_arg("ly_make_global_translator", 1, a[0])?;
        Ok(make_global_translator(g)?.value())
    });
    prim!("ly:make-global-context", 1, 0, false, |a| {
        let Some(odef) = as_output_def(a[0]) else { return type_error("ly_make_global_context", 1, a[0], "Output_def") };
        Ok(make_global_context(odef)?.map_or(Value::FALSE, Context::value))
    });
    prim!("ly:interpret-music-expression", 2, 0, false, |a| {
        let music = music_arg("ly_interpret_music_expression", 1, a[0])?;
        let g = global_context_arg("ly_interpret_music_expression", 2, a[1])?;
        g.iterate(music, true)?;
        Ok(a[1])
    });
    prim!("ly:run-translator", 2, 0, false, |a| {
        let music = music_arg("ly_run_translator", 1, a[0])?;
        let Some(odef) = as_output_def(a[1]) else { return type_error("ly_run_translator", 2, a[1], "Output_def") };
        Ok(run_translator(music, odef)?.map_or(Value::FALSE, Context::value))
    });
}

pub fn make_global_translator(g: &'static Context) -> R<&'static TranslatorGroup> {
    let tg = TranslatorGroup::new_plain();
    tg.connect_to_context(g)?;
    g.set_implementation(Some(tg));
    Ok(tg)
}

/// Sets up a global interpretation context for an output definition.
pub fn make_global_context(odef: &'static OutputDef) -> R<Option<&'static Context>> {
    match find_context_def(odef, sym!("Global")) {
        Some(cdef) => Ok(Some(Context::new_global(odef, cdef)?)),
        None => {
            warn::programming_error("definition for Global context not found", "");
            Ok(None)
        }
    }
}

/// Interprets `music` according to `odef`; returns the global context in
/// its final state.
pub fn run_translator(music: &'static Prob, odef: &'static OutputDef) -> R<Option<&'static Context>> {
    let Some(g) = make_global_context(odef)? else {
        warn::programming_error("failed to create global context", "");
        return Ok(None);
    };
    make_global_translator(g)?;
    warn::message("Interpreting music...", true, "");
    if !g.iterate(music, false)? {
        music.warning("skipping zero-duration score");
        music.warning("to suppress this, consider adding a spacer rest");
    }
    Ok(Some(g))
}
