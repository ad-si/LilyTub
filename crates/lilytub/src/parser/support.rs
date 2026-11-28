//! Helper functions for the grammar's semantic actions: the C++ code that
//! follows the rules in upstream's `parser.yy`, plus the macros used
//! throughout the actions (`MAKE_SYNTAX`, `MYBACKUP`, ...).

use lilytub_scheme::{R, Value, apply, intern, module, sym};

use super::LilyParser;
use super::driver::Frame;
use super::tables::tok;
use crate::book::as_book;
use crate::context_def::{as_context_def, as_context_mod};
use crate::duration::{Duration, intlog2};
use crate::input::Input;
use crate::lily;
use crate::ly_module;
use crate::output_def::{OutputDef, as_output_def};
use crate::pitch::Pitch;
use crate::prob::{Prob, as_music, make_music_by_name};
use crate::rational::Rational;
use crate::scm::{is_rational, to_i32, to_rational, with_lily_fluid};
use crate::score::as_score;

/// `with_location`: calls `proc` with `(*location*)` set to `loc`.
pub fn with_location(loc: Value, proc: Value, args: &[Value]) -> R {
    let location = if Input::from_value(loc).is_some() { loc } else { Value::FALSE };
    with_lily_fluid("%location", location, || apply(proc, args))
}

/// `LOWLEVEL_MAKE_SYNTAX`: calls a procedure at an input location.
pub fn lowlevel_make_syntax(parser: &LilyParser, location: Input, proc: Value, args: &[Value]) -> R {
    with_location(parser.lex().override_input(location).to_value(), proc, args)
}

/// `MAKE_SYNTAX (name, location, args...)`: calls the constructor `name`
/// from `(lily ly-syntax-constructors)`.
#[macro_export]
macro_rules! make_syntax {
    ($parser:expr, $name:expr, $location:expr $(, $arg:expr)* $(,)?) => {
        $crate::parser::support::lowlevel_make_syntax($parser, $location, $crate::syntax!($name), &[$($arg),*])
    };
}

/// `START_MAKE_SYNTAX`: a constructor call to be completed later.
pub fn start_make_syntax(proc: Value, args: &[Value]) -> Value {
    Value::cons(proc, Value::list(args))
}

/// `FINISH_MAKE_SYNTAX`: completes a call begun with [`start_make_syntax`].
pub fn finish_make_syntax(parser: &LilyParser, start: Value, location: Input, args: &[Value]) -> R {
    let proc = start.car()?;
    let mut all = start.cdr()?.list_to_vec().unwrap_or_default();
    all.extend_from_slice(args);
    lowlevel_make_syntax(parser, location, proc, &all)
}

/// `MYBACKUP`: makes the parser re-read the lookahead after `token`,
/// in the backup state of the grammar.
pub fn my_backup(parser: &LilyParser, f: &mut Frame, token: u16, value: Value, location: Input) {
    let lexer = parser.lex();
    if let Some(lookahead) = f.lookahead.token {
        lexer.push_extra_token(f.lookahead.loc, lookahead, f.lookahead.value);
    }
    lexer.push_extra_token(location, token, value);
    lexer.push_extra_token(location, tok::BACKUP, Value::UNSPECIFIED);
    f.lookahead.token = None;
}

/// `MYREPARSE`: makes the parser read `token` again, to be checked
/// against `pred`.
pub fn my_reparse(parser: &LilyParser, f: &mut Frame, location: Input, pred: Value, token: u16, value: Value) {
    let lexer = parser.lex();
    if let Some(lookahead) = f.lookahead.token {
        lexer.push_extra_token(f.lookahead.loc, lookahead, f.lookahead.value);
    }
    lexer.push_extra_token(location, token, value);
    lexer.push_extra_token(location, tok::REPARSE, pred);
    f.lookahead.token = None;
}

/// `MY_MAKE_MUSIC`: creates music of the given type at a location.
pub fn make_music_with_input(parser: &LilyParser, name: &str, spot: Input) -> R<&'static Prob> {
    let m = make_music_by_name(name)?;
    m.set_spot(parser.lex().override_input(spot));
    Ok(m)
}

/// `Text_interface::is_markup`: a string, or a list headed by a markup
/// (not markup-list) command.
pub fn is_markup(x: Value) -> R<bool> {
    if x.is_string() {
        return Ok(true);
    }
    let Some(p) = x.as_pair() else { return Ok(false) };
    Ok(apply(lily!("markup-command-signature"), &[p.car()])?.is_true() && apply(lily!("markup-list-function?"), &[p.car()])?.is_false())
}

