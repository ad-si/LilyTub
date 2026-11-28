//! Source files and positions in them (lily/source-file.cc, lily/input.cc).

use std::cell::Cell;

use lilytub_scheme::{Object, R, Value, format, prim};

use crate::scm::{assert_smob, type_error};
use crate::{smob_predicate, warn};

/// The text of one input file.
pub struct SourceFile {
    pub name: String,
    data: Vec<u8>,
    newline_locations: Vec<usize>,
    line_offset: Cell<isize>,
    /// The Scheme object wrapping this file.
    this: Cell<Value>,
}

/// Reads a whole file, warning (and returning nothing) on failure.
pub fn gulp_file(filename: &str, desired_size: Option<usize>) -> Vec<u8> {
    match std::fs::read(filename) {
        Ok(mut data) => {
            if let Some(size) = desired_size {
                data.truncate(size);
            }
            data
        }
        Err(_) => {
            warn::warning(&format!("cannot open file: `{filename}'"), "");
            Vec::new()
        }
    }
}

impl SourceFile {
    /// Creates a source file object from text; returns its Scheme value.
    pub fn from_data(name: &str, data: Vec<u8>) -> &'static SourceFile {
        let newline_locations = data.iter().enumerate().filter(|(_, b)| **b == b'\n').map(|(i, _)| i).collect();
        let value = Value::foreign(SourceFile {
            name: name.to_owned(),
            data,
            newline_locations,
            line_offset: Cell::new(0),
            this: Cell::new(Value::FALSE),
        });
        let file = value.downcast::<SourceFile>().expect("source file");
        file.this.set(value);
        file
    }

    /// Reads `name` (`-` for standard input).
    pub fn open(name: &str) -> &'static SourceFile {
        let data = if name == "-" {
            let mut buf = Vec::new();
            let _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut buf);
            buf
        } else {
            gulp_file(name, None)
        };
        SourceFile::from_data(name, data)
    }

    pub fn value(&self) -> Value {
        self.this.get()
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn contains(&self, pos: usize) -> bool {
        pos <= self.data.len()
    }

    /// One-based line number of a byte position.
    pub fn get_line(&self, pos: usize) -> isize {
        if !self.contains(pos) {
            return 0;
        }
        if self.newline_locations.is_empty() {
            return 1 + self.line_offset.get();
        }
        // The newline that ends the line containing `pos`.
        let index = self.newline_locations.partition_point(|&nl| nl < pos);
        index as isize + 1 + self.line_offset.get()
    }

    /// Makes `pos` (or, without a position, the start) count as `line`.
    pub fn set_line(&self, pos: Option<usize>, line: isize) {
        match pos {
            Some(p) => self.line_offset.set(self.line_offset.get() + line - self.get_line(p)),
            None => self.line_offset.set(line),
        }
    }

    /// Byte range of the line containing `pos`, without its newline.
    pub fn line_slice(&self, pos: usize) -> (usize, usize) {
        if !self.contains(pos) {
            return (0, 0);
        }
        let mut pos = pos;
        if pos == self.data.len() && pos > 0 {
            pos -= 1;
        }
        let begin = self.data[..pos].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        let end = self.data[pos..].iter().position(|&b| b == b'\n').map_or(self.data.len(), |i| pos + i);
        (begin, end.max(begin))
    }

    pub fn line_string(&self, pos: usize) -> String {
        if !self.contains(pos) {
            return String::new();
        }
        let (begin, end) = self.line_slice(pos);
        String::from_utf8_lossy(&self.data[begin..end]).into_owned()
    }

    /// `(line, character, column, byte offset in line)` of a position.
    /// Columns count tabs as advancing to the next multiple of eight.
    pub fn get_counts(&self, pos: usize) -> (isize, isize, isize, isize) {
        if !self.contains(pos) {
            return (0, 0, 0, 0);
        }
        let line = self.get_line(pos);
        let (begin, _) = self.line_slice(pos);
        let left = pos.saturating_sub(begin);
        let (mut chars, mut column) = (0isize, 0isize);
        for &b in &self.data[begin..begin + left] {
            if b & 0xc0 == 0x80 {
                continue;
            }
            if b == b'\t' {
                column = (column / 8 + 1) * 8;
            } else {
                column += 1;
            }
            chars += 1;
        }
        (line, chars, column, left as isize)
    }

    pub fn file_line_column_string(&self, pos: usize) -> String {
        let (line, _, column, _) = self.get_counts(pos);
        format!("{}:{}:{}", self.name, line, column + 1)
    }

    /// The line containing `pos`, broken at `pos` with the remainder
    /// indented to the same column on the next line.
    pub fn quote_input(&self, pos: usize) -> String {
        if !self.contains(pos) {
            return " (position unknown)".to_owned();
        }
        let (_, _, column, offset) = self.get_counts(pos);
        let (begin, end) = self.line_slice(pos);
        let line = &self.data[begin..end];
        let offset = (offset as usize).min(line.len());
        let mut context = String::from_utf8_lossy(&line[..offset]).into_owned();
        context.push('\n');
        if column > 0 {
            context.push_str(&" ".repeat(column as usize));
        }
        context.push_str(&String::from_utf8_lossy(&line[offset..]));
        context
    }
}

impl Object for SourceFile {
    fn type_name(&self) -> &'static str {
        "Source_file"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str(&format!("#<Source_file {} >", self.name));
    }
}

/// A range in a source file; the basis of all located diagnostics.
#[derive(Clone, Copy, Default)]
pub struct Input {
    source_file: Option<&'static SourceFile>,
    start: usize,
    end: usize,
}

impl Input {
    pub fn new(source_file: &'static SourceFile, start: usize, end: usize) -> Input {
        Input { source_file: Some(source_file), start, end }
    }

