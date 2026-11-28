//! Time tracing in the Chrome trace-event format (flower/time-tracer.cc,
//! lily/time-tracer-scheme.cc).  Events are buffered until an output file
//! is chosen with `-dtime-trace-file`, or dropped when tracing is disabled.

use std::cell::RefCell;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::time::Instant;

use lilytub_scheme::{Value, prim};

use crate::scm::assert_type;
use crate::warn;

struct TimeTracer {
    buffered_output: String,
    enabled: bool,
    pid: u32,
    file: Option<File>,
    /// Timestamps count from the first event; only differences matter.
    epoch: Option<Instant>,
}

thread_local! {
    static TRACER: RefCell<TimeTracer> =
        const { RefCell::new(TimeTracer { buffered_output: String::new(), enabled: true, pid: 0, file: None, epoch: None }) };
}

impl TimeTracer {
    fn now_us(&mut self) -> u128 {
        self.epoch.get_or_insert_with(Instant::now).elapsed().as_micros()
    }

    fn trace(&mut self, text: &str) {
        match &mut self.file {
            Some(file) => {
                if file.write_all(text.as_bytes()).is_err() {
                    warn::error("failed to write to time-trace file", "");
                }
            }
            None => self.buffered_output.push_str(text),
        }
    }

    fn begin(&mut self, prefix: &str, name: &str, arg: &str) {
        let ts = self.now_us();
        let pid = self.pid;
        let args = if arg.is_empty() { String::new() } else { format!(",\"args\":{{\"arg\":\"{arg}\"}}") };
        self.trace(&format!("{prefix}{{\"ts\":{ts},\"pid\":{pid},\"tid\":0,\"ph\":\"B\",\"name\":\"{name}\"{args}}},\n"));
    }

    fn end(&mut self, arg: &str, suffix: &str) {
        let ts = self.now_us();
        let pid = self.pid;
        let args = if arg.is_empty() { String::new() } else { format!(",\"args\":{{\"arg\":\"{arg}\"}}") };
        self.trace(&format!("{{\"ts\":{ts},\"pid\":{pid},\"tid\":0,\"ph\":\"E\"{args}}}{suffix}\n"));
    }

    fn instant(&mut self, name: &str) {
        if !self.enabled {
            return;
        }
        let ts = self.now_us();
        let pid = self.pid;
        self.trace(&format!("{{\"ts\":{ts},\"pid\":{pid},\"tid\":0,\"ph\":\"i\",\"name\":\"{name}\",\"s\":\"t\"}},\n"));
    }

    /// Copies the events of a finished trace file into this trace.
    fn include_file(&mut self, name: &str) -> bool {
        if !self.enabled {
            warn::programming_error("cannot include time-trace file with tracing disabled", "");
            return false;
        }
        if self.file.is_none() {
            self.instant(&format!("unwilling to buffer included time-trace file {name} in memory; skipping"));
            return false;
        }
        let mut included = match File::open(name) {
            Ok(f) => f,
            Err(e) => {
                let errno = e.raw_os_error().unwrap_or(0);
                self.instant(&format!("failed to open included time-trace file {name} (errno={errno}); skipping"));
                return false;
            }
        };
        // Does the input look complete?
        let end_pos = match included.seek(SeekFrom::End(-3)) {
            Ok(pos) => pos,
            Err(e) => {
                let errno = e.raw_os_error().unwrap_or(0);
                self.instant(&format!("failed to seek in included time-trace file {name} (errno={errno}); skipping"));
                return false;
            }
        };
        let mut tail = [0u8; 3];
        if included.read_exact(&mut tail).is_err() || &tail != b"\n]\n" {
            self.instant(&format!("included time-trace file {name} seems incomplete; skipping"));
            return false;
        }
        if let Err(e) = included.seek(SeekFrom::Start(0)) {
            let errno = e.raw_os_error().unwrap_or(0);
            self.instant(&format!("failed to rewind in included time-trace file {name} (errno={errno}); skipping"));
            return false;
        }
        let mut head = [0u8; 2];
        if included.read_exact(&mut head).is_err() || &head != b"[\n" {
            self.instant(&format!("included time-trace file {name} seems corrupt; skipping"));
            return false;
        }
        let mut body = vec![0u8; (end_pos - 2) as usize];
        if included.read_exact(&mut body).is_err() {
            self.instant(&format!("error reading included time-trace file {name}"));
            return false;
        }
        let file = self.file.as_mut().expect("trace file");
        if file.write_all(&body).is_err() {
            warn::error("failed to write to time-trace file", "");
        }
        // The final event of the included file is not followed by a comma.
        if file.write_all(b",\n").is_err() {
            self.instant(&format!("error writing time-trace data included from {name}"));
            return false;
        }
        true
    }
}

