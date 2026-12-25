//! A PDF backend built on [krilla](https://github.com/LaurenzV/krilla),
//! selected with `-dbackend=krilla`.  This is a LilyTub extension, not
//! part of LilyPond.
//!
//! The PS backend writes PostScript and has Ghostscript convert it to
//! PDF.  This backend writes the PDF directly.  It ports the
//! `Cairo_outputter` of lily/cairo.cc: the same drawing primitives, page
//! size, links, metadata and outline, with krilla in place of Cairo, and
//! only for PDF.  `scm/lily/framework-krilla.scm` connects it to the
//! output framework.  The output looks the same as the other backends'
//! output, but it is not byte-identical to any of them.

use std::cell::Cell;
use std::collections::HashMap;
use std::f64::consts::PI;

use krilla::annotation::{Annotation, LinkAnnotation, Target};
use krilla::color::rgb;
use krilla::destination::{Destination, XyzDestination};
use krilla::geom::{Path, PathBuilder, Point, Rect, Size, Transform};
use krilla::metadata::{DateTime, Metadata};
use krilla::num::NormalizedF32;
use krilla::outline::{Outline, OutlineNode};
use krilla::page::PageSettings;
use krilla::paint::{Fill, FillRule, LineCap, LineJoin, Stroke, StrokeDash};
use krilla::surface::Surface;
use krilla::text::{Font, GlyphId, KrillaGlyph};
use krilla::{Data, Document, SerializeSettings};
use lilytub_scheme::hashtable::{self, Mode};
use lilytub_scheme::value::Variable;
use lilytub_scheme::{
  R, Value, apply, keyword_str, module, prim, sym, write_string,
};

use crate::dimensions::BIGPOINT_CONSTANT;
use crate::file_name::{FileName, get_working_directory};
use crate::font::FontMetric;
use crate::font::face::open_face;
use crate::geometry::{Axis, Box as BBox, Interval, Offset};
use crate::grob::Grob;
use crate::input::Input;
use crate::ly_module::is_module;
use crate::output_def::OutputDef;
use crate::paper_outputter::interpret_stencil_expression;
use crate::prob::as_stream_event;
use crate::scm::{assert_smob, to_bool, to_i64, to_real};
use crate::stencil::as_stencil;
use crate::{lily, program_option, warn};

/// Warns once per run.
fn warn_once(flag: &'static std::thread::LocalKey<Cell<bool>>, message: &str) {
  if !flag.with(|f| f.replace(true)) {
    warn::warning(message, "");
  }
}

thread_local! {
  static WARNED_FORMAT: Cell<bool> = const { Cell::new(false) };
}

#[cfg(not(target_family = "wasm"))]
mod postscript;

/// WebAssembly cannot run Ghostscript, which converts EPS images and
/// embedded PostScript to PDF.
#[cfg(target_family = "wasm")]
mod postscript {
  use lilytub_scheme::{R, Value};

  use super::PageOutputter;
  use crate::warn;

  #[derive(Default)]
  pub(super) struct PsCache {
    warned: bool,
  }

  impl PageOutputter<'_, '_> {
    pub(super) fn eps_file(
      &mut self,
      _file_name: Value,
      _contents: Value,
      _bbox: Value,
      _factor: Value,
    ) -> R<()> {
      self.warn_no_ghostscript();
      Ok(())
    }

    pub(super) fn embedded_ps(&mut self, _code: Value) -> R<()> {
      self.warn_no_ghostscript();
      Ok(())
    }

    fn warn_no_ghostscript(&mut self) {
      if !std::mem::replace(&mut self.ps.warned, true) {
        warn::warning(
          "EPS images and embedded PostScript are left out: the WebAssembly build cannot run Ghostscript",
          "",
        );
      }
    }
  }
}
use postscript::PsCache;

/// An affine transform `[xx yx xy yy x0 y0]`, as in Cairo:
/// `x' = xx x + xy y + x0`, `y' = yx x + yy y + y0`.
#[derive(Clone, Copy)]
struct Matrix([f64; 6]);

impl Matrix {
  fn new(xx: f64, yx: f64, xy: f64, yy: f64, x0: f64, y0: f64) -> Matrix {
    Matrix([xx, yx, xy, yy, x0, y0])
  }

  fn translate(x: f64, y: f64) -> Matrix {
    Matrix::new(1.0, 0.0, 0.0, 1.0, x, y)
  }

  fn scale(x: f64, y: f64) -> Matrix {
    Matrix::new(x, 0.0, 0.0, y, 0.0, 0.0)
  }

  /// `self` applied after `inner`: the matrix of `cairo_transform (inner)`
  /// on a context whose matrix is `self`.
  fn then(&self, inner: &Matrix) -> Matrix {
    let [a, b, c, d, e, f] = self.0;
    let [p, q, r, s, t, u] = inner.0;
    Matrix([
      a * p + c * q,
      b * p + d * q,
      a * r + c * s,
      b * r + d * s,
      a * t + c * u + e,
      b * t + d * u + f,
    ])
  }

  fn apply(&self, x: f64, y: f64) -> (f64, f64) {
    let [a, b, c, d, e, f] = self.0;
    (a * x + c * y + e, b * x + d * y + f)
  }

  /// Coordinates in this user space are rounded to multiples of
  /// `1 / steps`: as many decimals as keep them within 0.005 points on the
  /// page.  More digits are invisible, but don't compress and make the
  /// file larger.
  fn steps(&self) -> f64 {
    let [a, b, c, d, ..] = self.0;
    let scale = a.hypot(b).max(c.hypot(d));
    let decimals = (scale / 0.01).log10().ceil().clamp(0.0, 9.0);
    10f64.powf(decimals)
  }

  fn to_krilla(self) -> Transform {
    let [a, b, c, d, e, f] = self.0.map(|v| v as f32);
    Transform::from_row(a, b, c, d, e, f)
  }
}

fn round_to(v: f64, steps: f64) -> f32 {
  ((v * steps).round() / steps) as f32
}

/// The part of Cairo's graphics state that the drawing routines use;
/// `cairo_save` and `cairo_restore` save and restore it.
#[derive(Clone)]
struct GState {
  rgba: [f64; 4],
  line_width: f64,
  cap: LineCap,
  join: LineJoin,
  dash: Option<StrokeDash>,
  /// User space to krilla's page space (points, y down).
  ctm: Matrix,
}

