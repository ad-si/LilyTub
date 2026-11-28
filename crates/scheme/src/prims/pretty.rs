//! `pretty-print` and `truncated-print` from `(ice-9 pretty-print)`.
//!
//! Both follow Guile 3.0.11's Scheme implementation step by step so that the
//! line breaks come out identical.

use crate::error::{self, R};
use crate::port::{Port, as_port, current_output_port};
use crate::prim;
use crate::prims::string::char_len;
use crate::printer::{display_string, write_string};
use crate::value::{Keyword, Value, Vector};

const INDENT_GENERAL: usize = 2;
const MAX_CALL_HEAD_WIDTH: usize = 5;
/// `truncated-print` marks omissions with a horizontal ellipsis.
const ELLIPSIS: &str = "\u{2026}";
const ELLIPSIS_WIDTH: i64 = 1;

/// `(quote x)` and its relatives, which print as `'x`.
fn read_macro(obj: Value) -> Option<(&'static str, Value)> {
    let pair = obj.as_pair()?;
    let prefix = match pair.car().symbol_name()? {
        "quote" => "'",
        "quasiquote" => "`",
        "unquote" => ",",
        "unquote-splicing" => ",@",
        _ => return None,
    };
    let rest = pair.cdr().as_pair()?;
    if rest.cdr().is_nil() { Some((prefix, rest.car())) } else { None }
}

/// Writes objects on one line, giving up once a length limit is exceeded.
struct LineWriter {
    text: String,
    /// Number of characters in `text`.
    chars: usize,
    limit: usize,
    display: bool,
    /// Set when the text grew beyond the limit or contains a line break.
    overflow: bool,
}

impl LineWriter {
    fn new(limit: usize, display: bool) -> LineWriter {
        LineWriter { text: String::new(), chars: 0, limit, display, overflow: false }
    }

    fn put(&mut self, s: &str) {
        self.text.push_str(s);
        self.chars += char_len(s);
        if self.chars > self.limit || s.contains('\n') {
            self.overflow = true;
        }
    }

    /// Like `write`, but with read macros abbreviated inside proper lists.
    fn wr(&mut self, obj: Value) {
        if self.overflow {
            return;
        }
        if let Some((prefix, x)) = read_macro(obj) {
            self.put(prefix);
            self.wr(x);
        } else if obj.is_pair() && obj.is_list() {
            self.put("(");
            for (i, x) in obj.iter().enumerate() {
                if i > 0 {
                    self.put(" ");
                }
                self.wr(x);
                if self.overflow {
                    return;
                }
            }
            self.put(")");
        } else {
            self.put(&if self.display { display_string(obj) } else { write_string(obj) });
        }
    }
}

/// How to lay out a pair that does not fit on the rest of the line.
#[derive(Clone, Copy)]
enum Style {
    /// As code: special forms and calls get their customary indentation.
    Expr,
    /// As a list of expressions, such as the bindings of a `let`.
    ExprList,
}

struct PrettyPrinter<'a> {
    out: String,
    /// Column of the output port after `out`.
    column: usize,
    width: i64,
    prefix: &'a str,
    prefix_len: usize,
    display: bool,
}