pub fn disable() {
    TRACER.with(|t| {
        let mut t = t.borrow_mut();
        if !t.enabled {
            return;
        }
        if t.file.is_some() {
            warn::programming_error("cannot disable Time_tracer after starting output", "");
            return;
        }
        t.enabled = false;
        t.buffered_output.clear();
    });
}

/// Directs the trace to a file, writing out what was buffered so far.
pub fn set_file(name: &str) -> bool {
    TRACER.with(|t| {
        let mut t = t.borrow_mut();
        if !t.enabled {
            warn::programming_error("cannot enable Time_tracer after disabling", "");
            return false;
        }
        if t.file.is_some() {
            warn::programming_error("cannot change Time_tracer output file", "");
            return false;
        }
        let Ok(mut file) = File::create(name) else { return false };
        if !t.buffered_output.is_empty() {
            if file.write_all(t.buffered_output.as_bytes()).is_err() {
                warn::error("failed to write to time-trace file", "");
            }
            t.buffered_output.clear();
        }
        t.file = Some(file);
        true
    })
}

/// Starts the trace, or restarts it in a child process after forking.
pub fn log_first_begin_event(name: &str) {
    TRACER.with(|t| {
        let mut t = t.borrow_mut();
        if !t.enabled {
            return;
        }
        let pid = lilytub_scheme::process_id();
        if t.pid == 0 {
            t.pid = pid;
        } else if t.pid != pid {
            // Dissociate from the parent's state.
            t.pid = pid;
            t.file = None;
            t.buffered_output.clear();
        } else {
            warn::programming_error("Time_tracer already logged first event", "");
            return;
        }
        t.begin("[\n", name, "");
    });
}

pub fn log_begin_event(name: &str, arg: &str) {
    TRACER.with(|t| {
        let mut t = t.borrow_mut();
        if t.enabled {
            t.begin("", name, arg);
        }
    });
}

pub fn log_end_event(arg: &str) {
    TRACER.with(|t| {
        let mut t = t.borrow_mut();
        if t.enabled {
            t.end(arg, ",");
        }
    });
}

pub fn log_final_end_event() {
    TRACER.with(|t| {
        let mut t = t.borrow_mut();
        if !t.enabled {
            return;
        }
        t.end("", "\n]");
        t.pid = 0;
        t.file = None;
        t.buffered_output.clear();
    });
}

pub fn log_instant_event(name: &str) {
    TRACER.with(|t| t.borrow_mut().instant(name));
}

/// A duration slice that ends when the value is dropped.
#[must_use]
pub struct ScopedSlice(());

impl Drop for ScopedSlice {
    fn drop(&mut self) {
        log_end_event("");
    }
}

pub fn log_scope(name: &str) -> ScopedSlice {
    log_begin_event(name, "");
    ScopedSlice(())
}

pub fn log_scope_with_arg(name: &str, arg: &str) -> ScopedSlice {
    log_begin_event(name, arg);
    ScopedSlice(())
}

pub(crate) fn init() {
    prim!("ly:time-tracer-restart", 1, 0, false, |a| {
        assert_type(a[0].is_string(), "ly_time_tracer_restart", 1, a[0], "string")?;
        log_first_begin_event(&a[0].as_string().unwrap_or_default());
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:time-tracer-set-file", 1, 0, false, |a| {
        if a[0].is_true() {
            assert_type(a[0].is_string(), "ly_time_tracer_set_file", 1, a[0], "string")?;
            let name = a[0].as_string().unwrap_or_default();
            if !set_file(&name) {
                warn::error(&format!("failed redirecting time-trace output to `{name}'"), "");
            }
        } else {
            disable();
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:time-tracer-stop", 0, 0, false, |_| {
        log_final_end_event();
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:time-tracer-include-and-remove-file", 1, 0, false, |a| {
        assert_type(a[0].is_string(), "ly_time_tracer_include_and_remove_file", 1, a[0], "string")?;
        let name = a[0].as_string().unwrap_or_default();
        let _slice = log_scope(&format!("Include time-trace {name}"));
        if TRACER.with(|t| t.borrow_mut().include_file(&name)) {
            let _ = std::fs::remove_file(&name);
        }
        Ok(Value::UNSPECIFIED)
    });
}
