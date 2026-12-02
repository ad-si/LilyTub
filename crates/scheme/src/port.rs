//! Ports: string and file input/output with line and column tracking.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::fs::File;
use std::io::{BufWriter, Read, Write};

use crate::error::{self, R};
use crate::eval::apply;
use crate::value::{Object, Value};
use crate::{printer, reader};

pub enum Sink {
    Stdout,
    Stderr,
    File(BufWriter<File>),
    /// The standard input of a subprocess (`open-output-pipe`).
    Process(BufWriter<std::process::ChildStdin>),
    /// In-memory string port.
    Buffer(Vec<u8>),
    /// Discards everything.
    Void,
    /// Soft port: `(write-char-proc, write-string-proc, flush-proc)`.
    Soft(Value, Value, Value),
}

pub struct Input {
    /// The input, which may be borrowed from data that lives for the
    /// whole run (a source file read by the reader in place).
    pub bytes: Cow<'static, [u8]>,
    pub pos: usize,
}

/// Character encoding of a port.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Encoding {
    Utf8,
    /// ISO-8859-1: one byte per character; used for binary ports.
    Latin1,
}

impl Encoding {
    /// Parses an encoding name; unknown names are treated as UTF-8.
    pub fn from_name(name: &str) -> Encoding {
        let normalized: String = name.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
        match normalized.as_str() {
            "latin1" | "iso88591" | "binary" | "ascii" | "usascii" => Encoding::Latin1,
            _ => Encoding::Utf8,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Latin1 => "ISO-8859-1",
        }
    }
}

pub struct Port {
    pub input: RefCell<Option<Input>>,
    pub output: RefCell<Option<Sink>>,
    pub name: Cell<Value>,
    pub line: Cell<i64>,
    pub column: Cell<i64>,
    pub closed: Cell<bool>,
    /// Column of the output cursor, for `fresh-line`-style logic.
    pub out_column: Cell<i64>,
    /// The value wrapping this port.
    pub this: Cell<Value>,
    pub encoding: Cell<Encoding>,
    /// Soft input port: the procedure that yields the next character.
    /// The input buffer then only holds lookahead.
    pub soft_read: Cell<Option<Value>>,
    /// The throw of a soft port's procedure, until `check` re-raises it.
    pub soft_error: Cell<Option<(Value, Value)>>,
    /// Read options set on this port by reader directives such as
    /// `#!fold-case` (`port-read-options` in ice-9/read.scm).
    pub read_options: Cell<u32>,
}

impl Object for Port {
    fn type_name(&self) -> &'static str {
        "port"
    }
    fn print(&self, out: &mut String, _write: bool) {
        let dir = match (self.input.borrow().is_some(), self.output.borrow().is_some()) {
            (true, true) => "input-output",
            (true, false) => "input",
            _ => "output",
        };
        let name = self.name.get();
        let label = if name.is_false() { "string".to_owned() } else { printer::display_string(name) };
        out.push_str(&format!("#<{dir}: {label}>"));
    }
}

/// Decodes one UTF-8 scalar at the start of `bytes`; invalid bytes are
/// passed through as Latin-1 so that no input is ever rejected.
fn decode_char(bytes: &[u8]) -> Option<(char, usize)> {
    let &b0 = bytes.first()?;
    if b0 < 0x80 {
        return Some((b0 as char, 1));
    }
    let len = match b0 {
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return Some((b0 as char, 1)),
    };
    match bytes.get(..len).and_then(|s| std::str::from_utf8(s).ok()) {
        Some(s) => Some((s.chars().next().unwrap(), len)),
        None => Some((b0 as char, 1)),
    }
}

impl Port {
    /// Allocates a port and returns the value wrapping it.
    fn make(input: Option<Input>, output: Option<Sink>, name: Value) -> Value {
        let value = Value::foreign(Port {
            input: RefCell::new(input),
            output: RefCell::new(output),
            name: Cell::new(name),
            line: Cell::new(0),
            column: Cell::new(0),
            closed: Cell::new(false),
            out_column: Cell::new(0),
            this: Cell::new(Value::FALSE),
            encoding: Cell::new(Encoding::Utf8),
            soft_read: Cell::new(None),
            soft_error: Cell::new(None),
            read_options: Cell::new(reader::READ_OPTIONS_INHERIT_ALL),
        });
        value.downcast::<Port>().unwrap().this.set(value);
        if value.downcast::<Port>().unwrap().is_buffered_os_sink() {
            OPEN_BUFFERED.with(|o| o.borrow_mut().push(value));
        }
        value
    }

    /// Whether output is buffered on the way to a file or a subprocess, and
    /// so is lost at exit unless flushed: the heap never drops a port.
    fn is_buffered_os_sink(&self) -> bool {
        matches!(self.output.borrow().as_ref(), Some(Sink::File(_) | Sink::Process(_)))
    }

    pub fn is_input(&self) -> bool {
        self.input.borrow().is_some()
    }

    pub fn is_output(&self) -> bool {
        self.output.borrow().is_some()
    }

    fn decode(&self, bytes: &[u8]) -> Option<(char, usize)> {
        match self.encoding.get() {
            Encoding::Utf8 => decode_char(bytes),
            Encoding::Latin1 => bytes.first().map(|&b| (b as char, 1)),
        }
    }

    /// For a soft input port without buffered input, fetches one character
    /// from its procedure.  An error thrown by the procedure ends the input
    /// and is kept for [`Port::check`].
    fn fill(&self) {
        let Some(proc) = self.soft_read.get() else { return };
        if self.input.borrow().as_ref().is_none_or(|i| i.pos < i.bytes.len()) {
            return;
        }
        match apply(proc, &[]) {
            Ok(v) => {
                if let Some(c) = v.as_char() {
                    let mut buf = [0u8; 4];
                    let mut input = self.input.borrow_mut();
                    let input = input.as_mut().unwrap();
                    // Consumed lookahead is dropped so the buffer stays small.
                    input.bytes = Cow::Owned(c.encode_utf8(&mut buf).as_bytes().to_vec());
                    input.pos = 0;
                }
            }
            Err(_) => self.soft_error.set(Some(error::pending())),
        }
    }