impl PrettyPrinter<'_> {
    fn put(&mut self, s: &str) {
        self.out.push_str(s);
        for c in s.chars() {
            self.column = match c {
                '\n' | '\r' => 0,
                '\t' => (self.column + 8) / 8 * 8,
                '\x08' => self.column.saturating_sub(1),
                '\x07' => self.column,
                _ => self.column + 1,
            };
        }
    }

    fn wr(&mut self, obj: Value) {
        let mut writer = LineWriter::new(usize::MAX, self.display);
        writer.wr(obj);
        self.put(&writer.text);
    }

    fn spaces(&mut self, n: usize) {
        self.out.extend(std::iter::repeat_n(' ', n));
        self.column += n;
    }

    /// Moves to column `to`, starting a new line if the cursor is beyond it.
    fn indent(&mut self, to: usize) {
        if to < self.column {
            self.put("\n");
            let prefix = self.prefix;
            self.put(prefix);
            self.spaces(to.saturating_sub(self.prefix_len));
        } else {
            self.spaces(to - self.column);
        }
    }

    fn pr(&mut self, obj: Value, style: Style) {
        if let Some(vector) = obj.get::<Vector>() {
            self.put("#");
            return self.pr(Value::list(&vector.to_vec()), style);
        }
        if !obj.is_pair() {
            return self.wr(obj);
        }
        if let Some((prefix, x)) = read_macro(obj) {
            self.put(prefix);
            return self.pr(x, style);
        }
        // A pair: print it on this line if it fits, else break it up.
        let room = self.width - self.prefix_len as i64 - self.column as i64;
        let mut writer = LineWriter::new(room.max(0) as usize, self.display);
        writer.wr(obj);
        if !writer.overflow {
            self.put(&writer.text);
        } else {
            match style {
                Style::Expr => self.pp_expr(obj),
                Style::ExprList => self.pp_list(obj, Style::Expr),
            }
        }
    }

    fn pp_expr(&mut self, expr: Value) {
        let head = expr.as_pair().map_or(Value::NIL, |p| p.car());
        let Some(name) = head.symbol_name() else { return self.pp_list(expr, Style::Expr) };
        // Number of elements, counting no further than four.
        let mut length = 0;
        let mut tail = expr;
        while let Some(pair) = tail.as_pair().filter(|_| length < 4) {
            length += 1;
            tail = pair.cdr();
        }
        let second = expr.iter().nth(1);
        match name {
            "lambda" | "lambda*" if length >= 3 => self.pp_special(expr, &[Style::ExprList]),
            "let" if length >= 4 && second.is_some_and(Value::is_symbol) => self.pp_special(expr, &[Style::Expr, Style::ExprList]),
            "let" | "let*" | "letrec" | "letrec*" | "let-syntax" | "letrec-syntax" if length >= 3 => {
                self.pp_special(expr, &[Style::ExprList])
            }
            "define" | "define*" | "define-public" | "define-syntax" if length >= 3 => self.pp_special(expr, &[Style::ExprList]),
            "if" if matches!(expr.list_len(), Some(3 | 4)) => self.pp_if(expr),
            "cond" | "begin" => self.pp_special(expr, &[]),
            "case" if length >= 2 => self.pp_special(expr, &[Style::Expr]),
            "do" if length >= 3 => self.pp_special(expr, &[Style::ExprList, Style::ExprList]),
            "syntax-rules" if length >= 2 => self.pp_special(expr, &[Style::ExprList]),
            "syntax-case" if length >= 3 => self.pp_special(expr, &[Style::Expr, Style::ExprList]),
            _ if char_len(name) > MAX_CALL_HEAD_WIDTH => self.pp_list(expr, Style::Expr),
            _ => self.pp_call(expr),
        }
    }

    /// A special form: the head and its leading parameters stay on the first
    /// line, the body is indented by two columns.
    ///
    /// ```text
    /// (head param ...
    ///   body
    ///   body)
    /// ```
    fn pp_special(&mut self, expr: Value, params: &[Style]) {
        let body_column = self.column + INDENT_GENERAL;
        let mut items = expr.iter();
        self.put("(");
        if let Some(head) = items.next() {
            self.wr(head);
        }
        for style in params {
            self.put(" ");
            if let Some(param) = items.next() {
                self.pr(param, *style);
            }
        }
        self.pp_down(items.rest(), body_column, Style::Expr);
    }

    /// `if` lines its branches up with the test.
    fn pp_if(&mut self, expr: Value) {
        let mut items = expr.iter();
        self.put("(");
        if let Some(head) = items.next() {
            self.wr(head);
        }
        self.put(" ");
        let body_column = self.column;
        if let Some(test) = items.next() {
            self.pr(test, Style::Expr);
        }
        self.pp_down(items.rest(), body_column, Style::Expr);
    }

    /// A call: the arguments line up after the operator.
    ///
    /// ```text
    /// (head item1
    ///       item2)
    /// ```
    fn pp_call(&mut self, expr: Value) {
        let mut items = expr.iter();
        self.put("(");
        if let Some(head) = items.next() {
            self.wr(head);
        }
        self.pp_down(items.rest(), self.column + 1, Style::Expr);
    }

    /// A plain list: one item per line.
    ///
    /// ```text
    /// (item1
    ///  item2)
    /// ```
    fn pp_list(&mut self, list: Value, style: Style) {
        self.put("(");
        self.pp_down(list, self.column, style);
    }

    /// Prints the remaining items of a list below each other at `column`.
    fn pp_down(&mut self, list: Value, column: usize, style: Style) {
        let mut rest = list;
        while let Some(pair) = rest.as_pair() {
            self.indent(column);
            self.pr(pair.car(), style);
            rest = pair.cdr();
        }
        if !rest.is_nil() {
            self.indent(column);
            self.put(".");
            self.indent(column);
            self.pr(rest, style);
        }
        self.put(")");
    }
}

