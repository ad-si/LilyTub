//! Compiler from S-expressions to an executable tree.
//!
//! Closures are flat: each lambda copies the variables it captures.  A
//! variable lives in a heap box only if it is captured *and* either
//! assigned or bound recursively; that decision is recorded in its
//! [`VarInfo`] and consulted at run time, which allows compiling in a
//! single pass.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use rustc_hash::FxHashMap;

use crate::error::{self, R};
use crate::heap;
use crate::module;
use crate::reader::{self, SourceLoc};
use crate::sym;
use crate::syntax::{self, Macro, MacroKind, Special};
use crate::value::{Keyword, Value, Variable};

pub struct VarInfo {
    pub name: Value,
    pub slot: u32,
    pub captured: Cell<bool>,
    pub mutated: Cell<bool>,
    /// Bound by `letrec`, a named `let` or an internal `define`.
    pub letrec: bool,
    /// Whether the variable lives in a heap box.
    pub boxed: Cell<bool>,
    /// Ellipsis depth if this is a `syntax-case` pattern variable, else -1.
    pub pattern_depth: Cell<i32>,
}

impl VarInfo {
    fn update(&self) {
        self.boxed.set(self.captured.get() && (self.mutated.get() || self.letrec));
    }
}

#[derive(Clone, Copy)]
pub enum CaptureSrc {
    /// Slot in the frame of the enclosing function.
    Local(u32),
    /// Index into the captures of the enclosing closure.
    Captured(u32),
}

#[derive(Clone, Copy)]
pub struct KeyParam {
    pub keyword: Value,
    pub var: &'static VarInfo,
}

pub struct Lambda {
    pub name: Cell<Value>,
    pub nreq: u32,
    pub nopt: u32,
    pub rest: Option<&'static VarInfo>,
    pub keys: &'static [KeyParam],
    pub has_keys: bool,
    pub allow_other_keys: bool,
    /// All parameter variables, in slot order.
    pub params: &'static [&'static VarInfo],
    pub nslots: Cell<u32>,
    pub body: Cell<Option<&'static Node>>,
    pub captures: Cell<&'static [CaptureSrc]>,
    pub module: Value,
    pub doc: Cell<Value>,
    pub loc: Option<SourceLoc>,
    /// Original formals, for printing.
    pub formals: Value,
    /// Slots of boxed parameters, computed on first call.
    pub boxed_params: Cell<Option<&'static [u32]>>,
}

impl Lambda {
    pub fn describe_formals(&self) -> String {
        let stripped = syntax::strip(self.formals);
        crate::printer::write_string(stripped)
    }

    /// Whether arguments can be bound by position alone.
    pub fn is_simple(&self) -> bool {
        self.nopt == 0 && !self.has_keys
    }
}

pub struct GlobalRef {
    pub symbol: Value,
    pub module: Value,
    pub cache: Cell<Option<&'static Variable>>,
}

