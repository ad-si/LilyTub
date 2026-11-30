//! Text fonts: turning strings into stencils (lily/pango-font.cc,
//! lily/pango-font-scheme.cc).
//!
//! Upstream lets a `PangoLayout` itemise and shape the text.  Here
//! [`pango_itemize`](super::pango_itemize) splits it into runs,
//! `rustybuzz` shapes them, and the numbers are scaled and rounded the
//! way Pango 1.58 with HarfBuzz 15 does it: positions are in Pango
//! units (1/1024 of a device unit at 1200 dpi), advances are rounded to
//! whole device units, and ink extents are those of HarfBuzz's own font
//! functions.
//!
//! Known differences:
//!
//! * `rustybuzz` positions glyphs in font units; HarfBuzz scales every
//!   positioning value separately.  The advance of a glyph is scaled
//!   here as its 'hmtx' advance plus the rest (kerning), which is the
//!   same unless several adjustments meet on one glyph; the difference
//!   is then at most a few Pango units before rounding.
//! * A character no font has is skipped with a warning, as upstream,
//!   but still takes room: Pango reserves the average character width
//!   of a sample text in the language of the locale, laid out with font
//!   fallback.  The sample is always the English one here, and the
//!   fallback fonts are chosen by this implementation's rules, so that
//!   width differs somewhat (upstream's own value changes with the
//!   locale).
//! * An upright face standing in for an italic one is sheared by
//!   Fontconfig's stock configuration; HarfBuzz then measures glyphs
//!   differently, which is reproduced (see `SizedFont::slant`) on the
//!   assumption that the stock rule is in force.  Nothing is done for
//!   synthetic bold, which does not change any metrics upstream either.
//! * See [`pango_itemize`](super::pango_itemize) for emoji and
//!   [`font_config`](super::font_config) for font fallback.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::str::FromStr;

use lilytub_scheme::hashtable::{self, Mode};
use lilytub_scheme::{R, Value, apply, prim, sym};
use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};

use super::face::{FontFace, OutlineSegment};
use super::font_config::{DEFAULT_LANGUAGE, FontConfig, FontSet};
use super::pango_description::{
    PANGO_SCALE, PANGO_STYLE_ITALIC, PANGO_STYLE_NORMAL, PANGO_STYLE_OBLIQUE, PANGO_VARIANT_SMALL_CAPS, PangoFontDescription,
};
use super::pango_itemize::{self, Item, consider_as_space, is_default_ignorable};
use super::{FontMetric, GLYPH_INDEX_INVALID, Kind, unsigned_value};
use crate::dimensions::INCH_TO_BP;
use crate::file_name::FileName;
use crate::geometry::{Axis, Box, Interval, Offset};
use crate::stencil::Stencil;
use crate::{program_option, warn};

/// The resolution of the device Pango is told to lay out for.
pub const PANGO_RESOLUTION: i32 = 1200;

/// The glyph of characters that are not drawn at all.
const PANGO_GLYPH_EMPTY: u32 = 0x0fff_ffff;
/// Marks the "glyph" of a character that no font has.
const PANGO_GLYPH_UNKNOWN_FLAG: u32 = 0x1000_0000;

/// A `PangoRectangle`, in Pango units with y pointing down.
#[derive(Clone, Copy, Default, Debug)]
struct Rect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

impl Rect {
    fn ascent(&self) -> i32 {
        -self.y
    }
    fn descent(&self) -> i32 {
        self.y + self.height
    }
    fn lbearing(&self) -> i32 {
        self.x
    }
    fn rbearing(&self) -> i32 {
        self.x + self.width
    }
}

/// `PANGO_UNITS_ROUND`: to the nearest whole device unit.
fn pango_units_round(d: i32) -> i32 {
    (d + (PANGO_SCALE >> 1)) & !(PANGO_SCALE - 1)
}

/// A face at a size: a `PangoFont` as the font map hands it out, with
/// the scale of its HarfBuzz font.
#[derive(Clone, Copy)]
struct SizedFont {
    face: &'static FontFace,
    /// The font size in Pango units of device pixels; the scale of the
    /// HarfBuzz font.
    hb_scale: i32,
    /// The size Pango reports for the loaded font, in Pango units.
    described_size: i32,
    /// The shear of a synthetic italic; 0 for a font used as it is.
    slant: f32,
}

impl PartialEq for SizedFont {
    fn eq(&self, other: &SizedFont) -> bool {
        std::ptr::eq(self.face, other.face) && self.hb_scale == other.hb_scale
    }
}

/// The slant ratio Pango derives from the matrix (1 0.2 0 1) that
/// Fontconfig puts on an upright face standing in for a slanted one.
const SYNTHETIC_SLANT: f32 = (0.2 / 1.04) as f32;

/// `FT_Vector_Transform` of a point in font units with the matrix
/// (1 0.2 0 1) as Pango converts it to 16.16 fixed point.
fn ft_synthetic_slant(p: Offset) -> Offset {
    // 0x10000 * 0.2, truncated.
    const XY: i64 = 13107;
    // FT_MulFix rounds halves away from zero.
    let ab = p.y as i64 * XY;
    let sheared = (ab + 0x8000 - i64::from(ab < 0)) >> 16;
    Offset::new((p.x as i64 + sheared) as f64, p.y)
}

thread_local! {
    /// `approximate_char_width` of the fonts' metrics, per font
    /// configuration, face and size.
    static APPROXIMATE_CHAR_WIDTHS: RefCell<HashMap<(usize, String, u32, i32), i32>> = RefCell::new(HashMap::new());
}

