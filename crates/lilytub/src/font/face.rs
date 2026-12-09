//! Font files and faces: the part of upstream that talks to FreeType
//! (lily/freetype.cc, and the `FT_*` calls in lily/open-type-font.cc,
//! lily/pango-font.cc and lily/ttf.cc), built on `ttf-parser`.
//!
//! Only SFNT containers (TrueType, OpenType/CFF, and collections of them)
//! can be opened; FreeType also reads bare CFF, Type 1 and bitmap formats.

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use ttf_parser::{GlyphId, OutlineBuilder, Tag};

use crate::geometry::{Box, Interval, Offset};
use crate::warn;

/// `Index_to_charcode_map`.
pub type IndexToCharcodeMap = HashMap<u32, u32>;

/// One entry of an SFNT table directory.
#[derive(Clone, Copy, Debug)]
pub struct TableRecord {
  pub tag: [u8; 4],
  pub offset: u32,
  pub length: u32,
}

/// A piece of a glyph outline, in font units, as upstream's
/// `Path_interpreter` sees it: quadratic curves are already replaced by
/// their chords, because the skyline code has no use for them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OutlineSegment {
  Line(Offset, Offset),
  Cubic([Offset; 4]),
}

/// An opened face; plays the role of an `FT_Face`.
pub struct FontFace {
  file_name: String,
  face_index: u32,
  data: &'static [u8],
  shaper: rustybuzz::Face<'static>,
  tables: Vec<TableRecord>,
  index_to_charcode: OnceCell<IndexToCharcodeMap>,
  postscript_name: OnceCell<String>,
  cid_keyed: bool,
  /// Whether Fontconfig sees the face as upright; found out when first
  /// needed.
  roman: OnceCell<bool>,
  /// The results of `name_index`, which searches the glyph names one by
  /// one.
  name_indexes: RefCell<HashMap<std::boxed::Box<str>, u32>>,
  /// The results of `outline_steps`, by glyph.
  outlines: RefCell<HashMap<usize, Option<Rc<[Step]>>>>,
  /// The results of `hb_glyph_extents`, by glyph.
  extents: RefCell<HashMap<u32, Option<GlyphExtents>>>,
}

/// `(x_bearing, y_bearing, width, height)` of a glyph.
pub type GlyphExtents = (i32, i32, i32, i32);

