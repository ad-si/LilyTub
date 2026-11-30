//! Derived syntax, implemented as source-to-source rewrites.
//!
//! Rewrites refer to core forms through [`core_id`] identifiers and to
//! run-time helpers through embedded procedure objects, so they cannot be
//! captured by bindings at the use site.

use crate::compile::{Compiler, defrewrite};
use crate::error::{self, R};
use crate::module::core_ref;
use crate::syntax::{core_id as k, is_identifier, strip, symbol_of};
use crate::value::{Value, gensym, keyword_str};

fn l(items: &[Value]) -> Value {
    Value::list(items)
}

fn items(x: Value) -> R<Vec<Value>> {
    match x.list_to_vec() {
        Some(v) => Ok(v),
        None => error::syntax("malformed form", strip(x)),
    }
}

fn name_is(v: Value, name: &str) -> bool {
    is_identifier(v) && symbol_of(v).and_then(|s| s.symbol_name()) == Some(name)
}

fn begin(forms: &[Value]) -> Value {
    Value::cons(k("begin"), l(forms))
}

/// `(let () body ...)`: Guile makes the bodies of `cond` and `case`
/// clauses bodies, where definitions are allowed.
fn let_body(forms: &[Value]) -> Value {
    l(&[&[k("let"), Value::NIL], forms].concat())
}

fn thunk(body: &[Value]) -> Value {
    Value::cons(k("lambda"), Value::cons(Value::NIL, l(body)))
}

fn quote(v: Value) -> Value {
    l(&[k("quote"), v])
}

fn r_cond(_: &Compiler, x: Value) -> R<Value> {
    let clauses = items(x)?;
    let mut out = l(&[k("if"), Value::FALSE, Value::FALSE]);
    for &clause in clauses[1..].iter().rev() {
        let parts = items(clause)?;
        if parts.is_empty() {
            return error::syntax("bad cond clause", strip(clause));
        }
        if name_is(parts[0], "else") {
            out = let_body(&parts[1..]);
        } else if parts.len() == 1 {
            out = l(&[k("or"), parts[0], out]);
        } else if name_is(parts[1], "=>") && parts.len() == 3 {
            let t = gensym("cond");
            out = l(&[k("let"), l(&[l(&[t, parts[0]])]), l(&[k("if"), t, l(&[parts[2], t]), out])]);
        } else {
            out = l(&[k("if"), parts[0], let_body(&parts[1..]), out]);
        }
    }
    Ok(out)
}

fn r_case(_: &Compiler, x: Value) -> R<Value> {
    let parts = items(x)?;
    if parts.len() < 2 {
        return error::syntax("bad case", strip(x));
    }
    let t = gensym("case");
    let mut out = l(&[k("if"), Value::FALSE, Value::FALSE]);
    for &clause in parts[2..].iter().rev() {
        let cp = items(clause)?;
        if cp.is_empty() {
            return error::syntax("bad case clause", strip(clause));
        }
        let body = if cp.len() == 3 && name_is(cp[1], "=>") { l(&[cp[2], t]) } else { let_body(&cp[1..]) };
        if name_is(cp[0], "else") {
            out = body;
        } else {
            let test = l(&[core_ref("memv"), t, quote(cp[0])]);
            out = l(&[k("if"), test, body, out]);
        }
    }
    Ok(l(&[k("let"), l(&[l(&[t, parts[1]])]), out]))
}

fn r_do(_: &Compiler, x: Value) -> R<Value> {
    let parts = items(x)?;
    if parts.len() < 3 {
        return error::syntax("bad do", strip(x));
    }
    let name = gensym("do");
    let mut bindings = Vec::new();
    let mut steps = Vec::new();
    for spec in items(parts[1])? {
        let sp = items(spec)?;
        if sp.len() < 2 {
            return error::syntax("bad do binding", strip(spec));
        }
        bindings.push(l(&[sp[0], sp[1]]));
        steps.push(sp.get(2).copied().unwrap_or(sp[0]));
    }
    let test = items(parts[2])?;
    if test.is_empty() {
        return error::syntax("bad do test", strip(x));
    }
    let mut body = parts[3..].to_vec();
    body.push(Value::cons(name, l(&steps)));
    Ok(l(&[k("let"), name, l(&bindings), l(&[k("if"), test[0], begin(&test[1..]), begin(&body)])]))
}