/// Keyword arguments following the positional ones, as `(name, value)` pairs.
fn keyword_args(subr: &str, args: &[Value], allowed: &[&str]) -> R<Vec<(&'static str, Value)>> {
    let mut out = Vec::with_capacity(args.len() / 2);
    for pair in args.chunks(2) {
        let name = pair[0].get::<Keyword>().and_then(|k| k.symbol.symbol_name());
        match (name, pair.get(1)) {
            (Some(name), Some(value)) if allowed.contains(&name) => out.push((name, *value)),
            (Some(_), Some(_)) => {
                return error::scm_error(
                    crate::sym!("keyword-argument-error"),
                    subr,
                    "Unrecognized keyword",
                    Value::NIL,
                    Value::list(&[pair[0]]),
                );
            }
            (Some(_), None) => {
                return error::scm_error(
                    crate::sym!("keyword-argument-error"),
                    subr,
                    "Keyword argument has no value",
                    Value::NIL,
                    Value::list(&[pair[0]]),
                );
            }
            (None, _) => {
                return error::scm_error(
                    crate::sym!("keyword-argument-error"),
                    subr,
                    "Invalid keyword",
                    Value::NIL,
                    Value::list(&[pair[0]]),
                );
            }
        }
    }
    Ok(out)
}

/// Splits `(obj [port] #:key ...)` into the optional port and the keywords.
fn optional_port(args: &[Value]) -> (Option<Value>, &[Value]) {
    match args.get(1) {
        Some(port) if !port.is::<Keyword>() => (Some(*port), &args[2..]),
        _ => (None, &args[1..]),
    }
}

fn output_port(subr: &str, port: Option<Value>) -> R<&'static Port> {
    let port = port.filter(|p| p.is_true()).unwrap_or_else(current_output_port);
    match as_port(port) {
        Some(p) if p.is_output() => Ok(p),
        _ => error::wrong_type_expecting(subr, 2, "output port", port),
    }
}

fn width_arg(subr: &str, v: Value) -> R<i64> {
    match v.as_fixnum() {
        Some(n) => Ok(n),
        None => error::wrong_type_expecting(subr, 2, "exact integer", v),
    }
}

/// State of one `truncated-print` call.
struct Truncator {
    display: bool,
    breadth_first: bool,
}

impl Truncator {
    fn print_to_string(&self, x: Value, width: i64) -> R<String> {
        let mut out = String::new();
        self.print(x, width, &mut out)?;
        Ok(out)
    }

    fn print(&self, x: Value, width: i64, out: &mut String) -> R<()> {
        if width <= 0 {
            return error::misc("", "expected a positive width ~S", &[Value::int(width)]);
        }
        if let Some(items) = x.list_to_vec() {
            if width >= 2 + ELLIPSIS_WIDTH {
                out.push('(');
                self.print_sequence(&items, width - 2, out)?;
                out.push(')');
            } else {
                out.push('#');
            }
        } else if let Some(vector) = x.get::<Vector>() {
            if width >= 3 + ELLIPSIS_WIDTH {
                out.push_str("#(");
                self.print_sequence(&vector.to_vec(), width - 3, out)?;
                out.push(')');
            } else {
                out.push('#');
            }
        } else if x.is_pair() {
            if width >= 4 + ELLIPSIS_WIDTH {
                out.push('(');
                self.print_tree(x, width - 2, out)?;
                out.push(')');
            } else {
                out.push('#');
            }
        } else {
            let text = if self.display { display_string(x) } else { write_string(x) };
            let length = char_len(&text) as i64;
            if length <= width && !text.contains('\n') {
                out.push_str(&text);
            } else if length <= width {
                return error::misc("", "precondition failed", &[]);
            } else {
                out.push_str(&truncate(&text, width));
            }
        }
        Ok(())
    }

    fn print_sequence(&self, items: &[Value], mut width: i64, out: &mut String) -> R<()> {
        let len = items.len();
        for (i, &item) in items.iter().enumerate() {
            if i > 0 {
                out.push(' ');
            }
            if i == len - 1 && (i == 0 || width > 1) {
                return self.print(item, if i == 0 { width } else { width - 1 }, out);
            }
            if width <= 1 + ELLIPSIS_WIDTH {
                out.push_str(ELLIPSIS);
                return Ok(());
            }
            let share = if self.breadth_first { (width / (len - i) as i64 - 1).max(1) } else { width - (1 + ELLIPSIS_WIDTH) };
            let text = self.print_to_string(item, share)?;
            out.push_str(&text);
            width -= 1 + char_len(&text) as i64;
        }
        Ok(())
    }

