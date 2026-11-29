//! The parts of lily/cairo.cc that the other backends use: reading PNG
//! images for `\image`, and converting them to EPS for the PS backend.
//!
//! Upstream reads images with `cairo_image_surface_create_from_png`,
//! which decodes the whole file with libpng; the status it reports on
//! failure decides the warning.  The Cairo output backend itself
//! (`ly:cairo-output-stencil(s)`) is not ported.

use std::io::{ErrorKind, Read, Seek};

use lilytub_scheme::{Value, number, port, prim};
use miniz_oxide::deflate::compress_to_vec_zlib;
use png::{ColorType, Transformations};

use crate::scm::{assert_type, to_real};
use crate::warn;

/// A decoded PNG image: 8-bit RGBA pixels, row by row from the top.
struct Image {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

/// Decodes a PNG image completely like `read_png_to_surface`; on failure
/// the message of the cairo status.
fn read_png(file_name: &str) -> Result<Image, &'static str> {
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
    // Like cairo: palettes and transparency chunks expand to RGBA, 16-bit
    // samples are cut to 8 bits, and gamma is ignored.
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(classify)?;
    let (width, height) = (reader.info().width, reader.info().height);
    let mut buf = vec![0; reader.output_buffer_size().ok_or(PNG_ERROR)?];
    let frame = reader.next_frame(&mut buf).map_err(classify)?;
    reader.finish().map_err(classify)?;
    buf.truncate(frame.buffer_size());
    let rgba = match frame.color_type {
        ColorType::Rgba => buf,
        ColorType::Rgb => buf.as_chunks::<3>().0.iter().flat_map(|&[r, g, b]| [r, g, b, 255]).collect(),
        ColorType::GrayscaleAlpha => buf.as_chunks::<2>().0.iter().flat_map(|&[g, a]| [g, g, g, a]).collect(),
        ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        // Expanded by the transformations.
        ColorType::Indexed => return Err(PNG_ERROR),
    };
    Ok(Image { width, height, rgba })
}

/// `read_png_to_surface`: the image, or `None` after a warning.
fn read_png_to_surface(file_name: &str) -> Option<Image> {
    match read_png(file_name) {
        Ok(image) => Some(image),
        Err(message) => {
            warn::warning(&format!("error while reading PNG image: {message}"), "");
            None
        }
    }
}

/// The dimensions of a PNG image, or `None` after a warning.
pub fn png_dimensions(file_name: &str) -> Option<(u32, u32)> {
    read_png_to_surface(file_name).map(|image| (image.width, image.height))
}

/// The opaque pixels a PostScript surface shows for `image` painted over
/// the background color `bg` (r, g, b, a in 0..1): PostScript has no
/// transparency, so whatever stays transparent is flattened onto white,
/// as cairo's fallback images are.  Returns the samples and whether they
/// are gray, in which case there is one sample per pixel instead of three.
fn flatten(image: &Image, bg: [f64; 4]) -> (Vec<u8>, bool) {
    let bg_alpha = bg[3].clamp(0.0, 1.0);
    let bg_color = [bg[0], bg[1], bg[2]].map(|c| c.clamp(0.0, 1.0));
    let rgb: Vec<[u8; 3]> = image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            let alpha = f64::from(p[3]) / 255.0;
            let below = (1.0 - alpha) * bg_alpha;
            let white = 1.0 - alpha - below;
            std::array::from_fn(|i| (f64::from(p[i]) * alpha + 255.0 * (bg_color[i] * below + white)).round().clamp(0.0, 255.0) as u8)
        })
        .collect();
    if rgb.iter().all(|p| p[0] == p[1] && p[1] == p[2]) {
        (rgb.iter().map(|p| p[0]).collect(), true)
    } else {
        (rgb.into_iter().flatten().collect(), false)
    }
}

