//! Splitting text into runs of one script, direction and font: a port of
//! Pango 1.58's itemiser (pango/itemize.c, pango/pango-script.c) as far
//! as LilyPond can reach it.
//!
//! The itemisation rule: a new item starts where the script changes
//! (characters without a script of their own, such as spaces and
//! punctuation, join the surrounding script; paired brackets take the
//! script of their opening partner), where the bidirectional embedding
//! level changes, and where the font changes.  The font of a character
//! is the first font of the font set that has a glyph for it; spaces,
//! control and format characters never change the font, and trailing
//! spaces of an item in a fallback font move to a following item in the
//! main font.
//!
//! Not ported: the special treatment of emoji sequences (Pango puts them
//! in items of their own with an emoji font), and vertical text.

use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};
use unicode_script::{Script, UnicodeScript};

/// A run of text to shape with one font.
#[derive(Clone, Debug)]
pub struct Item<F> {
    /// Byte offset in the text.
    pub offset: usize,
    /// Length in bytes.
    pub length: usize,
    pub num_chars: usize,
    /// Bidirectional embedding level; odd for right-to-left text.
    pub level: u8,
    pub script: Script,
    pub language: &'static str,
    pub font: Option<F>,
}

/// `consider_as_space`: characters that must not influence the choice of
/// the font.
pub fn consider_as_space(wc: char) -> bool {
    let code = wc as u32;
    match wc.general_category() {
        GeneralCategory::Control | GeneralCategory::Surrogate | GeneralCategory::LineSeparator | GeneralCategory::ParagraphSeparator => {
            true
        }
        // The format characters of the Arabic block are visible.
        GeneralCategory::Format => !((0x600..=0x6ff).contains(&code) || code == 0x70f || code == 0x8e2),
        // OGHAM SPACE MARK has ink.
        GeneralCategory::SpaceSeparator => code != 0x1680,
        _ => (0xfe00..=0xfe0f).contains(&code) || (0xe0100..=0xe01ef).contains(&code),
    }
}

const PAIRED_CHARS: [u32; 116] = [
    0x0028, 0x0029, 0x003c, 0x003e, 0x005b, 0x005d, 0x007b, 0x007d, 0x00ab, 0x00bb, 0x0f3a, 0x0f3b, 0x0f3c, 0x0f3d, 0x169b, 0x169c, 0x2018,
    0x2019, 0x201c, 0x201d, 0x2039, 0x203a, 0x2045, 0x2046, 0x207d, 0x207e, 0x208d, 0x208e, 0x27e6, 0x27e7, 0x27e8, 0x27e9, 0x27ea, 0x27eb,
    0x27ec, 0x27ed, 0x27ee, 0x27ef, 0x2983, 0x2984, 0x2985, 0x2986, 0x2987, 0x2988, 0x2989, 0x298a, 0x298b, 0x298c, 0x298d, 0x298e, 0x298f,
    0x2990, 0x2991, 0x2992, 0x2993, 0x2994, 0x2995, 0x2996, 0x2997, 0x2998, 0x29fc, 0x29fd, 0x2e02, 0x2e03, 0x2e04, 0x2e05, 0x2e09, 0x2e0a,
    0x2e0c, 0x2e0d, 0x2e1c, 0x2e1d, 0x2e20, 0x2e21, 0x2e22, 0x2e23, 0x2e24, 0x2e25, 0x2e26, 0x2e27, 0x2e28, 0x2e29, 0x3008, 0x3009, 0x300a,
    0x300b, 0x300c, 0x300d, 0x300e, 0x300f, 0x3010, 0x3011, 0x3014, 0x3015, 0x3016, 0x3017, 0x3018, 0x3019, 0x301a, 0x301b, 0xfe59, 0xfe5a,
    0xfe5b, 0xfe5c, 0xfe5d, 0xfe5e, 0xff08, 0xff09, 0xff3b, 0xff3d, 0xff5b, 0xff5d, 0xff5f, 0xff60, 0xff62, 0xff63,
];

fn get_pair_index(ch: char) -> Option<usize> {
    PAIRED_CHARS.binary_search(&(ch as u32)).ok()
}

fn is_cluster_extender(ch: char) -> bool {
    let code = ch as u32;
    matches!(ch.general_category(), GeneralCategory::SpacingMark | GeneralCategory::EnclosingMark | GeneralCategory::NonspacingMark)
        || (0x200c..=0x200d).contains(&code)
        || (0xff9e..=0xff9f).contains(&code)
        || (0x1f3fb..=0x1f3ff).contains(&code)
        || (0xe0020..=0xe007f).contains(&code)
}

