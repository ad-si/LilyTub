//! Fonts: metrics of the music fonts, text shaping, and font selection
//! (lily/font-metric.cc, lily/font-metric-scheme.cc and the files the
//! submodules name).
//!
//! Upstream builds on FreeType, Pango, HarfBuzz and Fontconfig.  Here
//! `ttf-parser` reads the font files ([`face`]), `rustybuzz` shapes text
//! ([`pango_font`]) and `fontdb` finds fonts ([`font_config`]).

use std::cell::Cell;

use lilytub_scheme::{Object, R, Value, number, prim, sym, write_string};

use crate::geometry::{Box, Direction, Interval, Offset};
use crate::output_def::OutputDef;
use crate::scm::{assert_smob, assert_type, is_integer, to_i64, to_real};
use crate::stencil::Stencil;
use crate::{dimensions, smob_predicate, warn};

pub mod all_font_metrics;
pub mod face;
pub mod fc_aliases;
pub mod fc_generic_data;
pub mod fc_lang_data;
pub mod font_cache;
pub mod font_config;
pub mod font_select;
pub mod modified_font_metric;
pub mod open_type_font;
pub mod otf_scheme;
pub mod pango_description;
pub mod pango_font;
pub mod pango_itemize;
pub mod paper_def;
pub mod text_interface;
pub mod ttf;

use modified_font_metric::ModifiedFontMetric;
use open_type_font::OpenTypeFont;
use pango_font::PangoFont;

pub const GLYPH_INDEX_INVALID: usize = usize::MAX;

/// The classes derived from upstream's `Font_metric`.
pub enum Kind {
  OpenType(OpenTypeFont),
  Modified(ModifiedFontMetric),
  Pango(PangoFont),
}

/// `Font_metric`: one smob type for all fonts.  The virtual member
/// functions of upstream are methods that dispatch on [`Kind`]; where a
/// class does not override one, the base class behaviour is used.
pub struct FontMetric {
  description: Cell<Value>,
  this: Cell<Value>,
  kind: Kind,
}

