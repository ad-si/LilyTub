//! Typesetting: each score is typeset by a process of its own, this
//! binary started again as lilytub.  LilyTub runs once per process (its
//! interpreter's heap is never freed during a run), and a process can be
//! stopped when a score's Scheme code loops forever.  Starting up takes
//! about a tenth of a second natively, which the playground's WebAssembly
//! build saves with snapshots of its memory.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use serde::Serialize;
use shared_child::SharedChild;
use tauri::ipc::{Channel, Response};

/// Set in the environment of the processes that typeset.
const ENGINE_ENV: &str = "LILYTUB_STUDIO_ENGINE";

/// Whether this process was started to typeset a score.
pub fn is_engine_process() -> bool {
    std::env::var_os(ENGINE_ENV).is_some()
}

pub struct Engine {
    /// The data directory (`scm/`, `ly/`, `fonts/`, `ps/`), found or
    /// extracted at the first use.
    data_dir: OnceLock<Option<PathBuf>>,
    /// The directory holding a directory for each run, removed on exit.
    work_root: PathBuf,
    next_run: AtomicU64,
    /// The processes running, by the page's id of their run.
    running: Mutex<HashMap<u64, Arc<SharedChild>>>,
}

impl Engine {
    pub fn new() -> Self {
        Engine {
            data_dir: OnceLock::new(),
            work_root: std::env::temp_dir().join(format!("lilytub-studio-{}", std::process::id())),
            next_run: AtomicU64::new(0),
            running: Mutex::new(HashMap::new()),
        }
    }

    fn data_dir(&self) -> Result<&Path, String> {
        self.data_dir.get_or_init(lilytub::boot::data_dir).as_deref().ok_or_else(|| "cannot find or write LilyTub's data files".to_owned())
    }

    /// Removes the runs' directories.
    pub fn clean_up(&self) {
        for child in self.running.lock().unwrap().values() {
            let _ = child.kill();
        }
        let _ = std::fs::remove_dir_all(&self.work_root);
    }
}

#[derive(Serialize)]
pub struct EngineInfo {
    version: &'static str,
    /// The font files in the data directory, as `fonts/otf/NAME`.
    fonts: Vec<String>,
}

/// Runs `f` on a thread where it may block, as reading and writing files
/// and waiting for processes do.
async fn blocking<T: Send + 'static>(
    engine: &Arc<Engine>,
    f: impl FnOnce(&Engine) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let engine = engine.clone();
    tauri::async_runtime::spawn_blocking(move || f(&engine)).await.map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn engine_info(engine: tauri::State<'_, Arc<Engine>>) -> Result<EngineInfo, String> {
    blocking(&engine, engine_info_blocking).await
}

fn engine_info_blocking(engine: &Engine) -> Result<EngineInfo, String> {
    let dir = engine.data_dir()?.join("fonts/otf");
    let mut fonts: Vec<String> = std::fs::read_dir(&dir)
        .map_err(|error| format!("cannot read {}: {error}", dir.display()))?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .map(|name| format!("fonts/otf/{name}"))
        .collect();
    fonts.sort();
    Ok(EngineInfo { version: env!("CARGO_PKG_VERSION"), fonts })
}

/// The font file at `path`, as `engine_info` lists them.
#[tauri::command]
pub async fn font(engine: tauri::State<'_, Arc<Engine>>, path: String) -> Result<Response, String> {
    blocking(&engine, move |engine| {
        let name = path
            .strip_prefix("fonts/otf/")
            .filter(|name| !name.is_empty() && !name.contains(['/', '\\']) && *name != "..")
            .ok_or_else(|| format!("not a font: {path}"))?;
        let file = engine.data_dir()?.join("fonts/otf").join(name);
        std::fs::read(&file).map(Response::new).map_err(|error| format!("cannot read {}: {error}", file.display()))
    })
    .await
}