/// A path under construction, with Cairo's notion of the current point.
struct PathAcc {
  builder: PathBuilder,
  current: Option<(f64, f64)>,
  subpath_start: (f64, f64),
  empty: bool,
  /// Coordinates are written as multiples of `1 / steps`.
  steps: f64,
}

impl PathAcc {
  /// A path in the user space of `ctm`, with rounded coordinates.
  fn new(ctm: &Matrix) -> PathAcc {
    PathAcc {
      builder: PathBuilder::new(),
      current: None,
      subpath_start: (0.0, 0.0),
      empty: true,
      steps: ctm.steps(),
    }
  }

  fn round(&self, v: f64) -> f32 {
    round_to(v, self.steps)
  }

  fn move_to(&mut self, x: f64, y: f64) {
    self.builder.move_to(self.round(x), self.round(y));
    self.current = Some((x, y));
    self.subpath_start = (x, y);
  }

  fn line_to(&mut self, x: f64, y: f64) {
    if self.current.is_none() {
      self.move_to(x, y);
      return;
    }
    self.builder.line_to(self.round(x), self.round(y));
    self.current = Some((x, y));
    self.empty = false;
  }

  fn curve_to(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, x3: f64, y3: f64) {
    if self.current.is_none() {
      self.move_to(x1, y1);
    }
    self.builder.cubic_to(
      self.round(x1),
      self.round(y1),
      self.round(x2),
      self.round(y2),
      self.round(x3),
      self.round(y3),
    );
    self.current = Some((x3, y3));
    self.empty = false;
  }

  fn rel(&self) -> (f64, f64) {
    self.current.unwrap_or((0.0, 0.0))
  }

  fn close(&mut self) {
    if self.current.is_some() {
      self.builder.close();
      self.current = Some(self.subpath_start);
    }
  }

  /// `cairo_arc` of an ellipse with radii `rx` and `ry` (Cairo draws it
  /// as a circle in a scaled user space): a line to the start of the arc
  /// if there is a current point, and the arc in the direction of
  /// increasing angles.
  fn ellipse_arc(
    &mut self,
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
    angle1: f64,
    mut angle2: f64,
  ) {
    while angle2 < angle1 {
      angle2 += 2.0 * PI;
    }
    let point = |a: f64| (cx + rx * a.cos(), cy + ry * a.sin());
    let (sx, sy) = point(angle1);
    self.line_to(sx, sy);
    let total = angle2 - angle1;
    if total <= 0.0 {
      return;
    }
    // Segments of at most a quarter circle approximate it well.
    let segments = (total / (PI / 2.0)).ceil().max(1.0) as usize;
    let step = total / segments as f64;
    let h = 4.0 / 3.0 * (step / 4.0).tan();
    let mut a = angle1;
    for _ in 0..segments {
      let b = a + step;
      let (cos_a, sin_a, cos_b, sin_b) = (a.cos(), a.sin(), b.cos(), b.sin());
      self.curve_to(
        cx + rx * (cos_a - h * sin_a),
        cy + ry * (sin_a + h * cos_a),
        cx + rx * (cos_b + h * sin_b),
        cy + ry * (sin_b - h * cos_b),
        cx + rx * cos_b,
        cy + ry * sin_b,
      );
      a = b;
    }
  }

  fn finish(self) -> Option<Path> {
    if self.empty {
      return None;
    }
    self.builder.finish()
  }
}

fn deg_to_rad(a: f64) -> f64 {
  a * PI / 180.0
}

fn color_paint(rgba: &[f64; 4]) -> (rgb::Color, NormalizedF32) {
  let c = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
  let opacity = NormalizedF32::new(rgba[3].clamp(0.0, 1.0) as f32)
    .unwrap_or(NormalizedF32::ONE);
  (rgb::Color::new(c(rgba[0]), c(rgba[1]), c(rgba[2])), opacity)
}

/// krilla fonts, one per font file and face index, for the whole document.
#[derive(Default)]
struct FontCache(HashMap<(String, u32), Option<Font>>);

impl FontCache {
  fn get(&mut self, file: &str, index: u32) -> Option<Font> {
    self
      .0
      .entry((file.to_owned(), index))
      .or_insert_with(|| {
        let data: &'static [u8] = open_face(file, index).data();
        let font = Font::new(Data::from(data), index);
        if font.is_none() {
          warn::warning(&format!("krilla cannot embed font `{file}'"), "");
        }
        font
      })
      .clone()
  }
}

/// The settings of an output file (`Cairo_outputter`'s members).
struct Settings {
  /// Staff spaces to bigpoints.
  scale_factor: f64,
  point_and_click: Value,
  use_page_links: bool,
  page_count: usize,
  /// The page size in points.
  page_size: (f64, f64),
}

/// Draws the stencils of one page onto a krilla surface.
struct PageOutputter<'s, 'a> {
  surface: &'s mut Surface<'a>,
  fonts: &'s mut FontCache,
  ps: &'s mut PsCache,
  settings: &'s Settings,
  gs: GState,
  /// Saved states, and how many krilla pushes were active when saving.
  saved: Vec<(GState, usize)>,
  pushes: usize,
  /// The current point in user space, set by `settranslation`.
  current: (f64, f64),
  /// Link annotations, added to the page when the drawing is done.
  links: Vec<Annotation>,
}

impl PageOutputter<'_, '_> {
  fn save(&mut self) {
    self.saved.push((self.gs.clone(), self.pushes));
  }

  fn restore(&mut self) {
    let Some((gs, pushes)) = self.saved.pop() else {
      return;
    };
    while self.pushes > pushes {
      self.surface.pop();
      self.pushes -= 1;
    }
    self.gs = gs;
  }

  fn transform(&mut self, m: Matrix) {
    self.gs.ctm = self.gs.ctm.then(&m);
    self.surface.push_transform(&m.to_krilla());
    self.pushes += 1;
  }

  fn pop_all(&mut self) {
    while self.pushes > 0 {
      self.surface.pop();
      self.pushes -= 1;
    }
    self.saved.clear();
  }

  fn fill(&self) -> Fill {
    let (color, opacity) = color_paint(&self.gs.rgba);
    Fill {
      paint: color.into(),
      opacity,
      rule: FillRule::NonZero,
    }
  }

  fn stroke(&self) -> Stroke {
    let (color, opacity) = color_paint(&self.gs.rgba);
    Stroke {
      paint: color.into(),
      width: self.gs.line_width as f32,
      miter_limit: 10.0,
      line_cap: self.gs.cap,
      line_join: self.gs.join,
      opacity,
      dash: self.gs.dash.clone(),
    }
  }

