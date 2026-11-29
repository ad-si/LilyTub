//! Packs the objects of a PDF file into compressed object streams (PDF
//! 1.5), with a compressed cross-reference stream in place of the
//! cross-reference table.
//!
//! krilla writes every object that is not a stream as plain text.  With
//! point-and-click, a score has a link annotation per note, and these
//! dictionaries are most of the file; Ghostscript compresses them in
//! object streams, and so does this pass, run on what krilla writes.
//!
//! The input is expected in the form krilla (pdf-writer) gives it: a
//! classic cross-reference table with one subsection, all objects in use
//! with generation 0, and a trailer.  Anything else is left unchanged.

use miniz_oxide::deflate::compress_to_vec_zlib;

/// Objects per object stream: a reader that needs one object inflates the
/// whole stream.
const OBJECTS_PER_STREAM: usize = 2000;
const COMPRESSION_LEVEL: u8 = 6;

fn is_whitespace(b: u8) -> bool {
    matches!(b, b'\0' | b'\t' | b'\n' | b'\x0c' | b'\r' | b' ')
}

fn is_delimiter(b: u8) -> bool {
    matches!(b, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
}

/// Skips whitespace and comments.
fn skip_space(pdf: &[u8], mut i: usize) -> usize {
    while i < pdf.len() {
        if is_whitespace(pdf[i]) {
            i += 1;
        } else if pdf[i] == b'%' {
            while i < pdf.len() && pdf[i] != b'\n' && pdf[i] != b'\r' {
                i += 1;
            }
        } else {
            break;
        }
    }
    i
}

/// The end of the token at `i`: a string, a hex string, a name, a
/// keyword or number, or a single bracket of an array or dictionary.
fn token_end(pdf: &[u8], i: usize) -> Option<usize> {
    let b = *pdf.get(i)?;
    match b {
        b'(' => {
            let (mut depth, mut j) = (0usize, i);
            while j < pdf.len() {
                match pdf[j] {
                    b'\\' => j += 1,
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(j + 1);
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            None
        }
        b'<' if pdf.get(i + 1) == Some(&b'<') => Some(i + 2),
        b'>' if pdf.get(i + 1) == Some(&b'>') => Some(i + 2),
        b'<' => Some(i + pdf[i..].iter().position(|&c| c == b'>')? + 1),
        b'[' | b']' | b'{' | b'}' => Some(i + 1),
        b')' | b'>' => None,
        _ => {
            let mut j = i + 1;
            while j < pdf.len() && !is_whitespace(pdf[j]) && !is_delimiter(pdf[j]) {
                j += 1;
            }
            Some(j)
        }
    }
}

/// An object of the file: its number and where it starts and ends.
struct Object {
    num: usize,
    /// The whole `N 0 obj ... endobj`.
    start: usize,
    end: usize,
    /// For an object that is not a stream, its value.
    value: Option<(usize, usize)>,
}

/// Reads the object at `start`, which must be object `num`.
fn read_object(pdf: &[u8], num: usize, start: usize) -> Option<Object> {
    let header = format!("{num} 0 obj");
    if !pdf.get(start..)?.starts_with(header.as_bytes()) {
        return None;
    }
    let value_start = skip_space(pdf, start + header.len());
    let mut i = value_start;
    let mut value_end = value_start;
    // The tokens of the stream dictionary, for its /Length.
    let mut depth = 0i32;
    let mut top_level: Vec<&[u8]> = Vec::new();
    loop {
        i = skip_space(pdf, i);
        let end = token_end(pdf, i)?;
        let token = &pdf[i..end];
        if token == b"endobj" {
            return Some(Object { num, start, end, value: Some((value_start, value_end)) });
        }
        if token == b"stream" {
            let data_start = match pdf.get(end..end + 2)? {
                b"\r\n" => end + 2,
                [b'\n', _] => end + 1,
                _ => return None,
            };
            // A direct /Length (`/Length N` not followed by `G R`).
            let length = top_level
                .windows(2)
                .enumerate()
                .find(|(_, w)| w[0] == b"/Length")
                .filter(|(k, _)| top_level.get(k + 3) != Some(&b"R".as_slice()))
                .and_then(|(_, w)| parse_usize(w[1]));
            let data_end = match length {
                Some(length) => data_start + length,
                // Without one, the first `endstream` must be the end.
                None => end + pdf[end..].windows(9).position(|w| w == b"endstream")?,
            };
            let after = skip_space(pdf, data_end);
            if !pdf.get(after..)?.starts_with(b"endstream") {
                return None;
            }
            let after = skip_space(pdf, after + 9);
            if !pdf[after..].starts_with(b"endobj") {
                return None;
            }
            return Some(Object { num, start, end: after + 6, value: None });
        }
        match token {
            b"<<" | b"[" => depth += 1,
            b">>" | b"]" => depth -= 1,
            _ if depth == 1 => top_level.push(token),
            _ => {}
        }
        i = end;
        value_end = end;
    }
}

fn parse_usize(bytes: &[u8]) -> Option<usize> {
    std::str::from_utf8(bytes).ok()?.trim().parse().ok()
}

/// The file with its objects packed in object streams, or `None` if it is
/// not in the expected form.
pub fn pack(pdf: &[u8]) -> Option<Vec<u8>> {
    // `%PDF-1.x` with x >= 5.
    let version = pdf.get(5..8)?;
    if !pdf.starts_with(b"%PDF-") || version < b"1.5".as_slice() || version[1] != b'.' {
        return None;
    }

    // The cross-reference table and the trailer.
    let tail_start = pdf.len().saturating_sub(64);
    let startxref = tail_start + pdf[tail_start..].windows(9).rposition(|w| w == b"startxref")?;
    let xref_offset = parse_usize(pdf[startxref + 9..].split(|&b| b == b'%').next()?)?;
    let mut i = xref_offset;
    if !pdf.get(i..)?.starts_with(b"xref") {
        return None;
    }
    i = skip_space(pdf, i + 4);
    let line_end = i + pdf[i..].iter().position(|&b| b == b'\n' || b == b'\r')?;
    let mut header = std::str::from_utf8(&pdf[i..line_end]).ok()?.split_whitespace();
    if header.next()? != "0" {
        return None;
    }
    let size: usize = header.next()?.parse().ok()?;
    i = skip_space(pdf, line_end);
    let mut offsets = Vec::with_capacity(size);
    for n in 0..size {
        let entry = pdf.get(i + 20 * n..i + 20 * n + 20)?;
        let in_use = entry[17] == b'n';
        if n == 0 {
            if in_use {
                return None;
            }
            continue;
        }
        if !in_use || &entry[11..16] != b"00000" {
            return None;
        }
        offsets.push(parse_usize(&entry[..10])?);
    }
    let trailer = i + 20 * (size - 1) + 20;
    let trailer = skip_space(pdf, trailer);
    if !pdf[trailer..].starts_with(b"trailer") {
        return None;
    }
    let dict_start = skip_space(pdf, trailer + 7);
    if !pdf[dict_start..].starts_with(b"<<") {
        return None;
    }
    let dict_end = dict_start + pdf[dict_start..startxref].windows(2).rposition(|w| w == b">>")?;
    // The entries of the trailer but /Size, which changes, and /Prev,
    // /XRefStm and /Encrypt, which are not expected.
    let mut entries = Vec::new();
    let mut j = dict_start + 2;
    loop {
        j = skip_space(pdf, j);
        if j >= dict_end {
            break;
        }
        let key_end = token_end(pdf, j)?;
        let key = &pdf[j..key_end];
        // The value: one token or a balanced array/dictionary, or `N G R`.
        let mut k = skip_space(pdf, key_end);
        let value_start = k;
        let mut depth = 0i32;
        loop {
            let end = token_end(pdf, k)?;
            match &pdf[k..end] {
                b"[" | b"<<" => depth += 1,
                b"]" | b">>" => depth -= 1,
                _ => {}
            }
            k = end;
            if depth == 0 {
                // An indirect reference continues with `G R`.
                let mut l = skip_space(pdf, k);
                if let Some(e1) = token_end(pdf, l).filter(|&e| pdf[l..e].iter().all(u8::is_ascii_digit) && e > l) {
                    let m = skip_space(pdf, e1);
                    if token_end(pdf, m).is_some_and(|e2| &pdf[m..e2] == b"R") {
                        l = m + 1;
                        k = l;
                    }
                }
                break;
            }
        }
        match key {
            b"/Size" => {}
            b"/Prev" | b"/XRefStm" | b"/Encrypt" => return None,
            _ => entries.push((key.to_vec(), pdf[value_start..k].to_vec())),
        }
        j = k;
    }

    let objects: Vec<Object> = offsets.iter().enumerate().map(|(n, &o)| read_object(pdf, n + 1, o)).collect::<Option<_>>()?;
    let first = objects.iter().map(|o| o.start).min()?;

    let mut out = Vec::with_capacity(pdf.len() / 2);
    out.extend_from_slice(&pdf[..first]);
    // Per object: (type, field 2, field 3) of its cross-reference entry.
    let mut xref = vec![(0u8, 0u64, 0xffffu16); size];
    for o in objects.iter().filter(|o| o.value.is_none()) {
        xref[o.num] = (1, out.len() as u64, 0);
        out.extend_from_slice(&pdf[o.start..o.end]);
        out.push(b'\n');
    }
    let packed: Vec<&Object> = objects.iter().filter(|o| o.value.is_some()).collect();
    let mut next = size;
    for chunk in packed.chunks(OBJECTS_PER_STREAM) {
        let stream_num = next;
        next += 1;
        let (mut index, mut data) = (String::new(), Vec::new());
        for (n, o) in chunk.iter().enumerate() {
            let (s, e) = o.value?;
            index.push_str(&format!("{} {} ", o.num, data.len()));
            data.extend_from_slice(&pdf[s..e]);
            data.push(b'\n');
            xref[o.num] = (2, stream_num as u64, n as u16);
        }
        let mut content = index.into_bytes();
        let first = content.len();
        content.extend_from_slice(&data);
        let compressed = compress_to_vec_zlib(&content, COMPRESSION_LEVEL);
        xref.push((1, out.len() as u64, 0));
        out.extend_from_slice(
            format!(
                "{stream_num} 0 obj\n<</Type/ObjStm/N {}/First {first}/Filter/FlateDecode/Length {}>>\nstream\n",
                chunk.len(),
                compressed.len()
            )
            .as_bytes(),
        );
        out.extend_from_slice(&compressed);
        out.extend_from_slice(b"\nendstream\nendobj\n");
    }

    // The cross-reference stream, which has an entry of its own.
    let xref_num = next;
    let xref_offset = out.len() as u64;
    xref.push((1, xref_offset, 0));
    let offset_bytes = (64 - xref_offset.leading_zeros()).div_ceil(8).max(1) as usize;
    let mut rows = Vec::with_capacity(xref.len() * (offset_bytes + 3));
    for &(kind, field2, field3) in &xref {
        rows.push(kind);
        rows.extend_from_slice(&field2.to_be_bytes()[8 - offset_bytes..]);
        rows.extend_from_slice(&field3.to_be_bytes());
    }
    let compressed = compress_to_vec_zlib(&rows, COMPRESSION_LEVEL);
    let mut dict = format!("<</Type/XRef/Size {}/W[1 {offset_bytes} 2]", xref.len()).into_bytes();
    for (key, value) in &entries {
        dict.extend_from_slice(key);
        if !value.first().is_some_and(|&b| is_delimiter(b)) {
            dict.push(b' ');
        }
        dict.extend_from_slice(value);
    }
    dict.extend_from_slice(format!("/Filter/FlateDecode/Length {}>>", compressed.len()).as_bytes());
    out.extend_from_slice(format!("{xref_num} 0 obj\n").as_bytes());
    out.extend_from_slice(&dict);
    out.extend_from_slice(b"\nstream\n");
    out.extend_from_slice(&compressed);
    out.extend_from_slice(format!("\nendstream\nendobj\nstartxref\n{xref_offset}\n%%EOF\n").as_bytes());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use miniz_oxide::inflate::decompress_to_vec_zlib;

    /// A file with a classic cross-reference table, as pdf-writer writes it.
    fn classic(objects: &[&str]) -> Vec<u8> {
        let mut pdf = b"%PDF-1.7\n%\x80\x80\x80\x80\n\n".to_vec();
        let mut offsets = Vec::new();
        for (n, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n\n", n + 1).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f\r\n", objects.len() + 1).as_bytes());
        for o in offsets {
            pdf.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
        }
        let size = objects.len() + 1;
        pdf.extend_from_slice(format!("trailer\n<</Size {size}/Root 1 0 R/ID[(a\\)b)(c)]>>\nstartxref\n{xref}\n%%EOF").as_bytes());
        pdf
    }

    fn find(hay: &[u8], needle: &[u8], from: usize) -> usize {
        from + hay[from..].windows(needle.len()).position(|w| w == needle).expect("needle")
    }

    fn number_after(hay: &[u8], key: &[u8], from: usize) -> usize {
        let at = find(hay, key, from) + key.len();
        let end = at + hay[at..].iter().position(|b| !b.is_ascii_digit()).unwrap();
        parse_usize(&hay[at..end]).unwrap()
    }

    /// Stream data of the object at `offset`.
    fn stream_data(pdf: &[u8], offset: usize) -> Vec<u8> {
        let len = number_after(pdf, b"/Length ", offset);
        let start = find(pdf, b"stream\n", offset) + 7;
        decompress_to_vec_zlib(&pdf[start..start + len]).expect("inflate")
    }

    /// Every object of a packed file, by number, read through the
    /// cross-reference stream.
    fn read_back(pdf: &[u8]) -> Vec<Vec<u8>> {
        let at = find(pdf, b"startxref\n", pdf.len() - 40) + 10;
        let xref_offset = parse_usize(&pdf[at..at + pdf[at..].iter().position(|&b| b == b'\n').unwrap()]).unwrap();
        let size = number_after(pdf, b"/Size ", xref_offset);
        let w = number_after(pdf, b"/W[1 ", xref_offset);
        let rows = stream_data(pdf, xref_offset);
        assert_eq!(rows.len(), size * (w + 3));
        let field = |b: &[u8]| b.iter().fold(0usize, |acc, &x| acc << 8 | x as usize);
        let mut objects = vec![Vec::new(); size];
        for n in 1..size {
            let row = &rows[n * (w + 3)..(n + 1) * (w + 3)];
            match row[0] {
                1 => {
                    let offset = field(&row[1..1 + w]);
                    assert!(pdf[offset..].starts_with(format!("{n} 0 obj").as_bytes()));
                    objects[n] = pdf[offset..find(pdf, b"\nendstream", offset) + 10].to_vec();
                }
                2 => {
                    let (stream, index) = (field(&row[1..1 + w]), field(&row[1 + w..]));
                    let offset = field(&rows[stream * (w + 3) + 1..stream * (w + 3) + 1 + w]);
                    let first = number_after(pdf, b"/First ", offset);
                    let data = stream_data(pdf, offset);
                    let header: Vec<usize> =
                        std::str::from_utf8(&data[..first]).unwrap().split_whitespace().map(|t| t.parse().unwrap()).collect();
                    assert_eq!(header[2 * index], n);
                    let start = first + header[2 * index + 1];
                    let end = header.get(2 * index + 3).map_or(data.len(), |o| first + o);
                    objects[n] = data[start..end].to_vec();
                }
                kind => panic!("entry type {kind} for object {n}"),
            }
        }
        objects
    }

    #[test]
    fn packs_objects_and_keeps_streams() {
        let objects = [
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R]/Count 1>>",
            "<</Type/Page/Parent 2 0 R/Annots[5 0 R]/Contents 4 0 R>>",
            "<</Length 26>>\nstream\nendobj ) ( << stream junk\nendstream",
            "<</Type/Annot/A<</S/URI/URI(textedit://a\\)b \\\\ \\(c (x) :1:2:3)>>/Rect[1 2 3 4]>>",
            "(endobj stream)",
            "42",
        ];
        let pdf = classic(&objects);
        let packed = pack(&pdf).expect("packed");
        let read = read_back(&packed);
        for (n, body) in objects.iter().enumerate() {
            let got = String::from_utf8_lossy(&read[n + 1]).into_owned();
            if body.contains("stream\n") {
                assert_eq!(got.trim(), format!("{} 0 obj\n{body}", n + 1));
            } else {
                assert_eq!(got.trim(), *body);
            }
        }
        let tail = String::from_utf8_lossy(&packed[packed.len() - 300..]).into_owned();
        assert!(tail.contains("/Root 1 0 R/ID[(a\\)b)(c)]"), "{tail}");
    }

    #[test]
    fn leaves_unexpected_files_alone() {
        let pdf = classic(&["<</Type/Catalog>>"]);
        assert!(pack(&pdf.replace_first(b"%PDF-1.7", b"%PDF-1.4")).is_none());
        assert!(pack(&pdf.replace_first(b"00000 n", b"00001 n")).is_none());
        assert!(pack(&pdf.replace_first(b"/Root", b"/Prev 1/Root")).is_none());
        assert!(pack(&pdf[..pdf.len() - 30]).is_none());
    }

    trait ReplaceFirst {
        fn replace_first(&self, from: &[u8], to: &[u8]) -> Vec<u8>;
    }

    impl ReplaceFirst for Vec<u8> {
        fn replace_first(&self, from: &[u8], to: &[u8]) -> Vec<u8> {
            let at = find(self, from, 0);
            [&self[..at], to, &self[at + from.len()..]].concat()
        }
    }
}
