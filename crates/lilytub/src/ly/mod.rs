//! The `ly:` procedures: LilyTub's Scheme-visible API, mirroring the one
//! GNU LilyPond implements in C++.

use std::cell::RefCell;

use lilytub_scheme::prims::native;
use lilytub_scheme::{defvar, error, intern, module};

pub mod defines;

thread_local! {
    static IMPLEMENTED: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

/// Registers placeholders for every upstream `ly:` procedure, so that
/// references resolve and calls to unported ones fail with a clear message.
///
/// Development aid: procedures named in the comma-separated environment
/// variable `LILYTUB_SKIP` return an unspecified value instead of failing,
/// so that work on later stages can proceed while a subsystem is missing.
fn register_placeholders() {
    let skipped: Vec<String> = std::env::var("LILYTUB_SKIP").map(|s| s.split(',').map(str::to_owned).collect()).unwrap_or_default();
    for &(name, _, _, _, file) in defines::LY_DEFINES {
        if module::module_ref(module::core_module(), intern(name)).is_some() {
            IMPLEMENTED.with(|i| i.borrow_mut().push(name));
            continue;
        }
        if skipped.iter().any(|s| s == name) {
            defvar(name, native(name, |_| Ok(lilytub_scheme::Value::UNSPECIFIED)));
            continue;
        }
        let placeholder =
            native(name, move |_| error::misc(name, &format!("{name} is not implemented in LilyTub yet (upstream: lily/{file})"), &[]));
        defvar(name, placeholder);
    }
    // Types that do not exist yet have no instances.
    for &name in defines::TYPE_PREDICATES {
        if module::module_ref(module::core_module(), intern(name)).is_none() {
            defvar(name, native(name, |_| Ok(lilytub_scheme::Value::FALSE)));
        }
    }
    for &(name, kind, file) in defines::OTHER_PROCEDURES {
        if module::module_ref(module::core_module(), intern(name)).is_some() {
            IMPLEMENTED.with(|i| i.borrow_mut().push(name));
            continue;
        }
        let placeholder =
            native(name, move |_| error::misc(name, &format!("{name} is not implemented in LilyTub yet (upstream: lily/{file})"), &[]));
        if kind == "setter" {
            defvar(name, lilytub_scheme::prims::control::make_procedure_with_setter(placeholder, placeholder));
        } else {
            defvar(name, placeholder);
        }
    }
    for &(name, _, _, file) in defines::CALLBACKS {
        if module::module_ref(module::core_module(), intern(name)).is_some() {
            IMPLEMENTED.with(|i| i.borrow_mut().push(name));
            continue;
        }
        let placeholder =
            native(name, move |_| error::misc(name, &format!("{name} is not implemented in LilyTub yet (upstream: lily/{file})"), &[]));
        defvar(name, placeholder);
    }
}

/// Names of upstream `ly:` procedures that have a real implementation.
pub fn implemented() -> Vec<&'static str> {
    IMPLEMENTED.with(|i| i.borrow().clone())
}

/// Names of all upstream `ly:` procedures (`LY_DEFINE`s, grob callbacks
/// and other exported procedures), each with its upstream source file.
pub fn all_procedures() -> Vec<(&'static str, &'static str)> {
    let defines = defines::LY_DEFINES.iter().map(|d| (d.0, d.4));
    let callbacks = defines::CALLBACKS.iter().map(|d| (d.0, d.3));
    let others = defines::OTHER_PROCEDURES.iter().map(|d| (d.0, d.2));
    defines.chain(callbacks).chain(others).collect()
}

/// The upstream `ly:` procedures that are still placeholders, each with
/// its upstream source file.
pub fn unimplemented() -> Vec<(&'static str, &'static str)> {
    let done = implemented();
    all_procedures().into_iter().filter(|(name, _)| !done.contains(name)).collect()
}

pub(crate) fn init() {
    // Real implementations register first; whatever is left gets a placeholder.
    crate::moment::init();
    crate::pitch::init();
    crate::duration::init();
    crate::warn::init();
    crate::program_option::init();
    crate::general::init();
    crate::input::init();
    crate::prob::init();
    crate::unpure_pure::init();
    crate::regex::init();
    crate::ly_module::init();
    crate::music_function::init();
    crate::music_sequence::init();
    crate::output_def::init();
    crate::score::init();
    crate::book::init();
    crate::context_def::init();
    crate::parser::init();
    crate::stencil::init();
    crate::font::init();
    crate::skyline::init();
    crate::stencil_integral::init();
    crate::profile::init();
    crate::cairo::init();
    #[cfg(not(target_family = "wasm"))]
    crate::krilla_backend::init();
    crate::spring::init();
    crate::simple_spacer::init();
    crate::bezier::init();
    crate::grob_interface::init();
    crate::grob::init();
    crate::layout::init();
    crate::cli::init();
    crate::time_tracer::init();
    crate::lily_random::init();
    crate::dimensions::init();
    crate::translator_ctors::init();
    crate::dispatcher::init();
    crate::context::init();
    crate::context_property::init();
    crate::translator::init();
    crate::translator_group::init();
    crate::timing_translator::init();
    crate::mark_tracking_translator::init();
    crate::performer::init();
    crate::performers::init();
    crate::engraver::init();
    crate::engravers::init();
    crate::music_iterator::init();
    crate::iterators::init();
    crate::music_output::init();
    crate::midi::init();
    crate::paper_book::init();
    crate::paper_outputter::init();
    crate::paper_score::init();
    crate::transform::init();
    register_placeholders();
}