  fn paint(&mut self, path: PathAcc, fill: bool, stroke: bool) {
    // Cairo draws nothing for a stroke of width 0.
    let stroke = stroke && self.gs.line_width > 0.0;
    if !fill && !stroke {
      return;
    }
    let Some(path) = path.finish() else { return };
    let fill = fill.then(|| self.fill());
    let stroke = stroke.then(|| self.stroke());
    self.surface.set_fill(fill);
    self.surface.set_stroke(stroke);
    self.surface.draw_path(&path);
  }

  /// `draw_maybe_filled_path`.
  fn draw_maybe_filled_path(&mut self, path: PathAcc, filled: bool, blot: f64) {
    if blot != 0.0 {
      self.gs.line_width = blot;
    }
    if filled {
      self.paint(path, true, blot != 0.0);
    } else {
      self.paint(path, false, true);
    }
  }

  fn glyphs(
    &mut self,
    font: Font,
    size: f64,
    origin: (f64, f64),
    glyphs: &[KrillaGlyph],
    text: &str,
  ) {
    let fill = self.fill();
    self.surface.set_fill(Some(fill));
    self.surface.set_stroke(None);
    // User space is y-up; glyphs are drawn in a y-down space.  The origin
    // is not part of the transform, as krilla writes that out multiplied
    // with the page's, with many digits that differ for each glyph.
    let flip = Matrix::scale(1.0, -1.0);
    let steps = self.gs.ctm.steps();
    self.surface.push_transform(&flip.to_krilla());
    self.surface.draw_glyphs(
      Point::from_xy(round_to(origin.0, steps), round_to(-origin.1, steps)),
      glyphs,
      font,
      text,
      size as f32,
      false,
    );
    self.surface.pop();
  }

  fn show_named_glyph(
    &mut self,
    scaled_font: Value,
    glyph_name: Value,
  ) -> R<()> {
    let mfm = assert_smob::<FontMetric>(
      "ly:krilla-output-stencils",
      1,
      scaled_font,
      "Modified_font_metric",
    )?;
    let Some(otf) = mfm
      .as_modified()
      .and_then(|m| m.original_font().as_open_type())
    else {
      return Ok(());
    };
    let scale = mfm.magnification() * otf.design_size();
    let face = otf.face();
    let name = glyph_name.as_string().unwrap_or_default();
    let index = face.name_index(&name);
    let Some(font) = self.fonts.get(otf.filename(), 0) else {
      return Ok(());
    };
    let glyph =
      KrillaGlyph::new(GlyphId::new(index), 0.0, 0.0, 0.0, 0.0, 0..0, None);
    self.glyphs(font, scale, self.current, &[glyph], "");
    Ok(())
  }

  /// `print_glyphs`; see `glyph-string` in output-ps.scm for the
  /// arguments.
  fn print_glyphs(
    &mut self,
    size: Value,
    glyphs: Value,
    file_name: Value,
    face_index: Value,
    text: Value,
    clusters: Value,
  ) -> R<()> {
    let file = file_name.as_string().unwrap_or_default();
    let index = u32::try_from(to_i64(face_index)).unwrap_or(0);
    let Some(font) = self.fonts.get(&file, index) else {
      return Ok(());
    };
    let scale =
      to_real(size, 0.0) / (BIGPOINT_CONSTANT * self.settings.scale_factor);
    if scale == 0.0 {
      return Ok(());
    }
    let text = text.as_string().unwrap_or_default();

    let mut out = Vec::new();
    let mut sumw = 0.0;
    for g in glyphs.iter() {
      let Some(fields) = g.list_to_vec() else {
        continue;
      };
      if fields.len() < 5 || !lilytub_scheme::number::is_real(fields[0]) {
        continue;
      }
      let w = to_real(fields[0], 0.0);
      let x = to_real(fields[2], 0.0);
      let y = to_real(fields[3], 0.0);
      let glyph = u32::try_from(to_i64(fields[4])).unwrap_or(0);
      // Each glyph is placed at its own position (relative to the
      // start), as Cairo does: x + sum of the previous widths, and y
      // downwards.
      out.push(KrillaGlyph::new(
        GlyphId::new(glyph),
        0.0,
        ((x + sumw) / scale) as f32,
        (y / scale) as f32,
        0.0,
        0..0,
        None,
      ));
      sumw += w;
    }

    // Map the text to the glyphs with the clusters, so that the text
    // can be copied from the PDF.
    let mut text_used = "";
    if clusters.is_pair() {
      let mut byte = 0usize;
      let mut glyph = 0usize;
      let mut ok = true;
      for c in clusters.iter() {
        let (Some(nb), Some(ng)) =
          (c.car().ok().map(to_i64), c.cdr().ok().map(to_i64))
        else {
          ok = false;
          break;
        };
        let (nb, ng) = (nb.max(0) as usize, ng.max(0) as usize);
        let range = byte..byte + nb;
        if range.end > text.len()
          || !text.is_char_boundary(range.start)
          || !text.is_char_boundary(range.end)
        {
          ok = false;
          break;
        }
        for g in out.iter_mut().skip(glyph).take(ng) {
          g.text_range = range.clone();
        }
        byte += nb;
        glyph += ng;
      }
      if ok && glyph == out.len() {
        text_used = &text;
      } else {
        for g in &mut out {
          g.text_range = 0..0;
        }
      }
    }
    self.glyphs(font, scale, self.current, &out, text_used);
    Ok(())
  }

