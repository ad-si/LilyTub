//! Diagnostics: log levels and the message functions (flower/warn.cc,
//! lily/warn-scheme.cc).

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::io::Write;

use lilytub_scheme::{R, Value, format, prim};

use crate::scm::{assert_type, type_error};

pub const LOG_NONE: u32 = 0;
pub const LOG_ERROR: u32 = 1 << 0;
pub const LOG_WARN: u32 = 1 << 1;
/// Basic progress: input file names and the success message.
pub const LOG_BASIC: u32 = 1 << 2;
pub const LOG_PROGRESS: u32 = 1 << 3;
pub const LOG_INFO: u32 = 1 << 4;
pub const LOG_DEBUG: u32 = 1 << 8;

pub const LOGLEVEL_NONE: u32 = LOG_NONE;
pub const LOGLEVEL_ERROR: u32 = LOG_ERROR;
pub const LOGLEVEL_WARN: u32 = LOGLEVEL_ERROR | LOG_WARN;
pub const LOGLEVEL_BASIC: u32 = LOGLEVEL_WARN | LOG_BASIC;
pub const LOGLEVEL_PROGRESS: u32 = LOGLEVEL_BASIC | LOG_PROGRESS;
pub const LOGLEVEL_INFO: u32 = LOGLEVEL_PROGRESS | LOG_INFO;
pub const LOGLEVEL_DEBUG: u32 = LOGLEVEL_INFO | LOG_DEBUG;

thread_local! {
    static LOGLEVEL: Cell<u32> = const { Cell::new(LOGLEVEL_INFO) };
    static WARNING_AS_ERROR: Cell<bool> = const { Cell::new(false) };
    static EXPECTED_WARNINGS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static LOGGED_DEPRECATIONS: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    /// Whether the last message ended with a newline.
    static MESSAGE_NEWLINE: Cell<bool> = const { Cell::new(true) };
    static EXIT_DEFERRALS: Cell<u32> = const { Cell::new(0) };
    static EXIT_DEFERRED: Cell<bool> = const { Cell::new(false) };
}

pub fn is_loglevel(level: u32) -> bool {
    LOGLEVEL.with(Cell::get) & level != 0
}

pub fn set_loglevel(level: u32) {
    LOGLEVEL.with(|l| l.set(level));
    debug_output(&format!("Log level set to {level}\n"), true, "");
}

/// Sets the log level from its name (which may be abbreviated) or number.
pub fn set_loglevel_by_name(level: &str) {
    let level = level.to_lowercase();
    let value = if level.starts_with("debug") {
        LOGLEVEL_DEBUG
    } else if level.starts_with("info") {
        LOGLEVEL_INFO
    } else if level.starts_with("prog") {
        LOGLEVEL_PROGRESS
    } else if level.starts_with("basic") {
        LOGLEVEL_BASIC
    } else if level.starts_with("warn") {
        LOGLEVEL_WARN
    } else if level.starts_with("err") {
        LOGLEVEL_ERROR
    } else if level.starts_with("none") {
        LOGLEVEL_NONE
    } else if let Ok(n) = level.parse::<u32>() {
        n
    } else {
        non_fatal_error(&format!("unknown log level `{level}', using default (INFO)"), "");
        LOGLEVEL_INFO
    };
    set_loglevel(value);
}

pub fn set_warning_as_error(on: bool) {
    WARNING_AS_ERROR.with(|w| w.set(on));
}

/// Registers a warning that is expected and should be suppressed once.
pub fn expect_warning(msg: &str) {
    EXPECTED_WARNINGS.with(|e| e.borrow_mut().push(msg.to_owned()));
}

pub fn check_expected_warnings() {
    let pending = EXPECTED_WARNINGS.with(|e| std::mem::take(&mut *e.borrow_mut()));
    if !pending.is_empty() {
        let mut msg = format!("{} expected warning(s) not encountered: ", pending.len());
        for w in &pending {
            msg.push_str("\n        ");
            msg.push_str(w);
        }
        warning(&msg, "");
    }
}

