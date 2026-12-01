//! Semantic actions for rules 395-616 of the grammar (see `actions.rs`):
//! scalars, event chords, notes and rests, post-events, pitches,
//! durations, figured bass, chords, lyrics and markup.

use lilytub_scheme::module::core_ref;
use lilytub_scheme::value::make_uninterned;
use lilytub_scheme::{R, Value, apply, error, intern, number, sym};

use super::LilyParser;
use super::driver::Frame;
use super::support::{
    check_scheme_arg, get_layout, is_markup, is_markup_list, is_regular_identifier, make_chord_elements, make_chord_step, make_duration,
    make_music_from_simple, make_music_with_input, my_backup, post_event_cons, reverse_music_list, try_string_variants,
};
use super::tables::tok;
use crate::duration::Duration;
use crate::pitch::Pitch;
use crate::prob::{Prob, as_music};
use crate::rational::Rational;
use crate::scm::{from_rational, is_integer, to_bool, to_i32};
use crate::score::{Score, as_score};
use crate::{lily, make_syntax};

/// Runs the action of `rule` if it is in this file's range.
pub fn reduce(parser: &LilyParser, retval: &mut Option<Value>, rule: usize, f: &mut Frame) -> Option<R<Value>> {
    // No action in this range assigns `*retval`.
    let _ = retval;
    action(parser, rule, f).transpose()
}

// ---- stand-ins for C++ idioms -------------------------------------------------

/// `UP` and `DOWN` as `to_scm` renders them.
const UP: i64 = 1;
const DOWN: i64 = -1;

/// `SHARP_ALTERATION` and `FLAT_ALTERATION`.
fn sharp_alteration() -> Rational {
    Rational::new(1, 2)
}

fn flat_alteration() -> Rational {
    Rational::new(-1, 2)
}

/// `unsmob<Music> (x)` where the C++ uses the pointer unchecked; the null
/// dereference becomes an error.
fn music(x: Value) -> R<&'static Prob> {
    match as_music(x) {
        Some(m) => Ok(m),
        None => error::misc("parser", "music expected: ~S", &[x]),
    }
}

/// `unsmob<Pitch> (x)`, used unchecked.
fn pitch(x: Value) -> R<&'static Pitch> {
    match x.downcast::<Pitch>() {
        Some(p) => Ok(p),
        None => error::misc("parser", "pitch expected: ~S", &[x]),
    }
}

/// `unsmob<Duration> (x)`, used unchecked.
fn duration(x: Value) -> R<&'static Duration> {
    match x.downcast::<Duration>() {
        Some(d) => Ok(d),
        None => error::misc("parser", "duration expected: ~S", &[x]),
    }
}

/// `unsmob<Score> (x)`, used unchecked.
fn score(x: Value) -> R<&'static Score> {
    match as_score(x) {
        Some(s) => Ok(s),
        None => error::misc("parser", "score expected: ~S", &[x]),
    }
}

/// `from_scm<std::string>`, which asserts that it is given a string.
fn std_string(x: Value) -> R<String> {
    match x.as_string() {
        Some(s) => Ok(s),
        None => error::wrong_type("from_scm<std::string>", 1, x),
    }
}

/// `scm_string_to_symbol`.
fn string_to_symbol(x: Value) -> R {
    match x.as_string() {
        Some(s) => Ok(intern(&s)),
        None => error::wrong_type("string->symbol", 1, x),
    }
}

/// `scm_reverse_x (lst, tail)`.  The reversed list is built afresh; no
/// action uses the consumed list afterwards.
fn reverse_x(lst: Value, tail: Value) -> R {
    let mut res = tail;
    let mut cur = lst;
    while let Some(p) = cur.as_pair() {
        res = Value::cons(p.car(), res);
        cur = p.cdr();
    }
    if cur.is_nil() { Ok(res) } else { error::wrong_type("reverse!", 1, lst) }
}

/// `scm_reverse_x (lst, SCM_EOL)`.
fn reverse(lst: Value) -> R {
    reverse_x(lst, Value::NIL)
}

/// `ly_append (a, b)`: `a` is copied, `b` shared.
fn append2(a: Value, b: Value) -> R {
    match a.list_to_vec() {
        Some(items) => Ok(Value::list_with_tail(&items, b)),
        None => error::wrong_type("append", 1, a),
    }
}

/// `scm_is_exact`.
fn is_exact(x: Value) -> R<bool> {
    Ok(apply(core_ref("exact?"), &[x])?.is_true())
}

/// `scm_is_true (scm_negative_p (x))`.
fn is_negative(x: Value) -> R<bool> {
    Ok(apply(core_ref("negative?"), &[x])?.is_true())
}

/// `make_simple_markup`.
fn make_simple_markup(a: Value) -> Value {
    a
}

/// An argument that C++ hands over as `SCM`, where `SCM_UNDEFINED` means
/// "not given".
fn bound(x: Value) -> Option<Value> {
    if x.is_undefined() { None } else { Some(x) }
}

// ---- actions shared by several rules ------------------------------------------

/// `steno_pitch`, `steno_tonic_pitch` and `pitch`: a pitch token followed
/// by octave quotes.
fn pitch_with_quotes(f: &Frame) -> R {
    if f.v(2) != Value::fixnum(0) {
        let p = *pitch(f.v(1))?;
        let p = p.transposed(Pitch::new(to_i32(f.v(2)), 0, Rational::ZERO));
        return Ok(p.to_value());
    }
    Ok(f.v(1))
}