  fn path(
    &mut self,
    thickness: Value,
    exps: Value,
    cap: Value,
    join: Value,
    filled: Value,
  ) -> R<()> {
    let blot = to_real(thickness, 0.0);
    self.gs.line_width = blot;
    self.gs.cap = if cap == sym!("butt") {
      LineCap::Butt
    } else if cap == sym!("square") {
      LineCap::Square
    } else {
      if !cap.is_undefined() && cap != sym!("round") {
        warn::warning(
          &format!("unknown line-cap-style: {}", write_string(cap)),
          "",
        );
      }
      LineCap::Round
    };
    self.gs.join = if join == sym!("miter") {
      LineJoin::Miter
    } else if join == sym!("bevel") {
      LineJoin::Bevel
    } else {
      if !join.is_undefined() && join != sym!("round") {
        warn::warning(
          &format!("unknown line-cap-style: {}", write_string(cap)),
          "",
        );
      }
      LineJoin::Round
    };

    // The current point is the origin of the path's coordinates.
    let (ox, oy) = self.current;
    let mut p = PathAcc::new(&self.gs.ctm);
    p.move_to(ox, oy);
    let items = exps.list_to_vec().unwrap_or_default();
    let num = |i: usize| items.get(i).map_or(0.0, |v| to_real(*v, 0.0));
    let mut i = 0;
    while i < items.len() {
      let head = items[i];
      if head == sym!("moveto") {
        p.move_to(ox + num(i + 1), oy + num(i + 2));
        i += 3;
      } else if head == sym!("rmoveto") {
        let (cx, cy) = p.rel();
        p.move_to(cx + num(i + 1), cy + num(i + 2));
        i += 3;
      } else if head == sym!("lineto") {
        p.line_to(ox + num(i + 1), oy + num(i + 2));
        i += 3;
      } else if head == sym!("rlineto") {
        let (cx, cy) = p.rel();
        p.line_to(cx + num(i + 1), cy + num(i + 2));
        i += 3;
      } else if head == sym!("curveto") {
        p.curve_to(
          ox + num(i + 1),
          oy + num(i + 2),
          ox + num(i + 3),
          oy + num(i + 4),
          ox + num(i + 5),
          oy + num(i + 6),
        );
        i += 7;
      } else if head == sym!("rcurveto") {
        let (cx, cy) = p.rel();
        p.curve_to(
          cx + num(i + 1),
          cy + num(i + 2),
          cx + num(i + 3),
          cy + num(i + 4),
          cx + num(i + 5),
          cy + num(i + 6),
        );
        i += 7;
      } else if head == sym!("closepath") {
        p.close();
        i += 1;
      } else {
        warn::programming_error(
          &format!("unexpected path operator: {}", write_string(head)),
          "",
        );
        // Upstream loops forever here; skip the operator instead.
        i += 1;
      }
    }
    let fill = if filled.is_undefined() {
      false
    } else {
      to_bool(filled)
    };
    self.draw_maybe_filled_path(p, fill, blot);
    Ok(())
  }

  fn draw_line(
    &mut self,
    blot: Value,
    xa: Value,
    ya: Value,
    xb: Value,
    yb: Value,
  ) {
    let (x, y) = (to_real(xa, 0.0), to_real(ya, 0.0));
    let (dx, dy) = (to_real(xb, 0.0) - x, to_real(yb, 0.0) - y);
    self.gs.line_width = to_real(blot, 0.0);
    self.gs.cap = LineCap::Round;
    let (cx, cy) = self.current;
    let mut p = PathAcc::new(&self.gs.ctm);
    p.move_to(cx + x, cy + y);
    p.line_to(cx + x + dx, cy + y + dy);
    self.paint(p, false, true);
  }

  fn draw_dashed_line(
    &mut self,
    blot: Value,
    on: Value,
    off: Value,
    dx: Value,
    dy: Value,
    phase: Value,
  ) {
    self.save();
    let (on, off) = (to_real(on, 0.0) as f32, to_real(off, 0.0) as f32);
    // A dash pattern of zeros is an error in Cairo, which then draws nothing.
    self.gs.dash = (on > 0.0 || off > 0.0).then(|| StrokeDash {
      array: vec![on, off],
      offset: to_real(phase, 0.0) as f32,
    });
    self.gs.line_width = to_real(blot, 0.0);
    self.gs.cap = LineCap::Round;
    let (cx, cy) = self.current;
    let mut p = PathAcc::new(&self.gs.ctm);
    p.move_to(cx, cy);
    p.line_to(cx + to_real(dx, 0.0), cy + to_real(dy, 0.0));
    if self.gs.dash.is_some() {
      self.paint(p, false, true);
    }
    self.restore();
  }

  fn draw_round_box(
    &mut self,
    left: Value,
    right: Value,
    bottom: Value,
    top: Value,
    blot: Value,
  ) {
    let r = to_real(blot, 0.0) / 2.0;
    let x = r - to_real(left, 0.0);
    let y = r - to_real(bottom, 0.0);
    let w = to_real(right, 0.0) - r - x;
    let h = to_real(top, 0.0) - r - y;
    let (cx, cy) = (self.current.0 + x, self.current.1 + y);
    let mut p = PathAcc::new(&self.gs.ctm);
    if r == 0.0 {
      p.move_to(cx, cy);
      p.line_to(cx, cy + h);
      p.line_to(cx + w, cy + h);
      p.line_to(cx + w, cy);
      p.close();
    } else if r > 0.0
      && w >= 0.0
      && h >= 0.0
      && w + h > 0.0
      && self.gs.rgba[3] >= 1.0
    {
      // As in the PS backend, the box without its rounded border, drawn
      // with a round pen of the border's width.  Most of a score's paths
      // are such boxes, and outlines with four arcs would make the file
      // several times larger.  Translucent boxes need the outline, as
      // the pen overlaps the filled area.
      let gs = self.gs.clone();
      self.gs.line_width = 2.0 * r;
      self.gs.cap = LineCap::Round;
      self.gs.join = LineJoin::Round;
      self.gs.dash = None;
      p.move_to(cx, cy);
      if w == 0.0 || h == 0.0 {
        p.line_to(cx + w, cy + h);
        self.paint(p, false, true);
      } else {
        p.line_to(cx + w, cy);
        p.line_to(cx + w, cy + h);
        p.line_to(cx, cy + h);
        p.close();
        self.paint(p, true, true);
      }
      self.gs = gs;
      return;
    } else {
      p.ellipse_arc(cx + w, cy, r, r, -PI / 2.0, 0.0);
      p.ellipse_arc(cx + w, cy + h, r, r, 0.0, PI / 2.0);
      p.ellipse_arc(cx, cy + h, r, r, PI / 2.0, PI);
      p.ellipse_arc(cx, cy, r, r, PI, PI * 1.5);
      p.close();
    }
    self.paint(p, true, false);
  }

  fn draw_polygon(&mut self, points: Value, linewidth: Value, filled: Value) {
    let (cx, cy) = self.current;
    self.gs.cap = LineCap::Butt;
    self.gs.join = LineJoin::Round;
    let coords: Vec<f64> = points.iter().map(|v| to_real(v, 0.0)).collect();
    let mut p = PathAcc::new(&self.gs.ctm);
    for (i, xy) in coords.as_chunks::<2>().0.iter().enumerate() {
      if i == 0 {
        p.move_to(xy[0] + cx, xy[1] + cy);
      } else {
        p.line_to(xy[0] + cx, xy[1] + cy);
      }
    }
    p.close();
    self.draw_maybe_filled_path(p, to_bool(filled), to_real(linewidth, 0.0));
  }