fn call_with_values(producer_body: Value, formals: Value, body: &[Value]) -> Value {
    l(&[core_ref("call-with-values"), thunk(&[producer_body]), Value::cons(k("lambda"), Value::cons(formals, l(body)))])
}

fn r_receive(_: &Compiler, x: Value) -> R<Value> {
    let parts = items(x)?;
    if parts.len() < 4 {
        return error::syntax("bad receive", strip(x));
    }
    Ok(call_with_values(parts[2], parts[1], &parts[3..]))
}

fn r_let_values(_: &Compiler, x: Value) -> R<Value> {
    let parts = items(x)?;
    if parts.len() < 3 {
        return error::syntax("bad let-values", strip(x));
    }
    let mut out = Value::cons(k("let"), Value::cons(Value::NIL, l(&parts[2..])));
    for binding in items(parts[1])?.into_iter().rev() {
        let bp = items(binding)?;
        if bp.len() != 2 {
            return error::syntax("bad let-values binding", strip(binding));
        }
        out = call_with_values(bp[1], bp[0], &[out]);
    }
    Ok(out)
}

fn r_define_values(_: &Compiler, x: Value) -> R<Value> {
    let parts = items(x)?;
    if parts.len() != 3 {
        return error::syntax("bad define-values", strip(x));
    }
    let mut names = Vec::new();
    let mut cur = parts[1];
    while let Some(p) = cur.as_pair() {
        names.push(p.car());
        cur = p.cdr();
    }
    let rest = if cur.is_nil() { None } else { Some(cur) };
    let temps: Vec<Value> = names.iter().map(|_| gensym("v")).collect();
    let rest_temp = rest.map(|_| gensym("rest"));
    let mut forms = Vec::new();
    for name in names.iter().chain(rest.iter()) {
        forms.push(l(&[k("define"), *name, Value::FALSE]));
    }
    let mut sets: Vec<Value> = names.iter().zip(&temps).map(|(n, t)| l(&[k("set!"), *n, *t])).collect();
    if let (Some(r), Some(t)) = (rest, rest_temp) {
        sets.push(l(&[k("set!"), r, t]));
    }
    let formals = Value::list_with_tail(&temps, rest_temp.unwrap_or(Value::NIL));
    forms.push(call_with_values(parts[2], formals, &sets));
    Ok(begin(&forms))
}

fn dynamic_bindings(x: Value, what: &str) -> R<Value> {
    let parts = items(x)?;
    if parts.len() < 3 {
        return error::syntax(&format!("bad {what}"), strip(x));
    }
    let mut targets = vec![core_ref("list")];
    let mut values = vec![core_ref("list")];
    for binding in items(parts[1])? {
        let bp = items(binding)?;
        if bp.len() != 2 {
            return error::syntax(&format!("bad {what} binding"), strip(binding));
        }
        targets.push(bp[0]);
        values.push(bp[1]);
    }
    Ok(l(&[core_ref("with-fluids*"), l(&targets), l(&values), thunk(&parts[2..])]))
}

fn r_parameterize(_: &Compiler, x: Value) -> R<Value> {
    dynamic_bindings(x, "parameterize")
}

fn r_with_fluids(_: &Compiler, x: Value) -> R<Value> {
    dynamic_bindings(x, "with-fluids")
}

fn r_fluid_let(_: &Compiler, x: Value) -> R<Value> {
    let parts = items(x)?;
    if parts.len() < 3 {
        return error::syntax("bad fluid-let", strip(x));
    }
    let mut lets = Vec::new();
    let mut enter = Vec::new();
    let mut leave = Vec::new();
    for binding in items(parts[1])? {
        let bp = items(binding)?;
        if bp.len() != 2 {
            return error::syntax("bad fluid-let binding", strip(binding));
        }
        let (new, old) = (gensym("new"), gensym("old"));
        lets.push(l(&[new, bp[1]]));
        lets.push(l(&[old, bp[0]]));
        enter.push(l(&[k("set!"), bp[0], new]));
        leave.push(l(&[k("set!"), bp[0], old]));
    }
    Ok(l(&[k("let"), l(&lets), l(&[core_ref("dynamic-wind"), thunk(&enter), thunk(&parts[2..]), thunk(&leave)])]))
}