/// `REAL_SCRIPT`: a script that characters cannot merely inherit.
fn real_script(script: Script) -> bool {
    !matches!(script, Script::Common | Script::Inherited | Script::Unknown)
}

const PAREN_STACK_DEPTH: usize = 128;

/// `pango_script_iter_next` applied to a whole text: the ranges of equal
/// script as `(start, end, script)`.
pub fn script_runs(text: &str) -> Vec<(usize, usize, Script)> {
    let mut runs = Vec::new();
    let mut paren_stack: Vec<(usize, Script)> = Vec::new();
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        // `start_sp` and the stack height play the roles of upstream's
        // stack pointers, which point at the top entry.
        let mut start_sp = paren_stack.len();
        let mut script_code = Script::Common;
        let script_start = chars[i].0;
        while i < chars.len() {
            let ch = chars[i].1;
            let mut sc = ch.script();
            let pair_index = if sc != Script::Common { None } else { get_pair_index(ch) };
            // Paired characters: an opening one is pushed on the stack; a
            // closing one takes the script of its partner, and whatever
            // was opened after the partner is forgotten.
            if let Some(pair_index) = pair_index {
                if pair_index & 1 == 0 {
                    if paren_stack.len() >= PAREN_STACK_DEPTH {
                        // A full stack is emptied: deeply nested pairs
                        // are not worth the trouble.
                        paren_stack.clear();
                    }
                    paren_stack.push((pair_index, script_code));
                } else if !paren_stack.is_empty() {
                    let pi = pair_index & !1;
                    while paren_stack.last().is_some_and(|top| top.0 != pi) {
                        paren_stack.pop();
                    }
                    start_sp = start_sp.min(paren_stack.len());
                    if let Some(top) = paren_stack.last() {
                        sc = top.1;
                    }
                }
            }
            let same_script = !real_script(script_code) || !real_script(sc) || script_code == sc || is_cluster_extender(ch);
            if !same_script {
                break;
            }
            if !real_script(script_code) && real_script(sc) {
                script_code = sc;
                // Opening characters pushed before the script was known
                // get it now.
                for entry in paren_stack.iter_mut().skip(start_sp) {
                    entry.1 = script_code;
                }
                start_sp = paren_stack.len();
            }
            if pair_index.is_some_and(|p| p & 1 == 1) && !paren_stack.is_empty() {
                paren_stack.pop();
                start_sp = start_sp.min(paren_stack.len());
            }
            i += 1;
        }
        let script_end = chars.get(i).map_or(text.len(), |c| c.0);
        runs.push((script_start, script_end, script_code));
    }
    runs
}

/// `pango_script_get_sample_language`, for the scripts that have one.
fn sample_language(script: Script) -> Option<&'static str> {
    Some(match script {
        Script::Arabic => "ar",
        Script::Armenian => "hy",
        Script::Bengali => "bn",
        Script::Cherokee => "chr",
        Script::Coptic => "cop",
        Script::Cyrillic => "ru",
        Script::Devanagari => "hi",
        Script::Ethiopic => "am",
        Script::Georgian => "ka",
        Script::Greek => "el",
        Script::Gujarati => "gu",
        Script::Gurmukhi => "pa",
        Script::Hangul => "ko",
        Script::Hebrew => "he",
        Script::Hiragana | Script::Katakana => "ja",
        Script::Kannada => "kn",
        Script::Khmer => "km",
        Script::Lao => "lo",
        Script::Latin => "en",
        Script::Malayalam => "ml",
        Script::Mongolian => "mn",
        Script::Myanmar => "my",
        Script::Oriya => "or",
        Script::Sinhala => "si",
        Script::Syriac => "syr",
        Script::Tamil => "ta",
        Script::Telugu => "te",
        Script::Thaana => "dv",
        Script::Thai => "th",
        Script::Tibetan => "bo",
        Script::Canadian_Aboriginal => "iu",
        Script::Tagalog => "tl",
        Script::Hanunoo => "hnn",
        Script::Buhid => "bku",
        Script::Tagbanwa => "tbw",
        Script::Ugaritic => "uga",
        Script::Buginese => "bug",
        Script::Syloti_Nagri => "syl",
        Script::Old_Persian => "peo",
        Script::Nko => "nqo",
        _ => return None,
    })
}

/// `compute_derived_language` for the language upstream hardwires
/// (`en_US`): English is written in Latin script only, so other scripts
/// get their sample language.
pub fn derived_language(script: Script) -> &'static str {
    if !real_script(script) || script == Script::Latin {
        return "en-us";
    }
    // A tag that should not be in use anywhere keeps the language from
    // influencing anything.
    sample_language(script).unwrap_or("xx")
}