impl SizedFont {
    /// Loads a face at a size given in Pango units of points, as
    /// `pango_fc_font_map_load_font` would.
    fn new(face: &'static FontFace, size: i32) -> SizedFont {
        let dpi = f64::from(PANGO_RESOLUTION);
        // get_scaled_size
        let pixel_size = (0.5 + f64::from(size) * dpi / 72.0) as i32;
        // The size goes through the Fontconfig pattern as a double in
        // points and comes back truncated.
        let fc_size = f64::from(pixel_size) * (72.0 / 1024.0 / dpi);
        SizedFont { face, hb_scale: pixel_size, described_size: (fc_size * f64::from(PANGO_SCALE)) as i32, slant: 0.0 }
    }

    /// The font as it is loaded for a description of the given style
    /// with the font configuration `config`.
    fn for_style(mut self, config: &FontConfig, style: i32) -> SizedFont {
        let upright = self.face.face().style() == rustybuzz::ttf_parser::Style::Normal;
        self.slant = if config.synthesizes_slant() && style != PANGO_STYLE_NORMAL && upright { SYNTHETIC_SLANT } else { 0.0 };
        self
    }

    /// `hb_font_t::em_scale_x`.
    fn em_scale(&self, v: i32) -> i32 {
        // HarfBuzz computes the multiplier in single precision (the
        // units per em are a float there), which is kept for the sake of
        // the last bit.
        let upem = f32::from(self.face.face().units_per_em().max(1));
        let mult = ((i64::from(self.hb_scale) * 0x10000) as f32 / upem) as i64;
        ((i64::from(v) * mult + 32768) >> 16) as i32
    }

    /// `hb_font_t::scale_glyph_extents` applied to the extents HarfBuzz
    /// computes from the font tables.
    fn raw_ink_rect(&self, glyph: u32) -> Rect {
        let multf = self.hb_scale as f32 / f32::from(self.face.face().units_per_em());
        if self.slant != 0.0
            && let Some((x, y, width, height)) = self.face.hb_slanted_glyph_extents(glyph, multf, self.slant)
        {
            return Rect { x, width, y: -y, height: -height };
        }
        let Some((x_bearing, y_bearing, width, height)) = self.face.hb_glyph_extents(glyph) else { return Rect::default() };
        let x1 = x_bearing as f32 * multf;
        let y1 = y_bearing as f32 * multf;
        let x2 = x1 + width as f32 * multf;
        let y2 = y1 + height as f32 * multf;
        let scaled_x = x1.floor() as i32;
        let scaled_y = y1.floor() as i32;
        let scaled_width = (f64::from(x2.ceil()) - f64::from(scaled_x)) as i32;
        let scaled_height = (f64::from(y2.ceil()) - f64::from(scaled_y)) as i32;
        Rect { x: scaled_x, width: scaled_width, y: -scaled_y, height: -scaled_height }
    }

    /// Ascent and descent of the font, in Pango units.
    fn vertical_metrics(&self) -> (i32, i32) {
        let face = self.face.face();
        (self.em_scale(i32::from(face.ascender())), -self.em_scale(i32::from(face.descender())))
    }

    /// The description Pango gives of the loaded font, whose family is
    /// the first one of the Fontconfig pattern; faces with only Macintosh
    /// names have no Unicode family name of their own.
    fn describe(&self, config: &FontConfig) -> PangoFontDescription {
        let face = self.face.face();
        let mut description = PangoFontDescription::new();
        let family = config.face_family(self.face.file_name(), self.face.face_index()).unwrap_or_else(|| self.face.family_name());
        description.set_family(&family);
        description.set_style(match face.style() {
            rustybuzz::ttf_parser::Style::Normal => PANGO_STYLE_NORMAL,
            rustybuzz::ttf_parser::Style::Italic => PANGO_STYLE_ITALIC,
            rustybuzz::ttf_parser::Style::Oblique => PANGO_STYLE_OBLIQUE,
        });
        description.set_weight(i32::from(face.weight().to_number()));
        description.set_size(self.described_size);
        description
    }

    /// `pango_ft2_font_get_glyph_extents`: the ink rectangle of a glyph.
    /// `approximate_char_width` is the width of the box that stands for
    /// a character no font has.
    fn glyph_ink_rect(&self, glyph: u32, approximate_char_width: i32) -> Rect {
        if glyph == PANGO_GLYPH_EMPTY {
            return Rect::default();
        }
        if glyph & PANGO_GLYPH_UNKNOWN_FLAG != 0 {
            let (ascent, descent) = self.vertical_metrics();
            return Rect {
                x: PANGO_SCALE,
                width: approximate_char_width - 2 * PANGO_SCALE,
                y: -(ascent - PANGO_SCALE),
                height: ascent + descent - 2 * PANGO_SCALE,
            };
        }
        self.raw_ink_rect(glyph)
    }
}

/// A shaped glyph (`PangoGlyphInfo` and its `log_clusters` entry).
#[derive(Clone, Copy, Debug)]
struct Glyph {
    glyph: u32,
    width: i32,
    x_offset: i32,
    y_offset: i32,
    /// Byte offset, in the item, of the text the glyph belongs to.
    log_cluster: usize,
}

/// What the shaper needs to know of an item.
struct ShapeItem {
    offset: usize,
    length: usize,
    level: u8,
    script: unicode_script::Script,
    language: &'static str,
}