    /// Re-raises an error thrown by a soft port's procedure during a read.
    pub fn check(&self) -> R<()> {
        match self.soft_error.take() {
            Some(thrown) => error::rethrow(thrown),
            None => Ok(()),
        }
    }

    pub fn peek_char(&self) -> Option<char> {
        self.fill();
        let input = self.input.borrow();
        let input = input.as_ref()?;
        self.decode(&input.bytes[input.pos..]).map(|(c, _)| c)
    }

    pub fn read_char(&self) -> Option<char> {
        self.fill();
        let mut input = self.input.borrow_mut();
        let input = input.as_mut()?;
        let (c, len) = self.decode(&input.bytes[input.pos..])?;
        input.pos += len;
        // update_port_position (ports.c).
        let column = self.column.get();
        match c {
            '\x07' => {}
            '\x08' => self.column.set(if column > 0 { column - 1 } else { column }),
            '\n' => {
                self.line.set(self.line.get() + 1);
                self.column.set(0);
            }
            '\r' => self.column.set(0),
            '\t' => self.column.set(column + 8 - column.rem_euclid(8)),
            _ => self.column.set(column + 1),
        }
        Some(c)
    }

    /// Reads the printable ASCII characters ahead up to the first for which
    /// `stop` holds, appending them to `out`: what a loop of `peek_char` and
    /// `read_char` would read, in one step.  Stops early, leaving the rest
    /// to `read_char`, at any other character or on a soft port.
    pub fn read_ascii_run(&self, mut out: Option<&mut String>, stop: impl Fn(u8) -> bool) {
        if self.soft_read.get().is_some() {
            return;
        }
        let mut input = self.input.borrow_mut();
        let Some(input) = input.as_mut() else { return };
        let rest = &input.bytes[input.pos..];
        let n = rest.iter().position(|&b| !(b' '..=b'~').contains(&b) || stop(b)).unwrap_or(rest.len());
        if let Some(out) = out.as_mut() {
            // SAFETY: printable ASCII, as checked above.
            out.push_str(unsafe { std::str::from_utf8_unchecked(&rest[..n]) });
        }
        input.pos += n;
        self.column.set(self.column.get() + n as i64);
    }

    pub fn unread_char(&self, c: char) {
        let mut input = self.input.borrow_mut();
        let Some(input) = input.as_mut() else { return };
        let latin1 = self.encoding.get() == Encoding::Latin1;
        let len = if latin1 { 1 } else { c.len_utf8() };
        if input.pos >= len && self.decode(&input.bytes[input.pos - len..]).map(|(d, _)| d) == Some(c) {
            input.pos -= len;
        } else {
            let mut buf = [0u8; 4];
            let encoded = if latin1 { vec![c as u32 as u8] } else { c.encode_utf8(&mut buf).as_bytes().to_vec() };
            let pos = input.pos;
            input.bytes.to_mut().splice(pos..pos, encoded);
        }
        // scm_ungetc (ports.c).
        if c == '\n' {
            self.line.set(self.line.get() - 1);
        }
        if self.column.get() > 0 {
            self.column.set(self.column.get() - 1);
        }
    }

    pub fn read_byte(&self) -> Option<u8> {
        self.fill();
        let mut input = self.input.borrow_mut();
        let input = input.as_mut()?;
        let b = *input.bytes.get(input.pos)?;
        input.pos += 1;
        Some(b)
    }

    /// Byte offset of the read cursor or, for a string output port, of the
    /// write cursor.
    pub fn position(&self) -> usize {
        if let Some(input) = self.input.borrow().as_ref() {
            return input.pos;
        }
        match self.output.borrow().as_ref() {
            Some(Sink::Buffer(buf)) => buf.len(),
            _ => 0,
        }
    }

    pub fn set_position(&self, pos: usize) {
        if let Some(input) = self.input.borrow_mut().as_mut() {
            input.pos = pos.min(input.bytes.len());
        }
    }

    /// Buffered input that has not been read yet; for a soft port this is
    /// only its lookahead.
    pub fn drain(&self) -> String {
        if self.soft_read.get().is_none() {
            return self.rest();
        }
        let mut input = self.input.borrow_mut();
        let Some(input) = input.as_mut() else { return String::new() };
        let s = String::from_utf8_lossy(&input.bytes[input.pos..]).into_owned();
        input.pos = input.bytes.len();
        s
    }

    /// Remaining unread input.
    pub fn rest(&self) -> String {
        if self.soft_read.get().is_some() {
            let mut s = String::new();
            while let Some(c) = self.read_char() {
                s.push(c);
            }
            return s;
        }
        let mut input = self.input.borrow_mut();
        let Some(input) = input.as_mut() else { return String::new() };
        let s = match self.encoding.get() {
            Encoding::Utf8 => String::from_utf8_lossy(&input.bytes[input.pos..]).into_owned(),
            Encoding::Latin1 => input.bytes[input.pos..].iter().map(|&b| b as char).collect(),
        };
        input.pos = input.bytes.len();
        s
    }

