//! Semantic actions for rules 1-205 of the grammar (see `actions.rs`).
//!
//! Each arm is the C++ action of upstream's `parser.yy` for that rule
//! (`grammar/actions.txt`), kept in the same order of side effects.
//!
//! Two conventions that differ from the C++ text:
//!
//! * `$$` starts out as `$1` in bison, so an action that never assigns
//!   `$$` returns `f.v(1)` (or `Value::UNSPECIFIED` for an empty rule).
//! * A mid-rule action that assigns to `$1` of its enclosing rule cannot
//!   write to the value stack here.  It returns the new value as its own
//!   `$$` instead, and the enclosing rule reads that slot where the C++
//!   reads `$1` (rules 158/159 and 172/173).  The stale `$1` left on the
//!   stack is otherwise only visible to rule 174 (error recovery after
//!   rule 172), which is handled there; after rule 158 the parser cannot
//!   recover without discarding the slot.

use lilypot_scheme::module::{core_ref, current_module};
use lilypot_scheme::{R, Value, apply, number, sym};

use super::LilyParser;
use super::driver::Frame;
use super::support::{
    get_header, get_layout, get_midi, get_paper, init_papers, is_markup, is_markup_list, loc_on_copy, make_music_from_simple,
    make_music_with_input, my_backup, pop_paper, post_event_cons, push_paper, reverse_music_list, set_paper,
};
use super::tables::tok;
use crate::book::{Book, as_book};
use crate::context_def::{ContextDef, ContextMod, as_context_def, as_context_mod, assign_context_def};
use crate::duration::Duration;
use crate::ly_module::{is_module, make_module, module_copy};
use crate::nested_property::nested_property;
use crate::output_def::{OutputDef, as_output_def};
use crate::prob::as_music;
use crate::scm::type_error;
use crate::score::{Score, as_score};
use crate::{lily, make_syntax, syntax};

/// Runs the action of `rule` if it is in this file's range.
pub fn reduce(parser: &LilyParser, retval: &mut Option<Value>, rule: usize, f: &mut Frame) -> Option<R<Value>> {
    action(parser, retval, rule, f).transpose()
}

// ---- helpers ------------------------------------------------------------------

/// `scm_reverse_x (list, tail)`.
fn reverse_onto(list: Value, tail: Value) -> Value {
    let mut items = list.list_to_vec().unwrap_or_default();
    items.reverse();
    Value::list_with_tail(&items, tail)
}

/// `scm_reverse_x (list, SCM_EOL)`.
fn reverse(list: Value) -> Value {
    reverse_onto(list, Value::NIL)
}

/// `scm_acons`.
fn acons(key: Value, value: Value, alist: Value) -> Value {
    Value::cons(Value::cons(key, value), alist)
}

/// `scm_string_to_symbol`.
fn string_to_symbol(s: Value) -> R {
    apply(core_ref("string->symbol"), &[s])
}

/// `parser->lexer_->lookup_identifier (name)`, unbound as `SCM_UNDEFINED`.
fn lookup(parser: &LilyParser, name: &str) -> Value {
    parser.lex().lookup_identifier(name).unwrap_or(Value::UNDEFINED)
}

// `unsmob<T> (x)->...` where upstream dereferences without a check: the
// grammar guarantees the type, so a mismatch is an error here instead of a
// null pointer dereference.

fn book(v: Value) -> R<&'static Book> {
    match as_book(v) {
        Some(b) => Ok(b),
        None => type_error("parser", 0, v, "Book"),
    }
}

fn score(v: Value) -> R<&'static Score> {
    match as_score(v) {
        Some(s) => Ok(s),
        None => type_error("parser", 0, v, "Score"),
    }
}

fn output_def(v: Value) -> R<&'static OutputDef> {
    match as_output_def(v) {
        Some(od) => Ok(od),
        None => type_error("parser", 0, v, "Output_def"),
    }
}

fn context_mod(v: Value) -> R<&'static ContextMod> {
    match as_context_mod(v) {
        Some(cm) => Ok(cm),
        None => type_error("parser", 0, v, "Context_mod"),
    }
}

fn duration(v: Value) -> R<Duration> {
    match v.downcast::<Duration>() {
        Some(d) => Ok(*d),
        None => type_error("parser", 0, v, "Duration"),
    }
}

/// The Context_def in `*res`; if there is none, `*res` becomes a new one
/// (`$$ = Context_def::make_scm (); td = unsmob<Context_def> ($$);`).
fn ensure_context_def(res: &mut Value) -> &'static ContextDef {
    match as_context_def(*res) {
        Some(td) => td,
        None => {
            let td = ContextDef::new();
            *res = td.value();
            td
        }
    }
}

/// Whether the `output-def-kind` of `od` is `paper`.
fn is_paper(od: &OutputDef) -> bool {
    od.lookup_variable(sym!("output-def-kind")) == Some(sym!("paper"))
}

/// The identifier holding the default output definition of the kind of
/// `od`; `SCM_EOL` for an unknown kind.
fn default_output_def_id(od: &OutputDef) -> Value {
    let mut id = Value::NIL;
    let kind = od.c_variable("output-def-kind");
    if kind == Some(sym!("paper")) {
        id = sym!("$defaultpaper");
    } else if kind == Some(sym!("midi")) {
        id = sym!("$defaultmidi");
    } else if kind == Some(sym!("layout")) {
        id = sym!("$defaultlayout");
    }
    id
}

