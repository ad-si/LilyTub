//! Semantic actions for rules 206-394 of the grammar (see `actions.rs`).
//!
//! Each arm follows the C++ of `grammar/actions.txt` statement by
//! statement.  Where the C++ reverses or appends lists destructively
//! (`scm_reverse_x`, `scm_append_x`) fresh lists are built instead; all
//! lists treated that way in this range are freshly consed by the rules
//! that produce them, so the difference cannot be observed.

use lilypot_scheme::prims::control::object_property;
use lilypot_scheme::{R, Value, apply, error, intern, module, number, sym};

use super::LilyParser;
use super::driver::Frame;
use super::support::{
    check_scheme_arg, finish_make_syntax, is_markup, loc_on_copy, make_duration, make_music_from_simple, make_music_with_input,
    make_reverse_key_list, my_backup, my_reparse, property_path_dot_warning, start_make_syntax, try_string_variants, try_word_variants,
};
use super::tables::{CHAR_TOKENS, tok};
use crate::context_def::{ContextMod, as_context_mod};
use crate::duration::Duration;
use crate::input::Input;
use crate::prob::as_music;
use crate::scm::{to_bool, to_i32};
use crate::{lily, make_syntax, syntax};

/// Runs the action of `rule` if it is in this file's range.
pub fn reduce(parser: &LilyParser, retval: &mut Option<Value>, rule: usize, f: &mut Frame) -> Option<R<Value>> {
    // No action in this range assigns `*retval`.
    let _ = retval;
    action(parser, rule, f).transpose()
}

// ---- helpers ----------------------------------------------------------------------

/// An error for a state in which the C++ would dereference a null pointer
/// or fail an assertion.
fn internal_error<T>(message: &str) -> R<T> {
    error::misc("lilypond-parser", message, &[])
}

/// `scm_is_true (ly_call (pred, x))`.
fn holds(pred: Value, x: Value) -> R<bool> {
    Ok(apply(pred, &[x])?.is_true())
}

/// A value as an optional argument: `SCM_UNDEFINED` is `None`.
fn bound(v: Value) -> Option<Value> {
    if v.is_undefined() { None } else { Some(v) }
}

/// `check_scheme_arg (parser, loc, arg, args, pred)`.
fn check_arg(parser: &LilyParser, loc: Input, arg: Value, args: Value, pred: Value) -> R {
    check_scheme_arg(parser, loc, bound(arg), args, pred, None)
}

/// `scm_reverse_x (l, SCM_EOL)`, without modifying `l`.
fn reverse_x(l: Value) -> R {
    let Some(mut items) = l.list_to_vec() else { return error::wrong_type("reverse!", 1, l) };
    items.reverse();
    Ok(Value::list(&items))
}

/// `scm_reverse (l)`.
fn reverse(l: Value) -> R {
    let Some(mut items) = l.list_to_vec() else { return error::wrong_type("reverse", 1, l) };
    items.reverse();
    Ok(Value::list(&items))
}

/// `scm_append_x (ly_list (a, b))` and `ly_append (a, b)`: the elements of
/// `a` followed by `b`, without modifying `a`.
fn append2(a: Value, b: Value) -> R {
    let Some(items) = a.list_to_vec() else { return error::wrong_type("append", 1, a) };
    Ok(Value::list_with_tail(&items, b))
}

/// `scm_append_x (lists)`: the concatenation of a list of lists.
fn append_lists(lists: Value) -> R {
    let Some(lists) = lists.list_to_vec() else { return error::wrong_type("append!", 1, lists) };
    let mut res = Value::NIL;
    for (i, list) in lists.iter().enumerate().rev() {
        res = if i + 1 == lists.len() { *list } else { append2(*list, res)? };
    }
    Ok(res)
}

/// `scm_ilength`: the length of a proper list, otherwise -1.
fn ilength(l: Value) -> i64 {
    l.list_len().map_or(-1, |n| n as i64)
}

/// `scm_string_to_symbol`.
fn string_to_symbol(s: Value) -> R {
    match s.as_string() {
        Some(name) => Ok(intern(&name)),
        None => error::wrong_type("string->symbol", 1, s),
    }
}

/// `from_scm<bool> (scm_object_property (scm_car (l), ly_symbol2scm ("is-grob?")))`.
fn car_is_grob(l: Value) -> R<bool> {
    Ok(to_bool(object_property(l.car()?, sym!("is-grob?"))))
}

/// The `\with` argument handling shared by rules 206 and 214: music is
/// converted by `context-mod-music-handler`.
fn context_mod_arg(parser: &LilyParser, arg: Value) -> R {
    if as_music(arg).is_some() {
        let proc = parser.lex().lookup_identifier("context-mod-music-handler").unwrap_or(Value::UNDEFINED);
        return apply(proc, &[arg]);
    }
    Ok(arg)
}

/// `unsmob<Context_mod> (v)` where the C++ dereferences the result
/// unchecked.
fn context_mod(v: Value) -> R<&'static ContextMod> {
    match as_context_mod(v) {
        Some(m) => Ok(m),
        None => internal_error("context mod expected"),
    }
}

/// The chord mode set-up of rules 345 and 349.
fn push_chord_mode(parser: &LilyParser) -> R<()> {
    let lexer = parser.lex();
    let mods = lexer.lookup_identifier_symbol(sym!("chordmodifiers")).unwrap_or(Value::UNDEFINED);
    lexer.set_chordmodifier_tab(apply(module::core_ref("alist->hashq-table"), &[mods])?);
    lexer.push_chord_state();
    Ok(())
}

