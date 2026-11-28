//! Font descriptions: `PangoFontDescription` and its string forms (Pango
//! 1.58, pango/fonts.c), and `tweak_pango_description`
//! (lily/pango-select.cc).

use lilytub_scheme::{Value, sym, write_string};

use crate::general::chain_assoc_get;
use crate::warn;

/// `PANGO_SCALE`: Pango units per point (or per device unit).
pub const PANGO_SCALE: i32 = 1024;

pub const PANGO_STYLE_NORMAL: i32 = 0;
pub const PANGO_STYLE_OBLIQUE: i32 = 1;
pub const PANGO_STYLE_ITALIC: i32 = 2;

pub const PANGO_VARIANT_NORMAL: i32 = 0;
pub const PANGO_VARIANT_SMALL_CAPS: i32 = 1;
pub const PANGO_VARIANT_ALL_SMALL_CAPS: i32 = 2;
pub const PANGO_VARIANT_PETITE_CAPS: i32 = 3;
pub const PANGO_VARIANT_ALL_PETITE_CAPS: i32 = 4;
pub const PANGO_VARIANT_UNICASE: i32 = 5;
pub const PANGO_VARIANT_TITLE_CAPS: i32 = 6;

pub const PANGO_WEIGHT_THIN: i32 = 100;
pub const PANGO_WEIGHT_ULTRALIGHT: i32 = 200;
pub const PANGO_WEIGHT_LIGHT: i32 = 300;
pub const PANGO_WEIGHT_SEMILIGHT: i32 = 350;
pub const PANGO_WEIGHT_BOOK: i32 = 380;
pub const PANGO_WEIGHT_NORMAL: i32 = 400;
pub const PANGO_WEIGHT_MEDIUM: i32 = 500;
pub const PANGO_WEIGHT_SEMIBOLD: i32 = 600;
pub const PANGO_WEIGHT_BOLD: i32 = 700;
pub const PANGO_WEIGHT_ULTRABOLD: i32 = 800;
pub const PANGO_WEIGHT_HEAVY: i32 = 900;
pub const PANGO_WEIGHT_ULTRAHEAVY: i32 = 1000;

/// Widths are in per mille of the normal width; the `PangoStretch`
/// values of older Pango versions map to these.
pub const PANGO_WIDTH_ULTRA_CONDENSED: i32 = 500;
pub const PANGO_WIDTH_EXTRA_CONDENSED: i32 = 625;
pub const PANGO_WIDTH_CONDENSED: i32 = 750;
pub const PANGO_WIDTH_SEMI_CONDENSED: i32 = 875;
pub const PANGO_WIDTH_NORMAL: i32 = 1000;
pub const PANGO_WIDTH_SEMI_EXPANDED: i32 = 1125;
pub const PANGO_WIDTH_EXPANDED: i32 = 1250;
pub const PANGO_WIDTH_EXTRA_EXPANDED: i32 = 1500;
pub const PANGO_WIDTH_ULTRA_EXPANDED: i32 = 2000;

pub const PANGO_GRAVITY_SOUTH: i32 = 0;
pub const PANGO_GRAVITY_EAST: i32 = 1;
pub const PANGO_GRAVITY_NORTH: i32 = 2;
pub const PANGO_GRAVITY_WEST: i32 = 3;

pub const PANGO_FONT_COLOR_FORBIDDEN: i32 = 0;
pub const PANGO_FONT_COLOR_REQUIRED: i32 = 1;
pub const PANGO_FONT_COLOR_DONT_CARE: i32 = 2;

pub const PANGO_FONT_MASK_FAMILY: u32 = 1 << 0;
pub const PANGO_FONT_MASK_STYLE: u32 = 1 << 1;
pub const PANGO_FONT_MASK_VARIANT: u32 = 1 << 2;
pub const PANGO_FONT_MASK_WEIGHT: u32 = 1 << 3;
pub const PANGO_FONT_MASK_WIDTH: u32 = 1 << 4;
pub const PANGO_FONT_MASK_SIZE: u32 = 1 << 5;
pub const PANGO_FONT_MASK_GRAVITY: u32 = 1 << 6;
pub const PANGO_FONT_MASK_VARIATIONS: u32 = 1 << 7;
pub const PANGO_FONT_MASK_FEATURES: u32 = 1 << 8;
pub const PANGO_FONT_MASK_COLOR: u32 = 1 << 9;