  /// An arc of an ellipse from angle `start` to `end` (radians).
  fn draw_ellipse(
    &mut self,
    (xrad, yrad): (f64, f64),
    (start, end): (f64, f64),
    connected: bool,
    thickness: Value,
    filled: Value,
  ) {
    let (cx, cy) = self.current;
    let mut p = PathAcc::new(&self.gs.ctm);
    p.ellipse_arc(cx, cy, xrad, yrad, start, end);
    if connected {
      p.close();
    }
    self.draw_maybe_filled_path(p, to_bool(filled), to_real(thickness, 0.0));
  }

  fn set_rotation(&mut self, angle: Value, x: Value, y: Value) {
    let a = deg_to_rad(to_real(angle, 0.0));
    let (x, y) = (to_real(x, 0.0), to_real(y, 0.0));
    self.save();
    let m = Matrix::translate(x, y)
      .then(&Matrix::new(a.cos(), a.sin(), -a.sin(), a.cos(), 0.0, 0.0))
      .then(&Matrix::translate(-x, -y));
    self.transform(m);
  }

  fn set_scale(&mut self, x: Value, y: Value) {
    self.save();
    self.transform(Matrix::scale(to_real(x, 1.0), to_real(y, 1.0)));
  }

  fn png_file(
    &mut self,
    file_name: Value,
    factor: Value,
    background: Value,
  ) -> R<()> {
    let file = file_name.as_string().unwrap_or_default();
    let scale = to_real(factor, 1.0);
    let Some((width, height)) = crate::cairo::png_dimensions(&file) else {
      return Ok(());
    };
    let image = match std::fs::read(&file)
      .map_err(|e| e.to_string())
      .and_then(|d| krilla::image::Image::from_png(Data::from(d), true))
    {
      Ok(image) => image,
      Err(message) => {
        warn::warning(&format!("error while reading PNG image: {message}"), "");
        return Ok(());
      }
    };
    let (x, y) = self.current;
    let (w, h) = (f64::from(width) * scale, f64::from(height) * scale);
    if background.is_pair() {
      let c: Vec<f64> = background.iter().map(|v| to_real(v, 0.0)).collect();
      if c.len() == 4 {
        self.save();
        self.gs.rgba = [c[0], c[1], c[2], c[3]];
        let mut p = PathAcc::new(&self.gs.ctm);
        p.move_to(x, y);
        p.line_to(x + w, y);
        p.line_to(x + w, y + h);
        p.line_to(x, y + h);
        p.close();
        self.paint(p, true, false);
        self.restore();
      }
    }
    let Some(size) = Size::from_wh(w as f32, h as f32) else {
      return Ok(());
    };
    self
      .surface
      .push_transform(&Matrix::new(1.0, 0.0, 0.0, -1.0, x, y + h).to_krilla());
    self.surface.draw_image(image, size);
    self.surface.pop();
    Ok(())
  }

  /// The bounding box on the page of a rectangle in user space.
  fn page_rect(&self, llx: f64, lly: f64, w: f64, h: f64) -> Option<Rect> {
    let corners = [
      (llx, lly),
      (llx + w, lly),
      (llx, lly + h),
      (llx + w, lly + h),
    ]
    .map(|(x, y)| self.gs.ctm.apply(x, y));
    let (mut l, mut t, mut r, mut b) = (
      f64::INFINITY,
      f64::INFINITY,
      f64::NEG_INFINITY,
      f64::NEG_INFINITY,
    );
    for (x, y) in corners {
      l = l.min(x);
      r = r.max(x);
      t = t.min(y);
      b = b.max(y);
    }
    Rect::from_ltrb(l as f32, t as f32, r as f32, b as f32)
  }

  fn add_link(&mut self, rect: Option<Rect>, target: Target) {
    if let Some(rect) = rect {
      self.links.push(Annotation::new_link(
        LinkAnnotation::new(rect, target),
        None,
      ));
    }
  }

  fn url_link(&mut self, target: &str, llx: f64, lly: f64, w: f64, h: f64) {
    if [llx, lly, w, h].iter().any(|v| v.is_infinite()) {
      return;
    }
    let rect = self.page_rect(llx, lly, w, h);
    self.add_link(
      rect,
      Target::Action(krilla::action::LinkAction::new(target.to_owned()).into()),
    );
  }

  fn grob_cause(&mut self, offset: Value, grob: Value) -> R<()> {
    let pac = self.settings.point_and_click;
    if !pac.is_true() {
      return Ok(());
    }
    let Some(grob) = Grob::unsmob(grob) else {
      return Ok(());
    };
    let Some(ev) = as_stream_event(grob.get_property(sym!("cause"))?) else {
      return Ok(());
    };
    if pac.is_symbol() && !ev.in_event_class(pac) {
      return Ok(());
    }
    if pac.is_pair() && !pac.iter().any(|c| ev.in_event_class(c)) {
      return Ok(());
    }
    // The link of `grob-cause` in output-ps.scm and output-svg.scm,
    // which differs from `format_point_and_click_url` of the Cairo
    // backend: the column counts from 1, backslashes become slashes
    // and grobs without area get no link.
    let Some(origin) = Input::from_value(ev.get_property(sym!("origin")))
    else {
      return Ok(());
    };
    let (line, chr, col, _) = origin.get_counts();
    let file = FileName::new(&origin.file_string())
      .absolute(&get_working_directory())
      .to_string()
      .replace('\\', "/");
    let url = format!(
      "textedit://{}:{line}:{chr}:{}",
      crate::general::percent_encode(&file),
      col + 1
    );

    let off = Offset::from_value(offset);
    let x = grob.extent(Some(grob), Axis::X)?;
    let y = grob.extent(Some(grob), Axis::Y)?;
    if !(x.length() > 0.0 && y.length() > 0.0) {
      return Ok(());
    }
    self.url_link(&url, off.x + x.left, off.y + y.left, x.length(), y.length());
    Ok(())
  }

