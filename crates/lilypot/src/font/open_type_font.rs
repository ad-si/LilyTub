//! OpenType music fonts with LilyPond's own metrics tables
//! (lily/open-type-font.cc, lily/open-type-font-scheme.cc).

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};

use lilypot_scheme::hashtable::{self, Mode};
use lilypot_scheme::{R, Value, error, eval_str, intern, prim};

use super::face::{self, FontFace, OutlineSegment};
use super::{FontMetric, GLYPH_INDEX_INVALID, Kind, unsigned_value};
use crate::dimensions::POINT_CONSTANT;
use crate::geometry::{Box, DOWN, Direction, Interval, Offset, UP};
use crate::scm::{assert_type, is_integer, to_i64, to_real, type_error};
use crate::warn;

/// `load_scheme_table`: the contents of one of the `LILC`, `LILY` and
/// `LILF` tables, read as a list of Scheme data.  The table may be
/// compressed with zlib.
fn load_scheme_table(tag: &[u8; 4], face: &FontFace) -> R {
    use miniz_oxide::inflate::{TINFLStatus, decompress_to_vec_zlib};
    let contents = face.load_font_table(tag);
    let text = match decompress_to_vec_zlib(&contents) {
        Ok(inflated) => inflated,
        // Apparently not a compressed table, so load it as it is.
        Err(e) if matches!(e.status, TINFLStatus::Failed | TINFLStatus::Adler32Mismatch | TINFLStatus::BadParam) => contents,
        Err(_) => warn::error(&format!("cannot uncompress font table: {}", String::from_utf8_lossy(tag)), ""),
    };
    eval_str(&format!("(quote ({}))", String::from_utf8_lossy(&text)))
}

/// `Hash_table::alist_to_hashq_table`.
fn alist_to_hashq_table(alist: Value) -> Value {
    let table = hashtable::make_table();
    for entry in alist.iter() {
        if let Some(p) = entry.as_pair() {
            hashtable::table_set(table, p.car(), p.cdr(), Mode::Eq);
        }
    }
    table
}

fn assq_ref(alist: Value, key: Value) -> Value {
    crate::general::assq(key, alist).and_then(Value::as_pair).map_or(Value::FALSE, |p| p.cdr())
}

/// `Open_type_font`.
pub struct OpenTypeFont {
    face: &'static FontFace,
    postscript_name: String,
    lily_character_table: Value,
    lily_global_table: Value,
    lily_index_to_bbox_table: RefCell<HashMap<usize, Box>>,
    filename: String,
}

