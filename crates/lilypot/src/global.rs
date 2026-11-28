//! Settings from the command line that are not program options
//! (lily/global-vars.cc).

use std::cell::RefCell;

thread_local! {
    /// `--header` fields to dump to `BASENAME.FIELD`.
    static DUMP_HEADER_FIELDNAMES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// `--init`: the init file to use instead of `init.ly`.
    static INIT_NAME: RefCell<String> = const { RefCell::new(String::new()) };
    /// `--formats`: output formats, e.g. "pdf".
    static OUTPUT_FORMATS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// `--output`, with its directory part removed.
    static OUTPUT_NAME: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Everything `main` collects before the interpreter thread starts.
#[derive(Clone, Debug, Default)]
pub struct Globals {
    pub dump_header_fieldnames: Vec<String>,
    pub init_name: String,
    pub output_formats: Vec<String>,
    pub output_name: String,
}

/// Installs the settings on the current (interpreter) thread.
pub fn install(g: Globals) {
    DUMP_HEADER_FIELDNAMES.with(|v| *v.borrow_mut() = g.dump_header_fieldnames);
    INIT_NAME.with(|v| *v.borrow_mut() = g.init_name);
    OUTPUT_FORMATS.with(|v| *v.borrow_mut() = g.output_formats);
    OUTPUT_NAME.with(|v| *v.borrow_mut() = g.output_name);
}

pub fn dump_header_fieldnames() -> Vec<String> {
    DUMP_HEADER_FIELDNAMES.with(|v| v.borrow().clone())
}

pub fn init_name() -> String {
    INIT_NAME.with(|v| v.borrow().clone())
}

pub fn output_formats() -> Vec<String> {
    OUTPUT_FORMATS.with(|v| v.borrow().clone())
}

pub fn output_name() -> String {
    OUTPUT_NAME.with(|v| v.borrow().clone())
}
