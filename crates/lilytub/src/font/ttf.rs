//! Embedding TrueType fonts in PostScript as Type 42 fonts (lily/ttf.cc).
//! Based on ttfps by Juliusz Chroboczek.

use std::fmt::Write;

use lilytub_scheme::{Value, prim};

use super::face::{self, FontFace};
use super::open_type_font::{index_arg, latin1_string};
use super::pango_font::{get_glyph_index_name, get_unicode_name};
use crate::scm::assert_type;
use crate::warn;

const CHUNKSIZE: usize = 65534;

/// A number as a C++ stream prints it: `%g` with six significant digits.
fn stream_number(x: f64) -> String {
    if x == 0.0 {
        return if x.is_sign_negative() { "-0".to_owned() } else { "0".to_owned() };
    }
    if !x.is_finite() {
        return if x.is_nan() {
            "nan".to_owned()
        } else if x > 0.0 {
            "inf".to_owned()
        } else {
            "-inf".to_owned()
        };
    }
    let scientific = format!("{x:.5e}");
    let (mantissa, exponent) = scientific.split_once('e').expect("exponent");
    let exponent: i32 = exponent.parse().expect("exponent");
    let strip = |s: &str| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_owned() } else { s.to_owned() };
    if !(-4..6).contains(&exponent) {
        let sign = if exponent < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", strip(mantissa), exponent.abs())
    } else {
        strip(&format!("{x:.*}", (5 - exponent) as usize))
    }
}

fn be16(data: &[u8], at: usize) -> u16 {
    data.get(at..at + 2).map_or(0, |b| u16::from_be_bytes([b[0], b[1]]))
}

