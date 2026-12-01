//! `(ice-9 match)` pattern matching, compiled to conditionals.

use crate::compile::{Compiler, defrewrite};
use crate::error::{self, R};
use crate::module::core_ref;
use crate::syntax::{core_id as k, is_identifier, strip, symbol_of};
use crate::value::{Keyword, Value, Vector, gensym};

fn l(items: &[Value]) -> Value {
    Value::list(items)
}

fn name_of(v: Value) -> Option<&'static str> {
    if is_identifier(v) { symbol_of(v).and_then(|s| s.symbol_name()) } else { None }
}

fn is_ellipsis(v: Value) -> bool {
    matches!(name_of(v), Some("..." | "___"))
}

fn let1(var: Value, init: Value, body: Value) -> Value {
    l(&[k("let"), l(&[l(&[var, init])]), body])
}

fn if3(test: Value, then: Value, otherwise: Value) -> Value {
    l(&[k("if"), test, then, otherwise])
}

fn call(prim: &str, args: &[Value]) -> Value {
    let mut items = vec![core_ref(prim)];
    items.extend_from_slice(args);
    l(&items)
}

fn quote(v: Value) -> Value {
    l(&[k("quote"), v])
}

/// Variables bound by a pattern, in order of appearance.
fn pattern_vars(pat: Value, out: &mut Vec<Value>) {
    if is_identifier(pat) {
        // Like upstream's match-extract-vars, `..1` never names a variable.
        if !matches!(name_of(pat), Some("_" | "..." | "___" | "..1")) && !out.contains(&pat) {
            out.push(pat);
        }
        return;
    }
    if let Some(vec) = pat.get::<Vector>() {
        for item in vec.iter() {
            pattern_vars(item, out);
        }
        return;
    }
    let Some(p) = pat.as_pair() else { return };
    match name_of(p.car()) {
        Some("quote") => {}
        Some("?") => {
            // (? pred pat ...)
            if let Some(rest) = p.cdr().as_pair() {
                for sub in rest.cdr().iter() {
                    pattern_vars(sub, out);
                }
            }
        }
        Some("=") => {
            if let Some(rest) = p.cdr().as_pair() {
                for sub in rest.cdr().iter() {
                    pattern_vars(sub, out);
                }
            }
        }
        Some("and" | "or" | "not") => {
            for sub in p.cdr().iter() {
                pattern_vars(sub, out);
            }
        }
        Some("$") => {
            if let Some(rest) = p.cdr().as_pair() {
                for sub in rest.cdr().iter() {
                    pattern_vars(sub, out);
                }
            }
        }
        _ => {
            pattern_vars(p.car(), out);
            pattern_vars(p.cdr(), out);
        }
    }
}