fn is_expected(s: &str) -> bool {
    EXPECTED_WARNINGS.with(|e| {
        let mut expected = e.borrow_mut();
        match expected.iter().position(|w| s.starts_with(w.as_str())) {
            Some(i) => {
                expected.remove(i);
                true
            }
            None => false,
        }
    })
}

/// Prints a message if the log level allows it.  With `newline`, the
/// message starts on a fresh line.
pub fn print_message(level: u32, location: &str, s: &str, newline: bool) {
    if !is_loglevel(level) {
        return;
    }
    lilytub_scheme::port::flush_std();
    let mut err = std::io::stderr().lock();
    if newline && !MESSAGE_NEWLINE.with(Cell::get) {
        let _ = err.write_all(b"\n");
    }
    let text = if location.is_empty() { s.to_owned() } else { format!("{location}: {s}") };
    let _ = err.write_all(text.as_bytes());
    let _ = err.flush();
    if !text.is_empty() {
        MESSAGE_NEWLINE.with(|m| m.set(text.ends_with('\n')));
    }
}

/// While an instance lives, errors raised because of `-dwarning-as-error`
/// are collected, and the process exits when the last instance is dropped.
pub struct WarningAsErrorExitDeferrer;

impl WarningAsErrorExitDeferrer {
    #[allow(clippy::new_without_default)]
    pub fn new() -> WarningAsErrorExitDeferrer {
        EXIT_DEFERRALS.with(|d| d.set(d.get() + 1));
        WarningAsErrorExitDeferrer
    }
}

impl Drop for WarningAsErrorExitDeferrer {
    fn drop(&mut self) {
        if EXIT_DEFERRED.with(Cell::get) {
            lilytub_scheme::port::flush_all();
            std::process::exit(1);
        }
        EXIT_DEFERRALS.with(|d| d.set(d.get() - 1));
    }
}

/// `_f ("PREFIX: %s", s) + "\n"`: upstream formats into a buffer of 1024
/// bytes, which cuts long messages (e.g. ones quoting a long input line)
/// short.
fn prefixed(prefix: &str, s: &str) -> String {
    const STRING_BUFFER_LEN: usize = 1024;
    let mut text = format!("{prefix}: {s}");
    if text.len() >= STRING_BUFFER_LEN {
        // Upstream cuts at the byte; a character is not split here.
        let mut end = STRING_BUFFER_LEN - 1;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text.push('\n');
    text
}

fn print_error(s: &str, location: &str) {
    print_message(LOG_ERROR, location, &prefixed("fatal error", s), true);
}

fn deferrable_error(s: &str, location: &str) {
    if EXIT_DEFERRALS.with(Cell::get) == 0 {
        error(s, location);
    }
    EXIT_DEFERRED.with(|d| d.set(true));
    print_error(s, location);
}

/// Reports a fatal error and terminates the process.
pub fn error(s: &str, location: &str) -> ! {
    print_error(s, location);
    lilytub_scheme::port::flush_all();
    std::process::exit(1)
}

/// Reports a severe internal problem without exiting.
pub fn programming_error(s: &str, location: &str) {
    if is_expected(s) {
        print_message(LOG_DEBUG, location, &prefixed("suppressed programming error", s), true);
    } else if WARNING_AS_ERROR.with(Cell::get) {
        deferrable_error(s, location);
    } else {
        print_message(LOG_ERROR, location, &prefixed("programming error", s), true);
        print_message(LOG_ERROR, location, "continuing, cross fingers\n", true);
    }
}

pub fn non_fatal_error(s: &str, location: &str) {
    if is_expected(s) {
        print_message(LOG_DEBUG, location, &prefixed("suppressed error", s), true);
    } else if WARNING_AS_ERROR.with(Cell::get) {
        deferrable_error(s, location);
    } else {
        print_message(LOG_ERROR, location, &prefixed("error", s), true);
    }
}

pub fn warning(s: &str, location: &str) {
    if is_expected(s) {
        print_message(LOG_DEBUG, location, &prefixed("suppressed warning", s), true);
    } else if WARNING_AS_ERROR.with(Cell::get) {
        deferrable_error(s, location);
    } else {
        print_message(LOG_WARN, location, &prefixed("warning", s), true);
    }
}

/// Warns once per process for each distinct message; returns whether the
/// warning was logged.
pub fn deprecation_warning(s: &str, location: &str) -> bool {
    let first = LOGGED_DEPRECATIONS.with(|l| l.borrow_mut().insert(s.to_owned()));
    if first {
        warning(s, location);
    }
    first
}

pub fn basic_progress(s: &str, location: &str) {
    print_message(LOG_BASIC, location, &format!("{s}\n"), true);
}

pub fn progress_indication(s: &str, newline: bool, location: &str) {
    print_message(LOG_PROGRESS, location, s, newline);
}

pub fn message(s: &str, newline: bool, location: &str) {
    print_message(LOG_INFO, location, s, newline);
}

pub fn debug_output(s: &str, newline: bool, location: &str) {
    print_message(LOG_DEBUG, location, s, newline);
}

/// `(simple-format #f str rest ...)` for the message procedures.
fn formatted(subr: &str, a: &[Value], at: usize) -> R<String> {
    let Some(fmt) = a[at].as_string() else { return type_error(subr, at + 1, a[at], "string") };
    format::simple_format_string(&fmt, &a[at + 1..])
}

/// Converts printf placeholders in a C++ message to `format` placeholders.
fn translate_cpp_warning(s: &str) -> String {
    let mut result = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '~' => result.push_str("~~"),
            '%' => match chars.peek() {
                Some('%') => {
                    result.push('%');
                    chars.next();
                }
                Some('s' | 'd') => {
                    result.push_str("~a");
                    chars.next();
                }
                _ => result.push('~'),
            },
            c => result.push(c),
        }
    }
    result
}