/// What a font should be like: family, style and size.
#[derive(Clone, Debug, PartialEq)]
pub struct PangoFontDescription {
    pub family_name: Option<String>,
    pub style: i32,
    pub variant: i32,
    pub weight: i32,
    pub width: i32,
    pub gravity: i32,
    pub color: i32,
    pub variations: Option<String>,
    pub features: Option<String>,
    pub mask: u32,
    pub size_is_absolute: bool,
    /// In Pango units.
    pub size: i32,
}

impl Default for PangoFontDescription {
    fn default() -> PangoFontDescription {
        PangoFontDescription::new()
    }
}

type FieldMap = [(i32, &'static str)];

const STYLE_MAP: &FieldMap =
    &[(PANGO_STYLE_NORMAL, ""), (PANGO_STYLE_NORMAL, "Roman"), (PANGO_STYLE_OBLIQUE, "Oblique"), (PANGO_STYLE_ITALIC, "Italic")];

const VARIANT_MAP: &FieldMap = &[
    (PANGO_VARIANT_NORMAL, ""),
    (PANGO_VARIANT_SMALL_CAPS, "Small-Caps"),
    (PANGO_VARIANT_ALL_SMALL_CAPS, "All-Small-Caps"),
    (PANGO_VARIANT_PETITE_CAPS, "Petite-Caps"),
    (PANGO_VARIANT_ALL_PETITE_CAPS, "All-Petite-Caps"),
    (PANGO_VARIANT_UNICASE, "Unicase"),
    (PANGO_VARIANT_TITLE_CAPS, "Title-Caps"),
];

const WEIGHT_MAP: &FieldMap = &[
    (PANGO_WEIGHT_THIN, "Thin"),
    (PANGO_WEIGHT_ULTRALIGHT, "Ultra-Light"),
    (PANGO_WEIGHT_ULTRALIGHT, "Extra-Light"),
    (PANGO_WEIGHT_LIGHT, "Light"),
    (PANGO_WEIGHT_SEMILIGHT, "Semi-Light"),
    (PANGO_WEIGHT_SEMILIGHT, "Demi-Light"),
    (PANGO_WEIGHT_BOOK, "Book"),
    (PANGO_WEIGHT_NORMAL, ""),
    (PANGO_WEIGHT_NORMAL, "Regular"),
    (PANGO_WEIGHT_MEDIUM, "Medium"),
    (PANGO_WEIGHT_SEMIBOLD, "Semi-Bold"),
    (PANGO_WEIGHT_SEMIBOLD, "Demi-Bold"),
    (PANGO_WEIGHT_BOLD, "Bold"),
    (PANGO_WEIGHT_ULTRABOLD, "Ultra-Bold"),
    (PANGO_WEIGHT_ULTRABOLD, "Extra-Bold"),
    (PANGO_WEIGHT_HEAVY, "Heavy"),
    (PANGO_WEIGHT_HEAVY, "Black"),
    (PANGO_WEIGHT_ULTRAHEAVY, "Ultra-Heavy"),
    (PANGO_WEIGHT_ULTRAHEAVY, "Extra-Heavy"),
    (PANGO_WEIGHT_ULTRAHEAVY, "Ultra-Black"),
    (PANGO_WEIGHT_ULTRAHEAVY, "Extra-Black"),
];

const WIDTH_MAP: &FieldMap = &[
    (PANGO_WIDTH_ULTRA_CONDENSED, "Ultra-Condensed"),
    (PANGO_WIDTH_EXTRA_CONDENSED, "Extra-Condensed"),
    (PANGO_WIDTH_CONDENSED, "Condensed"),
    (PANGO_WIDTH_SEMI_CONDENSED, "Semi-Condensed"),
    (PANGO_WIDTH_NORMAL, ""),
    (PANGO_WIDTH_SEMI_EXPANDED, "Semi-Expanded"),
    (PANGO_WIDTH_EXPANDED, "Expanded"),
    (PANGO_WIDTH_EXTRA_EXPANDED, "Extra-Expanded"),
    (PANGO_WIDTH_ULTRA_EXPANDED, "Ultra-Expanded"),
];

const GRAVITY_MAP: &FieldMap = &[
    (PANGO_GRAVITY_SOUTH, "Not-Rotated"),
    (PANGO_GRAVITY_SOUTH, "South"),
    (PANGO_GRAVITY_NORTH, "Upside-Down"),
    (PANGO_GRAVITY_NORTH, "North"),
    (PANGO_GRAVITY_EAST, "Rotated-Left"),
    (PANGO_GRAVITY_EAST, "East"),
    (PANGO_GRAVITY_WEST, "Rotated-Right"),
    (PANGO_GRAVITY_WEST, "West"),
];

const COLOR_MAP: &FieldMap = &[(PANGO_FONT_COLOR_REQUIRED, "With-Color"), (PANGO_FONT_COLOR_FORBIDDEN, "Without-Color")];

/// `g_ascii_isspace`.
fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0c | b'\r')
}

