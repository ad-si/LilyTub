//! Markup interpretation and the text callbacks of grobs
//! (lily/text-interface.cc).

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use lilytub_scheme::prims::control::procedure_name;
use lilytub_scheme::{R, Value, apply, error, prim, sym, write_string};

use super::font_select::select_font;
use crate::general::chain_assoc_get;
use crate::grob::Grob;
use crate::layout::font_interface;
use crate::output_def::OutputDef;
use crate::scm::assert_smob;
use crate::stencil::Stencil;
use crate::{lily, program_option, warn};

thread_local! {
    // The replacement alist is set up in the layout block, so it is the
    // same across invocations and worth caching.
    static REPLACEMENT_CACHE: RefCell<BTreeMap<Vec<u8>, Value>> = const { RefCell::new(BTreeMap::new()) };
    static REPLACEMENT_MAX: Cell<usize> = const { Cell::new(0) };
    static REPLACEMENT_CACHE_ALIST_KEY: Cell<Value> = const { Cell::new(Value::UNDEFINED) };
    static MARKUP_DEPTH: Cell<usize> = const { Cell::new(0) };
}

fn populate_cache(alist: Value) {
    if alist == REPLACEMENT_CACHE_ALIST_KEY.with(Cell::get) {
        return;
    }
    REPLACEMENT_CACHE_ALIST_KEY.with(|k| k.set(alist));
    let mut max = 0;
    REPLACEMENT_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        cache.clear();
        for entry in alist.iter().filter_map(Value::as_pair) {
            let Some(orig) = entry.car().as_string() else { continue };
            if orig.is_empty() {
                continue;
            }
            // Of duplicate keys only the first counts.
            let len = orig.len();
            if let std::collections::btree_map::Entry::Vacant(slot) = cache.entry(orig.into_bytes()) {
                slot.insert(entry.cdr());
                max = max.max(len);
            }
        }
    });
    REPLACEMENT_MAX.with(|m| m.set(max));
}

/// `ly:perform-text-replacements`: a string transformer that applies the
/// `replacement-alist` of the property chain.  The result of a
/// replacement is not searched for further replacements.
fn perform_text_replacements(props: Value, input_string: Value) -> R {
    let text = input_string.as_string().unwrap_or_default();
    let str = text.as_bytes();
    let replacement_alist = chain_assoc_get(sym!("replacement-alist"), props, Value::NIL);
    if replacement_alist.is_nil() || str.is_empty() {
        return Ok(input_string);
    }
    populate_cache(replacement_alist);
    let replacement_max = REPLACEMENT_MAX.with(Cell::get);
    let piece = |from: usize, to: usize| Value::str(&String::from_utf8_lossy(&str[from..to]));

    let mut acc: Vec<Value> = Vec::new();
    let mut last_replacement_end = 0;
    let mut i = 0;
    while i < str.len() {
        // Replacements may follow each other directly.
        loop {
            // Don't match in mid-UTF-8.
            if str[i] & 0xc0 == 0x80 {
                break;
            }
            // The largest key not above the rest of the string: of
            // several keys that match, this is the longest.
            let tail = &str[i..(i + replacement_max).min(str.len())];
            let found = REPLACEMENT_CACHE.with(|cache| {
                cache
                    .borrow()
                    .range::<[u8], _>((std::ops::Bound::Unbounded, std::ops::Bound::Included(tail)))
                    .next_back()
                    .map(|(k, v)| (k.clone(), *v))
            });
            let Some((key, replacement)) = found else { break };
            if !str[i..].starts_with(&key) {
                break;
            }
            acc.push(piece(last_replacement_end, i));
            acc.push(replacement);
            i += key.len();
            last_replacement_end = i;
            if i >= str.len() {
                break;
            }
        }
        i += 1;
    }
    acc.push(piece(last_replacement_end, i.min(str.len())));
    apply(lily!("make-concat-markup"), &[Value::list(&acc)])
}