/// Generates code matching the value of variable `v` against `pat`,
/// continuing with `sk` on success and `fk` on failure.  `fk` must be
/// cheap to duplicate.
fn gen_match(pat: Value, v: Value, sk: Value, fk: Value) -> R<Value> {
    if is_identifier(pat) {
        return Ok(match name_of(pat) {
            Some("_") => sk,
            _ => let1(pat, v, sk),
        });
    }
    if pat.is_nil() {
        return Ok(if3(call("null?", &[v]), sk, fk));
    }
    if let Some(vec) = pat.get::<Vector>() {
        let list = gensym("vec");
        let inner = gen_match(l(&vec.to_vec()), list, sk, fk)?;
        return Ok(if3(call("vector?", &[v]), let1(list, call("vector->list", &[v]), inner), fk));
    }
    let Some(p) = pat.as_pair() else {
        // Self-evaluating literal.
        let literal = if pat.is::<Keyword>() { pat } else { quote(pat) };
        return Ok(if3(call("equal?", &[v, literal]), sk, fk));
    };
    let args = p.cdr();
    match name_of(p.car()) {
        Some("quote") => {
            let datum = args.car()?;
            return Ok(if3(call("equal?", &[v, quote(datum)]), sk, fk));
        }
        Some("?") => {
            let Some(rest) = args.as_pair() else { return error::syntax("bad ? pattern", strip(pat)) };
            let inner = gen_and(rest.cdr(), v, sk, fk)?;
            return Ok(if3(l(&[rest.car(), v]), inner, fk));
        }
        Some("=") => {
            let Some(rest) = args.as_pair() else { return error::syntax("bad = pattern", strip(pat)) };
            let field = gensym("field");
            let inner = gen_and(rest.cdr(), field, sk, fk)?;
            return Ok(let1(field, l(&[rest.car(), v]), inner));
        }
        Some("and") => return gen_and(args, v, sk, fk),
        Some("or") => {
            let alternatives = args.list_to_vec().unwrap_or_default();
            if alternatives.is_empty() {
                return Ok(fk);
            }
            // The success continuation becomes a procedure of the
            // variables the alternatives bind.
            let mut vars = Vec::new();
            pattern_vars(alternatives[0], &mut vars);
            let success = gensym("or-success");
            let success_call = Value::cons(success, l(&vars));
            let mut code = fk;
            for &alt in alternatives.iter().rev() {
                code = gen_match(alt, v, success_call, code)?;
            }
            let success_fn = l(&[k("lambda"), l(&vars), sk]);
            return Ok(let1(success, success_fn, code));
        }
        Some("not") => {
            let subs = args.list_to_vec().unwrap_or_default();
            let mut code = sk;
            for &sub in subs.iter().rev() {
                code = gen_match(sub, v, fk, code)?;
            }
            return Ok(code);
        }
        Some("$") => {
            let Some(rest) = args.as_pair() else { return error::syntax("bad $ pattern", strip(pat)) };
            let fields = rest.cdr().list_to_vec().unwrap_or_default();
            let mut code = sk;
            for (i, &field_pat) in fields.iter().enumerate().rev() {
                let field = gensym("field");
                let inner = gen_match(field_pat, field, code, fk)?;
                code = let1(field, call("%record-ref", &[v, Value::int(i as i64)]), inner);
            }
            return Ok(if3(call("%record-is-a?", &[v, rest.car()]), code, fk));
        }
        _ => {}
    }
    // (pat ..1): one or more; only valid as the last element, like upstream.
    if let Some(next) = args.as_pair()
        && name_of(next.car()) == Some("..1")
        && next.cdr().is_nil()
    {
        return Ok(if3(call("pair?", &[v]), gen_ellipsis(p.car(), Value::NIL, v, sk, fk)?, fk));
    }
    // (pat ... . tail)
    if let Some(next) = args.as_pair()
        && is_ellipsis(next.car())
    {
        return gen_ellipsis(p.car(), next.cdr(), v, sk, fk);
    }
    let (head, tail) = (gensym("head"), gensym("tail"));
    let tail_code = gen_match(args, tail, sk, fk)?;
    let head_code = gen_match(p.car(), head, tail_code, fk)?;
    Ok(if3(call("pair?", &[v]), l(&[k("let"), l(&[l(&[head, call("car", &[v])]), l(&[tail, call("cdr", &[v])])]), head_code]), fk))
}

fn gen_and(pats: Value, v: Value, sk: Value, fk: Value) -> R<Value> {
    let subs = pats.list_to_vec().unwrap_or_default();
    let mut code = sk;
    for &sub in subs.iter().rev() {
        code = gen_match(sub, v, code, fk)?;
    }
    Ok(code)
}

fn gen_ellipsis(elem_pat: Value, tail_pat: Value, v: Value, sk: Value, fk: Value) -> R<Value> {
    // Number of fixed elements after the ellipsis.
    let mut min_tail = 0;
    let mut t = tail_pat;
    while let Some(tp) = t.as_pair() {
        min_tail += 1;
        t = tp.cdr();
    }
    // Fast path: (var ...) or (_ ...) with nothing after it.
    if tail_pat.is_nil() && is_identifier(elem_pat) {
        let bound = gen_match(elem_pat, v, sk, fk)?;
        return Ok(if3(call("list?", &[v]), bound, fk));
    }
    let mut vars = Vec::new();
    pattern_vars(elem_pat, &mut vars);
    let accs: Vec<Value> = vars.iter().map(|_| gensym("acc")).collect();
    let (name, rest, count, elem) = (gensym("loop"), gensym("rest"), gensym("count"), gensym("elem"));
    // On completion bind each variable to the collected list and match the tail.
    let tail_code = gen_match(tail_pat, rest, sk, fk)?;
    let done =
        l(&[k("let"), l(&vars.iter().zip(&accs).map(|(var, acc)| l(&[*var, call("reverse", &[*acc])])).collect::<Vec<_>>()), tail_code]);
    let mut next = vec![name, call("cdr", &[rest]), call("-", &[count, Value::fixnum(1)])];
    next.extend(vars.iter().zip(&accs).map(|(var, acc)| call("cons", &[*var, *acc])));
    let step = let1(elem, call("car", &[rest]), gen_match(elem_pat, elem, l(&next), fk)?);
    let mut bindings = vec![l(&[rest, v]), l(&[count, call("-", &[call("%improper-length", &[v]), Value::int(min_tail)])])];
    bindings.extend(accs.iter().map(|acc| l(&[*acc, quote(Value::NIL)])));
    let looping = l(&[k("let"), name, l(&bindings), if3(call("<=", &[count, Value::fixnum(0)]), done, step)]);
    Ok(if3(call(">=", &[call("%improper-length", &[v]), Value::int(min_tail)]), looping, fk))
}

