//! A cache of what the system's font files contain, so that finding the
//! system fonts does not mean opening and parsing every font file on
//! every run (Fontconfig keeps such a cache, `fc-cache`).
//!
//! The font directories are walked as `fontdb::Database::load_system_fonts`
//! walks them, so the faces end up in the same order; a file is only
//! parsed when its size or modification time differ from the cached
//! ones.  The cache also keeps each face's legacy family names, the
//! languages it covers, its traits (`face_traits`) and its slant, weight and
//! width as Fontconfig sees them (`face_style`), which `FontConfig`
//! otherwise reads from the files.
//!
//! The walk is reproduced for macOS and Windows, where fontdb scans fixed
//! directories; elsewhere fontdb asks Fontconfig's configuration for
//! them, and its own scan is used.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::font_config::FaceStyle;

const MAGIC: &str = "lilytub-font-cache 4";
/// Separates the names in a list; no font name contains it.
const SEP: char = '\u{1f}';

struct CachedFace {
    index: u32,
    families: Vec<String>,
    post_script_name: String,
    style: fontdb::Style,
    weight: u16,
    stretch: fontdb::Stretch,
    monospaced: bool,
    legacy_names: Vec<String>,
    /// The orthographies the face covers (`face_languages`).
    languages: Vec<String>,
    /// `face_traits`.
    traits: u8,
    /// `face_style`.
    fc_style: Option<FaceStyle>,
}

struct CachedFile {
    len: u64,
    mtime: u128,
    faces: Vec<CachedFace>,
}

/// The cached contents of the system font files, and the legacy family
/// names and languages of the faces loaded through it.
#[derive(Default)]
pub struct FontCache {
    legacy_names: HashMap<(PathBuf, u32), Vec<String>>,
    languages: HashMap<(PathBuf, u32), Vec<String>>,
    traits: HashMap<(PathBuf, u32), u8>,
    styles: HashMap<(PathBuf, u32), FaceStyle>,
}

fn cache_file() -> Option<PathBuf> {
    let base = match std::env::var_os("XDG_CACHE_HOME") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(std::env::var_os("HOME")?).join(".cache"),
    };
    Some(base.join("lilytub").join("fonts.cache"))
}

fn style_code(style: fontdb::Style) -> u8 {
    match style {
        fontdb::Style::Normal => 0,
        fontdb::Style::Italic => 1,
        fontdb::Style::Oblique => 2,
    }
}

fn style_of(code: &str) -> Option<fontdb::Style> {
    Some(match code {
        "0" => fontdb::Style::Normal,
        "1" => fontdb::Style::Italic,
        "2" => fontdb::Style::Oblique,
        _ => return None,
    })
}

fn stretch_of(code: &str) -> Option<fontdb::Stretch> {
    use fontdb::Stretch::*;
    Some(match code.parse::<u16>().ok()? {
        1 => UltraCondensed,
        2 => ExtraCondensed,
        3 => Condensed,
        4 => SemiCondensed,
        5 => Normal,
        6 => SemiExpanded,
        7 => Expanded,
        8 => ExtraExpanded,
        9 => UltraExpanded,
        _ => return None,
    })
}

/// A `FaceStyle` as written by `write_cache`; empty for none.
fn parse_fc_style(field: &str) -> Option<Option<FaceStyle>> {
    if field.is_empty() {
        return Some(None);
    }
    let values: Vec<f64> = field.split(' ').map(str::parse).collect::<Result<_, _>>().ok()?;
    let [slant, weight, width] = values[..] else { return None };
    Some(Some(FaceStyle { slant, weight, width }))
}

fn names(field: &str) -> Vec<String> {
    if field.is_empty() { Vec::new() } else { field.split(SEP).map(str::to_owned).collect() }
}

fn storable(name: &str) -> bool {
    !name.contains(['\t', '\n', '\r', SEP])
}

/// Reads the cache; `None` if it is missing or unreadable.
fn read_cache(path: &Path) -> Option<HashMap<PathBuf, CachedFile>> {
    let text = fs::read_to_string(path).ok()?;
    let mut lines = text.lines();
    if lines.next()? != MAGIC {
        return None;
    }
    let mut files = HashMap::new();
    let mut current: Option<(PathBuf, CachedFile)> = None;
    for line in lines {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields.as_slice() {
            ["F", len, mtime, file] => {
                if let Some((p, f)) = current.take() {
                    files.insert(p, f);
                }
                current = Some((PathBuf::from(file), CachedFile { len: len.parse().ok()?, mtime: mtime.parse().ok()?, faces: Vec::new() }));
            }
            ["X", index, style, weight, stretch, mono, ps, families, legacy, languages, traits, fc_style] => {
                current.as_mut()?.1.faces.push(CachedFace {
                    index: index.parse().ok()?,
                    families: names(families),
                    post_script_name: (*ps).to_owned(),
                    style: style_of(style)?,
                    weight: weight.parse().ok()?,
                    stretch: stretch_of(stretch)?,
                    monospaced: *mono == "1",
                    legacy_names: names(legacy),
                    languages: names(languages),
                    traits: traits.parse().ok()?,
                    fc_style: parse_fc_style(fc_style)?,
                });
            }
            _ => return None,
        }
    }
    if let Some((p, f)) = current.take() {
        files.insert(p, f);
    }
    Some(files)
}