/// Why a face could not be opened (`FT_New_Face` failing).
#[derive(Debug)]
pub enum OpenError {
  UnknownFileFormat,
  /// With FreeType's message for the error code.
  Other(&'static str),
}

thread_local! {
  static FILES: RefCell<HashMap<String, &'static [u8]>> = RefCell::new(HashMap::new());
  static FACES: RefCell<HashMap<(String, u32), &'static FontFace>> = RefCell::new(HashMap::new());
  /// The cache of `get_postscript_name`, keyed by the name FreeType reports.
  static CFF_NAMES: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

fn be16(data: &[u8], at: usize) -> Option<u32> {
  Some(u32::from(u16::from_be_bytes(
    data.get(at..at + 2)?.try_into().ok()?,
  )))
}

fn be32(data: &[u8], at: usize) -> Option<u32> {
  Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// The contents of a font file.  Faces borrow from it for the rest of the
/// run, like everything else on the engine's heap.  The file is mapped
/// rather than read, so that only the parts used take memory (system
/// fonts can be tens of megabytes); fontdb maps font files the same way.
fn file_data(file_name: &str) -> Option<&'static [u8]> {
  if let Some(data) = FILES.with(|f| f.borrow().get(file_name).copied()) {
    return Some(data);
  }
  #[cfg(not(target_family = "wasm"))]
  let data: &'static [u8] = {
    let file = std::fs::File::open(file_name).ok()?;
    // SAFETY: the mapping is read-only and never unmapped.  Like every
    // program that maps font files (FreeType, fontdb), this assumes the
    // file is not truncated or rewritten while the run lasts.
    match unsafe { memmap2::Mmap::map(&file) } {
      Ok(map) => std::boxed::Box::leak(std::boxed::Box::new(map)),
      // Empty files and the like cannot be mapped.
      Err(_) => {
        std::boxed::Box::leak(std::fs::read(file_name).ok()?.into_boxed_slice())
      }
    }
  };
  // WebAssembly cannot map files.
  #[cfg(target_family = "wasm")]
  let data: &'static [u8] =
    std::boxed::Box::leak(std::fs::read(file_name).ok()?.into_boxed_slice());
  FILES.with(|f| f.borrow_mut().insert(file_name.to_owned(), data));
  Some(data)
}

/// Number of faces in a file (`face->num_faces` after opening index -1).
pub fn num_faces(file_name: &str) -> Result<u32, OpenError> {
  let data =
    file_data(file_name).ok_or(OpenError::Other("cannot open resource"))?;
  match ttf_parser::fonts_in_collection(data) {
    Some(n) => Ok(n),
    None if ttf_parser::RawFace::parse(data, 0).is_ok() => Ok(1),
    None => Err(OpenError::UnknownFileFormat),
  }
}

/// The table directory of face `index`, in file order.  Like FreeType,
/// tables that lie outside the file and repeated tags are skipped.
fn table_directory(data: &[u8], index: u32) -> Option<Vec<TableRecord>> {
  let mut base = 0usize;
  if data.get(..4)? == b"ttcf" {
    let count = be32(data, 8)?;
    if index >= count {
      return None;
    }
    base = be32(data, 12 + 4 * index as usize)? as usize;
  }
  let count = be16(data, base + 4)? as usize;
  let mut records: Vec<TableRecord> = Vec::with_capacity(count);
  for i in 0..count {
    let at = base + 12 + 16 * i;
    let tag: [u8; 4] = data.get(at..at + 4)?.try_into().ok()?;
    let offset = be32(data, at + 8)?;
    let length = be32(data, at + 12)?;
    let in_file = (offset as usize) <= data.len()
      && (length as usize) <= data.len() - offset as usize;
    if in_file && !records.iter().any(|r| r.tag == tag) {
      records.push(TableRecord {
        tag,
        offset,
        length,
      });
    }
  }
  Some(records)
}

/// The (GDEF, GSUB, GPOS) table lengths of the fonts whose GDEF table
/// HarfBuzz ignores (`OT::GDEF::is_blocklisted` in hb-ot-layout.cc, as of
/// HarfBuzz 15.1.0, the version the reference LilyPond's Pango uses):
/// their GDEF wrongly makes spacing glyphs marks, which shaping would give
/// no width.  Times New Roman Italic, for one, classes the ASCII double
/// quote as a mark.
const GDEF_BLOCKLIST: &[(u32, u32, u32)] = &[
  // sha1sum:c5ee92f0bca4bfb7d06c4d03e8cf9f9cf75d2e8a Windows 7? timesi.ttf
  (442, 2874, 42038),
  // sha1sum:37fc8c16a0894ab7b749e35579856c73c840867b Windows 7? timesbi.ttf
  (430, 2874, 40662),
  // sha1sum:19fc45110ea6cd3cdd0a5faca256a3797a069a80 Windows 7 timesi.ttf
  (442, 2874, 39116),
  // sha1sum:6d2d3c9ed5b7de87bc84eae0df95ee5232ecde26 Windows 7 timesbi.ttf
  (430, 2874, 39374),
  // sha1sum:8583225a8b49667c077b3525333f84af08c6bcd8 OS X 10.11.3 Times New Roman Italic.ttf
  (490, 3046, 41638),
  // sha1sum:ec0f5a8751845355b7c3271d11f9918a966cb8c9 OS X 10.11.3 Times New Roman Bold Italic.ttf
  (478, 3046, 41902),
  // sha1sum:96eda93f7d33e79962451c6c39a6b51ee893ce8c  tahoma.ttf from Windows 8
  (898, 12554, 46470),
  // sha1sum:20928dc06014e0cd120b6fc942d0c3b1a46ac2bc  tahomabd.ttf from Windows 8
  (910, 12566, 47732),
  // sha1sum:4f95b7e4878f60fa3a39ca269618dfde9721a79e  tahoma.ttf from Windows 8.1
  (928, 23298, 59332),
  // sha1sum:6d400781948517c3c0441ba42acb309584b73033  tahomabd.ttf from Windows 8.1
  (940, 23310, 60732),
  // tahoma.ttf v6.04 from Windows 8.1 x64, see https://bugzilla.mozilla.org/show_bug.cgi?id=1279925
  (964, 23836, 60072),
  // tahomabd.ttf v6.04 from Windows 8.1 x64, see https://bugzilla.mozilla.org/show_bug.cgi?id=1279925
  (976, 23832, 61456),
  // sha1sum:e55fa2dfe957a9f7ec26be516a0e30b0c925f846  tahoma.ttf from Windows 10
  (994, 24474, 60336),
  // sha1sum:7199385abb4c2cc81c83a151a7599b6368e92343  tahomabd.ttf from Windows 10
  (1006, 24470, 61740),
  // tahoma.ttf v6.91 from Windows 10 x64, see https://bugzilla.mozilla.org/show_bug.cgi?id=1279925
  (1006, 24576, 61346),
  // tahomabd.ttf v6.91 from Windows 10 x64, see https://bugzilla.mozilla.org/show_bug.cgi?id=1279925
  (1018, 24572, 62828),
  // sha1sum:b9c84d820c49850d3d27ec498be93955b82772b5  tahoma.ttf from Windows 10 AU
  (1006, 24576, 61352),
  // sha1sum:2bdfaab28174bdadd2f3d4200a30a7ae31db79d2  tahomabd.ttf from Windows 10 AU
  (1018, 24572, 62834),
  // sha1sum:b0d36cf5a2fbe746a3dd277bffc6756a820807a7  Tahoma.ttf from Mac OS X 10.9
  (832, 7324, 47162),
  // sha1sum:12fc4538e84d461771b30c18b5eb6bd434e30fba  Tahoma Bold.ttf from Mac OS X 10.9
  (844, 7302, 45474),
  // sha1sum:eb8afadd28e9cf963e886b23a30b44ab4fd83acc  himalaya.ttf from Windows 7
  (180, 13054, 7254),
  // sha1sum:73da7f025b238a3f737aa1fde22577a6370f77b0  himalaya.ttf from Windows 8
  (192, 12638, 7254),
  // sha1sum:6e80fd1c0b059bbee49272401583160dc1e6a427  himalaya.ttf from Windows 8.1
  (192, 12690, 7254),
  // 8d9267aea9cd2c852ecfb9f12a6e834bfaeafe44  cantarell-fonts-0.0.21/otf/Cantarell-Regular.otf
  // 983988ff7b47439ab79aeaf9a45bd4a2c5b9d371  cantarell-fonts-0.0.21/otf/Cantarell-Oblique.otf
  (188, 248, 3852),
  // 2c0c90c6f6087ffbfea76589c93113a9cbb0e75f  cantarell-fonts-0.0.21/otf/Cantarell-Bold.otf
  // 55461f5b853c6da88069ffcdf7f4dd3f8d7e3e6b  cantarell-fonts-0.0.21/otf/Cantarell-Bold-Oblique.otf
  (188, 264, 3426),
  // d125afa82a77a6475ac0e74e7c207914af84b37a padauk-2.80/Padauk.ttf RHEL 7.2
  (1058, 47032, 11818),
  // 0f7b80437227b90a577cc078c0216160ae61b031 padauk-2.80/Padauk-Bold.ttf RHEL 7.2
  (1046, 47030, 12600),
  // d3dde9aa0a6b7f8f6a89ef1002e9aaa11b882290 padauk-2.80/Padauk.ttf Ubuntu 16.04
  (1058, 71796, 16770),
  // 5f3c98ccccae8a953be2d122c1b3a77fd805093f padauk-2.80/Padauk-Bold.ttf Ubuntu 16.04
  (1046, 71790, 17862),
  // 6c93b63b64e8b2c93f5e824e78caca555dc887c7 padauk-2.80/Padauk-book.ttf
  (1046, 71788, 17112),
  // d89b1664058359b8ec82e35d3531931125991fb9 padauk-2.80/Padauk-bookbold.ttf
  (1058, 71794, 17514),
  // 824cfd193aaf6234b2b4dc0cf3c6ef576c0d00ef padauk-3.0/Padauk-book.ttf
  (1330, 109904, 57938),
  // 91fcc10cf15e012d27571e075b3b4dfe31754a8a padauk-3.0/Padauk-bookbold.ttf
  (1330, 109904, 58972),
  // sha1sum: c26e41d567ed821bed997e937bc0c41435689e85  Padauk.ttf "Padauk Regular" "Version 2.5", see https://crbug.com/681813
  (1004, 59092, 14836),
  // 88d2006ca084f04af2df1954ed714a8c71e8400f  Courier New.ttf from macOS 15
  (588, 5078, 14418),
  // 608e3ebb6dd1aee521cff08eb07d500a2c59df68  Courier New Bold.ttf from macOS 15
  (588, 5078, 14238),
  // d13221044ff054efd78f1cd8631b853c3ce85676  cour.ttf from Windows 10
  (894, 17162, 33960),
  // 68ed4a22d8067fcf1622ac6f6e2f4d3a2e3ec394  courbd.ttf from Windows 10
  (894, 17154, 34472),
  // 4cdb0259c96b7fd7c103821bb8f08f7cc6b211d7  cour.ttf from Windows 8.1
  (816, 7868, 17052),
  // 920483d8a8ed37f7f0afdabbe7f679aece7c75d8  courbd.ttf from Windows 8.1
  (816, 7868, 17138),
];

/// The data the shaper reads face `index` from: the file itself, or, for
/// a font whose GDEF table HarfBuzz ignores, a copy in which that table
/// has length 0.  ttf-parser then finds no GDEF, as HarfBuzz does after
/// replacing the table with an empty blob; the directory stays sorted.
fn shaping_data(
  data: &'static [u8],
  index: u32,
  tables: &[TableRecord],
) -> &'static [u8] {
  let length = |tag: &[u8; 4]| {
    tables
      .iter()
      .find(|r| &r.tag == tag)
      .map_or(0, |r| r.length)
  };
  let key = (length(b"GDEF"), length(b"GSUB"), length(b"GPOS"));
  if key.0 == 0 || !GDEF_BLOCKLIST.contains(&key) {
    return data;
  }
  let base = if data.starts_with(b"ttcf") {
    be32(data, 12 + 4 * index as usize).unwrap_or(0) as usize
  } else {
    0
  };
  let count = be16(data, base + 4).unwrap_or(0) as usize;
  let Some(at) = (0..count)
    .map(|i| base + 12 + 16 * i)
    .find(|&at| data.get(at..at + 4) == Some(b"GDEF"))
  else {
    return data;
  };
  let mut copy = data.to_vec();
  copy[at + 12..at + 16].fill(0);
  std::boxed::Box::leak(copy.into_boxed_slice())
}

/// `open_ft_face` without the fatal error handling.
pub fn try_open_face(
  file_name: &str,
  index: u32,
) -> Result<&'static FontFace, OpenError> {
  let key = (file_name.to_owned(), index);
  if let Some(face) = FACES.with(|f| f.borrow().get(&key).copied()) {
    return Ok(face);
  }
  let data =
    file_data(file_name).ok_or(OpenError::Other("cannot open resource"))?;
  let tables = table_directory(data, index).unwrap_or_default();
  let Some(shaper) =
    rustybuzz::Face::from_slice(shaping_data(data, index, &tables), index)
  else {
    // FreeType distinguishes a bad index from an unreadable file.
    return Err(match num_faces(file_name) {
      Ok(n) if index >= n => OpenError::Other("invalid argument"),
      _ => OpenError::UnknownFileFormat,
    });
  };
  let cid_keyed = tables
    .iter()
    .find(|r| &r.tag == b"CFF ")
    .and_then(|r| data.get(r.offset as usize..(r.offset + r.length) as usize))
    .is_some_and(cff_is_cid_keyed);
  let face: &'static FontFace =
    std::boxed::Box::leak(std::boxed::Box::new(FontFace {
      file_name: file_name.to_owned(),
      face_index: index,
      data,
      shaper,
      tables,
      index_to_charcode: OnceCell::new(),
      postscript_name: OnceCell::new(),
      cid_keyed,
      roman: OnceCell::new(),
      name_indexes: RefCell::new(HashMap::new()),
      outlines: RefCell::new(HashMap::new()),
      extents: RefCell::new(HashMap::new()),
    }));
  FACES.with(|f| f.borrow_mut().insert(key, face));
  Ok(face)
}