/// Whether the word `s2` is the style name `s1`, ignoring case and the
/// hyphens of `s1`.
fn field_matches(s1: &str, s2: &[u8]) -> bool {
    let s1 = s1.as_bytes();
    let (mut i, mut j) = (0, 0);
    while j < s2.len() && i < s1.len() {
        let c1 = s1[i].to_ascii_lowercase();
        let c2 = s2[j].to_ascii_lowercase();
        if c1 != c2 {
            if c1 == b'-' {
                i += 1;
                continue;
            }
            return false;
        }
        i += 1;
        j += 1;
    }
    j == s2.len() && i == s1.len()
}

fn parse_int(word: &[u8]) -> Option<i32> {
    let text = std::str::from_utf8(word).ok()?;
    let digits = text.strip_prefix('+').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<i32>().ok()
}

fn find_field(what: &str, map: &FieldMap, word: &[u8]) -> Option<i32> {
    let mut word = word;
    let mut had_prefix = false;
    if word.len() > what.len() && word.starts_with(what.as_bytes()) && word[what.len()] == b'=' {
        word = &word[what.len() + 1..];
        had_prefix = true;
    }
    for (value, name) in map {
        if !name.is_empty() && field_matches(name, word) {
            return Some(*value);
        }
    }
    if had_prefix { parse_int(word) } else { None }
}

/// The last word of `s[..last]`: its start and length.  Words end at
/// white space and at the characters in `stop`.
fn getword(s: &[u8], mut last: usize, stop: &[u8]) -> (usize, usize) {
    while last > 0 && is_space(s[last - 1]) {
        last -= 1;
    }
    let mut result = last;
    while result > 0 && !is_space(s[result - 1]) && !stop.contains(&s[result - 1]) {
        result -= 1;
    }
    (result, last - result)
}

/// The length of the longest prefix `g_ascii_strtod` reads as a decimal
/// number, and its value.
fn strtod_prefix(word: &[u8]) -> Option<(usize, f64)> {
    let mut i = 0;
    if i < word.len() && (word[i] == b'+' || word[i] == b'-') {
        i += 1;
    }
    let digits_start = i;
    while i < word.len() && word[i].is_ascii_digit() {
        i += 1;
    }
    let mut digits = i - digits_start;
    if i < word.len() && word[i] == b'.' {
        let mut j = i + 1;
        while j < word.len() && word[j].is_ascii_digit() {
            j += 1;
        }
        digits += j - i - 1;
        if digits > 0 {
            i = j;
        }
    }
    if digits == 0 {
        return None;
    }
    if i < word.len() && (word[i] == b'e' || word[i] == b'E') {
        let mut j = i + 1;
        if j < word.len() && (word[j] == b'+' || word[j] == b'-') {
            j += 1;
        }
        let exponent_start = j;
        while j < word.len() && word[j].is_ascii_digit() {
            j += 1;
        }
        if j > exponent_start {
            i = j;
        }
    }
    let value = std::str::from_utf8(&word[..i]).ok()?.parse::<f64>().ok()?;
    Some((i, value))
}

/// A size in points, or in device units with the suffix `px`: the size
/// in Pango units and whether it is absolute.
fn parse_size(word: &[u8]) -> Option<(i32, bool)> {
    let (end, size) = strtod_prefix(word)?;
    let is_absolute = &word[end..] == b"px";
    if (end == word.len() || is_absolute) && (0.0..=1_000_000.0).contains(&size) {
        return Some(((size * f64::from(PANGO_SCALE) + 0.5) as i32, is_absolute));
    }
    None
}