fn r_and_let_star(_: &Compiler, x: Value) -> R<Value> {
    let parts = items(x)?;
    if parts.len() < 2 {
        return error::syntax("bad and-let*", strip(x));
    }
    let clauses = items(parts[1])?;
    let mut out = if parts.len() > 2 { begin(&parts[2..]) } else { Value::TRUE };
    let last_index = clauses.len().wrapping_sub(1);
    for (i, &clause) in clauses.iter().enumerate().rev() {
        let body_is_default = parts.len() == 2 && i == last_index;
        if is_identifier(clause) {
            out = if body_is_default { clause } else { l(&[k("if"), clause, out, Value::FALSE]) };
            continue;
        }
        let cp = items(clause)?;
        match cp.len() {
            1 => out = if body_is_default { cp[0] } else { l(&[k("if"), cp[0], out, Value::FALSE]) },
            2 => {
                let inner = if body_is_default { cp[0] } else { l(&[k("if"), cp[0], out, Value::FALSE]) };
                out = l(&[k("let"), l(&[l(&[cp[0], cp[1]])]), inner]);
            }
            _ => return error::syntax("bad and-let* clause", strip(clause)),
        }
    }
    Ok(out)
}

fn r_while(_: &Compiler, x: Value) -> R<Value> {
    let parts = items(x)?;
    if parts.len() < 2 {
        return error::syntax("bad while", strip(x));
    }
    let name = gensym("while");
    // `break` and `continue` are deliberately visible to the body.
    let brk = crate::intern("break");
    let cont = crate::intern("continue");
    let iteration = l(&[core_ref("call/ec"), Value::cons(k("lambda"), Value::cons(l(&[cont]), l(&parts[2..])))]);
    let step = if parts.len() > 2 { begin(&[iteration, l(&[name])]) } else { l(&[name]) };
    let looping = l(&[k("let"), name, Value::NIL, l(&[k("if"), parts[1], step, Value::FALSE])]);
    // (break) yields #t, (break v) yields v.
    let escape = gensym("escape");
    let break_fn = l(&[
        k("lambda"),
        crate::intern("args"),
        l(&[
            core_ref("apply"),
            escape,
            l(&[k("if"), l(&[core_ref("null?"), crate::intern("args")]), quote(l(&[Value::TRUE])), crate::intern("args")]),
        ]),
    ]);
    Ok(l(&[core_ref("call/ec"), l(&[k("lambda"), l(&[escape]), l(&[k("let"), l(&[l(&[brk, break_fn])]), looping])])]))
}

fn cut_impl(x: Value) -> R<Value> {
    let parts = items(x)?;
    if parts.len() < 2 {
        return error::syntax("bad cut", strip(x));
    }
    let mut formals = Vec::new();
    let mut call = Vec::new();
    let mut rest = None;
    for &part in &parts[1..] {
        if name_is(part, "<>") {
            let g = gensym("slot");
            formals.push(g);
            call.push(g);
        } else if name_is(part, "<...>") {
            rest = Some(gensym("rest"));
        } else {
            call.push(part);
        }
    }
    Ok(match rest {
        Some(r) => {
            let mut applied = vec![core_ref("apply")];
            applied.extend(call);
            applied.push(r);
            l(&[k("lambda"), Value::list_with_tail(&formals, r), l(&applied)])
        }
        None => l(&[k("lambda"), l(&formals), l(&call)]),
    })
}

fn r_cut(_: &Compiler, x: Value) -> R<Value> {
    cut_impl(x)
}

/// The file name of `(include file)` or `(include-from-path file)`.
fn include_file_name(x: Value) -> R<(Value, String)> {
    match x.list_to_vec().as_deref() {
        Some(&[_, file]) => match strip(file).as_string() {
            Some(name) => Ok((file, name)),
            None => error::misc(
                "string->utf8",
                "Wrong type argument in position ~A (expecting ~A): ~S",
                &[Value::int(1), Value::str("string"), strip(file)],
            ),
        },
        _ => error::syntax("source expression failed to match any pattern", strip(x)),
    }
}