impl OpenTypeFont {
    /// Opens the font file and reads its LilyPond tables.
    pub fn open(filename: &str) -> R<&'static FontMetric> {
        let face = face::open_face(filename, 0);
        let lily_character_table = alist_to_hashq_table(load_scheme_table(b"LILC", face)?);
        let lily_global_table = alist_to_hashq_table(load_scheme_table(b"LILY", face)?);
        // Upstream builds the glyph index to character code map here; the
        // face computes it on first use.
        let postscript_name = face.postscript_name();
        Ok(FontMetric::new(Kind::OpenType(OpenTypeFont {
            face,
            postscript_name,
            lily_character_table,
            lily_global_table,
            lily_index_to_bbox_table: RefCell::new(HashMap::new()),
            filename: filename.to_owned(),
        })))
    }

    pub fn face(&self) -> &'static FontFace {
        self.face
    }

    pub fn filename(&self) -> &str {
        &self.filename
    }

    fn char_entry(&self, glyph_name: &str) -> Value {
        hashtable::table_ref(self.lily_character_table, intern(glyph_name), Mode::Eq).unwrap_or(Value::FALSE)
    }

    pub fn ledger_shortening_range(&self, glyph_name: &str) -> Interval {
        let range = Interval::EMPTY;
        let entry = self.char_entry(glyph_name);
        if entry.is_false() {
            return range;
        }
        let Some(range_scm) = assq_ref(entry, intern("ledger-shortening-range")).as_pair() else { return range };
        Interval::new(to_real(range_scm.car(), 0.0), to_real(range_scm.cdr(), 0.0)) * POINT_CONSTANT
    }

    /// The stem attachment point of a note head glyph: `attachment` or,
    /// for down stems, `attachment-down` (as in SMuFL).  Fonts older than
    /// `attachment-down` only have `attachment`; then the second value
    /// is true and the caller rotates the point around the centre of the
    /// note head.
    pub fn attachment_point(&self, glyph_name: &str, d: Direction) -> (Offset, bool) {
        let entry = self.char_entry(glyph_name);
        let o = Offset::new(0.0, 0.0);
        if entry.is_false() {
            return (o, false);
        }
        let mut att_scm = o.to_value();
        let mut rotate = false;
        if d == DOWN {
            att_scm = assq_ref(entry, intern("attachment-down"));
            if att_scm.is_false() {
                rotate = true;
            }
        }
        if d == UP || rotate {
            att_scm = assq_ref(entry, intern("attachment"));
            if att_scm.is_false() {
                warn::warning(&format!("no stem attachment found in font for glyph {glyph_name}"), "");
                return (o, false);
            }
        }
        (POINT_CONSTANT * Offset::from_value(att_scm), rotate)
    }

    pub fn get_indexed_char_dimensions(&self, signed_idx: usize) -> Box {
        if let Some(b) = self.lily_index_to_bbox_table.borrow().get(&signed_idx) {
            return *b;
        }
        let name = match u32::try_from(signed_idx).ok().and_then(|i| self.face.glyph_name(i)) {
            Some(name) => name,
            None => {
                warn::warning("FT_Get_Glyph_Name () Freetype error: invalid argument", "");
                String::new()
            }
        };
        let alist = self.char_entry(&name);
        if alist.is_true() {
            let bbox: Vec<f64> = assq_ref(alist, intern("bbox")).iter().map(|v| to_real(v, 0.0)).collect();
            let coordinate = |i: usize| bbox.get(i).copied().unwrap_or(0.0);
            let mut b = Box::new(Interval::new(coordinate(0), coordinate(2)), Interval::new(coordinate(1), coordinate(3)));
            b.scale(POINT_CONSTANT);
            self.lily_index_to_bbox_table.borrow_mut().insert(signed_idx, b);
            return b;
        }
        let mut b = self.get_unscaled_indexed_char_dimensions(signed_idx);
        b.scale(self.design_size() / self.face.units_per_em());
        b
    }

    pub fn get_units_per_em(&self) -> f64 {
        self.face.units_per_em()
    }

    pub fn name_to_index(&self, name: &str) -> usize {
        match self.face.name_index(name) {
            0 => GLYPH_INDEX_INVALID,
            idx => idx as usize,
        }
    }

    pub fn get_unscaled_indexed_char_dimensions(&self, signed_idx: usize) -> Box {
        self.face.unscaled_indexed_char_dimensions(signed_idx)
    }

    pub fn get_glyph_outline_bbox(&self, signed_idx: usize) -> Box {
        self.face.glyph_outline_bbox(signed_idx)
    }

    /// What `add_outline_to_skyline` walks: the outline of a glyph in
    /// font units and whether its contours run the TrueType way
    /// (clockwise); `None` for a glyph without outline, which is
    /// represented by its metrics box.
    pub fn glyph_outline(&self, signed_idx: usize) -> Option<(Vec<OutlineSegment>, bool)> {
        self.face.glyph_outline(signed_idx).map(|segments| (segments, self.face.is_truetype()))
    }

    pub fn index_to_charcode(&self, i: usize) -> usize {
        // Upstream converts the index to FT_UInt before the lookup.
        match self.face.index_to_charcode_map().get(&(i as u32)) {
            Some(code) => *code as usize,
            None => {
                warn::programming_error("Invalid index for character", "");
                0
            }
        }
    }

    /// The number of glyphs that have a character code, which is one less
    /// than the number of glyphs if only `.notdef` is unencoded.
    pub fn count(&self) -> usize {
        self.face.index_to_charcode_map().len()
    }

    pub fn design_size(&self) -> f64 {
        // The design size is arbitrary for fonts that do not state one.
        let entry = hashtable::table_ref(self.lily_global_table, intern("design_size"), Mode::Eq).unwrap_or(Value::fixnum(1));
        to_real(entry, 0.0) * POINT_CONSTANT
    }

    pub fn get_char_table(&self) -> Value {
        self.lily_character_table
    }

    pub fn get_global_table(&self) -> Value {
        self.lily_global_table
    }

    pub fn font_name(&self) -> String {
        self.postscript_name.clone()
    }

    pub fn glyph_list(&self) -> Value {
        let names: Vec<Value> = (0..self.face.num_glyphs())
            .map(|i| match self.face.glyph_name(i) {
                Some(name) => Value::str(&name),
                None => {
                    warn::warning("FT_Get_Glyph_Name () error: invalid argument", "");
                    Value::str("")
                }
            })
            .collect();
        Value::list(&names)
    }

    pub fn load_font_table(&self, tag: &[u8; 4]) -> Vec<u8> {
        self.face.load_font_table(tag)
    }
}

