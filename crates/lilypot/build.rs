//! Generates the LALR(1) parser tables from the LilyPond grammar.

use std::path::PathBuf;

fn main() {
    let grammar_path = "grammar/lilypond.grammar";
    println!("cargo:rerun-if-changed={grammar_path}");
    println!("cargo:rerun-if-changed=build.rs");
    let text = std::fs::read_to_string(grammar_path).expect("cannot read the grammar");
    let grammar = lilypot_lalr::Grammar::parse(&text).unwrap_or_else(|e| panic!("{e}"));
    let tables = lilypot_lalr::build(&grammar);
    // Upstream's grammar is conflict-free; anything else means the table
    // generator disagrees with bison.
    if !tables.conflicts.is_empty() {
        for conflict in tables.conflicts.iter().take(20) {
            println!("cargo:warning={conflict}");
        }
        panic!("the LilyPond grammar has {} unresolved conflicts", tables.conflicts.len());
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("parser_tables.rs");
    std::fs::write(&out, lilypot_lalr::generate_rust(&grammar, &tables)).expect("cannot write parser tables");
}
