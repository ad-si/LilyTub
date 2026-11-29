//! Program options settable with `-d` or `ly:set-option`
//! (lily/program-option-scheme.cc).

use std::cell::{Cell, RefCell};

use lilytub_scheme::hashtable::{self, Mode};
use lilytub_scheme::prims::control::{object_property, set_object_property};
use lilytub_scheme::value::Keyword;
use lilytub_scheme::{R, Value, apply, equal, intern, module, port, prim, sym, write_string};

use crate::scm::{assert_type, to_bool};
use crate::warn;

thread_local! {
    static OPTIONS: Cell<Option<Value>> = const { Cell::new(None) };
    /// `-dKEY=VALUE` settings from the command line, in order.
    static COMMAND_LINE_OPTIONS: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
    /// Scheme code given with `-e`.
    static COMMAND_LINE_CODE: RefCell<String> = const { RefCell::new(String::new()) };
    static DATADIR: RefCell<String> = const { RefCell::new(String::new()) };

    pub static DEBUG_SKYLINES: Cell<bool> = const { Cell::new(false) };
    pub static DEBUG_PROPERTY_CALLBACKS: Cell<bool> = const { Cell::new(false) };
    pub static DEBUG_PAGE_BREAKING_SCORING: Cell<bool> = const { Cell::new(false) };
    pub static MUSIC_STRINGS_TO_PATHS: Cell<bool> = const { Cell::new(false) };
    pub static RELATIVE_INCLUDES: Cell<bool> = const { Cell::new(false) };
    pub static PROFILE_PROPERTY_ACCESSES: Cell<bool> = const { Cell::new(false) };
    /// Crash if a grob property is given a value of the wrong type.
    pub static DO_INTERNAL_TYPE_CHECKING: Cell<bool> = const { Cell::new(false) };
    pub static STRICT_INFINITY_CHECKING: Cell<bool> = const { Cell::new(false) };
    pub static PARSE_PROTECT: Cell<bool> = const { Cell::new(true) };
    pub static PARSED_OBJECTS_SHOULD_BE_DEAD: Cell<bool> = const { Cell::new(false) };
}

pub fn set_command_line_options(options: Vec<(String, String)>) {
    COMMAND_LINE_OPTIONS.with(|o| *o.borrow_mut() = options);
}

pub fn set_command_line_code(code: String) {
    COMMAND_LINE_CODE.with(|c| *c.borrow_mut() = code);
}

pub fn set_datadir(dir: &str) {
    DATADIR.with(|d| *d.borrow_mut() = dir.to_owned());
}

pub fn datadir() -> String {
    DATADIR.with(|d| d.borrow().clone())
}

fn option_table() -> Value {
    OPTIONS.with(|o| match o.get() {
        Some(t) => t,
        None => {
            let t = hashtable::make_table();
            o.set(Some(t));
            t
        }
    })
}

/// Value of a program option, as `ly:get-option` returns it.
pub fn get_option(name: &str) -> Value {
    get_option_sym(intern(name))
}

fn is_internal_option(sym: Value) -> bool {
    object_property(sym, sym!("program-option-internal?")).is_true()
}

fn is_accumulative_option(sym: Value) -> bool {
    object_property(sym, sym!("program-option-accumulative?")).is_true()
}

fn get_option_sym(var: Value) -> Value {
    let ret = hashtable::table_ref(option_table(), var, Mode::Eq).unwrap_or(Value::FALSE);
    // Accumulative options are stored in reverse.
    if is_accumulative_option(var) {
        let mut items = ret.list_to_vec().unwrap_or_default();
        items.reverse();
        return Value::list(&items);
    }
    ret
}

fn internal_set_option(var: Value, val: Value) {
    let name = var.symbol_name().unwrap_or("");
    let flag = to_bool(val);
    let flag_value = Value::bool(flag);
    let mut val = val;
    let mut set = |cell: &'static std::thread::LocalKey<Cell<bool>>| {
        cell.with(|c| c.set(flag));
        val = flag_value;
    };
    match name {
        "profile-property-accesses" => set(&PROFILE_PROPERTY_ACCESSES),
        "protected-scheme-parsing" => set(&PARSE_PROTECT),
        "check-internal-types" => set(&DO_INTERNAL_TYPE_CHECKING),
        "debug-gc-assert-parsed-dead" => set(&PARSED_OBJECTS_SHOULD_BE_DEAD),
        "strict-infinity-checking" => set(&STRICT_INFINITY_CHECKING),
        "debug-skylines" => set(&DEBUG_SKYLINES),
        "debug-property-callbacks" => set(&DEBUG_PROPERTY_CALLBACKS),
        "debug-page-breaking-scoring" => set(&DEBUG_PAGE_BREAKING_SCORING),
        "relative-includes" => set(&RELATIVE_INCLUDES),
        "music-strings-to-paths" => set(&MUSIC_STRINGS_TO_PATHS),
        "warning-as-error" => {
            warn::set_warning_as_error(flag);
            val = flag_value;
        }
        // The input value is ignored.
        "datadir" => val = Value::string(datadir()),
        _ => {}
    }
    hashtable::table_set(option_table(), var, val, Mode::Eq);
}