fn match_clauses(subject: Value, clauses: &[Value]) -> R<Value> {
    let v = gensym("subject");
    let mut code = call("%match-error", &[v]);
    for &clause in clauses.iter().rev() {
        let Some(cp) = clause.as_pair() else { return error::syntax("bad match clause", strip(clause)) };
        let next = gensym("next");
        let fk = l(&[next]);
        let mut body = cp.cdr();
        // (pat (=> failure) body ...) is not supported; guards are rare.
        if body.is_nil() {
            body = l(&[l(&[k("if"), Value::FALSE, Value::FALSE])]);
        }
        let sk = Value::cons(k("let"), Value::cons(Value::NIL, body));
        let matched = gen_match(cp.car(), v, sk, fk)?;
        code = let1(next, l(&[k("lambda"), Value::NIL, code]), matched);
    }
    Ok(let1(v, subject, code))
}

fn r_match(_: &Compiler, x: Value) -> R<Value> {
    let Some(items) = x.list_to_vec().filter(|i| i.len() >= 2) else { return error::syntax("bad match", strip(x)) };
    match_clauses(items[1], &items[2..])
}

fn r_match_lambda(_: &Compiler, x: Value) -> R<Value> {
    let Some(items) = x.list_to_vec() else { return error::syntax("bad match-lambda", strip(x)) };
    let arg = gensym("arg");
    Ok(l(&[k("lambda"), l(&[arg]), match_clauses(arg, &items[1..])?]))
}

fn r_match_lambda_star(_: &Compiler, x: Value) -> R<Value> {
    let Some(items) = x.list_to_vec() else { return error::syntax("bad match-lambda*", strip(x)) };
    let args = gensym("args");
    Ok(l(&[k("lambda"), args, match_clauses(args, &items[1..])?]))
}

fn r_match_let(_: &Compiler, x: Value) -> R<Value> {
    // (match-let ((pat expr) ...) body ...)
    let Some(items) = x.list_to_vec().filter(|i| i.len() >= 3) else { return error::syntax("bad match-let", strip(x)) };
    let mut body = Value::cons(k("let"), Value::cons(Value::NIL, l(&items[2..])));
    for binding in items[1].list_to_vec().unwrap_or_default().into_iter().rev() {
        let Some(bp) = binding.list_to_vec().filter(|b| b.len() == 2) else {
            return error::syntax("bad match-let binding", strip(binding));
        };
        body = match_clauses(bp[1], &[l(&[bp[0], body])])?;
    }
    Ok(body)
}

pub(crate) fn init() {
    use crate::prim;

    defrewrite("match", r_match);
    defrewrite("match-lambda", r_match_lambda);
    defrewrite("match-lambda*", r_match_lambda_star);
    defrewrite("match-let", r_match_let);
    defrewrite("match-let*", r_match_let);

    prim!("%match-error", 1, 0, false, |a| {
        // ice-9/match.scm: (throw 'match-error "match" "no matching pattern" datum)
        error::throw(crate::sym!("match-error"), Value::list(&[Value::str("match"), Value::str("no matching pattern"), a[0]]))
    });
    // Number of pairs in a possibly improper list; -1 if not a pair chain.
    prim!("%improper-length", 1, 0, false, |a| {
        let mut n = 0i64;
        let mut cur = a[0];
        while let Some(p) = cur.as_pair() {
            n += 1;
            cur = p.cdr();
            if n > 100_000_000 {
                return Ok(Value::fixnum(-1));
            }
        }
        Ok(Value::int(n))
    });
}