/// ASCII85 encoding with Adobe's `~>` end marker, in lines of at most
/// 75 characters.
fn ascii85(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len() * 5 / 4 + data.len() / 60 + 8);
    let mut column = 0;
    let mut push = |out: &mut String, c: char| {
        if column == 75 {
            out.push('\n');
            column = 0;
        }
        out.push(c);
        column += 1;
    };
    for chunk in data.chunks(4) {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        let mut n = u32::from_be_bytes(word);
        if n == 0 && chunk.len() == 4 {
            push(&mut out, 'z');
            continue;
        }
        let mut digits = [0u8; 5];
        for d in digits.iter_mut().rev() {
            *d = (n % 85) as u8 + b'!';
            n /= 85;
        }
        for &d in &digits[..chunk.len() + 1] {
            push(&mut out, char::from(d));
        }
    }
    out.push_str("~>\n");
    out
}

/// An EPS file showing `image` over the background color `bg`, one unit
/// per pixel, like the one `ly:png->eps-dump` makes with cairo's PS
/// surface.  Upstream's surface rasterizes images with transparency at
/// 300 dpi; here the pixels are kept at the image's own resolution.
fn png_to_eps(image: &Image, bg: [f64; 4]) -> String {
    let (w, h) = (image.width, image.height);
    let (samples, gray) = flatten(image, bg);
    let (color_space, decode) = if gray { ("DeviceGray", "0 1") } else { ("DeviceRGB", "0 1 0 1 0 1") };
    let data = ascii85(&compress_to_vec_zlib(&samples, 6));
    format!(
        "%!PS-Adobe-3.0 EPSF-3.0
%%Creator: LilyTub
%%Pages: 1
%%DocumentData: Clean7Bit
%%LanguageLevel: 3
%%BoundingBox: 0 0 {w} {h}
%%EndComments
%%BeginProlog
%%EndProlog
%%Page: 1 1
5 dict begin
gsave
{w} {h} scale
/lilytub_ascii85_file currentfile /ASCII85Decode filter def
/{color_space} setcolorspace
<<
  /ImageType 1
  /Width {w}
  /Height {h}
  /Interpolate true
  /BitsPerComponent 8
  /Decode [ {decode} ]
  /DataSource lilytub_ascii85_file /FlateDecode filter
  /ImageMatrix [ {w} 0 0 -{h} 0 {h} ]
>>
image
{data}lilytub_ascii85_file status {{ lilytub_ascii85_file flushfile }} if
grestore
end
showpage
%%Trailer
%%EOF
"
    )
}

pub(crate) fn init() {
    prim!("ly:png-dimensions", 1, 0, false, |a| {
        assert_type(a[0].is_string(), "ly_png_dimensions", 1, a[0], "string")?;
        Ok(match png_dimensions(&a[0].as_string().unwrap_or_default()) {
            Some((width, height)) => Value::cons(Value::int(i64::from(width)), Value::int(i64::from(height))),
            None => Value::FALSE,
        })
    });
    prim!("ly:png->eps-dump", 6, 0, false, |a| {
        const SUBR: &str = "ly_png_2_eps_dump";
        assert_type(a[0].is_string(), SUBR, 1, a[0], "string")?;
        assert_type(port::as_port(a[1]).is_some(), SUBR, 2, a[1], "port")?;
        // Upstream numbers the color components' positions from 1, and
        // `LY_ASSERT_TYPE (is_scm<Real>, ...)` has no type name.
        for (i, &c) in a[2..6].iter().enumerate() {
            assert_type(number::is_real(c), SUBR, i + 1, c, "unknown type")?;
        }
        let bg = [a[2], a[3], a[4], a[5]].map(|c| to_real(c, 0.0));
        // `\image` only makes a stencil after `ly:png-dimensions` read the
        // file, so failing here means it changed since; upstream asserts.
        if let (Some(image), Some(out)) = (read_png_to_surface(&a[0].as_string().unwrap_or_default()), port::as_port(a[1])) {
            out.write_bytes(png_to_eps(&image, bg).as_bytes())?;
        }
        Ok(Value::UNSPECIFIED)
    });
}