/// The OpenType font behind a font metric, possibly a scaled one.
fn otf_arg(subr: &str, font: Value) -> R<&'static OpenTypeFont> {
    match as_otf(font) {
        Some(otf) => Ok(otf),
        None => type_error(subr, 1, font, "OpenType font"),
    }
}

fn as_otf(font: Value) -> Option<&'static OpenTypeFont> {
    let fm = font.downcast::<FontMetric>()?;
    match fm.as_modified() {
        Some(modified) => modified.original_font().as_open_type(),
        None => fm.as_open_type(),
    }
}

/// A string holding bytes as Latin-1 characters.
pub(crate) fn latin1_string(bytes: &[u8]) -> Value {
    Value::string(bytes.iter().map(|b| *b as char).collect())
}

fn optional(a: &[Value], i: usize) -> Option<Value> {
    a.get(i).copied().filter(|v| !v.is_undefined())
}

/// The optional font index argument of the procedures working on files.
pub(crate) fn index_arg(subr: &str, a: &[Value]) -> R<i32> {
    let Some(idx) = optional(a, 1) else { return Ok(0) };
    assert_type(is_integer(idx), subr, 2, idx, "integer")?;
    let i = to_i64(idx) as i32;
    if i < 0 {
        warn::warning("font index must be non-negative, using index 0", "");
        return Ok(0);
    }
    Ok(i)
}

fn string_arg(subr: &str, pos: usize, v: Value) -> R<String> {
    assert_type(v.is_string(), subr, pos, v, "string")?;
    Ok(v.as_string().unwrap_or_default())
}

fn be32(buff: [u8; 4]) -> u32 {
    u32::from_be_bytes(buff)
}

/// `ly:get-cff-offset`: reads the table directory straight from the file.
fn get_cff_offset(file_name: &str, mut i: i32) -> Value {
    let Ok(mut fp) = std::fs::File::open(file_name) else {
        warn::warning(&format!("cannot open font filename `{file_name}'"), "");
        return Value::FALSE;
    };
    let mut buff = [0u8; 4];
    let cannot_read = |what: &str| {
        warn::warning(&format!("cannot read {what} of `{file_name}'"), "");
        Value::FALSE
    };
    // `sfnt version` (for OTF) or `TTCTag` (for OTC)
    if fp.read_exact(&mut buff).is_err() {
        return cannot_read("header");
    }
    if &buff == b"ttcf" {
        // Skip `Version`.
        let _ = fp.seek(SeekFrom::Current(4));
        if fp.read_exact(&mut buff).is_err() {
            return cannot_read("numFonts");
        }
        let numfonts = be32(buff) as i32;
        // Quirk: an index equal to the number of fonts passes this test.
        if i > numfonts {
            warn::warning(&format!("font index {i} too large for font `{file_name}', using index 0"), "");
            i = 0;
        }
        if i != 0 {
            let _ = fp.seek(SeekFrom::Current(i64::from(i) * 4));
        }
        if fp.read_exact(&mut buff).is_err() {
            return cannot_read("OffsetTable");
        }
        // Seek to the subfont and skip `sfnt version`.
        let _ = fp.seek(SeekFrom::Start(u64::from(be32(buff)) + 4));
    }
    let mut short = [0u8; 2];
    if fp.read_exact(&mut short).is_err() {
        return cannot_read("numTables");
    }
    let numtables = u16::from_be_bytes(short);
    // Skip `searchRange`, `entrySelector` and `rangeShift`.
    let _ = fp.seek(SeekFrom::Current(6));
    for _ in 0..numtables {
        if fp.read_exact(&mut buff).is_err() {
            return cannot_read("tag");
        }
        if &buff == b"CFF " {
            // Skip `checkSum`.
            let _ = fp.seek(SeekFrom::Current(4));
            if fp.read_exact(&mut buff).is_err() {
                return cannot_read("CFF offset");
            }
            return unsigned_value(u64::from(be32(buff)));
        }
        // Skip `checkSum`, `offset` and `length`.
        let _ = fp.seek(SeekFrom::Current(12));
    }
    warn::warning(&format!("font `{file_name}' index {i} does not have `CFF' table"), "");
    Value::FALSE
}