fn write_cache(path: &Path, files: &[(&PathBuf, &CachedFile)]) -> std::io::Result<()> {
    let mut out = String::from(MAGIC);
    out.push('\n');
    for (file, record) in files {
        let Some(name) = file.to_str() else { continue };
        let faces_storable = record.faces.iter().all(|face| {
            storable(&face.post_script_name) && face.families.iter().all(|f| storable(f)) && face.legacy_names.iter().all(|f| storable(f))
        });
        if !storable(name) || !faces_storable {
            continue;
        }
        out.push_str(&format!("F\t{}\t{}\t{name}\n", record.len, record.mtime));
        for face in &record.faces {
            let join = |list: &[String]| list.join(&SEP.to_string());
            out.push_str(&format!(
                "X\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                face.index,
                style_code(face.style),
                face.weight,
                face.stretch.to_number(),
                u8::from(face.monospaced),
                face.post_script_name,
                join(&face.families),
                join(&face.legacy_names),
                join(&face.languages),
                face.traits,
                face.fc_style.map_or_else(String::new, |s| format!("{} {} {}", s.slant, s.weight, s.width)),
            ));
        }
    }
    let dir = path.parent().expect("cache directory");
    fs::create_dir_all(dir)?;
    // Concurrent runs each write a file of their own and rename it.
    let temp = dir.join(format!(".fonts.cache.{}", lilytub_scheme::process_id()));
    let mut file = fs::File::create(&temp)?;
    file.write_all(out.as_bytes())?;
    drop(file);
    fs::rename(&temp, path).inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })
}

fn stamp(meta: &fs::Metadata) -> Option<(u64, u128)> {
    Some((meta.len(), meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos()))
}

struct Walk<'a> {
    db: &'a mut fontdb::Database,
    cached: HashMap<PathBuf, CachedFile>,
    found: Vec<(PathBuf, CachedFile)>,
    legacy_names: HashMap<(PathBuf, u32), Vec<String>>,
    languages: HashMap<(PathBuf, u32), Vec<String>>,
    traits: HashMap<(PathBuf, u32), u8>,
    styles: HashMap<(PathBuf, u32), FaceStyle>,
    changed: bool,
    seen: HashSet<PathBuf>,
}

impl Walk<'_> {
    /// `fontdb::Database::canonicalize`.
    fn canonicalize(&mut self, path: PathBuf, entry: &fs::DirEntry) -> Option<(PathBuf, fs::FileType)> {
        let file_type = entry.file_type().ok()?;
        if !file_type.is_symlink() {
            if !self.seen.is_empty() {
                if self.seen.contains(&path) {
                    return None;
                }
                self.seen.insert(path.clone());
            }
            return Some((path, file_type));
        }
        if self.seen.is_empty() && file_type.is_dir() {
            for info in self.db.faces() {
                if let fontdb::Source::File(path) = &info.source {
                    self.seen.insert(path.clone());
                }
            }
        }
        let stat = fs::metadata(&path).ok()?;
        if stat.is_symlink() {
            return None;
        }
        let canon = fs::canonicalize(path).ok()?;
        if self.seen.contains(&canon) {
            return None;
        }
        self.seen.insert(canon.clone());
        Some((canon, stat.file_type()))
    }

    /// `fontdb::Database::load_fonts_dir_impl`.
    fn dir(&mut self, dir: &Path) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let Some((path, file_type)) = self.canonicalize(entry.path(), &entry) else { continue };
            if file_type.is_file() {
                if matches!(path.extension().and_then(|e| e.to_str()), Some("ttf" | "ttc" | "TTF" | "TTC" | "otf" | "otc" | "OTF" | "OTC"))
                {
                    self.file(path);
                }
            } else if file_type.is_dir() {
                self.dir(&path);
            }
        }
    }

    fn file(&mut self, path: PathBuf) {
        let Some(stamp) = fs::metadata(&path).ok().as_ref().and_then(stamp) else {
            // What `load_font_file` does with a file it cannot read.
            let _ = self.db.load_font_file(&path);
            return;
        };
        let record = match self.cached.remove(&path) {
            Some(record) if (record.len, record.mtime) == stamp => record,
            _ => {
                self.changed = true;
                self.parse(&path, stamp)
            }
        };
        for face in &record.faces {
            self.db.push_face_info(fontdb::FaceInfo {
                id: fontdb::ID::dummy(),
                source: fontdb::Source::File(path.clone()),
                index: face.index,
                families: face.families.iter().map(|f| (f.clone(), fontdb::Language::English_UnitedStates)).collect(),
                post_script_name: face.post_script_name.clone(),
                style: face.style,
                weight: fontdb::Weight(face.weight),
                stretch: face.stretch,
                monospaced: face.monospaced,
            });
            self.legacy_names.insert((path.clone(), face.index), face.legacy_names.clone());
            self.languages.insert((path.clone(), face.index), face.languages.clone());
            self.traits.insert((path.clone(), face.index), face.traits);
            if let Some(style) = face.fc_style {
                self.styles.insert((path.clone(), face.index), style);
            }
        }
        self.found.push((path, record));
    }

    fn parse(&mut self, path: &Path, (len, mtime): (u64, u128)) -> CachedFile {
        let mut scratch = fontdb::Database::new();
        let ids = scratch.load_font_source(fontdb::Source::File(path.to_path_buf()));
        let faces = ids
            .iter()
            .filter_map(|&id| {
                let info = scratch.face(id)?;
                Some(CachedFace {
                    index: info.index,
                    families: info.families.iter().map(|(name, _)| name.clone()).collect(),
                    post_script_name: info.post_script_name.clone(),
                    style: info.style,
                    weight: info.weight.0,
                    stretch: info.stretch,
                    monospaced: info.monospaced,
                    legacy_names: scratch.with_face_data(id, super::font_config::legacy_family_names).unwrap_or_default(),
                    languages: scratch.with_face_data(id, super::font_config::face_languages).unwrap_or_default(),
                    traits: scratch.with_face_data(id, super::font_config::face_traits).unwrap_or_default(),
                    fc_style: scratch.with_face_data(id, super::font_config::face_style).flatten(),
                })
            })
            .collect();
        CachedFile { len, mtime, faces }
    }
}