impl FontMetric {
  pub(crate) fn new(kind: Kind) -> &'static FontMetric {
    let value = Value::foreign(FontMetric {
      description: Cell::new(Value::NIL),
      this: Cell::new(Value::FALSE),
      kind,
    });
    let fm = value.downcast::<FontMetric>().expect("font metric");
    fm.this.set(value);
    fm
  }

  /// `self_scm ()`.
  pub fn value(&self) -> Value {
    self.this.get()
  }

  /// `description_`: a pair of the font name (or `#f`) and the total
  /// magnification.
  pub fn description(&self) -> Value {
    self.description.get()
  }

  pub fn set_description(&self, description: Value) {
    self.description.set(description);
  }

  pub fn kind(&self) -> &Kind {
    &self.kind
  }

  pub fn class_name(&self) -> &'static str {
    match self.kind {
      Kind::OpenType(_) => "Open_type_font",
      Kind::Modified(_) => "Modified_font_metric",
      Kind::Pango(_) => "Pango_font",
    }
  }

  pub fn as_open_type(&self) -> Option<&OpenTypeFont> {
    match &self.kind {
      Kind::OpenType(otf) => Some(otf),
      _ => None,
    }
  }

  pub fn as_modified(&self) -> Option<&ModifiedFontMetric> {
    match &self.kind {
      Kind::Modified(m) => Some(m),
      _ => None,
    }
  }

  pub fn as_pango(&self) -> Option<&PangoFont> {
    match &self.kind {
      Kind::Pango(p) => Some(p),
      _ => None,
    }
  }

  /// The stencil for a string.  `music` tells that the string is set
  /// in a music font.
  pub fn text_stencil(
    &self,
    output_state: &OutputDef,
    text: &str,
    music: bool,
    features_str: &str,
  ) -> R<Stencil> {
    match &self.kind {
      Kind::Pango(p) => p.text_stencil(self, text, music, features_str),
      Kind::Modified(m) => {
        m.text_stencil(output_state, text, music, features_str)
      }
      Kind::OpenType(_) => Ok(base_text_stencil()),
    }
  }

  pub fn font_name(&self) -> String {
    match &self.kind {
      Kind::OpenType(otf) => otf.font_name(),
      Kind::Modified(m) => m.original_font().font_name(),
      Kind::Pango(_) => "unknown".to_owned(),
    }
  }

  pub fn count(&self) -> usize {
    match &self.kind {
      Kind::OpenType(otf) => otf.count(),
      Kind::Modified(m) => m.original_font().count(),
      Kind::Pango(_) => 0,
    }
  }

  pub fn ledger_shortening_range(&self, glyph_name: &str) -> Interval {
    match &self.kind {
      Kind::OpenType(otf) => otf.ledger_shortening_range(glyph_name),
      Kind::Modified(m) => {
        m.original_font().ledger_shortening_range(glyph_name)
          * m.get_magnification()
      }
      Kind::Pango(_) => Interval::new(0.0, 0.0),
    }
  }

  /// The stem attachment point of a note head glyph, and whether the
  /// caller has to rotate it around the centre of the head.
  pub fn attachment_point(
    &self,
    glyph_name: &str,
    d: Direction,
  ) -> (Offset, bool) {
    match &self.kind {
      Kind::OpenType(otf) => otf.attachment_point(glyph_name, d),
      Kind::Modified(m) => {
        let (point, rotate) = m.original_font().attachment_point(glyph_name, d);
        (point * m.get_magnification(), rotate)
      }
      Kind::Pango(_) => (Offset::new(0.0, 0.0), false),
    }
  }

  // Only scaled fonts pass the index on; no font upstream has widths
  // of its own any more.
  #[allow(clippy::only_used_in_recursion)]
  pub fn get_indexed_wxwy(&self, index: usize) -> Offset {
    match &self.kind {
      Kind::Modified(m) => {
        m.original_font().get_indexed_wxwy(index) * m.get_magnification()
      }
      _ => Offset::new(0.0, 0.0),
    }
  }

  pub fn get_indexed_char_dimensions(&self, index: usize) -> Box {
    match &self.kind {
      Kind::OpenType(otf) => otf.get_indexed_char_dimensions(index),
      Kind::Modified(m) => {
        let mut b = m.original_font().get_indexed_char_dimensions(index);
        b.scale(m.get_magnification());
        b
      }
      Kind::Pango(_) => {
        Box::new(Interval::new(0.0, 0.0), Interval::new(0.0, 0.0))
      }
    }
  }

  /// The index of the glyph with this name, or [`GLYPH_INDEX_INVALID`].
  pub fn name_to_index(&self, name: &str) -> usize {
    match &self.kind {
      Kind::OpenType(otf) => otf.name_to_index(name),
      Kind::Modified(m) => m.original_font().name_to_index(name),
      Kind::Pango(p) => p.name_to_index(name),
    }
  }

  pub fn index_to_charcode(&self, index: usize) -> usize {
    match &self.kind {
      Kind::OpenType(otf) => otf.index_to_charcode(index),
      Kind::Modified(m) => m.original_font().index_to_charcode(index),
      Kind::Pango(_) => index,
    }
  }

  pub fn design_size(&self) -> f64 {
    match &self.kind {
      Kind::OpenType(otf) => otf.design_size(),
      Kind::Modified(m) => m.original_font().design_size(),
      Kind::Pango(_) => 1.0 * dimensions::POINT_CONSTANT,
    }
  }

  /// The stencil of a named glyph; empty if the font does not have it.
  pub fn find_by_name(&self, name: &str) -> Stencil {
    let s = name.replace('-', "M");
    let idx = self.name_to_index(&s);
    let mut b = Box::default();
    let mut expr = Value::NIL;
    if idx != GLYPH_INDEX_INVALID {
      expr = Value::list(&[sym!("named-glyph"), self.value(), Value::str(&s)]);
      b = self.get_indexed_char_dimensions(idx);
    }
    Stencil::new(b, expr)
  }

  pub fn font_file_name(&self) -> Value {
    match &self.kind {
      Kind::Pango(_) => Value::FALSE,
      _ => self
        .description()
        .as_pair()
        .map_or(Value::FALSE, |p| p.car()),
    }
  }

  pub fn magnification(&self) -> f64 {
    to_real(
      self
        .description()
        .as_pair()
        .map_or(Value::FALSE, |p| p.cdr()),
      0.0,
    )
  }
}

/// `Font_metric::text_stencil` of the base class.
pub(crate) fn base_text_stencil() -> Stencil {
  warn::programming_error("Cannot get a text stencil from this font", "");
  Stencil::new(Box::default(), Value::NIL)
}

impl Object for FontMetric {
  fn type_name(&self) -> &'static str {
    "Font_metric"
  }
  fn print(&self, out: &mut String, _write: bool) {
    out.push_str("#<");
    out.push_str(self.class_name());
    out.push(' ');
    out.push_str(&write_string(self.description()));
    out.push('>');
  }
}