    pub fn write_bytes(&self, bytes: &[u8]) -> R<()> {
        // The column counts characters, with tab stops every 8 columns.
        let utf8 = self.encoding.get() == Encoding::Utf8;
        let mut column = self.out_column.get();
        for &b in bytes {
            match b {
                b'\n' | b'\r' => column = 0,
                b'\t' => column += 8 - column % 8,
                0x08 => column = (column - 1).max(0),
                0x07 => {}
                // Continuation bytes belong to the character before.
                0x80..=0xbf if utf8 => {}
                _ => column += 1,
            }
        }
        self.out_column.set(column);
        let soft = {
            let mut output = self.output.borrow_mut();
            let Some(sink) = output.as_mut() else {
                return error::misc("write", "port is not open for output", &[]);
            };
            match sink {
                Sink::Stdout => std::io::stdout().write_all(bytes),
                Sink::Stderr => {
                    // Keep stdout and stderr ordered when both go to one file.
                    let _ = std::io::stdout().flush();
                    std::io::stderr().write_all(bytes)
                }
                Sink::File(f) => f.write_all(bytes),
                Sink::Process(p) => p.write_all(bytes),
                Sink::Buffer(buf) => {
                    buf.extend_from_slice(bytes);
                    Ok(())
                }
                Sink::Void => Ok(()),
                Sink::Soft(_, write_string, _) => {
                    let proc = *write_string;
                    drop(output);
                    return apply(proc, &[Value::str(&String::from_utf8_lossy(bytes))]).map(|_| ());
                }
            }
        };
        match soft {
            Ok(()) => Ok(()),
            Err(e) => error::system("write", &e),
        }
    }

    /// Writes text in the port's encoding.  Characters Latin-1 cannot
    /// represent are written as `?`, as Guile does by default.
    pub fn write_str(&self, s: &str) -> R<()> {
        if self.encoding.get() == Encoding::Utf8 || s.is_ascii() {
            return self.write_bytes(s.as_bytes());
        }
        let bytes: Vec<u8> = s.chars().map(|c| if (c as u32) < 256 { c as u32 as u8 } else { b'?' }).collect();
        self.write_bytes(&bytes)
    }

    pub fn flush(&self) {
        if let Some(sink) = self.output.borrow_mut().as_mut() {
            let _ = match sink {
                Sink::Stdout => std::io::stdout().flush(),
                Sink::Stderr => std::io::stderr().flush(),
                Sink::File(f) => f.flush(),
                Sink::Process(p) => p.flush(),
                _ => Ok(()),
            };
        }
    }

    pub fn close(&self) {
        self.flush();
        self.closed.set(true);
        // Dropping the file sink closes the file.
        let mut output = self.output.borrow_mut();
        if matches!(output.as_ref(), Some(Sink::File(_) | Sink::Process(_))) {
            *output = Some(Sink::Void);
            let this = self.this.get();
            OPEN_BUFFERED.with(|o| o.borrow_mut().retain(|&p| p != this));
        }
    }

    /// Contents of a string output port.
    pub fn buffer_contents(&self) -> Option<String> {
        match self.output.borrow().as_ref()? {
            Sink::Buffer(buf) if self.encoding.get() == Encoding::Latin1 => Some(buf.iter().map(|&b| b as char).collect()),
            Sink::Buffer(buf) => Some(String::from_utf8_lossy(buf).into_owned()),
            _ => None,
        }
    }

    pub fn buffer_bytes(&self) -> Option<Vec<u8>> {
        match self.output.borrow().as_ref()? {
            Sink::Buffer(buf) => Some(buf.clone()),
            _ => None,
        }
    }

    pub fn take_buffer(&self) -> Option<String> {
        match self.output.borrow_mut().as_mut()? {
            Sink::Buffer(buf) => Some(String::from_utf8_lossy(&std::mem::take(buf)).into_owned()),
            _ => None,
        }
    }
}

pub fn open_input_string(s: &str) -> Value {
    Port::make(Some(Input { bytes: Cow::Owned(s.as_bytes().to_vec()), pos: 0 }), None, Value::FALSE)
}

pub fn open_input_bytes(bytes: Vec<u8>, name: Value) -> Value {
    Port::make(Some(Input { bytes: Cow::Owned(bytes), pos: 0 }), None, name)
}

/// An input port on data that lives for the whole run, read in place.
pub fn open_input_static(bytes: &'static [u8], name: Value) -> Value {
    Port::make(Some(Input { bytes: Cow::Borrowed(bytes), pos: 0 }), None, name)
}

pub fn open_output_string() -> Value {
    Port::make(None, Some(Sink::Buffer(Vec::new())), Value::FALSE)
}

pub fn open_input_file(path: &str) -> R {
    let mut bytes = Vec::new();
    match File::open(path).and_then(|mut f| f.read_to_end(&mut bytes)) {
        Ok(_) => Ok(open_input_bytes(bytes, Value::str(path))),
        Err(e) => error::scm_error(
            crate::sym!("system-error"),
            "open-file",
            "~A: ~S",
            Value::list(&[Value::str(&io_message(&e)), Value::str(path)]),
            Value::list(&[Value::int(i64::from(crate::errno(&e)))]),
        ),
    }
}

fn io_message(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => "No such file or directory".to_owned(),
        std::io::ErrorKind::PermissionDenied => "Permission denied".to_owned(),
        _ => e.to_string(),
    }
}

pub fn open_output_file(path: &str, append: bool) -> R {
    let file = if append { File::options().append(true).create(true).open(path) } else { File::create(path) };
    match file {
        Ok(f) => Ok(Port::make(None, Some(Sink::File(BufWriter::new(f))), Value::str(path))),
        Err(e) => error::scm_error(
            crate::sym!("system-error"),
            "open-file",
            "~A: ~S",
            Value::list(&[Value::str(&io_message(&e)), Value::str(path)]),
            Value::list(&[Value::int(i64::from(crate::errno(&e)))]),
        ),
    }
}