fn be32(data: &[u8], at: usize) -> u32 {
    data.get(at..at + 4).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// A ratio of two integers computed in single precision, as upstream does.
fn ratio(a: i16, b: u16) -> String {
    stream_number(f64::from(f32::from(a) / f32::from(b)))
}

fn print_header(stream: &mut String, face: &FontFace) {
    stream.push_str("%!PS-TrueTypeFont\n");
    // Upstream requires the 'post' and 'head' tables; missing ones read
    // as zeros here.
    let post = face.table(b"post").unwrap_or(&[]);
    let head = face.table(b"head").unwrap_or(&[]);
    let max_mem_type42 = be32(post, 20);
    if max_mem_type42 != 0 {
        stream.push_str("%%VMUsage: 0 0\n");
    }
    let _ = writeln!(stream, "11 dict begin\n/FontName /{} def", face.postscript_name());
    stream.push_str("/Encoding StandardEncoding def\n/PaintType 0 def\n/FontMatrix [1 0 0 1 0 0] def\n");
    let units_per_em = be16(head, 18);
    let coordinate = |at: usize| ratio(be16(head, at) as i16, units_per_em);
    let _ = writeln!(stream, "/FontBBox [{} {} {} {}] def", coordinate(36), coordinate(38), coordinate(40), coordinate(42));
    stream.push_str("/FontType 42 def\n/FontInfo 8 dict dup begin\n");
    let font_revision = be32(head, 4) as i32;
    let _ = writeln!(stream, "/version ({}) def", stream_number(f64::from(font_revision) / 65536.0));
    let is_fixed_pitch = be32(post, 12) != 0;
    let _ = writeln!(stream, "/isFixedPitch {} def", if is_fixed_pitch { "true" } else { "false" });
    let _ = writeln!(stream, "/UnderlinePosition {} def", ratio(be16(post, 8) as i16, units_per_em));
    let _ = writeln!(stream, "/UnderlineThickness {} def", ratio(be16(post, 10) as i16, units_per_em));
    stream.push_str("end readonly def\n");
}

fn t42_write_table(stream: &mut String, face: &FontFace, buffer: &[u8], is_glyf: bool) {
    let s = buffer.len();
    let mut chunks: Vec<u16> = Vec::new();
    // The low byte of indexToLocFormat.
    let long_offsets = is_glyf && face.table(b"head").and_then(|head| head.get(51)) == Some(&1);

    // The `glyf` table is split into chunks at glyph boundaries only if
    // there are short offsets.  The Type 42 specification expects offsets
    // (and thus chunk lengths) to be even, which cannot be guaranteed for
    // long offsets.  The splitting is only for PostScript interpreters
    // older than version 2013.
    if is_glyf && !long_offsets {
        let loca = face.table(b"loca").unwrap_or(&[]);
        let (mut last_offset, mut last_chunk) = (0usize, 0usize);
        for entry in loca.as_chunks::<2>().0 {
            let offset = usize::from(u16::from_be_bytes([entry[0], entry[1]])) << 1;
            if offset > last_offset + CHUNKSIZE {
                if last_chunk != last_offset {
                    chunks.push((last_offset - last_chunk) as u16);
                }
                // A single glyph with more than 64k data is a
                // pathological case but...
                let mut rest = offset - last_offset;
                while rest > CHUNKSIZE {
                    chunks.push(CHUNKSIZE as u16);
                    rest -= CHUNKSIZE;
                }
                chunks.push(rest as u16);
                last_chunk = offset;
            } else if offset > last_chunk + CHUNKSIZE {
                chunks.push((last_offset - last_chunk) as u16);
                last_chunk = last_offset;
            }
            last_offset = offset;
        }
        chunks.push(s.wrapping_sub(last_chunk) as u16);
    } else if s > CHUNKSIZE {
        let mut rest = s;
        while rest > CHUNKSIZE {
            chunks.push(CHUNKSIZE as u16);
            rest -= CHUNKSIZE;
        }
        chunks.push(rest as u16);
    } else {
        chunks.push(CHUNKSIZE as u16);
    }

    stream.push_str("\n <");
    const XDIGITS: &[u8; 16] = b"0123456789ABCDEF";
    let mut l = 0usize;
    let mut cur_chunk_idx = 0;
    for byte in buffer {
        if chunks.get(cur_chunk_idx).is_some_and(|chunk| l >= usize::from(*chunk)) {
            stream.push_str("\n 00>\n <");
            l = 0;
            cur_chunk_idx += 1;
        }
        if l.is_multiple_of(31) {
            stream.push_str("\n  ");
        }
        stream.push(XDIGITS[usize::from(byte >> 4)] as char);
        stream.push(XDIGITS[usize::from(byte & 0x0f)] as char);
        l += 1;
    }
    // Pad to a four-byte boundary.
    let mut padded = s;
    while !padded.is_multiple_of(4) {
        stream.push_str("00");
        padded += 1;
    }
    stream.push_str("\n  00\n >");
}

fn checksum(data: &[u8]) -> u32 {
    data.chunks(4).fold(0u32, |sum, q| {
        let mut word = [0u8; 4];
        word[..q.len()].copy_from_slice(q);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

fn print_body(stream: &mut String, face: &FontFace) {
    // The header is built anew: the original font might be a collection
    // whose tables are not contiguous, or contain tables that are not
    // indexed at all.
    let tables = face.tables();
    let idx = tables.len() as u32;
    let mut hbuf: Vec<u8> = vec![0x00, 0x01, 0x00, 0x00, (idx >> 8) as u8, idx as u8];
    let (mut i, mut j) = (1u32, 2u32);
    while j <= idx {
        i += 1;
        j <<= 1;
    }
    let entry_selector = i - 1;
    let search_range = 0x10u32 << entry_selector;
    let range_shift = (idx << 4).wrapping_sub(search_range);
    for value in [search_range, entry_selector, range_shift] {
        hbuf.extend([(value >> 8) as u8, value as u8]);
    }

    let mut font_checksum = 0u32;
    let mut offset = 12 + 16 * idx;
    // Quirk: upstream tests the tag left over from enumerating the
    // tables, so the checksum adjustment in `head` is only zeroed (in
    // every table) if `head` comes last.
    let last_is_head = tables.last().is_some_and(|t| &t.tag == b"head");
    for table in tables {
        let data = face.table(&table.tag).unwrap_or(&[]);
        let mut buf = data.to_vec();
        buf.resize((data.len() + 3) & !3, 0);
        if last_is_head && buf.len() >= 12 {
            buf[8..12].fill(0);
        }
        let table_checksum = checksum(&buf);
        font_checksum = font_checksum.wrapping_add(table_checksum);
        hbuf.extend(table.tag);
        hbuf.extend(table_checksum.to_be_bytes());
        hbuf.extend(offset.to_be_bytes());
        hbuf.extend(table.length.to_be_bytes());
        // The offset must be a multiple of 4.
        offset = offset.wrapping_add((table.length + 3) & !3);
    }
    // Add the checksum of the header.
    font_checksum = font_checksum.wrapping_add(checksum(&hbuf));
    font_checksum = 0xB1B0_AFBAu32.wrapping_sub(font_checksum);

    // See Adobe technical note 5012.Type42_Spec.pdf for how the /sfnts
    // array must be constructed.
    stream.push_str("/sfnts [");
    t42_write_table(stream, face, &hbuf, false);
    for table in tables {
        let mut buf = face.table(&table.tag).unwrap_or(&[]).to_vec();
        if &table.tag == b"head" && buf.len() >= 12 {
            // In the second pass simply store the computed font checksum.
            buf[8..12].copy_from_slice(&font_checksum.to_be_bytes());
        }
        let is_glyf_table = &table.tag == b"glyf" && buf.len() > CHUNKSIZE;
        t42_write_table(stream, face, &buf, is_glyf_table);
    }
    stream.push_str("\n] def\n");
}

fn print_trailer(stream: &mut String, face: &FontFace) {
    let num_glyphs = u32::from(be16(face.table(b"maxp").unwrap_or(&[]), 4));
    let _ = writeln!(stream, "/CharStrings {num_glyphs} dict dup begin");
    let ic_map = face.index_to_charcode_map();
    let mut output_count = 0;
    for i in 0..num_glyphs {
        let mut glyph_name = String::new();
        if face.has_glyph_names() {
            match face.glyph_name(i) {
                Some(name) => glyph_name = name,
                None => warn::programming_error("FT_Get_Glyph_Name (): error.", ""),
            }
        }
        if glyph_name.is_empty()
            && let Some(ucode) = ic_map.get(&i)
        {
            glyph_name = get_unicode_name(*ucode);
        }
        if i == 0 {
            glyph_name = ".notdef".to_owned();
        } else if glyph_name == ".notdef" {
            glyph_name.clear();
        }
        if glyph_name.is_empty() {
            glyph_name = get_glyph_index_name(i);
        }
        let _ = write!(stream, "({glyph_name}) cvn {i} def ");
        output_count += 1;
        if output_count % 5 == 0 {
            stream.push('\n');
        }
    }
    stream.push_str("end readonly def\n");
    stream.push_str("FontName currentdict end definefont pop\n");
}

fn create_type42_font(name: &str, idx: i32) -> String {
    let face = face::open_face_checked(name, idx);
    let mut stream = String::new();
    print_header(&mut stream, face);
    print_body(&mut stream, face);
    print_trailer(&mut stream, face);
    stream
}

pub(crate) fn init() {
    prim!("ly:ttf-ps-name", 1, 1, false, |a| {
        assert_type(a[0].is_string(), "ly_ttf_ps_name", 1, a[0], "string")?;
        let i = index_arg("ly_ttf_ps_name", a)?;
        let file_name = a[0].as_string().unwrap_or_default();
        warn::debug_output(&format!("\n[{file_name}"), false, "");
        let ps_name = face::open_face_checked(&file_name, i).postscript_name();
        warn::debug_output("]", false, "");
        Ok(Value::str(&ps_name))
    });
    prim!("ly:ttf->pfa", 1, 1, false, |a| {
        assert_type(a[0].is_string(), "ly_ttf_2_pfa", 1, a[0], "string")?;
        let i = index_arg("ly_ttf_2_pfa", a)?;
        let file_name = a[0].as_string().unwrap_or_default();
        // The debug message starts on a new line.
        warn::debug_output(&format!("[{file_name}"), true, "");
        let font = create_type42_font(&file_name, i);
        warn::debug_output("]", false, "");
        Ok(latin1_string(font.as_bytes()))
    });
}