/// psyntax's `include`: the data in the file, read when the form is
/// expanded, spliced in as `(begin datum ...)`.  A relative file name is
/// relative to the directory of the file the form was read from.
fn r_include(_: &Compiler, x: Value) -> R<Value> {
    let (file, name) = include_file_name(x)?;
    let path = std::path::Path::new(&name);
    let full = if path.is_absolute() {
        name.clone()
    } else {
        let dir = [file, x]
            .into_iter()
            .find_map(crate::reader::source_location)
            .and_then(|loc| loc.file.as_string())
            .and_then(|f| std::path::Path::new(&f).parent().map(|d| d.to_path_buf()));
        match dir {
            Some(dir) => dir.join(path).to_string_lossy().into_owned(),
            None => {
                return error::misc("include", "attempt to include relative file name but could not determine base dir", &[]);
            }
        }
    };
    let port = crate::port::open_input_file(&full)?;
    let p = crate::port::as_port(port).unwrap();
    let mut forms = Vec::new();
    let result = loop {
        match crate::reader::read(p) {
            Ok(v) if v == Value::EOF => break Ok(()),
            Ok(v) => forms.push(v),
            Err(e) => break Err(e),
        }
    };
    p.close();
    result?;
    Ok(begin(&forms))
}

/// psyntax's `include-from-path`: `include` of the file found on
/// `%load-path`.
fn r_include_from_path(c: &Compiler, x: Value) -> R<Value> {
    let (file, name) = include_file_name(x)?;
    let Some(found) = crate::eval::search_load_path(&name) else {
        return error::syntax_violation(crate::sym!("include-from-path"), "file not found in path", strip(x), strip(file));
    };
    let canonical = std::fs::canonicalize(&found).map_or(found, |p| p.to_string_lossy().into_owned());
    r_include(c, l(&[k("include"), Value::str(&canonical)]))
}

fn r_false_if_exception(_: &Compiler, x: Value) -> R<Value> {
    let parts = items(x)?;
    if parts.len() < 2 {
        return error::syntax("bad false-if-exception", strip(x));
    }
    let handler = l(&[k("lambda"), gensym("args"), Value::FALSE]);
    Ok(l(&[core_ref("catch"), Value::TRUE, thunk(&[parts[1]]), handler]))
}

fn r_with_syntax(_: &Compiler, x: Value) -> R<Value> {
    let parts = items(x)?;
    if parts.len() < 3 {
        return error::syntax("bad with-syntax", strip(x));
    }
    let mut patterns = Vec::new();
    let mut exprs = vec![core_ref("list")];
    for binding in items(parts[1])? {
        let bp = items(binding)?;
        if bp.len() != 2 {
            return error::syntax("bad with-syntax binding", strip(binding));
        }
        patterns.push(bp[0]);
        exprs.push(bp[1]);
    }
    let body = Value::cons(k("let"), Value::cons(Value::NIL, l(&parts[2..])));
    Ok(l(&[k("syntax-case"), l(&exprs), Value::NIL, l(&[l(&patterns), body])]))
}

fn r_define_record_type(_: &Compiler, x: Value) -> R<Value> {
    // (define-record-type name (constructor field ...) predicate
    //   (field accessor [modifier]) ...)
    let parts = items(x)?;
    if parts.len() < 4 {
        return error::syntax("bad define-record-type", strip(x));
    }
    let type_name = match parts[1].as_pair() {
        Some(p) => p.car(),
        None => parts[1],
    };
    let mut field_names = Vec::new();
    let mut field_specs = Vec::new();
    for &spec in &parts[4..] {
        let sp = if is_identifier(spec) { vec![spec] } else { items(spec)? };
        field_names.push(sp[0]);
        field_specs.push(sp);
    }
    let mut forms = vec![l(&[k("define"), type_name, l(&[core_ref("make-record-type"), quote(type_name), quote(l(&field_names))])])];
    match parts[2].as_pair() {
        Some(ctor) => forms.push(l(&[k("define"), ctor.car(), l(&[core_ref("record-constructor"), type_name, quote(ctor.cdr())])])),
        None if is_identifier(parts[2]) => {
            forms.push(l(&[k("define"), parts[2], l(&[core_ref("record-constructor"), type_name])]));
        }
        None => {}
    }
    if is_identifier(parts[3]) {
        forms.push(l(&[k("define"), parts[3], l(&[core_ref("record-predicate"), type_name])]));
    }
    for sp in field_specs {
        if let Some(&accessor) = sp.get(1) {
            forms.push(l(&[k("define"), accessor, l(&[core_ref("record-accessor"), type_name, quote(sp[0])])]));
        }
        if let Some(&modifier) = sp.get(2) {
            forms.push(l(&[k("define"), modifier, l(&[core_ref("record-modifier"), type_name, quote(sp[0])])]));
        }
    }
    Ok(begin(&forms))
}