/// The values of the `open` flags bound in Scheme (`O_CREAT`, ...).
/// These are the macOS values, but they are never passed to `open(2)`
/// directly: the numeric values differ between platforms (on Linux,
/// 0x200 is `O_TRUNC` and 0x800 is `O_NONBLOCK`), so `open_with_flags`
/// translates them to `OpenOptions`.
pub const O_RDONLY: i64 = 0;
pub const O_WRONLY: i64 = 1;
pub const O_RDWR: i64 = 2;
pub const O_APPEND: i64 = 0x8;
pub const O_CREAT: i64 = 0x200;
pub const O_TRUNC: i64 = 0x400;
pub const O_EXCL: i64 = 0x800;

/// Guile's `open`: opens `path` with the `open(2)` flags and, for a new
/// file, the permissions `mode`.  A file opened for writing (or for
/// reading and writing) gives an output port, otherwise an input port.
pub fn open_with_flags(path: &str, flags: i64, mode: u32) -> R {
    const O_ACCMODE: i64 = 3;
    let access = flags & O_ACCMODE;
    let has = |flag: i64| flags & flag != 0;
    let mut options = File::options();
    options.read(access != O_WRONLY).write(access != O_RDONLY);
    if has(O_CREAT) && has(O_EXCL) {
        options.create_new(true);
    } else if has(O_CREAT) {
        options.create(true);
    }
    options.truncate(has(O_TRUNC)).append(has(O_APPEND));
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(mode);
    }
    #[cfg(not(unix))]
    let _ = mode;
    let system_error = |e: std::io::Error| {
        error::scm_error(
            crate::sym!("system-error"),
            "open-fdes",
            "~A",
            Value::list(&[Value::str(&io_message(&e))]),
            Value::list(&[Value::int(i64::from(crate::errno(&e)))]),
        )
    };
    let mut file = match options.open(path) {
        Ok(f) => f,
        Err(e) => return system_error(e),
    };
    if access == 0 {
        let mut bytes = Vec::new();
        if let Err(e) = file.read_to_end(&mut bytes) {
            return system_error(e);
        }
        return Ok(open_input_bytes(bytes, Value::str(path)));
    }
    Ok(Port::make(None, Some(Sink::File(BufWriter::new(file))), Value::str(path)))
}

/// An output port writing to the standard input of a subprocess.
pub fn open_output_process(stdin: std::process::ChildStdin) -> Value {
    Port::make(None, Some(Sink::Process(BufWriter::new(stdin))), Value::FALSE)
}

pub fn as_port(v: Value) -> Option<&'static Port> {
    v.downcast::<Port>()
}

thread_local! {
    static STD: [Value; 3] = [
        Port::make(Some(Input { bytes: Cow::Owned(Vec::new()), pos: 0 }), None, Value::str("standard input")),
        Port::make(None, Some(Sink::Stdout), Value::str("standard output")),
        Port::make(None, Some(Sink::Stderr), Value::str("standard error")),
    ];
    static CURRENT: Cell<[Option<Value>; 4]> = const { Cell::new([None; 4]) };
    static STDIN_LOADED: Cell<bool> = const { Cell::new(false) };
    /// The open file and pipe output ports, for `flush_all`.
    static OPEN_BUFFERED: RefCell<Vec<Value>> = const { RefCell::new(Vec::new()) };
}

const IN: usize = 0;
const OUT: usize = 1;
const ERR: usize = 2;
const WARN: usize = 3;

fn current(which: usize) -> Value {
    CURRENT.with(|c| c.get()[which]).unwrap_or_else(|| STD.with(|s| s[if which == WARN { ERR } else { which }]))
}

fn set_current(which: usize, port: Value) -> Value {
    let old = current(which);
    CURRENT.with(|c| {
        let mut all = c.get();
        all[which] = Some(port);
        c.set(all);
    });
    old
}

pub fn current_output_port() -> Value {
    current(OUT)
}

pub fn current_error_port() -> Value {
    current(ERR)
}

pub fn current_input_port() -> Value {
    let port = current(IN);
    // Standard input is slurped lazily on first use.
    if STD.with(|s| s[IN]) == port && !STDIN_LOADED.with(Cell::get) {
        STDIN_LOADED.with(|l| l.set(true));
        let mut bytes = Vec::new();
        let _ = std::io::stdin().read_to_end(&mut bytes);
        *as_port(port).unwrap().input.borrow_mut() = Some(Input { bytes: Cow::Owned(bytes), pos: 0 });
    }
    port
}

fn with_current<T>(which: usize, port: Value, f: impl FnOnce() -> T) -> T {
    let old = set_current(which, port);
    let result = f();
    set_current(which, old);
    result
}

/// Runs `f` with output redirected to a string and returns what was written.
pub fn with_output_to_string(f: impl FnOnce() -> R) -> R<String> {
    let port = open_output_string();
    with_current(OUT, port, f)?;
    Ok(as_port(port).unwrap().buffer_contents().unwrap_or_default())
}

/// Flushes the standard output and error ports.
pub fn flush_std() {
    STD.with(|s| {
        for p in s.iter() {
            as_port(*p).unwrap().flush();
        }
    });
}

/// Guile's `flush-all-ports`, which Guile also runs at exit: flushes every
/// open output port, so that what was written to a file port that is never
/// closed (say, the SVG file being written when an error ends the run)
/// reaches the file.
pub fn flush_all() {
    flush_std();
    let ports = OPEN_BUFFERED.with(|o| o.borrow().clone());
    for p in ports {
        // A port in the middle of a write is skipped rather than reentered.
        if let Ok(mut output) = as_port(p).unwrap().output.try_borrow_mut() {
            let _ = match output.as_mut() {
                Some(Sink::File(f)) => f.flush(),
                Some(Sink::Process(p)) => p.flush(),
                _ => Ok(()),
            };
        }
    }
}