fn append_field(out: &mut String, what: &str, map: &FieldMap, val: i32) {
    for (value, name) in map {
        if *value != val {
            continue;
        }
        if !name.is_empty() {
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
            out.push_str(name);
        }
        return;
    }
    if !out.is_empty() && !out.ends_with(' ') {
        out.push(' ');
    }
    out.push_str(&format!("{what}={val}"));
}

/// `g_ascii_format_nearest_multiple`: the shortest decimal that rounds
/// to the same multiple of `factor` as `value`.
fn format_nearest_multiple(value: f64, factor: f64) -> String {
    let value = (value / factor).round() * factor;
    let eps = 0.5 * factor;
    let lo = value - eps;
    let hi = value + eps;
    if lo.floor() != hi.floor() {
        return format!("{}", value.round() as i32);
    }
    let buf1 = format!("{lo:.8}");
    let buf2 = format!("{hi:.8}");
    let i = buf1.bytes().zip(buf2.bytes()).position(|(a, b)| a != b).unwrap_or(buf1.len());
    let dot = buf1.find('.').unwrap_or(0);
    format!("{value:.*}", i.saturating_sub(dot))
}

impl PangoFontDescription {
    /// `pango_font_description_new`.
    pub fn new() -> PangoFontDescription {
        PangoFontDescription {
            family_name: None,
            style: PANGO_STYLE_NORMAL,
            variant: PANGO_VARIANT_NORMAL,
            weight: PANGO_WEIGHT_NORMAL,
            width: PANGO_WIDTH_NORMAL,
            gravity: PANGO_GRAVITY_SOUTH,
            color: PANGO_FONT_COLOR_DONT_CARE,
            variations: None,
            features: None,
            mask: 0,
            size_is_absolute: false,
            size: 0,
        }
    }

    pub fn set_family(&mut self, family: &str) {
        self.family_name = Some(family.to_owned());
        self.mask |= PANGO_FONT_MASK_FAMILY;
    }

    pub fn set_style(&mut self, style: i32) {
        self.style = style;
        self.mask |= PANGO_FONT_MASK_STYLE;
    }

    pub fn set_variant(&mut self, variant: i32) {
        self.variant = variant;
        self.mask |= PANGO_FONT_MASK_VARIANT;
    }

    pub fn set_weight(&mut self, weight: i32) {
        self.weight = weight;
        self.mask |= PANGO_FONT_MASK_WEIGHT;
    }

    /// `pango_font_description_set_stretch`, with the width the stretch
    /// value stands for.
    pub fn set_width(&mut self, width: i32) {
        self.width = width;
        self.mask |= PANGO_FONT_MASK_WIDTH;
    }

    /// Sets the size in Pango units (1/1024 point).
    pub fn set_size(&mut self, size: i32) {
        self.size = size;
        self.size_is_absolute = false;
        self.mask |= PANGO_FONT_MASK_SIZE;
    }

    /// Sets a style field from a word such as "Bold"; false if the word
    /// names no style.
    fn find_field_any(&mut self, word: &[u8], apply: bool) -> bool {
        if field_matches("Normal", word) {
            return true;
        }
        let fields: [(&str, &FieldMap, u32); 6] = [
            ("weight", WEIGHT_MAP, PANGO_FONT_MASK_WEIGHT),
            ("style", STYLE_MAP, PANGO_FONT_MASK_STYLE),
            ("width", WIDTH_MAP, PANGO_FONT_MASK_WIDTH),
            ("variant", VARIANT_MAP, PANGO_FONT_MASK_VARIANT),
            ("gravity", GRAVITY_MAP, PANGO_FONT_MASK_GRAVITY),
            ("color", COLOR_MAP, PANGO_FONT_MASK_COLOR),
        ];
        for (what, map, mask) in fields {
            if let Some(value) = find_field(what, map, word) {
                if apply {
                    match what {
                        "weight" => self.weight = value,
                        "style" => self.style = value,
                        "width" => self.width = value,
                        "variant" => self.variant = value,
                        "gravity" => self.gravity = value,
                        _ => self.color = value,
                    }
                    self.mask |= mask;
                }
                return true;
            }
        }
        false
    }