/// `ly:extract-subfont-from-collection`.
fn extract_subfont_from_collection(collection: &str, mut i: i32, subfont: &str) -> Value {
    let fail = |message: String| {
        warn::warning(&message, "");
        Value::FALSE
    };
    let Ok(mut fi) = std::fs::File::open(collection) else {
        return fail(format!("font `{collection}': cannot open for reading"));
    };
    let mut buff = [0u8; 4];
    if fi.read_exact(&mut buff).is_err() {
        return fail(format!("font `{collection}': cannot read field `ttcTag'"));
    }
    if &buff != b"ttcf" {
        return fail(format!("font `{collection}': not a font collection"));
    }
    if fi.read_exact(&mut buff).is_err() {
        return fail(format!("font `{collection}': cannot read field `majorVersion/minorVersion'"));
    }
    if !(buff[0] == 0 && buff[2] == 0 && buff[3] == 0 && (buff[1] == 1 || buff[1] == 2)) {
        return fail(format!("font `{collection}': invalid TTC header version"));
    }
    if fi.read_exact(&mut buff).is_err() {
        return fail(format!("font `{collection}': cannot read field `numFonts'"));
    }
    let numfonts = be32(buff) as i32;
    // Quirk: an index equal to the number of fonts passes this test.
    if i > numfonts {
        warn::warning(&format!("font `{collection}': index {i} is too large, using index 0"), "");
        i = 0;
    }
    if i != 0 {
        let _ = fi.seek(SeekFrom::Current(i64::from(i) * 4));
    }
    if fi.read_exact(&mut buff).is_err() {
        return fail(format!("font `{collection}': cannot read offset of subfont {i}"));
    }
    let _ = fi.seek(SeekFrom::Start(u64::from(be32(buff))));
    if fi.read_exact(&mut buff).is_err() {
        return fail(format!("font `{collection}': cannot read field `sfntVersion' of subfont {i}"));
    }
    if buff != [0, 1, 0, 0] && &buff != b"OTTO" {
        return fail(format!("font `{collection}': invalid field `sfntVersion' in subfont {i}"));
    }
    let Ok(mut fo) = std::fs::File::create(subfont) else {
        return fail(format!("subfont `{subfont}': cannot open for writing"));
    };
    if fo.write_all(&buff).is_err() {
        return fail(format!("subfont `{subfont}': cannot write field `sfntVersion'"));
    }
    if fi.read_exact(&mut buff).is_err() {
        return fail(format!("font `{collection}': cannot read field `numTables/searchRange' of subfont {i}"));
    }
    let numtables = u32::from(u16::from_be_bytes([buff[0], buff[1]]));
    if fo.write_all(&buff).is_err() {
        return fail(format!("subfont `{subfont}': cannot write field `numTables/searchRange'"));
    }
    if fi.read_exact(&mut buff).is_err() {
        return fail(format!("font `{collection}': cannot read field `entrySelector/rangeShift' of subfont {i}"));
    }
    if fo.write_all(&buff).is_err() {
        return fail(format!("subfont `{subfont}': cannot write field `entrySelector/rangeShift'"));
    }

    struct Table {
        tag: String,
        offset: u32,
        length: u32,
        new_offset: u32,
    }
    let mut tables: Vec<Table> = Vec::new();
    // The header written so far is 12 bytes long.
    let mut next_offset = 12 + numtables * 16;

    // Copy the table records, pointing them at the new table positions.
    for t in 0..numtables {
        if fi.read_exact(&mut buff).is_err() {
            return fail(format!("font `{collection}': cannot read field `tableTag' for table {} of subfont {i}", t + 1));
        }
        let tag: String = buff.iter().map(|b| *b as char).collect();
        if fo.write_all(&buff).is_err() {
            return fail(format!("subfont `{subfont}': cannot write field `tableTag' for table `{tag}'"));
        }
        if fi.read_exact(&mut buff).is_err() {
            return fail(format!("font `{collection}': cannot read field `checkSum' for table `{tag}' of subfont {i}"));
        }
        if fo.write_all(&buff).is_err() {
            return fail(format!("subfont `{subfont}': cannot write field `checkSum' for table `{tag}'"));
        }
        if fi.read_exact(&mut buff).is_err() {
            return fail(format!("font `{collection}': cannot read field `offset' for table `{tag}' of subfont {i}"));
        }
        let offset = be32(buff);
        let new_offset = next_offset;
        if fo.write_all(&new_offset.to_be_bytes()).is_err() {
            return fail(format!("subfont `{subfont}': cannot write field `offset' for table `{tag}'"));
        }
        if fi.read_exact(&mut buff).is_err() {
            return fail(format!("font `{collection}': cannot read field `length' for table `{tag}' of subfont {i}"));
        }
        let length = be32(buff);
        if fo.write_all(&buff).is_err() {
            return fail(format!("subfont `{subfont}': cannot write field `length' for table `{tag}'"));
        }
        next_offset = next_offset.wrapping_add(length);
        // Align the table.
        if next_offset & 0x3 != 0 {
            next_offset = next_offset.wrapping_add(0x3) & 0xffff_fffc;
        }
        tables.push(Table { tag, offset, length, new_offset });
    }

    for table in &tables {
        let mut table_buffer = vec![0u8; table.length as usize];
        let _ = fi.seek(SeekFrom::Start(u64::from(table.offset)));
        let _ = fo.seek(SeekFrom::Start(u64::from(table.new_offset)));
        // Like fread with a zero size, an empty table counts as a failure.
        if table.length == 0 || fi.read_exact(&mut table_buffer).is_err() {
            return fail(format!("font `{collection}': cannot read table `{}' of subfont {i}", table.tag));
        }
        if fo.write_all(&table_buffer).is_err() {
            return fail(format!("subfont `{subfont}': cannot write table `{}'", table.tag));
        }
    }
    Value::TRUE
}