/// `Text_interface::is_markup_list`.
pub fn is_markup_list(x: Value) -> R<bool> {
    Ok(apply(lily!("markup-list?"), &[x])?.is_true())
}

fn is_true(v: R) -> R<bool> {
    Ok(v?.is_true())
}

fn key_p(v: Value) -> R<bool> {
    is_true(apply(lily!("key?"), &[v]))
}

/// Checks one argument against a predicate for use in an argument list
/// and reports a syntax error if it is unusable.  The argument is
/// prepended to the list in any case; after an error the list is
/// terminated with `#f` to mark it uncallable while keeping its length.
///
/// `arg` of `None` counts as failing the predicate; `disp`, if given, is
/// shown in the error message instead of the argument.
pub fn check_scheme_arg(parser: &LilyParser, loc: Input, arg: Option<Value>, args: Value, pred: Value, disp: Option<Value>) -> R {
    let args = match arg {
        None => Value::cons(disp.unwrap_or(Value::UNDEFINED), args),
        Some(a) => {
            let args = Value::cons(a, args);
            if apply(pred, &[a])?.is_true() {
                return Ok(args);
            }
            args
        }
    };
    // Report the error with the list properly terminated, then mark it.
    let mut last = args.as_pair().expect("pair");
    let mut length = 1;
    while let Some(next) = last.cdr().as_pair() {
        last = next;
        length += 1;
    }
    last.set_cdr(Value::NIL);
    crate::make_syntax!(parser, "argument-error", loc, Value::int(length), pred, disp.or(arg).unwrap_or(Value::UNDEFINED))?;
    last.set_cdr(Value::FALSE);
    Ok(args)
}

/// Copies an object that carries a location and stamps the copy with `loc`.
pub fn loc_on_copy(parser: &LilyParser, loc: Input, arg: Value) -> Value {
    let spot = parser.lex().override_input(loc);
    if let Some(m) = as_music(arg) {
        let copy = m.clone_prob();
        as_music(copy).expect("music").set_spot(spot);
        return copy;
    }
    if let Some(b) = as_book(arg) {
        let copy = b.clone_book();
        copy.set_origin(spot);
        return copy.value();
    }
    if let Some(cd) = as_context_def(arg) {
        let copy = cd.clone_def();
        copy.set_origin(spot);
        return copy.value();
    }
    if let Some(od) = as_output_def(arg) {
        let copy = od.clone_def();
        copy.input_origin.set(spot);
        return copy.value();
    }
    if let Some(s) = as_score(arg) {
        let copy = s.clone_score();
        copy.set_origin(spot);
        return copy.value();
    }
    if let Some(cm) = as_context_mod(arg) {
        return cm.copy();
    }
    arg
}

/// A key, a string or a list of them as a reversed list of keys.
pub fn make_reverse_key_list(keys: Value) -> R<Option<Value>> {
    if key_p(keys)? {
        return Ok(Some(Value::list(&[keys])));
    }
    if let Some(s) = keys.as_string() {
        return Ok(Some(Value::list(&[intern(&s)])));
    }
    if !keys.is_list() {
        return Ok(None);
    }
    let mut res = Value::NIL;
    for elt in keys.iter() {
        if key_p(elt)? {
            res = Value::cons(elt, res);
        } else if let Some(s) = elt.as_string() {
            res = Value::cons(intern(&s), res);
        } else {
            return Ok(None);
        }
    }
    Ok(Some(res))
}

/// Tries to make `str` acceptable to `pred` as itself, as a symbol list
/// or as a symbol.
pub fn try_string_variants(pred: Value, str: Value) -> R<Option<Value>> {
    // A matching predicate is always ok.
    if apply(pred, &[str])?.is_true() {
        return Ok(Some(str));
    }
    // A key may be interpreted as a list of keys if it helps.
    if key_p(str)? {
        let list = Value::list(&[str]);
        return Ok(if apply(pred, &[list])?.is_true() { Some(list) } else { None });
    }
    let Some(s) = str.as_string() else { return Ok(None) };
    // Try the symbol list interpretation first, then the single symbol.
    let symbol = intern(&s);
    let list = Value::list(&[symbol]);
    if apply(pred, &[list])?.is_true() {
        return Ok(Some(list));
    }
    if apply(pred, &[symbol])?.is_true() {
        return Ok(Some(symbol));
    }
    Ok(None)
}