pub(crate) fn init() {
    prim!("ly:error", 1, 0, true, |a| error(&formatted("ly_error", a, 0)?, ""));
    prim!("ly:non-fatal-error", 1, 0, true, |a| {
        non_fatal_error(&formatted("ly_non_fatal_error", a, 0)?, "");
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:programming-error", 1, 0, true, |a| {
        programming_error(&formatted("ly_programming_error", a, 0)?, "");
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:warning", 1, 0, true, |a| {
        warning(&formatted("ly_warning", a, 0)?, "");
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:deprecation-warning", 1, 0, true, |a| {
        Ok(Value::bool(deprecation_warning(&formatted("ly_deprecation_warning", a, 0)?, "")))
    });
    prim!("ly:progress", 1, 0, true, |a| {
        // Calls to ly:progress should in general not start a new line.
        progress_indication(&formatted("ly_progress", a, 0)?, false, "");
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:basic-progress", 1, 0, true, |a| {
        basic_progress(&formatted("ly_basic_progress", a, 0)?, "");
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:message", 1, 0, true, |a| {
        message(&formatted("ly_message", a, 0)?, true, "");
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:debug", 1, 0, true, |a| {
        debug_output(&formatted("ly_debug", a, 0)?, true, "");
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:warning-located", 2, 0, true, |a| {
        let Some(location) = a[0].as_string() else { return type_error("ly_warning_located", 1, a[0], "string") };
        warning(&formatted("ly_warning_located", a, 1)?, &location);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:expect-warning", 1, 0, true, |a| {
        expect_warning(&formatted("ly_expect_warning", a, 0)?);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:check-expected-warnings", 0, 0, false, |_| {
        check_expected_warnings();
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:translate-cpp-warning-scheme", 1, 0, false, |a| {
        assert_type(a[0].is_string(), "ly_translate_cpp_warning_scheme", 1, a[0], "string")?;
        Ok(Value::string(translate_cpp_warning(&a[0].as_string().unwrap_or_default())))
    });
}

#[cfg(test)]
mod tests {
    use super::translate_cpp_warning;

    #[test]
    fn printf_placeholders() {
        assert_eq!(translate_cpp_warning("can't find %s (%d%%) ~"), "can't find ~a (~a%) ~~");
    }
}