/// `scm_cons (loc_on_copy (parser, @3, $1), $3)`: the default value of a
/// skipped optional argument (the value of the `EXPECT_OPTIONAL` token)
/// in front of the arguments so far.
fn skip_optional(parser: &LilyParser, f: &Frame) -> Value {
    Value::cons(loc_on_copy(parser, f.l(3), f.v(1)), f.v(3))
}

/// The common ending of the `function_arglist_backup` rules whose
/// argument does not fit an optional parameter:
///
/// ```c
/// $$ = scm_cons (loc_on_copy (parser, @3, $1), $3);
/// MYBACKUP (token, value, location);
/// ```
fn backup_optional(parser: &LilyParser, f: &mut Frame, token: u16, value: Value, location: Input) -> Value {
    let res = skip_optional(parser, f);
    my_backup(parser, f, token, value, location);
    res
}

/// The reparse decision of rules 266, 269, 270 (`music_token` is
/// `STRING`) and 319, 322, 323 (`LYRIC_ELEMENT`) for a string-like
/// argument `val`, given the outcome `res` of `try_string_variants` or
/// `try_word_variants`.
fn reparse_string(parser: &LilyParser, f: &mut Frame, loc: Input, pred: Value, val: Value, res: Option<Value>, music_token: u16) -> R<()> {
    if let Some(res) = res {
        if res.is_pair() {
            my_reparse(parser, f, loc, pred, tok::SYMBOL_LIST, res);
        } else {
            my_reparse(parser, f, loc, pred, tok::SCM_ARG, res);
        }
    } else if holds(pred, make_music_from_simple(parser, loc, val)?)? {
        my_reparse(parser, f, loc, pred, music_token, val);
    } else {
        // This is going to flag a syntax error, we know the predicate to
        // be false.
        my_reparse(parser, f, loc, pred, tok::SCM_ARG, val);
    }
    Ok(())
}

/// The reparse decision of rules 267, 268, 320 and 321 for a pitch;
/// `token` is `PITCH_IDENTIFIER` or `TONICNAME_PITCH`.
fn reparse_pitch(parser: &LilyParser, f: &mut Frame, loc: Input, pred: Value, val: Value, token: u16) -> R<()> {
    if holds(pred, make_music_from_simple(parser, loc, val)?)? {
        my_reparse(parser, f, loc, pred, token, val);
    } else {
        my_reparse(parser, f, loc, pred, tok::SCM_ARG, val);
    }
    Ok(())
}

/// The reparse decision of rules 271 (`music_token` is `STRING`) and 324
/// (`LYRIC_ELEMENT`) for markup.
fn reparse_markup(parser: &LilyParser, f: &mut Frame, loc: Input, pred: Value, val: Value, music_token: u16) -> R<()> {
    if holds(pred, val)? {
        my_reparse(parser, f, loc, pred, tok::SCM_ARG, val);
    } else if holds(pred, make_music_from_simple(parser, loc, val)?)? {
        my_reparse(parser, f, loc, pred, music_token, val);
    } else {
        // This is going to flag a syntax error, we know the predicate to
        // be false.
        my_reparse(parser, f, loc, pred, tok::SCM_ARG, val);
    }
    Ok(())
}

/// The reparse decision of rules 272 and 325 for an unsigned number.
fn reparse_unsigned(parser: &LilyParser, f: &mut Frame, loc: Input, pred: Value, val: Value) -> R<()> {
    if holds(pred, val)? {
        // May be 3 \cm or similar
        my_reparse(parser, f, loc, pred, tok::REAL, val);
    } else if holds(pred, Value::list(&[val]))? {
        my_reparse(parser, f, loc, pred, tok::SYMBOL_LIST, Value::list(&[val]));
    } else {
        match make_duration(val, 0, None) {
            Some(d) => {
                if holds(pred, d)? {
                    my_reparse(parser, f, loc, pred, tok::DURATION_IDENTIFIER, d);
                } else if holds(pred, make_music_from_simple(parser, loc, d)?)? {
                    my_reparse(parser, f, loc, pred, tok::DURATION_ARG, d);
                } else {
                    my_reparse(parser, f, loc, pred, tok::SCM_ARG, val); // trigger error
                }
            }
            None => my_reparse(parser, f, loc, pred, tok::SCM_ARG, val), // trigger error
        }
    }
    Ok(())
}

/// The reparse decision of rules 273 and 326 for a duration identifier.
fn reparse_duration(parser: &LilyParser, f: &mut Frame, loc: Input, pred: Value, val: Value) -> R<()> {
    if holds(pred, val)? {
        my_reparse(parser, f, loc, pred, tok::DURATION_IDENTIFIER, val);
    } else if holds(pred, make_music_from_simple(parser, loc, val)?)? {
        my_reparse(parser, f, loc, pred, tok::DURATION_ARG, val);
    } else {
        my_reparse(parser, f, loc, pred, tok::SCM_ARG, val); // trigger error
    }
    Ok(())
}

// ---- the actions ------------------------------------------------------------------