/// `pango_shape` with `PANGO_SHAPE_ROUND_POSITIONS`.  `unknown_width` is
/// the advance of characters the font lacks.
fn shape(
    text: &str,
    item: &ShapeItem,
    font: &SizedFont,
    features: &[rustybuzz::Feature],
    uppercase: bool,
    unknown_width: i32,
) -> Vec<Glyph> {
    let item_text = &text[item.offset..item.offset + item.length];
    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.set_pre_context(&text[..item.offset]);
    if uppercase {
        // PANGO_TEXT_TRANSFORM_UPPERCASE: letters and digits are replaced
        // by their upper case forms, which stay in the original cluster.
        for (i, ch) in item_text.char_indices() {
            if ch.is_alphanumeric() {
                for upper in ch.to_uppercase() {
                    buffer.add(upper, i as u32);
                }
            } else {
                buffer.add(ch, i as u32);
            }
        }
    } else {
        buffer.push_str(item_text);
    }
    buffer.set_post_context(&text[item.offset + item.length..]);
    buffer.set_direction(if item.level % 2 == 1 { rustybuzz::Direction::RightToLeft } else { rustybuzz::Direction::LeftToRight });
    let script_tag = rustybuzz::ttf_parser::Tag::from_bytes_lossy(item.script.short_name().as_bytes());
    if let Some(script) = rustybuzz::Script::from_iso15924_tag(script_tag) {
        buffer.set_script(script);
    }
    if let Ok(language) = rustybuzz::Language::from_str(item.language) {
        buffer.set_language(language);
    }
    buffer.set_cluster_level(rustybuzz::BufferClusterLevel::MonotoneCharacters);
    buffer.set_flags(rustybuzz::BufferFlags::BEGINNING_OF_TEXT | rustybuzz::BufferFlags::END_OF_TEXT);
    let shaped = rustybuzz::shape(font.face.shaper(), features, buffer);

    let kerning = legacy_kerning(item_text, &shaped, font, features);

    let space_glyph = font.face.glyph_for_char(' ');
    let mut glyphs = Vec::with_capacity(shaped.len());
    for (k, (info, position)) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()).enumerate() {
        let kern = kerning.get(k).copied().unwrap_or_default();
        let log_cluster = info.cluster as usize;
        let ch = item_text.get(log_cluster..).and_then(|rest| rest.chars().next()).unwrap_or(' ');
        // Pango makes HarfBuzz use the empty glyph for characters that
        // are not to be drawn; rustybuzz uses a space without advance.
        let glyph = if info.glyph_id == 0 {
            PANGO_GLYPH_UNKNOWN_FLAG | ch as u32
        } else if is_default_ignorable(ch) && Some(info.glyph_id) == space_glyph && position.x_advance == 0 {
            PANGO_GLYPH_EMPTY
        } else {
            info.glyph_id
        };
        let width = if glyph & PANGO_GLYPH_UNKNOWN_FLAG != 0 {
            unknown_width
        } else if glyph == PANGO_GLYPH_EMPTY {
            0
        } else {
            let own = font.face.glyph_advance(info.glyph_id);
            font.em_scale(own) + font.em_scale(position.x_advance - own - kern.unscaled_advance) + kern.advance
        };
        let (mut width, mut x_offset) = (width, font.em_scale(position.x_offset - kern.unscaled_offset) + kern.offset);
        // Shift the glyph if the width is negative, and negate the width.
        if width < 0 {
            width = -width;
            x_offset += width;
        }
        glyphs.push(Glyph {
            glyph,
            // Fonts count as hinted, so only the advance is rounded.
            width: pango_units_round(width),
            x_offset,
            y_offset: -font.em_scale(position.y_offset),
            log_cluster,
        });
    }
    glyphs
}

/// What the legacy 'kern' table adds to the position of a glyph: in
/// font units as rustybuzz has added it, and scaled as HarfBuzz adds it.
#[derive(Clone, Copy, Default)]
struct LegacyKern {
    unscaled_advance: i32,
    unscaled_offset: i32,
    advance: i32,
    offset: i32,
}

/// The kerning `hb_kern_machine_t::kern` has applied to the glyphs of a
/// shaped run, for fonts positioned with the legacy 'kern' table.
/// HarfBuzz scales the value of a pair before it splits it between the
/// two glyphs (half to the advance of the first, the rest to the advance
/// and offset of the second); rustybuzz splits it in font units, so the
/// shares are taken out again and replaced by HarfBuzz's.  Empty if
/// nothing is to be replaced.
fn legacy_kerning(item_text: &str, shaped: &rustybuzz::GlyphBuffer, font: &SizedFont, features: &[rustybuzz::Feature]) -> Vec<LegacyKern> {
    let kern_tag = rustybuzz::ttf_parser::Tag::from_bytes(b"kern");
    // The features apply to the whole text; the last one for a tag wins.
    let requested = features.iter().rev().find(|f| f.tag == kern_tag).is_none_or(|f| f.value != 0);
    // Text is always set horizontally.
    if !requested || !font.face.uses_legacy_kerning() {
        return Vec::new();
    }
    let infos = shaped.glyph_infos();
    // The skipping iterator of the kern machine, which ignores marks and
    // default ignorables.  Positioning happens in visual order, which is
    // that of the output.
    let skipped = |k: usize| {
        let ch = item_text.get(infos[k].cluster as usize..).and_then(|rest| rest.chars().next()).unwrap_or(' ');
        let mark = font
            .face
            .gdef_is_mark(infos[k].glyph_id)
            .unwrap_or_else(|| ch.general_category() == GeneralCategory::NonspacingMark && !is_default_ignorable(ch));
        mark || is_default_ignorable(ch)
    };
    let mut kerning = vec![LegacyKern::default(); infos.len()];
    // Each subtable makes a pass of its own over the same pairs; the
    // shares only add up.
    let mut i = 0;
    while i < infos.len() {
        let Some(j) = (i + 1..infos.len()).find(|&j| !skipped(j)) else { break };
        let Some(values) = font.face.legacy_pair_kernings(infos[i].glyph_id, infos[j].glyph_id) else { return Vec::new() };
        for value in values {
            add_legacy_kern(&mut kerning, font, i, j, value);
        }
        i = j;
    }
    kerning
}

