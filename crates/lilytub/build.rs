//! Generates the LALR(1) parser tables from the LilyPond grammar,
//! and embeds the data tree (`data/`) into the binary, so an installed
//! `lilytub` works without a separate copy of it (see `boot::data_dir`).

use std::path::{Path, PathBuf};

fn main() {
    // The web playground resumes runs from a start-up snapshot through
    // this export (see `cli::resume`).
    if std::env::var("CARGO_CFG_TARGET_FAMILY").is_ok_and(|f| f.split(',').any(|f| f == "wasm")) {
        println!("cargo:rustc-link-arg-bin=lilytub=--export=lilytub_resume");
    }
    if std::env::var_os("CARGO_FEATURE_EMBEDDED_DATA").is_some() {
        embed_data();
    }
    // `cargo package` keeps the original manifest as Cargo.toml.orig, so
    // this is a crate unpacked from a registry (as `cargo install` builds
    // it), not a source tree, whose data a binary must not rely on.
    println!("cargo:rustc-check-cfg=cfg(packaged_crate)");
    if Path::new("Cargo.toml.orig").exists() {
        println!("cargo:rustc-cfg=packaged_crate");
    }
    let grammar_path = "grammar/lilypond.grammar";
    println!("cargo:rerun-if-changed={grammar_path}");
    println!("cargo:rerun-if-changed=build.rs");
    let text = std::fs::read_to_string(grammar_path).expect("cannot read the grammar");
    let grammar = lilytub_lalr::Grammar::parse(&text).unwrap_or_else(|e| panic!("{e}"));
    let tables = lilytub_lalr::build(&grammar);
    // Upstream's grammar is conflict-free; anything else means the table
    // generator disagrees with bison.
    if !tables.conflicts.is_empty() {
        for conflict in tables.conflicts.iter().take(20) {
            println!("cargo:warning={conflict}");
        }
        panic!("the LilyPond grammar has {} unresolved conflicts", tables.conflicts.len());
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("parser_tables.rs");
    std::fs::write(&out, lilytub_lalr::generate_rust(&grammar, &tables)).expect("cannot write parser tables");
}

/// Writes `embedded_data.rs`: every file under `data/` as
/// `(relative path, include_bytes!(...))`, and a hash of them all that
/// names the directory they are extracted to.
fn embed_data() {
    println!("cargo:rerun-if-changed=data");
    let root = Path::new(&std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR")).join("data");
    let mut files = Vec::new();
    collect_files(&root, &mut files);
    files.sort();
    // FNV-1a over the paths and contents.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            hash = (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    let mut entries = String::new();
    for file in &files {
        let rel = file.strip_prefix(&root).expect("file under data/");
        let rel = rel.components().map(|c| c.as_os_str().to_str().expect("UTF-8 file name")).collect::<Vec<_>>().join("/");
        let contents = std::fs::read(file).expect("cannot read a data file");
        feed(rel.as_bytes());
        feed(&[0]);
        feed(&(contents.len() as u64).to_le_bytes());
        feed(&contents);
        entries.push_str(&format!("    ({rel:?}, include_bytes!({:?})),\n", file.display().to_string()));
    }
    let code = format!("pub static FILES: &[(&str, &[u8])] = &[\n{entries}];\npub const HASH: &str = \"{hash:016x}\";\n");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("embedded_data.rs");
    std::fs::write(&out, code).expect("cannot write the embedded data table");
}

fn collect_files(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("cannot read a data directory") {
        let path = entry.expect("cannot read a data directory entry").path();
        if path.is_dir() {
            collect_files(&path, files);
        } else if path.file_name().is_some_and(|name| name != "GNUmakefile" && name != ".DS_Store") {
            files.push(path);
        }
    }
}
