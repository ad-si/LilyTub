//! The LilyPond language parser (lily/lily-parser.cc,
//! lily/lily-parser-scheme.cc).
//!
//! The grammar is upstream's `parser.yy`, turned into LALR(1) tables at
//! build time (see `build.rs` and the `lilytub-lalr` crate).

use std::cell::{Cell, RefCell};

use lilytub_scheme::value::Keyword;
use lilytub_scheme::{Object, R, Value, display_string, error, prim, sym};

use crate::duration::Duration;
use crate::file_name::FileName;
use crate::input::Input;
use crate::scm::{assert_type, lily_fluid, to_i32, type_error, with_lily_fluid};
use crate::{file_path, program_option, warn};

pub mod actions;
pub mod actions_a;
pub mod actions_b;
pub mod actions_c;
pub mod driver;
pub mod lexer;
pub mod parse_scm;
pub mod support;

/// Parser tables generated from `grammar/lilypond.grammar`.
pub mod tables {
    include!(concat!(env!("OUT_DIR"), "/parser_tables.rs"));
}

use lexer::LilyLexer;
use tables::tok;

/// State of one parse.
pub struct LilyParser {
    lexer: Cell<Option<&'static LilyLexer>>,
    pub default_duration: Cell<Duration>,
    pub default_tremolo_type: Cell<i32>,
    pub output_basename: RefCell<String>,
    /// Pre-compiled closures for embedded Scheme, by byte offset.
    pub closures: Cell<Value>,
    pub error_level: Cell<i32>,
    this: Cell<Value>,
}

impl Object for LilyParser {
    fn type_name(&self) -> &'static str {
        "Lily_parser"
    }
    fn print(&self, out: &mut String, _write: bool) {
        match self.lexer.get() {
            Some(lexer) => out.push_str(&format!("#<Lily_parser {} >", display_string(lexer.value()))),
            None => out.push_str("#<Lily_parser (no lexer yet) >"),
        }
    }
}

pub fn parser_of(v: Value) -> Option<&'static LilyParser> {
    v.downcast::<LilyParser>()
}

struct Host<'a> {
    parser: &'a LilyParser,
    /// Result of a parse started with `EMBEDDED_LILY`.
    retval: Option<Value>,
}

impl driver::Host for Host<'_> {
    fn lex(&mut self) -> R<(u16, Value, Input)> {
        match self.parser.lexer() {
            Some(lexer) => lexer.lex(),
            None => Ok((tok::END_OF_FILE, Value::UNSPECIFIED, Input::default())),
        }
    }

    fn reduce(&mut self, rule: usize, frame: &mut driver::Frame) -> R<Value> {
        actions::reduce(self.parser, &mut self.retval, rule, frame)
    }

    fn syntax_error(&mut self, loc: &Input, message: &str) {
        self.parser.parser_error_at(*loc, message);
    }
}

