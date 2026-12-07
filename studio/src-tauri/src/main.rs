//! LilyTub Studio: the playground's page (playground/src) in a window of
//! its own, typesetting with the native lilytub.

// No console window on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod document;
mod engine;

use std::process::ExitCode;

#[global_allocator]
static GLOBAL: lilytub::Allocator = lilytub::Allocator;

fn main() -> ExitCode {
    // Started by the app to typeset a score (see `engine::compile`).
    if engine::is_engine_process() {
        // The page draws the generic families of the SVG output with
        // LilyPond's own fonts (see playground/src/fonts.js), as the
        // playground's WebAssembly build measures them.
        lilytub::font::font_config::use_own_generic_families();
        return lilytub::main();
    }
    app::run();
    ExitCode::SUCCESS
}