/// The start of the `embedded_scm_active` actions: a markup as a list of
/// one, a markup list as itself, anything else unbound.
fn text_out(v: Value) -> R {
    let mut out = Value::UNDEFINED;
    if is_markup(v)? {
        out = Value::list(&[v]);
    } else if is_markup_list(v)? {
        out = v;
    }
    Ok(out)
}

/// Rules 104 and 106: `OVERRIDE grob_prop_path '=' [partial_function]`.
fn partial_override(spec: Value, tail: Value) -> R {
    if spec.is_undefined() {
        return Ok(Value::list(&[Value::FALSE]));
    }
    Ok(Value::cons(Value::list(&[syntax!("property-override"), spec.cdr()?, spec.car()?]), tail))
}

/// Rules 105 and 107: `SET context_prop_spec '=' [partial_function]`.
fn partial_set(spec: Value, tail: Value) -> R {
    if spec.is_undefined() {
        return Ok(Value::list(&[Value::FALSE]));
    }
    Ok(Value::cons(Value::list(&[syntax!("property-set"), spec.cdr()?.car()?, spec.car()?]), tail))
}

// ---- the larger actions -------------------------------------------------------

/// Rule 18, `toplevel_expression: embedded_scm_active`.
fn toplevel_scm(parser: &LilyParser, f: &Frame) -> R {
    let arg = f.v(1);
    let out = text_out(arg)?;
    // An empty markup list is not a pair and ends up as a bad expression.
    if out.is_pair() {
        let proc = lookup(parser, "toplevel-text-handler");
        apply(proc, &[out])?;
    } else if as_score(arg).is_some() {
        let proc = lookup(parser, "toplevel-score-handler");
        apply(proc, &[arg])?;
    } else if let Some(od) = as_output_def(arg) {
        let id = default_output_def_id(od);
        parser.lex().set_identifier(id, arg)?;
    } else if is_module(arg) {
        let module = get_header(parser);
        module_copy(module, arg);
        parser.lex().set_identifier(sym!("$defaultheader"), module)?;
    } else if arg != Value::UNSPECIFIED {
        parser.parser_error_at(f.l(1), "bad expression type");
    }
    Ok(arg)
}

/// Rule 23, `lookup: MODULE_IDENTIFIER '.' symbol_list_rev`.
fn lookup_in_module(parser: &LilyParser, f: &Frame) -> R {
    let mut val = f.v(1);
    let mut path = reverse(f.v(3));
    // Look up modules until we find a non-module or reach the end of the
    // path.
    loop {
        let var = apply(core_ref("module-variable"), &[val, path.car()?])?;
        if var.is_false() {
            parser.parser_error_at(f.loc, "not found");
            val = Value::UNDEFINED;
            break;
        }
        val = apply(core_ref("variable-ref"), &[var])?;
        path = path.cdr()?;
        if path.is_nil() {
            // Return the found value, whatever it is.
            break;
        } else if apply(core_ref("module?"), &[val])?.is_false() {
            // We have reached the end of the modules but not the end of
            // the path.  Drop into the alist implementation.
            val = nested_property(val, path, Value::NIL);
            break;
        }
    }
    Ok(loc_on_copy(parser, f.loc, val))
}

/// Rule 57, `embedded_lilypond: music_embedded music_embedded music_list`.
fn embedded_music_list(parser: &LilyParser, f: &Frame) -> R {
    let mut tail = Value::NIL;
    if as_music(f.v(1)).is_some() {
        tail = Value::cons(f.v(1), tail);
    }
    if as_music(f.v(2)).is_some() {
        tail = Value::cons(f.v(2), tail);
    }
    // scm_append_x (ly_list ($3, tail))
    let list = Value::list_with_tail(&f.v(3).list_to_vec().unwrap_or_default(), tail);
    let mut res = reverse_music_list(parser, f.loc, list, true, true)?;
    if res.is_pair() {
        // unpackaged list
        if res.cdr()?.is_nil() {
            res = res.car()?; // single expression
        } else {
            res = make_syntax!(parser, "sequential-music", f.loc, res)?;
        }
    } else if res.is_nil() {
        res = make_syntax!(parser, "unspecified-music", f.loc)?;
    }
    // else already packaged post-event
    Ok(res)
}

/// Rule 122, `context_def_spec_body: context_def_spec_body context_mod_arg`.
fn context_def_mod_arg(parser: &LilyParser, f: &Frame) -> R {
    let mut res = f.v(1);
    let mut arg = f.v(2);
    let td = as_context_def(f.v(1));
    if arg == Value::UNSPECIFIED {
    } else if td.is_none() && as_context_def(arg).is_some() {
        res = arg;
    } else {
        let td = match td {
            Some(td) => td,
            None => ensure_context_def(&mut res),
        };
        if as_music(arg).is_some() {
            let proc = lookup(parser, "context-mod-music-handler");
            arg = apply(proc, &[arg])?;
        }
        if let Some(cm) = as_context_mod(arg) {
            for m in cm.get_mods().iter() {
                td.add_context_mod(m);
            }
        } else {
            parser.parser_error_at(f.l(2), "not a context mod");
        }
    }
    Ok(res)
}