pub(crate) fn init() {
    prim!("ly:otf-font-glyph-info", 2, 0, false, |a| {
        let otf = otf_arg("ly_otf_font_glyph_info", a[0])?;
        assert_type(a[1].is_string(), "ly_otf_font_glyph_info", 2, a[1], "string")?;
        let sym = intern(&a[1].as_string().unwrap_or_default());
        Ok(hashtable::table_ref(otf.get_char_table(), sym, Mode::Eq).unwrap_or(Value::NIL))
    });
    prim!("ly:otf-font-table-data", 2, 0, false, |a| {
        let otf = otf_arg("ly_otf_font_table_data", a[0])?;
        let tag_string = string_arg("ly_otf_font_table_data", 2, a[1])?;
        if tag_string.len() > 4 {
            return error::misc("ly:otf-font-table-data", "tag string must have 4 characters at most: ~s", &[a[1]]);
        }
        // Pad with spaces.
        let mut tag = [b' '; 4];
        tag[..tag_string.len()].copy_from_slice(tag_string.as_bytes());
        Ok(latin1_string(&otf.load_font_table(&tag)))
    });
    prim!("ly:otf-font?", 1, 0, false, |a| Ok(Value::bool(as_otf(a[0]).is_some())));
    prim!("ly:otf-glyph-count", 1, 0, false, |a| Ok(Value::int(otf_arg("ly_otf_glyph_count", a[0])?.count() as i64)));
    prim!("ly:otf-glyph-list", 1, 0, false, |a| Ok(otf_arg("ly_otf_glyph_list", a[0])?.glyph_list()));
    prim!("ly:get-font-format", 1, 1, false, |a| {
        let file_name = string_arg("ly_get_font_format", 1, a[0])?;
        let i = index_arg("ly_get_font_format", a)?;
        Ok(intern(face::open_face_checked(&file_name, i).font_format()))
    });
    prim!("ly:has-glyph-names?", 1, 1, false, |a| {
        let file_name = string_arg("ly_has_glyph_names_p", 1, a[0])?;
        let i = index_arg("ly_has_glyph_names_p", a)?;
        Ok(Value::bool(face::open_face_checked(&file_name, i).has_glyph_names()))
    });
    prim!("ly:get-cff-offset", 1, 1, false, |a| {
        let file_name = string_arg("ly_get_cff_offset", 1, a[0])?;
        let i = index_arg("ly_get_cff_offset", a)?;
        Ok(get_cff_offset(&file_name, i))
    });
    prim!("ly:extract-subfont-from-collection", 3, 0, false, |a| {
        const SUBR: &str = "ly_extract_subfont_from_collection";
        let collection = string_arg(SUBR, 1, a[0])?;
        assert_type(is_integer(a[1]), SUBR, 2, a[1], "integer")?;
        let subfont = string_arg(SUBR, 3, a[2])?;
        let mut i = to_i64(a[1]) as i32;
        if i < 0 {
            warn::warning("font index must be non-negative, using index 0", "");
            i = 0;
        }
        Ok(extract_subfont_from_collection(&collection, i, &subfont))
    });
}