/// The embedding levels of the bytes of a paragraph.  As in a
/// `PangoLayout`, the base direction is that of the first strong
/// character, left-to-right if there is none.
pub fn embedding_levels(text: &str) -> Vec<u8> {
    // No right-to-left character comes before the Hebrew block.
    if text.chars().all(|c| (c as u32) < 0x590) {
        return vec![0; text.len()];
    }
    let info = unicode_bidi::ParagraphBidiInfo::new(text, None);
    info.reordered_levels(0..text.len()).into_iter().map(|level| level.number()).collect()
}

/// The visual order of runs with the given levels (rule L2 of the
/// Unicode bidirectional algorithm, as `pango_layout_line_reorder`).
pub fn visual_order(levels: &[u8]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..levels.len()).collect();
    let Some(&max) = levels.iter().max() else { return order };
    let Some(lowest_odd) = levels.iter().copied().filter(|l| l % 2 == 1).min() else { return order };
    for level in (lowest_odd..=max).rev() {
        let mut i = 0;
        while i < order.len() {
            if levels[order[i]] >= level {
                let start = i;
                while i < order.len() && levels[order[i]] >= level {
                    i += 1;
                }
                order[start..i].reverse();
            } else {
                i += 1;
            }
        }
    }
    order
}

struct ItemizeState<'a, F> {
    text: &'a str,
    result: Vec<Item<F>>,
    /// Index of the item under construction; none at the start of a run.
    item: Option<usize>,
    first_space: Option<usize>,
    font_position: usize,
    level: u8,
    script: Script,
}

impl<F: Clone + PartialEq> ItemizeState<'_, F> {
    /// `itemize_state_fill_font`: gives the font to the items at the end
    /// that have none yet.
    fn fill_font(&mut self, font: &Option<F>) {
        for item in self.result.iter_mut().rev() {
            if item.font.is_some() {
                break;
            }
            if font.is_some() {
                item.font = font.clone();
            }
        }
    }

    /// `itemize_state_add_character`.
    fn add_character(&mut self, font: Option<F>, font_position: usize, force_break: bool, pos: usize, is_space: bool) {
        let first_space = self.first_space;
        let mut n_spaces = 0;
        let mut pos = pos;
        let (mut font, mut font_position) = (font, font_position);
        if is_space {
            if self.first_space.is_none() {
                self.first_space = Some(pos);
            }
        } else {
            self.first_space = None;
        }
        if let Some(current) = self.item {
            let item_font = self.result[current].font.clone();
            if item_font.is_none() && font.is_some() {
                self.fill_font(&font);
                self.font_position = font_position;
            } else if item_font.is_some() && font.is_none() {
                font = item_font;
                font_position = self.font_position;
            }
            if !force_break && self.result[current].font == font {
                self.result[current].num_chars += 1;
                return;
            }
            // The font changes.  If the item ends in spaces (but is not
            // only spaces) and the new font is less of a fallback, the
            // spaces go to the new item.
            if let Some(first_space) = first_space
                && self.result[current].offset < first_space
                && font_position < self.font_position
            {
                n_spaces = self.text[first_space..pos].chars().count();
                self.result[current].num_chars -= n_spaces;
                pos = first_space;
            }
            self.result[current].length = pos - self.result[current].offset;
        }
        self.result.push(Item {
            offset: pos,
            length: 0,
            num_chars: n_spaces + 1,
            level: self.level,
            script: self.script,
            language: derived_language(self.script),
            font,
        });
        self.item = Some(self.result.len() - 1);
        self.font_position = font_position;
    }
}