/// `exclamations` and `questions`: each mark toggles the flag.
fn toggle(f: &Frame) -> Value {
    if f.v(1).is_undefined() { Value::TRUE } else { Value::bool(f.v(1).is_false()) }
}

/// A `TextScriptEvent` carrying `text`.
fn text_script(parser: &LilyParser, f: &Frame, text: Value) -> R {
    let t = make_music_with_input(parser, "TextScriptEvent", f.loc)?;
    t.set("text", text);
    Ok(t.value())
}

/// `script_dir direction_reqd_event` and `script_dir direction_less_event`.
fn directed_event(parser: &LilyParser, f: &Frame) -> Value {
    if let Some(m) = as_music(f.v(2)) {
        m.set_spot(parser.lex().override_input(f.loc));
        if !f.v(1).is_undefined() {
            m.set("direction", f.v(1));
        }
    }
    f.v(2)
}

/// `'^' fingering` and `'_' fingering`.
fn directed_fingering(parser: &LilyParser, f: &Frame, direction: i64) -> R {
    let m = music(f.v(2))?;
    m.set_spot(parser.lex().override_input(f.loc));
    m.set("direction", Value::int(direction));
    Ok(f.v(2))
}

/// `HYPHEN` and `EXTENDER`.
fn lyric_post_event(parser: &LilyParser, f: &Frame, name: &str) -> R {
    if !parser.lex().is_lyric_state() {
        parser.parser_error_at(f.l(1), "have to be in Lyric mode for lyrics");
    }
    Ok(make_music_with_input(parser, name, f.loc)?.value())
}

/// `markup_head_1_list simple_markup` in `markup_top` and `markup`.
fn composed_markup(parser: &LilyParser, f: &Frame) -> R {
    make_syntax!(parser, "composed-markup-list", f.l(2), f.v(1), Value::list(&[f.v(2)]))?.car()
}

/// The score of `\score { ... }` and `\score-lines { ... }` in markup,
/// given a layout if it has no output definition.
fn markup_score(parser: &LilyParser, f: &Frame) -> R<()> {
    let sc = score(f.v(4))?;
    sc.set_origin(f.loc);
    if sc.defs.borrow().is_empty() {
        let od = get_layout(parser);
        sc.add_output_def(od);
    }
    Ok(())
}

// ---- the larger actions --------------------------------------------------------

/// 411 note_chord_element: chord_body optional_notemode_duration post_events
fn note_chord_element(parser: &LilyParser, f: &Frame) -> R {
    let m = music(f.v(1))?;
    let dur = (*duration(f.v(2))?).to_value();
    let mut es = m.get("elements");
    let postevs = reverse(f.v(3))?;

    let mut s = es;
    while let Some(p) = s.as_pair() {
        music(p.car())?.set("duration", dur);
        s = p.cdr();
    }
    es = append2(es, postevs)?;

    m.set("elements", es);
    m.set_spot(parser.lex().override_input(f.loc));
    Ok(m.value())
}

/// 416 chord_body_element: pitch_or_tonic_pitch exclamations questions octave_check post_events
fn chord_body_note(parser: &LilyParser, f: &Frame) -> R {
    let q = to_bool(f.v(3));
    let ex = to_bool(f.v(2));
    let check = f.v(4);
    let post = f.v(5);

    let n = make_music_with_input(parser, "NoteEvent", f.loc)?;
    n.set("pitch", f.v(1));
    if q {
        n.set("cautionary", Value::TRUE);
    }
    if ex || q {
        n.set("force-accidental", Value::TRUE);
    }

    if post.is_pair() {
        let arts = reverse(post)?;
        n.set("articulations", arts);
    }
    if number::is_number(check) {
        let q = to_i32(check);
        n.set("absolute-octave", Value::int(i64::from(q) - 1));
    }

    Ok(n.value())
}

/// 418 chord_body_element: music_function_chord_body
fn chord_body_function(parser: &LilyParser, f: &Frame) -> Value {
    let mut result = f.v(1);
    let mut m = as_music(f.v(1));

    if m.is_some_and(|m| !m.is_mus_type("post-event")) {
        while let Some(wrapper) = m.filter(|m| m.is_mus_type("music-wrapper-music")) {
            result = wrapper.get("element");
            m = as_music(result);
        }

        if !m.is_some_and(|m| m.is_mus_type("rhythmic-event")) {
            parser.parser_error_at(f.loc, "not a rhythmic event");
            result = Value::UNSPECIFIED;
        }
    }
    result
}

/// 427 post_event_nofinger: script_dir music_function_call
fn directed_function_call(parser: &LilyParser, f: &Frame) -> R {
    let m = music(f.v(2))?;
    if !m.is_mus_type("post-event") {
        parser.parser_error_at(f.l(2), "post-event expected");
        Ok(Value::UNSPECIFIED)
    } else {
        m.set_spot(parser.lex().override_input(f.loc));
        if !f.v(1).is_undefined() {
            m.set("direction", f.v(1));
        }
        Ok(f.v(2))
    }
}

/// 442 direction_reqd_event: script_abbreviation
fn script_abbreviation_event(parser: &LilyParser, f: &Frame) -> R {
    let symbol = intern(&format!("dash{}", std_string(f.v(1))?));
    let s = parser.lex().lookup_identifier_symbol(symbol);
    let original = s.and_then(as_music);
    match original {
        Some(original) if original.is_mus_type("post-event") => {
            // origin will be set by post_event_nofinger
            Ok(original.clone_prob())
        }
        _ => {
            parser.parser_error_at(f.l(1), "expecting post-event as script definition");
            Ok(Value::UNSPECIFIED)
        }
    }
}

