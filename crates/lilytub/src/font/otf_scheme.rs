//! `ly:otf->cff`: the CFF table of an OpenType font, for embedding in
//! PostScript output (lily/otf-scheme.cc).

use lilytub_scheme::prim;

use crate::font::face;
use crate::font::open_type_font::{index_arg, latin1_string};
use crate::scm::assert_type;
use crate::warn;

/// The contents of the `CFF ` table of face `i` of the file, as bytes.
pub fn otf_to_cff(file_name: &str, i: i32) -> Vec<u8> {
    // The debug message starts on a new line.
    warn::debug_output(&format!("[{file_name}"), true, "");
    let table = face::open_face_checked(file_name, i).load_font_table(b"CFF ");
    warn::debug_output("]", false, "");
    table
}

pub(crate) fn init() {
    prim!("ly:otf->cff", 1, 1, false, |a| {
        assert_type(a[0].is_string(), "ly_otf_2_cff", 1, a[0], "string")?;
        let i = index_arg("ly_otf_2_cff", a)?;
        let file_name = a[0].as_string().unwrap_or_default();
        Ok(latin1_string(&otf_to_cff(&file_name, i)))
    });
}