  fn page_link(&mut self, target: Value, x: Value, y: Value) -> R<()> {
    if !self.settings.use_page_links || !crate::scm::is_integer(target) {
      return Ok(());
    }
    let page = to_i64(target);
    if page < 1 || page as usize > self.settings.page_count {
      return Ok(());
    }
    let (x0, x1) = (to_real(x.car()?, 0.0), to_real(x.cdr()?, 0.0));
    let (y0, y1) = (to_real(y.car()?, 0.0), to_real(y.cdr()?, 0.0));
    let (cx, cy) = self.current;
    let rect = self.page_rect(cx + x0, cy + y0, x1 - x0, y1 - y0);
    let dest = XyzDestination::new(page as usize - 1, Point::from_xy(0.0, 0.0));
    self.add_link(rect, Target::Destination(Destination::Xyz(dest)));
    Ok(())
  }

  /// `Cairo_outputter::output`: one stencil command.
  fn output(&mut self, expr: Value) -> R {
    let head = expr.car()?;
    let mut arg = expr.cdr()?.list_to_vec().unwrap_or_default();
    arg.resize(9, Value::UNDEFINED);
    let real = |v: Value| to_real(v, 0.0);
    if head == sym!("circle") {
      let r = real(arg[0]);
      self.draw_ellipse((r, r), (0.0, 2.0 * PI), false, arg[1], arg[2]);
    } else if head == sym!("dashed-line") {
      self.draw_dashed_line(arg[0], arg[1], arg[2], arg[3], arg[4], arg[5]);
    } else if head == sym!("draw-line") {
      self.draw_line(arg[0], arg[1], arg[2], arg[3], arg[4]);
    } else if head == sym!("partial-ellipse") {
      let (start, end) = (deg_to_rad(-real(arg[3])), deg_to_rad(-real(arg[2])));
      self.draw_ellipse(
        (real(arg[0]), real(arg[1])),
        (start, end),
        to_bool(arg[5]),
        arg[4],
        arg[6],
      );
    } else if head == sym!("ellipse") {
      self.draw_ellipse(
        (real(arg[0]), real(arg[1])),
        (0.0, 2.0 * PI),
        false,
        arg[2],
        arg[3],
      );
    } else if head == sym!("glyph-string") {
      self.print_glyphs(arg[2], arg[4], arg[5], arg[6], arg[7], arg[8])?;
    } else if head == sym!("grob-cause") {
      self.grob_cause(arg[0], arg[1])?;
    } else if head == sym!("settranslation") {
      self.current = (real(arg[0]), real(arg[1]));
    } else if head == sym!("named-glyph") {
      self.show_named_glyph(arg[0], arg[1])?;
    } else if head == sym!("polygon") {
      self.draw_polygon(arg[0], arg[1], arg[2]);
    } else if head == sym!("round-filled-box") {
      self.draw_round_box(arg[0], arg[1], arg[2], arg[3], arg[4]);
    } else if head == sym!("setcolor") {
      self.save();
      self.gs.rgba = [
        real(arg[0]),
        real(arg[1]),
        real(arg[2]),
        to_real(arg[3], 1.0),
      ];
    } else if head == sym!("resetcolor")
      || head == sym!("resetrotation")
      || head == sym!("resetscale")
    {
      self.restore();
    } else if head == sym!("setrotation") {
      self.set_rotation(arg[0], arg[1], arg[2]);
    } else if head == sym!("url-link") {
      let url = arg[0].as_string().unwrap_or_default();
      let (x, y) = (Interval::from_value(arg[1]), Interval::from_value(arg[2]));
      let (cx, cy) = self.current;
      self.url_link(&url, cx + x.left, cy + y.left, x.length(), y.length());
    } else if head == sym!("page-link") {
      self.page_link(arg[0], arg[1], arg[2])?;
    } else if head == sym!("path") {
      self.path(arg[0], arg[1], arg[2], arg[3], arg[4])?;
    } else if head == sym!("setscale") {
      self.set_scale(arg[0], arg[1]);
    } else if head == sym!("utf-8-string") {
      return Ok(Value::FALSE);
    } else if head == sym!("eps-file") {
      self.eps_file(arg[0], arg[1], arg[2], arg[3])?;
    } else if head == sym!("png-file") {
      self.png_file(arg[0], arg[3], arg[4])?;
    } else if head == sym!("embedded-ps") {
      self.embedded_ps(arg[0])?;
    }
    Ok(Value::UNSPECIFIED)
  }
}

/// A PDF file being written (`Cairo_outputter` with a PDF surface).
struct PdfOutputter {
  doc: Document,
  fonts: FontCache,
  ps: PsCache,
  settings: Settings,
  filename: String,
  page_settings: Option<PageSettings>,
  /// Staff space to page space.
  base: Matrix,
  left_margin: Option<f64>,
}

impl PdfOutputter {
  fn new(
    basename: &str,
    paper: &OutputDef,
    use_left_margin: bool,
    use_page_links: bool,
    page_count: usize,
  ) -> R<PdfOutputter> {
    let mut left_margin = None;
    if use_left_margin {
      let padding = program_option::get_option("eps-box-padding");
      if lilytub_scheme::number::is_number(padding) {
        left_margin =
          Some(-paper.get_dimension(sym!("mm"))? * to_real(padding, 0.0));
      }
    }
    let settings = SerializeSettings {
      enable_tagging: false,
      ..SerializeSettings::default()
    };
    Ok(PdfOutputter {
      doc: Document::new_with(settings),
      fonts: FontCache::default(),
      ps: PsCache::default(),
      settings: Settings {
        scale_factor: paper.get_dimension(sym!("output-scale"))?
          / BIGPOINT_CONSTANT,
        point_and_click: program_option::get_option("point-and-click"),
        use_page_links,
        page_count,
        page_size: (0.0, 0.0),
      },
      filename: format!("{basename}.pdf"),
      page_settings: None,
      base: Matrix::scale(1.0, 1.0),
      left_margin,
    })
  }

  /// `create_surface`: the page size comes from the first stencil.
  fn create_surface(&mut self, extent: BBox) {
    warn::message(
      &format!("Layout output to `{}'...", self.filename),
      true,
      "",
    );
    let mut b = extent;
    for i in [&mut b.x, &mut b.y] {
      for v in [&mut i.left, &mut i.right] {
        if v.is_infinite() {
          *v = 0.0;
        }
      }
    }
    if let Some(margin) = self.left_margin {
      b.x.add_point(margin);
    }
    // Unlike Cairo, the size is not rounded to whole bigpoints, so
    // that pages have the paper size, as Ghostscript makes them.  The
    // box is still at least 1 staff space in either direction.
    let sf = self.settings.scale_factor;
    let mut scaled = b;
    scaled.scale(sf);
    for i in [&mut scaled.x, &mut scaled.y] {
      i.right = i.right.max(i.left + sf);
    }
    let (width, height) = (scaled.x.length(), scaled.y.length());
    self.page_settings = PageSettings::from_wh(width as f32, height as f32);
    self.settings.page_size = (width, height);
    // x right and y up in staff spaces to x right and y down in
    // points, with the top left corner of the box at the origin.
    self.base = Matrix::new(sf, 0.0, 0.0, -sf, -scaled.x.left, scaled.y.right);
  }