/// 487 multipliers: multipliers '*' multiplier_scm
fn scheme_multiplier(parser: &LilyParser, f: &Frame) -> R {
    if apply(lily!("scale?"), &[f.v(3)])?.is_false() {
        parser.parser_error_at(f.l(3), "not a multiplier");
        // $$ keeps its default, the multipliers so far.
        Ok(f.v(1))
    } else if f.v(1).is_undefined() {
        apply(lily!("scale->factor"), &[f.v(3)])
    } else {
        number::mul(f.v(1), apply(lily!("scale->factor"), &[f.v(3)])?)
    }
}

/// 498 bass_figure: bass_figure FIGURE_ALTERATION_EXPR
fn bass_figure_alteration(f: &Frame) -> R {
    let m = music(f.v(1))?;

    if number::is_number(m.get("alteration")) {
        m.warning("Dropping surplus alteration symbols for bass figure.");
    } else {
        let alter_expr = std_string(f.v(2))?;
        let mut alter = Rational::from(0);
        let mut bracket = false;

        for &c in alter_expr.as_bytes() {
            // The friendly lexer guarantees that '[' has its matching ']',
            // so we don't have to check here.
            if c == b'[' {
                bracket = true;
            }
            // "!" resets the counter: we mimic this traditional
            // (pre-2.23.4) behavior.
            else if c == b'!' {
                alter = Rational::from(0);
            } else if c == b'+' {
                alter += sharp_alteration();
            } else if c == b'-' {
                alter += flat_alteration();
            }
        }

        m.set("alteration", from_rational(alter)?);
        if bracket {
            m.set("alteration-bracket", Value::TRUE);
        }
    }
    Ok(f.v(1))
}

/// 510 pitch_or_music: pitch exclamations questions octave_check
///     maybe_notemode_duration erroneous_quotes optional_rest post_events
fn pitch_or_note(parser: &LilyParser, f: &Frame) -> R {
    // The action assigns to $1 and $4; $$ was preset from the original $1
    // and does not follow those assignments.
    let result = f.v(1);
    let mut v1 = f.v(1);
    let mut v4 = f.v(4);

    if !parser.lex().is_note_state() {
        parser.parser_error_at(f.l(1), "have to be in Note mode for notes");
    }
    if !f.v(6).is_undefined() {
        // It's possible to get here without a duration, like when there
        // is no octave_check but a question mark.  But we point out the
        // most frequent error of an interspersed duration specifically
        if !f.v(5).is_undefined() {
            parser.parser_error_at(f.l(6), "octave marks must precede duration");
        } else {
            parser.parser_error_at(f.l(6), "badly placed octave marks");
        }
        // Try sorting the quotes to where they likely belong
        if number::is_number(v4) {
            v4 = number::add(v4, f.v(6))?;
        } else {
            v1 = pitch(v1)?.transposed(Pitch::new(to_i32(f.v(6)), 0, Rational::ZERO)).to_value();
        }
    }

    if !f.v(2).is_undefined()
        || !f.v(3).is_undefined()
        || number::is_number(v4)
        || !f.v(5).is_undefined()
        || f.v(7).is_true()
        || f.v(8).is_pair()
    {
        let n = if f.v(7).is_true() {
            make_music_with_input(parser, "RestEvent", f.loc)?
        } else {
            make_music_with_input(parser, "NoteEvent", f.loc)?
        };

        n.set("pitch", v1);
        if f.v(5).is_undefined() {
            n.set("duration", parser.default_duration.get().to_value());
        } else {
            n.set("duration", f.v(5));
        }

        if number::is_number(v4) {
            let q = to_i32(v4);
            n.set("absolute-octave", Value::int(i64::from(q) - 1));
        }

        if to_bool(f.v(3)) {
            n.set("cautionary", Value::TRUE);
        }
        if to_bool(f.v(2)) || to_bool(f.v(3)) {
            n.set("force-accidental", Value::TRUE);
        }
        if f.v(8).is_pair() {
            n.set("articulations", reverse(f.v(8))?);
        }
        return Ok(n.value());
    }
    // A mere pitch: the original $1, even if the quotes above were applied
    // to the copy (upstream's quirk).
    Ok(result)
}

/// 511 pitch_or_music: new_chord post_events
fn chord_or_pitch(parser: &LilyParser, f: &Frame) -> R {
    let mut v1 = f.v(1);
    if !parser.lex().is_chord_state() {
        parser.parser_error_at(f.l(1), "have to be in Chord mode for chords");
    }
    if f.v(2).is_pair() {
        if v1.downcast::<Pitch>().is_some() {
            v1 = make_chord_elements(f.l(1), v1, parser.default_duration.get().to_value(), Value::NIL)?;
        }

        let elts = append2(v1, reverse(f.v(2))?)?;

        make_syntax!(parser, "event-chord", f.l(1), elts)
    } else if v1.downcast::<Pitch>().is_none() {
        make_syntax!(parser, "event-chord", f.l(1), v1)
    } else {
        // A mere pitch drops through.
        Ok(f.v(1))
    }
}