    /// `pango_font_description_from_string`: parses
    /// `[FAMILY-LIST] [STYLE-OPTIONS] [SIZE] [VARIATIONS] [FEATURES]`.
    pub fn from_string(text: &str) -> PangoFontDescription {
        let mut desc = PangoFontDescription::new();
        desc.mask = PANGO_FONT_MASK_STYLE | PANGO_FONT_MASK_WEIGHT | PANGO_FONT_MASK_VARIANT | PANGO_FONT_MASK_WIDTH;
        let s = text.as_bytes();
        let mut last = s.len();
        let tail = |p: usize, len: usize| String::from_utf8_lossy(&s[p + 1..p + len]).into_owned();

        // Variations or features at the end of the string, in either order.
        let (p, wordlen) = getword(s, last, b"");
        if wordlen != 0 {
            if s[p] == b'#' {
                desc.features = Some(tail(p, wordlen));
                desc.mask |= PANGO_FONT_MASK_FEATURES;
                last = p;
            } else if s[p] == b'@' {
                desc.variations = Some(tail(p, wordlen));
                desc.mask |= PANGO_FONT_MASK_VARIATIONS;
                last = p;
            }
        }
        let (p, wordlen) = getword(s, last, b",");
        if wordlen != 0 {
            if desc.mask & PANGO_FONT_MASK_FEATURES == 0 && s[p] == b'#' {
                desc.features = Some(tail(p, wordlen));
                desc.mask |= PANGO_FONT_MASK_FEATURES;
                last = p;
            } else if desc.mask & PANGO_FONT_MASK_VARIATIONS == 0 && s[p] == b'@' {
                desc.variations = Some(tail(p, wordlen));
                desc.mask |= PANGO_FONT_MASK_VARIATIONS;
                last = p;
            }
        }

        let (p, wordlen) = getword(s, last, b",");
        if wordlen != 0
            && let Some((size, is_absolute)) = parse_size(&s[p..p + wordlen])
        {
            desc.size = size;
            desc.size_is_absolute = is_absolute;
            desc.mask |= PANGO_FONT_MASK_SIZE;
            last = p;
        }

        let (mut p, mut wordlen) = getword(s, last, b",");
        while wordlen != 0 {
            if !desc.find_field_any(&s[p..p + wordlen], true) {
                break;
            }
            last = p;
            (p, wordlen) = getword(s, last, b",");
        }

        // The remainder is the family list.  Trim a trailing comma and
        // white space around it.
        let mut start = 0;
        while last > start && is_space(s[last - 1]) {
            last -= 1;
        }
        if last > start && s[last - 1] == b',' {
            last -= 1;
        }
        while last > start && is_space(s[last - 1]) {
            last -= 1;
        }
        while last > start && is_space(s[start]) {
            start += 1;
        }
        if start != last {
            let families: Vec<String> = String::from_utf8_lossy(&s[start..last])
                .split(',')
                .map(|f| f.trim_matches(|c: char| c.is_ascii() && is_space(c as u8)).to_owned())
                .collect();
            desc.family_name = Some(families.join(","));
            desc.mask |= PANGO_FONT_MASK_FAMILY;
        }
        desc
    }

    /// `pango_font_description_to_string`.
    pub fn to_description_string(&self) -> String {
        let mut result = String::new();
        if let Some(family) = &self.family_name
            && self.mask & PANGO_FONT_MASK_FAMILY != 0
        {
            result.push_str(family);
            // A trailing comma is needed if the family name ends in a
            // style word, or in a number when nothing else follows it.
            let bytes = family.as_bytes();
            let (p, wordlen) = getword(bytes, bytes.len(), b",");
            let word = &bytes[p..p + wordlen];
            if wordlen != 0
                && (self.clone().find_field_any(word, false)
                    || (parse_size(word).is_some()
                        && self.weight == PANGO_WEIGHT_NORMAL
                        && self.style == PANGO_STYLE_NORMAL
                        && self.width == PANGO_WIDTH_NORMAL
                        && self.variant == PANGO_VARIANT_NORMAL
                        && self.mask & (PANGO_FONT_MASK_GRAVITY | PANGO_FONT_MASK_SIZE) == 0))
            {
                result.push(',');
            }
        }
        append_field(&mut result, "weight", WEIGHT_MAP, self.weight);
        append_field(&mut result, "style", STYLE_MAP, self.style);
        append_field(&mut result, "width", WIDTH_MAP, self.width);
        append_field(&mut result, "variant", VARIANT_MAP, self.variant);
        if self.mask & PANGO_FONT_MASK_GRAVITY != 0 {
            append_field(&mut result, "gravity", GRAVITY_MAP, self.gravity);
        }
        if self.mask & PANGO_FONT_MASK_COLOR != 0 {
            append_field(&mut result, "color", COLOR_MAP, self.color);
        }
        if result.is_empty() {
            result.push_str("Normal");
        }
        if self.mask & PANGO_FONT_MASK_SIZE != 0 {
            result.push(' ');
            result.push_str(&format_nearest_multiple(f64::from(self.size) / f64::from(PANGO_SCALE), 1.0 / f64::from(PANGO_SCALE)));
            if self.size_is_absolute {
                result.push_str("px");
            }
        }
        // Pango normalises variations and features containing spaces
        // through HarfBuzz; they are copied as they are here.
        if let Some(variations) = &self.variations
            && self.mask & PANGO_FONT_MASK_VARIATIONS != 0
            && !variations.is_empty()
        {
            result.push_str(" @");
            result.push_str(variations);
        }
        if let Some(features) = &self.features
            && self.mask & PANGO_FONT_MASK_FEATURES != 0
            && !features.is_empty()
        {
            result.push_str(" #");
            result.push_str(features);
        }
        result
    }

