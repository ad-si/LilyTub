//! `(ice-9 popen)`: pipes from and to subprocesses.
//!
//! An input pipe reads all of the subprocess's output when it is opened
//! (the subprocess has then exited); an output pipe writes to the
//! subprocess's standard input until it is closed.  Pipes that both read
//! and write (`OPEN_BOTH`) are not supported.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::process::{Child, Command, ExitStatus, Stdio};

use crate::error::{self, R};
use crate::module::defvar;
use crate::port::{as_port, flush_all, open_input_bytes, open_output_process};
use crate::prim;
use crate::prims::string_arg;
use crate::value::Value;

enum Pipe {
    /// The subprocess of an output pipe.
    Running(Child),
    /// The wait status of the subprocess of an input pipe.
    Exited(i64),
}

thread_local! {
    /// The subprocesses of the open pipes, by port address.
    static PIPES: RefCell<HashMap<usize, Pipe>> = RefCell::new(HashMap::new());
}

/// A wait status as `waitpid` reports it: the exit code in the second
/// byte, or the signal in the low bits.
fn wait_status(status: ExitStatus) -> i64 {
    if let Some(code) = status.code() {
        return i64::from(code) << 8;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return i64::from(signal & 0x7f);
        }
    }
    1
}

/// What the child of a failed `execvp` does.
const EXEC_FAILED: i64 = 127 << 8;

fn port_key(port: Value) -> usize {
    as_port(port).map_or(0, |p| p as *const _ as usize)
}

/// `open-pipe*`: runs `program` with `args` and connects a port to it.
fn open_pipe(subr: &str, mode: &str, program: &str, args: &[String]) -> R {
    flush_all();
    let mut command = Command::new(program);
    command.args(args);
    match mode {
        "r" => {
            command.stdout(Stdio::piped());
            let (bytes, status) = match command.spawn() {
                Ok(mut child) => {
                    let mut bytes = Vec::new();
                    if let Some(mut out) = child.stdout.take() {
                        let _ = out.read_to_end(&mut bytes);
                    }
                    (bytes, child.wait().map_or(EXEC_FAILED, wait_status))
                }
                Err(_) => (Vec::new(), EXEC_FAILED),
            };
            let port = open_input_bytes(bytes, Value::FALSE);
            PIPES.with(|p| p.borrow_mut().insert(port_key(port), Pipe::Exited(status)));
            Ok(port)
        }
        "w" => {
            command.stdin(Stdio::piped());
            let mut child = match command.spawn() {
                Ok(child) => child,
                Err(e) => return error::system(subr, &e),
            };
            let Some(stdin) = child.stdin.take() else { return error::misc(subr, "cannot open pipe", &[]) };
            let port = open_output_process(stdin);
            PIPES.with(|p| p.borrow_mut().insert(port_key(port), Pipe::Running(child)));
            Ok(port)
        }
        _ => error::misc(subr, "unsupported pipe mode: ~S", &[Value::str(mode)]),
    }
}

fn shell_args(command: String) -> Vec<String> {
    vec!["-c".to_owned(), command]
}

pub(crate) fn init() {
    defvar("OPEN_READ", Value::str("r"));
    defvar("OPEN_WRITE", Value::str("w"));
    defvar("OPEN_BOTH", Value::str("r+"));
    prim!("open-pipe*", 2, 0, true, |a| {
        let mode = string_arg("open-pipe*", 1, a[0])?;
        let program = string_arg("open-pipe*", 2, a[1])?;
        let mut args = Vec::new();
        for (i, v) in a.iter().enumerate().skip(2) {
            args.push(string_arg("open-pipe*", i + 1, *v)?);
        }
        open_pipe("open-pipe*", &mode, &program, &args)
    });
    prim!("open-pipe", 2, 0, false, |a| {
        let command = string_arg("open-pipe", 1, a[0])?;
        let mode = string_arg("open-pipe", 2, a[1])?;
        open_pipe("open-pipe", &mode, "/bin/sh", &shell_args(command))
    });
    prim!("open-input-pipe", 1, 0, false, |a| {
        let command = string_arg("open-input-pipe", 1, a[0])?;
        open_pipe("open-input-pipe", "r", "/bin/sh", &shell_args(command))
    });
    prim!("open-output-pipe", 1, 0, false, |a| {
        let command = string_arg("open-output-pipe", 1, a[0])?;
        open_pipe("open-output-pipe", "w", "/bin/sh", &shell_args(command))
    });
    prim!("close-pipe", 1, 0, false, |a| {
        let Some(port) = as_port(a[0]) else { return error::wrong_type("close-pipe", 1, a[0]) };
        port.close();
        let Some(pipe) = PIPES.with(|p| p.borrow_mut().remove(&port_key(a[0]))) else {
            return error::misc("close-pipe", "bad pipe", &[]);
        };
        let status = match pipe {
            Pipe::Exited(status) => status,
            Pipe::Running(mut child) => child.wait().map_or(EXEC_FAILED, wait_status),
        };
        Ok(Value::int(status))
    });
}