  fn output_page(&mut self, expr: Value) -> R<()> {
    let Some(page_settings) = self.page_settings.clone() else {
      return Ok(());
    };
    let mut page = self.doc.start_page_with(page_settings);
    let mut surface = page.surface();
    let gs = GState {
      rgba: [0.0, 0.0, 0.0, 1.0],
      line_width: 2.0,
      cap: LineCap::Butt,
      join: LineJoin::Miter,
      dash: None,
      ctm: Matrix::scale(1.0, 1.0),
    };
    let mut out = PageOutputter {
      surface: &mut surface,
      fonts: &mut self.fonts,
      ps: &mut self.ps,
      settings: &self.settings,
      gs,
      saved: Vec::new(),
      pushes: 0,
      current: (0.0, 0.0),
      links: Vec::new(),
    };
    out.transform(self.base);
    let result = interpret_stencil_expression(
      expr,
      &mut |e| out.output(e),
      Offset::new(0.0, 0.0),
    );
    // Unbalanced pushes make krilla panic; an error may leave some.
    out.pop_all();
    let links = std::mem::take(&mut out.links);
    surface.finish();
    for link in links {
      page.add_annotation(link);
    }
    page.finish();
    result
  }

  /// `handle_metadata`.
  fn handle_metadata(&mut self, header: Value) -> R<()> {
    let mut metadata =
      Metadata::new().creator(format!("LilyTub {}", env!("CARGO_PKG_VERSION")));
    let mut creation_date =
      if to_bool(program_option::get_option("deterministic")) {
        Some(
          DateTime::new(1996)
            .month(10)
            .day(6)
            .hour(21)
            .minute(10)
            .second(0)
            .utc_offset_hour(2)
            .utc_offset_minute(0),
        )
      } else {
        Some(now_utc())
      };
    if is_module(header) {
      for key in [
        "author",
        "creator",
        "keywords",
        "subject",
        "title",
        "creationDate",
      ] {
        let mut var = module::module_variable(
          header,
          lilytub_scheme::intern(&format!("pdf{key}")),
        );
        if var.is_none() {
          var = module::module_variable(header, lilytub_scheme::intern(key));
        }
        let mut val = var
          .and_then(|v| v.get::<Variable>().map(|v| v.value.get()))
          .unwrap_or(Value::FALSE);
        if crate::font::text_interface::is_markup(val)? {
          let props = apply(
            lily!("headers-property-alist-chain"),
            &[Value::list(&[header])],
          )?;
          val = apply(
            lily!("markup->string"),
            &[val, keyword_str("props"), props],
          )?;
        }
        let Some(s) = val.as_string() else { continue };
        metadata = match key {
          "author" => metadata.authors(vec![s]),
          "creator" => metadata.creator(s),
          "keywords" => metadata.keywords(vec![s]),
          "subject" => metadata.description(s),
          "title" => metadata.title(s),
          _ => {
            creation_date = parse_pdf_date(&s).or(creation_date);
            metadata
          }
        };
      }
    }
    if let Some(date) = creation_date {
      metadata = metadata.creation_date(date);
    }
    self.doc.set_metadata(metadata);
    Ok(())
  }

  /// `handle_outline`: bookmarks for the table of contents.
  fn handle_outline(&mut self, paper: &OutputDef) -> R<()> {
    if !to_bool(program_option::get_option("outline-bookmarks")) {
      return Ok(());
    }
    let toc_alist = paper
      .lookup_variable(sym!("label-alist-table"))
      .unwrap_or(Value::NIL);
    // `label-alist-table` holds the TOC items only once
    // `\table-of-contents` has been typeset with this paper, so Cairo
    // makes untitled bookmarks for scores without one, for TOC items in
    // other bookparts and for plain `\label`s.  Take the TOC items from
    // toc-init.ly's `toc-items` instead, and skip labels that are not
    // TOC items, as the PS backend does (`dump-pdf-bookmarks`).
    let toc_items =
      match module::module_ref(module::current_module(), sym!("toc-items")) {
        Some(proc) if proc.is_procedure() => apply(proc, &[])?,
        _ => Value::NIL,
      };
    let toc_entry = |id: Value| {
      assq_ref(id, toc_alist)
        .or_else(|| assq_ref(id, toc_items))
        .filter(|alist| alist.is_pair())
    };
    let page_numbers = paper
      .lookup_variable(sym!("label-absolute-page-table"))
      .unwrap_or(Value::NIL);
    let mut entries = Vec::new();
    for entry in page_numbers.iter() {
      let Some(p) = entry.as_pair() else {
        warn::programming_error("non-pair in label-absolute-page-table", "");
        return Ok(());
      };
      entries.push((p.car(), to_i64(p.cdr())));
    }
    // Entries for different pages are in reverse order.
    entries.sort_by_key(|e| e.1);
    // Of a label that occurs twice, use the last occurrence.
    let chosen = hashtable::make_table();
    for (i, (id, _)) in entries.iter().enumerate() {
      hashtable::table_set(chosen, *id, Value::int(i as i64), Mode::Eqv);
    }
    // (text, page, parent index)
    let mut items: Vec<(String, i64, Option<usize>)> = Vec::new();
    let index_of = hashtable::make_table();
    for (i, (id, page)) in entries.iter().enumerate() {
      if hashtable::table_ref(chosen, *id, Mode::Eqv).map(to_i64)
        != Some(i as i64)
      {
        continue;
      }
      let Some(alist) = toc_entry(*id) else {
        continue;
      };
      let text = apply(
        lily!("markup->string"),
        &[assq_ref(sym!("text"), alist).unwrap_or(Value::FALSE)],
      )?;
      let parent = assq_ref(sym!("parent"), alist).filter(|p| p.is_true());
      let parent = parent
        .and_then(|p| hashtable::table_ref(index_of, p, Mode::Eq))
        .map(|v| to_i64(v) as usize);
      hashtable::table_set(
        index_of,
        *id,
        Value::int(items.len() as i64),
        Mode::Eq,
      );
      items.push((text.as_string().unwrap_or_default(), *page, parent));
    }
    let page_count = self.settings.page_count;
    fn build(
      items: &[(String, i64, Option<usize>)],
      i: usize,
      page_count: usize,
    ) -> OutlineNode {
      let page = (items[i].1.max(1) as usize).min(page_count.max(1)) - 1;
      let mut node = OutlineNode::new(
        items[i].0.clone(),
        XyzDestination::new(page, Point::from_xy(0.0, 0.0)),
      );
      for (j, item) in items.iter().enumerate() {
        if item.2 == Some(i) {
          node.push_child(build(items, j, page_count));
        }
      }
      node
    }
    let mut outline = Outline::new();
    for (i, item) in items.iter().enumerate() {
      if item.2.is_none() {
        outline.push_child(build(&items, i, page_count));
      }
    }
    self.doc.set_outline(outline);
    Ok(())
  }