/// Like [`try_string_variants`] for a word that may spell a symbol list
/// with `.` and `,` separators.
pub fn try_word_variants(pred: Value, str: Value) -> R<Option<Value>> {
    if apply(pred, &[str])?.is_true() {
        return Ok(Some(str));
    }
    if !is_regular_identifier(str, true) {
        return Ok(None);
    }
    let text = str.as_string().unwrap_or_default();
    let symbols: Vec<Value> = text.split('.').flat_map(|part| part.split(',')).map(intern).collect();
    let list = Value::list(&symbols);
    if apply(pred, &[list])?.is_true() {
        return Ok(Some(list));
    }
    // A list of one symbol might be meant as a single symbol.
    if symbols.len() == 1 && apply(pred, &[symbols[0]])?.is_true() {
        return Ok(Some(symbols[0]));
    }
    Ok(None)
}

/// Whether `id` is a string of letters with single `-` or `_` (and, with
/// `multiple`, `.` or `,`) between them.
pub fn is_regular_identifier(id: Value, multiple: bool) -> bool {
    let Some(s) = id.as_string() else { return false };
    let mut middle = false;
    for &c in s.as_bytes() {
        if c.is_ascii_alphabetic() || c > 0x7f {
            middle = true;
        } else if middle && (c == b'-' || c == b'_' || (multiple && (c == b'.' || c == b','))) {
            middle = false;
        } else {
            return false;
        }
    }
    middle
}

/// Turns a pitch, duration or other simple value into music where the
/// current input mode calls for it.
pub fn make_music_from_simple(parser: &LilyParser, loc: Input, simple: Value) -> R {
    if as_music(simple).is_some() {
        return Ok(simple);
    }
    let lexer = parser.lex();
    let mut simple = simple;
    if simple.is_symbol()
        && let Some((token, out)) = lexer.scan_word(simple)
    {
        if token == tok::DRUM_PITCH {
            let n = make_music_with_input(parser, "NoteEvent", loc)?;
            n.set("duration", parser.default_duration.get().to_value());
            n.set("drum-type", out);
            return Ok(n.value());
        }
        if token == tok::NOTENAME_PITCH || token == tok::TONICNAME_PITCH {
            // Take the parsed pitch.
            simple = out;
        }
    }
    if lexer.is_note_state() {
        if simple.downcast::<Pitch>().is_some() {
            let n = make_music_with_input(parser, "NoteEvent", loc)?;
            n.set("duration", parser.default_duration.get().to_value());
            n.set("pitch", simple);
            return Ok(n.value());
        }
        let d = if crate::scm::is_integer(simple) { make_duration(simple, 0, None).unwrap_or(simple) } else { simple };
        if d.downcast::<Duration>().is_some() {
            let n = make_music_with_input(parser, "NoteEvent", loc)?;
            n.set("duration", d);
            return Ok(n.value());
        }
        return Ok(simple);
    } else if lexer.is_lyric_state() {
        if apply(lily!("markup?"), &[simple])?.is_true() {
            return crate::make_syntax!(parser, "lyric-event", loc, simple, parser.default_duration.get().to_value());
        }
    } else if lexer.is_chord_state() && simple.downcast::<Pitch>().is_some() {
        let elements = make_chord_elements(loc, simple, parser.default_duration.get().to_value(), Value::NIL)?;
        return crate::make_syntax!(parser, "event-chord", loc, elements);
    }
    Ok(simple)
}

/// `make_duration`: a duration from a note value (1, 2, 4, ...) or an
/// existing duration, with extra dots and an optional factor.  `None` if
/// the number is not a valid note value.
pub fn make_duration(d: Value, dots: i32, factor: Option<Value>) -> Option<Value> {
    let mut k;
    if let Some(dur) = d.downcast::<Duration>() {
        if dots == 0 && factor.is_none() {
            return Some(d);
        }
        k = *dur;
        if dots != 0 {
            k = Duration::new(k.duration_log(), k.dot_count() + dots).compressed(k.factor());
        }
    } else {
        let t = to_i32(d);
        if t > 0 && (t & (t - 1)) == 0 {
            k = Duration::new(intlog2(t as i64), dots);
        } else {
            return None;
        }
    }
    if let Some(f) = factor
        && is_rational(f)
    {
        k = k.compressed(to_rational(f));
    }
    Some(k.to_value())
}