/// `open_ft_face`: failures are fatal.
pub fn open_face(file_name: &str, index: u32) -> &'static FontFace {
  match try_open_face(file_name, index) {
    Ok(face) => face,
    Err(OpenError::UnknownFileFormat) => {
      warn::error(&format!("unsupported font format: {file_name}"), "")
    }
    Err(OpenError::Other(message)) => warn::error(
      &format!("error reading font file {file_name}: {message}"),
      "",
    ),
  }
}

/// Opens face `index` of a file after the check all the `ly:` procedures
/// taking a font index make: an index beyond the last face is replaced
/// by 0 with a warning.
pub fn open_face_checked(file_name: &str, mut index: i32) -> &'static FontFace {
  if index > 0 {
    let count = match num_faces(file_name) {
      Ok(n) => n,
      Err(OpenError::UnknownFileFormat) => {
        warn::error(&format!("unsupported font format: {file_name}"), "")
      }
      Err(OpenError::Other(message)) => warn::error(
        &format!("error reading font file {file_name}: {message}"),
        "",
      ),
    };
    if index as u32 >= count {
      warn::warning(
        &format!(
          "font index {index} too large for font `{file_name}', using index 0"
        ),
        "",
      );
      index = 0;
    }
  }
  open_face(file_name, index.max(0) as u32)
}

// ---- CFF header data ttf-parser does not expose -------------------------------

/// The entries of a CFF INDEX starting at `at`, and the offset just after it.
fn cff_index(cff: &[u8], at: usize) -> Option<(Vec<&[u8]>, usize)> {
  let count = be16(cff, at)? as usize;
  if count == 0 {
    return Some((Vec::new(), at + 2));
  }
  let off_size = *cff.get(at + 2)? as usize;
  if !(1..=4).contains(&off_size) {
    return None;
  }
  let offset_at = |i: usize| -> Option<usize> {
    let bytes = cff.get(at + 3 + i * off_size..at + 3 + (i + 1) * off_size)?;
    Some(
      bytes
        .iter()
        .fold(0usize, |acc, b| acc << 8 | usize::from(*b)),
    )
  };
  let data_start = at + 3 + (count + 1) * off_size - 1;
  let mut items = Vec::with_capacity(count);
  for i in 0..count {
    items.push(
      cff.get(data_start + offset_at(i)?..data_start + offset_at(i + 1)?)?,
    );
  }
  Some((items, data_start + offset_at(count)?))
}

/// The first font name in a `CFF ` table: what FreeType reports as the
/// PostScript name of the bare CFF font.
fn cff_font_name(cff: &[u8]) -> Option<String> {
  let header_size = *cff.get(2)? as usize;
  let (names, _) = cff_index(cff, header_size)?;
  names
    .first()
    .map(|name| String::from_utf8_lossy(name).into_owned())
}

/// Whether the top DICT has a ROS operator, i.e. the font is CID-keyed.
fn cff_is_cid_keyed(cff: &[u8]) -> bool {
  let top_dict = || -> Option<&[u8]> {
    let header_size = *cff.get(2)? as usize;
    let (_, after_names) = cff_index(cff, header_size)?;
    let (dicts, _) = cff_index(cff, after_names)?;
    dicts.first().copied()
  };
  let Some(dict) = top_dict() else { return false };
  let mut i = 0;
  while i < dict.len() {
    match dict[i] {
      12 => {
        if dict.get(i + 1) == Some(&30) {
          return true;
        }
        i += 2;
      }
      0..=21 => i += 1,
      28 => i += 3,
      29 => i += 5,
      30 => {
        // A real number: nibbles up to the terminating 0xf.
        i += 1;
        while i < dict.len() && dict[i] & 0x0f != 0x0f && dict[i] >> 4 != 0x0f {
          i += 1;
        }
        i += 1;
      }
      32..=246 => i += 1,
      247..=254 => i += 2,
      _ => i += 1,
    }
  }
  false
}

// ---- outlines -----------------------------------------------------------------

type Point = (i64, i64);

/// A step of walking an outline, as the callbacks of
/// `FT_Outline_Decompose` receive it.  Coordinates are integers, as in
/// an outline FreeType loaded unscaled.
#[derive(Clone, Copy)]
enum Step {
  MoveTo(Point),
  LineTo(Point),
  ConicTo(Point, Point),
  CubicTo(Point, Point, Point),
  Close,
}

/// A coordinate in font units, scaled, as an SVG number with at most
/// four decimals and no trailing zeros.
fn svg_number(v: i64, scale: f64) -> String {
  let s = format!("{:.4}", v as f64 * scale);
  let s = s.trim_end_matches('0').trim_end_matches('.');
  if s == "-0" {
    "0".to_owned()
  } else {
    s.to_owned()
  }
}

/// Collects the steps of an outline.
struct StepCollector {
  steps: Vec<Step>,
  /// FreeType moves TrueType glyphs so that their left edge is at the
  /// left side bearing.
  x_shift: f32,
}

impl StepCollector {
  /// The points between two consecutive off-curve points of a
  /// TrueType outline are implied; FreeType computes them in integers,
  /// dropping the half.  Other coordinates are whole numbers in all
  /// but unusual fonts.
  fn point(&self, x: f32, y: f32) -> Point {
    let to_integer = |v: f32| {
      if v.fract().abs() == 0.5 {
        v.trunc() as i64
      } else {
        v.round() as i64
      }
    };
    (to_integer(x + self.x_shift), to_integer(y))
  }
}

impl OutlineBuilder for StepCollector {
  fn move_to(&mut self, x: f32, y: f32) {
    self.steps.push(Step::MoveTo(self.point(x, y)));
  }
  fn line_to(&mut self, x: f32, y: f32) {
    self.steps.push(Step::LineTo(self.point(x, y)));
  }
  fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
    self
      .steps
      .push(Step::ConicTo(self.point(x1, y1), self.point(x, y)));
  }
  fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
    self.steps.push(Step::CubicTo(
      self.point(x1, y1),
      self.point(x2, y2),
      self.point(x, y),
    ));
  }
  fn close(&mut self) {
    self.steps.push(Step::Close);
  }
}

/// The extent of a set of points (an `FT_BBox`).
#[derive(Clone, Copy)]
struct IntBox {
  x_min: i64,
  y_min: i64,
  x_max: i64,
  y_max: i64,
}

impl IntBox {
  const EMPTY: IntBox = IntBox {
    x_min: i64::MAX,
    y_min: i64::MAX,
    x_max: i64::MIN,
    y_max: i64::MIN,
  };

  fn update(&mut self, p: Point) {
    self.x_min = self.x_min.min(p.0);
    self.x_max = self.x_max.max(p.0);
    self.y_min = self.y_min.min(p.1);
    self.y_max = self.y_max.max(p.1);
  }

  fn to_box(self) -> Box {
    Box::new(
      Interval::new(self.x_min as f64, self.x_max as f64),
      Interval::new(self.y_min as f64, self.y_max as f64),
    )
  }
}

/// `FT_MulDiv`: `a * b / c`, rounded to the nearest integer.
fn ft_mul_div(a: i64, b: i64, c: i64) -> i64 {
  let negative = (a < 0) ^ (b < 0) ^ (c < 0);
  let (a, b, c) = (a.abs(), b.abs(), c.abs());
  let d = if c > 0 {
    (a * b + (c >> 1)) / c
  } else {
    0x7fff_ffff
  };
  if negative { -d } else { d }
}

/// `BBox_Conic_Check`: extends a range by the extremum of a conic arc.
fn bbox_conic_check(y1: i64, y2: i64, y3: i64, min: &mut i64, max: &mut i64) {
  // The extremum lies at t = (y1 - y2) / (y1 - 2*y2 + y3).
  let (y1, y3) = (y1 - y2, y3 - y2);
  let y2 = y2 + ft_mul_div(y1, y3, y1 + y3);
  *min = (*min).min(y2);
  *max = (*max).max(y2);
}

