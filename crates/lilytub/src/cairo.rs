//! The parts of lily/cairo.cc that the other backends use: reading PNG
//! images for `\image`.
//!
//! Upstream reads images with `cairo_image_surface_create_from_png`,
//! which decodes the whole file with libpng; the status it reports on
//! failure decides the warning.  The Cairo output backend itself
//! (`ly:cairo-output-stencil(s)`, `ly:png->eps-dump`) is not ported.

use std::io::{ErrorKind, Read, Seek};

use lilytub_scheme::{Value, prim};

use crate::scm::assert_type;
use crate::warn;

/// The dimensions of a PNG image, decoding it completely like
/// `read_png_to_surface`; on failure the message of the cairo status.
fn read_png(file_name: &str) -> Result<(u32, u32), &'static str> {
    // `cairo_status_to_string` of the statuses `cairo_image_surface_create_from_png` returns.
    const FILE_NOT_FOUND: &str = "file not found";
    const READ_ERROR: &str = "error while reading from input stream";
    const PNG_ERROR: &str = "error occurred in libpng while reading from or writing to a PNG file";

    let mut file = match std::fs::File::open(file_name) {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => return Err(FILE_NOT_FOUND),
        Err(_) => return Err(READ_ERROR),
    };
    // libpng starts by reading the 8 bytes of the signature, so a shorter
    // file fails in cairo's read function before libpng looks at it.
    let mut signature = [0u8; 8];
    if file.read_exact(&mut signature).is_err() || file.rewind().is_err() {
        return Err(READ_ERROR);
    }
    // A short read is a read error of cairo's stream; anything libpng
    // rejects is a libpng error.
    let classify = |e: png::DecodingError| match e {
        png::DecodingError::IoError(_) => READ_ERROR,
        _ => PNG_ERROR,
    };
    let decoder = png::Decoder::new(std::io::BufReader::new(file));
    let mut reader = decoder.read_info().map_err(classify)?;
    let (width, height) = (reader.info().width, reader.info().height);
    let mut buf = vec![0; reader.output_buffer_size().ok_or(PNG_ERROR)?];
    reader.next_frame(&mut buf).map_err(classify)?;
    reader.finish().map_err(classify)?;
    Ok((width, height))
}

/// `read_png_to_surface`: the dimensions, or `None` after a warning.
pub fn png_dimensions(file_name: &str) -> Option<(u32, u32)> {
    match read_png(file_name) {
        Ok(dimensions) => Some(dimensions),
        Err(message) => {
            warn::warning(&format!("error while reading PNG image: {message}"), "");
            None
        }
    }
}

pub(crate) fn init() {
    prim!("ly:png-dimensions", 1, 0, false, |a| {
        assert_type(a[0].is_string(), "ly_png_dimensions", 1, a[0], "string")?;
        Ok(match png_dimensions(&a[0].as_string().unwrap_or_default()) {
            Some((width, height)) => Value::cons(Value::int(i64::from(width)), Value::int(i64::from(height))),
            None => Value::FALSE,
        })
    });
}