/// `hb_kern_machine_t::kern` for one pair with a value in font units.
fn add_legacy_kern(kerning: &mut [LegacyKern], font: &SizedFont, i: usize, j: usize, value: i32) {
    if value == 0 {
        return;
    }
    let (unscaled_first, scaled) = (value >> 1, font.em_scale(value));
    let scaled_first = scaled >> 1;
    kerning[i].unscaled_advance += unscaled_first;
    kerning[j].unscaled_advance += value - unscaled_first;
    kerning[j].unscaled_offset += value - unscaled_first;
    kerning[i].advance += scaled_first;
    kerning[j].advance += scaled - scaled_first;
    kerning[j].offset += scaled - scaled_first;
}

/// `pango_glyph_string_extents_range`: the ink and logical rectangles
/// of a range of glyphs.
fn glyph_string_extents(glyphs: &[Glyph], font: &SizedFont, approximate_char_width: i32) -> (Rect, Rect) {
    let mut ink_rect = Rect::default();
    let mut logical_rect = Rect::default();
    let mut x_pos = 0;
    for g in glyphs {
        let glyph_ink = font.glyph_ink_rect(g.glyph, approximate_char_width);
        // A glyph without ink contributes nothing to the ink rectangle,
        // but its advance still counts for the logical one.
        if glyph_ink.width != 0 && glyph_ink.height != 0 {
            if ink_rect.width == 0 || ink_rect.height == 0 {
                ink_rect = Rect {
                    x: x_pos + glyph_ink.x + g.x_offset,
                    width: glyph_ink.width,
                    y: glyph_ink.y + g.y_offset,
                    height: glyph_ink.height,
                };
            } else {
                let new_x = ink_rect.x.min(x_pos + glyph_ink.x + g.x_offset);
                ink_rect.width = (ink_rect.x + ink_rect.width).max(x_pos + glyph_ink.x + glyph_ink.width + g.x_offset) - new_x;
                ink_rect.x = new_x;
                let new_y = ink_rect.y.min(glyph_ink.y + g.y_offset);
                ink_rect.height = (ink_rect.y + ink_rect.height).max(glyph_ink.y + glyph_ink.height + g.y_offset) - new_y;
                ink_rect.y = new_y;
            }
        }
        logical_rect.width += g.width;
        x_pos += g.width;
    }
    (ink_rect, logical_rect)
}

/// A shaped run (`PangoGlyphItem`).
struct GlyphItem {
    offset: usize,
    length: usize,
    level: u8,
    font: SizedFont,
    glyphs: Vec<Glyph>,
    /// The width of the boxes standing for unknown characters.
    approximate_char_width: i32,
}

/// `get_glyph_index_name`.
pub fn get_glyph_index_name(code: u32) -> String {
    format!("glyphIndex{code:X}")
}

/// `get_unicode_name`.
pub fn get_unicode_name(code: u32) -> String {
    if code > 0xffff { format!("u{code:X}") } else { format!("uni{code:04X}") }
}

/// The name of a character from `(ice-9 unicode)`, if that is available.
fn char_formal_name(ch: Value) -> Option<String> {
    let proc = crate::scm_var!("ice-9 unicode", "char->formal-name");
    if !proc.is_procedure() {
        return None;
    }
    apply(proc, &[ch]).ok().and_then(Value::as_string)
}

/// `Pango_font`.
pub struct PangoFont {
    config: Rc<FontConfig>,
    pango_description: PangoFontDescription,
    scale: f64,
    physical_font_tab: Value,
}