fn out_port(subr: &str, a: &[Value], idx: usize) -> R<&'static Port> {
    let v = match a.get(idx) {
        Some(&v) if !v.is_undefined() => v,
        _ => current_output_port(),
    };
    // Guile accepts #t for the current output port in some procedures.
    let v = if v == Value::TRUE { current_output_port() } else { v };
    match as_port(v) {
        Some(p) if p.is_output() => Ok(p),
        _ => error::wrong_type_expecting(subr, idx + 1, "output port", v),
    }
}

fn in_port(subr: &str, a: &[Value], idx: usize) -> R<&'static Port> {
    let v = match a.get(idx) {
        Some(&v) if !v.is_undefined() => v,
        _ => current_input_port(),
    };
    match as_port(v) {
        Some(p) if p.is_input() => Ok(p),
        _ => error::wrong_type_expecting(subr, idx + 1, "input port", v),
    }
}

fn string_arg(subr: &str, pos: usize, v: Value) -> R<String> {
    match v.as_string() {
        Some(s) => Ok(s),
        None => error::wrong_type_expecting(subr, pos, "string", v),
    }
}

/// Applies an `#:encoding NAME` keyword argument found in `rest`.
fn apply_encoding_option(port: Value, rest: &[Value]) {
    let mut i = 0;
    while i + 1 < rest.len() {
        let is_encoding = rest[i].get::<crate::value::Keyword>().and_then(|k| k.symbol.symbol_name()) == Some("encoding");
        if is_encoding && let (Some(p), Some(name)) = (as_port(port), rest[i + 1].as_string()) {
            p.encoding.set(Encoding::from_name(&name));
        }
        i += 1;
    }
}

fn char_or_eof(c: Option<char>) -> Value {
    c.map_or(Value::EOF, Value::char)
}

/// Reads up to and excluding a newline; `None` at end of input.
pub fn read_line(port: &Port) -> Option<String> {
    port.peek_char()?;
    let mut line = String::new();
    while let Some(c) = port.read_char() {
        if c == '\n' {
            break;
        }
        line.push(c);
    }
    Some(line)
}