/// `cubic_peak`: the maximum of a cubic arc whose maximum is positive,
/// found by repeated bisection in integer arithmetic.
fn cubic_peak(mut q1: i64, mut q2: i64, mut q3: i64, mut q4: i64) -> i64 {
  let mut peak = 0;
  let bits = (q1.abs() | q2.abs() | q3.abs() | q4.abs()) as u32;
  // FT_MSB: the index of the most significant bit.
  let mut shift = 27 - (31 - bits.leading_zeros() as i32);
  if shift > 0 {
    // Using two extra bits is enough.
    shift = shift.min(2);
    q1 <<= shift;
    q2 <<= shift;
    q3 <<= shift;
    q4 <<= shift;
  } else {
    q1 >>= -shift;
    q2 >>= -shift;
    q3 >>= -shift;
    q4 >>= -shift;
  }
  // For a peak to exist above 0, the cubic segment must have at least
  // one of its control off-points above 0.
  while q2 > 0 || q3 > 0 {
    // Determine which half contains the maximum and split.
    if q1 + q2 > q3 + q4 {
      q4 += q3;
      q3 += q2;
      q2 += q1;
      q4 += q3;
      q3 += q2;
      q4 = (q4 + q3) >> 3;
      q3 >>= 2;
      q2 >>= 1;
    } else {
      q1 += q2;
      q2 += q3;
      q3 += q4;
      q1 += q2;
      q2 += q3;
      q1 = (q1 + q2) >> 3;
      q2 >>= 2;
      q3 >>= 1;
    }
    // Check whether either end reached the maximum.
    if q1 == q2 && q1 >= q3 {
      peak = q1;
      break;
    }
    if q3 == q4 && q2 <= q4 {
      peak = q4;
      break;
    }
  }
  if shift > 0 {
    peak >> shift
  } else {
    peak << -shift
  }
}

/// `BBox_Cubic_Check`.
fn bbox_cubic_check(
  p1: i64,
  p2: i64,
  p3: i64,
  p4: i64,
  min: &mut i64,
  max: &mut i64,
) {
  if p2 > *max || p3 > *max {
    *max += cubic_peak(p1 - *max, p2 - *max, p3 - *max, p4 - *max);
  }
  // Now flip the signs to update the minimum.
  if p2 < *min || p3 < *min {
    *min -= cubic_peak(*min - p1, *min - p2, *min - p3, *min - p4);
  }
}

/// `FT_Outline_Get_BBox`: the exact bounding box of an outline.
fn outline_bbox(steps: &[Step]) -> IntBox {
  // The box of all points and the box of the on-curve points.
  let mut cbox = IntBox::EMPTY;
  let mut bbox = IntBox::EMPTY;
  for step in steps {
    match *step {
      Step::MoveTo(to) | Step::LineTo(to) => {
        cbox.update(to);
        bbox.update(to);
      }
      Step::ConicTo(control, to) => {
        cbox.update(control);
        cbox.update(to);
        bbox.update(to);
      }
      Step::CubicTo(control1, control2, to) => {
        cbox.update(control1);
        cbox.update(control2);
        cbox.update(to);
        bbox.update(to);
      }
      Step::Close => {}
    }
  }
  if cbox.x_min >= bbox.x_min
    && cbox.x_max <= bbox.x_max
    && cbox.y_min >= bbox.y_min
    && cbox.y_max <= bbox.y_max
  {
    return bbox;
  }
  // Some control points are outside the box of the on-curve points:
  // only arcs with such a control point can reach new extremes.
  let mut last = (0, 0);
  for step in steps {
    match *step {
      Step::MoveTo(to) | Step::LineTo(to) => last = to,
      Step::ConicTo(control, to) => {
        if control.0 < bbox.x_min || control.0 > bbox.x_max {
          bbox_conic_check(
            last.0,
            control.0,
            to.0,
            &mut bbox.x_min,
            &mut bbox.x_max,
          );
        }
        if control.1 < bbox.y_min || control.1 > bbox.y_max {
          bbox_conic_check(
            last.1,
            control.1,
            to.1,
            &mut bbox.y_min,
            &mut bbox.y_max,
          );
        }
        last = to;
      }
      Step::CubicTo(c1, c2, to) => {
        if c1.0 < bbox.x_min
          || c1.0 > bbox.x_max
          || c2.0 < bbox.x_min
          || c2.0 > bbox.x_max
        {
          bbox_cubic_check(
            last.0,
            c1.0,
            c2.0,
            to.0,
            &mut bbox.x_min,
            &mut bbox.x_max,
          );
        }
        if c1.1 < bbox.y_min
          || c1.1 > bbox.y_max
          || c2.1 < bbox.y_min
          || c2.1 > bbox.y_max
        {
          bbox_cubic_check(
            last.1,
            c1.1,
            c2.1,
            to.1,
            &mut bbox.y_min,
            &mut bbox.y_max,
          );
        }
        last = to;
      }
      Step::Close => {}
    }
  }
  bbox
}

/// The control box of an outline: the extent of all its points, control
/// points included.
#[derive(Default)]
struct ControlBox {
  b: Option<(f32, f32, f32, f32)>,
}

impl ControlBox {
  fn add(&mut self, x: f32, y: f32) {
    self.b = Some(match self.b {
      None => (x, y, x, y),
      Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
    });
  }
}

/// The control box the way HarfBuzz computes it for CFF glyphs: a contour
/// only counts once something is drawn in it.
#[derive(Default)]
struct DrawnBounds {
  bounds: ControlBox,
  pending_start: Option<(f32, f32)>,
}

impl DrawnBounds {
  fn open(&mut self) {
    if let Some((x, y)) = self.pending_start.take() {
      self.bounds.add(x, y);
    }
  }
}

impl OutlineBuilder for DrawnBounds {
  fn move_to(&mut self, x: f32, y: f32) {
    self.pending_start = Some((x, y));
  }
  fn line_to(&mut self, x: f32, y: f32) {
    self.open();
    self.bounds.add(x, y);
  }
  fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
    self.open();
    self.bounds.add(x1, y1);
    self.bounds.add(x, y);
  }
  fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
    self.open();
    self.bounds.add(x1, y1);
    self.bounds.add(x2, y2);
    self.bounds.add(x, y);
  }
  fn close(&mut self) {}
}

/// The extent of an outline scaled to the font size and sheared, as
/// HarfBuzz measures the glyphs of a font with synthetic slant.
struct SlantedBounds {
  mult: f32,
  slant: f32,
  x_shift: f32,
  /// `(xmin, ymin, xmax, ymax)`; an untouched `hb_extents_t` is void.
  extents: (f32, f32, f32, f32),
}

impl SlantedBounds {
  fn add(&mut self, x: f32, y: f32) {
    let y = y * self.mult;
    let x = (x + self.x_shift) * self.mult + y * self.slant;
    let (xmin, ymin, xmax, ymax) = self.extents;
    self.extents = if xmin > xmax {
      (x, y, x, y)
    } else {
      (xmin.min(x), ymin.min(y), xmax.max(x), ymax.max(y))
    };
  }
}

impl OutlineBuilder for SlantedBounds {
  fn move_to(&mut self, x: f32, y: f32) {
    self.add(x, y);
  }
  fn line_to(&mut self, x: f32, y: f32) {
    self.add(x, y);
  }
  fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
    self.add(x1, y1);
    self.add(x, y);
  }
  fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
    self.add(x1, y1);
    self.add(x2, y2);
    self.add(x, y);
  }
  fn close(&mut self) {}
}

impl FontFace {
  pub fn file_name(&self) -> &str {
    &self.file_name
  }

  /// `face->face_index`.
  pub fn face_index(&self) -> u32 {
    self.face_index
  }