/// `Text_interface::interpret_string`.
pub fn interpret_string(layout: &'static OutputDef, props: Value, text: &str) -> R<Stencil> {
    // Hardwired rather than a string transformer, since there are errors
    // downstream if the string contains newlines.  Done on every
    // recursive call, so the result of a string transformer is treated
    // too.  Bytes of multibyte characters are left alone.
    let str: String =
        text.chars().map(|ch| if ch.is_ascii() && matches!(ch, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r') { ' ' } else { ch }).collect();

    let fm = select_font(layout, props)?;

    let transformers = chain_assoc_get(sym!("string-transformers"), props, Value::NIL);
    if transformers.is_pair() {
        // Transformers apply outermost to innermost.  Each yields a
        // markup, to which the remaining ones are applied.
        let mut inner: Vec<Value> = transformers.iter().collect();
        let outer_transformer = inner.pop().expect("non-empty list");
        let transformed = apply(outer_transformer, &[layout.value(), props, Value::str(&str)])?;
        let entry = Value::list(&[Value::cons(sym!("string-transformers"), Value::list(&inner))]);
        let props_no_outer_transform = Value::cons(entry, props);
        return interpret_markup(layout, props_no_outer_transform, transformed);
    }

    // Strings in a music font that pass through the text interface are
    // recognised by their font encoding.
    let encoding = chain_assoc_get(sym!("font-encoding"), props, Value::FALSE);
    let music_encodings = lily!("all-music-font-encodings");
    let features = chain_assoc_get(sym!("font-features"), props, Value::FALSE);

    // The entries of the font-features list are joined with commas for
    // the shaper.
    let mut features_str = String::new();
    if features.is_pair() {
        for feature in features.iter() {
            match feature.as_string() {
                Some(feature) => {
                    if !features_str.is_empty() {
                        features_str.push(',');
                    }
                    features_str.push_str(&feature);
                }
                None => return error::misc("interpret_string", "Found non-string in font-features list", &[]),
            }
        }
    } else if !features.is_false() {
        return error::misc("interpret_string", "Expecting a list for font-features value", &[]);
    }

    let is_music = music_encodings.iter().any(|e| e == encoding);
    fm.text_stencil(layout, &str, is_music, &features_str)
}

/// `Text_interface::interpret_markup`: converts a markup into a stencil.
pub fn interpret_markup(layout: &'static OutputDef, props: Value, markup: Value) -> R<Stencil> {
    if let Some(str) = markup.as_string() {
        return interpret_string(layout, props, &str);
    }
    if is_markup(markup)? {
        let pair = markup.as_pair().expect("markup is a pair");
        let (func, args) = (pair.car(), pair.cdr());

        // Check for non-terminating markups, e.g. recursive calls with
        // changing arguments.
        let opt_depth = program_option::get_option("max-markup-depth");
        let max_depth = opt_depth.as_fixnum().filter(|n| *n >= 0).map_or(1024, |n| n as usize);
        let depth = MARKUP_DEPTH.with(|d| {
            d.set(d.get() + 1);
            d.get()
        });
        if depth > max_depth {
            MARKUP_DEPTH.with(|d| d.set(d.get() - 1));
            let name = procedure_name(func).symbol_name().unwrap_or("").to_owned();
            warn::non_fatal_error(&format!("Markup depth exceeds maximal value of {max_depth}; Markup: {name}"), "");
            return Ok(Stencil::default());
        }
        let mut arguments = vec![layout.value(), props];
        arguments.extend(args.iter());
        let stil_scm = apply(func, &arguments);
        MARKUP_DEPTH.with(|d| d.set(d.get() - 1));
        return Ok(match stil_scm?.downcast::<Stencil>() {
            Some(stil) => *stil,
            None => {
                warn::programming_error("markup interpretation must yield stencil", "");
                Stencil::default()
            }
        });
    }
    warn::programming_error(&format!("Trying to interpret a non-markup object: {}", write_string(markup)), "");
    Ok(Stencil::default())
}

/// `Text_interface::print (SCM)`, the Scheme callback `ly:text-interface::print`.
pub fn print(grob: Value) -> R {
    let me = assert_smob::<Grob>("print", 1, grob, "Grob")?;
    Ok(print_grob(me)?.to_value())
}

/// `Text_interface::print (Grob *)`: the stencil of the `text` property.
pub fn print_grob(me: &'static Grob) -> R<Stencil> {
    let text = me.get_property(sym!("text"))?;
    // The text callback may have made the grob commit suicide.
    if !me.is_live() {
        return Ok(Stencil::default());
    }
    grob_interpret_markup(me, text)
}

/// `Text_interface::grob_interpret_markup (Grob *, SCM)`: interprets a
/// markup with the properties and the layout of a grob.
pub fn grob_interpret_markup(me: &'static Grob, markup: Value) -> R<Stencil> {
    let props = font_interface::text_font_alist_chain(me)?;
    // Upstream passes the layout on unchecked; it is dereferenced when a
    // font is selected.
    let Some(layout) = me.layout() else {
        return error::misc(
            "Text_interface::grob_interpret_markup",
            "grob ~a has no layout (it was not typeset in a system)",
            &[Value::string(me.name())],
        );
    };
    interpret_markup(layout, props, markup)
}

/// `Text_interface::is_markup`.
pub fn is_markup(x: Value) -> R<bool> {
    if x.is_string() {
        return Ok(true);
    }
    let Some(pair) = x.as_pair() else { return Ok(false) };
    Ok(apply(lily!("markup-command-signature"), &[pair.car()])?.is_true()
        && apply(lily!("markup-list-function?"), &[pair.car()])?.is_false())
}

/// `Text_interface::is_markup_list`.
pub fn is_markup_list(x: Value) -> R<bool> {
    Ok(apply(lily!("markup-list?"), &[x])?.is_true())
}

pub(crate) fn init() {
    prim!("ly:perform-text-replacements", 3, 0, false, |a| perform_text_replacements(a[1], a[2]));
    prim!("ly:text-interface::interpret-markup", 3, 0, false, |a| {
        let layout = assert_smob::<OutputDef>("interpret_markup", 1, a[0], "Output_def")?;
        Ok(interpret_markup(layout, a[1], a[2])?.to_value())
    });
    prim!("ly:text-interface::print", 1, 0, false, |a| print(a[0]));
    prim!("ly:text-interface::grob-interpret-markup", 2, 0, false, |a| {
        let me = assert_smob::<Grob>("grob_interpret_markup", 1, a[0], "Grob")?;
        Ok(grob_interpret_markup(me, a[1])?.to_value())
    });
}