  fn close(self) {
    match self.doc.finish() {
      Ok(bytes) => {
        // krilla does not write object streams.
        let bytes = crate::pdf_object_streams::pack(&bytes).unwrap_or(bytes);
        if let Err(e) = std::fs::write(&self.filename, bytes) {
          warn::error(&format!("cannot write `{}': {e}", self.filename), "");
        }
      }
      Err(e) => warn::error(
        &format!("krilla failed to write `{}': {e:?}", self.filename),
        "",
      ),
    }
  }
}

fn assq_ref(key: Value, alist: Value) -> Option<Value> {
  alist
    .iter()
    .filter_map(|e| e.as_pair())
    .find(|p| p.car() == key)
    .map(|p| p.cdr())
}

/// A date in PDF syntax, `D:YYYYMMDDHHmmSSOHH'mm'` with all but the year
/// optional.
fn parse_pdf_date(s: &str) -> Option<DateTime> {
  let s = s.strip_prefix("D:").unwrap_or(s);
  let digits = |from: usize, len: usize| {
    s.get(from..from + len)
      .filter(|d| d.bytes().all(|b| b.is_ascii_digit()))
      .and_then(|d| d.parse::<u16>().ok())
  };
  let mut date = DateTime::new(digits(0, 4)?);
  type Setter = fn(DateTime, u8) -> DateTime;
  let fields: [(usize, Setter); 5] = [
    (4, DateTime::month),
    (6, DateTime::day),
    (8, DateTime::hour),
    (10, DateTime::minute),
    (12, DateTime::second),
  ];
  let mut at = 4;
  for (from, set) in fields {
    let Some(v) = digits(from, 2) else { break };
    date = set(date, v as u8);
    at = from + 2;
  }
  match s.as_bytes().get(at) {
    Some(b'Z') => date = date.utc_offset_hour(0).utc_offset_minute(0),
    Some(&sign @ (b'+' | b'-')) => {
      let hours = digits(at + 1, 2)? as i8;
      let minutes = s
        .get(at + 4..at + 6)
        .and_then(|m| m.parse::<u8>().ok())
        .unwrap_or(0);
      date = date
        .utc_offset_hour(if sign == b'-' { -hours } else { hours })
        .utc_offset_minute(minutes);
    }
    _ => {}
  }
  Some(date)
}

fn now_utc() -> DateTime {
  let secs = std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .map_or(0, |d| d.as_secs()) as i64;
  let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
  // Howard Hinnant's `civil_from_days`.
  let z = days + 719_468;
  let era = z.div_euclid(146_097);
  let doe = z - era * 146_097;
  let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
  let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
  let mp = (5 * doy + 2) / 153;
  let day = doy - (153 * mp + 2) / 5 + 1;
  let month = if mp < 10 { mp + 3 } else { mp - 9 };
  let year = yoe + era * 400 + i64::from(month <= 2);
  DateTime::new(year as u16)
    .month(month as u8)
    .day(day as u8)
    .hour((rem / 3600) as u8)
    .minute((rem / 60 % 60) as u8)
    .second((rem % 60) as u8)
    .utc_offset_hour(0)
    .utc_offset_minute(0)
}

/// Whether the formats include PDF; warns about the others.
fn wants_pdf(formats: Value) -> bool {
  let mut pdf = false;
  for f in formats.iter() {
    match f.as_string().as_deref() {
      Some("pdf") => pdf = true,
      Some(_) => warn_once(
        &WARNED_FORMAT,
        "the krilla backend only writes PDF; other output formats are ignored (use -dbackend=ps)",
      ),
      None => {}
    }
  }
  pdf
}

pub(crate) fn init() {
  prim!("ly:krilla-output-stencils", 5, 0, false, |a| {
    const SUBR: &str = "ly:krilla-output-stencils";
    let (basename, stencils, header, paper, formats) =
      (a[0], a[1], a[2], a[3], a[4]);
    if stencils.is_nil() {
      return Ok(Value::UNSPECIFIED);
    }
    let paper = assert_smob::<OutputDef>(SUBR, 4, paper, "Output_def")?;
    if !wants_pdf(formats) {
      return Ok(Value::UNSPECIFIED);
    }
    let pages = stencils.list_to_vec().unwrap_or_default();
    let Some(first) = pages.first().and_then(|s| as_stencil(*s)) else {
      return Ok(Value::UNSPECIFIED);
    };
    let mut out = PdfOutputter::new(
      &basename.as_string().unwrap_or_default(),
      paper,
      false,
      true,
      pages.len(),
    )?;
    out.create_surface(first.extent_box());
    out.handle_metadata(header)?;
    out.handle_outline(paper)?;
    for s in &pages {
      if let Some(stencil) = as_stencil(*s) {
        out.output_page(stencil.expr())?;
      }
    }
    out.close();
    Ok(Value::UNSPECIFIED)
  });
  prim!("ly:krilla-output-stencil", 4, 0, false, |a| {
    const SUBR: &str = "ly:krilla-output-stencil";
    let (basename, stencil, paper, formats) = (a[0], a[1], a[2], a[3]);
    let paper = assert_smob::<OutputDef>(SUBR, 3, paper, "Output_def")?;
    if !wants_pdf(formats) {
      return Ok(Value::UNSPECIFIED);
    }
    let Some(stencil) = as_stencil(stencil) else {
      return Ok(Value::UNSPECIFIED);
    };
    let mut out = PdfOutputter::new(
      &basename.as_string().unwrap_or_default(),
      paper,
      true,
      false,
      1,
    )?;
    out.create_surface(stencil.extent_box());
    out.output_page(stencil.expr())?;
    out.close();
    Ok(Value::UNSPECIFIED)
  });
}