/// Rule 133, `book_body: book_body embedded_scm_active`.
fn book_scm(parser: &LilyParser, f: &Frame) -> R {
    let (bk, arg) = (f.v(1), f.v(2));
    let out = text_out(arg)?;
    if out.is_pair() {
        let proc = lookup(parser, "book-text-handler");
        apply(proc, &[bk, out])?;
    } else if as_score(arg).is_some() {
        let proc = lookup(parser, "book-score-handler");
        apply(proc, &[bk, arg])?;
    } else if let Some(od) = as_output_def(arg) {
        if is_paper(od) {
            book(bk)?.paper.set(Some(od));
            set_paper(parser, od);
        } else {
            parser.parser_error_at(f.l(2), "need \\paper for paper block");
        }
    } else if is_module(arg) {
        module_copy(book(bk)?.header.get(), arg);
    } else if arg != Value::UNSPECIFIED {
        parser.parser_error_at(f.l(2), "bad expression type");
    }
    Ok(bk)
}

/// Rule 146, `bookpart_body: bookpart_body embedded_scm_active`.
fn bookpart_scm(parser: &LilyParser, f: &Frame) -> R {
    let (bk, arg) = (f.v(1), f.v(2));
    let out = text_out(arg)?;
    if out.is_pair() {
        let proc = lookup(parser, "bookpart-text-handler");
        apply(proc, &[bk, out])?;
    } else if as_score(arg).is_some() {
        let proc = lookup(parser, "bookpart-score-handler");
        apply(proc, &[bk, arg])?;
    } else if let Some(od) = as_output_def(arg) {
        if is_paper(od) {
            book(bk)?.paper.set(Some(od));
        } else {
            parser.parser_error_at(f.l(2), "need \\paper for paper block");
        }
    } else if is_module(arg) {
        let book = book(bk)?;
        if !is_module(book.header.get()) {
            book.header.set(make_module());
        }
        module_copy(book.header.get(), arg);
    } else if arg != Value::UNSPECIFIED {
        parser.parser_error_at(f.l(2), "bad expression type");
    }
    Ok(bk)
}

/// Rule 151, `score_body: score_items`.
fn score_body(parser: &LilyParser, f: &Frame) -> R {
    let mut items = f.v(1);
    let mut res = f.v(1);
    if as_score(items).is_none() {
        parser.parser_error_at(f.l(1), "Missing music in \\score");
        let score = Score::new();
        res = score.value();
        if items.is_pair() && is_module(items.car()?) {
            score.set_header(items.car()?);
            items = items.cdr()?;
        }
        for p in reverse(items).iter() {
            score.add_output_def(output_def(p)?);
        }
    }
    Ok(res)
}

/// Rule 157, `score_items: score_items score_item`.
fn score_items_item(parser: &LilyParser, f: &Frame) -> R {
    let mut items = f.v(1); // $1
    let mut item = f.v(2); // $2
    let mut res = f.v(1); // $$
    let mut od = as_output_def(item);
    if let Some(def) = od {
        if is_paper(def) {
            parser.parser_error_at(f.l(2), "\\paper cannot be used in \\score, use \\layout instead");
            od = None;
            item = Value::UNSPECIFIED;
        }
    } else if as_score(res).is_none() {
        if as_music(item).is_some() {
            item = apply(lily!("scorify-music"), &[item])?;
        }
        if as_score(item).is_some() {
            res = item;
            item = Value::UNSPECIFIED;
        }
    }
    let score = as_score(res);
    if let Some(score) = score
        && items.is_pair()
    {
        if is_module(items.car()?) {
            score.set_header(items.car()?);
            items = items.cdr()?;
        }
        for p in reverse(items).iter() {
            score.add_output_def(output_def(p)?);
        }
    }
    if let Some(def) = od {
        if let Some(score) = score {
            score.add_output_def(def);
        } else if res.is_pair() && is_module(res.car()?) {
            // Keep the header module at the front of the list.
            let p = res.as_pair().expect("pair");
            p.set_cdr(Value::cons(item, p.cdr()));
        } else {
            res = Value::cons(item, res);
        }
    } else if is_module(item) {
        let module;
        if let Some(score) = score {
            let mut header = score.header();
            if !is_module(header) {
                header = make_module();
                score.set_header(header);
            }
            module = header;
        } else if res.is_pair() && is_module(res.car()?) {
            module = res.car()?;
        } else {
            module = make_module();
            res = Value::cons(module, res);
        }
        module_copy(module, item);
    } else if item != Value::UNSPECIFIED {
        parser.parser_error_at(f.l(2), "Spurious expression in \\score");
    }
    Ok(res)
}

/// Rule 170, `output_def_body: output_def_body embedded_scm_active`.
fn output_def_scm(parser: &LilyParser, f: &Frame) -> R {
    let mut body = f.v(1);
    let mut arg = f.v(2);
    // We don't switch into note mode for Scheme functions here.  Does not
    // seem warranted/required in output definitions.
    if body.is_pair() {
        if let Some(o) = as_output_def(arg) {
            o.input_origin.set(f.loc);
            body = o.value();
            parser.lex().remove_scope();
            parser.lex().add_scope(o.scope());
            arg = Value::UNSPECIFIED;
        } else {
            body = body.car()?;
        }
    }
    if let Some(cd) = as_context_def(arg) {
        assign_context_def(output_def(body)?, cd);
    }
    // Seems unlikely, but let's be complete:
    else if as_music(arg).is_some() {
        let proc = lookup(parser, "output-def-music-handler");
        apply(proc, &[body, arg])?;
    } else if arg != Value::UNSPECIFIED {
        parser.parser_error_at(f.l(2), "bad expression type");
    }
    Ok(body)
}

// ---- the rules ----------------------------------------------------------------

