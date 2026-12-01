//! Operating system interface: files, environment, time, processes,
//! random numbers.

use std::cell::{Cell, RefCell};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::error::{self, R};
use crate::module::{self, defvar};
use crate::prims::strftime::{Tm, strftime};
use crate::prims::{int_arg, opt_arg, string_arg};
use crate::value::{Object, Value};
use crate::{number, prim, sym};

thread_local! {
    static START: Instant = Instant::now();
    static RANDOM_STATE: Cell<u64> = const { Cell::new(0x853c_49e6_748f_ea9b) };
    /// The working directory, as last returned by `getcwd`.
    static CWD: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// A `seed->random-state` object.
struct RandomState {
    state: Cell<u64>,
}

impl Object for RandomState {
    fn type_name(&self) -> &'static str {
        "random-state"
    }
}

fn next_u64(state: &Cell<u64>) -> u64 {
    // splitmix64
    let mut z = state.get().wrapping_add(0x9e37_79b9_7f4a_7c15);
    state.set(z);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn with_state<T>(a: &[Value], idx: usize, f: impl FnOnce(&Cell<u64>) -> T) -> T {
    let explicit = opt_arg(a, idx).or_else(|| module::module_ref(module::core_module(), sym!("*random-state*")));
    match explicit.and_then(|v| v.downcast::<RandomState>()) {
        Some(rs) => f(&rs.state),
        None => RANDOM_STATE.with(|s| f(s)),
    }
}

fn io_error<T>(subr: &str, e: &std::io::Error, path: &str) -> R<T> {
    let message = match e.kind() {
        std::io::ErrorKind::NotFound => "No such file or directory".to_owned(),
        std::io::ErrorKind::PermissionDenied => "Permission denied".to_owned(),
        std::io::ErrorKind::AlreadyExists => "File exists".to_owned(),
        _ => e.to_string(),
    };
    error::scm_error(
        sym!("system-error"),
        subr,
        "~A: ~S",
        Value::list(&[Value::str(&message), Value::str(path)]),
        Value::list(&[Value::int(e.raw_os_error().unwrap_or(0) as i64)]),
    )
}

fn unit<E>(subr: &str, path: &str, result: Result<(), E>) -> R
where
    E: Into<std::io::Error>,
{
    match result {
        Ok(()) => Ok(Value::UNSPECIFIED),
        Err(e) => io_error(subr, &e.into(), path),
    }
}

fn epoch_seconds(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// `stat` result as a vector in Guile's field order.
fn stat_vector(meta: &std::fs::Metadata) -> Value {
    #[cfg(unix)]
    let (dev, ino, mode, nlink, uid, gid, rdev) = {
        use std::os::unix::fs::MetadataExt;
        (
            meta.dev() as i64,
            meta.ino() as i64,
            meta.mode() as i64,
            meta.nlink() as i64,
            meta.uid() as i64,
            meta.gid() as i64,
            meta.rdev() as i64,
        )
    };
    #[cfg(not(unix))]
    let (dev, ino, mode, nlink, uid, gid, rdev) = (0i64, 0i64, 0o644i64, 1i64, 0i64, 0i64, 0i64);
    let kind = if meta.is_dir() {
        "directory"
    } else if meta.file_type().is_symlink() {
        "symlink"
    } else if meta.is_file() {
        "regular"
    } else {
        "unknown"
    };
    let time = |t: std::io::Result<SystemTime>| Value::int(t.map_or(0, epoch_seconds));
    Value::vector(vec![
        Value::int(dev),
        Value::int(ino),
        Value::int(mode),
        Value::int(nlink),
        Value::int(uid),
        Value::int(gid),
        Value::int(rdev),
        Value::int(meta.len() as i64),
        time(meta.accessed()),
        time(meta.modified()),
        time(meta.created()),
        Value::int(4096),
        Value::int(meta.len().div_ceil(512) as i64),
        crate::intern(kind),
        Value::int(mode & 0o7777),
    ])
}

fn stat_field(subr: &'static str, a: &[Value], index: usize) -> R {
    match a[0].get::<crate::value::Vector>() {
        Some(v) if v.len() > index => Ok(v.get(index)),
        _ => error::wrong_type(subr, 1, a[0]),
    }
}

/// Splits seconds since the epoch into broken-down UTC time.
fn civil_time(secs: i64) -> [i64; 9] {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Howard Hinnant's days-to-civil algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let cumulative = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let yday = cumulative[(m - 1) as usize] + d - 1 + if leap && m > 2 { 1 } else { 0 };
    let wday = (days + 4).rem_euclid(7);
    [rem % 60, (rem / 60) % 60, rem / 3600, d, m - 1, year - 1900, wday, yday, 0]
}

fn tm_vector(secs: i64) -> Value {
    let fields = civil_time(secs);
    let mut items: Vec<Value> = fields.iter().map(|f| Value::int(*f)).collect();
    items.push(Value::fixnum(0));
    items.push(Value::str("UTC"));
    Value::vector(items)
}

fn run_command(program: &str, args: &[String]) -> i64 {
    crate::port::flush_all();
    match std::process::Command::new(program).args(args).status() {
        // Encoded like a wait(2) status: exit code in the high byte.
        Ok(status) => match status.code() {
            Some(code) => (code as i64) << 8,
            None => 1,
        },
        Err(_) => 127 << 8,
    }
}

pub(crate) fn init() {
    prim!("command-line", 0, 0, false, |_| { Ok(module::module_ref(module::core_module(), sym!("%command-line")).unwrap_or(Value::NIL)) });
    prim!("program-arguments", 0, 0, false, |_| {
        Ok(module::module_ref(module::core_module(), sym!("%command-line")).unwrap_or(Value::NIL))
    });
    defvar("%command-line", Value::list(&[Value::str("lilytub")]));

    prim!("getenv", 1, 0, false, |a| { Ok(std::env::var(string_arg("getenv", 1, a[0])?).map_or(Value::FALSE, |v| Value::str(&v))) });
    prim!("setenv", 2, 0, false, |a| {
        let name = string_arg("setenv", 1, a[0])?;
        // SAFETY: the interpreter is single-threaded and no other thread
        // reads the environment concurrently.
        unsafe {
            match a[1].as_string() {
                Some(value) => std::env::set_var(name, value),
                None => std::env::remove_var(name),
            }
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("unsetenv", 1, 0, false, |a| {
        let name = string_arg("unsetenv", 1, a[0])?;
        // SAFETY: as for `setenv`.
        unsafe { std::env::remove_var(name) };
        Ok(Value::UNSPECIFIED)
    });
    prim!("environ", 0, 0, false, |_| {
        Ok(Value::list(&std::env::vars().map(|(k, v)| Value::string(format!("{k}={v}"))).collect::<Vec<_>>()))
    });
    // `getcwd` is slow on macOS (it opens the directory), and LilyPond's
    // point-and-click links ask for it for every grob; only `chdir`
    // changes it once Scheme runs.
    prim!("getcwd", 0, 0, false, |_| {
        if let Some(dir) = CWD.with(|c| c.borrow().clone()) {
            return Ok(Value::str(&dir));
        }
        match std::env::current_dir() {
            Ok(dir) => {
                let dir = dir.to_string_lossy().into_owned();
                CWD.with(|c| *c.borrow_mut() = Some(dir.clone()));
                Ok(Value::str(&dir))
            }
            Err(e) => io_error("getcwd", &e, "."),
        }
    });
    prim!("chdir", 1, 0, false, |a| {
        let path = string_arg("chdir", 1, a[0])?;
        CWD.with(|c| *c.borrow_mut() = None);
        unit("chdir", &path, std::env::set_current_dir(&path))
    });
    prim!("getpid", 0, 0, false, |_| Ok(Value::int(crate::process_id() as i64)));
    prim!("uname", 0, 0, false, |_| {
        let sysname = match std::env::consts::OS {
            "macos" => "Darwin",
            "linux" => "Linux",
            "windows" => "Windows",
            "freebsd" => "FreeBSD",
            // `std::env::consts::OS` is empty on wasm32-wasip1.
            _ if cfg!(target_os = "wasi") => "WASI",
            other => other,
        };
        Ok(Value::vector(vec![
            Value::str(sysname),
            Value::str("localhost"),
            Value::str(""),
            Value::str(""),
            Value::str(std::env::consts::ARCH),
        ]))
    });
    prim!("utsname:sysname", 1, 0, false, |a| stat_field("utsname:sysname", a, 0));
    prim!("utsname:nodename", 1, 0, false, |a| stat_field("utsname:nodename", a, 1));
    prim!("utsname:release", 1, 0, false, |a| stat_field("utsname:release", a, 2));
    prim!("utsname:version", 1, 0, false, |a| stat_field("utsname:version", a, 3));
    prim!("utsname:machine", 1, 0, false, |a| stat_field("utsname:machine", a, 4));
    prim!("gethostname", 0, 0, false, |_| Ok(Value::str("localhost")));
    prim!("getlogin", 0, 0, false, |_| Ok(std::env::var("USER").map_or(Value::FALSE, |u| Value::str(&u))));
    prim!("version", 0, 0, false, |_| Ok(Value::str("3.0.10")));
    prim!("major-version", 0, 0, false, |_| Ok(Value::str("3")));
    prim!("minor-version", 0, 0, false, |_| Ok(Value::str("0")));
    prim!("micro-version", 0, 0, false, |_| Ok(Value::str("10")));
    prim!("effective-version", 0, 0, false, |_| Ok(Value::str("3.0")));
    prim!("provided?", 1, 0, false, |_| Ok(Value::FALSE));
    prim!("provide", 1, 0, false, |_| Ok(Value::UNSPECIFIED));

    prim!("file-exists?", 1, 0, false, |a| Ok(Value::bool(std::path::Path::new(&string_arg("file-exists?", 1, a[0])?).exists())));
    prim!("file-is-directory?", 1, 0, false, |a| {
        Ok(Value::bool(std::path::Path::new(&string_arg("file-is-directory?", 1, a[0])?).is_dir()))
    });
    prim!("access?", 2, 0, false, |a| Ok(Value::bool(std::path::Path::new(&string_arg("access?", 1, a[0])?).exists())));
    defvar("R_OK", Value::fixnum(4));
    defvar("W_OK", Value::fixnum(2));
    defvar("X_OK", Value::fixnum(1));
    defvar("F_OK", Value::fixnum(0));
    prim!("delete-file", 1, 0, false, |a| {
        let path = string_arg("delete-file", 1, a[0])?;
        unit("delete-file", &path, std::fs::remove_file(&path))
    });
    prim!("rename-file", 2, 0, false, |a| {
        let from = string_arg("rename-file", 1, a[0])?;
        let to = string_arg("rename-file", 2, a[1])?;
        unit("rename-file", &from, std::fs::rename(&from, &to))
    });
    prim!("copy-file", 2, 0, false, |a| {
        let from = string_arg("copy-file", 1, a[0])?;
        let to = string_arg("copy-file", 2, a[1])?;
        unit("copy-file", &from, std::fs::copy(&from, &to).map(|_| ()))
    });
    prim!("mkdir", 1, 1, false, |a| {
        let path = string_arg("mkdir", 1, a[0])?;
        unit("mkdir", &path, std::fs::create_dir(&path))
    });
    prim!("rmdir", 1, 0, false, |a| {
        let path = string_arg("rmdir", 1, a[0])?;
        unit("rmdir", &path, std::fs::remove_dir(&path))
    });
    prim!("stat", 1, 1, false, |a| {
        let path = string_arg("stat", 1, a[0])?;
        match std::fs::metadata(&path) {
            Ok(meta) => Ok(stat_vector(&meta)),
            Err(_) if opt_arg(a, 1).is_some_and(|v| v.is_false()) => Ok(Value::FALSE),
            Err(e) => io_error("stat", &e, &path),
        }
    });
    prim!("lstat", 1, 0, false, |a| {
        let path = string_arg("lstat", 1, a[0])?;
        match std::fs::symlink_metadata(&path) {
            Ok(meta) => Ok(stat_vector(&meta)),
            Err(e) => io_error("lstat", &e, &path),
        }
    });
    prim!("stat:dev", 1, 0, false, |a| stat_field("stat:dev", a, 0));
    prim!("stat:ino", 1, 0, false, |a| stat_field("stat:ino", a, 1));
    prim!("stat:mode", 1, 0, false, |a| stat_field("stat:mode", a, 2));
    prim!("stat:nlink", 1, 0, false, |a| stat_field("stat:nlink", a, 3));
    prim!("stat:uid", 1, 0, false, |a| stat_field("stat:uid", a, 4));
    prim!("stat:gid", 1, 0, false, |a| stat_field("stat:gid", a, 5));
    prim!("stat:size", 1, 0, false, |a| stat_field("stat:size", a, 7));
    prim!("stat:atime", 1, 0, false, |a| stat_field("stat:atime", a, 8));
    prim!("stat:mtime", 1, 0, false, |a| stat_field("stat:mtime", a, 9));
    prim!("stat:ctime", 1, 0, false, |a| stat_field("stat:ctime", a, 10));
    prim!("stat:type", 1, 0, false, |a| stat_field("stat:type", a, 13));
    prim!("stat:perms", 1, 0, false, |a| stat_field("stat:perms", a, 14));
    prim!("basename", 1, 1, false, |a| {
        let path = string_arg("basename", 1, a[0])?;
        // "/" and "//" are special, as POSIX's basename specifies.
        if path == "/" || path == "//" {
            return Ok(Value::str("/"));
        }
        let mut base = path[last_component(&path)..].to_owned();
        if let Some(suffix) = opt_arg(a, 1) {
            let suffix = string_arg("basename", 2, suffix)?;
            if base.len() > suffix.len() && base.ends_with(&suffix) {
                base.truncate(base.len() - suffix.len());
            }
        }
        Ok(Value::string(base))
    });
    prim!("dirname", 1, 0, false, |a| Ok(Value::string(dir_name(&string_arg("dirname", 1, a[0])?))));
    prim!("canonicalize-path", 1, 0, false, |a| {
        let path = string_arg("canonicalize-path", 1, a[0])?;
        match std::fs::canonicalize(&path) {
            Ok(p) => Ok(Value::str(&p.to_string_lossy())),
            Err(e) => io_error("canonicalize-path", &e, &path),
        }
    });
    prim!("absolute-file-name?", 1, 0, false, |a| {
        Ok(Value::bool(std::path::Path::new(&string_arg("absolute-file-name?", 1, a[0])?).is_absolute()))
    });
    prim!("parse-path", 1, 1, false, |a| {
        if a[0].is_false() {
            return Ok(opt_arg(a, 1).unwrap_or(Value::NIL));
        }
        let path = string_arg("parse-path", 1, a[0])?;
        Ok(Value::list(&path.split(':').map(Value::str).collect::<Vec<_>>()))
    });
    defvar("file-name-separator-string", Value::str("/"));
    prim!("file-name-separator?", 1, 0, false, |a| Ok(Value::bool(a[0].as_char() == Some('/'))));
    prim!("tmpnam", 0, 0, false, |_| {
        let n = RANDOM_STATE.with(next_u64);
        Ok(Value::string(std::env::temp_dir().join(format!("lilytub-{n:016x}")).to_string_lossy().into_owned()))
    });
    prim!("mkstemp!", 1, 1, false, |a| {
        let Some(template) = a[0].get::<crate::value::SString>() else { return error::wrong_type("mkstemp!", 1, a[0]) };
        let base = template.s.borrow().trim_end_matches('X').to_owned();
        let name = format!("{base}{:06x}", RANDOM_STATE.with(next_u64) & 0xff_ffff);
        *template.s.borrow_mut() = name.clone().into();
        crate::port::open_output_file(&name, false)
    });
    // Directory streams are materialised as lists of entries.
    prim!("opendir", 1, 0, false, |a| {
        let path = string_arg("opendir", 1, a[0])?;
        match std::fs::read_dir(&path) {
            Ok(entries) => {
                let mut names: Vec<String> = entries.filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned())).collect();
                names.sort();
                let mut all = vec![Value::str("."), Value::str("..")];
                all.extend(names.iter().map(|n| Value::str(n)));
                Ok(Value::variable(Value::list(&all)))
            }
            Err(e) => io_error("opendir", &e, &path),
        }
    });
    prim!("readdir", 1, 0, false, |a| {
        let Some(stream) = a[0].get::<crate::value::Variable>() else { return error::wrong_type("readdir", 1, a[0]) };
        match stream.value.get().as_pair() {
            Some(p) => {
                stream.value.set(p.cdr());
                Ok(p.car())
            }
            None => Ok(Value::EOF),
        }
    });
    prim!("closedir", 1, 0, false, |_| Ok(Value::UNSPECIFIED));
    prim!("scandir", 1, 2, false, |a| {
        let path = string_arg("scandir", 1, a[0])?;
        let Ok(entries) = std::fs::read_dir(&path) else { return Ok(Value::FALSE) };
        let mut names: Vec<String> = entries.filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned())).collect();
        names.push(".".to_owned());
        names.push("..".to_owned());
        names.sort();
        let mut out = Vec::new();
        for name in names {
            let v = Value::string(name);
            match opt_arg(a, 1) {
                Some(select) if crate::eval::apply(select, &[v])?.is_false() => {}
                _ => out.push(v),
            }
        }
        Ok(Value::list(&out))
    });

    prim!("current-time", 0, 0, false, |_| Ok(Value::int(epoch_seconds(SystemTime::now()))));
    prim!("gettimeofday", 0, 0, false, |_| {
        let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        Ok(Value::cons(Value::int(d.as_secs() as i64), Value::int(d.subsec_micros() as i64)))
    });
    defvar("internal-time-units-per-second", Value::int(1_000_000_000));
    prim!("get-internal-real-time", 0, 0, false, |_| Ok(Value::int(START.with(|s| s.elapsed().as_nanos() as i64))));
    prim!("get-internal-run-time", 0, 0, false, |_| Ok(Value::int(START.with(|s| s.elapsed().as_nanos() as i64))));
    prim!("times", 0, 0, false, |_| {
        let t = Value::int(START.with(|s| s.elapsed().as_nanos() as i64));
        Ok(Value::vector(vec![t, t, Value::fixnum(0), Value::fixnum(0), Value::fixnum(0)]))
    });
    prim!("tms:clock", 1, 0, false, |a| stat_field("tms:clock", a, 0));
    prim!("tms:utime", 1, 0, false, |a| stat_field("tms:utime", a, 1));
    prim!("tms:stime", 1, 0, false, |a| stat_field("tms:stime", a, 2));
    prim!("tms:cutime", 1, 0, false, |a| stat_field("tms:cutime", a, 3));
    prim!("tms:cstime", 1, 0, false, |a| stat_field("tms:cstime", a, 4));
    prim!("localtime", 0, 2, false, |a| {
        let secs = match opt_arg(a, 0) {
            Some(v) => int_arg("localtime", 1, v)?,
            None => epoch_seconds(SystemTime::now()),
        };
        Ok(tm_vector(secs))
    });
    prim!("gmtime", 0, 1, false, |a| {
        let secs = match opt_arg(a, 0) {
            Some(v) => int_arg("gmtime", 1, v)?,
            None => epoch_seconds(SystemTime::now()),
        };
        Ok(tm_vector(secs))
    });
    prim!("strftime", 2, 0, false, |a| {
        let fmt = string_arg("strftime", 1, a[0])?;
        // bdtime2c: an 11-element vector of integers and the zone name.
        let tm = match a[1].get::<crate::value::Vector>() {
            Some(v) if v.len() == 11 => v,
            _ => return error::wrong_type("strftime", 2, a[1]),
        };
        let mut fields = [0i64; 10];
        for (i, field) in fields.iter_mut().enumerate() {
            let Some(n) = tm.get(i).as_fixnum().and_then(|n| i32::try_from(n).ok()) else {
                return error::wrong_type("strftime", 2, a[1]);
            };
            *field = n.into();
        }
        let zone_value = tm.get(10);
        let zone = if zone_value.is_false() {
            String::new()
        } else {
            match zone_value.as_string() {
                Some(z) => z.to_string(),
                None => return error::wrong_type("strftime", 2, a[1]),
            }
        };
        let [sec, min, hour, mday, mon, year, wday, yday, isdst, gmtoff] = fields;
        let tm = Tm { sec, min, hour, mday, mon, year, wday, yday, isdst, gmtoff: -gmtoff, zone: &zone };
        Ok(Value::string(strftime(&fmt, &tm)))
    });
    macro_rules! tm_field {
        ($($name:literal => $index:expr),*) => {
            $(prim!($name, 1, 0, false, |a| stat_field($name, a, $index));)*
        };
    }
    tm_field!("tm:sec" => 0, "tm:min" => 1, "tm:hour" => 2, "tm:mday" => 3, "tm:mon" => 4, "tm:year" => 5, "tm:wday" => 6,
              "tm:yday" => 7, "tm:isdst" => 8, "tm:gmtoff" => 9, "tm:zone" => 10);
    prim!("usleep", 1, 0, false, |a| {
        std::thread::sleep(std::time::Duration::from_micros(int_arg("usleep", 1, a[0])?.max(0) as u64));
        Ok(Value::fixnum(0))
    });
    prim!("sleep", 1, 0, false, |a| {
        std::thread::sleep(std::time::Duration::from_secs(int_arg("sleep", 1, a[0])?.max(0) as u64));
        Ok(Value::fixnum(0))
    });

    prim!("system", 0, 1, false, |a| match opt_arg(a, 0) {
        Some(cmd) => {
            let cmd = string_arg("system", 1, cmd)?;
            Ok(Value::int(run_command("/bin/sh", &["-c".to_owned(), cmd])))
        }
        None => Ok(Value::TRUE),
    });
    prim!("system*", 1, 0, true, |a| {
        let program = string_arg("system*", 1, a[0])?;
        let mut args = Vec::new();
        for (i, v) in a.iter().enumerate().skip(1) {
            args.push(string_arg("system*", i + 1, *v)?);
        }
        Ok(Value::int(run_command(&program, &args)))
    });
    prim!("status:exit-val", 1, 0, false, |a| {
        let status = int_arg("status:exit-val", 1, a[0])?;
        Ok(if status & 0x7f == 0 { Value::int((status >> 8) & 0xff) } else { Value::FALSE })
    });
    prim!("status:term-sig", 1, 0, false, |a| {
        let status = int_arg("status:term-sig", 1, a[0])?;
        Ok(if status & 0x7f != 0 { Value::int(status & 0x7f) } else { Value::FALSE })
    });
    prim!("status:stop-sig", 1, 0, false, |_| Ok(Value::FALSE));
    prim!("system-error-errno", 1, 0, false, |a| {
        // (key subr message args data): errno is the first element of data.
        let data = a[0].iter().nth(4).unwrap_or(Value::FALSE);
        Ok(data.as_pair().map_or(Value::fixnum(0), |p| p.car()))
    });
    defvar("ENOENT", Value::fixnum(2));
    defvar("EEXIST", Value::fixnum(17));
    defvar("EACCES", Value::fixnum(13));
    defvar("ENOTDIR", Value::fixnum(20));
    defvar("EISDIR", Value::fixnum(21));
    defvar("O_RDONLY", Value::fixnum(crate::port::O_RDONLY));
    defvar("O_WRONLY", Value::fixnum(crate::port::O_WRONLY));
    defvar("O_RDWR", Value::fixnum(crate::port::O_RDWR));
    defvar("O_CREAT", Value::fixnum(crate::port::O_CREAT));
    defvar("O_EXCL", Value::fixnum(crate::port::O_EXCL));
    defvar("O_TRUNC", Value::fixnum(crate::port::O_TRUNC));
    defvar("O_APPEND", Value::fixnum(crate::port::O_APPEND));

    prim!("random", 1, 1, false, |a| {
        if let Some(f) = a[0].as_f64_exact() {
            let unit = with_state(a, 1, |s| (next_u64(s) >> 11) as f64 / (1u64 << 53) as f64);
            return Ok(Value::real(unit * f));
        }
        match a[0].as_fixnum() {
            Some(n) if n > 0 => Ok(Value::int(with_state(a, 1, |s| (next_u64(s) % n as u64) as i64))),
            _ if number::is_exact_integer(a[0]) && number::sign(a[0]) == Some(1) => {
                // Large bounds: compose from 62-bit chunks.
                let chunk = Value::int(with_state(a, 1, |s| (next_u64(s) >> 2) as i64));
                let wide = number::mul(chunk, Value::int(with_state(a, 1, |s| (next_u64(s) >> 2) as i64)))?;
                number::int_div("random", number::IntDiv::Modulo, wide, a[0])
            }
            _ => error::out_of_range("random", 1, a[0]),
        }
    });
    prim!("random:uniform", 0, 1, false, |a| Ok(Value::real(with_state(a, 0, |s| (next_u64(s) >> 11) as f64 / (1u64 << 53) as f64))));
    prim!("random:normal", 0, 1, false, |a| {
        let (u1, u2) = with_state(a, 0, |s| {
            (((next_u64(s) >> 11) as f64 + 1.0) / (1u64 << 53) as f64, (next_u64(s) >> 11) as f64 / (1u64 << 53) as f64)
        });
        Ok(Value::real((-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()))
    });
    prim!("seed->random-state", 1, 0, false, |a| {
        let seed = match a[0].view() {
            crate::value::V::Int(n) => n as u64,
            crate::value::V::Str(s) => {
                s.s.borrow().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
            }
            _ => crate::hashtable::hash_of(a[0], crate::hashtable::Mode::Equal),
        };
        Ok(Value::foreign(RandomState { state: Cell::new(seed) }))
    });
    prim!("copy-random-state", 0, 1, false, |a| {
        let state = with_state(a, 0, Cell::get);
        Ok(Value::foreign(RandomState { state: Cell::new(state) }))
    });
    prim!("random-state-from-platform", 0, 0, false, |_| {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        Ok(Value::foreign(RandomState { state: Cell::new(nanos ^ ((crate::process_id() as u64) << 32)) }))
    });
    defvar("*random-state*", Value::foreign(RandomState { state: Cell::new(0x853c_49e6_748f_ea9b) }));

    prim!("debug-enable", 0, 0, true, |_| Ok(Value::UNSPECIFIED));
    prim!("debug-disable", 0, 0, true, |_| Ok(Value::UNSPECIFIED));
    prim!("backtrace", 0, 1, false, |_| {
        for frame in crate::eval::backtrace(30) {
            eprintln!("  {frame}");
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("warn", 0, 0, true, |a| {
        let parts: Vec<String> = a.iter().map(|v| crate::printer::display_string(*v)).collect();
        let port = crate::port::current_error_port();
        crate::port::as_port(port).unwrap().write_str(&format!("{}\n", parts.join(" ")))?;
        Ok(Value::UNSPECIFIED)
    });
}

// File names as Gnulib's dirname module (which Guile uses) takes them
// apart: on Windows, `\` separates as well as `/`, a drive (`c:`)
// prefixes the name and may be followed by a relative name, and `//`
// starts a network name.

fn is_slash(b: u8) -> bool {
    b == b'/' || (cfg!(windows) && b == b'\\')
}

/// `FILE_SYSTEM_PREFIX_LEN`: the length of the drive prefix.
fn prefix_len(file: &[u8]) -> usize {
    if cfg!(windows) && file.len() >= 2 && file[0].is_ascii_alphabetic() && file[1] == b':' { 2 } else { 0 }
}

/// `last_component`: where the last component of `file` starts.
fn last_component(file: &str) -> usize {
    let file = file.as_bytes();
    let mut base = prefix_len(file);
    while base < file.len() && is_slash(file[base]) {
        base += 1;
    }
    let mut last_was_slash = false;
    for (i, &b) in file.iter().enumerate().skip(base) {
        if is_slash(b) {
            last_was_slash = true;
        } else if last_was_slash {
            base = i;
            last_was_slash = false;
        }
    }
    base
}

/// `mdir_name`: the leading directories of `file`.
fn dir_name(file: &str) -> String {
    let bytes = file.as_bytes();
    let at = |i: usize| bytes.get(i).copied().unwrap_or(0);
    // `dir_len`.
    let prefix = prefix_len(bytes);
    let mut prefix_length = prefix;
    prefix_length += if prefix != 0 {
        usize::from(is_slash(at(prefix)))
    } else if is_slash(at(0)) {
        // `DOUBLE_SLASH_IS_DISTINCT_ROOT`.
        if cfg!(windows) && is_slash(at(1)) && !is_slash(at(2)) { 2 } else { 1 }
    } else {
        0
    };
    let mut length = last_component(file);
    while prefix_length < length && is_slash(bytes[length - 1]) {
        length -= 1;
    }
    let append_dot = length == 0 || (cfg!(windows) && length == prefix && at(2) != 0 && !is_slash(at(2)));
    let mut dir = file[..length].to_owned();
    if append_dot {
        dir.push('.');
    }
    dir
}