/// A chord step (1-based scale degree) with an alteration, as a pitch.
pub fn make_chord_step(step: Value, alter: Rational) -> Value {
    let mut m = Pitch::new(0, to_i32(step) - 1, alter);
    // Note name and octave are normalised; the seventh is minor by default.
    if m.notename() == 6 {
        m = m.transposed(Pitch::new(0, 0, Rational::new(-1, 2)));
    }
    m.to_value()
}

pub fn make_chord_elements(loc: Input, pitch: Value, dur: Value, modification_list: Value) -> R {
    let res = apply(lily!("construct-chord-elements"), &[pitch, dur, modification_list])?;
    for elt in res.iter() {
        if let Some(m) = as_music(elt) {
            m.set_spot(loc);
        }
    }
    Ok(res)
}

fn append2(a: Value, b: Value) -> Value {
    Value::list_with_tail(&a.list_to_vec().unwrap_or_default(), b)
}

/// Attaches post-events to `m`.  Returns true if they could not be
/// attached anywhere.
pub fn add_post_events(m: &'static Prob, events: Value) -> bool {
    if !events.is_pair() {
        return false;
    }
    let mut m = Some(m);
    while let Some(music) = m {
        if music.is_mus_type("rhythmic-event") || music.is_mus_type("caesura-event") {
            music.set("articulations", append2(music.get("articulations"), events));
            return false;
        }
        if music.is_mus_type("event-chord") {
            music.set("elements", append2(music.get("elements"), events));
            return false;
        }
        if music.is_mus_type("sequential-music") {
            match music.get("elements").iter().last() {
                Some(last) => {
                    m = as_music(last);
                    continue;
                }
                None => return true,
            }
        }
        if music.is_mus_type("music-wrapper-music") || music.is_mus_type("time-scaled-music") {
            m = as_music(music.get("element"));
            continue;
        }
        break;
    }
    true
}

/// Reverses a list of music collected back to front, attaching
/// post-events to the music before them.  Returns a list, or with
/// `compress` possibly a single post-event.
///
/// With `preserve`, post-events that cannot be attached are kept on empty
/// chords instead of being dropped.
pub fn reverse_music_list(parser: &LilyParser, loc: Input, lst: Value, preserve: bool, compress: bool) -> R {
    let mut res = Value::NIL;
    let mut bad: Vec<Value> = Vec::new();
    let mut post = Value::NIL;
    for elt in lst.iter() {
        let Some(m) = as_music(elt) else { continue };
        if m.is_mus_type("post-event") {
            post = post_event_cons(elt, post);
            continue;
        }
        if add_post_events(m, post) {
            let first = post.car()?;
            bad.insert(0, first);
            if preserve {
                let origin = as_music(first).map_or_else(Input::default, Prob::origin);
                res = Value::cons(crate::make_syntax!(parser, "event-chord", origin, post)?, res);
            }
        }
        post = Value::NIL;
        res = Value::cons(elt, res);
    }
    if post.is_pair() {
        if res.is_nil() && compress {
            // A pure post-event list.
            if post.cdr()?.is_nil() {
                return post.car();
            }
            let m = make_music_with_input(parser, "PostEvents", loc)?;
            m.set("elements", post);
            return Ok(m.value());
        }
        let mut all = post.list_to_vec().unwrap_or_default();
        all.extend(bad);
        bad = all;
        if preserve {
            let first = post.car()?;
            let origin = as_music(first).map_or_else(Input::default, Prob::origin);
            res = Value::cons(crate::make_syntax!(parser, "event-chord", origin, post)?, res);
        }
    }
    for what in bad {
        if let Some(m) = as_music(what) {
            if preserve {
                m.warning(&format!("Unattached {}", m.name()));
            } else {
                m.warning(&format!("Dropping unattachable {}", m.name()));
            }
        }
    }
    Ok(res)
}