  /// The contents of the font file.
  pub fn data(&self) -> &'static [u8] {
    self.data
  }

  /// Whether Fontconfig gives the face the slant "roman" (`face_style`).
  pub fn is_roman(&self) -> bool {
    *self.roman.get_or_init(|| {
      super::font_config::face_style(self.data, self.face_index)
        .is_none_or(|style| style.slant == 0.0)
    })
  }

  pub fn face(&self) -> &ttf_parser::Face<'static> {
    &self.shaper
  }

  /// The face as the shaper wants it.
  pub fn shaper(&self) -> &rustybuzz::Face<'static> {
    &self.shaper
  }

  /// `face->units_per_EM`.
  pub fn units_per_em(&self) -> f64 {
    f64::from(self.face().units_per_em())
  }

  /// `face->num_glyphs`.
  pub fn num_glyphs(&self) -> u32 {
    u32::from(self.face().number_of_glyphs())
  }

  /// The table directory (`FT_Sfnt_Table_Info`).
  pub fn tables(&self) -> &[TableRecord] {
    &self.tables
  }

  /// `FT_Load_Sfnt_Table`; `None` if the table is missing.
  pub fn table(&self, tag: &[u8; 4]) -> Option<&'static [u8]> {
    let record = self.tables.iter().find(|r| &r.tag == tag)?;
    self
      .data
      .get(record.offset as usize..(record.offset + record.length) as usize)
  }

  /// `load_font_table`: a missing table is reported and read as empty.
  pub fn load_font_table(&self, tag: &[u8; 4]) -> Vec<u8> {
    match self.table(tag) {
      Some(data) => data.to_vec(),
      None => {
        warn::programming_error("FreeType error: SFNT font table missing", "");
        Vec::new()
      }
    }
  }

  /// `get_font_format`: "TrueType", "CFF" or "CFF2".
  pub fn font_format(&self) -> &'static str {
    // 'CFF2' fonts use the 'CFF' technology but cannot be embedded in
    // PostScript files; upstream tells them apart by the table.
    if self.table(b"CFF2").is_some() {
      "CFF2"
    } else if self.table(b"CFF ").is_some() {
      "CFF"
    } else {
      "TrueType"
    }
  }

  pub fn is_cid_keyed(&self) -> bool {
    self.cid_keyed
  }

  fn post_version(&self) -> Option<u32> {
    be32(self.table(b"post")?, 0)
  }

  /// `FT_HAS_GLYPH_NAMES`.
  pub fn has_glyph_names(&self) -> bool {
    // CFF fonts carry names in their charset unless they are
    // CID-keyed; everything else depends on the 'post' table.
    if self.font_format() == "CFF" && !self.cid_keyed {
      return true;
    }
    self.post_version().is_some_and(|v| v != 0x0003_0000)
  }

  /// `FT_Get_Glyph_Name`.  `None` stands for a FreeType error; a glyph
  /// without a name in a font that has names gives `.notdef` or an
  /// empty string, as FreeType does.
  ///
  /// Format 1.0 'post' tables (the standard Macintosh glyph order
  /// without explicit names) are not read: such fonts appear to have
  /// unnamed glyphs.
  pub fn glyph_name(&self, glyph: u32) -> Option<String> {
    if !self.has_glyph_names() || glyph >= self.num_glyphs() {
      return None;
    }
    let id = GlyphId(glyph as u16);
    let face = self.face();
    if self.font_format() == "CFF" {
      return face
        .tables()
        .cff
        .as_ref()
        .and_then(|cff| cff.glyph_name(id))
        .map(str::to_owned);
    }
    Some(
      face
        .tables()
        .post
        .and_then(|post| post.glyph_name(id))
        .unwrap_or("")
        .to_owned(),
    )
  }

  /// `FT_Get_Name_Index`: 0 if there is no glyph of that name.
  pub fn name_index(&self, name: &str) -> u32 {
    if let Some(&index) = self.name_indexes.borrow().get(name) {
      return index;
    }
    let index = self.uncached_name_index(name);
    self.name_indexes.borrow_mut().insert(name.into(), index);
    index
  }

  fn uncached_name_index(&self, name: &str) -> u32 {
    let face = self.face();
    let found = if self.font_format() == "CFF" {
      face
        .tables()
        .cff
        .as_ref()
        .and_then(|cff| cff.glyph_index_by_name(name))
    } else {
      face
        .tables()
        .post
        .and_then(|post| post.glyph_index_by_name(name))
    };
    found.map_or(0, |id| u32::from(id.0))
  }

  /// `FT_Get_CID_From_Glyph_Index`; `None` if the font is not CID-keyed.
  pub fn cid_from_glyph_index(&self, glyph: u32) -> Option<u32> {
    self
      .face()
      .tables()
      .cff
      .as_ref()?
      .glyph_cid(GlyphId(glyph as u16))
      .map(u32::from)
  }

  /// `FT_Get_Postscript_Name`: name ID 6 from the 'name' table, the
  /// Windows entry preferred over the Macintosh one, without the
  /// characters PostScript does not allow in names.
  fn sfnt_postscript_name(&self) -> Option<String> {
    let name = self.table(b"name")?;
    let count = be16(name, 2)? as usize;
    let storage = be16(name, 4)? as usize;
    let (mut win, mut apple) = (None, None);
    for i in 0..count {
      let at = 6 + 12 * i;
      let (platform, encoding, language) =
        (be16(name, at)?, be16(name, at + 2)?, be16(name, at + 4)?);
      let (name_id, length, offset) = (
        be16(name, at + 6)?,
        be16(name, at + 8)? as usize,
        be16(name, at + 10)? as usize,
      );
      if name_id != 6 || length == 0 {
        continue;
      }
      let Some(bytes) = name.get(storage + offset..storage + offset + length)
      else {
        continue;
      };
      if platform == 3 && (encoding == 1 || encoding == 0) && language == 0x409
      {
        win = Some(bytes);
      }
      if platform == 1 && encoding == 0 && language == 0 {
        apple = Some(bytes);
      }
    }
    let is_postscript =
      |c: u8| (33..=126).contains(&c) && !b"[](){}<>/%".contains(&c);
    if let Some(bytes) = win {
      return Some(
        bytes
          .as_chunks::<2>()
          .0
          .iter()
          .filter(|c| c[0] == 0 && is_postscript(c[1]))
          .map(|c| c[1] as char)
          .collect(),
      );
    }
    apple.map(|bytes| {
      bytes
        .iter()
        .filter(|c| is_postscript(**c))
        .map(|c| *c as char)
        .collect()
    })
  }

  /// The family name: the typographic family if the font names one,
  /// else the plain family.
  pub fn family_name(&self) -> String {
    let names = self.face().names();
    let find = |id: u16| {
      names
        .into_iter()
        .filter(|n| n.name_id == id && n.is_unicode())
        .find_map(|n| n.to_string())
    };
    find(ttf_parser::name_id::TYPOGRAPHIC_FAMILY)
      .or_else(|| find(ttf_parser::name_id::FAMILY))
      .unwrap_or_default()
  }

  /// `get_cff_name`: the name of the font in the 'CFF ' table.
  pub fn cff_name(&self) -> String {
    let table = self.load_font_table(b"CFF ");
    match cff_font_name(&table) {
      Some(name) => name,
      None => {
        warn::programming_error("cannot get CFF name", "");
        String::new()
      }
    }
  }

  /// `get_postscript_name`.
  pub fn postscript_name(&self) -> String {
    self
      .postscript_name
      .get_or_init(|| self.compute_postscript_name())
      .clone()
  }

  fn compute_postscript_name(&self) -> String {
    let Some(face_ps_name) = self.sfnt_postscript_name() else {
      warn::warning("cannot get postscript name", "");
      return String::new();
    };
    if self.font_format() != "CFF" {
      return face_ps_name;
    }
    // Only the 'CFF ' table of OTF and OTC fonts is embedded in the
    // PostScript output, so its name is the one that counts.
    if let Some(cached) =
      CFF_NAMES.with(|c| c.borrow().get(&face_ps_name).cloned())
    {
      return cached;
    }
    let cff_name = self.cff_name();
    if cff_name.is_empty() {
      warn::warning(
        &format!("cannot get CFF name from font {face_ps_name}"),
        "",
      );
      return face_ps_name;
    }
    if face_ps_name != cff_name {
      warn::debug_output(
        &format!("Subsitute font name: {face_ps_name} => {cff_name}"),
        true,
        "",
      );
    } else {
      warn::debug_output(
        &format!("CFF name for font {cff_name} is the same."),
        true,
        "",
      );
    }
    CFF_NAMES.with(|c| c.borrow_mut().insert(face_ps_name, cff_name.clone()));
    cff_name
  }

  /// `make_index_to_charcode_map`, computed once per face (upstream
  /// caches per file name and index in `All_font_metrics`).
  pub fn index_to_charcode_map(&self) -> &IndexToCharcodeMap {
    self.index_to_charcode.get_or_init(|| {
      let mut map = IndexToCharcodeMap::new();
      let Some(cmap) = self.face().tables().cmap else {
        return map;
      };
      let subtables: Vec<_> = cmap
        .subtables
        .into_iter()
        .filter(|s| {
          s.is_unicode()
            && !matches!(
              s.format,
              ttf_parser::cmap::Format::UnicodeVariationSequences(_)
            )
        })
        .collect();
      // FreeType's choice of the Unicode charmap: the last UCS-4
      // one, else the last Unicode one.
      let is_ucs4 = |s: &ttf_parser::cmap::Subtable| {
        (s.platform_id == ttf_parser::PlatformId::Windows
          && s.encoding_id == 10)
          || (s.platform_id == ttf_parser::PlatformId::Unicode
            && s.encoding_id == 4)
      };
      let Some(chosen) = subtables
        .iter()
        .rev()
        .find(|s| is_ucs4(s))
        .or(subtables.last())
      else {
        return map;
      };
      // Character codes come in increasing order, so the highest
      // code mapped to a glyph wins.
      chosen.codepoints(|code| {
        if let Some(glyph) = chosen.glyph_index(code)
          && glyph.0 != 0
        {
          map.insert(u32::from(glyph.0), code);
        }
      });
      map
    })
  }

  fn has_outlines(&self) -> bool {
    let tables = self.face().tables();
    tables.glyf.is_some() || tables.cff.is_some() || tables.cff2.is_some()
  }

  /// The glyph whose metrics position a TrueType glyph: a component of
  /// a composite glyph can be flagged to lend its metrics to the whole.
  fn truetype_metrics_glyph(&self, glyph: GlyphId) -> GlyphId {
    const ARG_1_AND_2_ARE_WORDS: u32 = 0x0001;
    const WE_HAVE_A_SCALE: u32 = 0x0008;
    const MORE_COMPONENTS: u32 = 0x0020;
    const WE_HAVE_AN_X_AND_Y_SCALE: u32 = 0x0040;
    const WE_HAVE_A_TWO_BY_TWO: u32 = 0x0080;
    const USE_MY_METRICS: u32 = 0x0200;
    let (Some(head), Some(loca), Some(glyf)) = (
      self.table(b"head"),
      self.table(b"loca"),
      self.table(b"glyf"),
    ) else {
      return glyph;
    };
    let long_offsets = be16(head, 50) == Some(1);
    let offset = |g: u16| -> Option<usize> {
      if long_offsets {
        be32(loca, 4 * usize::from(g)).map(|o| o as usize)
      } else {
        be16(loca, 2 * usize::from(g)).map(|o| 2 * o as usize)
      }
    };
    let mut current = glyph;
    // Components can lend metrics they borrowed themselves.
    'glyphs: for _ in 0..8 {
      let (Some(start), Some(end)) =
        (offset(current.0), current.0.checked_add(1).and_then(offset))
      else {
        break;
      };
      let Some(data) = glyf.get(start..end) else {
        break;
      };
      // A negative number of contours marks a composite glyph.
      if be16(data, 0).is_none_or(|contours| contours < 0x8000) {
        break;
      }
      let mut at = 10;
      loop {
        let (Some(flags), Some(component)) =
          (be16(data, at), be16(data, at + 2))
        else {
          break 'glyphs;
        };
        if flags & USE_MY_METRICS != 0 {
          current = GlyphId(component as u16);
          continue 'glyphs;
        }
        at += 4
          + if flags & ARG_1_AND_2_ARE_WORDS != 0 {
            4
          } else {
            2
          };
        at += if flags & WE_HAVE_A_SCALE != 0 {
          2
        } else if flags & WE_HAVE_AN_X_AND_Y_SCALE != 0 {
          4
        } else if flags & WE_HAVE_A_TWO_BY_TWO != 0 {
          8
        } else {
          0
        };
        if flags & MORE_COMPONENTS == 0 {
          break 'glyphs;
        }
      }
    }
    current
  }

  /// The steps of a glyph's outline as FreeType would report them for
  /// the unscaled glyph; `None` if the font has no outlines.
  ///
  /// Difference from FreeType: a TrueType contour that begins with an
  /// off-curve point is walked from another of its points.
  fn outline_steps(&self, glyph: usize) -> Option<Rc<[Step]>> {
    if let Some(steps) = self.outlines.borrow().get(&glyph) {
      return steps.clone();
    }
    let steps = self.uncached_outline_steps(glyph).map(Rc::from);
    self.outlines.borrow_mut().insert(glyph, steps.clone());
    steps
  }

  fn uncached_outline_steps(&self, glyph: usize) -> Option<Vec<Step>> {
    if !self.has_outlines() {
      return None;
    }
    let Ok(id) = u16::try_from(glyph).map(GlyphId) else {
      return Some(Vec::new());
    };
    let face = self.face();
    let metrics_id = self.truetype_metrics_glyph(id);
    let x_shift =
      match face.tables().glyf.and_then(|glyf| glyf.bbox(metrics_id)) {
        Some(bbox) => face
          .glyph_hor_side_bearing(metrics_id)
          .map_or(0.0, |lsb| f32::from(lsb) - f32::from(bbox.x_min)),
        None => 0.0,
      };
    let mut collector = StepCollector {
      steps: Vec::new(),
      x_shift,
    };
    let outlined = face.outline_glyph(id, &mut collector);
    Some(if outlined.is_some() {
      collector.steps
    } else {
      Vec::new()
    })
  }

  /// `ly_FT_get_unscaled_indexed_char_dimensions`: the glyph's metrics
  /// box in font units.  FreeType derives it from the control box of
  /// the unscaled outline.
  pub fn unscaled_indexed_char_dimensions(&self, glyph: usize) -> Box {
    let mut cbox = IntBox::EMPTY;
    for &step in self.outline_steps(glyph).as_deref().unwrap_or_default() {
      match step {
        Step::MoveTo(to) | Step::LineTo(to) => cbox.update(to),
        Step::ConicTo(control, to) => {
          cbox.update(control);
          cbox.update(to);
        }
        Step::CubicTo(control1, control2, to) => {
          cbox.update(control1);
          cbox.update(control2);
          cbox.update(to);
        }
        Step::Close => {}
      }
    }
    if cbox.x_min > cbox.x_max {
      return Box::new(Interval::new(0.0, 0.0), Interval::new(0.0, 0.0));
    }
    cbox.to_box()
  }

  /// The outline of a glyph as `ly_FT_add_outline_to_skyline` walks it,
  /// in font units; `None` if the glyph is not an outline glyph (the
  /// caller then uses the metrics box).  TrueType contours run
  /// clockwise, PostScript ones counterclockwise: see
  /// [`is_truetype`](Self::is_truetype).
  pub fn glyph_outline(&self, glyph: usize) -> Option<Vec<OutlineSegment>> {
    let offset = |p: Point| Offset::new(p.0 as f64, p.1 as f64);
    let mut segments = Vec::new();
    let (mut start, mut cur) = ((0, 0), (0, 0));
    for &step in self.outline_steps(glyph)?.iter() {
      match step {
        Step::MoveTo(to) => {
          start = to;
          cur = to;
        }
        // Upstream has no code for second order Béziers and
        // substitutes a line segment.
        Step::LineTo(to) | Step::ConicTo(_, to) => {
          segments.push(OutlineSegment::Line(offset(cur), offset(to)));
          cur = to;
        }
        Step::CubicTo(control1, control2, to) => {
          segments.push(OutlineSegment::Cubic([
            offset(cur),
            offset(control1),
            offset(control2),
            offset(to),
          ]));
          cur = to;
        }
        // FreeType closes a contour with a line unless it
        // already ends at its start.
        Step::Close => {
          if cur != start {
            segments.push(OutlineSegment::Line(offset(cur), offset(start)));
            cur = start;
          }
        }
      }
    }
    Some(segments)
  }

  /// The outline of a glyph as the path data of an SVG `<path>`, in
  /// units of a thousandth of an em with the y axis pointing up, as in
  /// LilyPond's SVG fonts; `None` for a glyph without outline or with
  /// an empty one.
  pub fn glyph_svg_path(&self, glyph: usize) -> Option<String> {
    use std::fmt::Write;
    let steps = self.outline_steps(glyph)?;
    if steps.is_empty() {
      return None;
    }
    let scale = 1000.0 / self.units_per_em();
    let mut d = String::new();
    for &step in steps.iter() {
      let (command, points): (char, &[Point]) = match &step {
        Step::MoveTo(to) => ('M', std::slice::from_ref(to)),
        Step::LineTo(to) => ('L', std::slice::from_ref(to)),
        Step::ConicTo(control, to) => ('Q', &[*control, *to]),
        Step::CubicTo(control1, control2, to) => {
          ('C', &[*control1, *control2, *to])
        }
        Step::Close => ('Z', &[]),
      };
      d.push(command);
      for (i, &(x, y)) in points.iter().enumerate() {
        let sep = if i == 0 { "" } else { " " };
        let (x, y) = (svg_number(x, scale), svg_number(y, scale));
        let _ = write!(d, "{sep}{x} {y}");
      }
    }
    Some(d)
  }

  /// Whether outlines follow the TrueType orientation convention.
  pub fn is_truetype(&self) -> bool {
    self.font_format() == "TrueType"
  }

  /// `ly_FT_get_glyph_outline_bbox`: the exact bounding box of the
  /// outline in font units; empty if the glyph is not an outline.
  pub fn glyph_outline_bbox(&self, glyph: usize) -> Box {
    let Some(steps) = self.outline_steps(glyph) else {
      return Box::new(Interval::EMPTY, Interval::EMPTY);
    };
    if steps.is_empty() {
      return Box::new(Interval::new(0.0, 0.0), Interval::new(0.0, 0.0));
    }
    outline_bbox(&steps).to_box()
  }

  /// Glyph extents in font units the way HarfBuzz's own font functions
  /// compute them (which is what Pango uses): `(x_bearing, y_bearing,
  /// width, height)` with `height` negative, or `None` for a glyph
  /// without extents.
  pub fn hb_glyph_extents(&self, glyph: u32) -> Option<GlyphExtents> {
    if let Some(&extents) = self.extents.borrow().get(&glyph) {
      return extents;
    }
    let extents = self.uncached_hb_glyph_extents(glyph);
    self.extents.borrow_mut().insert(glyph, extents);
    extents
  }

  fn uncached_hb_glyph_extents(&self, glyph: u32) -> Option<GlyphExtents> {
    let id = GlyphId(u16::try_from(glyph).ok()?);
    let face = self.face();
    if let Some(glyf) = face.tables().glyf {
      let bbox = glyf.bbox(id)?;
      let (x_min, x_max) = (i32::from(bbox.x_min), i32::from(bbox.x_max));
      let (y_min, y_max) = (i32::from(bbox.y_min), i32::from(bbox.y_max));
      // The rasterizer shifts the glyph so that xMin equals the
      // left side bearing.
      let lsb = face
        .glyph_hor_side_bearing(id)
        .map_or(x_min.min(x_max), i32::from);
      return Some((
        lsb,
        y_min.max(y_max),
        x_max.max(x_min) - x_max.min(x_min),
        y_min.min(y_max) - y_min.max(y_max),
      ));
    }
    let mut drawn = DrawnBounds::default();
    face.outline_glyph(id, &mut drawn)?;
    let (x0, y0, x1, y1) = drawn.bounds.b.unwrap_or((0.0, 0.0, 0.0, 0.0));
    let (x_bearing, width) = if x0 >= x1 {
      (0, 0)
    } else {
      (x0.round() as i32, x1.round() as i32 - x0.round() as i32)
    };
    let (y_bearing, height) = if y0 >= y1 {
      (0, 0)
    } else {
      (y1.round() as i32, y0.round() as i32 - y1.round() as i32)
    };
    Some((x_bearing, y_bearing, width, height))
  }

  /// Glyph extents of a font with synthetic slant, scaled by `mult`:
  /// HarfBuzz measures such glyphs by drawing them, which gives the
  /// rounded extent of all points of the scaled and sheared outline.
  /// The result is as for [`hb_glyph_extents`](Self::hb_glyph_extents),
  /// but in scaled units.
  pub fn hb_slanted_glyph_extents(
    &self,
    glyph: u32,
    mult: f32,
    slant: f32,
  ) -> Option<(i32, i32, i32, i32)> {
    if !self.has_outlines() || glyph >= self.num_glyphs() {
      return None;
    }
    let id = GlyphId(glyph as u16);
    let face = self.face();
    let metrics_id = self.truetype_metrics_glyph(id);
    let x_shift =
      match face.tables().glyf.and_then(|glyf| glyf.bbox(metrics_id)) {
        Some(bbox) => face
          .glyph_hor_side_bearing(metrics_id)
          .map_or(0.0, |lsb| f32::from(lsb) - f32::from(bbox.x_min)),
        None => 0.0,
      };
    // Quirk: nothing is drawn for an empty glyph, and the extents
    // HarfBuzz starts from, (0, 0) to (-1, -1), come out as they are.
    let mut bounds = SlantedBounds {
      mult,
      slant,
      x_shift,
      extents: (0.0, 0.0, -1.0, -1.0),
    };
    let _ = face.outline_glyph(id, &mut bounds);
    let (xmin, ymin, xmax, ymax) = bounds.extents;
    let round = |v: f32| f64::from(v).round() as i32;
    Some((
      round(xmin),
      round(ymax),
      round(xmax) - round(xmin),
      round(ymin) - round(ymax),
    ))
  }

  /// The unscaled horizontal advance from 'hmtx'.
  pub fn glyph_advance(&self, glyph: u32) -> i32 {
    u16::try_from(glyph)
      .ok()
      .and_then(|g| self.face().glyph_hor_advance(GlyphId(g)))
      .map_or(0, i32::from)
  }

  pub fn glyph_for_char(&self, c: char) -> Option<u32> {
    self.face().glyph_index(c).map(|g| u32::from(g.0))
  }

  /// Whether GSUB has the feature for the default script and language.
  pub fn has_gsub_feature(&self, feature: &[u8; 4]) -> bool {
    let Some(gsub) = self.face().tables().gsub else {
      return false;
    };
    let tag = Tag::from_bytes(feature);
    gsub.features.into_iter().any(|f| f.tag == tag)
  }

  /// Whether HarfBuzz positions with the legacy 'kern' table: the
  /// font has one, no 'kerx', and no GPOS with a 'kern' feature
  /// (`hb_ot_shape_planner_t::compile`).  The GPOS feature is looked
  /// for in the whole feature list rather than for the chosen script.
  pub fn uses_legacy_kerning(&self) -> bool {
    let tables = self.face().tables();
    if tables.kern.is_none() || tables.kerx.is_some() {
      return false;
    }
    let tag = Tag::from_bytes(b"kern");
    !tables
      .gpos
      .is_some_and(|gpos| gpos.features.into_iter().any(|f| f.tag == tag))
  }

  /// The kerning of a glyph pair in a simple horizontal subtable of
  /// the legacy 'kern' table, one value per subtable that applies, as
  /// `hb_ot_layout_kern` adds them up.  `None` if a subtable is of a
  /// kind that is not just a pair lookup.
  pub fn legacy_pair_kernings(
    &self,
    left: u32,
    right: u32,
  ) -> Option<Vec<i32>> {
    let kern = self.face().tables().kern?;
    let (Ok(left), Ok(right)) = (u16::try_from(left), u16::try_from(right))
    else {
      return Some(Vec::new());
    };
    let mut values = Vec::new();
    for subtable in kern.subtables {
      if subtable.variable || !subtable.horizontal {
        continue;
      }
      if subtable.has_state_machine || subtable.has_cross_stream {
        return None;
      }
      values.push(
        subtable
          .glyphs_kerning(GlyphId(left), GlyphId(right))
          .map_or(0, i32::from),
      );
    }
    Some(values)
  }

  /// Whether the glyph is a mark for the purpose of lookups that
  /// ignore marks: its GDEF class, or, in a font without glyph
  /// classes, `None` (the class then comes from the character).
  pub fn gdef_is_mark(&self, glyph: u32) -> Option<bool> {
    let gdef = self
      .face()
      .tables()
      .gdef
      .filter(|gdef| gdef.has_glyph_classes())?;
    let glyph = u16::try_from(glyph).ok()?;
    Some(
      gdef.glyph_class(GlyphId(glyph))
        == Some(ttf_parser::gdef::GlyphClass::Mark),
    )
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn bundled(name: &str) -> &'static FontFace {
    let file = format!("{}/data/fonts/otf/{name}", env!("CARGO_MANIFEST_DIR"));
    try_open_face(&file, 0).expect("bundled font")
  }

  /// An SFNT header and table directory with the given (tag, length)
  /// records, all pointing at offset 0, padded so that they lie in it.
  fn directory(records: &[(&[u8; 4], u32)]) -> Vec<u8> {
    let mut data = vec![0, 1, 0, 0];
    data.extend((records.len() as u16).to_be_bytes());
    data.extend([0; 6]);
    for (tag, length) in records {
      data.extend(*tag);
      data.extend([0; 8]);
      data.extend(length.to_be_bytes());
    }
    let longest = records.iter().map(|r| r.1 as usize).max().unwrap_or(0);
    data.resize(data.len().max(longest), 0);
    data
  }

  #[test]
  fn blocklisted_gdef_is_hidden_from_the_shaper() {
    // The lengths of macOS's Times New Roman Italic.
    let data: &'static [u8] = Vec::leak(directory(&[
      (b"GDEF", 490),
      (b"GPOS", 41638),
      (b"GSUB", 3046),
    ]));
    let tables = table_directory(data, 0).expect("directory");
    let patched = shaping_data(data, 0, &tables);
    assert_ne!(patched.as_ptr(), data.as_ptr());
    let lengths: Vec<_> = table_directory(patched, 0)
      .expect("directory")
      .iter()
      .map(|r| (r.tag, r.length))
      .collect();
    assert_eq!(
      lengths,
      [(*b"GDEF", 0), (*b"GPOS", 41638), (*b"GSUB", 3046)]
    );

    let data: &'static [u8] = Vec::leak(directory(&[
      (b"GDEF", 491),
      (b"GPOS", 41638),
      (b"GSUB", 3046),
    ]));
    let tables = table_directory(data, 0).expect("directory");
    assert_eq!(shaping_data(data, 0, &tables).as_ptr(), data.as_ptr());
  }

  fn sides(b: Box) -> [f64; 4] {
    [b.x.left, b.x.right, b.y.left, b.y.right]
  }

  /// Values from FreeType (`FT_Load_Glyph` with `FT_LOAD_NO_SCALE`,
  /// `FT_Outline_Get_BBox`, `FT_Outline_Decompose`).
  #[test]
  fn boxes_and_outlines_as_freetype() {
    let emmentaler = bundled("emmentaler-20.otf");
    // noteheads.s2
    assert_eq!(
      sides(emmentaler.unscaled_indexed_char_dimensions(286)),
      [0.0, 326.0, -136.0, 136.0]
    );
    assert_eq!(
      sides(emmentaler.glyph_outline_bbox(286)),
      [0.0, 326.0, -136.0, 136.0]
    );
    let o = Offset::new;
    assert_eq!(
      emmentaler.glyph_outline(286).expect("outline"),
      [
        OutlineSegment::Cubic([
          o(0.0, -46.0),
          o(0.0, -97.0),
          o(39.0, -136.0),
          o(106.0, -136.0)
        ]),
        OutlineSegment::Cubic([
          o(106.0, -136.0),
          o(216.0, -136.0),
          o(326.0, -41.0),
          o(326.0, 46.0)
        ]),
        OutlineSegment::Cubic([
          o(326.0, 46.0),
          o(326.0, 101.0),
          o(280.0, 136.0),
          o(217.0, 136.0)
        ]),
        OutlineSegment::Cubic([
          o(217.0, 136.0),
          o(116.0, 136.0),
          o(0.0, 45.0),
          o(0.0, -46.0)
        ]),
      ]
    );
    // The space has an empty outline.
    assert_eq!(
      sides(emmentaler.unscaled_indexed_char_dimensions(1)),
      [0.0; 4]
    );
    assert_eq!(sides(emmentaler.glyph_outline_bbox(1)), [0.0; 4]);
    assert_eq!(emmentaler.glyph_outline(1), Some(Vec::new()));
    assert!(!emmentaler.is_truetype());

    // Glyphs whose curves do not reach their control points: the
    // exact box is smaller than the metrics box.
    let mono = bundled("NimbusMonoPS-Italic.otf");
    assert_eq!(
      sides(mono.unscaled_indexed_char_dimensions(72)),
      [100.0, 653.0, -187.0, 433.0]
    );
    assert_eq!(
      sides(mono.glyph_outline_bbox(72)),
      [100.0, 653.0, -182.0, 433.0]
    );
    assert_eq!(
      sides(mono.unscaled_indexed_char_dimensions(97)),
      [170.0, 570.0, -13.0, 628.0]
    );
    assert_eq!(
      sides(mono.glyph_outline_bbox(97)),
      [170.0, 569.0, -13.0, 628.0]
    );

    let c059 = bundled("C059-Roman.otf");
    assert_eq!(
      sides(c059.unscaled_indexed_char_dimensions(34)),
      [-8.0, 731.0, 0.0, 736.0]
    );
    let outline = c059.glyph_outline(34).expect("outline");
    assert_eq!(
      outline[0],
      OutlineSegment::Line(o(378.0, 736.0), o(336.0, 736.0))
    );
    assert_eq!(
      outline[2],
      OutlineSegment::Cubic([
        o(106.0, 153.0),
        o(79.0, 75.0),
        o(53.0, 51.0),
        o(-4.0, 47.0)
      ])
    );
  }

  #[test]
  fn names_and_formats() {
    let c059 = bundled("C059-Roman.otf");
    assert_eq!(c059.font_format(), "CFF");
    assert!(c059.has_glyph_names() && !c059.is_cid_keyed());
    assert_eq!(c059.postscript_name(), "C059-Roman");
    assert_eq!(c059.family_name(), "C059");
    assert_eq!(c059.glyph_name(34).as_deref(), Some("A"));
    assert_eq!(c059.name_index("A"), 34);
    assert_eq!(c059.name_index("no such glyph"), 0);
    assert_eq!(c059.glyph_for_char('A'), Some(34));
    assert_eq!(c059.index_to_charcode_map().get(&34), Some(&0x41));
  }

  /// Prints what the FreeType replacements compute for every glyph of
  /// the font named by `LILYTUB_DUMP_FONT`, one line per glyph, for
  /// comparison with a dump made with FreeType.
  #[test]
  #[ignore = "a comparison aid, not a test"]
  fn dump_outlines() {
    let Ok(file) = std::env::var("LILYTUB_DUMP_FONT") else {
      return;
    };
    let face = try_open_face(&file, 0).expect("font");
    for glyph in 0..face.num_glyphs() as usize {
      let d = sides(face.unscaled_indexed_char_dimensions(glyph));
      let b = sides(face.glyph_outline_bbox(glyph));
      let mut out = format!(
        "{glyph} dims {} {} {} {} bbox {} {} {} {} segs",
        d[0], d[1], d[2], d[3], b[0], b[1], b[2], b[3]
      );
      for segment in face.glyph_outline(glyph).unwrap_or_default() {
        match segment {
          OutlineSegment::Line(a, b) => {
            out.push_str(&format!(" L {} {} {} {}", a.x, a.y, b.x, b.y))
          }
          OutlineSegment::Cubic(p) => out.push_str(&format!(
            " C {} {} {} {} {} {} {} {}",
            p[0].x, p[0].y, p[1].x, p[1].y, p[2].x, p[2].y, p[3].x, p[3].y
          )),
        }
      }
      println!("{out}");
    }
  }
}