pub(crate) fn init() {
    use crate::prim;

    prim!("current-input-port", 0, 0, false, |_| Ok(current_input_port()));
    prim!("current-output-port", 0, 0, false, |_| Ok(current_output_port()));
    prim!("current-error-port", 0, 0, false, |_| Ok(current_error_port()));
    prim!("current-warning-port", 0, 0, false, |_| Ok(current(WARN)));
    prim!("set-current-input-port", 1, 0, false, |a| Ok(set_current(IN, a[0])));
    prim!("set-current-output-port", 1, 0, false, |a| Ok(set_current(OUT, a[0])));
    prim!("set-current-error-port", 1, 0, false, |a| Ok(set_current(ERR, a[0])));

    prim!("port?", 1, 0, false, |a| Ok(Value::bool(as_port(a[0]).is_some())));
    prim!("input-port?", 1, 0, false, |a| Ok(Value::bool(as_port(a[0]).is_some_and(Port::is_input))));
    prim!("output-port?", 1, 0, false, |a| Ok(Value::bool(as_port(a[0]).is_some_and(Port::is_output))));
    prim!("port-closed?", 1, 0, false, |a| Ok(Value::bool(as_port(a[0]).is_some_and(|p| p.closed.get()))));
    prim!("eof-object?", 1, 0, false, |a| Ok(Value::bool(a[0] == Value::EOF)));
    prim!("eof-object", 0, 0, false, |_| Ok(Value::EOF));

    prim!("open-input-string", 1, 0, false, |a| Ok(open_input_string(&string_arg("open-input-string", 1, a[0])?)));
    prim!("open-output-string", 0, 0, false, |_| Ok(open_output_string()));
    prim!("get-output-string", 1, 0, false, |a| {
        match as_port(a[0]).and_then(Port::buffer_contents) {
            Some(s) => Ok(Value::string(s)),
            None => error::wrong_type_expecting("get-output-string", 1, "string port", a[0]),
        }
    });
    prim!("open-input-file", 1, 0, true, |a| {
        let port = open_input_file(&string_arg("open-input-file", 1, a[0])?)?;
        apply_encoding_option(port, &a[1..]);
        Ok(port)
    });
    prim!("open-output-file", 1, 0, true, |a| {
        let port = open_output_file(&string_arg("open-output-file", 1, a[0])?, false)?;
        apply_encoding_option(port, &a[1..]);
        Ok(port)
    });
    prim!("open-file", 2, 0, true, |a| {
        let path = string_arg("open-file", 1, a[0])?;
        let mode = string_arg("open-file", 2, a[1])?;
        let port = if mode.starts_with('r') { open_input_file(&path)? } else { open_output_file(&path, mode.starts_with('a'))? };
        // A "b" in the mode string selects a binary (Latin-1) port.
        if mode.contains('b')
            && let Some(p) = as_port(port)
        {
            p.encoding.set(Encoding::Latin1);
        }
        apply_encoding_option(port, &a[2..]);
        Ok(port)
    });
    prim!("open", 2, 1, false, |a| {
        let path = string_arg("open", 1, a[0])?;
        let flags = crate::prims::int_arg("open", 2, a[1])?;
        let mode = match a.get(2) {
            Some(&m) => crate::prims::int_arg("open", 3, m)?,
            None => 0o666,
        };
        open_with_flags(&path, flags, mode as u32)
    });
    prim!("close-port", 1, 0, false, |a| {
        if let Some(p) = as_port(a[0]) {
            p.close();
        }
        Ok(Value::TRUE)
    });
    // Guile's `close` also takes file descriptors; there are no raw
    // descriptors here, so closing one succeeds without effect.
    prim!("close", 1, 0, false, |a| {
        if let Some(p) = as_port(a[0]) {
            p.close();
            return Ok(Value::TRUE);
        }
        crate::prims::int_arg("close", 1, a[0])?;
        Ok(Value::TRUE)
    });
    prim!("close-input-port", 1, 0, false, |a| {
        if let Some(p) = as_port(a[0]) {
            p.close();
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("close-output-port", 1, 0, false, |a| {
        if let Some(p) = as_port(a[0]) {
            p.close();
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("force-output", 0, 1, false, |a| {
        out_port("force-output", a, 0)?.flush();
        Ok(Value::UNSPECIFIED)
    });
    prim!("flush-all-ports", 0, 0, false, |_| {
        flush_all();
        Ok(Value::UNSPECIFIED)
    });
    prim!("make-soft-port", 2, 0, false, |a| {
        // (make-soft-port #(write-char write-string flush read-char close) modes)
        let Some(procs) = a[0].get::<crate::value::Vector>() else {
            return error::wrong_type("make-soft-port", 1, a[0]);
        };
        if procs.len() < 5 {
            return error::wrong_type("make-soft-port", 1, a[0]);
        }
        let modes = string_arg("make-soft-port", 2, a[1])?;
        let reads = modes.contains('r') || modes.contains('+');
        let writes = modes.contains('w') || modes.contains('a') || modes.contains('+');
        let input = reads.then(|| Input { bytes: Cow::Owned(Vec::new()), pos: 0 });
        let output = writes.then(|| Sink::Soft(procs.get(0), procs.get(1), procs.get(2)));
        let port = Port::make(input, output, Value::FALSE);
        if reads && procs.get(3).is_true() {
            as_port(port).unwrap().soft_read.set(Some(procs.get(3)));
        }
        Ok(port)
    });
    prim!("%make-void-port", 1, 0, false, |_| Ok(Port::make(None, Some(Sink::Void), Value::FALSE)));

    prim!("read-char", 0, 1, false, |a| {
        let port = in_port("read-char", a, 0)?;
        let c = port.read_char();
        port.check()?;
        Ok(char_or_eof(c))
    });
    prim!("peek-char", 0, 1, false, |a| {
        let port = in_port("peek-char", a, 0)?;
        let c = port.peek_char();
        port.check()?;
        Ok(char_or_eof(c))
    });
    prim!("unread-char", 1, 1, false, |a| {
        let Some(c) = a[0].as_char() else { return error::wrong_type("unread-char", 1, a[0]) };
        in_port("unread-char", a, 1)?.unread_char(c);
        Ok(a[0])
    });
    prim!("unread-string", 2, 0, false, |a| {
        let s = string_arg("unread-string", 1, a[0])?;
        let port = in_port("unread-string", a, 1)?;
        for c in s.chars().rev() {
            port.unread_char(c);
        }
        Ok(a[0])
    });
    prim!("char-ready?", 0, 1, false, |_| Ok(Value::TRUE));
    prim!("read-line", 0, 2, false, |a| { Ok(read_line(in_port("read-line", a, 0)?).map_or(Value::EOF, Value::string)) });
    prim!("read-string", 0, 2, false, |a| {
        // Both (read-string [port]) and (read-string k [port]) occur.
        let port = match a.first() {
            Some(v) if v.is_fixnum() => in_port("read-string", a, 1)?,
            _ => in_port("read-string", a, 0)?,
        };
        match a.first().and_then(|v| v.as_fixnum()) {
            Some(k) => {
                let mut s = String::new();
                for _ in 0..k {
                    match port.read_char() {
                        Some(c) => s.push(c),
                        None => break,
                    }
                }
                Ok(Value::string(s))
            }
            None => Ok(Value::string(port.rest())),
        }
    });
    prim!("get-string-all", 1, 0, false, |a| Ok(Value::string(in_port("get-string-all", a, 0)?.rest())));
    prim!("read-delimited", 1, 2, false, |a| {
        let delims = string_arg("read-delimited", 1, a[0])?;
        let port = in_port("read-delimited", a, 1)?;
        if port.peek_char().is_none() {
            return Ok(Value::EOF);
        }
        let mut s = String::new();
        while let Some(c) = port.read_char() {
            if delims.contains(c) {
                break;
            }
            s.push(c);
        }
        Ok(Value::string(s))
    });
    prim!("read", 0, 1, false, |a| {
        let port = in_port("read", a, 0)?;
        let result = reader::read(port);
        port.check()?;
        result
    });

    // (ice-9 textual-ports) and (ice-9 binary-ports)
    prim!("get-char", 1, 0, false, |a| Ok(char_or_eof(in_port("get-char", a, 0)?.read_char())));
    prim!("lookahead-char", 1, 0, false, |a| Ok(char_or_eof(in_port("lookahead-char", a, 0)?.peek_char())));
    prim!("get-line", 1, 0, false, |a| Ok(read_line(in_port("get-line", a, 0)?).map_or(Value::EOF, Value::string)));
    prim!("get-string-n", 2, 0, false, |a| {
        let port = in_port("get-string-n", a, 0)?;
        let Some(n) = a[1].as_fixnum().filter(|n| *n >= 0) else { return error::wrong_type("get-string-n", 2, a[1]) };
        if n > 0 && port.peek_char().is_none() {
            return Ok(Value::EOF);
        }
        let mut s = String::new();
        for _ in 0..n {
            match port.read_char() {
                Some(c) => s.push(c),
                None => break,
            }
        }
        Ok(Value::string(s))
    });
    prim!("put-char", 2, 0, false, |a| {
        let Some(c) = a[1].as_char() else { return error::wrong_type("put-char", 2, a[1]) };
        let mut buf = [0u8; 4];
        out_port("put-char", a, 0)?.write_str(c.encode_utf8(&mut buf))?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("get-u8", 1, 0, false, |a| Ok(in_port("get-u8", a, 0)?.read_byte().map_or(Value::EOF, |b| Value::int(b as i64))));
    prim!("lookahead-u8", 1, 0, false, |a| {
        let port = in_port("lookahead-u8", a, 0)?;
        let pos = port.position();
        let byte = port.read_byte();
        port.set_position(pos);
        Ok(byte.map_or(Value::EOF, |b| Value::int(b as i64)))
    });
    prim!("get-bytevector-all", 1, 0, false, |a| {
        let port = in_port("get-bytevector-all", a, 0)?;
        let mut input = port.input.borrow_mut();
        let input = input.as_mut().expect("input port");
        if input.pos >= input.bytes.len() {
            return Ok(Value::EOF);
        }
        let bytes = input.bytes[input.pos..].to_vec();
        input.pos = input.bytes.len();
        Ok(crate::bytevector::make(bytes))
    });
    prim!("get-bytevector-n", 2, 0, false, |a| {
        let port = in_port("get-bytevector-n", a, 0)?;
        let Some(n) = a[1].as_fixnum().filter(|n| *n >= 0) else { return error::wrong_type("get-bytevector-n", 2, a[1]) };
        let mut input = port.input.borrow_mut();
        let input = input.as_mut().expect("input port");
        if n > 0 && input.pos >= input.bytes.len() {
            return Ok(Value::EOF);
        }
        let end = (input.pos + n as usize).min(input.bytes.len());
        let bytes = input.bytes[input.pos..end].to_vec();
        input.pos = end;
        Ok(crate::bytevector::make(bytes))
    });
    prim!("put-u8", 2, 0, false, |a| {
        let Some(b) = a[1].as_fixnum().filter(|b| (0..=255).contains(b)) else { return error::wrong_type("put-u8", 2, a[1]) };
        out_port("put-u8", a, 0)?.write_bytes(&[b as u8])?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("put-bytevector", 2, 2, false, |a| {
        let Some(bv) = crate::bytevector::as_bytevector(a[1]) else { return error::wrong_type("put-bytevector", 2, a[1]) };
        let bytes = bv.bytes.borrow();
        let start = a.get(2).and_then(|v| v.as_fixnum()).unwrap_or(0).clamp(0, bytes.len() as i64) as usize;
        let count = a.get(3).and_then(|v| v.as_fixnum()).unwrap_or((bytes.len() - start) as i64).max(0) as usize;
        out_port("put-bytevector", a, 0)?.write_bytes(&bytes[start..(start + count).min(bytes.len())])?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("open-bytevector-input-port", 1, 1, false, |a| match crate::bytevector::as_bytevector(a[0]) {
        Some(bv) => {
            let port = open_input_bytes(bv.bytes.borrow().clone(), Value::FALSE);
            as_port(port).expect("port").encoding.set(Encoding::Latin1);
            Ok(port)
        }
        None => error::wrong_type("open-bytevector-input-port", 1, a[0]),
    });
    // Returns the port and a procedure that yields (and clears) its contents.
    prim!("open-bytevector-output-port", 0, 1, false, |_| {
        let port = open_output_string();
        as_port(port).expect("port").encoding.set(Encoding::Latin1);
        let get = crate::prims::native("bytevector-output-port-contents", move |_| {
            let p = as_port(port).expect("port");
            let bytes = match p.output.borrow_mut().as_mut() {
                Some(Sink::Buffer(buf)) => std::mem::take(buf),
                _ => Vec::new(),
            };
            Ok(crate::bytevector::make(bytes))
        });
        Ok(Value::values(&[port, get]))
    });
    prim!("drain-input", 1, 0, false, |a| Ok(Value::string(in_port("drain-input", a, 0)?.drain())));
    prim!("file-port?", 1, 0, false, |a| {
        Ok(Value::bool(as_port(a[0]).is_some_and(|p| {
            matches!(p.output.borrow().as_ref(), Some(Sink::File(_) | Sink::Process(_) | Sink::Stdout | Sink::Stderr))
                || (p.is_input() && p.name.get().is_true())
        })))
    });

    prim!("write-char", 1, 1, false, |a| {
        let Some(c) = a[0].as_char() else { return error::wrong_type("write-char", 1, a[0]) };
        let mut buf = [0u8; 4];
        out_port("write-char", a, 1)?.write_str(c.encode_utf8(&mut buf))?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("write-string", 1, 1, false, |a| {
        out_port("write-string", a, 1)?.write_str(&string_arg("write-string", 1, a[0])?)?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("put-string", 2, 0, false, |a| {
        out_port("put-string", a, 0)?.write_str(&string_arg("put-string", 2, a[1])?)?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("display", 1, 1, false, |a| {
        out_port("display", a, 1)?.write_str(&printer::display_string(a[0]))?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("write", 1, 1, false, |a| {
        out_port("write", a, 1)?.write_str(&printer::write_string(a[0]))?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("newline", 0, 1, false, |a| {
        out_port("newline", a, 0)?.write_str("\n")?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("write-line", 1, 1, false, |a| {
        let port = out_port("write-line", a, 1)?;
        port.write_str(&printer::display_string(a[0]))?;
        port.write_str("\n")?;
        Ok(Value::UNSPECIFIED)
    });

    prim!("port-line", 1, 0, false, |a| match as_port(a[0]) {
        Some(p) => Ok(Value::int(p.line.get())),
        None => error::wrong_type("port-line", 1, a[0]),
    });
    prim!("port-column", 1, 0, false, |a| match as_port(a[0]) {
        Some(p) => Ok(Value::int(if p.is_input() { p.column.get() } else { p.out_column.get() })),
        None => error::wrong_type("port-column", 1, a[0]),
    });
    prim!("set-port-line!", 2, 0, false, |a| match (as_port(a[0]), a[1].as_fixnum()) {
        (Some(p), Some(n)) => {
            p.line.set(n);
            Ok(Value::UNSPECIFIED)
        }
        _ => error::wrong_type("set-port-line!", 1, a[0]),
    });
    prim!("set-port-column!", 2, 0, false, |a| match (as_port(a[0]), a[1].as_fixnum()) {
        (Some(p), Some(n)) => {
            p.column.set(n);
            Ok(Value::UNSPECIFIED)
        }
        _ => error::wrong_type("set-port-column!", 1, a[0]),
    });
    prim!("port-filename", 1, 0, false, |a| match as_port(a[0]) {
        Some(p) => Ok(p.name.get()),
        None => error::wrong_type("port-filename", 1, a[0]),
    });
    prim!("set-port-filename!", 2, 0, false, |a| match as_port(a[0]) {
        Some(p) => {
            p.name.set(a[1]);
            Ok(Value::UNSPECIFIED)
        }
        None => error::wrong_type("set-port-filename!", 1, a[0]),
    });
    prim!("ftell", 1, 0, false, |a| match as_port(a[0]) {
        Some(p) => Ok(Value::int(p.position() as i64)),
        None => error::wrong_type("ftell", 1, a[0]),
    });
    prim!("seek", 3, 0, false, |a| match (as_port(a[0]), a[1].as_fixnum(), a[2].as_fixnum()) {
        (Some(p), Some(offset), Some(whence)) => {
            let base = match whence {
                0 => 0,
                1 => p.position() as i64,
                _ => p.input.borrow().as_ref().map_or(0, |i| i.bytes.len() as i64),
            };
            p.set_position((base + offset).max(0) as usize);
            Ok(Value::int(p.position() as i64))
        }
        _ => error::wrong_type("seek", 1, a[0]),
    });
    crate::module::defvar("SEEK_SET", Value::fixnum(0));
    crate::module::defvar("SEEK_CUR", Value::fixnum(1));
    crate::module::defvar("SEEK_END", Value::fixnum(2));
    prim!("set-port-encoding!", 2, 0, false, |a| match (as_port(a[0]), a[1].as_string()) {
        (Some(p), Some(name)) => {
            p.encoding.set(Encoding::from_name(&name));
            Ok(Value::UNSPECIFIED)
        }
        (None, _) => error::wrong_type("set-port-encoding!", 1, a[0]),
        (_, None) => error::wrong_type("set-port-encoding!", 2, a[1]),
    });
    prim!("set-port-conversion-strategy!", 2, 0, false, |_| Ok(Value::UNSPECIFIED));
    prim!("port-encoding", 1, 0, false, |a| match as_port(a[0]) {
        Some(p) => Ok(Value::str(p.encoding.get().name())),
        None => error::wrong_type("port-encoding", 1, a[0]),
    });
    prim!("setvbuf", 2, 1, false, |_| Ok(Value::UNSPECIFIED));
    prim!("isatty?", 1, 0, false, |_| Ok(Value::FALSE));
    prim!("fileno", 1, 0, false, |a| {
        let port = as_port(a[0]);
        Ok(Value::int(match port.and_then(|p| p.output.borrow().as_ref().map(|s| matches!(s, Sink::Stderr))) {
            Some(true) => 2,
            Some(false) => 1,
            None => 0,
        }))
    });

    prim!("with-output-to-string", 1, 0, false, |a| {
        let thunk = a[0];
        Ok(Value::string(with_output_to_string(|| apply(thunk, &[]))?))
    });
    prim!("call-with-output-string", 1, 0, false, |a| {
        let port = open_output_string();
        apply(a[0], &[port])?;
        Ok(Value::string(as_port(port).unwrap().buffer_contents().unwrap_or_default()))
    });
    prim!("with-input-from-string", 2, 0, false, |a| {
        let port = open_input_string(&string_arg("with-input-from-string", 1, a[0])?);
        let thunk = a[1];
        with_current(IN, port, || apply(thunk, &[]))
    });
    prim!("call-with-input-string", 2, 0, false, |a| {
        let port = open_input_string(&string_arg("call-with-input-string", 1, a[0])?);
        apply(a[1], &[port])
    });
    prim!("with-output-to-port", 2, 0, false, |a| {
        let thunk = a[1];
        with_current(OUT, a[0], || apply(thunk, &[]))
    });
    prim!("with-error-to-port", 2, 0, false, |a| {
        let thunk = a[1];
        with_current(ERR, a[0], || apply(thunk, &[]))
    });
    prim!("with-input-from-port", 2, 0, false, |a| {
        let thunk = a[1];
        with_current(IN, a[0], || apply(thunk, &[]))
    });
    prim!("call-with-input-file", 2, 0, true, |a| {
        let port = open_input_file(&string_arg("call-with-input-file", 1, a[0])?)?;
        apply_encoding_option(port, &a[2..]);
        let result = apply(a[1], &[port]);
        as_port(port).unwrap().close();
        result
    });
    prim!("call-with-output-file", 2, 0, true, |a| {
        let port = open_output_file(&string_arg("call-with-output-file", 1, a[0])?, false)?;
        apply_encoding_option(port, &a[2..]);
        let result = apply(a[1], &[port]);
        as_port(port).unwrap().close();
        result
    });
    prim!("with-input-from-file", 2, 0, true, |a| {
        let port = open_input_file(&string_arg("with-input-from-file", 1, a[0])?)?;
        let thunk = a[1];
        with_current(IN, port, || apply(thunk, &[]))
    });
    prim!("with-output-to-file", 2, 0, true, |a| {
        let port = open_output_file(&string_arg("with-output-to-file", 1, a[0])?, false)?;
        let thunk = a[1];
        let result = with_current(OUT, port, || apply(thunk, &[]));
        as_port(port).unwrap().close();
        result
    });
}