/// The action of `rule`: `$$`, or `None` if the rule has no action of its
/// own (bison's default `$$ = $1`) or is outside this file's range.
fn action(parser: &LilyParser, retval: &mut Option<Value>, rule: usize, f: &mut Frame) -> R<Option<Value>> {
    let value = match rule {
        // $@1: mid-rule action of start_symbol after EMBEDDED_LILY
        2 => {
            parser.lex().push_note_state();
            Value::UNSPECIFIED
        }
        // start_symbol: EMBEDDED_LILY $@1 embedded_lilypond
        3 => {
            parser.lex().pop_state();
            *retval = Some(f.v(3));
            f.v(1)
        }
        // lilypond: %empty
        4 => Value::UNSPECIFIED,
        // lilypond: lilypond toplevel_expression
        5 => f.v(1),
        // lilypond: lilypond assignment
        6 => f.v(1),
        // lilypond: lilypond error
        7 => {
            parser.error_level.set(1);
            f.v(1)
        }
        // lilypond: lilypond INVALID
        8 => {
            parser.error_level.set(1);
            f.v(1)
        }
        // toplevel_expression: header_block
        9 => {
            parser.lex().set_identifier(sym!("$defaultheader"), f.v(1))?;
            f.v(1)
        }
        // toplevel_expression: book_block
        10 => {
            let proc = lookup(parser, "toplevel-book-handler");
            apply(proc, &[f.v(1)])?;
            f.v(1)
        }
        // toplevel_expression: bookpart_block
        11 => {
            let proc = lookup(parser, "toplevel-bookpart-handler");
            apply(proc, &[f.v(1)])?;
            f.v(1)
        }
        // toplevel_expression: BOOK_IDENTIFIER
        12 => {
            let sym = if book(f.v(1))?.paper.get().is_some() { sym!("toplevel-book-handler") } else { sym!("toplevel-bookpart-handler") };

            let proc = parser.lex().lookup_identifier_symbol(sym).unwrap_or(Value::UNDEFINED);
            apply(proc, &[f.v(1)])?;
            f.v(1)
        }
        // toplevel_expression: score_block
        13 => {
            let proc = lookup(parser, "toplevel-score-handler");
            apply(proc, &[f.v(1)])?;
            f.v(1)
        }
        // toplevel_expression: composite_music
        14 => {
            let proc = lookup(parser, "toplevel-music-handler");
            apply(proc, &[f.v(1)])?;
            f.v(1)
        }
        // toplevel_expression: full_markup
        15 => {
            let proc = lookup(parser, "toplevel-text-handler");
            apply(proc, &[Value::list(&[f.v(1)])])?;
            f.v(1)
        }
        // toplevel_expression: full_markup_list
        16 => {
            let proc = lookup(parser, "toplevel-text-handler");
            apply(proc, &[f.v(1)])?;
            f.v(1)
        }
        // toplevel_expression: SCM_TOKEN
        17 => {
            // Evaluate and ignore #xxx, as opposed to \xxx
            parser.lex().eval_scm_token(f.v(1), f.l(1))?;
            f.v(1)
        }
        // toplevel_expression: embedded_scm_active
        18 => toplevel_scm(parser, f)?,
        // toplevel_expression: output_def
        19 => {
            let od = output_def(f.v(1))?;
            let id = default_output_def_id(od);

            parser.lex().set_identifier(id, f.v(1))?;
            f.v(1)
        }
        // lookup: LOOKUP_IDENTIFIER '.' symbol_list_rev
        21 => loc_on_copy(parser, f.loc, nested_property(f.v(1), reverse(f.v(3)), Value::NIL)),
        // lookup: MODULE_IDENTIFIER '.' symbol_list_rev
        23 => lookup_in_module(parser, f)?,
        // embedded_scm_bare: SCM_TOKEN
        24 => parser.lex().eval_scm_token(f.v(1), f.l(1))?,
        // embedded_scm_bare_arg: SCM_TOKEN
        30 => parser.lex().eval_scm_token(f.v(1), f.l(1))?,
        // scm_function_call: SCM_FUNCTION function_arglist
        48 => make_syntax!(parser, "music-function", f.loc, f.v(1), f.v(2))?,
        // embedded_lilypond_number: '-' embedded_lilypond_number
        49 => number::negate(f.v(2))?,
        // embedded_lilypond_number: UNSIGNED NUMBER_IDENTIFIER
        51 => number::mul(f.v(1), f.v(2))?,
        // embedded_lilypond: %empty
        52 => {
            // FIXME: @$ does not contain a useful source location for
            // empty rules, and the only token in the whole production,
            // EMBEDDED_LILY, is synthetic and also contains no source
            // location.
            make_syntax!(parser, "unspecified-music", f.loc)?
        }
        // embedded_lilypond: post_event
        55 => {
            if as_music(f.v(1)).is_none() {
                make_music_with_input(parser, "PostEvents", f.loc)?.value()
            } else {
                f.v(1)
            }
        }
        // embedded_lilypond: duration post_events
        56 => {
            if f.v(2).is_pair() {
                let n = make_music_with_input(parser, "NoteEvent", f.loc)?;

                parser.default_duration.set(duration(f.v(1))?);
                n.set("duration", f.v(1));
                n.set("articulations", reverse(f.v(2)));
                n.value()
            } else {
                // $$ stays the duration.
                f.v(1)
            }
        }
        // embedded_lilypond: music_embedded music_embedded music_list
        57 => embedded_music_list(parser, f)?,
        // embedded_lilypond: error
        58 => {
            parser.error_level.set(1);
            Value::UNSPECIFIED
        }
        // embedded_lilypond: INVALID embedded_lilypond
        59 => {
            parser.error_level.set(1);
            f.v(2)
        }
        // lilypond_header_body: %empty
        60 => Value::UNSPECIFIED,
        // lilypond_header_body: lilypond_header_body assignment
        61 => f.v(1),
        // lilypond_header_body: lilypond_header_body SCM_TOKEN
        62 => {
            // Evaluate and ignore #xxx, as opposed to \xxx
            parser.lex().eval_scm_token(f.v(2), f.l(2))?;
            f.v(1)
        }
        // lilypond_header_body: lilypond_header_body embedded_scm_active
        63 => {
            if is_module(f.v(2)) {
                module_copy(current_module(), f.v(2));
            } else if f.v(2) != Value::UNSPECIFIED {
                parser.parser_error_at(f.l(2), "bad expression type");
            }
            f.v(1)
        }
        // lilypond_header: HEADER '{' lilypond_header_body '}'
        64 => parser.lex().remove_scope(),
        // $@2: mid-rule action of header_block after 0 symbols
        65 => {
            parser.lex().add_scope(get_header(parser));
            Value::UNSPECIFIED
        }
        // header_block: $@2 lilypond_header
        66 => f.v(2),
        // $@3: mid-rule action of header_modification after 0 symbols
        67 => {
            parser.lex().add_scope(make_module());
            Value::UNSPECIFIED
        }
        // header_modification: $@3 lilypond_header
        68 => f.v(2),
        // assignment_id: STRING
        69 => string_to_symbol(f.v(1))?,
        // assignment_id: SYMBOL
        70 => string_to_symbol(f.v(1))?,
        // assignment: assignment_id '=' identifier_init
        71 => {
            parser.lex().set_identifier(f.v(1), f.v(3))?;
            Value::UNSPECIFIED
        }
        // assignment: assignment_id '.' property_path '=' identifier_init
        72 => {
            let path = Value::cons(f.v(1), f.v(3));
            parser.lex().set_identifier(path, f.v(5))?;
            Value::UNSPECIFIED
        }
        // assignment: markup_mode_word '=' identifier_init
        73 => {
            if apply(lily!("markup-function?"), &[f.v(3)])?.is_false() {
                parser.parser_error_at(f.l(3), "Not a markup function");
            } else {
                apply(lily!("define-markup-command-internal"), &[string_to_symbol(f.v(1))?, f.v(3), Value::FALSE])?;
            }
            Value::UNSPECIFIED
        }
        // identifier_init: symbol_list_part_bare '.' property_path
        76 => reverse_onto(f.v(1), f.v(3)),
        // identifier_init: symbol_list_part_bare ',' property_path
        77 => reverse_onto(f.v(1), f.v(3)),
        // identifier_init: post_event_nofinger post_events
        78 => {
            let res = post_event_cons(f.v(1), reverse(f.v(2)));
            if res.is_pair() && res.cdr()?.is_nil() {
                res.car()?
            } else {
                let m = make_music_with_input(parser, "PostEvents", f.loc)?;
                m.set("elements", res);
                m.value()
            }
        }
        // identifier_init_nonumber: partial_function ETC
        93 => make_syntax!(parser, "partial-music-function", f.loc, reverse(f.v(1)))?,
        // partial_function_scriptable: MUSIC_FUNCTION function_arglist_partial
        94 => acons(f.v(1), f.v(2), Value::NIL),
        // partial_function_scriptable: EVENT_FUNCTION function_arglist_partial
        95 => acons(f.v(1), f.v(2), Value::NIL),
        // partial_function_scriptable: SCM_FUNCTION function_arglist_partial
        96 => acons(f.v(1), f.v(2), Value::NIL),
        // partial_function_scriptable: MUSIC_FUNCTION EXPECT_SCM function_arglist_optional partial_function
        97 => acons(f.v(1), f.v(3), f.v(4)),
        // partial_function_scriptable: EVENT_FUNCTION EXPECT_SCM function_arglist_optional partial_function
        98 => acons(f.v(1), f.v(3), f.v(4)),
        // partial_function_scriptable: SCM_FUNCTION EXPECT_SCM function_arglist_optional partial_function
        99 => acons(f.v(1), f.v(3), f.v(4)),
        // partial_function_scriptable: MUSIC_FUNCTION EXPECT_OPTIONAL EXPECT_SCM function_arglist_nonbackup partial_function
        100 => acons(f.v(1), f.v(4), f.v(5)),
        // partial_function_scriptable: EVENT_FUNCTION EXPECT_OPTIONAL EXPECT_SCM function_arglist_nonbackup partial_function
        101 => acons(f.v(1), f.v(4), f.v(5)),
        // partial_function_scriptable: SCM_FUNCTION EXPECT_OPTIONAL EXPECT_SCM function_arglist_nonbackup partial_function
        102 => acons(f.v(1), f.v(4), f.v(5)),
        // partial_function: OVERRIDE grob_prop_path '='
        104 => partial_override(f.v(2), Value::NIL)?,
        // partial_function: SET context_prop_spec '='
        105 => partial_set(f.v(2), Value::NIL)?,
        // partial_function: OVERRIDE grob_prop_path '=' partial_function
        106 => partial_override(f.v(2), f.v(4))?,
        // partial_function: SET context_prop_spec '=' partial_function
        107 => partial_set(f.v(2), f.v(4))?,
        // partial_function: REPEAT simple_string unsigned_integer
        108 => Value::cons(Value::list(&[syntax!("repeat"), f.v(3), f.v(2)]), Value::NIL),
        // partial_function: REPEAT simple_string unsigned_integer partial_function
        109 => Value::cons(Value::list(&[syntax!("repeat"), f.v(3), f.v(2)]), f.v(4)),
        // partial_function: REPEAT simple_string
        110 => Value::cons(Value::list(&[syntax!("repeat"), f.v(2)]), Value::NIL),
        // partial_function: REPEAT simple_string partial_function
        111 => Value::cons(Value::list(&[syntax!("repeat"), f.v(2)]), f.v(3)),
        // partial_function: script_dir markup_mode markup_partial_function
        112 => {
            let mut dir = f.v(1);
            if dir.is_undefined() {
                dir = Value::int(0);
            }
            let markup = make_syntax!(parser, "partial-markup", f.l(3), f.v(3))?;
            parser.lex().pop_state();
            // This relies on partial_function always being followed by ETC
            Value::list(&[Value::list(&[make_syntax!(parser, "partial-text-script", f.loc, markup)?, markup, dir])])
        }
        // partial_function: script_dir partial_function_scriptable
        113 => {
            let mut dir = f.v(1);
            if dir.is_undefined() {
                dir = Value::int(0);
            }
            acons(syntax!("create-script-function"), Value::list(&[dir]), f.v(2))
        }
        // partial_function: script_dir
        114 => {
            let mut dir = f.v(1);
            if dir.is_undefined() {
                dir = Value::int(0);
            }
            acons(syntax!("create-script-function"), Value::list(&[dir]), Value::NIL)
        }
        // context_def_spec_block: CONTEXT '{' context_def_spec_body '}'
        115 => {
            let mut res = f.v(3);
            let td = ensure_context_def(&mut res);
            td.set_origin(f.loc);
            res
        }
        // $@4: mid-rule action of context_mod_arg after 0 symbols
        117 => {
            parser.lex().push_note_state();
            Value::UNSPECIFIED
        }
        // context_mod_arg: $@4 composite_music
        118 => {
            parser.lex().pop_state();
            f.v(2)
        }
        // context_def_spec_body: %empty
        119 => Value::UNSPECIFIED,
        // context_def_spec_body: context_def_spec_body context_mod
        120 => {
            let mut res = f.v(1);
            if !f.v(2).is_undefined() {
                let td = ensure_context_def(&mut res);
                td.add_context_mod(f.v(2));
            }
            res
        }
        // context_def_spec_body: context_def_spec_body context_modification
        121 => {
            let mut res = f.v(1);
            let td = ensure_context_def(&mut res);
            let new_mods = context_mod(f.v(2))?.get_mods();
            for m in new_mods.iter() {
                td.add_context_mod(m);
            }
            res
        }
        // context_def_spec_body: context_def_spec_body context_mod_arg
        122 => context_def_mod_arg(parser, f)?,
        // book_block: BOOK '{' book_body '}'
        123 => {
            let res = f.v(3);
            book(res)?.set_origin(f.loc);
            pop_paper(parser)?;
            parser.lex().set_identifier(sym!("$current-book"), Value::FALSE)?;
            res
        }
        // book_body: %empty
        124 => {
            let book = Book::new();
            init_papers(parser)?;
            let paper = output_def(lookup(parser, "$defaultpaper"))?.clone_def();
            book.paper.set(Some(paper));
            push_paper(parser, paper)?;
            book.header.set(get_header(parser));
            let res = book.value();
            parser.lex().set_identifier(sym!("$current-book"), res)?;
            res
        }
        // book_body: BOOK_IDENTIFIER
        125 => {
            parser.lex().set_identifier(sym!("$current-book"), f.v(1))?;
            f.v(1)
        }
        // book_body: book_body paper_block
        126 => {
            book(f.v(1))?.paper.set(as_output_def(f.v(2)));
            set_paper(parser, output_def(f.v(2))?);
            f.v(1)
        }
        // book_body: book_body bookpart_block
        127 => {
            let proc = lookup(parser, "book-bookpart-handler");
            apply(proc, &[f.v(1), f.v(2)])?;
            f.v(1)
        }
        // book_body: book_body score_block
        128 => {
            let proc = lookup(parser, "book-score-handler");
            apply(proc, &[f.v(1), f.v(2)])?;
            f.v(1)
        }
        // book_body: book_body composite_music
        129 => {
            let proc = lookup(parser, "book-music-handler");
            apply(proc, &[f.v(1), f.v(2)])?;
            f.v(1)
        }
        // book_body: book_body full_markup
        130 => {
            let proc = lookup(parser, "book-text-handler");
            apply(proc, &[f.v(1), Value::list(&[f.v(2)])])?;
            f.v(1)
        }
        // book_body: book_body full_markup_list
        131 => {
            let proc = lookup(parser, "book-text-handler");
            apply(proc, &[f.v(1), f.v(2)])?;
            f.v(1)
        }
        // book_body: book_body SCM_TOKEN
        132 => {
            // Evaluate and ignore #xxx, as opposed to \xxx
            parser.lex().eval_scm_token(f.v(2), f.l(2))?;
            f.v(1)
        }
        // book_body: book_body embedded_scm_active
        133 => book_scm(parser, f)?,
        // $@5: mid-rule action of book_body after 1 symbol (book_body)
        134 => {
            parser.lex().add_scope(book(f.v(0))?.header.get());
            Value::UNSPECIFIED
        }
        // book_body: book_body error
        136 => {
            let book = book(f.v(1))?;
            book.paper.set(None);
            book.scores.set(Value::NIL);
            book.bookparts.set(Value::NIL);
            f.v(1)
        }
        // bookpart_block: BOOKPART '{' bookpart_body '}'
        137 => {
            let res = f.v(3);
            book(res)?.set_origin(f.loc);
            parser.lex().set_identifier(sym!("$current-bookpart"), Value::FALSE)?;
            res
        }
        // bookpart_body: %empty
        138 => {
            let book = Book::new();
            let res = book.value();
            parser.lex().set_identifier(sym!("$current-bookpart"), res)?;
            res
        }
        // bookpart_body: BOOK_IDENTIFIER
        139 => {
            parser.lex().set_identifier(sym!("$current-bookpart"), f.v(1))?;
            f.v(1)
        }
        // bookpart_body: bookpart_body paper_block
        140 => {
            book(f.v(1))?.paper.set(as_output_def(f.v(2)));
            f.v(1)
        }
        // bookpart_body: bookpart_body score_block
        141 => {
            let proc = lookup(parser, "bookpart-score-handler");
            apply(proc, &[f.v(1), f.v(2)])?;
            f.v(1)
        }
        // bookpart_body: bookpart_body composite_music
        142 => {
            let proc = lookup(parser, "bookpart-music-handler");
            apply(proc, &[f.v(1), f.v(2)])?;
            f.v(1)
        }
        // bookpart_body: bookpart_body full_markup
        143 => {
            let proc = lookup(parser, "bookpart-text-handler");
            apply(proc, &[f.v(1), Value::list(&[f.v(2)])])?;
            f.v(1)
        }
        // bookpart_body: bookpart_body full_markup_list
        144 => {
            let proc = lookup(parser, "bookpart-text-handler");
            apply(proc, &[f.v(1), f.v(2)])?;
            f.v(1)
        }
        // bookpart_body: bookpart_body SCM_TOKEN
        145 => {
            // Evaluate and ignore #xxx, as opposed to \xxx
            parser.lex().eval_scm_token(f.v(2), f.l(2))?;
            f.v(1)
        }
        // bookpart_body: bookpart_body embedded_scm_active
        146 => bookpart_scm(parser, f)?,
        // $@6: mid-rule action of bookpart_body after 1 symbol (bookpart_body)
        147 => {
            let book = book(f.v(0))?;
            if !is_module(book.header.get()) {
                book.header.set(make_module());
            }
            parser.lex().add_scope(book.header.get());
            Value::UNSPECIFIED
        }
        // bookpart_body: bookpart_body error
        149 => {
            let book = book(f.v(1))?;
            book.paper.set(None);
            book.scores.set(Value::NIL);
            f.v(1)
        }
        // score_block: SCORE '{' score_body '}'
        150 => {
            score(f.v(3))?.set_origin(f.loc);
            f.v(3)
        }
        // score_body: score_items
        151 => score_body(parser, f)?,
        // score_body: score_body error
        152 => {
            score(f.v(1))?.error_found.set(true);
            f.v(1)
        }
        // score_items: %empty
        156 => Value::NIL,
        // score_items: score_items score_item
        157 => score_items_item(parser, f)?,
        // $@7: mid-rule action of score_items after 1 symbol (score_items)
        158 => {
            let items = f.v(0);
            if let Some(score) = as_score(items) {
                if !is_module(score.header()) {
                    score.set_header(make_module());
                }
                parser.lex().add_scope(score.header());
            } else {
                let mut items = items;
                if !items.is_pair() || !is_module(items.car()?) {
                    // Assigns to $1 of the enclosing rule.
                    items = Value::cons(make_module(), items);
                    f.set_v(0, items);
                }
                parser.lex().add_scope(items.car()?);
            }
            Value::UNSPECIFIED
        }
        // score_items: score_items $@7 lilypond_header
        159 => f.v(1),
        // paper_block: output_def
        160 => {
            let od = output_def(f.v(1))?;

            if !is_paper(od) {
                parser.parser_error_at(f.l(1), "need \\paper for paper block");
                get_paper(parser).value()
            } else {
                f.v(1)
            }
        }
        // output_def: output_def_body '}'
        161 => {
            let mut res = f.v(1);
            if res.is_pair() {
                res = res.car()?;
            }

            parser.lex().remove_scope();
            parser.lex().pop_state();
            res
        }
        // output_def_head: PAPER
        162 => {
            let p = get_paper(parser);
            p.input_origin.set(f.loc);
            parser.lex().add_scope(p.scope());
            p.value()
        }
        // output_def_head: MIDI
        163 => {
            let p = get_midi(parser);
            let res = p.value();
            parser.lex().add_scope(p.scope());
            res
        }
        // output_def_head: LAYOUT
        164 => {
            let p = get_layout(parser);

            parser.lex().add_scope(p.scope());
            p.value()
        }
        // output_def_head_with_mode_switch: output_def_head
        165 => {
            parser.lex().push_initial_state();
            f.v(1)
        }
        // output_def_body: output_def_head_with_mode_switch '{'
        168 => {
            output_def(f.v(1))?.input_origin.set(f.loc);
            // This is a stupid trick to mark the beginning of the body for
            // deciding whether to allow embedded_scm_active to have an
            // output definition
            Value::list(&[f.v(1)])
        }
        // output_def_body: output_def_body assignment
        169 => {
            if f.v(1).is_pair() {
                f.v(1).car()?
            } else {
                f.v(1)
            }
        }
        // output_def_body: output_def_body embedded_scm_active
        170 => output_def_scm(parser, f)?,
        // output_def_body: output_def_body SCM_TOKEN
        171 => {
            let mut res = f.v(1);
            if res.is_pair() {
                res = res.car()?;
            }
            // Evaluate and ignore #xxx, as opposed to \xxx
            parser.lex().eval_scm_token(f.v(2), f.l(2))?;
            res
        }
        // $@8: mid-rule action of output_def_body after 1 symbol (output_def_body)
        172 => {
            // Unwraps the marker list of rule 168: assigns to $1 of the
            // enclosing rule.
            if let Some(marker) = f.v(0).as_pair() {
                f.set_v(0, marker.car());
            }
            parser.lex().push_note_state();
            Value::UNSPECIFIED
        }
        // output_def_body: output_def_body $@8 music_or_context_def
        173 => {
            let body = f.v(1);
            parser.lex().pop_state();
            if let Some(cd) = as_context_def(f.v(3)) {
                assign_context_def(output_def(body)?, cd);
            } else {
                let proc = lookup(parser, "output-def-music-handler");
                apply(proc, &[body, f.v(3)])?;
            }
            body
        }
        // output_def_body: output_def_body error
        174 => f.v(1),
        // tempo_event: TEMPO steno_duration '=' tempo_range
        175 => make_syntax!(parser, "tempo", f.loc, Value::NIL, f.v(2), f.v(4))?,
        // tempo_event: TEMPO text steno_duration '=' tempo_range
        176 => make_syntax!(parser, "tempo", f.loc, f.v(2), f.v(3), f.v(5))?,
        // tempo_event: TEMPO text
        177 => make_syntax!(parser, "tempo", f.loc, f.v(2))?,
        // music_list: %empty
        178 => Value::NIL,
        // music_list: music_list music_embedded
        179 => {
            if as_music(f.v(2)).is_some() {
                Value::cons(f.v(2), f.v(1))
            } else {
                f.v(1)
            }
        }
        // music_list: music_list error
        180 => {
            let m = make_music_with_input(parser, "Music", f.loc)?;
            // ugh. code dup
            m.set("error-found", Value::TRUE);
            Value::cons(m.value(), f.v(1))
        }
        // braced_music_list: '{' music_list '}'
        181 => reverse_music_list(parser, f.loc, f.v(2), true, false)?,
        // pitch_as_music: pitch_or_music
        185 => {
            let mut res = make_music_from_simple(parser, f.l(1), f.v(1))?;
            if as_music(res).is_none() {
                parser.parser_error_at(f.l(1), "music expected");
                res = make_syntax!(parser, "unspecified-music", f.loc)?;
            }
            res
        }
        // music_embedded: music_embedded_backup
        188 => f.v(1),
        // music_embedded: music_embedded_backup BACKUP lyric_element_music
        189 => f.v(3),
        // music_embedded: duration post_events
        190 => {
            let n = make_music_with_input(parser, "NoteEvent", f.loc)?;

            parser.default_duration.set(duration(f.v(1))?);
            n.set("duration", f.v(1));

            if f.v(2).is_pair() {
                n.set("articulations", reverse(f.v(2)));
            }
            n.value()
        }
        // music_embedded_backup: embedded_scm
        191 => {
            let arg = f.v(1);
            if arg == Value::UNSPECIFIED || as_music(arg).is_some() {
                arg
            } else if parser.lex().is_lyric_state() && is_markup(arg)? {
                let loc = f.l(1);
                my_backup(parser, f, tok::LYRIC_ELEMENT, arg, loc);
                // $$ is not assigned: it stays $1.
                arg
            } else {
                f.loc.warning("Ignoring non-music expression");
                Value::UNSPECIFIED
            }
        }
        // repeated_music: REPEAT simple_string unsigned_integer music
        194 => make_syntax!(parser, "repeat", f.loc, f.v(2), f.v(3), f.v(4))?,
        // repeated_music: REPEAT simple_string unsigned_integer music alternative_music
        195 => make_syntax!(parser, "repeat-alt", f.loc, f.v(2), f.v(3), f.v(4), f.v(5))?,
        // alternative_music: ALTERNATIVE basic_music
        196 => make_syntax!(parser, "alternative", f.loc, f.v(2))?,
        // sequential_music: SEQUENTIAL braced_music_list
        197 => make_syntax!(parser, "sequential-music", f.loc, f.v(2))?,
        // sequential_music: braced_music_list
        198 => make_syntax!(parser, "sequential-music", f.loc, f.v(1))?,
        // simultaneous_music: SIMULTANEOUS braced_music_list
        199 => make_syntax!(parser, "simultaneous-music", f.loc, f.v(2))?,
        // simultaneous_music: DOUBLE_ANGLE_OPEN music_list DOUBLE_ANGLE_CLOSE
        200 => {
            let list = reverse_music_list(parser, f.loc, f.v(2), true, false)?;
            make_syntax!(parser, "simultaneous-music", f.loc, list)?
        }
        // $@9: mid-rule action of context_modification after 1 symbol (WITH)
        204 => {
            parser.lex().push_note_state();
            Value::UNSPECIFIED
        }
        // context_modification: WITH $@9 '{' context_mod_list '}'
        205 => {
            parser.lex().pop_state();
            f.v(4)
        }
        // Rules with bison's default action, and rules of other files.
        _ => return Ok(None),
    };
    Ok(Some(value))
}