/// Conses a post-event onto a list, unpacking `PostEvents` wrappers.
pub fn post_event_cons(post_event: Value, tail: Value) -> Value {
    let Some(ev) = as_music(post_event) else { return tail };
    if !ev.is_mus_type("post-event-wrapper") {
        return Value::cons(post_event, tail);
    }
    let mut elts: Option<Value> = None;
    let mut props: Vec<Value> = Vec::new();
    let mut tweaks: Option<Value> = None;
    for pair in ev.property_alist(true).iter() {
        let Some(p) = pair.as_pair() else { continue };
        let key = p.car();
        if key == sym!("origin") {
            continue;
        } else if key == sym!("elements") && elts.is_none() {
            elts = Some(p.cdr());
        } else if key == sym!("tweaks") && tweaks.is_none() {
            tweaks = Some(p.cdr());
        } else {
            props.insert(0, pair);
        }
    }
    let Some(elts) = elts.filter(|e| e.is_pair()) else { return tail };
    let mut items = elts.list_to_vec().unwrap_or_default();
    items.reverse();
    for item in &items {
        let Some(e) = as_music(*item) else { continue };
        // Tweaks are collected in order, newer ones nearer the front.
        if let Some(t) = tweaks.filter(|t| t.is_pair()) {
            let mut combined = e.get("tweaks");
            for tweak in t.iter() {
                combined = Value::cons(tweak, combined);
            }
            e.set("tweaks", combined);
        }
        // Other properties are applied last to first so that of
        // duplicates the current one survives.
        for prop in &props {
            if let Some(p) = prop.as_pair() {
                e.set_property(p.car(), p.cdr());
            }
        }
    }
    Value::list_with_tail(&items, tail)
}

pub fn property_path_dot_warning(loc: Input, lst: Value) {
    let names: Vec<String> = lst.iter().map(|s| s.symbol_name().unwrap_or("").to_owned()).collect();
    if !names.is_empty() {
        loc.warning(&format!("deprecated: missing `.' in property path {}", names.join(".")));
    }
}

// ---- output definitions and headers ---------------------------------------------

fn default_output_def(parser: &LilyParser, variable: &str, kind: &str) -> &'static OutputDef {
    let def = match parser.lex().lookup_identifier(variable).and_then(as_output_def) {
        Some(d) => d.clone_def(),
        None => OutputDef::new(),
    };
    def.set_variable(intern("output-def-kind"), intern(kind));
    def
}

pub fn get_layout(parser: &LilyParser) -> &'static OutputDef {
    default_output_def(parser, "$defaultlayout", "layout")
}

pub fn get_midi(parser: &LilyParser) -> &'static OutputDef {
    default_output_def(parser, "$defaultmidi", "midi")
}

/// A copy of the top of the `$papers` stack, or of `$defaultpaper`.
pub fn get_paper(parser: &LilyParser) -> &'static OutputDef {
    let lexer = parser.lex();
    let top = lexer.lookup_identifier("$papers").and_then(|papers| papers.as_pair().map(|p| p.car())).and_then(as_output_def);
    let layout = top.or_else(|| lexer.lookup_identifier("$defaultpaper").and_then(as_output_def));
    let def = match layout {
        Some(d) => d.clone_def(),
        None => OutputDef::new(),
    };
    def.set_variable(intern("output-def-kind"), intern("paper"));
    def
}

pub fn init_papers(parser: &LilyParser) -> R<()> {
    parser.lex().set_identifier(intern("$papers"), Value::NIL)
}

pub fn push_paper(parser: &LilyParser, paper: &OutputDef) -> R<()> {
    let lexer = parser.lex();
    let papers = lexer.lookup_identifier("$papers").unwrap_or(Value::NIL);
    lexer.set_identifier(intern("$papers"), Value::cons(paper.value(), papers))
}

pub fn pop_paper(parser: &LilyParser) -> R<()> {
    let lexer = parser.lex();
    if let Some(p) = lexer.lookup_identifier("$papers").and_then(|papers| papers.as_pair()) {
        lexer.set_identifier(intern("$papers"), p.cdr())?;
    }
    Ok(())
}

pub fn set_paper(parser: &LilyParser, paper: &OutputDef) {
    if let Some(p) = parser.lex().lookup_identifier("$papers").and_then(|papers| papers.as_pair()) {
        p.set_car(paper.value());
    }
}

/// A fresh header module, initialised from `$defaultheader` if set.
pub fn get_header(parser: &LilyParser) -> Value {
    let header = ly_module::make_module();
    if let Some(id) = parser.lex().lookup_identifier("$defaultheader")
        && module::as_module(id).is_some()
    {
        ly_module::module_copy(header, id);
    }
    header
}