impl PangoFont {
    /// The font metric for a description, looked up with `config`.
    pub fn make(config: Rc<FontConfig>, description: &PangoFontDescription, output_scale: f64) -> &'static FontMetric {
        // Upstream wonders why this is not 1 / (scale * resolution *
        // output_scale).
        let scale = INCH_TO_BP / (f64::from(PANGO_SCALE) * f64::from(PANGO_RESOLUTION) * output_scale);
        FontMetric::new(Kind::Pango(PangoFont {
            config,
            pango_description: description.clone(),
            scale,
            physical_font_tab: hashtable::make_table(),
        }))
    }

    /// `pango_context_load_font`: the best font for the description, in
    /// the language of the context.
    fn base_font(&self) -> Option<SizedFont> {
        let face = self.config.base_font(&self.config.font_set(&self.pango_description, DEFAULT_LANGUAGE))?;
        Some(SizedFont::new(face, self.pango_description.size).for_style(&self.config, self.pango_description.style))
    }

    /// The face that glyph names and indices refer to.
    pub fn face(&self) -> Option<&'static FontFace> {
        self.base_font().map(|font| font.face)
    }

    pub fn register_font_file(&self, filename: &str, ps_name: &str, face_index: i64) {
        let entry = Value::list(&[Value::str(filename), Value::int(face_index)]);
        hashtable::table_set(self.physical_font_tab, Value::str(ps_name), entry, Mode::Equal);
    }

    pub fn name_to_index(&self, name: &str) -> usize {
        match self.face().map_or(0, |face| face.name_index(name)) {
            0 => GLYPH_INDEX_INVALID,
            idx => idx as usize,
        }
    }

    pub fn get_unscaled_indexed_char_dimensions(&self, signed_idx: usize) -> Box {
        match self.face() {
            Some(face) => face.unscaled_indexed_char_dimensions(signed_idx),
            None => Box::new(Interval::new(0.0, 0.0), Interval::new(0.0, 0.0)),
        }
    }

    pub fn get_scaled_indexed_char_dimensions(&self, signed_idx: usize) -> Box {
        let Some(font) = self.base_font() else { return Box::new(Interval::new(0.0, 0.0), Interval::new(0.0, 0.0)) };
        // An invalid index stands for PANGO_GLYPH_INVALID_INPUT, which
        // Pango measures like the box of an unknown character.
        let ink_rect = match u32::try_from(signed_idx) {
            Ok(glyph) if glyph & PANGO_GLYPH_UNKNOWN_FLAG == 0 => font.glyph_ink_rect(glyph, 0),
            _ => font.glyph_ink_rect(PANGO_GLYPH_UNKNOWN_FLAG, self.approximate_char_width(&font)),
        };
        let mut out = Box::new(
            Interval::new(f64::from(ink_rect.lbearing()), f64::from(ink_rect.rbearing())),
            Interval::new(f64::from(-ink_rect.descent()), f64::from(ink_rect.ascent())),
        );
        out.scale(self.scale);
        out
    }

    pub fn get_glyph_outline_bbox(&self, signed_idx: usize) -> Box {
        match self.face() {
            Some(face) => face.glyph_outline_bbox(signed_idx),
            None => Box::new(Interval::EMPTY, Interval::EMPTY),
        }
    }

    /// What `add_outline_to_skyline` walks; see
    /// [`OpenTypeFont::glyph_outline`](super::open_type_font::OpenTypeFont::glyph_outline).
    /// Like upstream, this looks the glyph up in the best font for the
    /// description, even if the text was set in a fallback font.
    ///
    /// Pango sets the matrix of a synthetic italic as the transform of the
    /// FreeType face, so FreeType shears the outline (but not the glyph
    /// metrics) even though the glyph is loaded unscaled.  Difference
    /// from FreeType: the points are sheared after the outline is taken
    /// apart, which can differ by a unit for the implied points of a
    /// TrueType outline.
    pub fn glyph_outline(&self, signed_idx: usize) -> Option<(Vec<OutlineSegment>, bool)> {
        let font = self.base_font()?;
        let mut segments = font.face.glyph_outline(signed_idx)?;
        if font.slant != 0.0 {
            for segment in &mut segments {
                match segment {
                    OutlineSegment::Line(from, to) => {
                        *from = ft_synthetic_slant(*from);
                        *to = ft_synthetic_slant(*to);
                    }
                    OutlineSegment::Cubic(control) => *control = control.map(ft_synthetic_slant),
                }
            }
        }
        Some((segments, font.face.is_truetype()))
    }

    pub fn physical_font_tab(&self) -> Value {
        self.physical_font_tab
    }

    pub fn description_string(&self) -> String {
        self.pango_description.to_description_string()
    }

    /// `Pango_font::get_glyph_desc`: the entry of a glyph in a
    /// `glyph-string` expression; `#f` if the glyph has to be skipped,
    /// `(#f)` for a glyph that is not drawn.
    fn get_glyph_desc(&self, pgi: &Glyph, scaled_glyph_extent: &Box, file_name: &str, ftface: &FontFace, cid_keyed: &mut bool) -> Value {
        let pg = pgi.glyph;
        let font_format = ftface.font_format();
        let is_ttf = font_format == "TrueType" || font_format == "CFF2";
        let mut has_glyph_names = ftface.has_glyph_names();

        // Zero-width input characters are valid Unicode but have no glyphs.
        if pg == PANGO_GLYPH_EMPTY {
            return Value::list(&[Value::FALSE]);
        }
        if pg & PANGO_GLYPH_UNKNOWN_FLAG != 0 {
            let char_cpp = pg & !PANGO_GLYPH_UNKNOWN_FLAG;
            let ch = char::from_u32(char_cpp).unwrap_or(char::REPLACEMENT_CHARACTER);
            let formal_name = char_formal_name(Value::char(ch)).map_or_else(String::new, |name| format!(" {name}"));
            warn::warning(&format!("no glyph for character '{ch}' (U+{char_cpp:04X}{formal_name}) in font `{file_name}'"), "");
            return Value::FALSE;
        }

        let mut glyph_name = String::new();
        if has_glyph_names {
            match ftface.glyph_name(pg) {
                None => warn::programming_error("FT_Get_Glyph_Name () error: invalid argument", ""),
                // Some fonts have a 'post' table with all names empty,
                // which is valid but of no use.
                Some(name) if name.is_empty() => has_glyph_names = false,
                Some(name) => glyph_name = name,
            }
        }
        if glyph_name.is_empty()
            && is_ttf
            && !has_glyph_names
            && let Some(char_code) = ftface.index_to_charcode_map().get(&pg)
        {
            glyph_name = get_unicode_name(*char_code);
        }
        if glyph_name.is_empty() && has_glyph_names {
            warn::programming_error(
                &format!("Glyph has no name, but font supports glyph naming.\nSkipping glyph U+{pg:04X}, file {file_name}"),
                "",
            );
            return Value::FALSE;
        }
        if glyph_name == ".notdef" && is_ttf {
            glyph_name.clear();
        }
        if glyph_name.is_empty() && is_ttf {
            // Access by glyph index directly.
            glyph_name = get_glyph_index_name(pg);
        }
        let char_id = if glyph_name.is_empty() {
            *cid_keyed = true;
            // The raw CFF is written to the PostScript output, so for a
            // CID-keyed font the glyph index has to be mapped to the CID.
            match ftface.cid_from_glyph_index(pg) {
                Some(cid) => unsigned_value(u64::from(cid)),
                None => {
                    warn::programming_error(
                        &format!("FT_Get_CID_From_Glyph_Index () error: invalid argument\nSkipping glyph U+{pg:04X}, file {file_name}"),
                        "",
                    );
                    return Value::FALSE;
                }
            }
        } else {
            Value::str(&glyph_name)
        };
        Value::list(&[
            Value::real(scaled_glyph_extent.x.right - scaled_glyph_extent.x.left),
            Value::cons(Value::real(scaled_glyph_extent.y.left), Value::real(scaled_glyph_extent.y.right)),
            Value::real(f64::from(pgi.x_offset) * self.scale),
            Value::real(f64::from(-pgi.y_offset) * self.scale),
            unsigned_value(u64::from(pg)),
            char_id,
        ])
    }

    fn scaled_extent(&self, ink_rect: &Rect, logical_rect: &Rect) -> Box {
        let mut b = Box::new(
            Interval::new(f64::from(logical_rect.lbearing()), f64::from(logical_rect.rbearing())),
            Interval::new(f64::from(-ink_rect.descent()), f64::from(ink_rect.ascent())),
        );
        b.scale(self.scale);
        b
    }

    /// `Pango_font::pango_item_string_stencil`: the stencil of a run.
    fn pango_item_string_stencil(&self, me: &FontMetric, glyph_item: &GlyphItem, text: &str) -> Stencil {
        let pgs = &glyph_item.glyphs;
        let font = &glyph_item.font;
        let ftface = font.face;
        let approximate_char_width = glyph_item.approximate_char_width;
        let (ink_rect, logical_rect) = glyph_string_extents(pgs, font, approximate_char_width);
        let string_extent = self.scaled_extent(&ink_rect, &logical_rect);

        let ps_name_str0 = ftface.postscript_name();
        // Normalize the file name.
        let file_name = FileName::new(ftface.file_name()).to_string();

        // The clusters in logical order, each with its number of bytes
        // and of glyphs (pango_glyph_item_iter_*).
        let ltr = glyph_item.level.is_multiple_of(2);
        let num_glyphs = pgs.len() as isize;
        let mut cluster_items: Vec<Value> = Vec::new();
        let mut end_glyph: isize = if ltr { 0 } else { num_glyphs - 1 };
        let mut end_index = 0usize;
        loop {
            let mut glyph_index = end_glyph;
            if (ltr && glyph_index == num_glyphs) || (!ltr && glyph_index < 0) || num_glyphs == 0 {
                break;
            }
            let (start_glyph, start_index) = (end_glyph, end_index);
            let cluster = pgs[glyph_index as usize].log_cluster;
            loop {
                glyph_index += if ltr { 1 } else { -1 };
                if glyph_index == num_glyphs || glyph_index < 0 {
                    end_index = glyph_item.length;
                    break;
                }
                if pgs[glyph_index as usize].log_cluster > cluster {
                    end_index = pgs[glyph_index as usize].log_cluster;
                    break;
                }
            }
            end_glyph = glyph_index;
            let num_bytes = end_index.abs_diff(start_index);
            let mut cluster_glyphs = end_glyph.abs_diff(start_glyph);
            // An empty glyph is assumed to come from exactly one input
            // character.
            if cluster_glyphs == 1 && pgs[start_glyph as usize].glyph == PANGO_GLYPH_EMPTY {
                cluster_glyphs = 0;
            }
            cluster_items.push(Value::cons(Value::int(num_bytes as i64), Value::int(cluster_glyphs as i64)));
        }
        let mut clusters = Value::list(&cluster_items);

        let mut glyph_exprs: Vec<Value> = Vec::new();
        let mut cid_keyed = false;
        for g in pgs {
            let (ink_sub_rect, logical_sub_rect) = glyph_string_extents(std::slice::from_ref(g), font, approximate_char_width);
            let b_sub = self.scaled_extent(&ink_sub_rect, &logical_sub_rect);
            let glyph_desc = self.get_glyph_desc(g, &b_sub, &file_name, ftface, &mut cid_keyed);
            if glyph_desc.is_false() {
                // With a glyph skipped, the text, the glyph list and the
                // cluster list no longer correspond: give up on
                // copy-and-paste support for PDFs.
                clusters = Value::FALSE;
                continue;
            }
            if glyph_desc.as_pair().is_some_and(|p| p.car().is_false()) {
                // For empty glyphs the cluster list is already adjusted.
                continue;
            }
            glyph_exprs.push(glyph_desc);
        }
        if glyph_exprs.is_empty() {
            return Stencil::new(string_extent, Value::NIL);
        }

        let size = f64::from(font.described_size) / f64::from(PANGO_SCALE);
        if ps_name_str0.is_empty() {
            warn::warning(&format!("no PostScript font name for font `{file_name}'"), "");
        }
        let mut ps_name = String::new();
        if ps_name_str0.is_empty() && !file_name.is_empty() && (file_name.contains(".otf") || file_name.contains(".cff")) {
            // UGH: kludge a PS name for OTF/CFF fonts.
            let idx = file_name.find(".otf").or_else(|| file_name.find(".cff")).unwrap_or(file_name.len());
            let mut name = &file_name[..idx];
            if let Some(slash_idx) = name.rfind('/') {
                name = &name[slash_idx + 1..];
            }
            let mut chars = name.chars();
            let initial: String = chars.next().map(|c| c.to_ascii_uppercase()).into_iter().collect();
            ps_name = initial + &chars.as_str().to_ascii_lowercase();
        } else if !ps_name_str0.is_empty() {
            ps_name = ps_name_str0;
        }

        if !ps_name.is_empty() {
            let face_index = i64::from(ftface.face_index());
            self.register_font_file(&file_name, &ps_name, face_index);
            let substr = &text[glyph_item.offset..glyph_item.offset + glyph_item.length];
            // See `glyph-string` in output-ps.scm for the arguments.
            let expr = Value::list(&[
                sym!("glyph-string"),
                me.value(),
                Value::str(&ps_name),
                Value::real(size),
                Value::bool(cid_keyed),
                Value::list(&glyph_exprs),
                Value::str(&file_name),
                Value::int(face_index),
                Value::str(substr),
                clusters,
            ]);
            return Stencil::new(string_extent, expr);
        }
        warn::warning("FreeType face has no PostScript font name", "");
        Stencil::default()
    }

    /// Itemises and shapes a text set in the font `base`, which is the
    /// best font for `description`; the runs are in logical order.
    /// Without `measure_unknown`, characters no font has take no space.
    fn shape_text(
        &self,
        description: &PangoFontDescription,
        base: SizedFont,
        text: &str,
        fallback: bool,
        features: &[rustybuzz::Feature],
        measure_unknown: bool,
    ) -> Vec<GlyphItem> {
        let small_caps = description.variant == PANGO_VARIANT_SMALL_CAPS;
        let levels = pango_itemize::embedding_levels(text);
        // The itemiser loads a font set for the language of each run.
        let mut font_sets: Vec<(&'static str, Rc<FontSet>, Option<&'static FontFace>)> = Vec::new();
        let get_font = |wc: char, language: &'static str| -> (Option<SizedFont>, usize) {
            if !fallback {
                return (Some(base), 0);
            }
            let at = font_sets.iter().position(|(l, ..)| *l == language).unwrap_or_else(|| {
                let set = self.config.font_set(description, language);
                let first = self.config.base_font(&set);
                font_sets.push((language, set, first));
                font_sets.len() - 1
            });
            let (_, set, first) = &font_sets[at];
            let face = self.config.font_for_char(set, wc);
            let found = face.map_or(base, |face| SizedFont { face, ..base }.for_style(&self.config, description.style));
            // Positions in the font set are only told apart as "the
            // first font" and "a fallback font".
            let is_first = match (face, first) {
                (Some(face), Some(first)) => std::ptr::eq(face, *first),
                (face, _) => face.is_none(),
            };
            let position = if is_first { 0 } else { 1 };
            (Some(found), position)
        };
        let items = pango_itemize::itemize(text, &levels, get_font);

        let mut runs: Vec<GlyphItem> = Vec::new();
        for item in &items {
            let font = item.font.unwrap_or(base);
            // Small capitals in a font without the feature are made of
            // capitals at a smaller size.
            let pieces = if small_caps && !font.face.has_gsub_feature(b"smcp") {
                split_item_for_variant(text, item, font)
            } else {
                vec![(item.offset, item.length, font, false)]
            };
            for (offset, length, font, uppercase) in pieces {
                let shape_item = ShapeItem { offset, length, level: item.level, script: item.script, language: item.language };
                let approximate_char_width = if measure_unknown { self.approximate_char_width(&font) } else { 0 };
                let glyphs = shape(text, &shape_item, &font, features, uppercase, approximate_char_width);
                runs.push(GlyphItem { offset, length, level: item.level, font, glyphs, approximate_char_width });
            }
        }
        runs
    }

    /// `approximate_char_width` of a font's metrics: the average advance
    /// of the characters of a sample text laid out in the font, with
    /// the usual fallback for characters it lacks.  Pango takes the
    /// sample of the locale's language; this is always the English one.
    fn approximate_char_width(&self, font: &SizedFont) -> i32 {
        // pango_language_get_sample_string for English in Pango 1.58
        // ("The quick brown fox ..." is only the one of the C locale).
        const SAMPLE: &str = "The wizard quickly jinxed the gnomes before they vaporized.";
        let key = (Rc::as_ptr(&self.config) as usize, font.face.file_name().to_owned(), font.face.face_index(), font.hb_scale);
        if let Some(width) = APPROXIMATE_CHAR_WIDTHS.with(|m| m.borrow().get(&key).copied()) {
            return width;
        }
        // Unknown characters of the sample must not ask for the metrics
        // being computed.
        let runs = self.shape_text(&font.describe(&self.config), *font, SAMPLE, true, &[], false);
        let width: i32 = runs.iter().flat_map(|run| run.glyphs.iter()).map(|g| g.width).sum();
        let width = width / SAMPLE.len() as i32;
        APPROXIMATE_CHAR_WIDTHS.with(|m| m.borrow_mut().insert(key, width));
        width
    }

    /// What a `PangoLayout` does with the text: itemise it, shape the
    /// items, and put the runs in visual order.
    fn layout_runs(&self, text: &str, music_string: bool, features_str: &str) -> Vec<GlyphItem> {
        let Some(base) = self.base_font() else {
            if !text.is_empty() {
                warn::warning(&format!("cannot find a font for `{}'", self.description_string()), "");
            }
            return Vec::new();
        };
        let mut features: Vec<rustybuzz::Feature> = Vec::new();
        if self.pango_description.variant == PANGO_VARIANT_SMALL_CAPS
            && let Ok(feature) = rustybuzz::Feature::from_str("smcp=1")
        {
            features.push(feature);
        }
        // The font-features property: a comma-separated list in the
        // syntax of hb_feature_from_string.  Pango applies each feature
        // to the whole text, whatever range it names.
        for part in features_str.split(',').filter(|p| !p.is_empty()) {
            if let Ok(mut feature) = rustybuzz::Feature::from_str(part) {
                feature.start = 0;
                feature.end = u32::MAX;
                features.push(feature);
            }
        }
        // For music fonts, falling back to text fonts is surprising.
        let runs = self.shape_text(&self.pango_description, base, text, !music_string, &features, true);
        let levels: Vec<u8> = runs.iter().map(|r| r.level).collect();
        let order = pango_itemize::visual_order(&levels);
        let mut slots: Vec<Option<GlyphItem>> = runs.into_iter().map(Some).collect();
        order.into_iter().filter_map(|i| slots[i].take()).collect()
    }

    /// `Pango_font::text_stencil`.
    pub fn text_stencil(&self, me: &FontMetric, text: &str, music_string: bool, features_str: &str) -> R<Stencil> {
        let mut dest = Stencil::default();
        let mut last_x = 0.0;
        // The text is one line: it has no line breaks when it gets here.
        for item in self.layout_runs(text, music_string, features_str) {
            let mut item_stencil = self.pango_item_string_stencil(me, &item, text);
            item_stencil.translate_axis(last_x, Axis::X)?;
            last_x = item_stencil.extent(Axis::X).right;
            dest.add_stencil(&item_stencil);
        }
        if !dest.expr().is_nil() && (!music_string || !program_option::MUSIC_STRINGS_TO_PATHS.with(std::cell::Cell::get)) {
            // Encapsulate to allow a short-cut for backends that also use
            // Pango for rendering.
            let exp = Value::list(&[sym!("utf-8-string"), Value::str(&self.description_string()), Value::str(text), dest.expr()]);
            dest = Stencil::new(dest.extent_box(), exp);
        }
        Ok(dest)
    }
}