impl LilyParser {
    fn alloc(parser: LilyParser) -> &'static LilyParser {
        let value = Value::foreign(parser);
        let parser = value.downcast::<LilyParser>().expect("parser");
        parser.this.set(value);
        parser
    }

    pub fn new() -> &'static LilyParser {
        let parser = LilyParser::alloc(LilyParser {
            lexer: Cell::new(None),
            default_duration: Cell::new(Duration::new(2, 0)),
            default_tremolo_type: Cell::new(8),
            output_basename: RefCell::new(String::new()),
            closures: Cell::new(Value::NIL),
            error_level: Cell::new(0),
            this: Cell::new(Value::FALSE),
        });
        parser.lexer.set(Some(LilyLexer::new(parser.value())));
        parser
    }

    /// A parser sharing the scopes of `self`, for parsing strings of
    /// LilyPond code embedded in Scheme.
    pub fn clone_parser(&self, closures: Value, location: Value) -> &'static LilyParser {
        let parser = LilyParser::alloc(LilyParser {
            lexer: Cell::new(None),
            default_duration: Cell::new(self.default_duration.get()),
            default_tremolo_type: Cell::new(self.default_tremolo_type.get()),
            output_basename: RefCell::new(self.output_basename.borrow().clone()),
            closures: Cell::new(closures),
            error_level: Cell::new(0),
            this: Cell::new(Value::FALSE),
        });
        if let Some(src) = self.lexer.get() {
            parser.lexer.set(Some(LilyLexer::new_from(src, parser.value(), location)));
        }
        parser
    }

    pub fn value(&self) -> Value {
        self.this.get()
    }

    pub fn lexer(&self) -> Option<&'static LilyLexer> {
        self.lexer.get()
    }

    /// The lexer; panics if the parser has been cleared.
    pub fn lex(&self) -> &'static LilyLexer {
        self.lexer.get().expect("parser has no lexer")
    }

    fn do_yyparse(&self) -> R<Option<Value>> {
        let mut host = Host { parser: self, retval: None };
        let result = with_lily_fluid("%parser", self.value(), || driver::parse(&mut host));
        result?;
        Ok(host.retval)
    }

    /// Processes one `.ly` file: first the init file, which reads the
    /// main input through `\maininput`.
    pub fn parse_file(&self, init: &str, name: &str, out_name: &str) -> R<()> {
        *self.output_basename.borrow_mut() = out_name.to_owned();
        let lexer = self.lex();
        *lexer.main_input_name.borrow_mut() = name.to_owned();
        lexer.new_input(init);
        let saved = lexer.set_current_scope();
        let mut result = Ok(());
        loop {
            if let Err(e) = self.do_yyparse() {
                result = Err(e);
                break;
            }
            if lexer.is_clean() {
                break;
            }
        }
        lilytub_scheme::module::set_current_module(saved);
        self.error_level.set(self.error_level.get() | lexer.error_level.get());
        self.clear();
        result
    }

    pub fn parse_string(&self, ly_code: &str) -> R<()> {
        let lexer = self.lex();
        *lexer.main_input_name.borrow_mut() = "<string>".to_owned();
        lexer.new_input_string("<string>", ly_code);
        let saved = lexer.set_current_scope();
        let result = self.do_yyparse();
        lilytub_scheme::module::set_current_module(saved);
        self.error_level.set(self.error_level.get() | lexer.error_level.get());
        result.map(|_| ())
    }

    /// Parses a string as an expression (the contents of `#{ ... #}`).
    pub fn parse_string_expression(&self, ly_code: &str, filename: &str, line: i32) -> R {
        let lexer = self.lex();
        *lexer.main_input_name.borrow_mut() = filename.to_owned();
        lexer.new_input_string(filename, ly_code);
        if line != 0
            && let Some(file) = lexer.source_file()
        {
            // Upstream passes a null position: the line becomes the offset.
            file.set_line(None, line as isize);
        }
        let saved = lexer.set_current_scope();
        lexer.push_extra_token(Input::default(), tok::EMBEDDED_LILY, Value::UNSPECIFIED);
        let result = self.do_yyparse();
        lilytub_scheme::module::set_current_module(saved);
        self.error_level.set(self.error_level.get() | lexer.error_level.get());
        Ok(result?.unwrap_or(Value::UNDEFINED))
    }

    pub fn include_string(&self, ly_code: &str) {
        self.lex().new_input_string("<included string>", ly_code);
    }

    pub fn clear(&self) {
        if let Some(lexer) = self.lexer.get() {
            while lexer.has_scope() {
                lexer.remove_scope();
            }
        }
        self.lexer.set(None);
    }

    pub fn parser_error(&self, s: &str) {
        match self.lexer.get() {
            Some(lexer) => lexer.here_input().non_fatal_error(s),
            None => warn::non_fatal_error(s, ""),
        }
        self.error_level.set(1);
    }

    pub fn parser_error_at(&self, i: Input, s: &str) {
        i.non_fatal_error(s);
        self.error_level.set(1);
    }
}

/// The parser currently running, from the `%parser` fluid.
pub fn current_parser() -> Option<&'static LilyParser> {
    parser_of(lily_fluid("%parser"))
}

fn fluid_parser(subr: &str) -> R<&'static LilyParser> {
    let v = lily_fluid("%parser");
    match parser_of(v) {
        Some(p) => Ok(p),
        None => type_error(subr, 0, v, "Lily_parser"),
    }
}

fn optional(a: &[Value], i: usize) -> Option<Value> {
    a.get(i).copied().filter(|v| !v.is_undefined())
}

fn parser_arg(subr: &str, a: &[Value], i: usize) -> R<&'static LilyParser> {
    let v = optional(a, i).unwrap_or_else(|| lily_fluid("%parser"));
    match parser_of(v) {
        Some(p) => Ok(p),
        None => type_error(subr, i + 1, v, "Lily_parser"),
    }
}