/// `$$` of `rule`, or `None` if the rule has only the default action.
fn action(parser: &LilyParser, rule: usize, f: &mut Frame) -> R<Option<Value>> {
    let value = match rule {
        // context_modification: WITH context_modification_arg
        206 => {
            let arg = context_mod_arg(parser, f.v(2))?;
            if as_context_mod(arg).is_some() {
                arg
            } else {
                // let's permit \with #*unspecified* to go for an empty
                // context mod
                if arg != Value::UNSPECIFIED {
                    parser.parser_error_at(f.l(2), "not a context mod");
                }
                ContextMod::new()
            }
        }
        // optional_context_mods: context_modification_mods_list
        209 => {
            let mods = f.v(1);
            if mods.is_pair() { append_lists(reverse_x(mods)?)? } else { mods }
        }
        // context_modification_mods_list: %empty
        210 => Value::NIL,
        // context_modification_mods_list: context_modification_mods_list context_modification
        211 => match as_context_mod(f.v(2)) {
            Some(m) => Value::cons(m.get_mods(), f.v(1)),
            None => f.v(1),
        },
        // context_mod_list: %empty
        212 => ContextMod::new(),
        // context_mod_list: context_mod_list context_mod
        213 => {
            if !f.v(2).is_undefined() {
                context_mod(f.v(1))?.add_context_mod(f.v(2));
            }
            f.v(1)
        }
        // context_mod_list: context_mod_list context_mod_arg
        214 => {
            let arg = context_mod_arg(parser, f.v(2))?;
            if let Some(m) = as_context_mod(arg) {
                // `$$` is still `$1` here.
                context_mod(f.v(1))?.add_context_mods(m.get_mods());
            } else if arg != Value::UNSPECIFIED {
                parser.parser_error_at(f.l(2), "not a context mod");
            }
            f.v(1)
        }
        // context_prefix: CONTEXT symbol optional_id optional_context_mods
        215 => start_make_syntax(syntax!("context-find-or-create"), &[f.v(2), f.v(3), f.v(4)]),
        // context_prefix: NEWCONTEXT symbol optional_id optional_context_mods
        216 => start_make_syntax(syntax!("context-create"), &[f.v(2), f.v(3), f.v(4)]),
        // new_lyrics: ADDLYRICS optional_context_mods lyric_mode_music
        217 => Value::cons(Value::cons(f.v(3), f.v(2)), Value::NIL),
        // new_lyrics: new_lyrics ADDLYRICS optional_context_mods lyric_mode_music
        218 => Value::cons(Value::cons(f.v(4), f.v(3)), f.v(1)),
        // basic_music: LYRICSTO simple_string lyric_mode_music
        223 => make_syntax!(parser, "lyric-combine", f.loc, f.v(2), Value::NIL, f.v(3))?,
        // basic_music: LYRICSTO symbol '=' simple_string lyric_mode_music
        224 => make_syntax!(parser, "lyric-combine", f.loc, f.v(4), f.v(2), f.v(5))?,
        // contexted_basic_music: context_prefix contextable_music new_lyrics
        228 => {
            // Input i; i.set_location (@1, @2);
            let i = Input::spanning(&f.l(1), &f.l(2));
            let music = finish_make_syntax(parser, f.v(1), i, &[f.v(2)])?;
            make_syntax!(parser, "add-lyrics", f.loc, music, reverse_x(f.v(3))?)?
        }
        // contexted_basic_music: context_prefix contextable_music
        // contexted_basic_music: context_prefix contexted_basic_music
        229 | 230 => finish_make_syntax(parser, f.v(1), f.loc, &[f.v(2)])?,
        // composite_music: basic_music new_lyrics
        233 => make_syntax!(parser, "add-lyrics", f.loc, f.v(1), reverse_x(f.v(2))?)?,
        // grouped_music_list: simultaneous_music
        // grouped_music_list: sequential_music
        237 | 238 => f.v(1),
        // symbol_list_arg: SYMBOL_LIST '.' symbol_list_rev
        // symbol_list_arg: SYMBOL_LIST ',' symbol_list_rev
        240 | 241 => append2(f.v(1), reverse_x(f.v(3))?)?,
        // symbol_list_rev: symbol_list_rev '.' symbol_list_part
        // symbol_list_rev: symbol_list_rev ',' symbol_list_part
        243 | 244 => append2(f.v(3), f.v(1))?,
        // symbol_list_part: embedded_scm_bare
        246 => match make_reverse_key_list(f.v(1))? {
            Some(keys) => keys,
            None => {
                parser.parser_error_at(f.l(1), "not a key");
                Value::NIL
            }
        },
        // symbol_list_element: STRING
        247 => string_to_symbol(f.v(1))?,
        // symbol_list_part_bare: SYMBOL
        249 => match try_word_variants(lily!("key-list?"), f.v(1))? {
            None => {
                parser.parser_error_at(f.l(1), "not a key");
                Value::NIL
            }
            Some(keys) => reverse(keys)?,
        },
        // symbol_list_part_bare: symbol_list_element
        250 => Value::list(&[f.v(1)]),

        // ---- function_arglist_nonbackup ----
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_nonbackup post_event_nofinger
        252 => check_arg(parser, f.l(4), f.v(4), f.v(3), f.v(2))?,
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_nonbackup '-' UNSIGNED
        253 => {
            let n = number::negate(f.v(5))?;
            if holds(f.v(2), n)? {
                Value::cons(n, f.v(3))
            } else {
                let t = make_music_with_input(parser, "FingeringEvent", f.l(5))?;
                t.set("digit", f.v(5));
                check_scheme_arg(parser, f.l(4), bound(t.value()), f.v(3), f.v(2), bound(n))?
            }
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_nonbackup '-' REAL
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_nonbackup '-' NUMBER_IDENTIFIER
        254 | 255 => check_arg(parser, f.l(4), number::negate(f.v(5))?, f.v(3), f.v(2))?,
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_nonbackup embedded_scm_arg
        256 => {
            if holds(f.v(2), f.v(4))? {
                Value::cons(f.v(4), f.v(3))
            } else {
                check_arg(parser, f.l(4), f.v(4), f.v(3), f.v(2))?
            }
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_nonbackup bare_number_common
        257 => check_arg(parser, f.l(4), f.v(4), f.v(3), f.v(2))?,
        // function_arglist_nonbackup: function_arglist_nonbackup_reparse REPARSE pitch_or_music
        // function_arglist_common: function_arglist_common_reparse REPARSE pitch_or_music
        // (the value of REPARSE is the predicate)
        258 | 314 => {
            if holds(f.v(2), f.v(3))? {
                Value::cons(f.v(3), f.v(1))
            } else {
                let music = make_music_from_simple(parser, f.l(3), f.v(3))?;
                check_scheme_arg(parser, f.l(3), bound(music), f.v(1), f.v(2), bound(f.v(3)))?
            }
        }
        // function_arglist_nonbackup: function_arglist_nonbackup_reparse REPARSE
        //   duration | reparsed_rhythm | bare_number_common | SCM_ARG
        //   | lyric_element_music | symbol_list_arg
        259..=264 => check_arg(parser, f.l(3), f.v(3), f.v(1), f.v(2))?,
        // reparsed_rhythm: DURATION_ARG dots multipliers post_events
        265 => {
            let Some(d) = make_duration(f.v(1), to_i32(f.v(2)), bound(f.v(3))) else {
                return internal_error("reparsed rhythm without a duration");
            };
            let Some(duration) = d.downcast::<Duration>() else {
                return internal_error("reparsed rhythm without a duration");
            };
            parser.default_duration.set(*duration);
            let res = make_music_from_simple(parser, f.loc, d)?;
            // assert (m);
            let Some(m) = as_music(res) else {
                return internal_error("reparsed rhythm is not music");
            };
            if f.v(4).is_pair() {
                m.set("articulations", reverse_x(f.v(4))?);
            }
            res
        }

        // ---- function_arglist_nonbackup_reparse ----
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_nonbackup SCM_IDENTIFIER
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_nonbackup STRING
        266 | 269 => {
            let (pred, val, loc) = (f.v(2), f.v(4), f.l(4));
            let res = try_string_variants(pred, val)?;
            reparse_string(parser, f, loc, pred, val, res, tok::STRING)?;
            f.v(3)
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_nonbackup pitch
        267 => {
            let (pred, val, loc) = (f.v(2), f.v(4), f.l(4));
            reparse_pitch(parser, f, loc, pred, val, tok::PITCH_IDENTIFIER)?;
            f.v(3)
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_nonbackup steno_tonic_pitch
        268 => {
            let (pred, val, loc) = (f.v(2), f.v(4), f.l(4));
            reparse_pitch(parser, f, loc, pred, val, tok::TONICNAME_PITCH)?;
            f.v(3)
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_nonbackup SYMBOL
        270 => {
            let (pred, val, loc) = (f.v(2), f.v(4), f.l(4));
            let res = try_word_variants(pred, val)?;
            reparse_string(parser, f, loc, pred, val, res, tok::STRING)?;
            f.v(3)
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_nonbackup full_markup
        271 => {
            let (pred, val, loc) = (f.v(2), f.v(4), f.l(4));
            reparse_markup(parser, f, loc, pred, val, tok::STRING)?;
            f.v(3)
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_nonbackup UNSIGNED
        272 => {
            let (pred, val, loc) = (f.v(2), f.v(4), f.l(4));
            reparse_unsigned(parser, f, loc, pred, val)?;
            f.v(3)
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_nonbackup DURATION_IDENTIFIER
        273 => {
            let (pred, val, loc) = (f.v(2), f.v(4), f.l(4));
            reparse_duration(parser, f, loc, pred, val)?;
            f.v(3)
        }

        // ---- function_arglist_backup ----
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_backup embedded_scm_arg
        275 => {
            let (pred, val, loc) = (f.v(2), f.v(4), f.l(4));
            if holds(pred, val)? { Value::cons(val, f.v(3)) } else { backup_optional(parser, f, tok::SCM_ARG, val, loc) }
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_backup post_event_nofinger
        276 => {
            let (pred, val, loc) = (f.v(2), f.v(4), f.l(4));
            if holds(pred, val)? { Value::cons(val, f.v(3)) } else { backup_optional(parser, f, tok::EVENT_IDENTIFIER, val, loc) }
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_backup pitch
        277 => {
            let (pred, val, loc) = (f.v(2), f.v(4), f.l(4));
            if holds(pred, make_music_from_simple(parser, loc, val)?)? {
                my_reparse(parser, f, loc, pred, tok::PITCH_IDENTIFIER, val);
                f.v(3)
            } else if holds(pred, val)? {
                Value::cons(val, f.v(3))
            } else {
                backup_optional(parser, f, tok::PITCH_IDENTIFIER, val, loc)
            }
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_backup steno_tonic_pitch
        278 => {
            let (pred, val, loc) = (f.v(2), f.v(4), f.l(4));
            if holds(pred, make_music_from_simple(parser, loc, val)?)? {
                my_reparse(parser, f, loc, pred, tok::TONICNAME_PITCH, val);
                f.v(3)
            } else if holds(pred, val)? {
                Value::cons(val, f.v(3))
            } else {
                backup_optional(parser, f, tok::TONICNAME_PITCH, val, loc)
            }
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_backup full_markup
        279 => {
            let (pred, val, loc) = (f.v(2), f.v(4), f.l(4));
            if holds(pred, val)? { Value::cons(val, f.v(3)) } else { backup_optional(parser, f, tok::SCM_IDENTIFIER, val, loc) }
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_backup UNSIGNED
        280 => {
            let (pred, val, loc) = (f.v(2), f.v(4), f.l(4));
            let mut res = f.v(3);
            if holds(pred, val)? {
                // May be 3 \cm or similar
                my_reparse(parser, f, loc, pred, tok::REAL, val);
            } else if holds(pred, Value::list(&[val]))? {
                my_reparse(parser, f, loc, pred, tok::SYMBOL_LIST, Value::list(&[val]));
            } else {
                match make_duration(val, 0, None) {
                    Some(d) => {
                        if holds(pred, d)? {
                            my_reparse(parser, f, loc, pred, tok::DURATION_IDENTIFIER, d);
                        } else if holds(pred, make_music_from_simple(parser, loc, d)?)? {
                            my_reparse(parser, f, loc, pred, tok::DURATION_ARG, d);
                        } else {
                            res = backup_optional(parser, f, tok::UNSIGNED, val, loc);
                        }
                    }
                    None => res = backup_optional(parser, f, tok::UNSIGNED, val, loc),
                }
            }
            res
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_backup REAL
        281 => {
            let (pred, val, loc) = (f.v(2), f.v(4), f.l(4));
            if holds(pred, val)? {
                my_reparse(parser, f, loc, pred, tok::REAL, val);
                f.v(3)
            } else {
                backup_optional(parser, f, tok::REAL, val, loc)
            }
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_backup NUMBER_IDENTIFIER
        282 => {
            let (pred, val, loc) = (f.v(2), f.v(4), f.l(4));
            if holds(pred, val)? { Value::cons(val, f.v(3)) } else { backup_optional(parser, f, tok::NUMBER_IDENTIFIER, val, loc) }
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_backup '-' UNSIGNED
        283 => {
            let (pred, digit, loc) = (f.v(2), f.v(5), f.l(5));
            let n = number::negate(digit)?;
            if holds(pred, n)? {
                my_reparse(parser, f, loc, pred, tok::REAL, n);
                f.v(3)
            } else {
                let t = make_music_with_input(parser, "FingeringEvent", loc)?;
                t.set("digit", digit);
                let event = t.value();
                if holds(pred, event)? {
                    Value::cons(event, f.v(3))
                } else {
                    let res = backup_optional(parser, f, tok::UNSIGNED, digit, loc);
                    // Pushed after MYBACKUP as upstream does, so the lexer
                    // delivers the '-' before the BACKUP token.
                    parser.lex().push_extra_token(f.l(4), CHAR_TOKENS[b'-' as usize], Value::UNSPECIFIED);
                    res
                }
            }
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_backup '-' REAL
        284 => {
            let (pred, loc) = (f.v(2), f.l(5));
            let n = number::negate(f.v(5))?;
            if holds(pred, n)? {
                my_reparse(parser, f, loc, pred, tok::REAL, n);
                f.v(3)
            } else {
                backup_optional(parser, f, tok::REAL, n, loc)
            }
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_backup '-' NUMBER_IDENTIFIER
        285 => {
            let (pred, loc) = (f.v(2), f.l(5));
            let n = number::negate(f.v(5))?;
            if holds(pred, n)? { Value::cons(n, f.v(3)) } else { backup_optional(parser, f, tok::NUMBER_IDENTIFIER, n, loc) }
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_backup DURATION_IDENTIFIER
        286 => {
            let (pred, val, loc) = (f.v(2), f.v(4), f.l(4));
            if holds(pred, val)? {
                my_reparse(parser, f, loc, pred, tok::DURATION_IDENTIFIER, val);
                f.v(3)
            } else if holds(pred, make_music_from_simple(parser, loc, val)?)? {
                my_reparse(parser, f, loc, pred, tok::DURATION_ARG, val);
                f.v(3)
            } else {
                backup_optional(parser, f, tok::DURATION_IDENTIFIER, val, loc)
            }
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_backup SCM_IDENTIFIER
        287 => {
            let (pred, val, loc) = (f.v(2), f.v(4), f.l(4));
            match try_string_variants(pred, val)? {
                Some(res) => {
                    if res.is_pair() {
                        my_reparse(parser, f, loc, pred, tok::SYMBOL_LIST, res);
                        f.v(3)
                    } else {
                        Value::cons(res, f.v(3))
                    }
                }
                None => backup_optional(parser, f, tok::SCM_IDENTIFIER, val, loc),
            }
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_backup STRING
        288 => {
            let (pred, val, loc) = (f.v(2), f.v(4), f.l(4));
            match try_string_variants(pred, val)? {
                Some(res) => {
                    if res.is_pair() {
                        my_reparse(parser, f, loc, pred, tok::SYMBOL_LIST, res);
                        f.v(3)
                    } else {
                        Value::cons(res, f.v(3))
                    }
                }
                None => backup_optional(parser, f, tok::STRING, val, loc),
            }
        }
        // EXPECT_OPTIONAL EXPECT_SCM function_arglist_backup SYMBOL
        289 => {
            let (pred, val, loc) = (f.v(2), f.v(4), f.l(4));
            match try_word_variants(pred, val)? {
                Some(res) => {
                    if res.is_pair() {
                        my_reparse(parser, f, loc, pred, tok::SYMBOL_LIST, res);
                        f.v(3)
                    } else {
                        Value::cons(res, f.v(3))
                    }
                }
                // Backed up as STRING, as upstream does.
                None => backup_optional(parser, f, tok::STRING, val, loc),
            }
        }
        // function_arglist_backup: function_arglist_backup REPARSE pitch_or_music
        // (unlike rules 258 and 314 without an argument to display)
        290 => {
            if holds(f.v(2), f.v(3))? {
                Value::cons(f.v(3), f.v(1))
            } else {
                let music = make_music_from_simple(parser, f.l(3), f.v(3))?;
                check_arg(parser, f.l(3), music, f.v(1), f.v(2))?
            }
        }
        // function_arglist_backup: function_arglist_backup REPARSE
        //   bare_number_common | duration | reparsed_rhythm | symbol_list_arg
        291..=294 => check_arg(parser, f.l(3), f.v(3), f.v(1), f.v(2))?,

        // function_arglist: EXPECT_OPTIONAL EXPECT_SCM function_arglist_skip_nonbackup DEFAULT
        296 => Value::cons(loc_on_copy(parser, f.l(4), f.v(1)), f.v(3)),
        // function_arglist_skip_nonbackup: EXPECT_OPTIONAL EXPECT_SCM function_arglist_skip_nonbackup
        298 => skip_optional(parser, f),
        // function_arglist_partial: EXPECT_SCM function_arglist_optional
        // function_arglist_partial: EXPECT_SCM function_arglist_partial_optional
        299 | 300 => f.v(2),
        // function_arglist_partial: EXPECT_OPTIONAL EXPECT_SCM function_arglist_nonbackup
        // function_arglist_partial: EXPECT_OPTIONAL EXPECT_SCM function_arglist_partial
        301 | 302 => f.v(3),
        // function_arglist_partial_optional: EXPECT_SCM function_arglist_optional
        // function_arglist_partial_optional: EXPECT_SCM function_arglist_partial_optional
        303 | 304 => f.v(2),
        // function_arglist_partial_optional: EXPECT_OPTIONAL EXPECT_SCM function_arglist_backup
        // function_arglist_partial_optional: EXPECT_OPTIONAL EXPECT_SCM function_arglist_partial_optional
        305 | 306 => f.v(3),

        // ---- function_arglist_common ----
        // EXPECT_NO_MORE_ARGS
        307 => Value::NIL,
        // EXPECT_SCM function_arglist_optional embedded_scm_arg
        308 => {
            if holds(f.v(1), f.v(3))? {
                Value::cons(f.v(3), f.v(2))
            } else {
                check_arg(parser, f.l(3), f.v(3), f.v(2), f.v(1))?
            }
        }
        // EXPECT_SCM function_arglist_optional bare_number_common
        // EXPECT_SCM function_arglist_optional post_event_nofinger
        309 | 310 => check_arg(parser, f.l(3), f.v(3), f.v(2), f.v(1))?,
        // EXPECT_SCM function_arglist_optional '-' NUMBER_IDENTIFIER
        311 => {
            let n = number::negate(f.v(4))?;
            check_arg(parser, f.l(4), n, f.v(2), f.v(1))?
        }
        // function_arglist_common_reparse REPARSE SCM_ARG | lyric_element_music
        312 | 313 => check_arg(parser, f.l(3), f.v(3), f.v(1), f.v(2))?,
        // (314 is handled with 258)
        // function_arglist_common_reparse REPARSE
        //   bare_number_common | duration | reparsed_rhythm | symbol_list_arg
        315..=318 => check_arg(parser, f.l(3), f.v(3), f.v(1), f.v(2))?,

        // ---- function_arglist_common_reparse ----
        // EXPECT_SCM function_arglist_optional SCM_IDENTIFIER
        // EXPECT_SCM function_arglist_optional STRING
        319 | 322 => {
            let (pred, val, loc) = (f.v(1), f.v(3), f.l(3));
            let res = try_string_variants(pred, val)?;
            reparse_string(parser, f, loc, pred, val, res, tok::LYRIC_ELEMENT)?;
            f.v(2)
        }
        // EXPECT_SCM function_arglist_optional pitch
        320 => {
            let (pred, val, loc) = (f.v(1), f.v(3), f.l(3));
            reparse_pitch(parser, f, loc, pred, val, tok::PITCH_IDENTIFIER)?;
            f.v(2)
        }
        // EXPECT_SCM function_arglist_optional steno_tonic_pitch
        321 => {
            let (pred, val, loc) = (f.v(1), f.v(3), f.l(3));
            reparse_pitch(parser, f, loc, pred, val, tok::TONICNAME_PITCH)?;
            f.v(2)
        }
        // EXPECT_SCM function_arglist_optional SYMBOL
        323 => {
            let (pred, val, loc) = (f.v(1), f.v(3), f.l(3));
            let res = try_word_variants(pred, val)?;
            reparse_string(parser, f, loc, pred, val, res, tok::LYRIC_ELEMENT)?;
            f.v(2)
        }
        // EXPECT_SCM function_arglist_optional full_markup
        324 => {
            let (pred, val, loc) = (f.v(1), f.v(3), f.l(3));
            reparse_markup(parser, f, loc, pred, val, tok::LYRIC_ELEMENT)?;
            f.v(2)
        }
        // EXPECT_SCM function_arglist_optional UNSIGNED
        325 => {
            let (pred, val, loc) = (f.v(1), f.v(3), f.l(3));
            reparse_unsigned(parser, f, loc, pred, val)?;
            f.v(2)
        }
        // EXPECT_SCM function_arglist_optional DURATION_IDENTIFIER
        326 => {
            let (pred, val, loc) = (f.v(1), f.v(3), f.l(3));
            reparse_duration(parser, f, loc, pred, val)?;
            f.v(2)
        }
        // EXPECT_SCM function_arglist_optional '-' UNSIGNED
        327 => {
            let (pred, digit, loc) = (f.v(1), f.v(4), f.l(4));
            let n = number::negate(digit)?;
            if holds(pred, n)? {
                my_reparse(parser, f, loc, pred, tok::REAL, n);
            } else {
                let t = make_music_with_input(parser, "FingeringEvent", loc)?;
                t.set("digit", digit);
                let m = t.value();
                if holds(pred, m)? {
                    my_reparse(parser, f, loc, pred, tok::SCM_ARG, m);
                } else {
                    my_reparse(parser, f, loc, pred, tok::SCM_ARG, digit);
                }
            }
            f.v(2)
        }
        // EXPECT_SCM function_arglist_optional '-' REAL
        328 => {
            let (pred, loc) = (f.v(1), f.l(4));
            let n = number::negate(f.v(4))?;
            my_reparse(parser, f, loc, pred, tok::REAL, n);
            f.v(2)
        }

        // function_arglist_optional: EXPECT_OPTIONAL EXPECT_SCM function_arglist_skip_backup DEFAULT
        330 => Value::cons(loc_on_copy(parser, f.l(4), f.v(1)), f.v(3)),
        // function_arglist_skip_backup: EXPECT_OPTIONAL EXPECT_SCM function_arglist_skip_backup
        333 => skip_optional(parser, f),
        // music_function_call: MUSIC_FUNCTION function_arglist
        334 => make_syntax!(parser, "music-function", f.loc, f.v(1), f.v(2))?,
        // optional_id: %empty
        335 => Value::NIL,
        // optional_id: '=' simple_string
        336 => f.v(2),
        // $@10: %empty (mid-rule action of `lyric_mode_music' after 0 symbols)
        337 => {
            parser.lex().push_lyric_state();
            Value::UNSPECIFIED
        }
        // lyric_mode_music: $@10 grouped_music_list
        338 => {
            parser.lex().pop_state();
            f.v(2)
        }
        // mode_changed_music: mode_changing_head grouped_music_list
        340 => {
            let res = if f.v(1) == sym!("chords") { make_syntax!(parser, "unrelativable-music", f.loc, f.v(2))? } else { f.v(2) };
            parser.lex().pop_state();
            res
        }
        // mode_changed_music: mode_changing_head_with_context optional_context_mods grouped_music_list
        341 => {
            let mut res = make_syntax!(parser, "context-create", f.loc, f.v(1), Value::NIL, f.v(2), f.v(3))?;
            if f.v(1) == sym!("ChordNames") {
                res = make_syntax!(parser, "unrelativable-music", f.loc, res)?;
            }
            parser.lex().pop_state();
            res
        }
        // mode_changing_head: NOTEMODE
        342 => {
            parser.lex().push_note_state();
            sym!("notes")
        }
        // mode_changing_head: DRUMMODE
        343 => {
            parser.lex().push_drum_state();
            sym!("drums")
        }
        // mode_changing_head: FIGUREMODE
        344 => {
            parser.lex().push_figuredbass_state();
            sym!("figures")
        }
        // mode_changing_head: CHORDMODE
        345 => {
            push_chord_mode(parser)?;
            sym!("chords")
        }
        // mode_changing_head: LYRICMODE
        346 => {
            parser.lex().push_lyric_state();
            sym!("lyrics")
        }
        // mode_changing_head_with_context: DRUMS
        347 => {
            parser.lex().push_drum_state();
            sym!("DrumStaff")
        }
        // mode_changing_head_with_context: FIGURES
        348 => {
            parser.lex().push_figuredbass_state();
            sym!("FiguredBass")
        }
        // mode_changing_head_with_context: CHORDS
        349 => {
            push_chord_mode(parser)?;
            sym!("ChordNames")
        }
        // mode_changing_head_with_context: LYRICS
        350 => {
            parser.lex().push_lyric_state();
            sym!("Lyrics")
        }
        // context_change: CHANGE symbol '=' simple_string
        351 => make_syntax!(parser, "context-change", f.loc, f.v(2), f.v(4))?,
        // property_path: symbol_list_rev
        352 => reverse_x(f.v(1))?,
        // property_operation: symbol '=' scalar
        353 => Value::list(&[sym!("assign"), f.v(1), f.v(3)]),
        // property_operation: UNSET symbol
        354 => Value::list(&[sym!("unset"), f.v(2)]),
        // property_operation: OVERRIDE revert_arg '=' scalar
        355 => {
            if ilength(f.v(2)) < 2 {
                parser.parser_error_at(f.l(2), "bad grob property path");
                Value::UNDEFINED
            } else {
                Value::cons(sym!("push"), Value::cons(f.v(2).car()?, Value::cons(f.v(4), f.v(2).cdr()?)))
            }
        }
        // property_operation: REVERT revert_arg
        356 => Value::cons(sym!("pop"), f.v(2)),
        // revert_arg: revert_arg_backup BACKUP symbol_list_arg
        357 => f.v(3),
        // revert_arg_backup: revert_arg_part
        358 => {
            let (part, loc) = (f.v(1), f.l(1));
            if part.is_nil() || part.cdr()?.is_nil() {
                my_backup(parser, f, tok::SCM_ARG, part, loc);
            } else {
                my_backup(parser, f, tok::SYMBOL_LIST, reverse_x(part)?, loc);
            }
            // `$$` stays `$1`.  Upstream's destructive reversal leaves it
            // as the last pair of the reversed list; no rule reads it.
            part
        }
        // revert_arg_part: revert_arg_backup BACKUP SCM_ARG '.' symbol_list_part
        // revert_arg_part: revert_arg_backup BACKUP SCM_ARG ',' symbol_list_part
        360 | 361 => append2(f.v(5), f.v(3))?,
        // revert_arg_part: revert_arg_backup BACKUP SCM_ARG symbol_list_part
        362 => {
            let res = append2(f.v(4), f.v(3))?;
            property_path_dot_warning(f.l(4), reverse(res)?);
            res
        }
        // context_def_mod: CONSISTS | REMOVE | ACCEPTS | DEFAULTCHILD | DENIES
        //   | ALIAS | TYPE | DESCRIPTION | NAME
        363 => sym!("consists"),
        364 => sym!("remove"),
        365 => sym!("accepts"),
        366 => sym!("default-child"),
        367 => sym!("denies"),
        368 => sym!("alias"),
        369 => sym!("translator-type"),
        370 => sym!("description"),
        371 => sym!("context-name"),
        // context_mod: property_operation
        372 => f.v(1),
        // context_mod: context_def_mod STRING
        // context_mod: context_def_mod SYMBOL
        373 | 374 => Value::list(&[f.v(1), f.v(2)]),
        // context_mod: context_def_mod embedded_scm
        375 => {
            if !f.v(2).is_string() && f.v(1) != sym!("consists") && f.v(1) != sym!("remove") {
                parser.parser_error_at(f.l(1), "only \\consists and \\remove take non-string argument.");
                Value::NIL
            } else {
                Value::list(&[f.v(1), f.v(2)])
            }
        }
        // grob_prop_spec: symbol_list_rev
        376 => reverse_x(f.v(1))?,
        // grob_prop_path: grob_prop_spec
        377 => {
            // `$$` starts out as `$1`.
            let mut res = f.v(1);
            if f.v(1).is_pair() && car_is_grob(f.v(1))? {
                res = Value::cons(sym!("Bottom"), f.v(1));
            }
            if !res.is_pair() || !res.cdr()?.is_pair() || !res.cdr()?.cdr()?.is_pair() {
                parser.parser_error_at(f.l(1), "bad grob property path");
                res = Value::UNDEFINED;
            }
            res
        }
        // grob_prop_path: grob_prop_spec property_path
        378 => {
            // `$$` starts out as `$1`.
            let mut res = f.v(1);
            if f.v(1).is_pair() && car_is_grob(f.v(1))? {
                res = Value::cons(sym!("Bottom"), f.v(1));
            }
            if !res.is_pair() || !res.cdr()?.is_pair() || res.cdr()?.cdr()?.is_pair() || !f.v(2).is_pair() {
                parser.parser_error_at(f.l(1), "bad grob property path");
                Value::UNDEFINED
            } else {
                property_path_dot_warning(f.l(2), append2(f.v(1), f.v(2))?);
                append2(res, f.v(2))?
            }
        }
        // context_prop_spec: symbol_list_rev
        379 => {
            let l = reverse_x(f.v(1))?;
            match ilength(l) {
                // `case 1` falls through to the `break` of `case 2`.
                1 => Value::cons(sym!("Bottom"), l),
                2 => l,
                _ => {
                    parser.parser_error_at(f.l(1), "bad context property path");
                    Value::UNDEFINED
                }
            }
        }
        // simple_revert_context: symbol_list_part
        380 => {
            let path = reverse_x(f.v(1))?;
            if path.is_nil() || car_is_grob(path)? {
                parser.lex().push_extra_token(f.l(1), tok::SCM_IDENTIFIER, path);
                sym!("Bottom")
            } else {
                parser.lex().push_extra_token(f.l(1), tok::SCM_IDENTIFIER, path.cdr()?);
                path.car()?
            }
        }
        // music_property_def: OVERRIDE grob_prop_path '=' scalar
        381 => {
            if f.v(2).is_undefined() {
                make_syntax!(parser, "unspecified-music", f.loc)?
            } else {
                make_syntax!(parser, "property-override", f.loc, f.v(2).car()?, f.v(2).cdr()?, f.v(4))?
            }
        }
        // music_property_def: REVERT simple_revert_context revert_arg
        382 => make_syntax!(parser, "property-revert", f.loc, f.v(2), f.v(3))?,
        // music_property_def: SET context_prop_spec '=' scalar
        383 => {
            if f.v(2).is_undefined() {
                make_syntax!(parser, "unspecified-music", f.loc)?
            } else {
                make_syntax!(parser, "property-set", f.loc, f.v(2).car()?, f.v(2).cdr()?.car()?, f.v(4))?
            }
        }
        // music_property_def: UNSET context_prop_spec
        384 => {
            if f.v(2).is_undefined() {
                make_syntax!(parser, "unspecified-music", f.loc)?
            } else {
                make_syntax!(parser, "property-unset", f.loc, f.v(2).car()?, f.v(2).cdr()?.car()?)?
            }
        }
        // text: embedded_scm_bare
        391 => {
            if is_markup(f.v(1))? {
                f.v(1)
            } else {
                parser.parser_error_at(f.l(1), "markup expected");
                Value::str("")
            }
        }
        // simple_string: embedded_scm_bare
        394 => {
            if f.v(1).is_string() {
                f.v(1)
            } else {
                parser.parser_error_at(f.l(1), "simple string expected");
                Value::str("")
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(value))
}