fn r_let_ec(_: &Compiler, x: Value) -> R<Value> {
    // (let/ec k body ...)
    let parts = items(x)?;
    if parts.len() < 3 {
        return error::syntax("bad let-escape-continuation", strip(x));
    }
    let proc = Value::cons(k("lambda"), Value::cons(l(&[parts[1]]), l(&parts[2..])));
    Ok(l(&[core_ref("call/ec"), proc]))
}

fn r_ignore(_: &Compiler, _: Value) -> R<Value> {
    Ok(l(&[k("if"), Value::FALSE, Value::FALSE]))
}

/// `(read-set! opt val)` => `(read-options (append (read-options) (list 'opt val)))`
/// (`define-option-interface` in boot-9.scm).
fn r_read_set(_: &Compiler, x: Value) -> R<Value> {
    let parts = items(x)?;
    if parts.len() != 3 {
        return error::syntax("bad read-set!", strip(x));
    }
    let options = core_ref("read-options");
    let current = l(&[options]);
    let setting = l(&[core_ref("list"), quote(parts[1]), parts[2]]);
    Ok(l(&[options, l(&[core_ref("append"), current, setting])]))
}

fn r_define_once(_: &Compiler, x: Value) -> R<Value> {
    let parts = items(x)?;
    if parts.len() != 3 {
        return error::syntax("bad define-once", strip(x));
    }
    let existing = l(&[k("if"), l(&[core_ref("defined?"), quote(parts[1])]), parts[1], parts[2]]);
    Ok(l(&[k("define"), parts[1], existing]))
}

fn r_begin_like(_: &Compiler, x: Value) -> R<Value> {
    Ok(Value::cons(k("begin"), x.cdr()?))
}

fn r_let_keywords(_: &Compiler, x: Value) -> R<Value> {
    // (let-keywords args allow-other-keys? ((name default) ...) body ...)
    let parts = items(x)?;
    if parts.len() < 4 {
        return error::syntax("bad let-keywords", strip(x));
    }
    let mut formals = vec![keyword_str("key")];
    formals.extend(items(parts[3])?);
    if parts[2].is_true() {
        formals.push(keyword_str("allow-other-keys"));
    }
    let lambda = Value::cons(k("lambda*"), Value::cons(l(&formals), l(&parts[4..])));
    Ok(l(&[core_ref("apply"), lambda, parts[1]]))
}

fn r_let_optional(_: &Compiler, x: Value) -> R<Value> {
    // (let-optional args ((name default) ...) body ...)
    let parts = items(x)?;
    if parts.len() < 3 {
        return error::syntax("bad let-optional", strip(x));
    }
    let mut formals = vec![keyword_str("optional")];
    formals.extend(items(parts[2])?);
    let lambda = Value::cons(k("lambda*"), Value::cons(l(&formals), l(&parts[3..])));
    Ok(l(&[core_ref("apply"), lambda, parts[1]]))
}

pub(crate) fn init() {
    defrewrite("cond", r_cond);
    defrewrite("case", r_case);
    defrewrite("do", r_do);
    defrewrite("receive", r_receive);
    defrewrite("let-values", r_let_values);
    defrewrite("let*-values", r_let_values);
    defrewrite("define-values", r_define_values);
    defrewrite("parameterize", r_parameterize);
    defrewrite("with-fluids", r_with_fluids);
    defrewrite("fluid-let", r_fluid_let);
    defrewrite("and-let*", r_and_let_star);
    defrewrite("while", r_while);
    defrewrite("cut", r_cut);
    defrewrite("cute", r_cut);
    defrewrite("false-if-exception", r_false_if_exception);
    defrewrite("include", r_include);
    defrewrite("include-from-path", r_include_from_path);
    defrewrite("with-syntax", r_with_syntax);
    defrewrite("define-record-type", r_define_record_type);
    defrewrite("define-once", r_define_once);
    defrewrite("let-escape-continuation", r_let_ec);
    defrewrite("let/ec", r_let_ec);
    defrewrite("begin-deprecated", r_begin_like);
    defrewrite("debug-set!", r_ignore);
    defrewrite("read-set!", r_read_set);
    defrewrite("print-set!", r_ignore);
    defrewrite("use-syntax", r_ignore);
    defrewrite("let-keywords", r_let_keywords);
    defrewrite("let-keywords*", r_let_keywords);
    defrewrite("let-optional", r_let_optional);
    defrewrite("let-optional*", r_let_optional);
}