fn string_arg(subr: &str, pos: usize, v: Value) -> R<String> {
    match v.as_string() {
        Some(s) => Ok(s),
        None => type_error(subr, pos, v, "string"),
    }
}

const INPUT_EXTENSIONS: [&str; 2] = ["ly", ""];

/// Name of the output for an input file, without extension: `--output`
/// if given, else the input's name without extension and, unless
/// disabled, without directory.
fn output_file_name_for_input_file_name(file_name: &str) -> String {
    let output_name = crate::global::output_name();
    if !output_name.is_empty() {
        // Any directory part was handled in main.
        return FileName::new(&output_name).to_string();
    }
    let mut out = FileName::new(file_name);
    out.ext.clear();
    out.root.clear();
    if crate::scm::to_bool(program_option::get_option("strip-output-dir")) {
        out.dir.clear();
        out.is_absolute = false;
    }
    out.to_string()
}

pub(crate) fn init() {
    crate::smob_predicate!("ly:lily-parser?", LilyParser);
    crate::smob_predicate!("ly:lily-lexer?", LilyLexer);

    prim!("ly:output-file-name-for-input-file-name", 1, 0, false, |a| {
        let file = string_arg("ly_output_file_name_for_input_file_name", 1, a[0])?;
        let file_name = file_path::find_with_extensions(&file, &INPUT_EXTENSIONS);
        Ok(Value::string(output_file_name_for_input_file_name(&file_name)))
    });
    prim!("ly:parse-file", 1, 0, false, |a| {
        let file = string_arg("ly_parse_file", 1, a[0])?;
        let file_name = file_path::find_with_extensions(&file, &INPUT_EXTENSIONS);
        let out_file = output_file_name_for_input_file_name(&file_name);
        let init_name = crate::global::init_name();
        let init = if init_name.is_empty() { "init.ly" } else { init_name.as_str() };
        if file_path::find(init).is_empty() {
            warn::warning(&format!("cannot find init file: `{init}'"), "");
            warn::warning(&format!("(search path: `{}')", file_path::to_string()), "");
            lilytub_scheme::port::flush_all();
            std::process::exit(2);
        }
        let failed;
        if file_name != "-" && file_name.is_empty() {
            warn::warning(&format!("cannot find file: `{file}'"), "");
            failed = true;
        } else {
            warn::basic_progress(&format!("Processing `{file_name}'"), "");
            let parser = LilyParser::new();
            warn::message("Parsing...", true, "");
            parser.parse_file(init, &file_name, &out_file)?;
            failed = parser.error_level.get() != 0;
            parser.clear();
        }
        if failed {
            return error::throw(sym!("ly-file-failed"), Value::list(&[Value::string(file_name)]));
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:parse-init", 1, 0, false, |a| {
        let file = string_arg("ly_parse_init", 1, a[0])?;
        let file_name = file_path::find(&file);
        let parser = LilyParser::new();
        parser.parse_file(&file_name, "<impossible>", "")?;
        let failed = parser.error_level.get() != 0;
        parser.clear();
        if failed {
            return error::throw(sym!("ly-file-failed"), Value::list(&[Value::string(file_name)]));
        }
        Ok(Value::UNSPECIFIED)
    });
    // lily/sources.cc
    prim!("ly:note-extra-source-file", 1, 1, false, |a| {
        let name = string_arg("ly_note_extra_source_file", 1, a[0])?;
        let p = parser_arg("ly_note_extra_source_file", a, 1)?;
        p.lex().file_name_strings.borrow_mut().push(name);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:parser-clone", 0, 2, false, |a| {
        let p = fluid_parser("ly_parser_clone")?;
        let closures = match optional(a, 0) {
            Some(c) => {
                assert_type(c.is_list(), "ly_parser_clone", 2, c, "list")?;
                c
            }
            None => Value::NIL,
        };
        Ok(p.clone_parser(closures, optional(a, 1).unwrap_or(Value::FALSE)).value())
    });
    prim!("ly:parser-define!", 2, 0, false, |a| {
        let p = fluid_parser("ly_parser_define_x")?;
        assert_type(a[0].is_symbol(), "ly_parser_define_x", 1, a[0], "symbol")?;
        p.lex().set_identifier(a[0], a[1])?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:parser-define-once!", 2, 0, false, |a| {
        let p = fluid_parser("ly_parser_define_once_x")?;
        assert_type(a[0].is_symbol(), "ly_parser_define_once_x", 1, a[0], "symbol")?;
        if p.lex().lookup_identifier_symbol(a[0]).is_none() {
            p.lex().set_identifier(a[0], a[1])?;
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:parser-lookup", 1, 0, true, |a| {
        let p = fluid_parser("ly_parser_lookup")?;
        assert_type(a[0].is_symbol(), "ly_parser_lookup", 1, a[0], "symbol")?;
        if let Some(val) = p.lex().lookup_identifier_symbol(a[0]) {
            return Ok(val);
        }
        let mut default = Value::NIL;
        let rest = &a[1..];
        let mut i = 0;
        while i + 1 < rest.len() {
            if rest[i].get::<Keyword>().and_then(|k| k.symbol.symbol_name()) == Some("default") {
                default = rest[i + 1];
            }
            i += 2;
        }
        Ok(default)
    });
    prim!("ly:parser-append-to-include-path", 1, 0, false, |a| {
        fluid_parser("ly_parser_append_to_include_path")?;
        file_path::append(&string_arg("ly_parser_append_to_include_path", 1, a[0])?);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:parser-parse-string", 2, 0, false, |a| {
        let Some(parser) = parser_of(a[0]) else { return type_error("ly_parser_parse_string", 1, a[0], "Lily_parser") };
        let code = string_arg("ly_parser_parse_string", 2, a[1])?;
        if !parser.lex().is_clean() {
            parser.parser_error("ly:parser-parse-string is only valid with a new parser.  Use ly:parser-include-string instead.");
        } else {
            parser.parse_string(&code)?;
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:parse-string-expression", 2, 2, false, |a| {
        let Some(parser) = parser_of(a[0]) else { return type_error("ly_parse_string_expression", 1, a[0], "Lily_parser") };
        let code = string_arg("ly_parse_string_expression", 2, a[1])?;
        let filename = optional(a, 2).and_then(|f| f.as_string()).unwrap_or_else(|| "<string>".to_owned());
        let line = optional(a, 3).filter(|l| crate::scm::is_integer(*l)).map_or(0, to_i32);
        if !parser.lex().is_clean() {
            parser.parser_error("ly:parse-string-expression is only valid with a new parser.  Use ly:parser-include-string instead.");
            return Ok(Value::UNSPECIFIED);
        }
        parser.parse_string_expression(&code, &filename, line)
    });
    prim!("ly:parser-include-string", 1, 0, false, |a| {
        let p = fluid_parser("ly_parser_include_string")?;
        p.include_string(&string_arg("ly_parser_include_string", 1, a[0])?);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:parser-set-note-names", 1, 0, false, |a| {
        let p = fluid_parser("ly_parser_set_note_names")?;
        let lexer = p.lex();
        if lexer.is_note_state() {
            lexer.pop_state();
            if let Some(var) = crate::scm::lily_variable("pitchnames") {
                var.value.set(a[0]);
            }
            lexer.push_note_state();
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:parser-output-name", 0, 1, false, |a| {
        let p = parser_arg("ly_parser_output_name", a, 0)?;
        Ok(Value::str(&p.output_basename.borrow()))
    });
    prim!("ly:parser-error", 1, 1, false, |a| {
        let msg = string_arg("ly_parser_error", 1, a[0])?;
        let input = optional(a, 1).and_then(Input::from_value);
        match (current_parser(), input) {
            (Some(p), Some(i)) => p.parser_error_at(i, &msg),
            (Some(p), None) => p.parser_error(&msg),
            (None, Some(i)) => i.non_fatal_error(&msg),
            (None, None) => return error::misc("ly:parser-error", "~A", &[a[0]]),
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:parser-clear-error", 0, 1, false, |a| {
        let p = parser_arg("ly_parser_clear_error", a, 0)?;
        p.error_level.set(0);
        if let Some(lexer) = p.lexer() {
            lexer.error_level.set(0);
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:parser-has-error?", 0, 1, false, |a| {
        let p = parser_arg("ly_parser_has_error_p", a, 0)?;
        Ok(Value::bool(p.error_level.get() != 0 || p.lexer().is_some_and(|l| l.error_level.get() != 0)))
    });
    prim!("ly:source-files", 0, 1, false, |a| {
        let p = parser_arg("ly_source_files", a, 0)?;
        Ok(match p.lexer() {
            Some(lexer) => Value::list(&lexer.file_name_strings.borrow().iter().map(|n| Value::str(n)).collect::<Vec<_>>()),
            None => Value::NIL,
        })
    });
}