pub fn as_font_metric(v: Value) -> Option<&'static FontMetric> {
  v.downcast::<FontMetric>()
}

fn font_arg(subr: &str, v: Value) -> R<&'static FontMetric> {
  assert_smob::<FontMetric>(subr, 1, v, "Font_metric")
}

/// An unsigned number that may not fit a fixnum.
pub(crate) fn unsigned_value(n: u64) -> Value {
  match i64::try_from(n) {
    Ok(i) => Value::int(i),
    Err(_) => number::parse(&n.to_string(), 10).unwrap_or(Value::FALSE),
  }
}

pub(crate) fn init() {
  smob_predicate!("ly:font-metric?", FontMetric);
  prim!("ly:font-get-glyph", 2, 0, false, |a| {
    let fm = font_arg("ly_font_get_glyph", a[0])?;
    assert_type(a[1].is_string(), "ly_font_get_glyph", 2, a[1], "string")?;
    Ok(
      fm.find_by_name(&a[1].as_string().unwrap_or_default())
        .to_value(),
    )
  });
  prim!("ly:font-glyph-name-to-index", 2, 0, false, |a| {
    let fm = font_arg("ly_font_glyph_name_to_index", a[0])?;
    assert_type(
      a[1].is_string(),
      "ly_font_glyph_name_to_index",
      2,
      a[1],
      "string",
    )?;
    let glyph_index = fm.name_to_index(&a[1].as_string().unwrap_or_default());
    Ok(if glyph_index != GLYPH_INDEX_INVALID {
      Value::int(glyph_index as i64)
    } else {
      Value::int(-1)
    })
  });
  prim!("ly:font-index-to-charcode", 2, 0, false, |a| {
    let fm = font_arg("ly_font_index_to_charcode", a[0])?;
    assert_type(
      is_integer(a[1]),
      "ly_font_index_to_charcode",
      2,
      a[1],
      "integer",
    )?;
    let i = to_i64(a[1]) as i32;
    let glyph_index = if i >= 0 {
      i as usize
    } else {
      GLYPH_INDEX_INVALID
    };
    Ok(unsigned_value(fm.index_to_charcode(glyph_index) as u64))
  });
  prim!("ly:font-file-name", 1, 0, false, |a| Ok(
    font_arg("ly_font_file_name", a[0])?.font_file_name()
  ));
  prim!("ly:font-name", 1, 0, false, |a| Ok(Value::str(
    &font_arg("ly_font_name", a[0])?.font_name()
  )));
  prim!("ly:font-magnification", 1, 0, false, |a| Ok(Value::real(
    font_arg("ly_font_magnification", a[0])?.magnification()
  )));
  prim!("ly:font-design-size", 1, 0, false, |a| Ok(Value::real(
    font_arg("ly_font_design_size", a[0])?.design_size()
  )));
  // For the SVG backend, which draws a glyph from the font file itself
  // when there is no SVG font: the glyph with index or name GLYPH of
  // face FACE-INDEX of FILE as path data (see `glyph_svg_path`), or #f.
  prim!("lilytub:glyph-svg-path", 3, 0, false, |a| {
    let subr = "lilytub:glyph-svg-path";
    assert_type(a[0].is_string(), subr, 1, a[0], "string")?;
    assert_type(is_integer(a[1]), subr, 2, a[1], "integer")?;
    assert_type(
      a[2].is_string() || is_integer(a[2]),
      subr,
      3,
      a[2],
      "string or integer",
    )?;
    let file_name = a[0].as_string().unwrap_or_default();
    // Fontconfig puts the named instance into the upper bits.
    let index = (to_i64(a[1]) & 0xffff) as u32;
    let Ok(face) = face::try_open_face(&file_name, index) else {
      return Ok(Value::FALSE);
    };
    let glyph = match a[2].as_string() {
      Some(name) => match face.name_index(&name) {
        0 => return Ok(Value::FALSE),
        idx => idx as usize,
      },
      None => to_i64(a[2]) as usize,
    };
    Ok(
      face
        .glyph_svg_path(glyph)
        .map_or(Value::FALSE, |d| Value::str(&d)),
    )
  });
  open_type_font::init();
  otf_scheme::init();
  all_font_metrics::init();
  pango_font::init();
  paper_def::init();
  text_interface::init();
  ttf::init();
}