/// 571 $@12, the mid-rule action of `markup_scm` after `embedded_scm`:
/// `$1` and `@1` of the enclosing rule are `f.v(0)` and `f.l(0)`.
fn markup_scm_backup(parser: &LilyParser, f: &mut Frame) -> R {
    let v1 = f.v(0);
    let l1 = f.l(0);
    if is_markup(v1)? {
        my_backup(parser, f, tok::MARKUP_IDENTIFIER, v1, l1);
    } else if is_markup_list(v1)? {
        my_backup(parser, f, tok::MARKUPLIST_IDENTIFIER, v1, l1);
    } else if v1 == Value::UNSPECIFIED {
        my_backup(parser, f, tok::MARKUPLIST_IDENTIFIER, Value::NIL, l1);
    } else {
        parser.parser_error_at(l1, "not a markup");
        my_backup(parser, f, tok::MARKUP_IDENTIFIER, Value::str(""), l1);
    }
    Ok(Value::UNSPECIFIED)
}

/// 589 markup_command_basic_arguments: EXPECT_SCM
///     markup_command_list_arguments '{' $@14 embedded_lilypond '}'
fn markup_lilypond_argument(parser: &LilyParser, f: &Frame) -> R {
    let mut result = Value::UNDEFINED;
    if apply(f.v(1), &[f.v(5)])?.is_false() {
        // The conversion to a note event needs the lexer to be still
        // in note state.
        let maybe_music = make_music_from_simple(parser, f.l(5), f.v(5))?;
        if as_music(maybe_music).is_some() && apply(f.v(1), &[maybe_music])?.is_true() {
            result = Value::cons(maybe_music, f.v(2));
            if let Some(dur) = f.v(5).downcast::<Duration>() {
                parser.default_duration.set(*dur);
            }
        }
    }
    if result.is_undefined() {
        result = check_scheme_arg(parser, f.l(5), bound(f.v(5)), f.v(2), f.v(1), None)?;
    }
    parser.lex().pop_state();
    Ok(result)
}

// ---- the rules -----------------------------------------------------------------