/// Checks `val` against the option's declared type, warning on mismatch.
fn check_value_type(key: Value, val: Value) -> R<bool> {
    let ty = object_property(key, sym!("program-option-type"));
    if ty.is_procedure() {
        if apply(ty, &[val])?.is_false() {
            warn::warning(&format!("ignoring option -d{}=\"{}\": value has wrong type", write_string(key), write_string(val)), "");
            return Ok(false);
        }
    } else if ty.is_list() && !ty.iter().any(|candidate| equal(candidate, val)) {
        warn::warning(
            &format!(
                "ignoring option -d{}=\"{}\":\n  invalid value; possible values are {}",
                write_string(key),
                write_string(val),
                write_string(ty)
            ),
            "",
        );
        return Ok(false);
    }
    Ok(true)
}

const HELP_INDENT: usize = 30;
const INDENT: usize = 2;
const SEPARATION: usize = 5;

fn help_string(options: &[(Value, Value)]) -> R<String> {
    let mut opts = Vec::new();
    let scm_to_string = module::module_ref(crate::scm::lily_module(), intern("scm->string"));
    for &(sym, val) in options {
        // Skip unknown Scheme options given on the command line.
        if object_property(sym, sym!("program-option-type")).is_false() {
            continue;
        }
        let shown = match scm_to_string {
            Some(f) => lilytub_scheme::display_string(apply(f, &[val])?),
            None => write_string(val),
        };
        let mut spec = format!("{}{} ({})", " ".repeat(INDENT), sym.symbol_name().unwrap_or(""), shown);
        if spec.chars().count() + SEPARATION > HELP_INDENT {
            spec.push('\n');
            spec.push_str(&" ".repeat(HELP_INDENT));
        } else {
            spec.push_str(&" ".repeat(HELP_INDENT - spec.chars().count()));
        }
        let help = object_property(sym, sym!("program-option-documentation")).as_string().unwrap_or_default();
        let help = help.replace('\n', &format!("\n{}", " ".repeat(HELP_INDENT)));
        opts.push(format!("{spec}{help}\n"));
    }
    opts.sort();
    Ok(format!("Options supported by `ly:set-option':\n\n{}", opts.concat()))
}

fn keyword_is(v: Value, name: &str) -> bool {
    v.get::<Keyword>().and_then(|k| k.symbol.symbol_name()) == Some(name)
}