/// `split_item_for_variant` and `apply_font_scale` for small capitals:
/// the pieces of an item as `(offset, length, font, uppercase)`.  Runs
/// of lower case letters are set in capitals of a smaller size.
fn split_item_for_variant(text: &str, item: &Item<SizedFont>, font: SizedFont) -> Vec<(usize, usize, SizedFont, bool)> {
    let is_lower = |c: char| c.general_category() == GeneralCategory::LowercaseLetter;
    let face = font.face.face();
    // The ratio of x-height to capital height, if the font tells.
    let scale = match (face.x_height(), face.capital_height()) {
        (Some(x_height), Some(cap_height)) if x_height != 0 && cap_height != 0 => {
            f64::from(font.em_scale(i32::from(x_height))) / f64::from(font.em_scale(i32::from(cap_height)))
        }
        _ => 0.8,
    };
    let small_font = SizedFont { slant: font.slant, ..SizedFont::new(font.face, (scale * f64::from(font.described_size)) as i32) };
    let end = item.offset + item.length;
    let chars: Vec<(usize, char)> = text[item.offset..end].char_indices().map(|(i, c)| (item.offset + i, c)).collect();
    let mut pieces = Vec::new();
    let mut i = 0;
    let position = |i: usize| chars.get(i).map_or(end, |c| c.0);
    while i < chars.len() {
        let start = i;
        while i < chars.len() && (consider_as_space(chars[i].1) || is_lower(chars[i].1)) {
            i += 1;
        }
        if start < i {
            pieces.push((position(start), position(i) - position(start), small_font, true));
        }
        let start = i;
        while i < chars.len() && (consider_as_space(chars[i].1) || !is_lower(chars[i].1)) {
            i += 1;
        }
        if start < i {
            pieces.push((position(start), position(i) - position(start), font, false));
        }
    }
    pieces
}

pub(crate) fn init() {
    prim!("ly:pango-font?", 1, 0, false, |a| Ok(Value::bool(a[0].downcast::<FontMetric>().is_some_and(|fm| fm.as_pango().is_some()))));
    prim!("ly:pango-font-physical-fonts", 1, 0, false, |a| {
        let Some(pf) = a[0].downcast::<FontMetric>().and_then(FontMetric::as_pango) else { return Ok(Value::NIL) };
        let table = hashtable::as_table(pf.physical_font_tab()).expect("hash table");
        // ly_hash2alist
        let mut alist = Value::NIL;
        for (key, value) in table.entries() {
            alist = Value::cons(Value::cons(key, value), alist);
        }
        Ok(alist)
    });
}