/// The directories `fontdb::Database::load_system_fonts` scans, in its
/// order; `None` where fontdb asks Fontconfig.
fn system_font_dirs() -> Option<Vec<PathBuf>> {
    let mut dirs = Vec::new();
    if cfg!(target_os = "macos") {
        dirs.push(PathBuf::from("/Library/Fonts"));
        dirs.push(PathBuf::from("/System/Library/Fonts"));
        if let Ok(entries) = fs::read_dir("/System/Library/AssetsV2") {
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().starts_with("com_apple_MobileAsset_Font") {
                    dirs.push(entry.path());
                }
            }
        }
        dirs.push(PathBuf::from("/Network/Library/Fonts"));
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(Path::new(&home).join("Library/Fonts"));
        }
    } else if cfg!(target_os = "windows") {
        match std::env::var_os("SYSTEMROOT") {
            Some(root) => dirs.push(Path::new(&root).join("Fonts")),
            None => dirs.push(PathBuf::from("C:\\Windows\\Fonts\\")),
        }
        if let Some(home) = std::env::var_os("USERPROFILE") {
            dirs.push(Path::new(&home).join("AppData\\Local\\Microsoft\\Windows\\Fonts"));
            dirs.push(Path::new(&home).join("AppData\\Roaming\\Microsoft\\Windows\\Fonts"));
        }
    } else {
        return None;
    }
    Some(dirs)
}

impl FontCache {
    /// `db.load_system_fonts()`, through the cache.
    pub fn load_system_fonts(&mut self, db: &mut fontdb::Database) {
        let (Some(dirs), Some(cache_path)) = (system_font_dirs(), cache_file()) else {
            db.load_system_fonts();
            return;
        };
        let cached = read_cache(&cache_path);
        let mut walk = Walk {
            db,
            changed: cached.is_none(),
            cached: cached.unwrap_or_default(),
            found: Vec::new(),
            legacy_names: HashMap::new(),
            languages: HashMap::new(),
            traits: HashMap::new(),
            styles: HashMap::new(),
            seen: HashSet::new(),
        };
        // fontdb shares one set of seen paths between the directories.
        for dir in &dirs {
            walk.dir(dir);
        }
        // Files that are gone change the cache too.
        let changed = walk.changed || !walk.cached.is_empty();
        if changed {
            let files: Vec<_> = walk.found.iter().map(|(p, f)| (p, f)).collect();
            let _ = write_cache(&cache_path, &files);
        }
        self.legacy_names.extend(walk.legacy_names);
        self.languages.extend(walk.languages);
        self.traits.extend(walk.traits);
        self.styles.extend(walk.styles);
    }

    /// The legacy family names of a face loaded through the cache.
    pub fn legacy_names(&self, path: &Path, index: u32) -> Option<&[String]> {
        self.legacy_names.get(&(path.to_path_buf(), index)).map(Vec::as_slice)
    }

    /// The languages a face loaded through the cache covers.
    pub fn languages(&self, path: &Path, index: u32) -> Option<&[String]> {
        self.languages.get(&(path.to_path_buf(), index)).map(Vec::as_slice)
    }

    /// The `face_traits` of a face loaded through the cache.
    pub fn traits(&self, path: &Path, index: u32) -> Option<u8> {
        self.traits.get(&(path.to_path_buf(), index)).copied()
    }

    /// The `face_style` of a face loaded through the cache.
    pub(super) fn style(&self, path: &Path, index: u32) -> Option<FaceStyle> {
        self.styles.get(&(path.to_path_buf(), index)).copied()
    }
}