/// A line that lilytub printed, or `end` after the last.
#[derive(Clone, Serialize)]
#[serde(untagged)]
pub enum LogEvent {
    Line { stream: &'static str, line: String },
    End { end: bool },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ResultHeader {
    exit_code: i32,
    /// The score's path in the point-and-click links.
    score_path: String,
    files: Vec<(String, usize)>,
}

/// Typesets `source` with the arguments `args` (the first being the
/// program's name), in a directory of its own holding `source` as
/// score.ly and `settings` as settings.ly.  The lines lilytub prints go
/// to `on_log`.  Returns the exit code and the files written, packed as
/// studio/src/engine.js's `unpack` reads them.
#[tauri::command]
pub async fn compile(
    engine: tauri::State<'_, Arc<Engine>>,
    id: u64,
    args: Vec<String>,
    source: String,
    settings: String,
    on_log: Channel<LogEvent>,
) -> Result<Response, String> {
    blocking(&engine, move |engine| {
        let run = engine.next_run.fetch_add(1, Ordering::Relaxed);
        let dir = engine.work_root.join(format!("run-{run}"));
        let result = typeset(engine, id, &dir, &args, &source, &settings, &on_log);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = on_log.send(LogEvent::End { end: true });
        result
    })
    .await
}

fn typeset(
    engine: &Engine,
    id: u64,
    dir: &Path,
    args: &[String],
    source: &str,
    settings: &str,
    on_log: &Channel<LogEvent>,
) -> Result<Response, String> {
    let data_dir = engine.data_dir()?;
    let io_error = |error: std::io::Error| format!("cannot typeset in {}: {error}", dir.display());
    std::fs::create_dir_all(dir).map_err(io_error)?;
    // As lilytub resolves the score's path for its links.
    let dir = lilytub_scheme::canonicalize(dir).map_err(io_error)?;
    std::fs::write(dir.join("score.ly"), source).map_err(io_error)?;
    std::fs::write(dir.join("settings.ly"), settings).map_err(io_error)?;

    let exe = std::env::current_exe().map_err(|error| format!("cannot find LilyTub Studio's binary: {error}"))?;
    let mut command = Command::new(exe);
    command
        .args(args.iter().skip(1))
        .current_dir(&dir)
        .env(ENGINE_ENV, "1")
        .env("LILYTUB_DATADIR", data_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let child = Arc::new(SharedChild::spawn(&mut command).map_err(|error| format!("cannot start lilytub: {error}"))?);
    engine.running.lock().unwrap().insert(id, child.clone());

    let forward = |stream: &'static str, reader: Option<Box<dyn Read + Send>>| {
        let on_log = on_log.clone();
        std::thread::spawn(move || {
            let Some(reader) = reader else { return };
            for line in BufReader::new(reader).split(b'\n') {
                let Ok(line) = line else { break };
                let line = String::from_utf8_lossy(&line);
                let line = line.strip_suffix('\r').unwrap_or(&line).to_owned();
                let _ = on_log.send(LogEvent::Line { stream, line });
            }
        })
    };
    let stdout = forward("stdout", child.take_stdout().map(|r| Box::new(r) as Box<dyn Read + Send>));
    let stderr = forward("stderr", child.take_stderr().map(|r| Box::new(r) as Box<dyn Read + Send>));
    let status = child.wait();
    engine.running.lock().unwrap().remove(&id);
    let _ = stdout.join();
    let _ = stderr.join();
    let status = status.map_err(|error| format!("lilytub failed: {error}"))?;
    // Killed by a signal: as a shell reports it.
    let exit_code = status.code().unwrap_or(128 + 9);

    let mut files = Vec::new();
    collect_files(&dir, "", &mut files).map_err(io_error)?;
    files.retain(|(name, _)| name != "score.ly" && name != "settings.ly");
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let header = ResultHeader {
        exit_code,
        score_path: dir.join("score.ly").to_string_lossy().into_owned(),
        files: files.iter().map(|(name, bytes)| (name.clone(), bytes.len())).collect(),
    };
    let header = serde_json::to_vec(&header).map_err(|error| error.to_string())?;
    let size = 4 + header.len() + files.iter().map(|(_, bytes)| bytes.len()).sum::<usize>();
    let mut packed = Vec::with_capacity(size);
    packed.extend_from_slice(&u32::try_from(header.len()).map_err(|error| error.to_string())?.to_le_bytes());
    packed.extend_from_slice(&header);
    for (_, bytes) in &files {
        packed.extend_from_slice(bytes);
    }
    Ok(Response::new(packed))
}

/// The regular files under `dir`, with their paths relative to it.
fn collect_files(dir: &Path, prefix: &str, out: &mut Vec<(String, Vec<u8>)>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            collect_files(&entry.path(), &format!("{name}/"), out)?;
        } else if kind.is_file() {
            out.push((name, std::fs::read(entry.path())?));
        }
    }
    Ok(())
}

/// Stops the runs with the page's ids `ids`.
#[tauri::command]
pub fn cancel(engine: tauri::State<'_, Arc<Engine>>, ids: Vec<u64>) {
    let running = engine.running.lock().unwrap();
    for id in ids {
        if let Some(child) = running.get(&id) {
            let _ = child.kill();
        }
    }
}