/// `pango_itemize_with_font`.  `get_font` returns the font for a
/// character in text of a language (from the font set for it) and its
/// position in the font set (0 for the first font).
pub fn itemize<F: Clone + PartialEq>(
    text: &str,
    levels: &[u8],
    mut get_font: impl FnMut(char, &'static str) -> (Option<F>, usize),
) -> Vec<Item<F>> {
    const LINE_SEPARATOR: char = '\u{2028}';
    let scripts = script_runs(text);
    let mut state =
        ItemizeState { text, result: Vec::new(), item: None, first_space: None, font_position: 0xffff, level: 0, script: Script::Common };
    let mut run_start = 0;
    let mut script_index = 0;
    while run_start < text.len() {
        while scripts[script_index].1 <= run_start {
            script_index += 1;
        }
        let level = levels[run_start];
        let embedding_end = (run_start..text.len()).find(|i| levels[*i] != level).unwrap_or(text.len());
        let run_end = embedding_end.min(scripts[script_index].1);
        state.level = level;
        state.script = scripts[script_index].2;
        let language = derived_language(state.script);

        // itemize_state_process_run
        let mut last_was_forced_break = false;
        for (at, wc) in text[run_start..run_end].char_indices() {
            let p = run_start + at;
            let is_forced_break = wc == '\t' || wc == LINE_SEPARATOR;
            let is_space = consider_as_space(wc);
            let (font, font_position) = if is_space { (None, 0xffff) } else { get_font(wc, language) };
            state.add_character(font, font_position, is_forced_break || last_was_forced_break, p, is_space);
            last_was_forced_break = is_forced_break;
        }
        if let Some(current) = state.item {
            state.result[current].length = run_end - state.result[current].offset;
            if state.result[current].font.is_none() {
                let (font, _) = get_font(' ', language);
                state.fill_font(&font);
            }
        }
        state.item = None;
        run_start = run_end;
    }
    state.result
}

/// HarfBuzz's `is_default_ignorable`: characters that are shaped as
/// invisible glyphs.
pub fn is_default_ignorable(ch: char) -> bool {
    let c = ch as u32;
    match c >> 16 {
        0 => match c >> 8 {
            0x00 => c == 0x00ad,
            0x03 => c == 0x034f,
            0x06 => c == 0x061c,
            0x17 => (0x17b4..=0x17b5).contains(&c),
            0x18 => (0x180b..=0x180f).contains(&c),
            0x20 => (0x200b..=0x200f).contains(&c) || (0x202a..=0x202e).contains(&c) || (0x2060..=0x206f).contains(&c),
            0xfe => (0xfe00..=0xfe0f).contains(&c) || c == 0xfeff,
            0xff => (0xfff0..=0xfff8).contains(&c),
            _ => false,
        },
        0x01 => (0x1d173..=0x1d17a).contains(&c),
        0x0e => (0xe0000..=0xe0fff).contains(&c),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs(text: &str) -> Vec<(&str, Script)> {
        script_runs(text).into_iter().map(|(start, end, script)| (&text[start..end], script)).collect()
    }

    #[test]
    fn scripts() {
        assert_eq!(runs("a©b Привет"), [("a©b ", Script::Latin), ("Привет", Script::Cyrillic)]);
        assert_eq!(runs("12 αβ"), [("12 αβ", Script::Greek)]);
        // A closing bracket takes the script of its opening partner.
        assert_eq!(runs("a (б) в"), [("a (", Script::Latin), ("б", Script::Cyrillic), (") ", Script::Latin), ("в", Script::Cyrillic)]);
        assert_eq!(runs(" . "), [(" . ", Script::Common)]);
        assert_eq!(runs(""), []);
    }

    #[test]
    fn items() {
        // Fonts: 0 for Latin letters, 1 for everything else.
        let font = |c: char, _: &str| if c.is_ascii() { (Some(0), 0) } else { (Some(1), 1) };
        let text = "ab ж cd";
        let pieces: Vec<(&str, Option<i32>)> =
            itemize(text, &vec![0; text.len()], font).into_iter().map(|i| (&text[i.offset..i.offset + i.length], i.font)).collect();
        // The space after the Cyrillic letter belongs to its script run.
        assert_eq!(pieces, [("ab ", Some(0)), ("ж ", Some(1)), ("cd", Some(0))]);
        // Within one script, spaces after a fallback font move to the
        // main font that follows.
        let font = |c: char, _: &str| if c == 'x' { (Some(1), 1) } else { (Some(0), 0) };
        let text = "ax b";
        let pieces: Vec<(&str, Option<i32>)> =
            itemize(text, &vec![0; text.len()], font).into_iter().map(|i| (&text[i.offset..i.offset + i.length], i.font)).collect();
        assert_eq!(pieces, [("a", Some(0)), ("x", Some(1)), (" b", Some(0))]);
    }

    #[test]
    fn directions() {
        assert_eq!(embedding_levels("abc"), [0, 0, 0]);
        let levels = embedding_levels("ab אב cd");
        assert_eq!(levels, [0, 0, 0, 1, 1, 1, 1, 0, 0, 0]);
        assert_eq!(visual_order(&[0, 1, 1, 0]), [0, 2, 1, 3]);
        assert_eq!(visual_order(&[1, 2, 1]), [2, 1, 0]);
        assert_eq!(visual_order(&[0, 0]), [0, 1]);
    }
}