    pub fn source_file(&self) -> Option<&'static SourceFile> {
        self.source_file
    }

    pub fn start(&self) -> usize {
        self.start
    }

    pub fn end(&self) -> usize {
        self.end
    }

    pub fn len(&self) -> usize {
        self.end - self.start
    }

    pub fn is_empty(&self) -> bool {
        self.end == self.start
    }

    pub fn step_forward(&mut self) {
        if self.end == self.start {
            self.end += 1;
        }
        self.start += 1;
    }

    /// The range from the start of `start` to the end of `end`.
    pub fn spanning(start: &Input, end: &Input) -> Input {
        Input { source_file: start.source_file, start: start.start, end: end.end }
    }

    fn message_string(&self, msg: &str) -> String {
        match self.source_file {
            Some(sf) => format!("{msg}\n{}", sf.quote_input(self.start)),
            None => msg.to_owned(),
        }
    }

    fn message_location(&self) -> String {
        if self.source_file.is_some() { self.location_string() } else { String::new() }
    }

    pub fn error(&self, s: &str) -> ! {
        warn::error(&self.message_string(s), &self.message_location())
    }

    pub fn programming_error(&self, s: &str) {
        warn::programming_error(&self.message_string(s), &self.message_location());
    }

    pub fn non_fatal_error(&self, s: &str) {
        warn::non_fatal_error(&self.message_string(s), &self.message_location());
    }

    pub fn warning(&self, s: &str) {
        warn::warning(&self.message_string(s), &self.message_location());
    }

    pub fn deprecation_warning(&self, s: &str) {
        warn::deprecation_warning(&self.message_string(s), &self.message_location());
    }

    pub fn message(&self, s: &str) {
        warn::message(&self.message_string(s), true, &self.message_location());
    }

    pub fn debug_output(&self, s: &str) {
        warn::debug_output(&self.message_string(s), true, &self.message_location());
    }

    pub fn location_string(&self) -> String {
        match self.source_file {
            Some(sf) => sf.file_line_column_string(self.start),
            None => " (position unknown)".to_owned(),
        }
    }

    pub fn line_number_string(&self) -> String {
        match self.source_file {
            Some(sf) => sf.get_line(self.start).to_string(),
            None => "?".to_owned(),
        }
    }

    pub fn file_string(&self) -> String {
        self.source_file.map_or(String::new(), |sf| sf.name.clone())
    }

    pub fn line_number(&self) -> isize {
        self.source_file.map_or(0, |sf| sf.get_line(self.start))
    }

    pub fn column_number(&self) -> isize {
        self.source_file.map_or(0, |sf| sf.get_counts(self.start).2)
    }

    pub fn end_line_number(&self) -> isize {
        self.source_file.map_or(0, |sf| sf.get_line(self.end))
    }

    pub fn end_column_number(&self) -> isize {
        self.source_file.map_or(0, |sf| sf.get_counts(self.end).2)
    }

    /// `(line, character, column, byte offset in line)` of the start.
    pub fn get_counts(&self) -> (isize, isize, isize, isize) {
        self.source_file.map_or((0, 0, 0, 0), |sf| sf.get_counts(self.start))
    }

    /// Wraps a copy as a Scheme object (`smobbed_copy`).
    pub fn to_value(self) -> Value {
        Value::foreign(self)
    }

    /// The location stored in a Scheme value, if it is one.
    pub fn from_value(v: Value) -> Option<Input> {
        v.downcast::<Input>().copied()
    }
}

impl PartialEq for Input {
    fn eq(&self, other: &Input) -> bool {
        let same_file = match (self.source_file, other.source_file) {
            (Some(a), Some(b)) => std::ptr::eq(a, b),
            (None, None) => true,
            _ => false,
        };
        same_file && self.start == other.start && self.end == other.end
    }
}

impl Object for Input {
    fn type_name(&self) -> &'static str {
        "Input"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str(&format!("#<location {}>", self.location_string()));
    }
    fn equal(&self, other: Value) -> bool {
        other.downcast::<Input>().is_some_and(|i| i == self)
    }
}

fn formatted(subr: &str, a: &[Value], at: usize) -> R<String> {
    let Some(fmt) = a[at].as_string() else { return type_error(subr, at + 1, a[at], "string") };
    format::simple_format_string(&fmt, &a[at + 1..])
}

pub(crate) fn init() {
    smob_predicate!("ly:input-location?", Input);
    smob_predicate!("ly:source-file?", SourceFile);
    prim!("ly:input-warning", 2, 0, true, |a| {
        let ip = assert_smob::<Input>("ly_input_warning", 1, a[0], "Input")?;
        ip.warning(&formatted("ly_input_warning", a, 1)?);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:input-message", 2, 0, true, |a| {
        let ip = assert_smob::<Input>("ly_input_message", 1, a[0], "Input")?;
        ip.message(&formatted("ly_input_message", a, 1)?);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:input-file-line-char-column", 1, 0, false, |a| {
        let ip = assert_smob::<Input>("ly_input_file_line_char_column", 1, a[0], "Input")?;
        let (line, chars, column, _) = ip.get_counts();
        Ok(Value::list(&[Value::string(ip.file_string()), Value::int(line as i64), Value::int(chars as i64), Value::int(column as i64)]))
    });
    prim!("ly:input-both-locations", 1, 0, false, |a| {
        let ip = assert_smob::<Input>("ly_input_both_locations", 1, a[0], "Input")?;
        Ok(Value::list(&[
            Value::string(ip.file_string()),
            Value::int(ip.line_number() as i64),
            Value::int(ip.column_number() as i64),
            Value::int(ip.end_line_number() as i64),
            Value::int(ip.end_column_number() as i64),
        ]))
    });
}