/// The value of `$$` for `rule`, or `None` if the rule has no action here.
fn action(parser: &LilyParser, rule: usize, f: &mut Frame) -> R<Option<Value>> {
    let value = match rule {
        // symbol: STRING
        395 => string_to_symbol(f.v(1))?,
        // symbol: SYMBOL
        396 => {
            if !is_regular_identifier(f.v(1), false) {
                parser.parser_error_at(f.l(1), "symbol expected");
            }
            string_to_symbol(f.v(1))?
        }
        // symbol: embedded_scm_bare
        397 => {
            // This is a bit of overkill but makes the same
            // routine responsible for all symbol interpretations.
            match try_string_variants(core_ref("symbol?"), f.v(1))? {
                Some(symbol) => symbol,
                None => {
                    parser.parser_error_at(f.l(1), "symbol expected");
                    // Generate a unique symbol in case it is used
                    // for an assignment or similar
                    make_uninterned("undefined")
                }
            }
        }
        // scalar: '-' bare_number
        402 => number::negate(f.v(2))?,
        // scalar: symbol_list_part_bare '.' property_path
        // scalar: symbol_list_part_bare ',' property_path
        404 | 405 => reverse_x(f.v(1), f.v(3))?,
        // event_chord: simple_element post_events
        406 => {
            // Let the rhythmic music iterator sort this mess out.
            if f.v(2).is_pair() {
                music(f.v(1))?.set("articulations", reverse(f.v(2))?);
            }
            f.v(1)
        }
        // event_chord: CHORD_REPETITION optional_notemode_duration post_events
        407 => make_syntax!(parser, "repetition-chord", f.loc, f.v(2), reverse(f.v(3))?)?,
        // event_chord: MULTI_MEASURE_REST optional_notemode_duration post_events
        408 => make_syntax!(parser, "multi-measure-rest", f.loc, f.v(2), reverse(f.v(3))?)?,
        // note_chord_element: chord_body optional_notemode_duration post_events
        411 => note_chord_element(parser, f)?,
        // chord_body: ANGLE_OPEN chord_body_elements ANGLE_CLOSE
        412 => make_syntax!(parser, "event-chord", f.loc, reverse_music_list(parser, f.loc, f.v(2), false, false)?)?,
        // chord_body: FIGURE_OPEN figure_list FIGURE_CLOSE
        413 => make_syntax!(parser, "event-chord", f.loc, reverse(f.v(2))?)?,
        // chord_body_elements: %empty
        414 => Value::NIL,
        // chord_body_elements: chord_body_elements chord_body_element
        415 => {
            if as_music(f.v(2)).is_some() {
                Value::cons(f.v(2), f.v(1))
            } else {
                f.v(1)
            }
        }
        // chord_body_element: pitch_or_tonic_pitch exclamations questions octave_check post_events
        416 => chord_body_note(parser, f)?,
        // chord_body_element: DRUM_PITCH post_events
        417 => {
            let n = make_music_with_input(parser, "NoteEvent", f.loc)?;
            n.set("drum-type", f.v(1));

            if f.v(2).is_pair() {
                let arts = reverse(f.v(2))?;
                n.set("articulations", arts);
            }
            n.value()
        }
        // chord_body_element: music_function_chord_body
        418 => chord_body_function(parser, f),
        // event_function_event: EVENT_FUNCTION function_arglist
        423 => make_syntax!(parser, "music-function", f.loc, f.v(1), f.v(2))?,
        // post_events: %empty
        424 => Value::NIL,
        // post_events: post_events post_event
        425 => post_event_cons(f.v(2), f.v(1)),
        // post_event_nofinger: direction_less_event
        426 => f.v(1),
        // post_event_nofinger: script_dir music_function_call
        427 => directed_function_call(parser, f)?,
        // post_event_nofinger: HYPHEN
        428 => lyric_post_event(parser, f, "HyphenEvent")?,
        // post_event_nofinger: EXTENDER
        429 => lyric_post_event(parser, f, "ExtenderEvent")?,
        // post_event_nofinger: script_dir direction_reqd_event
        // post_event_nofinger: script_dir direction_less_event
        430 | 431 => directed_event(parser, f),
        // post_event_nofinger: '^' fingering
        432 => directed_fingering(parser, f, UP)?,
        // post_event_nofinger: '_' fingering
        433 => directed_fingering(parser, f, DOWN)?,
        // post_event: '-' fingering
        435 => {
            music(f.v(2))?.set_spot(parser.lex().override_input(f.loc));
            f.v(2)
        }
        // string_number_event: E_UNSIGNED
        436 => {
            let s = make_music_with_input(parser, "StringNumberEvent", f.loc)?;
            s.set("string-number", f.v(1));
            s.value()
        }
        // direction_less_event: EVENT_IDENTIFIER
        438 => f.v(1),
        // direction_less_event: tremolo_type
        439 => {
            let a = make_music_with_input(parser, "TremoloEvent", f.loc)?;
            a.set("tremolo-type", f.v(1));
            a.value()
        }
        // direction_reqd_event: gen_text_def
        441 => f.v(1),
        // direction_reqd_event: script_abbreviation
        442 => script_abbreviation_event(parser, f)?,
        // octave_check: %empty
        443 => Value::NIL,
        // octave_check: '=' quotes
        444 => f.v(2),
        // quotes: %empty
        445 => Value::fixnum(0),
        // erroneous_quotes: quotes
        448 => {
            if f.v(1) == Value::fixnum(0) {
                Value::UNDEFINED
            } else {
                f.v(1)
            }
        }
        // sup_quotes: '\''
        449 => Value::int(1),
        // sup_quotes: sup_quotes '\''
        450 => number::add(f.v(1), Value::fixnum(1))?,
        // sub_quotes: ','
        451 => Value::int(-1),
        // sub_quotes: sub_quotes ','
        452 => number::sub(f.v(1), Value::fixnum(1))?,
        // steno_pitch: NOTENAME_PITCH quotes
        // steno_tonic_pitch: TONICNAME_PITCH quotes
        // pitch: PITCH_IDENTIFIER quotes
        453 | 454 | 456 => pitch_with_quotes(f)?,
        // gen_text_def: full_markup
        459 => text_script(parser, f, f.v(1))?,
        // gen_text_def: STRING
        460 => text_script(parser, f, make_simple_markup(f.v(1)))?,
        // gen_text_def: SYMBOL
        461 => {
            // Flag a warning? could be unintentional
            text_script(parser, f, make_simple_markup(f.v(1)))?
        }
        // gen_text_def: embedded_scm
        462 => {
            // Could be using this for every gen_text_def but for speed
            make_syntax!(parser, "create-script", f.l(1), f.v(1))?
        }
        // fingering: UNSIGNED
        463 => {
            let t = make_music_with_input(parser, "FingeringEvent", f.loc)?;
            t.set("digit", f.v(1));
            t.value()
        }
        // script_abbreviation: '^'
        464 => Value::str("Hat"),
        // script_abbreviation: '+'
        465 => Value::str("Plus"),
        // script_abbreviation: '-'
        466 => Value::str("Dash"),
        // script_abbreviation: '!'
        467 => Value::str("Bang"),
        // script_abbreviation: ANGLE_CLOSE
        468 => Value::str("Larger"),
        // script_abbreviation: '.'
        469 => Value::str("Dot"),
        // script_abbreviation: '_'
        470 => Value::str("Underscore"),
        // script_dir: '_'
        471 => Value::int(DOWN),
        // script_dir: '^'
        472 => Value::int(UP),
        // script_dir: '-'
        473 => Value::UNDEFINED,
        // maybe_notemode_duration: %empty
        474 => Value::UNDEFINED,
        // maybe_notemode_duration: duration
        475 => {
            parser.default_duration.set(*duration(f.v(1))?);
            f.v(1)
        }
        // optional_notemode_duration: maybe_notemode_duration
        476 => {
            if f.v(1).is_undefined() {
                parser.default_duration.get().to_value()
            } else {
                f.v(1)
            }
        }
        // steno_duration: UNSIGNED dots
        477 => match make_duration(f.v(1), to_i32(f.v(2)), None) {
            Some(d) => d,
            None => {
                parser.parser_error_at(f.l(1), "not a duration");
                Duration::default().to_value()
            }
        },
        // steno_duration: DURATION_IDENTIFIER dots
        478 => make_duration(f.v(1), to_i32(f.v(2)), None).unwrap_or(Value::UNDEFINED),
        // duration: steno_duration multipliers
        479 => make_duration(f.v(1), 0, bound(f.v(2))).unwrap_or(Value::UNDEFINED),
        // dots: %empty
        480 => Value::fixnum(0),
        // dots: dots '.'
        481 => number::add(f.v(1), Value::fixnum(1))?,
        // multipliers: %empty
        484 => Value::UNDEFINED,
        // multipliers: multipliers '*' UNSIGNED
        485 => {
            if !f.v(1).is_undefined() {
                number::mul(f.v(1), f.v(3))?
            } else {
                f.v(3)
            }
        }
        // multipliers: multipliers '*' FRACTION
        486 => {
            if !f.v(1).is_undefined() {
                number::mul(f.v(1), number::div(f.v(3).car()?, f.v(3).cdr()?)?)?
            } else {
                number::div(f.v(3).car()?, f.v(3).cdr()?)?
            }
        }
        // multipliers: multipliers '*' multiplier_scm
        487 => scheme_multiplier(parser, f)?,
        // tremolo_type: ':'
        488 => Value::int(i64::from(parser.default_tremolo_type.get())),
        // tremolo_type: ':' UNSIGNED
        489 => {
            if make_duration(f.v(2), 0, None).is_none() {
                parser.parser_error_at(f.l(2), "not a duration");
                Value::int(i64::from(parser.default_tremolo_type.get()))
            } else {
                parser.default_tremolo_type.set(to_i32(f.v(2)));
                f.v(2)
            }
        }
        // bass_number: embedded_scm_bare
        494 => {
            // as an integer, it needs to be non-negative, and otherwise
            // it needs to be suitable as a markup.
            let unusable = if is_integer(f.v(1)) { is_negative(f.v(1))? } else { !is_markup(f.v(1))? };
            if unusable {
                parser.parser_error_at(f.l(1), "bass number expected");
                Value::fixnum(0)
            } else {
                f.v(1)
            }
        }
        // bass_figure: FIGURE_SPACE
        495 => make_music_with_input(parser, "BassFigureEvent", f.loc)?.value(),
        // bass_figure: bass_number
        496 => {
            let bfr = make_music_with_input(parser, "BassFigureEvent", f.loc)?;

            if number::is_number(f.v(1)) {
                bfr.set("figure", f.v(1));
            } else if is_markup(f.v(1))? {
                bfr.set("text", f.v(1));
            }

            bfr.value()
        }
        // bass_figure: bass_figure ']'
        497 => {
            music(f.v(1))?.set("bracket-stop", Value::TRUE);
            f.v(1)
        }
        // bass_figure: bass_figure FIGURE_ALTERATION_EXPR
        498 => bass_figure_alteration(f)?,
        // bass_figure: bass_figure figured_bass_modification
        499 => {
            let m = music(f.v(1))?;
            m.set_property(f.v(2), Value::TRUE);
            f.v(1)
        }
        // figured_bass_modification: E_PLUS
        500 => sym!("augmented"),
        // figured_bass_modification: E_EXCLAMATION
        501 => sym!("no-continuation"),
        // figured_bass_modification: '/'
        502 => sym!("diminished"),
        // figured_bass_modification: E_BACKSLASH
        503 => sym!("augmented-slash"),
        // br_bass_figure: bass_figure
        504 => f.v(1),
        // br_bass_figure: '[' bass_figure
        505 => {
            music(f.v(2))?.set("bracket-start", Value::TRUE);
            f.v(2)
        }
        // figure_list: %empty
        506 => Value::NIL,
        // figure_list: figure_list br_bass_figure
        507 => Value::cons(f.v(2), f.v(1)),
        // optional_rest: %empty
        508 => Value::FALSE,
        // optional_rest: REST
        509 => Value::TRUE,
        // pitch_or_music: pitch exclamations questions octave_check
        //     maybe_notemode_duration erroneous_quotes optional_rest post_events
        510 => pitch_or_note(parser, f)?,
        // pitch_or_music: new_chord post_events
        511 => chord_or_pitch(parser, f)?,
        // simple_element: DRUM_PITCH optional_notemode_duration
        512 => {
            let n = make_music_with_input(parser, "NoteEvent", f.loc)?;
            n.set("duration", f.v(2));
            n.set("drum-type", f.v(1));

            n.value()
        }
        // simple_element: RESTNAME optional_notemode_duration
        513 => {
            let ev = if std_string(f.v(1))? == "s" {
                /* Space */
                make_music_with_input(parser, "SkipEvent", f.loc)?
            } else {
                make_music_with_input(parser, "RestEvent", f.loc)?
            };
            ev.set("duration", f.v(2));
            ev.value()
        }
        // lyric_element: full_markup
        514 => {
            if !parser.lex().is_lyric_state() {
                parser.parser_error_at(f.l(1), "markup outside of text script or \\lyricmode");
            }
            f.v(1)
        }
        // lyric_element: SYMBOL
        515 => {
            if !parser.lex().is_lyric_state() {
                parser.parser_error_at(f.l(1), &format!("not a note name: {}", std_string(f.v(1))?));
            }
            f.v(1)
        }
        // lyric_element: STRING
        516 => {
            if !parser.lex().is_lyric_state() {
                parser.parser_error_at(f.l(1), "string outside of text script or \\lyricmode");
            }
            f.v(1)
        }
        // lyric_element_music: lyric_element optional_notemode_duration post_events
        518 => {
            let result = make_syntax!(parser, "lyric-event", f.loc, f.v(1), f.v(2))?;
            if f.v(3).is_pair() {
                music(result)?.set("articulations", reverse(f.v(3))?);
            }
            result
        }
        // new_chord: steno_tonic_pitch maybe_notemode_duration
        519 => {
            if f.v(2).is_undefined() {
                f.v(1)
            } else {
                make_chord_elements(f.loc, f.v(1), f.v(2), Value::NIL)?
            }
        }
        // new_chord: steno_tonic_pitch optional_notemode_duration chord_separator chord_items
        520 => {
            let its = reverse(f.v(4))?;
            make_chord_elements(f.loc, f.v(1), f.v(2), Value::cons(f.v(3), its))?
        }
        // chord_items: %empty
        521 => Value::NIL,
        // chord_items: chord_items chord_item
        522 => Value::cons(f.v(2), f.v(1)), // $$ is $1 when read
        // chord_separator: CHORD_COLON
        523 => sym!("chord-colon"),
        // chord_separator: CHORD_CARET
        524 => sym!("chord-caret"),
        // chord_separator: CHORD_SLASH steno_tonic_pitch
        525 => Value::list(&[sym!("chord-slash"), f.v(2)]),
        // chord_separator: CHORD_BASS steno_tonic_pitch
        526 => Value::list(&[sym!("chord-bass"), f.v(2)]),
        // chord_item: chord_separator
        527 => f.v(1),
        // chord_item: step_numbers
        528 => reverse(f.v(1))?,
        // chord_item: CHORD_MODIFIER
        529 => f.v(1),
        // step_numbers: step_number
        530 => Value::cons(f.v(1), Value::NIL),
        // step_numbers: step_numbers '.' step_number
        531 => Value::cons(f.v(3), f.v(1)), // $$ is $1 when read
        // step_number: UNSIGNED
        532 => make_chord_step(f.v(1), Rational::from(0)),
        // step_number: UNSIGNED '+'
        533 => make_chord_step(f.v(1), sharp_alteration()),
        // step_number: UNSIGNED CHORD_MINUS
        534 => make_chord_step(f.v(1), flat_alteration()),
        // tempo_range: exact_unsigned_number
        535 => f.v(1),
        // tempo_range: exact_unsigned_number '-' exact_unsigned_number
        536 => Value::cons(f.v(1), f.v(3)),
        // number_expression: number_expression '+' number_term
        537 => number::add(f.v(1), f.v(3))?,
        // number_expression: number_expression '-' number_term
        538 => number::sub(f.v(1), f.v(3))?,
        // number_term: number_factor
        540 => f.v(1),
        // number_term: number_factor '*' number_factor
        541 => number::mul(f.v(1), f.v(3))?,
        // number_term: number_factor '/' number_factor
        542 => number::div(f.v(1), f.v(3))?,
        // number_factor: '-' number_factor
        543 => number::negate(f.v(2))?,
        // bare_number_common: REAL NUMBER_IDENTIFIER
        // bare_number: UNSIGNED NUMBER_IDENTIFIER
        547 | 550 => number::mul(f.v(1), f.v(2))?,
        // exact_unsigned_number: NUMBER_IDENTIFIER
        552 => {
            if !is_exact(f.v(1))? || is_negative(f.v(1))? {
                parser.parser_error_at(f.l(1), "not an exact unsigned number");
                Value::fixnum(0)
            } else {
                f.v(1)
            }
        }
        // exact_unsigned_number: embedded_scm
        553 => {
            if !number::is_number(f.v(1)) || !is_exact(f.v(1))? || is_negative(f.v(1))? {
                parser.parser_error_at(f.l(1), "not an exact unsigned number");
                Value::fixnum(0)
            } else {
                f.v(1)
            }
        }
        // unsigned_integer: NUMBER_IDENTIFIER
        // unsigned_integer: embedded_scm
        555 | 556 => {
            if !is_integer(f.v(1)) || is_negative(f.v(1))? {
                parser.parser_error_at(f.l(1), "not an unsigned integer");
                Value::fixnum(0)
            } else {
                f.v(1)
            }
        }
        // exclamations: %empty
        557 => Value::UNDEFINED,
        // exclamations: exclamations '!'
        558 => toggle(f),
        // questions: %empty
        559 => Value::UNDEFINED,
        // questions: questions '?'
        560 => toggle(f),
        // $@11: %empty (mid-rule action of full_markup_list after MARKUPLIST)
        561 => {
            parser.lex().push_markup_state();
            Value::UNSPECIFIED
        }
        // full_markup_list: MARKUPLIST $@11 markup_list
        562 => {
            parser.lex().pop_state();
            f.v(3)
        }
        // markup_mode: MARKUP
        563 => {
            parser.lex().push_markup_state();
            f.v(1)
        }
        // markup_mode_word: markup_mode markup_word
        // full_markup: markup_mode markup_top
        564 | 565 => {
            parser.lex().pop_state();
            f.v(2)
        }
        // full_markup: markup_mode_word
        566 => make_simple_markup(f.v(1)),
        // partial_markup: markup_mode markup_partial_function ETC
        567 => {
            let result = make_syntax!(parser, "partial-markup", f.l(2), f.v(2))?;
            parser.lex().pop_state();
            result
        }
        // markup_top: markup_list
        568 => Value::list(&[lily!("line-markup"), f.v(1)]),
        // markup_top: markup_head_1_list simple_markup
        569 => composed_markup(parser, f)?,
        // markup_top: simple_markup_noword
        570 => f.v(1),
        // $@12: %empty (mid-rule action of markup_scm after embedded_scm)
        571 => markup_scm_backup(parser, f)?,
        // markup_list: markup_composed_list
        573 => f.v(1),
        // markup_uncomposed_list: markup_braced_list
        575 => f.v(1),
        // markup_uncomposed_list: markup_command_list
        576 => Value::list(&[f.v(1)]),
        // markup_uncomposed_list: markup_scm MARKUPLIST_IDENTIFIER
        577 => f.v(2),
        // $@13: %empty (mid-rule action of markup_uncomposed_list after SCORELINES)
        578 => {
            parser.lex().push_note_state();
            Value::UNSPECIFIED
        }
        // markup_uncomposed_list: SCORELINES $@13 '{' score_body '}'
        579 => {
            markup_score(parser, f)?;
            let result = Value::list(&[Value::list(&[lily!("score-lines-markup-list"), f.v(4)])]);
            parser.lex().pop_state();
            result
        }
        // markup_composed_list: markup_head_1_list markup_uncomposed_list
        580 => make_syntax!(parser, "composed-markup-list", f.l(2), f.v(1), f.v(2))?,
        // markup_braced_list: '{' markup_braced_list_body '}'
        581 => reverse(f.v(2))?,
        // markup_braced_list_body: %empty
        582 => Value::NIL,
        // markup_braced_list_body: markup_braced_list_body markup
        583 => Value::cons(f.v(2), f.v(1)),
        // markup_braced_list_body: markup_braced_list_body markup_list
        584 => apply(core_ref("append-reverse"), &[f.v(2), f.v(1)])?,
        // markup_command_list: MARKUP_LIST_FUNCTION markup_command_list_arguments
        585 => Value::cons(f.v(1), reverse(f.v(2))?),
        // markup_command_basic_arguments: EXPECT_MARKUP_LIST markup_command_list_arguments markup_list
        586 => Value::cons(f.v(3), f.v(2)),
        // markup_command_basic_arguments: EXPECT_SCM markup_command_list_arguments embedded_scm
        // markup_command_basic_arguments: EXPECT_SCM markup_command_list_arguments mode_changed_music
        // markup_command_basic_arguments: EXPECT_SCM markup_command_list_arguments MUSIC_IDENTIFIER
        // markup_command_basic_arguments: EXPECT_SCM markup_command_list_arguments STRING
        587 | 590 | 591 | 592 => check_scheme_arg(parser, f.l(3), bound(f.v(3)), f.v(2), f.v(1), None)?,
        // $@14: %empty (mid-rule action of markup_command_basic_arguments
        // after EXPECT_SCM markup_command_list_arguments '{')
        588 => {
            parser.lex().push_note_state();
            Value::UNSPECIFIED
        }
        // markup_command_basic_arguments: EXPECT_SCM markup_command_list_arguments '{' $@14 embedded_lilypond '}'
        589 => markup_lilypond_argument(parser, f)?,
        // markup_command_basic_arguments: EXPECT_NO_MORE_ARGS
        593 => Value::NIL,
        // markup_command_list_arguments: markup_command_basic_arguments
        594 => f.v(1),
        // markup_command_list_arguments: EXPECT_MARKUP markup_command_list_arguments markup
        595 => Value::cons(f.v(3), f.v(2)),
        // markup_partial_function: MARKUP_FUNCTION markup_arglist_partial
        596 => Value::list(&[Value::cons(f.v(1), reverse(f.v(2))?)]),
        // markup_partial_function: markup_head_1_list MARKUP_FUNCTION markup_arglist_partial
        597 => Value::cons(Value::cons(f.v(2), reverse(f.v(3))?), f.v(1)),
        // markup_arglist_partial: EXPECT_MARKUP markup_arglist_partial
        // markup_arglist_partial: EXPECT_MARKUP_LIST markup_arglist_partial
        // markup_arglist_partial: EXPECT_SCM markup_arglist_partial
        // markup_arglist_partial: EXPECT_MARKUP markup_command_list_arguments
        // markup_arglist_partial: EXPECT_MARKUP_LIST markup_command_list_arguments
        // markup_arglist_partial: EXPECT_SCM markup_command_list_arguments
        598..=603 => f.v(2),
        // markup_head_1_item: MARKUP_FUNCTION EXPECT_MARKUP markup_command_list_arguments
        604 => Value::cons(f.v(1), reverse(f.v(3))?),
        // markup_head_1_list: markup_head_1_item
        605 => Value::list(&[f.v(1)]),
        // markup_head_1_list: markup_head_1_list markup_head_1_item
        606 => Value::cons(f.v(2), f.v(1)),
        // simple_markup: markup_word
        609 => make_simple_markup(f.v(1)),
        // $@15: %empty (mid-rule action of simple_markup_noword after SCORE)
        611 => {
            parser.lex().push_note_state();
            Value::UNSPECIFIED
        }
        // simple_markup_noword: SCORE $@15 '{' score_body '}'
        612 => {
            markup_score(parser, f)?;
            let result = Value::list(&[lily!("score-markup"), f.v(4)]);
            parser.lex().pop_state();
            result
        }
        // simple_markup_noword: MARKUP_FUNCTION markup_command_basic_arguments
        613 => Value::cons(f.v(1), reverse(f.v(2))?),
        // simple_markup_noword: markup_scm MARKUP_IDENTIFIER
        614 => f.v(2),
        // markup: markup_head_1_list simple_markup
        615 => composed_markup(parser, f)?,
        // markup: simple_markup
        616 => f.v(1),
        // Rules with the default action, and rules of other files.
        _ => return Ok(None),
    };
    Ok(Some(value))
}