pub(crate) fn init() {
    prim!("ly:option-usage", 0, 2, false, |a| {
        let internal = a.get(1).is_some_and(|v| !v.is_undefined() && v.is_true());
        let entries: Vec<(Value, Value)> = hashtable::as_table(option_table())
            .expect("option table")
            .entries()
            .into_iter()
            .filter(|(k, _)| is_internal_option(*k) == internal)
            .collect();
        let text = help_string(&entries)?;
        let target = match a.first() {
            Some(p) if port::as_port(*p).is_some() => *p,
            _ => port::current_output_port(),
        };
        let out = port::as_port(target).expect("port");
        out.write_str(&text)?;
        out.write_str("\n")?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:add-option", 3, 0, true, |a| {
        const SUBR: &str = "ly_add_option";
        let (sym, val, description) = (a[0], a[1], a[2]);
        assert_type(sym.is_symbol(), SUBR, 1, sym, "symbol")?;
        assert_type(description.is_string(), SUBR, 3, description, "string")?;
        let mut internal = Value::FALSE;
        let mut accumulative = Value::FALSE;
        let mut ty: Option<Value> = None;
        let rest = &a[3..];
        let mut i = 0;
        while i + 1 < rest.len() {
            if keyword_is(rest[i], "type") {
                ty = Some(rest[i + 1]);
            } else if keyword_is(rest[i], "internal?") {
                internal = rest[i + 1];
            } else if keyword_is(rest[i], "accumulative?") {
                accumulative = rest[i + 1];
            }
            i += 2;
        }
        let type_key = sym!("program-option-type");
        match ty {
            None => set_object_property(sym, type_key, module::core_ref("boolean?")),
            Some(t) if t == sym!("string") || t == sym!("string-or-boolean") || t == sym!("string-or-false") => {
                set_object_property(sym, type_key, t);
            }
            Some(t) => {
                if !t.is_procedure() && !t.is_list() {
                    warn::programming_error("invalid #:type argument", "");
                    return Ok(Value::UNSPECIFIED);
                }
                // LilyTub extension: the krilla backend (`-dbackend=krilla`).
                #[cfg(not(target_family = "wasm"))]
                let t = if sym == sym!("backend") && t.is_list() {
                    let mut values = t.list_to_vec().unwrap_or_default();
                    values.push(sym!("krilla"));
                    Value::list(&values)
                } else {
                    t
                };
                set_object_property(sym, type_key, t);
            }
        }
        if internal.is_true() {
            set_object_property(sym, sym!("program-option-internal?"), Value::TRUE);
        }
        if accumulative.is_true() {
            set_object_property(sym, sym!("program-option-accumulative?"), Value::TRUE);
        }
        internal_set_option(sym, val);
        set_object_property(sym, sym!("program-option-documentation"), description);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:set-option", 1, 1, false, |a| {
        let mut var = a[0];
        assert_type(var.is_symbol(), "ly_set_option", 1, var, "symbol")?;
        let mut val = a.get(1).copied().filter(|v| !v.is_undefined()).unwrap_or(Value::TRUE);
        let mut name = var.symbol_name().unwrap_or("").to_owned();
        if let Some(positive) = name.strip_prefix("no-") {
            name = positive.to_owned();
            var = intern(&name);
            val = Value::bool(!to_bool(val));
        }
        if is_accumulative_option(var) {
            warn::warning(&format!("option {name} is accumulative; use ly:append-to-option instead of ly:set-option"), "");
            return Ok(Value::UNSPECIFIED);
        }
        if hashtable::table_ref(option_table(), var, Mode::Eq).is_none() {
            warn::warning(&format!("no such program option: {name}"), "");
        }
        if check_value_type(var, val)? {
            internal_set_option(var, val);
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:append-to-option", 2, 0, false, |a| {
        let (var, val) = (a[0], a[1]);
        assert_type(var.is_symbol(), "ly_append_to_option", 1, var, "symbol")?;
        let name = var.symbol_name().unwrap_or("");
        let Some(current) = hashtable::table_ref(option_table(), var, Mode::Eq) else {
            warn::warning(&format!("no such program option: {name}"), "");
            return Ok(Value::UNSPECIFIED);
        };
        if !is_accumulative_option(var) {
            warn::warning(&format!("option {name} is not accumulative; use ly:set-option instead of ly:add-to-option"), "");
        }
        if check_value_type(var, val)? {
            hashtable::table_set(option_table(), var, Value::cons(val, current), Mode::Eq);
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:command-line-options", 0, 0, false, |_| {
        Ok(COMMAND_LINE_OPTIONS.with(|o| {
            let pairs: Vec<Value> = o.borrow().iter().map(|(k, v)| Value::cons(intern(k), Value::str(v))).collect();
            Value::list(&pairs)
        }))
    });
    prim!("ly:command-line-code", 0, 0, false, |_| Ok(COMMAND_LINE_CODE.with(|c| Value::str(&c.borrow()))));
    prim!("ly:verbose-output?", 0, 0, false, |_| Ok(Value::bool(warn::is_loglevel(warn::LOG_DEBUG))));
    prim!("ly:all-options", 0, 0, false, |_| {
        let entries = hashtable::as_table(option_table()).expect("option table").entries();
        Ok(Value::list(&entries.iter().map(|(k, v)| Value::cons(*k, *v)).collect::<Vec<_>>()))
    });
    prim!("ly:reset-options", 1, 0, false, |a| {
        for pair in a[0].iter() {
            let Some(p) = pair.as_pair() else { return crate::scm::type_error("ly_reset_options", 0, pair, "pair") };
            internal_set_option(p.car(), p.cdr());
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:get-option", 1, 0, false, |a| {
        assert_type(a[0].is_symbol(), "ly_get_option", 1, a[0], "symbol")?;
        Ok(get_option_sym(a[0]))
    });
}