#[derive(Clone, Copy)]
pub enum Node {
    Const(Value),
    Local(&'static VarInfo),
    Captured(u32, &'static VarInfo),
    Global(&'static GlobalRef),
    SetLocal(&'static VarInfo, &'static Node),
    SetCaptured(u32, &'static VarInfo, &'static Node),
    SetGlobal(&'static GlobalRef, &'static Node),
    /// Fresh binding of a `let` variable or parameter default.
    Bind(&'static VarInfo, &'static Node),
    /// Evaluates the default expression of an omitted optional parameter.
    Default(&'static VarInfo, &'static Node),
    /// Prepares recursive bindings.
    BindRec(&'static [&'static VarInfo]),
    /// Initialises a recursive binding.
    InitRec(&'static VarInfo, &'static Node),
    Define(&'static GlobalRef, &'static Node),
    If(&'static Node, &'static Node, &'static Node),
    Seq(&'static [Node]),
    And(&'static [Node]),
    Or(&'static [Node]),
    Lambda(&'static Lambda),
    Call(&'static Node, &'static [Node], bool),
}

fn node(n: Node) -> &'static Node {
    heap::alloc(n)
}

fn nodes(n: &[Node]) -> &'static [Node] {
    heap::alloc_slice(n)
}

#[derive(Clone, Copy)]
pub enum Bound {
    Var(&'static VarInfo),
    Macro(Value),
}

/// Compile-time environment of one function.
pub struct Scope<'a> {
    parent: Option<&'a Scope<'a>>,
    bindings: RefCell<Vec<(Value, Bound)>>,
    nslots: Cell<u32>,
    free: RefCell<Vec<(&'static VarInfo, CaptureSrc)>>,
}

impl<'a> Scope<'a> {
    pub fn new(parent: Option<&'a Scope<'a>>) -> Scope<'a> {
        Scope { parent, bindings: RefCell::new(Vec::new()), nslots: Cell::new(0), free: RefCell::new(Vec::new()) }
    }

    pub fn declare(&self, key: Value, letrec: bool) -> &'static VarInfo {
        let slot = self.nslots.get();
        self.nslots.set(slot + 1);
        let var = heap::alloc(VarInfo {
            name: key,
            slot,
            captured: Cell::new(false),
            mutated: Cell::new(false),
            letrec,
            boxed: Cell::new(false),
            pattern_depth: Cell::new(-1),
        });
        self.bindings.borrow_mut().push((key, Bound::Var(var)));
        var
    }

    pub fn declare_macro(&self, key: Value, mac: Value) {
        self.bindings.borrow_mut().push((key, Bound::Macro(mac)));
    }

    fn find(&self, key: Value) -> Option<Bound> {
        self.bindings.borrow().iter().rev().find(|(k, _)| *k == key).map(|(_, b)| *b)
    }

    pub fn mark(&self) -> usize {
        self.bindings.borrow().len()
    }

    pub fn release(&self, mark: usize) {
        self.bindings.borrow_mut().truncate(mark);
    }

    fn add_free(&self, var: &'static VarInfo, src: CaptureSrc) -> u32 {
        let mut free = self.free.borrow_mut();
        if let Some(i) = free.iter().position(|(v, _)| std::ptr::eq(*v, var)) {
            return i as u32;
        }
        free.push((var, src));
        (free.len() - 1) as u32
    }
}

pub enum Resolved {
    Local(&'static VarInfo),
    Captured(u32, &'static VarInfo),
    Macro(Value),
    /// Symbol and the module to look it up in.
    Global(Value, Value),
}

fn resolve_lexical(scope: &Scope, key: Value) -> Option<Resolved> {
    match scope.find(key) {
        Some(Bound::Var(var)) => return Some(Resolved::Local(var)),
        Some(Bound::Macro(m)) => return Some(Resolved::Macro(m)),
        None => {}
    }
    match resolve_lexical(scope.parent?, key)? {
        Resolved::Local(var) => {
            var.captured.set(true);
            var.update();
            Some(Resolved::Captured(scope.add_free(var, CaptureSrc::Local(var.slot)), var))
        }
        Resolved::Captured(outer, var) => Some(Resolved::Captured(scope.add_free(var, CaptureSrc::Captured(outer)), var)),
        other => Some(other),
    }
}

#[derive(Clone, Copy)]
pub struct Ctx {
    pub tail: bool,
    /// Whether definitions here are module-level.
    pub top: bool,
    /// Whether a definition may be here: at top level or in a body, and
    /// in `begin` and the like there, but not in an expression.
    pub definition: bool,
}

impl Ctx {
    /// An expression in the same position as far as tail calls go.
    pub fn expression(self) -> Ctx {
        Ctx { definition: false, ..self }
    }
    pub fn inner(tail: bool) -> Ctx {
        Ctx { tail, top: false, definition: false }
    }
}

pub type CoreFn = for<'a, 'b> fn(&Compiler, Value, &'a Scope<'b>, Ctx) -> R<Node>;
pub type RewriteFn = fn(&Compiler, Value) -> R<Value>;

thread_local! {
    static GLOBAL_REFS: RefCell<FxHashMap<(Value, Value), &'static GlobalRef>> = RefCell::new(FxHashMap::default());
}

pub fn global_ref(module: Value, symbol: Value) -> &'static GlobalRef {
    GLOBAL_REFS.with(|refs| {
        *refs.borrow_mut().entry((module, symbol)).or_insert_with(|| heap::alloc(GlobalRef { symbol, module, cache: Cell::new(None) }))
    })
}

pub struct Formals {
    pub req: Vec<Value>,
    pub opt: Vec<(Value, Option<Value>)>,
    pub rest: Option<Value>,
    pub keys: Vec<(Value, Option<Value>, Value)>,
    pub has_keys: bool,
    pub allow_other_keys: bool,
}

fn keyword_name(v: Value) -> Option<&'static str> {
    v.get::<Keyword>().and_then(|k| k.symbol.symbol_name())
}

pub fn parse_formals(formals: Value, star: bool) -> R<Formals> {
    let mut f = Formals { req: Vec::new(), opt: Vec::new(), rest: None, keys: Vec::new(), has_keys: false, allow_other_keys: false };
    #[derive(PartialEq)]
    enum Stage {
        Req,
        Opt,
        Key,
        Rest,
    }
    let mut stage = Stage::Req;
    let mut cur = formals;
    while let Some(p) = cur.as_pair() {
        let item = p.car();
        cur = p.cdr();
        if star && let Some(kw) = keyword_name(item) {
            match kw {
                "optional" => stage = Stage::Opt,
                "key" => {
                    stage = Stage::Key;
                    f.has_keys = true;
                }
                "allow-other-keys" => f.allow_other_keys = true,
                "rest" => stage = Stage::Rest,
                _ => return error::syntax("invalid keyword in parameter list", formals),
            }
            continue;
        }
        match stage {
            Stage::Req => {
                if !syntax::is_identifier(item) {
                    return error::syntax("invalid parameter", formals);
                }
                f.req.push(item);
            }
            Stage::Opt => match item.as_pair() {
                Some(spec) => f.opt.push((spec.car(), spec.cdr().as_pair().map(|d| d.car()))),
                None => f.opt.push((item, None)),
            },
            Stage::Key => match item.as_pair() {
                Some(spec) => {
                    let name = spec.car();
                    let rest = spec.cdr().list_to_vec().unwrap_or_default();
                    let kw = rest.get(1).copied().unwrap_or_else(|| crate::value::keyword(syntax::strip(name)));
                    f.keys.push((name, rest.first().copied(), kw));
                }
                None => f.keys.push((item, None, crate::value::keyword(syntax::strip(item)))),
            },
            Stage::Rest => f.rest = Some(item),
        }
    }
    if !cur.is_nil() {
        if !syntax::is_identifier(cur) {
            return error::syntax("invalid parameter list", formals);
        }
        f.rest = Some(cur);
    }
    Ok(f)
}

pub struct Compiler {
    pub module: Value,
    /// Location of the innermost enclosing form that has one; used for
    /// code that macros generate.
    pub site: Cell<Option<SourceLoc>>,
}

impl Compiler {
    pub fn resolve(&self, scope: &Scope, id: Value) -> Resolved {
        let mut key = id;
        let mut module = self.module;
        loop {
            if let Some(r) = resolve_lexical(scope, key) {
                return r;
            }
            match syntax::as_ident(key) {
                Some(ident) => {
                    module = ident.module;
                    // An identifier introduced by a top-level macro refers
                    // to a global of the macro's module, never to a local
                    // binding at the use site.
                    if ident.toplevel && syntax::as_ident(ident.parent).is_none() {
                        return Resolved::Global(ident.symbol, module);
                    }
                    key = ident.parent;
                }
                None => return Resolved::Global(key, module),
            }
        }
    }

    /// The macro an identifier in operator position refers to, if any.
    pub fn head_macro(&self, scope: &Scope, head: Value) -> Option<&'static Macro> {
        match self.resolve(scope, head) {
            Resolved::Macro(m) => m.downcast::<Macro>(),
            Resolved::Global(symbol, module) => {
                let var = module::module_variable(module, symbol)?;
                var.get::<Variable>()?.value.get().downcast::<Macro>()
            }
            _ => None,
        }
    }

    /// Whether `id` refers to the core binding called `name` (used for
    /// auxiliary keywords such as `else` and `=>`).
    pub fn is_keyword(&self, scope: &Scope, id: Value, name: &str) -> bool {
        if !syntax::is_identifier(id) || syntax::symbol_of(id).and_then(|s| s.symbol_name()) != Some(name) {
            return false;
        }
        matches!(self.resolve(scope, id), Resolved::Global(..) | Resolved::Macro(_))
    }

    pub fn compile(&self, x: Value, s: &Scope, c: Ctx) -> R<Node> {
        if syntax::is_identifier(x) {
            return self.compile_ref(x, s, c);
        }
        let Some(p) = x.as_pair() else {
            return Ok(Node::Const(x));
        };
        let outer_site = self.site.get();
        if let Some(loc) = reader::source_location(x) {
            self.site.set(Some(loc));
        }
        let result = self.compile_pair(x, p.car(), s, c);
        self.site.set(outer_site);
        result
    }

    fn compile_pair(&self, x: Value, head: Value, s: &Scope, c: Ctx) -> R<Node> {
        if syntax::is_identifier(head)
            && let Some(mac) = self.head_macro(s, head)
        {
            return match &mac.kind {
                MacroKind::Core(f) => f(self, x, s, c),
                _ => {
                    let expanded = syntax::expand(self, mac, x)?;
                    if let Some(loc) = reader::source_location(x) {
                        reader::set_source_location(expanded, loc);
                    }
                    self.compile(expanded, s, c)
                }
            };
        }
        self.compile_call(x, s, c)
    }

    fn compile_ref(&self, id: Value, s: &Scope, c: Ctx) -> R<Node> {
        if let Some(mac) = self.head_macro(s, id) {
            return self.compile_macro_ref(id, mac, s, c);
        }
        Ok(match self.resolve(s, id) {
            Resolved::Local(var) => Node::Local(var),
            Resolved::Captured(i, var) => Node::Captured(i, var),
            Resolved::Macro(_) => unreachable!("macros are handled above"),
            Resolved::Global(symbol, module) => Node::Global(global_ref(module, symbol)),
        })
    }

    /// A keyword used as an expression.  As in Guile, the macro is applied
    /// to the identifier itself: a transformer that accepts it (such as
    /// `identifier-syntax`) gives an expression, and the others signal the
    /// syntax error Guile's expander signals for the keyword.
    fn compile_macro_ref(&self, id: Value, mac: &'static Macro, s: &Scope, c: Ctx) -> R<Node> {
        match &mac.kind {
            MacroKind::Rules(_) | MacroKind::Procedural(_) => {
                let expanded = syntax::expand(self, mac, id)?;
                self.compile(expanded, s, c)
            }
            MacroKind::Defmacro(_) => no_match_error(id),
            MacroKind::Core(_) | MacroKind::Rewrite(_) => core_keyword_ref_error(id, mac),
        }
    }

    fn compile_call(&self, x: Value, s: &Scope, c: Ctx) -> R<Node> {
        let Some(items) = x.list_to_vec() else { return error::syntax("bad call form", syntax::strip(x)) };
        let f = self.compile(items[0], s, Ctx::inner(false))?;
        let mut args = Vec::with_capacity(items.len() - 1);
        for &item in &items[1..] {
            args.push(self.compile(item, s, Ctx::inner(false))?);
        }
        Ok(Node::Call(node(f), nodes(&args), c.tail))
    }

    pub fn compile_seq(&self, forms: &[Value], s: &Scope, c: Ctx) -> R<Node> {
        match forms.len() {
            0 => Ok(Node::Const(Value::UNSPECIFIED)),
            1 => self.compile(forms[0], s, c),
            n => {
                let mut out = Vec::with_capacity(n);
                for (i, &f) in forms.iter().enumerate() {
                    out.push(self.compile(f, s, Ctx { tail: c.tail && i == n - 1, ..c })?);
                }
                Ok(Node::Seq(nodes(&out)))
            }
        }
    }

    /// Compiles a body: internal definitions are scanned first so that they
    /// are mutually visible.  `whole` is the form the body belongs to, for
    /// error messages; like Guile, a body must not be empty or end with a
    /// definition.
    pub fn compile_body(&self, forms: &[Value], s: &Scope, tail: bool, whole: Value) -> R<Node> {
        let mut queue: VecDeque<Value> = forms.iter().copied().collect();
        let mut expanded: Vec<Value> = Vec::new();
        let mut declared: Vec<(Value, &'static VarInfo)> = Vec::new();
        // Whether the last form so far is a definition, if there is one.
        let mut ends_with_definition = None;
        // The index in `expanded` of the last (non-syntax) definition.
        let mut last_definition = None;
        while let Some(mut form) = queue.pop_front() {
            let mut keep = true;
            let mut definition = false;
            while let Some(p) = form.as_pair() {
                if !syntax::is_identifier(p.car()) {
                    break;
                }
                let Some(mac) = self.head_macro(s, p.car()) else { break };
                match (&mac.kind, mac.special) {
                    (_, Special::Begin) => {
                        let subs = p.cdr().list_to_vec().unwrap_or_default();
                        for sub in subs.into_iter().rev() {
                            queue.push_front(sub);
                        }
                        keep = false;
                        break;
                    }
                    (_, Special::Define) => {
                        if let Some(name) = define_target(form)
                            && !declared.iter().any(|(k, _)| *k == name)
                        {
                            declared.push((name, s.declare(name, true)));
                        }
                        definition = true;
                        break;
                    }
                    (_, Special::DefineSyntax) => {
                        self.define_syntax_form(form, Some(s))?;
                        keep = false;
                        definition = true;
                        break;
                    }
                    (MacroKind::Core(_), _) => break,
                    _ => {
                        let next = syntax::expand(self, mac, form)?;
                        if let Some(loc) = reader::source_location(form) {
                            reader::set_source_location(next, loc);
                        }
                        form = next;
                    }
                }
            }
            if keep || definition {
                ends_with_definition = Some(definition);
            }
            if keep {
                expanded.push(form);
                last_definition = if definition { Some(expanded.len() - 1) } else { last_definition };
            }
        }
        match ends_with_definition {
            None => return self.body_error("empty body", whole),
            Some(true) => return self.body_error("body should end with an expression", whole),
            Some(false) => {}
        }
        let body_ctx = |tail| Ctx { tail, top: false, definition: true };
        let mut out = Vec::with_capacity(expanded.len() + 1);
        if !declared.is_empty() {
            let vars: Vec<&'static VarInfo> = declared.iter().map(|(_, v)| *v).collect();
            out.push(Node::BindRec(heap::alloc_slice(&vars)));
        }
        // Guile's expand-body expands the expressions after the last
        // definition from the last one backwards, and then the forms up to
        // that definition in order; this decides which syntax error a body
        // with several reports.
        let n = expanded.len();
        let split = last_definition.map_or(0, |k| k + 1);
        let mut compiled = vec![Node::Const(Value::UNSPECIFIED); n];
        for i in (split..n).rev().chain(0..split) {
            compiled[i] = self.compile(expanded[i], s, body_ctx(tail && i == n - 1))?;
        }
        out.extend(compiled);
        Ok(match out.len() {
            0 => Node::Const(Value::UNSPECIFIED),
            1 => out[0],
            _ => Node::Seq(nodes(&out)),
        })
    }

    /// A syntax error about a body, located at the form it belongs to or
    /// else at the innermost form with a location.
    fn body_error<T>(&self, message: &str, whole: Value) -> R<T> {
        if reader::source_location(whole).is_none()
            && let Some(site) = self.site.get()
        {
            reader::set_source_location(whole, site);
        }
        error::syntax(message, syntax::strip(whole))
    }

    /// Compiles a body in a scope of its own, as `(let () body ...)`.
    pub fn compile_let_body(&self, forms: &[Value], s: &Scope, tail: bool) -> R<Node> {
        let mark = s.mark();
        let whole = Value::cons(syntax::core_id("let"), Value::cons(Value::NIL, Value::list(forms)));
        let body = self.compile_body(forms, s, tail, whole);
        s.release(mark);
        body
    }

    pub fn compile_lambda(
        &self,
        name: Value,
        formals_form: Value,
        formals: Formals,
        body: &[Value],
        s: &Scope,
        loc: Option<SourceLoc>,
    ) -> R<Node> {
        let whole = Value::cons(sym!("lambda"), Value::cons(formals_form, Value::list(body)));
        self.compile_lambda_of(name, formals_form, formals, body, s, loc, whole)
    }

    /// [`Self::compile_lambda`] for the form `whole`, which error messages
    /// about the body show.
    #[allow(clippy::too_many_arguments)]
    pub fn compile_lambda_of(
        &self,
        name: Value,
        formals_form: Value,
        formals: Formals,
        body: &[Value],
        s: &Scope,
        loc: Option<SourceLoc>,
        whole: Value,
    ) -> R<Node> {
        let inner = Scope::new(Some(s));
        let mut params: Vec<&'static VarInfo> = Vec::new();
        for &r in &formals.req {
            params.push(inner.declare(r, false));
        }
        let mut defaults: Vec<(&'static VarInfo, Option<Value>)> = Vec::new();
        for &(name, default) in &formals.opt {
            let var = inner.declare(name, false);
            params.push(var);
            defaults.push((var, default));
        }
        let rest = formals.rest.map(|r| {
            let var = inner.declare(r, false);
            params.push(var);
            var
        });
        let mut keys = Vec::new();
        for &(name, default, kw) in &formals.keys {
            let var = inner.declare(name, false);
            params.push(var);
            defaults.push((var, default));
            keys.push(KeyParam { keyword: kw, var });
        }
        let (doc, body) = match body {
            [first, rest @ ..] if first.is_string() && !rest.is_empty() => (*first, rest),
            _ => (Value::FALSE, body),
        };
        let mut seq = Vec::new();
        for (var, default) in defaults {
            let init = match default {
                Some(expr) => self.compile(expr, &inner, Ctx::inner(false))?,
                None => Node::Const(Value::FALSE),
            };
            seq.push(Node::Default(var, node(init)));
        }
        let body_node = self.compile_body(body, &inner, true, whole)?;
        let body_node = if seq.is_empty() {
            body_node
        } else {
            seq.push(body_node);
            Node::Seq(nodes(&seq))
        };
        let captures: Vec<CaptureSrc> = inner.free.borrow().iter().map(|(_, src)| *src).collect();
        let lambda = heap::alloc(Lambda {
            name: Cell::new(syntax::strip(name)),
            nreq: formals.req.len() as u32,
            nopt: formals.opt.len() as u32,
            rest,
            keys: heap::alloc_slice(&keys),
            has_keys: formals.has_keys,
            allow_other_keys: formals.allow_other_keys,
            params: heap::alloc_slice(&params),
            nslots: Cell::new(inner.nslots.get()),
            body: Cell::new(Some(node(body_node))),
            captures: Cell::new(heap::alloc_slice(&captures)),
            module: self.module,
            doc: Cell::new(doc),
            loc: loc.or(self.site.get()),
            formals: formals_form,
            boxed_params: Cell::new(None),
        });
        Ok(Node::Lambda(lambda))
    }

    /// Compiles a top-level form into a nullary function.
    pub fn compile_toplevel(&self, form: Value) -> R<&'static Lambda> {
        let scope = Scope::new(None);
        let body = self.compile(form, &scope, Ctx { tail: true, top: true, definition: true })?;
        Ok(heap::alloc(Lambda {
            name: Cell::new(Value::FALSE),
            nreq: 0,
            nopt: 0,
            rest: None,
            keys: &[],
            has_keys: false,
            allow_other_keys: false,
            params: &[],
            nslots: Cell::new(scope.nslots.get()),
            body: Cell::new(Some(node(body))),
            captures: Cell::new(&[]),
            module: self.module,
            doc: Cell::new(Value::FALSE),
            loc: reader::source_location(form),
            formals: Value::NIL,
            boxed_params: Cell::new(None),
        }))
    }

    /// Handles `define-syntax`, `define-syntax-rule` and `define-macro`
    /// at compile time.  With a scope the macro is local, otherwise it is
    /// defined in the current module.
    pub fn define_syntax_form(&self, form: Value, scope: Option<&Scope>) -> R<()> {
        let (name, mac) = syntax::macro_from_definition(self, form, scope.is_none())?;
        match scope {
            Some(s) => s.declare_macro(name, mac),
            None => module::module_define(self.module, syntax::strip(name), mac),
        }
        Ok(())
    }
}

/// The identifier a `define`-like form binds.
fn define_target(form: Value) -> Option<Value> {
    let mut target = form.as_pair()?.cdr().as_pair()?.car();
    // Curried definitions: (define ((f a) b) ...).
    while let Some(p) = target.as_pair() {
        target = p.car();
    }
    if syntax::is_identifier(target) { Some(target) } else { None }
}

fn items(x: Value) -> R<Vec<Value>> {
    match x.list_to_vec() {
        Some(v) => Ok(v),
        None => error::syntax("malformed form", syntax::strip(x)),
    }
}

fn name_lambda(n: &Node, name: Value) {
    if let Node::Lambda(l) = n
        && l.name.get().is_false()
    {
        l.name.set(syntax::strip(name));
    }
}

// ---- core forms -------------------------------------------------------------

fn c_quote(_: &Compiler, x: Value, _: &Scope, _: Ctx) -> R<Node> {
    let it = items(x)?;
    if it.len() != 2 {
        return error::syntax("bad quote", syntax::strip(x));
    }
    Ok(Node::Const(syntax::strip(it[1])))
}

fn has_unquote(x: Value) -> bool {
    if let Some(vec) = x.get::<crate::value::Vector>() {
        return vec.iter().any(has_unquote);
    }
    let Some(p) = x.as_pair() else { return false };
    if let Some(name) = syntax::symbol_of(p.car()).and_then(|s| s.symbol_name()) {
        match name {
            "unquote" | "unquote-splicing" => return true,
            "quasiquote" => return has_unquote(p.cdr()),
            _ => {}
        }
    }
    has_unquote(p.car()) || has_unquote(p.cdr())
}

fn qq(cc: &Compiler, x: Value, depth: u32, s: &Scope) -> R<Node> {
    if !has_unquote(x) {
        return Ok(Node::Const(syntax::strip(x)));
    }
    let call = |prim: &str, args: &[Node]| Node::Call(node(Node::Const(module::core_ref(prim))), nodes(args), false);
    if let Some(vec) = x.get::<crate::value::Vector>() {
        let list = qq(cc, Value::list(&vec.to_vec()), depth, s)?;
        return Ok(call("list->vector", &[list]));
    }
    let p = x.as_pair().expect("pair");
    let head_name = syntax::symbol_of(p.car()).and_then(|s| s.symbol_name());
    let second = p.cdr().as_pair().filter(|d| d.cdr().is_nil()).map(|d| d.car());
    match (head_name, second) {
        (Some("unquote"), Some(e)) => {
            return if depth == 1 {
                cc.compile(e, s, Ctx::inner(false))
            } else {
                Ok(call("list", &[Node::Const(sym!("unquote")), qq(cc, e, depth - 1, s)?]))
            };
        }
        (Some("quasiquote"), Some(e)) => {
            return Ok(call("list", &[Node::Const(sym!("quasiquote")), qq(cc, e, depth + 1, s)?]));
        }
        _ => {}
    }
    // (unquote-splicing e) in car position.
    if let Some(inner) = p.car().as_pair()
        && syntax::symbol_of(inner.car()).and_then(|s| s.symbol_name()) == Some("unquote-splicing")
        && let Some(e) = inner.cdr().as_pair().map(|d| d.car())
    {
        let rest = qq(cc, p.cdr(), depth, s)?;
        return if depth == 1 {
            let spliced = cc.compile(e, s, Ctx::inner(false))?;
            Ok(call("append", &[spliced, rest]))
        } else {
            let inner_form = call("list", &[Node::Const(sym!("unquote-splicing")), qq(cc, e, depth - 1, s)?]);
            Ok(call("cons", &[inner_form, rest]))
        };
    }
    let car = qq(cc, p.car(), depth, s)?;
    let cdr = qq(cc, p.cdr(), depth, s)?;
    Ok(call("cons", &[car, cdr]))
}

fn c_quasiquote(cc: &Compiler, x: Value, s: &Scope, _: Ctx) -> R<Node> {
    let it = items(x)?;
    if it.len() != 2 {
        return error::syntax("bad quasiquote", syntax::strip(x));
    }
    qq(cc, it[1], 1, s)
}

fn c_lambda_impl(cc: &Compiler, x: Value, s: &Scope, star: bool) -> R<Node> {
    let it = items(x)?;
    if it.len() < 3 {
        return error::syntax("bad lambda", syntax::strip(x));
    }
    let formals = parse_formals(it[1], star)?;
    cc.compile_lambda(Value::FALSE, it[1], formals, &it[2..], s, reader::source_location(x))
}

fn c_lambda(cc: &Compiler, x: Value, s: &Scope, _: Ctx) -> R<Node> {
    c_lambda_impl(cc, x, s, false)
}

fn c_lambda_star(cc: &Compiler, x: Value, s: &Scope, _: Ctx) -> R<Node> {
    c_lambda_impl(cc, x, s, true)
}

fn define_impl(cc: &Compiler, x: Value, s: &Scope, c: Ctx, star: bool, public: bool) -> R<Node> {
    if !c.definition {
        return error::syntax("definition in expression context, where definitions are not allowed,", syntax::strip(x));
    }
    let it = items(x)?;
    if it.len() < 2 {
        return error::syntax("bad define", syntax::strip(x));
    }
    let loc = reader::source_location(x);
    // Unwind curried targets into nested lambdas.
    let mut target = it[1];
    let mut body: Vec<Value> = it[2..].to_vec();
    let mut value: Option<Node> = None;
    let mut pending: Vec<Value> = Vec::new();
    while let Some(p) = target.as_pair() {
        pending.push(p.cdr());
        target = p.car();
    }
    if !syntax::is_identifier(target) {
        return error::syntax("bad define", syntax::strip(x));
    }
    let name = target;
    // Bind the variable before compiling the value so recursion resolves.
    enum Dest {
        Global(&'static GlobalRef),
        Local(&'static VarInfo),
    }
    let dest = if c.top {
        Dest::Global(global_ref(cc.module, syntax::strip(name)))
    } else {
        match cc.resolve(s, name) {
            Resolved::Local(var) if var.letrec => Dest::Local(var),
            _ => Dest::Local(s.declare(name, true)),
        }
    };
    if pending.is_empty() {
        let init = match body.len() {
            0 => Node::Const(Value::UNSPECIFIED),
            1 => cc.compile(body[0], s, Ctx::inner(false))?,
            _ => return error::syntax("bad define", syntax::strip(x)),
        };
        name_lambda(&init, name);
        value = Some(init);
    } else {
        // Innermost formals come first in `pending`.
        let lambda_sym = if star { sym!("lambda*") } else { sym!("lambda") };
        for (i, formals_form) in pending.iter().enumerate() {
            if i + 1 == pending.len() {
                let formals = parse_formals(*formals_form, star)?;
                value = Some(cc.compile_lambda(name, *formals_form, formals, &body, s, loc)?);
            } else {
                let lam = Value::cons(lambda_sym, Value::cons(*formals_form, Value::list(&body)));
                body = vec![lam];
            }
        }
    }
    let init = node(value.expect("define value"));
    match dest {
        Dest::Global(g) => {
            let define = Node::Define(g, init);
            if public {
                let export = Node::Call(
                    node(Node::Const(module::core_ref("%export"))),
                    nodes(&[Node::Const(cc.module), Node::Const(Value::list(&[syntax::strip(name)]))]),
                    false,
                );
                Ok(Node::Seq(nodes(&[define, export])))
            } else {
                Ok(define)
            }
        }
        Dest::Local(var) => Ok(Node::InitRec(var, init)),
    }
}

fn c_define(cc: &Compiler, x: Value, s: &Scope, c: Ctx) -> R<Node> {
    define_impl(cc, x, s, c, false, false)
}

fn c_define_star(cc: &Compiler, x: Value, s: &Scope, c: Ctx) -> R<Node> {
    define_impl(cc, x, s, c, true, false)
}

fn c_define_public(cc: &Compiler, x: Value, s: &Scope, c: Ctx) -> R<Node> {
    define_impl(cc, x, s, c, false, true)
}

fn c_define_star_public(cc: &Compiler, x: Value, s: &Scope, c: Ctx) -> R<Node> {
    define_impl(cc, x, s, c, true, true)
}

fn c_define_syntax(cc: &Compiler, x: Value, s: &Scope, c: Ctx) -> R<Node> {
    cc.define_syntax_form(x, if c.top { None } else { Some(s) })?;
    Ok(Node::Const(Value::UNSPECIFIED))
}

/// Guile's `_` is an auxiliary syntactic keyword (the wildcard of
/// `syntax-case` patterns): used as an expression, it is a syntax error.
fn c_underscore(_: &Compiler, x: Value, _: &Scope, _: Ctx) -> R<Node> {
    underscore_error(x)
}

fn underscore_error<T>(x: Value) -> R<T> {
    error::syntax_violation(sym!("_"), "bad use of '_' syntactic keyword", x, x)
}

fn no_match_error<T>(x: Value) -> R<T> {
    error::syntax("source expression failed to match any pattern", syntax::strip(x))
}

/// The error Guile's expander signals for a built-in keyword `id` used as
/// an expression.  Most of Guile's keywords are `syntax-rules` or
/// `syntax-case` macros whose patterns need a form; its core forms have
/// messages of their own.
fn core_keyword_ref_error<T>(id: Value, mac: &Macro) -> R<T> {
    let name = mac.name.symbol_name().unwrap_or("");
    let who = |message: &str| error::syntax_violation(mac.name, message, id, Value::FALSE);
    match name {
        "_" => underscore_error(id),
        "define" | "begin" | "define-syntax" | "let-syntax" | "letrec-syntax" | "eval-when" | "define-syntax-parameter" => {
            error::syntax("unexpected syntax", syntax::strip(id))
        }
        "lambda" | "lambda*" | "let" | "letrec" | "letrec*" | "set!" | "case-lambda" | "case-lambda*" => who(&format!("bad {name}")),
        "quote" | "with-ellipsis" | "syntax-parameterize" => who("bad syntax"),
        "syntax" => who("bad `syntax' form"),
        "unquote" | "unquote-splicing" => who("expression not valid outside of quasiquote"),
        "unsyntax" | "unsyntax-splicing" => error::syntax_violation(sym!("unsyntax"), "Invalid expression", id, Value::FALSE),
        _ => no_match_error(id),
    }
}

fn c_if(cc: &Compiler, x: Value, s: &Scope, c: Ctx) -> R<Node> {
    let it = items(x)?;
    if it.len() < 3 || it.len() > 4 {
        return error::syntax("bad if", syntax::strip(x));
    }
    let branch = c.expression();
    let test = cc.compile(it[1], s, Ctx::inner(false))?;
    let then = cc.compile(it[2], s, branch)?;
    let otherwise = match it.get(3) {
        Some(&e) => cc.compile(e, s, branch)?,
        None => Node::Const(Value::UNSPECIFIED),
    };
    Ok(Node::If(node(test), node(then), node(otherwise)))
}

fn c_when(cc: &Compiler, x: Value, s: &Scope, c: Ctx) -> R<Node> {
    let it = items(x)?;
    if it.len() < 2 {
        return error::syntax("bad when", syntax::strip(x));
    }
    let test = cc.compile(it[1], s, Ctx::inner(false))?;
    let body = cc.compile_let_body(&it[2..], s, c.tail)?;
    Ok(Node::If(node(test), node(body), node(Node::Const(Value::UNSPECIFIED))))
}

fn c_unless(cc: &Compiler, x: Value, s: &Scope, c: Ctx) -> R<Node> {
    let it = items(x)?;
    if it.len() < 2 {
        return error::syntax("bad unless", syntax::strip(x));
    }
    let test = cc.compile(it[1], s, Ctx::inner(false))?;
    let body = cc.compile_let_body(&it[2..], s, c.tail)?;
    Ok(Node::If(node(test), node(Node::Const(Value::UNSPECIFIED)), node(body)))
}

fn c_set(cc: &Compiler, x: Value, s: &Scope, _: Ctx) -> R<Node> {
    let it = items(x)?;
    if it.len() != 3 {
        return error::syntax("bad set!", syntax::strip(x));
    }
    if let Some(place) = it[1].as_pair() {
        // (set! (proc arg ...) value) => ((setter proc) arg ... value)
        let proc = cc.compile(place.car(), s, Ctx::inner(false))?;
        let setter = Node::Call(node(Node::Const(module::core_ref("setter"))), nodes(&[proc]), false);
        let mut args = Vec::new();
        for arg in items(place.cdr())? {
            args.push(cc.compile(arg, s, Ctx::inner(false))?);
        }
        args.push(cc.compile(it[2], s, Ctx::inner(false))?);
        return Ok(Node::Call(node(setter), nodes(&args), false));
    }
    if !syntax::is_identifier(it[1]) {
        return error::syntax("bad set!", syntax::strip(x));
    }
    let value = cc.compile(it[2], s, Ctx::inner(false))?;
    name_lambda(&value, it[1]);
    let value = node(value);
    Ok(match cc.resolve(s, it[1]) {
        Resolved::Local(var) => {
            var.mutated.set(true);
            var.update();
            Node::SetLocal(var, value)
        }
        Resolved::Captured(i, var) => {
            var.mutated.set(true);
            var.update();
            Node::SetCaptured(i, var, value)
        }
        Resolved::Macro(_) => return error::syntax("cannot set! a macro", syntax::strip(x)),
        Resolved::Global(symbol, module) => Node::SetGlobal(global_ref(module, symbol), value),
    })
}

fn c_begin(cc: &Compiler, x: Value, s: &Scope, c: Ctx) -> R<Node> {
    let it = items(x)?;
    cc.compile_seq(&it[1..], s, c)
}

fn binding_pairs(x: Value, bindings: Value) -> R<Vec<(Value, Option<Value>)>> {
    let mut out = Vec::new();
    for b in items(bindings)? {
        match b.as_pair() {
            Some(p) if syntax::is_identifier(p.car()) => out.push((p.car(), p.cdr().as_pair().map(|d| d.car()))),
            None if syntax::is_identifier(b) => out.push((b, None)),
            _ => return error::syntax("bad binding", syntax::strip(x)),
        }
    }
    Ok(out)
}

fn c_let(cc: &Compiler, x: Value, s: &Scope, c: Ctx) -> R<Node> {
    let it = items(x)?;
    if it.len() < 3 {
        return error::syntax("bad let", syntax::strip(x));
    }
    if syntax::is_identifier(it[1]) {
        return named_let(cc, x, &it, s, c);
    }
    let bindings = binding_pairs(x, it[1])?;
    let mut inits = Vec::with_capacity(bindings.len());
    for &(name, init) in &bindings {
        let n = match init {
            Some(e) => cc.compile(e, s, Ctx::inner(false))?,
            None => Node::Const(Value::UNSPECIFIED),
        };
        name_lambda(&n, name);
        inits.push(n);
    }
    let mark = s.mark();
    let mut seq = Vec::with_capacity(bindings.len() + 1);
    for (&(name, _), init) in bindings.iter().zip(inits) {
        seq.push(Node::Bind(s.declare(name, false), node(init)));
    }
    seq.push(cc.compile_body(&it[2..], s, c.tail, x)?);
    s.release(mark);
    Ok(Node::Seq(nodes(&seq)))
}

fn named_let(cc: &Compiler, x: Value, it: &[Value], s: &Scope, c: Ctx) -> R<Node> {
    if it.len() < 4 {
        return error::syntax("bad named let", syntax::strip(x));
    }
    let name = it[1];
    let bindings = binding_pairs(x, it[2])?;
    let mut inits = Vec::with_capacity(bindings.len());
    for &(_, init) in &bindings {
        inits.push(match init {
            Some(e) => cc.compile(e, s, Ctx::inner(false))?,
            None => Node::Const(Value::UNSPECIFIED),
        });
    }
    let mark = s.mark();
    let var = s.declare(name, true);
    let formals_form = Value::list(&bindings.iter().map(|(n, _)| *n).collect::<Vec<_>>());
    let formals = parse_formals(formals_form, false)?;
    let lambda = cc.compile_lambda_of(name, formals_form, formals, &it[3..], s, reader::source_location(x), x)?;
    s.release(mark);
    Ok(Node::Seq(nodes(&[
        Node::BindRec(heap::alloc_slice(&[var])),
        Node::InitRec(var, node(lambda)),
        Node::Call(node(Node::Local(var)), nodes(&inits), c.tail),
    ])))
}

fn c_let_star(cc: &Compiler, x: Value, s: &Scope, c: Ctx) -> R<Node> {
    let it = items(x)?;
    if it.len() < 3 {
        return error::syntax("bad let*", syntax::strip(x));
    }
    let bindings = binding_pairs(x, it[1])?;
    let mark = s.mark();
    let mut seq = Vec::with_capacity(bindings.len() + 1);
    for &(name, init) in &bindings {
        let n = match init {
            Some(e) => cc.compile(e, s, Ctx::inner(false))?,
            None => Node::Const(Value::UNSPECIFIED),
        };
        name_lambda(&n, name);
        seq.push(Node::Bind(s.declare(name, false), node(n)));
    }
    // Guile expands `let*` into nested `let`s, the innermost without
    // bindings.
    let whole = Value::cons(syntax::core_id("let"), Value::cons(Value::NIL, Value::list(&it[2..])));
    if let Some(loc) = reader::source_location(x) {
        reader::set_source_location(whole, loc);
    }
    seq.push(cc.compile_body(&it[2..], s, c.tail, whole)?);
    s.release(mark);
    Ok(Node::Seq(nodes(&seq)))
}

fn c_letrec(cc: &Compiler, x: Value, s: &Scope, c: Ctx) -> R<Node> {
    let it = items(x)?;
    if it.len() < 3 {
        return error::syntax("bad letrec", syntax::strip(x));
    }
    let bindings = binding_pairs(x, it[1])?;
    let mark = s.mark();
    let vars: Vec<&'static VarInfo> = bindings.iter().map(|(name, _)| s.declare(*name, true)).collect();
    let mut seq = vec![Node::BindRec(heap::alloc_slice(&vars))];
    for (&(name, init), &var) in bindings.iter().zip(&vars) {
        let n = match init {
            Some(e) => cc.compile(e, s, Ctx::inner(false))?,
            None => Node::Const(Value::UNSPECIFIED),
        };
        name_lambda(&n, name);
        seq.push(Node::InitRec(var, node(n)));
    }
    seq.push(cc.compile_body(&it[2..], s, c.tail, x)?);
    s.release(mark);
    Ok(Node::Seq(nodes(&seq)))
}

fn c_and(cc: &Compiler, x: Value, s: &Scope, c: Ctx) -> R<Node> {
    let it = items(x)?;
    match it.len() {
        1 => Ok(Node::Const(Value::TRUE)),
        2 => cc.compile(it[1], s, c),
        n => {
            let mut out = Vec::with_capacity(n - 1);
            for (i, &e) in it[1..].iter().enumerate() {
                out.push(cc.compile(e, s, Ctx::inner(c.tail && i == n - 2))?);
            }
            Ok(Node::And(nodes(&out)))
        }
    }
}

fn c_or(cc: &Compiler, x: Value, s: &Scope, c: Ctx) -> R<Node> {
    let it = items(x)?;
    match it.len() {
        1 => Ok(Node::Const(Value::FALSE)),
        2 => cc.compile(it[1], s, c),
        n => {
            let mut out = Vec::with_capacity(n - 1);
            for (i, &e) in it[1..].iter().enumerate() {
                out.push(cc.compile(e, s, Ctx::inner(c.tail && i == n - 2))?);
            }
            Ok(Node::Or(nodes(&out)))
        }
    }
}

fn prim_call(name: &str, args: &[Node]) -> Node {
    Node::Call(node(Node::Const(module::core_ref(name))), nodes(args), false)
}

/// Checks an interface specification of `use-modules` or of
/// `#:use-module` in `define-module` as Guile's macros do: a module name,
/// or a module name followed by keyword arguments.
fn check_interface_spec(whole: Value, spec: Value) -> R<()> {
    let Some(p) = spec.as_pair() else { return Ok(()) };
    if p.car().as_pair().is_none() {
        return Ok(());
    }
    let mut args = p.cdr();
    while let Some(arg) = args.as_pair() {
        let kw = arg.car();
        // A symbol written `:foo` stands for the keyword `#:foo`.
        let keyword_like = syntax::strip(kw).symbol_name().is_some_and(|name| name.starts_with(':') && name.len() > 1);
        if keyword_name(syntax::strip(kw)).is_none() && !keyword_like {
            return error::syntax_violation(sym!("define-module"), "expected keyword arg", whole, kw);
        }
        let Some(value) = arg.cdr().as_pair() else {
            return error::syntax("source expression failed to match any pattern", syntax::strip(args));
        };
        args = value.cdr();
    }
    Ok(())
}

fn c_define_module(_: &Compiler, x: Value, _: &Scope, _: Ctx) -> R<Node> {
    let it = items(x)?;
    for pair in it.windows(2).skip(2) {
        let kw = syntax::strip(pair[0]);
        if matches!(keyword_name(kw), Some("use-module" | "use-syntax")) {
            check_interface_spec(x, pair[1])?;
        }
    }
    Ok(prim_call("%define-module", &[Node::Const(syntax::strip(x.cdr()?))]))
}

fn c_use_modules(cc: &Compiler, x: Value, _: &Scope, _: Ctx) -> R<Node> {
    for spec in items(x)?.into_iter().skip(1) {
        check_interface_spec(x, spec)?;
    }
    Ok(prim_call("%use-modules", &[Node::Const(cc.module), Node::Const(syntax::strip(x.cdr()?))]))
}

fn c_export(cc: &Compiler, x: Value, _: &Scope, _: Ctx) -> R<Node> {
    Ok(prim_call("%export", &[Node::Const(cc.module), Node::Const(syntax::strip(x.cdr()?))]))
}

fn c_re_export(cc: &Compiler, x: Value, _: &Scope, _: Ctx) -> R<Node> {
    Ok(prim_call("%re-export", &[Node::Const(cc.module), Node::Const(syntax::strip(x.cdr()?))]))
}

fn at_impl(x: Value, public: bool) -> R<Node> {
    let it = items(x)?;
    if it.len() != 3 {
        return error::syntax("bad module reference", syntax::strip(x));
    }
    Ok(prim_call("%module-ref", &[Node::Const(syntax::strip(it[1])), Node::Const(syntax::strip(it[2])), Node::Const(Value::bool(public))]))
}

fn c_at(_: &Compiler, x: Value, _: &Scope, _: Ctx) -> R<Node> {
    at_impl(x, true)
}

fn c_at_at(_: &Compiler, x: Value, _: &Scope, _: Ctx) -> R<Node> {
    at_impl(x, false)
}

fn c_eval_when(cc: &Compiler, x: Value, s: &Scope, c: Ctx) -> R<Node> {
    let it = items(x)?;
    if it.len() < 2 {
        return error::syntax("bad eval-when", syntax::strip(x));
    }
    cc.compile_seq(&it[2..], s, c)
}

fn feature_present(req: Value) -> bool {
    if let Some(name) = syntax::symbol_of(req).and_then(|s| s.symbol_name()) {
        return matches!(
            name,
            "guile" | "guile-2" | "guile-2.2" | "guile-3" | "guile-3.0" | "r5rs" | "r7rs" | "full-unicode" | "else" | "lilytub"
        ) || name.starts_with("srfi-");
    }
    let Some(p) = req.as_pair() else { return false };
    let args = p.cdr().list_to_vec().unwrap_or_default();
    match syntax::symbol_of(p.car()).and_then(|s| s.symbol_name()) {
        Some("and") => args.iter().all(|r| feature_present(*r)),
        Some("or") => args.iter().any(|r| feature_present(*r)),
        Some("not") => !args.first().is_some_and(|r| feature_present(*r)),
        Some("library") => true,
        _ => false,
    }
}

fn c_cond_expand(cc: &Compiler, x: Value, s: &Scope, c: Ctx) -> R<Node> {
    for clause in items(x)?.into_iter().skip(1) {
        let parts = items(clause)?;
        if parts.first().is_some_and(|r| feature_present(*r)) {
            return cc.compile_seq(&parts[1..], s, c);
        }
    }
    Ok(Node::Const(Value::UNSPECIFIED))
}

fn c_delay(cc: &Compiler, x: Value, s: &Scope, _: Ctx) -> R<Node> {
    let it = items(x)?;
    if it.len() != 2 {
        return error::syntax("bad delay", syntax::strip(x));
    }
    let formals = parse_formals(Value::NIL, false)?;
    let thunk = cc.compile_lambda(Value::FALSE, Value::NIL, formals, &it[1..], s, reader::source_location(x))?;
    Ok(prim_call("make-promise", &[thunk]))
}

fn c_case_lambda_impl(cc: &Compiler, x: Value, s: &Scope, star: bool) -> R<Node> {
    let mut clauses = Vec::new();
    for clause in items(x)?.into_iter().skip(1) {
        let parts = items(clause)?;
        if parts.len() < 2 {
            return error::syntax("bad case-lambda clause", syntax::strip(x));
        }
        let formals = parse_formals(parts[0], star)?;
        clauses.push(cc.compile_lambda(Value::FALSE, parts[0], formals, &parts[1..], s, reader::source_location(x))?);
    }
    Ok(prim_call("%case-lambda", &clauses))
}

fn c_case_lambda(cc: &Compiler, x: Value, s: &Scope, _: Ctx) -> R<Node> {
    c_case_lambda_impl(cc, x, s, false)
}

fn c_case_lambda_star(cc: &Compiler, x: Value, s: &Scope, _: Ctx) -> R<Node> {
    c_case_lambda_impl(cc, x, s, true)
}

fn c_current_module_ref(cc: &Compiler, _: Value, _: &Scope, _: Ctx) -> R<Node> {
    Ok(Node::Const(cc.module))
}

pub fn defcore(name: &str, f: CoreFn, special: Special) {
    let mac = syntax::make_macro(MacroKind::Core(f), crate::value::intern(name), module::core_module(), special, true);
    module::defvar(name, mac);
}

pub fn defrewrite(name: &str, f: RewriteFn) {
    let mac = syntax::make_macro(MacroKind::Rewrite(f), crate::value::intern(name), module::core_module(), Special::None, true);
    module::defvar(name, mac);
}

pub(crate) fn init() {
    defcore("quote", c_quote, Special::None);
    defcore("quasiquote", c_quasiquote, Special::None);
    defcore("lambda", c_lambda, Special::None);
    defcore("λ", c_lambda, Special::None);
    defcore("lambda*", c_lambda_star, Special::None);
    defcore("define", c_define, Special::Define);
    defcore("define*", c_define_star, Special::Define);
    defcore("define-public", c_define_public, Special::Define);
    defcore("define*-public", c_define_star_public, Special::Define);
    defcore("define-inlinable", c_define, Special::Define);
    defcore("define-syntax", c_define_syntax, Special::DefineSyntax);
    defcore("define-syntax-rule", c_define_syntax, Special::DefineSyntax);
    defcore("define-macro", c_define_syntax, Special::DefineSyntax);
    defcore("defmacro", c_define_syntax, Special::DefineSyntax);
    defcore("define-public-macro", c_define_syntax, Special::DefineSyntax);
    defcore("defmacro-public", c_define_syntax, Special::DefineSyntax);
    defcore("defmacro*", c_define_syntax, Special::DefineSyntax);
    defcore("defmacro*-public", c_define_syntax, Special::DefineSyntax);
    defcore("if", c_if, Special::None);
    defcore("_", c_underscore, Special::None);
    defcore("when", c_when, Special::None);
    defcore("unless", c_unless, Special::None);
    defcore("set!", c_set, Special::None);
    defcore("begin", c_begin, Special::Begin);
    defcore("let", c_let, Special::None);
    defcore("let*", c_let_star, Special::None);
    defcore("letrec", c_letrec, Special::None);
    defcore("letrec*", c_letrec, Special::None);
    defcore("and", c_and, Special::None);
    defcore("or", c_or, Special::None);
    defcore("define-module", c_define_module, Special::None);
    defcore("use-modules", c_use_modules, Special::None);
    defcore("export", c_export, Special::None);
    defcore("export!", c_export, Special::None);
    defcore("export-syntax", c_export, Special::None);
    defcore("re-export", c_re_export, Special::None);
    defcore("@", c_at, Special::None);
    defcore("@@", c_at_at, Special::None);
    defcore("eval-when", c_eval_when, Special::None);
    defcore("cond-expand", c_cond_expand, Special::None);
    defcore("delay", c_delay, Special::None);
    defcore("case-lambda", c_case_lambda, Special::None);
    defcore("case-lambda*", c_case_lambda_star, Special::None);
    defcore("%current-compile-module", c_current_module_ref, Special::None);
}