    /// An improper list; `width` is at least that of `# . #`.
    fn print_tree(&self, mut x: Value, mut width: i64, out: &mut String) -> R<()> {
        loop {
            match x.as_pair() {
                Some(pair) if width > 4 => {
                    let share = if self.breadth_first { (width - 3) / 2 } else { width - 4 };
                    let text = self.print_to_string(pair.car(), share)?;
                    out.push_str(&text);
                    out.push(' ');
                    x = pair.cdr();
                    width -= 1 + char_len(&text) as i64;
                }
                _ => {
                    out.push_str(". ");
                    return self.print(x, width - 2, out);
                }
            }
        }
    }
}

/// Shortens the printed form of an atom to `width` characters, keeping its delimiters.
fn truncate(text: &str, width: i64) -> String {
    for (prefix, suffix) in [("#<", ">"), ("#(", ")"), ("(", ")"), ("\"", "\"")] {
        let overhead = (prefix.len() + suffix.len()) as i64 + ELLIPSIS_WIDTH;
        if text.starts_with(prefix) && overhead <= width {
            let keep = (width - suffix.len() as i64 - ELLIPSIS_WIDTH) as usize;
            let kept: String = text.chars().take(keep).collect();
            return kept + ELLIPSIS + suffix;
        }
    }
    "#".to_owned()
}

/// `(pretty-print obj port #:width width)` for a port at `column`: the text
/// to write, including the final newline.
pub fn pretty_print_string(obj: Value, column: usize, width: i64) -> String {
    let mut printer = PrettyPrinter { out: String::new(), column, width, prefix: "", prefix_len: 0, display: false };
    printer.pr(obj, Style::Expr);
    printer.put("\n");
    printer.out
}

/// `(truncated-print obj port #:width width)`: the text written to the port.
pub fn truncated_print_string(obj: Value, width: i64) -> R<String> {
    Truncator { display: false, breadth_first: false }.print_to_string(obj, width)
}

pub(crate) fn init() {
    // (pretty-print obj [port] #:port #:width #:max-expr-width #:display? #:per-line-prefix)
    prim!("pretty-print", 1, 0, true, |a| {
        let subr = "pretty-print";
        let (mut port, keywords) = optional_port(a);
        let mut width = 79;
        let mut display = false;
        let mut prefix = String::new();
        for (name, value) in keyword_args(subr, keywords, &["port", "width", "max-expr-width", "display?", "per-line-prefix"])? {
            match name {
                "port" => port = Some(value),
                "width" => width = width_arg(subr, value)?,
                "display?" => display = value.is_true(),
                "per-line-prefix" => prefix = crate::prims::string_arg(subr, 2, value)?,
                // Accepted for compatibility; Guile ignores it as well.
                _ => {}
            }
        }
        let port = output_port(subr, port)?;
        let mut printer = PrettyPrinter {
            out: String::new(),
            column: port.out_column.get().max(0) as usize,
            width,
            prefix: &prefix,
            prefix_len: char_len(&prefix),
            display,
        };
        printer.put(&prefix);
        printer.pr(a[0], Style::Expr);
        printer.put("\n");
        port.write_str(&printer.out)?;
        Ok(Value::UNSPECIFIED)
    });
    // (truncated-print obj [port] #:port #:width #:display? #:breadth-first?)
    prim!("truncated-print", 1, 0, true, |a| {
        let subr = "truncated-print";
        let (mut port, keywords) = optional_port(a);
        let mut width = 79;
        let mut truncator = Truncator { display: false, breadth_first: false };
        for (name, value) in keyword_args(subr, keywords, &["port", "width", "display?", "breadth-first?"])? {
            match name {
                "port" => port = Some(value),
                "width" => width = width_arg(subr, value)?,
                "display?" => truncator.display = value.is_true(),
                _ => truncator.breadth_first = value.is_true(),
            }
        }
        let port = output_port(subr, port)?;
        port.write_str(&truncator.print_to_string(a[0], width)?)?;
        Ok(Value::UNSPECIFIED)
    });
}