    /// `pango_font_description_to_filename`.
    pub fn to_filename(&self) -> String {
        self.to_description_string()
            .chars()
            .map(|c| {
                if !c.is_ascii() {
                    c
                } else if !"-+_.".contains(c) && !c.is_ascii_alphanumeric() {
                    '_'
                } else {
                    c.to_ascii_lowercase()
                }
            })
            .collect()
    }

    /// The family names, in order of preference.
    pub fn families(&self) -> Vec<String> {
        self.family_name.as_deref().map_or_else(Vec::new, |f| f.split(',').map(str::to_owned).collect())
    }
}

/// `tweak_pango_description`: applies the font properties `font-variant`,
/// `font-shape`, `font-series` and `font-stretch` of an alist chain.
pub fn tweak_pango_description(description: &mut PangoFontDescription, chain: Value) {
    let variant = chain_assoc_get(sym!("font-variant"), chain, Value::FALSE);
    let mut pvariant = PANGO_VARIANT_NORMAL;
    if variant == sym!("normal") {
        pvariant = PANGO_VARIANT_NORMAL;
    } else if variant == sym!("small-caps") {
        pvariant = PANGO_VARIANT_SMALL_CAPS;
    } else if variant.is_symbol() {
        warn::warning(&format!("unknown font-variant value {}; allowed values are normal and small-caps", write_string(variant)), "");
    }
    description.set_variant(pvariant);

    let style = chain_assoc_get(sym!("font-shape"), chain, Value::FALSE);
    let mut pstyle = PANGO_STYLE_NORMAL;
    if style == sym!("upright") {
        pstyle = PANGO_STYLE_NORMAL;
    } else if style == sym!("italic") {
        pstyle = PANGO_STYLE_ITALIC;
    } else if style == sym!("oblique") || style == sym!("slanted") {
        pstyle = PANGO_STYLE_OBLIQUE;
    } else if style.is_symbol() {
        warn::warning(&format!("unknown font-shape value {}; allowed values are italic, oblique and upright", write_string(style)), "");
    }
    description.set_style(pstyle);

    let weight = chain_assoc_get(sym!("font-series"), chain, Value::FALSE);
    let weights: [(&[&str], i32); 12] = [
        (&["thin"], PANGO_WEIGHT_THIN),
        (&["ultralight", "extralight"], PANGO_WEIGHT_ULTRALIGHT),
        (&["light"], PANGO_WEIGHT_LIGHT),
        (&["semilight", "demilight"], PANGO_WEIGHT_SEMILIGHT),
        (&["book"], PANGO_WEIGHT_BOOK),
        (&["normal", "regular"], PANGO_WEIGHT_NORMAL),
        (&["medium"], PANGO_WEIGHT_MEDIUM),
        (&["semibold", "demibold"], PANGO_WEIGHT_SEMIBOLD),
        (&["bold"], PANGO_WEIGHT_BOLD),
        (&["ultrabold", "extrabold"], PANGO_WEIGHT_ULTRABOLD),
        (&["heavy", "black"], PANGO_WEIGHT_HEAVY),
        (&["ultraheavy", "ultrablack", "extrablack"], PANGO_WEIGHT_ULTRAHEAVY),
    ];
    let mut pw = PANGO_WEIGHT_NORMAL;
    let weight_name = weight.symbol_name();
    match weights.iter().find(|(names, _)| weight_name.is_some_and(|n| names.contains(&n))) {
        Some((_, value)) => pw = *value,
        None if weight.is_symbol() => warn::warning(
            &format!(
                "unknown font-series value {}; allowed values are thin, \
                 ultralight (or extralight), light, semilight (or demilight), book, \
                 normal (or regular), medium, semibold (or demibold), bold, \
                 ultrabold (or extrabold), heavy (or black), and \
                 ultraheavy (or ultrablack or extrablack)",
                write_string(weight)
            ),
            "",
        ),
        None => {}
    }
    description.set_weight(pw);

    let stretch = chain_assoc_get(sym!("font-stretch"), chain, Value::FALSE);
    let stretches: [(&str, i32); 9] = [
        ("ultra-condensed", PANGO_WIDTH_ULTRA_CONDENSED),
        ("extra-condensed", PANGO_WIDTH_EXTRA_CONDENSED),
        ("condensed", PANGO_WIDTH_CONDENSED),
        ("semi-condensed", PANGO_WIDTH_SEMI_CONDENSED),
        ("normal", PANGO_WIDTH_NORMAL),
        ("semi-expanded", PANGO_WIDTH_SEMI_EXPANDED),
        ("expanded", PANGO_WIDTH_EXPANDED),
        ("extra-expanded", PANGO_WIDTH_EXTRA_EXPANDED),
        ("ultra-expanded", PANGO_WIDTH_ULTRA_EXPANDED),
    ];
    let mut pstretch = PANGO_WIDTH_NORMAL;
    let stretch_name = stretch.symbol_name();
    match stretches.iter().find(|(name, _)| stretch_name == Some(*name)) {
        Some((_, value)) => pstretch = *value,
        None if stretch.is_symbol() => warn::warning(
            &format!(
                "unknown font-stretch value {}; allowed values are ultra-condensed, \
                 extra-condensed, condensed, semi-condensed, normal, semi-expanded, \
                 extra-expanded and ultra-expanded",
                write_string(stretch)
            ),
            "",
        ),
        None => {}
    }
    description.set_width(pstretch);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(text: &str) -> String {
        PangoFontDescription::from_string(text).to_description_string()
    }

    #[test]
    fn parsing_and_printing() {
        assert_eq!(round_trip("C059 Bold Italic 12"), "C059 Bold Italic 12");
        assert_eq!(round_trip("  C059 ,  TeX Gyre Schola , "), "C059,TeX Gyre Schola");
        assert_eq!(round_trip("nimbus sans semibold condensed small-caps 9.5"), "nimbus sans Semi-Bold Condensed Small-Caps 9.5");
        assert_eq!(round_trip("C059 weight=650 width=930"), "C059 weight=650 width=930");
        assert_eq!(round_trip("C059 12px"), "C059 12px");
        assert_eq!(round_trip("Sans Regular Roman Normal"), "Sans");
        assert_eq!(round_trip(""), "Normal");
        assert_eq!(round_trip("Bold"), "Bold");
        assert_eq!(round_trip("Cantarell Italic Light 15 @wght=200 #tnum=1"), "Cantarell Light Italic 15 @wght=200 #tnum=1");
        // A family ending in a style word or a number keeps its comma.
        let mut desc = PangoFontDescription::new();
        desc.set_family("Foo Bold");
        assert_eq!(desc.to_description_string(), "Foo Bold,");
        desc.set_family("Foo 12");
        assert_eq!(desc.to_description_string(), "Foo 12,");
        desc.set_size(12 * PANGO_SCALE);
        assert_eq!(desc.to_description_string(), "Foo 12 12");
        assert_eq!(desc.to_filename(), "foo_12_12");
    }

    #[test]
    fn sizes() {
        let mut desc = PangoFontDescription::new();
        desc.set_family("X");
        for (size, text) in [(3959, "X 3.866"), (1024, "X 1"), (1536, "X 1.5"), (11264, "X 11"), (1, "X 0.001"), (1025, "X 1.001")] {
            desc.set_size(size);
            assert_eq!(desc.to_description_string(), text);
        }
        assert_eq!(PangoFontDescription::from_string("X 3.866").size, 3959);
        assert_eq!(PangoFontDescription::from_string("X 1e1").size, 10240);
    }
}
