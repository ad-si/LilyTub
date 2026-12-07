//! Finding fonts (lily/font-config.cc and the Fontconfig calls in
//! lily/all-font-metrics.cc), with `fontdb` in the place of Fontconfig.
//!
//! What is kept of Fontconfig's behaviour:
//!
//! * LilyPond's own configuration files are read (the `<alias>` and
//!   `<dir>` elements); the system's default configuration, which
//!   upstream loads between them, is replaced by `fontdb`'s knowledge of
//!   the system font directories and by the rules of Fontconfig's stock
//!   configuration that alias metric-compatible families
//!   (`30-metric-aliases.conf`), that pick generic families
//!   (`40-nonlatin.conf`, `45-latin.conf`, `48-guessfamily.conf`,
//!   `49-sansserif.conf`) and the lists those stand for
//!   (`60-generic.conf`, `60-latin.conf`,
//!   `65-fonts-persian.conf`, `65-nonlatin.conf`, `69-unifont.conf`), as
//!   installed with the reference Fontconfig.  The configuration for the
//!   Emmentaler fonts has none of these.
//! * Faces have the generic families Fontconfig gives them: by the lists
//!   compiled into it (`fc_generic_data`), the words in their names, and
//!   the lists of the generic families' aliases.
//! * Family names compare without regard to case and blanks.
//! * Among the faces of a family the closest slant wins, then the
//!   closest weight, then the closest width, then the newest font
//!   version, as in `FcFontMatch`.
//! * Faces are sorted as by `FcFontSort`: by the strongly bound
//!   families, then by whether they have the generic family of the
//!   request, then by whether they cover the languages of the request
//!   (that of the text and that of the locale, as Fontconfig works it out
//!   from its orthographies, `fc_lang_data`), then by the weakly bound
//!   families, whether they are symbol fonts, slant, weight, width,
//!   whether they are decorative, whether they are system fonts, and font
//!   version.  As in `FcFontSetSort`, only the first face to cover each
//!   language keeps its language score in the end; the others come after
//!   the faces that cover none.  Fonts of families that were not asked
//!   for and tie on all that come in an order that is deterministic but
//!   not Fontconfig's (whose `qsort` makes it depend on all fonts).
//! * A character missing in the best font is taken from the first font,
//!   in that order but for the very first, that has it (Pango's font set
//!   is the best match followed by the sorted fonts from the second on).
//!
//! System fonts are only scanned when a request cannot be answered from
//! LilyPond's own font directory.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::face::{self, FontFace};
use super::fc_aliases::STOCK_ALIASES;
use super::fc_generic_data::GENERIC_FAMILY_CLASSES;
use super::fc_lang_data::{EXCLUSIVE_LANGUAGES, ORTHOGRAPHIES, Orthography};
use super::font_cache::FontCache;
use super::pango_description::{
    PANGO_STYLE_ITALIC, PANGO_STYLE_NORMAL, PANGO_STYLE_OBLIQUE, PANGO_WEIGHT_NORMAL, PANGO_WIDTH_NORMAL, PangoFontDescription,
};
use crate::{program_option, warn};

/// Whether the generic families (`serif`, `sans`, `monospace`) stand for
/// LilyPond's own text fonts rather than for the system's fonts that
/// Fontconfig's stock configuration prefers.  A page that shows the SVG
/// output draws the generic families with LilyPond's own fonts, so the
/// text must be measured with them too.  Always so in WebAssembly, which
/// has no system fonts.
static OWN_GENERIC_FAMILIES: AtomicBool = AtomicBool::new(cfg!(target_family = "wasm"));

/// Makes the generic families stand for LilyPond's own text fonts: C059,
/// Nimbus Sans and Nimbus Mono PS.  System fonts still provide the
/// characters those lack.  Takes effect for the fonts looked up after.
pub fn use_own_generic_families() {
    OWN_GENERIC_FAMILIES.store(true, Ordering::Relaxed);
}

fn own_generic_families() -> bool {
    OWN_GENERIC_FAMILIES.load(Ordering::Relaxed)
}

/// An `<alias>` element: families to put before (`prefer`), right after
/// (`accept`) and at the very end (`default`) of the family list of a
/// request that names `family`, bound strongly or (by default) weakly.
#[derive(Debug, Default)]
struct Alias {
    family: String,
    strong: bool,
    prefer: Vec<String>,
    accept: Vec<String>,
    default: Vec<String>,
}

struct FaceEntry {
    id: fontdb::ID,
    file_name: String,
    index: u32,
    /// Normalised with [`normalize_family`].
    families: Vec<String>,
    display_families: Vec<String>,
    /// `face_style`; found out when first needed.
    style: OnceCell<FaceStyle>,
    /// Fontconfig's `fontversion` (the 'head' table's font revision);
    /// found out when first needed.
    font_version: Cell<Option<u32>>,
    /// The orthographies the face covers, if the font cache knows them.
    languages: OnceCell<Vec<String>>,
    /// Otherwise whether it covers each of `ORTHOGRAPHIES`, found out
    /// for each when first needed (empty until then).
    coverage: RefCell<Vec<Option<bool>>>,
    /// The face's generic families (`FC_GENERIC_FAMILY`), bit `v` for
    /// the value `v`; found out when first needed.
    generic_families: OnceCell<u16>,
    /// `face_traits`; found out when first needed.
    traits: OnceCell<u8>,
    /// Whether it is an application font (LilyPond's own fonts and those
    /// added with `ly:font-config-add-...`), which Pango gives a better
    /// `FC_ORDER` than system fonts.
    app: bool,
}

/// The slant, weight and width Fontconfig gives a face (`FC_SLANT`,
/// `FC_WEIGHT`, `FC_WIDTH`), see [`face_style`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct FaceStyle {
    pub slant: f64,
    pub weight: f64,
    pub width: f64,
}

/// `face_traits`: the face is a symbol font (`FC_SYMBOL`).
const TRAIT_SYMBOL: u8 = 1;
/// `face_traits`: the face is decorative (`FC_DECORATIVE`).
const TRAIT_DECORATIVE: u8 = 2;

/// The language Fontconfig adds, weakly bound, to every pattern
/// (`FcConfigSubstitute` with `FcGetDefaultLangs`): that of the locale,
/// which for the reference is `en_US`.
const LOCALE_LANGUAGE: &str = "en";

/// The score of a face for a font set: the values `FcCompare` adds up
/// per priority that matter for the patterns LilyPond's requests become,
/// in the order of the priorities.  The font version comes after these
/// (see `order_group`).
#[derive(Clone, Copy)]
struct Score {
    family_strong: usize,
    generic: u8,
    /// `FcCompareLang` over the languages of the request, as
    /// `FcCompareValueList` weighs them: 1000 per step of difference and
    /// 100 per position in the list; `FcFontSetSort` raises it to
    /// [`DEMOTED_LANGUAGE`] for most faces.
    language: u32,
    family_weak: usize,
    symbol: u8,
    slant: f64,
    weight: f64,
    width: f64,
    decorative: u8,
    order: u8,
}

/// The language score `FcFontSetSort` gives faces that do not satisfy a
/// language of the request first.
const DEMOTED_LANGUAGE: u32 = 10000;

impl Score {
    fn cmp(&self, other: &Score) -> std::cmp::Ordering {
        (self.family_strong, self.generic, self.language, self.family_weak, self.symbol)
            .cmp(&(other.family_strong, other.generic, other.language, other.family_weak, other.symbol))
            .then(self.slant.total_cmp(&other.slant))
            .then(self.weight.total_cmp(&other.weight))
            .then(self.width.total_cmp(&other.width))
            .then((self.decorative, self.order).cmp(&(other.decorative, other.order)))
    }
}

/// A file name as Fontconfig keeps it: on Windows with `/` for `\`
/// (`FcConvertDosPath`), so names compare and print the same everywhere.
fn fc_file_name(name: &str) -> String {
    if cfg!(windows) { name.replace('\\', "/") } else { name.to_owned() }
}

/// The fonts matching a request, best first (a `PangoFontset`); the
/// order is worked out as far as it is needed.
pub struct FontSet {
    families: Vec<String>,
    /// Whether each family is bound strongly.
    strong: Vec<bool>,
    /// The generic family of the request (`FC_GENERIC_FAMILY`), if any.
    generic: Option<u8>,
    /// The language of the text (Pango's `FC_LANG`); empty for none.
    language: &'static str,
    slant: f64,
    weight: f64,
    width: f64,
    base: OnceCell<Option<&'static FontFace>>,
    for_char: RefCell<HashMap<char, Option<&'static FontFace>>>,
    /// The order of the faces for each list of faces it was asked about
    /// (the lists are replaced, not changed, when fonts are added).
    orders: RefCell<Vec<Rc<FaceOrder>>>,
}

/// Faces in the order of `FcFontSort` for a font set: sorted by score,
/// and within groups of equal score (`group_ends`) by font version for
/// the `resolved` groups.  Before the languages are settled (not
/// `demoted`), this is also the order of `FcFontMatch`.
struct FaceOrder {
    faces: Rc<Vec<FaceEntry>>,
    demoted: bool,
    /// The rank of faces of none of the requested families.
    unrelated_rank: usize,
    /// The rank of each face's family in the request.
    ranks: Vec<usize>,
    order: RefCell<Vec<usize>>,
    group_ends: Vec<usize>,
    resolved: RefCell<Vec<bool>>,
}

/// The replacement of an `FcConfig`.
pub struct FontConfig {
    emmentaler: bool,
    conf_files: Vec<String>,
    aliases: Vec<Alias>,
    font_dirs: RefCell<Vec<String>>,
    font_files: RefCell<Vec<String>>,
    db: RefCell<Option<fontdb::Database>>,
    system_loaded: Cell<bool>,
    legacy_names_loaded: Cell<bool>,
    faces: RefCell<Rc<Vec<FaceEntry>>>,
    cache: RefCell<FontCache>,
    fontsets: RefCell<HashMap<String, Rc<FontSet>>>,
    /// The generic families the scan rules give the faces of a family
    /// (normalised), bit `v` for the value `v`; worked out when first
    /// needed.
    alias_generic_families: OnceCell<HashMap<String, u16>>,
}

impl FontSet {
    /// The languages of the request: that of the text, bound strongly,
    /// and that of the locale.
    fn languages(&self) -> Vec<&'static str> {
        if self.language.is_empty() { vec![LOCALE_LANGUAGE] } else { vec![self.language, LOCALE_LANGUAGE] }
    }
}

// ---- configuration files ----------------------------------------------------------

#[derive(Debug, Default)]
struct Element {
    name: String,
    attributes: Vec<(String, String)>,
    children: Vec<Element>,
    text: String,
}

impl Element {
    fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.name == name)
    }
    fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }
    fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
    fn families(&self) -> Vec<String> {
        self.children_named("family").map(|f| f.text.trim().to_owned()).collect()
    }
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Parses the subset of XML that Fontconfig files use: elements with
/// attributes and text; comments, processing instructions and the
/// document type are skipped.
fn parse_xml(text: &str) -> Option<Element> {
    let mut stack: Vec<Element> = vec![Element::default()];
    let mut rest = text;
    while !rest.is_empty() {
        let Some(open) = rest.find('<') else { break };
        stack.last_mut()?.text.push_str(&unescape(&rest[..open]));
        rest = &rest[open..];
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = &after[after.find("-->")? + 3..];
        } else if rest.starts_with("<?") || rest.starts_with("<!") {
            rest = &rest[rest.find('>')? + 1..];
        } else if let Some(after) = rest.strip_prefix("</") {
            rest = &after[after.find('>')? + 1..];
            let done = stack.pop()?;
            stack.last_mut()?.children.push(done);
        } else {
            let end = rest.find('>')?;
            let mut tag = &rest[1..end];
            let self_closing = tag.ends_with('/');
            if self_closing {
                tag = &tag[..tag.len() - 1];
            }
            let name_end = tag.find(char::is_whitespace).unwrap_or(tag.len());
            let mut element = Element { name: tag[..name_end].to_owned(), ..Element::default() };
            let mut attributes = tag[name_end..].trim_start();
            while let Some(eq) = attributes.find('=') {
                let name = attributes[..eq].trim().to_owned();
                let value = attributes[eq + 1..].trim_start();
                let quote = value.chars().next()?;
                let close = value[1..].find(quote)? + 1;
                element.attributes.push((name, unescape(&value[1..close])));
                attributes = value[close + 1..].trim_start();
            }
            rest = &rest[end + 1..];
            if self_closing {
                stack.last_mut()?.children.push(element);
            } else {
                stack.push(element);
            }
        }
    }
    let mut root = stack.pop()?;
    if !stack.is_empty() || root.children.is_empty() {
        return None;
    }
    Some(root.children.remove(0))
}

/// The lists Fontconfig's stock configuration prefers for the generic
/// families, as installed with the reference Fontconfig: those of
/// `60-latin.conf`, `65-nonlatin.conf` and `69-unifont.conf` (each put
/// before the generic family), then those `65-fonts-persian.conf`
/// accepts (put after it); and those of `60-generic.conf` for emoji and
/// math.
fn generic_family_preferences(generic: &str) -> &'static [&'static str] {
    match generic {
        "serif" => &[
            "Noto Serif",
            "DejaVu Serif",
            "Times New Roman",
            "Thorndale AMT",
            "Luxi Serif",
            "Nimbus Roman No9 L",
            "Nimbus Roman",
            "Times",
            "Artsounk",
            "BPG UTF8 M",
            "Kinnari",
            "Norasi",
            "Frank Ruehl",
            "Dror",
            "JG LaoTimes",
            "Saysettha Unicode",
            "Pigiarniq",
            "B Davat",
            "B Compset",
            "Kacst-Qr",
            "Urdu Nastaliq Unicode",
            "Raghindi",
            "Mukti Narrow",
            "malayalam",
            "Sampige",
            "padmaa",
            "Hapax Berbère",
            "MS Mincho",
            "SimSun",
            "PMingLiu",
            "WenQuanYi Zen Hei",
            "WenQuanYi Bitmap Song",
            "AR PL ShanHeiSun Uni",
            "AR PL New Sung",
            "ZYSong18030",
            "HanyiSong",
            "Hiragino Mincho ProN",
            "Songti SC",
            "Songti TC",
            "SimSong",
            "MgOpen Canonica",
            "Sazanami Mincho",
            "IPAMonaMincho",
            "IPAMincho",
            "Kochi Mincho",
            "AR PL SungtiL GB",
            "AR PL Mingti2L Big5",
            "AR PL Zenkai Uni",
            "ＭＳ 明朝",
            "ZYSong18030",
            "NanumMyeongjo",
            "UnBatang",
            "Baekmuk Batang",
            "AppleMyungjo",
            "KacstQura",
            "Frank Ruehl CLM",
            "Lohit Bengali",
            "Lohit Gujarati",
            "Lohit Hindi",
            "Lohit Marathi",
            "Lohit Maithili",
            "Lohit Kashmiri",
            "Lohit Konkani",
            "Lohit Nepali",
            "Lohit Sindhi",
            "Lohit Punjabi",
            "Lohit Tamil",
            "Rachana",
            "Lohit Malayalam",
            "Lohit Kannada",
            "Lohit Telugu",
            "Lohit Oriya",
            "LKLUG",
            "FreeSerif",
            "Code2000",
            "Code2001",
            "Nazli",
            "Lotoos",
            "Mitra",
            "Ferdosi",
            "Badr",
            "Zar",
        ],
        "sans-serif" | "sansserif" | "sans" => &[
            "Noto Sans",
            "DejaVu Sans",
            "Verdana",
            "Arial",
            "Albany AMT",
            "Luxi Sans",
            "Nimbus Sans L",
            "Nimbus Sans",
            "Helvetica",
            "Lucida Sans Unicode",
            "BPG Glaho International",
            "Tahoma",
            "Nachlieli",
            "Lucida Sans Unicode",
            "Yudit Unicode",
            "Kerkis",
            "ArmNet Helvetica",
            "Artsounk",
            "BPG UTF8 M",
            "Waree",
            "Loma",
            "Garuda",
            "Umpush",
            "Saysettha Unicode",
            "JG Lao Old Arial",
            "GF Zemen Unicode",
            "Pigiarniq",
            "B Davat",
            "B Compset",
            "Kacst-Qr",
            "Urdu Nastaliq Unicode",
            "Raghindi",
            "Mukti Narrow",
            "malayalam",
            "Sampige",
            "padmaa",
            "Hapax Berbère",
            "MS Gothic",
            "UmePlus P Gothic",
            "Microsoft YaHei",
            "Microsoft JhengHei",
            "WenQuanYi Zen Hei",
            "WenQuanYi Bitmap Song",
            "AR PL ShanHeiSun Uni",
            "AR PL New Sung",
            "Hiragino Sans",
            "PingFang SC",
            "PingFang TC",
            "PingFang HK",
            "Hiragino Sans CNS",
            "Hiragino Sans GB",
            "MgOpen Modata",
            "VL Gothic",
            "IPAMonaGothic",
            "IPAGothic",
            "Sazanami Gothic",
            "Kochi Gothic",
            "AR PL KaitiM GB",
            "AR PL KaitiM Big5",
            "AR PL ShanHeiSun Uni",
            "AR PL SungtiL GB",
            "AR PL Mingti2L Big5",
            "ＭＳ ゴシック",
            "ZYSong18030",
            "TSCu_Paranar",
            "NanumGothic",
            "UnDotum",
            "Baekmuk Dotum",
            "Baekmuk Gulim",
            "Apple SD Gothic Neo",
            "KacstQura",
            "Lohit Bengali",
            "Lohit Gujarati",
            "Lohit Hindi",
            "Lohit Marathi",
            "Lohit Maithili",
            "Lohit Kashmiri",
            "Lohit Konkani",
            "Lohit Nepali",
            "Lohit Sindhi",
            "Lohit Punjabi",
            "Lohit Tamil",
            "Meera",
            "Lohit Malayalam",
            "Lohit Kannada",
            "Lohit Telugu",
            "Lohit Oriya",
            "LKLUG",
            "FreeSans",
            "Arial Unicode MS",
            "Arial Unicode",
            "Code2000",
            "Code2001",
            "Roya",
            "Koodak",
            "Terafik",
        ],
        "monospace" | "mono" => &[
            "Noto Sans Mono",
            "DejaVu Sans Mono",
            "Inconsolata",
            "Andale Mono",
            "Courier New",
            "Cumberland AMT",
            "Luxi Mono",
            "Nimbus Mono L",
            "Nimbus Mono",
            "Nimbus Mono PS",
            "Courier",
            "Miriam Mono",
            "VL Gothic",
            "IPAMonaGothic",
            "IPAGothic",
            "Sazanami Gothic",
            "Kochi Gothic",
            "AR PL KaitiM GB",
            "MS Gothic",
            "UmePlus Gothic",
            "NSimSun",
            "MingLiu",
            "AR PL ShanHeiSun Uni",
            "AR PL New Sung Mono",
            "HanyiSong",
            "AR PL SungtiL GB",
            "AR PL Mingti2L Big5",
            "ZYSong18030",
            "NanumGothicCoding",
            "NanumGothic",
            "UnDotum",
            "Baekmuk Dotum",
            "Baekmuk Gulim",
            "TlwgTypo",
            "TlwgTypist",
            "TlwgTypewriter",
            "TlwgMono",
            "Hasida",
            "GF Zemen Unicode",
            "Hapax Berbère",
            "Lohit Bengali",
            "Lohit Gujarati",
            "Lohit Hindi",
            "Lohit Marathi",
            "Lohit Maithili",
            "Lohit Kashmiri",
            "Lohit Konkani",
            "Lohit Nepali",
            "Lohit Sindhi",
            "Lohit Punjabi",
            "Lohit Tamil",
            "Meera",
            "Lohit Malayalam",
            "Lohit Kannada",
            "Lohit Telugu",
            "Lohit Oriya",
            "LKLUG",
            "FreeMono",
            "Terafik",
        ],
        "fantasy" => &["Impact", "Copperplate Gothic Std", "Cooper Std", "Bauhaus Std", "Homa", "Kamran", "Fantezi", "Tabassom"],
        "cursive" => &["ITC Zapf Chancery Std", "Zapfino", "Comic Sans MS", "IranNastaliq", "Nafees Nastaleeq"],
        "emoji" => &[
            "Noto Color Emoji",
            "Apple Color Emoji",
            "Segoe UI Emoji",
            "Twitter Color Emoji",
            "EmojiOne Mozilla",
            "Emoji Two",
            "JoyPixels",
            "Emoji One",
            "OpenMoji Color",
            "Noto Emoji",
            "Android Emoji",
            "OpenMoji Black",
        ],
        "math" => &["XITS Math", "STIX Two Math", "Cambria Math", "Latin Modern Math", "Minion Math", "Lucida Math", "Asana Math"],
        _ => &[],
    }
}

/// `fontdb`'s generic family for the normalized name of one.
fn generic_fontdb_family(normalized: &str) -> fontdb::Family<'static> {
    match normalized {
        "serif" => fontdb::Family::Serif,
        "monospace" | "mono" => fontdb::Family::Monospace,
        "cursive" => fontdb::Family::Cursive,
        "fantasy" => fontdb::Family::Fantasy,
        _ => fontdb::Family::SansSerif,
    }
}

fn is_generic(normalized: &str) -> bool {
    matches!(normalized, "serif" | "sans-serif" | "sansserif" | "sans" | "monospace" | "mono" | "cursive" | "fantasy")
}

/// Fontconfig's generic families (the constants of `FC_GENERIC_FAMILY`)
/// by their `FC_FAMILY_*` value; 0 is `FC_FAMILY_UNKNOWN`.
const GENERIC_FAMILIES: [&str; 14] = [
    "",
    "serif",
    "sans-serif",
    "monospace",
    "cursive",
    "fantasy",
    "system-ui",
    "ui-serif",
    "ui-sans-serif",
    "ui-monospace",
    "ui-rounded",
    "emoji",
    "math",
    "fangsong",
];

/// `FcNameGetConstantFor (name, FC_GENERIC_FAMILY)`: the value of a
/// generic family's name.
fn generic_value(name: &str) -> Option<u8> {
    GENERIC_FAMILIES.iter().skip(1).position(|generic| generic.eq_ignore_ascii_case(name)).map(|i| i as u8 + 1)
}

/// The generic families `FcFreeTypeQueryFaceInternal` gives a face, as
/// a bit field: those of the first of its family names that
/// Fontconfig's lists know (`FcGenericAliasGetClassification`), or else
/// one guessed from the first name with a telling word, or else
/// `FC_FAMILY_UNKNOWN`.
fn classify_generic(names: &[String]) -> u16 {
    for name in names {
        let lower = name.to_lowercase();
        if let Ok(i) = GENERIC_FAMILY_CLASSES.binary_search_by(|(known, _)| (*known).cmp(lower.as_str())) {
            return GENERIC_FAMILY_CLASSES[i].1;
        }
        let guessed = [("mono", "monospace"), ("sans", "sans-serif"), ("serif", "serif"), ("emoji", "emoji"), ("math", "math")];
        if let Some((_, generic)) = guessed.iter().find(|(word, _)| lower.contains(word)) {
            return 1 << generic_value(generic).expect("generic family");
        }
    }
    1
}

/// `48-guessfamily.conf`: the word in a family name and the generic
/// family it gives a request, in the order of the rules.
const GUESSED_GENERIC_FAMILIES: [(&str, &str); 13] = [
    ("mono", "monospace"),
    ("sans", "sans-serif"),
    ("serif", "serif"),
    ("emoji", "emoji"),
    ("math", "math"),
    ("system-ui", "system-ui"),
    ("cursive", "cursive"),
    ("fantasy", "fantasy"),
    ("ui-sans-serif", "ui-sans-serif"),
    ("ui-serif", "ui-serif"),
    ("ui-monospace", "ui-monospace"),
    ("ui-rounded", "ui-rounded"),
    ("fangsong", "fangsong"),
];

/// `FcStrCmpIgnoreBlanksAndCase`: family names compare without regard to
/// case and blanks.
fn normalize_family(name: &str) -> String {
    name.chars().filter(|c| *c != ' ').flat_map(char::to_lowercase).collect()
}

/// `FcWeightFromOpenTypeDouble`.
fn fc_weight(opentype: f64) -> f64 {
    const MAP: [(f64, f64); 13] = [
        (0.0, 0.0),
        (100.0, 0.0),
        (200.0, 40.0),
        (300.0, 50.0),
        (350.0, 55.0),
        (380.0, 75.0),
        (400.0, 80.0),
        (500.0, 100.0),
        (600.0, 180.0),
        (700.0, 200.0),
        (800.0, 205.0),
        (900.0, 210.0),
        (1000.0, 215.0),
    ];
    let w = opentype.clamp(0.0, 1000.0);
    for pair in MAP.windows(2) {
        let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
        if w <= x1 {
            return y0 + (w - x0) * (y1 - y0) / (x1 - x0);
        }
    }
    215.0
}

fn fc_slant(pango_style: i32) -> f64 {
    match pango_style {
        PANGO_STYLE_ITALIC => 100.0,
        PANGO_STYLE_OBLIQUE => 110.0,
        _ => 0.0,
    }
}

impl FontConfig {
    /// `make_font_config`: the configuration for the Emmentaler fonts
    /// only knows LilyPond's own font directory, so that a copy of the
    /// music font installed on the system is never picked up.
    pub fn new(emmentaler: bool) -> FontConfig {
        warn::debug_output(&format!("Creating {}font configuration...", if emmentaler { "Emmentaler " } else { "" }), true, "");
        let datadir = program_option::datadir();
        let conf_files: Vec<String> = if emmentaler {
            vec![format!("{datadir}/fonts/emmentaler-font.conf")]
        } else {
            // Upstream loads Fontconfig's default configuration between
            // these two; see the module documentation.
            vec![format!("{datadir}/fonts/00-lilypond-fonts.conf"), format!("{datadir}/fonts/99-lilypond-fonts.conf")]
        };
        let mut config = FontConfig {
            emmentaler,
            conf_files: conf_files.clone(),
            aliases: Vec::new(),
            font_dirs: RefCell::new(Vec::new()),
            font_files: RefCell::new(Vec::new()),
            db: RefCell::new(None),
            system_loaded: Cell::new(false),
            legacy_names_loaded: Cell::new(false),
            faces: RefCell::new(Rc::new(Vec::new())),
            cache: RefCell::new(FontCache::default()),
            fontsets: RefCell::new(HashMap::new()),
            alias_generic_families: OnceCell::new(),
        };
        for conf_file in &conf_files {
            let parsed = std::fs::read_to_string(conf_file).ok().and_then(|text| parse_xml(&text));
            match parsed {
                Some(root) if root.name == "fontconfig" => {
                    config.load_configuration(&root);
                    warn::debug_output(&format!("Adding fontconfig configuration file: {conf_file}"), true, "");
                }
                _ => warn::error(&format!("failed to add fontconfig configuration file `{conf_file}'"), ""),
            }
        }
        let dir = format!("{datadir}/fonts/otf");
        if !crate::file_path::is_dir(&dir) {
            warn::error(&format!("failed adding font directory: {dir}"), "");
        }
        warn::debug_output(&format!("Adding font directory: {dir}"), true, "");
        config.font_dirs.borrow_mut().push(fc_file_name(&dir));
        warn::debug_output("Building font database...", true, "");
        warn::debug_output("\n", true, "");
        config
    }

    fn load_configuration(&mut self, root: &Element) {
        for element in &root.children {
            match element.name.as_str() {
                "alias" => {
                    let Some(family) = element.families().into_iter().next() else { continue };
                    let list = |name: &str| element.child(name).map(Element::families).unwrap_or_default();
                    // LilyPond's files only use the bindings "strong" and
                    // the default, "weak".
                    let strong = element.attribute("binding") == Some("strong");
                    self.aliases.push(Alias { family, strong, prefer: list("prefer"), accept: list("accept"), default: list("default") });
                }
                "dir" => self.font_dirs.borrow_mut().push(fc_file_name(element.text.trim())),
                // <selectfont>: LilyPond's files reject the patterns of
                // variable fonts as a whole and of their named instances.
                // Fontconfig still lists the default instance of such a
                // font as a pattern of its own, and that is the only one
                // here (fontdb has one face per font, not per instance),
                // so nothing is rejected.  Fonts without outlines, the
                // other ones the stock configuration rejects, cannot be
                // loaded here at all.
                // <match>: the files only use it to force the resolution,
                // which is fixed in this implementation; <cachedir>: there
                // is no cache.
                _ => {}
            }
        }
    }

    /// Whether an upright face asked to be italic or oblique is sheared.
    /// Fontconfig's stock configuration (`90-synthetic.conf`) says so;
    /// the configuration for the Emmentaler fonts does not include it.
    pub fn synthesizes_slant(&self) -> bool {
        !self.emmentaler
    }

    fn invalidate(&self) {
        *self.db.borrow_mut() = None;
        self.system_loaded.set(false);
        self.legacy_names_loaded.set(false);
        self.fontsets.borrow_mut().clear();
    }

    /// `FcConfigAppFontAddDir`.  Like Fontconfig, which skips directories
    /// whose cache it cannot read, a directory that does not exist adds no
    /// fonts but is no failure.
    pub fn add_font_directory(&self, name: &str) -> bool {
        if !crate::file_path::is_dir(name) {
            return true;
        }
        self.font_dirs.borrow_mut().push(fc_file_name(name));
        self.invalidate();
        true
    }

    /// `FcConfigAppFontAddFile`.
    pub fn add_font_file(&self, name: &str) -> bool {
        if face::num_faces(name).is_err() {
            return false;
        }
        self.font_files.borrow_mut().push(fc_file_name(name));
        self.invalidate();
        true
    }

    /// Lists the faces of the database.  `fontdb` knows a face by its
    /// typographic family only (if it has one); Fontconfig also by the
    /// plain family name ("Lato Light" for the light face of Lato).
    /// Reading those names means opening every file, so for the system
    /// fonts it is only done with `all_legacy_names`.
    fn snapshot(&self, db: &fontdb::Database, all_legacy_names: bool) {
        let mut faces = Vec::new();
        for info in db.faces() {
            let fontdb::Source::File(path) = &info.source else { continue };
            let file_name = fc_file_name(&path.to_string_lossy());
            let is_app_font = self.font_dirs.borrow().iter().any(|dir| file_name.starts_with(dir.as_str()))
                || self.font_files.borrow().contains(&file_name);
            let mut families: Vec<String> = info.families.iter().map(|(name, _)| normalize_family(name)).collect();
            if all_legacy_names || is_app_font {
                let cached = self.cache.borrow().legacy_names(path, info.index).map(<[String]>::to_vec);
                let legacy = cached.unwrap_or_else(|| db.with_face_data(info.id, legacy_family_names).unwrap_or_default());
                for name in legacy.iter().map(|name| normalize_family(name)) {
                    if !families.contains(&name) {
                        families.push(name);
                    }
                }
            }
            faces.push(FaceEntry {
                id: info.id,
                file_name,
                index: info.index,
                families,
                display_families: info.families.iter().map(|(name, _)| name.clone()).collect(),
                style: self.cache.borrow().style(path, info.index).map_or_else(OnceCell::new, OnceCell::from),
                font_version: Cell::new(None),
                languages: self
                    .cache
                    .borrow()
                    .languages(path, info.index)
                    .map(<[String]>::to_vec)
                    .map_or_else(OnceCell::new, OnceCell::from),
                coverage: RefCell::new(Vec::new()),
                generic_families: OnceCell::new(),
                traits: self.cache.borrow().traits(path, info.index).map_or_else(OnceCell::new, OnceCell::from),
                app: is_app_font,
            });
        }
        *self.faces.borrow_mut() = Rc::new(faces);
    }

    /// The faces known so far; application fonts come first.
    fn faces(&self, with_system: bool) -> Rc<Vec<FaceEntry>> {
        let need_system = with_system && !self.emmentaler && !self.system_loaded.get();
        if self.db.borrow().is_none() {
            let mut db = fontdb::Database::new();
            // The generic families stand for LilyPond's own text fonts, as
            // the playground's CSS does.
            if own_generic_families() {
                db.set_serif_family("C059");
                db.set_sans_serif_family("Nimbus Sans");
                db.set_monospace_family("Nimbus Mono PS");
            }
            for dir in self.font_dirs.borrow().iter() {
                db.load_fonts_dir(dir);
            }
            for file in self.font_files.borrow().iter() {
                let _ = db.load_font_file(file);
            }
            self.snapshot(&db, false);
            *self.db.borrow_mut() = Some(db);
        }
        if need_system {
            let mut db = self.db.borrow_mut();
            let db = db.as_mut().expect("font database");
            self.cache.borrow_mut().load_system_fonts(db);
            self.system_loaded.set(true);
            self.snapshot(db, false);
        }
        self.faces.borrow().clone()
    }

    /// All faces, each with all its family names.
    fn faces_with_legacy_names(&self) -> Rc<Vec<FaceEntry>> {
        self.faces(true);
        if !self.legacy_names_loaded.replace(true)
            && let Some(db) = self.db.borrow().as_ref()
        {
            self.snapshot(db, true);
        }
        self.faces.borrow().clone()
    }

    /// `FcConfigSubstitute`: the families to look for, most wanted first,
    /// each with whether it is bound strongly, and the generic family of
    /// the request.  The requested families are bound strongly; the stock
    /// configuration's additions are not.
    fn substitute(&self, families: &[String]) -> (Vec<(String, bool)>, Option<u8>) {
        let mut list: Vec<(String, bool)> = families.iter().map(|f| (f.clone(), true)).collect();
        for alias in &self.aliases {
            let wanted = normalize_family(&alias.family);
            let Some(at) = list.iter().position(|(f, _)| normalize_family(f) == wanted) else { continue };
            let bound = |family: &String| (family.clone(), alias.strong);
            for (i, family) in alias.accept.iter().enumerate() {
                list.insert(at + 1 + i, bound(family));
            }
            for (i, family) in alias.prefer.iter().enumerate() {
                list.insert(at + i, bound(family));
            }
            list.extend(alias.default.iter().map(bound));
        }
        // The configuration for the Emmentaler fonts has no substitution
        // rules, and Pango edits patterns with the configuration of the
        // font map.
        if self.emmentaler {
            return (list.into_iter().map(|(f, strong)| (normalize_family(&f), strong)).collect(), None);
        }
        // The stock configuration: metric-compatible families stand in for
        // each other (`30-metric-aliases.conf`), and well-known families get
        // a generic family at the end (`40-nonlatin.conf`, `45-latin.conf`).
        // Families put by the one tested for take its binding with "same";
        // those at the very end have no such place and are bound weakly
        // (`FcConfigAdd`).
        for alias in STOCK_ALIASES {
            let wanted = normalize_family(alias.family);
            let Some(at) = list.iter().position(|(f, _)| normalize_family(f) == wanted) else { continue };
            let placed = alias.same && list[at].1;
            for (i, family) in alias.accept.iter().enumerate() {
                list.insert(at + 1 + i, ((*family).to_owned(), placed));
            }
            for (i, family) in alias.prefer.iter().enumerate() {
                list.insert(at + i, ((*family).to_owned(), placed));
            }
            list.extend(alias.default.iter().map(|family| ((*family).to_owned(), false)));
        }
        // `48-guessfamily.conf`, rule by rule: families whose names have
        // "mono", "sans" or "serif" get the generic family at the end, and
        // the first word of its list that a family has gives the request
        // its generic family.  (The families "emoji" and "math" it adds
        // for the words of those names, and the languages `45-generic.conf`
        // adds for them, are not looked at.)
        let has = |list: &[(String, bool)], word: &str| list.iter().any(|(f, _)| f.to_lowercase().contains(word));
        let mut generic = None;
        for (word, family) in GUESSED_GENERIC_FAMILIES {
            let applies = match word {
                "sans" => {
                    if has(&list, "sans") && !has(&list, "mono") {
                        list.push((family.to_owned(), false));
                    }
                    has(&list, "sans")
                }
                "serif" => has(&list, "serif") && list.iter().all(|(f, _)| normalize_family(f) != "sans-serif"),
                _ => has(&list, word),
            };
            if applies && matches!(word, "mono" | "serif") {
                list.push((family.to_owned(), false));
            }
            if applies && generic.is_none() {
                generic = generic_value(family);
            }
        }
        // A request without a generic family falls back on sans-serif
        // (`49-sansserif.conf`), and the generic families stand for lists
        // of well-known fonts.
        if !list.iter().any(|(f, _)| is_generic(&normalize_family(f))) {
            list.push(("sans-serif".to_owned(), false));
        }
        // A generic family matches no font; the families it stands for
        // (aliases of the stock configuration) are bound weakly.  When it
        // stands for one of LilyPond's own fonts, that comes first, bound
        // as the generic family was: it is what was asked for.
        let mut expanded = Vec::new();
        for (family, strong) in list {
            let normalized = normalize_family(&family);
            if is_generic(&normalized) {
                let own = own_generic_families();
                if own && let Some(db) = self.db.borrow().as_ref() {
                    expanded.push((normalize_family(db.family_name(&generic_fontdb_family(&normalized))), strong));
                }
                expanded.extend(generic_family_preferences(&normalized).iter().map(|f| (normalize_family(f), false)));
                if !own && let Some(db) = self.db.borrow().as_ref() {
                    expanded.push((normalize_family(db.family_name(&generic_fontdb_family(&normalized))), false));
                }
            } else {
                expanded.push((normalized, strong));
            }
        }
        (expanded, generic)
    }

    /// The generic families the scan rules that Fontconfig makes of the
    /// `<alias>` elements of generic families give the faces of a family
    /// (`FcParseAliasForGenericFamily`): those of the families listed.
    fn alias_generic_families(&self) -> &HashMap<String, u16> {
        self.alias_generic_families.get_or_init(|| {
            let mut members: HashMap<String, u16> = HashMap::new();
            let mut add = |family: &str, value: u8| *members.entry(normalize_family(family)).or_default() |= 1 << value;
            for alias in &self.aliases {
                if let Some(value) = generic_value(&alias.family) {
                    for family in alias.prefer.iter().chain(&alias.accept).chain(&alias.default) {
                        add(family, value);
                    }
                }
            }
            if !self.emmentaler {
                for generic in ["serif", "sans-serif", "monospace", "cursive", "fantasy", "emoji", "math"] {
                    let value = generic_value(generic).expect("generic family");
                    for family in generic_family_preferences(generic) {
                        add(family, value);
                    }
                }
            }
            members
        })
    }

    /// A face's generic families (`FC_GENERIC_FAMILY`): those Fontconfig
    /// works out when it reads the font, where the scan rules take the
    /// place of `FC_FAMILY_UNKNOWN`.
    fn generic_families(&self, entry: &FaceEntry) -> u16 {
        *entry.generic_families.get_or_init(|| {
            let from_aliases =
                entry.families.iter().filter_map(|family| self.alias_generic_families().get(family)).fold(0, |bits, b| bits | b);
            let classified = classify_generic(&entry.display_families);
            if from_aliases == 0 { classified } else { (classified & !1) | from_aliases }
        })
    }

    /// `FcCompareEqual` of the generic family of a font set with a face's:
    /// 0 if the face has it (or the request has none), 1 otherwise.
    fn generic_score(&self, set: &FontSet, entry: &FaceEntry) -> u8 {
        match set.generic {
            Some(value) if self.generic_families(entry) & 1 << value == 0 => 1,
            _ => 0,
        }
    }

    fn font_version(&self, entry: &FaceEntry) -> u32 {
        if let Some(known) = entry.font_version.get() {
            return known;
        }
        let version = self
            .db
            .borrow()
            .as_ref()
            .and_then(|db| {
                db.with_face_data(entry.id, |data, index| {
                    let face = ttf_parser::RawFace::parse(data, index).ok()?;
                    let head = face.table(ttf_parser::Tag::from_bytes(b"head"))?;
                    Some(u32::from_be_bytes(head.get(4..8)?.try_into().ok()?))
                })
            })
            .flatten()
            .unwrap_or(0);
        entry.font_version.set(Some(version));
        version
    }

    /// Whether a face covers the orthography `ORTHOGRAPHIES[k]`.  Unless
    /// the font cache knows the face's languages, only the orthographies
    /// asked about are looked at.
    fn covers(&self, entry: &FaceEntry, k: usize) -> bool {
        if let Some(languages) = entry.languages.get() {
            return languages.iter().any(|c| c == ORTHOGRAPHIES[k].0);
        }
        let mut coverage = entry.coverage.borrow_mut();
        if coverage.is_empty() {
            coverage.resize(ORTHOGRAPHIES.len(), None);
        }
        *coverage[k].get_or_insert_with(|| {
            self.db
                .borrow()
                .as_ref()
                .and_then(|db| db.with_face_data(entry.id, |data, index| face_covers(data, index, &ORTHOGRAPHIES[k])))
                .unwrap_or(false)
        })
    }

    /// `FcCompareLang` of a language with a face's languages
    /// (`FcLangSetHasLang`): 0 if the face covers it, 1 if it covers the
    /// language of another territory, 2 otherwise.
    fn language_compare(&self, language: &str, entry: &FaceEntry) -> u32 {
        // No face covers a language without an orthography; that spares
        // opening the files.
        if !ORTHOGRAPHIES.iter().any(|(lang, ..)| lang_compare(language, lang) != LangResult::DifferentLang) {
            return 2;
        }
        ORTHOGRAPHIES
            .iter()
            .enumerate()
            .filter_map(|(k, (lang, ..))| match lang_compare(language, lang) {
                LangResult::Equal => Some((k, 0)),
                LangResult::DifferentTerritory => Some((k, 1)),
                LangResult::DifferentLang => None,
            })
            .filter(|&(k, _)| self.covers(entry, k))
            .map(|(_, score)| score)
            .min()
            .unwrap_or(2)
    }

    /// The language score of a face (`FcCompareValueList` for
    /// `FC_LANG`): the best over the languages of the request.
    fn language_score(&self, set: &FontSet, entry: &FaceEntry) -> u32 {
        set.languages()
            .iter()
            .enumerate()
            .map(|(j, language)| self.language_compare(language, entry) * 1000 + j as u32 * 100)
            .min()
            .unwrap_or(0)
    }

    fn style(&self, entry: &FaceEntry) -> FaceStyle {
        *entry.style.get_or_init(|| {
            self.db.borrow().as_ref().and_then(|db| db.with_face_data(entry.id, face_style)).flatten().unwrap_or(FaceStyle {
                slant: FC_SLANT_ROMAN,
                weight: FC_WEIGHT_MEDIUM,
                width: FC_WIDTH_NORMAL,
            })
        })
    }

    fn traits(&self, entry: &FaceEntry) -> u8 {
        *entry.traits.get_or_init(|| self.db.borrow().as_ref().and_then(|db| db.with_face_data(entry.id, face_traits)).unwrap_or(0))
    }

    /// Whether a face has a character in its Unicode character map, or,
    /// for a symbol font, in its symbol one, where Fontconfig also finds
    /// the characters of U+F000 to U+F0FF at U+0000 to U+00FF.
    fn has_char(&self, entry: &FaceEntry, c: char) -> bool {
        let symbol = self.traits(entry) & TRAIT_SYMBOL != 0;
        self.db
            .borrow()
            .as_ref()
            .and_then(|db| {
                db.with_face_data(entry.id, |data, index| {
                    let Ok(face) = ttf_parser::Face::parse(data, index) else { return false };
                    if !symbol {
                        return face.glyph_index(c).is_some();
                    }
                    let Some(cmap) = face.tables().cmap else { return false };
                    let code = c as u32;
                    cmap.subtables
                        .into_iter()
                        .filter(|t| t.platform_id == ttf_parser::PlatformId::Windows && t.encoding_id == 0)
                        .any(|t| t.glyph_index(code).is_some() || (code < 0x100 && t.glyph_index(code + 0xF000).is_some()))
                })
            })
            .unwrap_or(false)
    }

    /// The rank of a face's family in the request, strongly or weakly
    /// bound (`FcCompareFamilies`); the number of families if none.
    fn family_rank(set: &FontSet, entry: &FaceEntry, strong: bool) -> usize {
        set.families
            .iter()
            .zip(&set.strong)
            .position(|(wanted, &s)| s == strong && entry.families.iter().any(|family| family == wanted))
            .unwrap_or(set.families.len())
    }

    /// The rank of a face's family in the request, however bound.
    fn rank(set: &FontSet, entry: &FaceEntry) -> usize {
        Self::family_rank(set, entry, true).min(Self::family_rank(set, entry, false))
    }

    /// The score of a face (`FcCompare`): the rank of its strongly bound
    /// family, whether it has the generic family of the request, its
    /// coverage of the languages, the rank of its weakly bound family,
    /// whether it is a symbol font, the distances in slant, weight and
    /// width, whether it is decorative, and whether it is a system font
    /// (Pango asks for `FC_ORDER` 1000, and gives application fonts 1 and
    /// system fonts 0).
    fn score(&self, set: &FontSet, entry: &FaceEntry) -> Score {
        let traits = self.traits(entry);
        let style = self.style(entry);
        Score {
            family_strong: Self::family_rank(set, entry, true),
            generic: self.generic_score(set, entry),
            language: self.language_score(set, entry),
            family_weak: Self::family_rank(set, entry, false),
            symbol: u8::from(traits & TRAIT_SYMBOL != 0),
            slant: (style.slant - set.slant).abs(),
            weight: (style.weight - set.weight).abs(),
            width: (style.width - set.width).abs(),
            decorative: u8::from(traits & TRAIT_DECORATIVE != 0),
            order: u8::from(!entry.app),
        }
    }

    /// The order of `faces` for `set`, as far as worked out: that of
    /// `FcFontSetMatch`, or with `demoted` that of `FcFontSetSort`.
    fn face_order(&self, set: &FontSet, faces: &Rc<Vec<FaceEntry>>, demoted: bool) -> Rc<FaceOrder> {
        if let Some(known) = set.orders.borrow().iter().find(|known| Rc::ptr_eq(&known.faces, faces) && known.demoted == demoted) {
            return known.clone();
        }
        let mut scores: Vec<Score> = faces.iter().map(|entry| self.score(set, entry)).collect();
        if demoted {
            self.settle_languages(set, &self.face_order(set, faces, false), &mut scores);
        }
        let cmp = |i: usize, j: usize| scores[i].cmp(&scores[j]);
        let mut order: Vec<usize> = (0..faces.len()).collect();
        order.sort_by(|&i, &j| cmp(i, j));
        let mut group_ends: Vec<usize> = (1..order.len()).filter(|&k| cmp(order[k - 1], order[k]).is_ne()).collect();
        if !order.is_empty() {
            group_ends.push(order.len());
        }
        let known = Rc::new(FaceOrder {
            faces: faces.clone(),
            demoted,
            unrelated_rank: set.families.len(),
            ranks: faces.iter().map(|entry| Self::rank(set, entry)).collect(),
            order: RefCell::new(order),
            resolved: RefCell::new(vec![false; group_ends.len()]),
            group_ends,
        });
        set.orders.borrow_mut().push(known.clone());
        known
    }

    /// What `FcFontSetSort` does after sorting once: going through the
    /// faces in order, each language of the request is satisfied by the
    /// first face that covers it (of any territory) and has not
    /// satisfied another; all the other faces get the worst language
    /// score, below that of faces that cover none of the languages.
    fn settle_languages(&self, set: &FontSet, first_sort: &FaceOrder, scores: &mut [Score]) {
        let languages = set.languages();
        let mut satisfied = vec![false; languages.len()];
        let mut kept = vec![false; scores.len()];
        let mut start = 0;
        for k in 0..first_sort.group_ends.len() {
            let end = first_sort.group_ends[k];
            if satisfied.iter().all(|&s| s) {
                break;
            }
            // Only groups that may satisfy a language need their order.
            if first_sort.order.borrow()[start..end].iter().any(|&i| scores[i].language < 2000) {
                self.resolve_group(first_sort, k, start, end);
                for &i in first_sort.order.borrow()[start..end].iter() {
                    if scores[i].language >= 2000 {
                        continue;
                    }
                    let entry = &first_sort.faces[i];
                    if let Some(l) = (0..languages.len()).find(|&l| !satisfied[l] && self.language_compare(languages[l], entry) < 2) {
                        satisfied[l] = true;
                        kept[i] = true;
                    }
                }
            }
            start = end;
        }
        for (score, kept) in scores.iter_mut().zip(kept) {
            if !kept {
                score.language = DEMOTED_LANGUAGE;
            }
        }
    }

    fn resolve_group(&self, known: &FaceOrder, k: usize, start: usize, end: usize) {
        if !known.resolved.borrow()[k] {
            self.order_group(known, start, end);
            known.resolved.borrow_mut()[k] = true;
        }
    }

    /// Calls `found` on the faces in the order of `FcFontSetMatch` (or,
    /// with `demoted`, of `FcFontSetSort`) for `set`, from position
    /// `skip` on, until it returns something.
    fn find_in_order<T>(
        &self,
        set: &FontSet,
        faces: &Rc<Vec<FaceEntry>>,
        demoted: bool,
        skip: usize,
        mut found: impl FnMut(&FaceEntry) -> Option<T>,
    ) -> Option<T> {
        let known = self.face_order(set, faces, demoted);
        let mut start = 0;
        for (k, &end) in known.group_ends.iter().enumerate() {
            if end > skip {
                self.resolve_group(&known, k, start, end);
                let group = known.order.borrow()[start.max(skip)..end].to_vec();
                if let Some(result) = group.iter().find_map(|&i| found(&faces[i])) {
                    return Some(result);
                }
            }
            start = end;
        }
        None
    }

    /// Orders faces of equal score: the last criterion of `FcFontSort`
    /// puts newer versions first; unrelated fonts then come in an order
    /// that does not depend on the order of directory listings, the
    /// others keep the order of the database.  Reading font versions
    /// means opening the files, so it is left until a group is needed.
    fn order_group(&self, known: &FaceOrder, start: usize, end: usize) {
        if end - start < 2 {
            return;
        }
        let faces = &known.faces;
        let unrelated = known.ranks[known.order.borrow()[start]] == known.unrelated_rank;
        known.order.borrow_mut()[start..end].sort_by(|&i, &j| {
            let (a, b) = (&faces[i], &faces[j]);
            self.font_version(b).cmp(&self.font_version(a)).then_with(|| if unrelated { a.file_name.cmp(&b.file_name) } else { i.cmp(&j) })
        });
    }

    fn fontset(&self, families: &[String], style: i32, weight: i32, width: i32, language: &'static str) -> Rc<FontSet> {
        let key = format!("{}|{style}|{weight}|{width}|{language}", families.join(","));
        if let Some(set) = self.fontsets.borrow().get(&key) {
            return set.clone();
        }
        // The database must exist before the generic families are
        // resolved.
        self.faces(false);
        let (substituted, generic) = self.substitute(families);
        let (families, strong) = substituted.into_iter().unzip();
        let set = Rc::new(FontSet {
            families,
            strong,
            generic,
            language,
            slant: fc_slant(style),
            weight: fc_weight(f64::from(weight)),
            // Pango widths are per mille, Fontconfig's per cent.
            width: f64::from(width) / 10.0,
            base: OnceCell::new(),
            for_char: RefCell::new(HashMap::new()),
            orders: RefCell::new(Vec::new()),
        });
        self.fontsets.borrow_mut().insert(key, set.clone());
        set
    }

    /// `pango_font_map_load_fontset` for text in `language` (as Pango
    /// tags it, see `pango_itemize::derived_language`).
    pub fn font_set(&self, description: &PangoFontDescription, language: &'static str) -> Rc<FontSet> {
        self.fontset(&description.families(), description.style, description.weight, description.width, language)
    }

    /// The first face in the order of the font set; with `c`, the first
    /// that has that character.  Also tells the rank of the family of the
    /// face in the request.
    fn first_face(&self, set: &FontSet, faces: &Rc<Vec<FaceEntry>>, c: Option<char>) -> Option<(usize, &'static FontFace)> {
        // Pango's font set is the best match (`FcFontSetMatch`) followed
        // by the faces of `FcFontSetSort` but its first.
        let (demoted, skip) = if c.is_some() { (true, 1) } else { (false, 0) };
        self.find_in_order(set, faces, demoted, skip, |entry| {
            if c.is_some_and(|c| !self.has_char(entry, c)) {
                return None;
            }
            Some((Self::rank(set, entry), face::try_open_face(&entry.file_name, entry.index).ok()?))
        })
    }

    /// The first family (`FC_FAMILY`) Fontconfig gives the face in file
    /// `file_name` at `index`, which is what Pango names a loaded font by.
    pub fn face_family(&self, file_name: &str, index: u32) -> Option<String> {
        let find = |faces: Rc<Vec<FaceEntry>>| {
            faces.iter().find(|e| e.file_name == file_name && e.index == index).and_then(|e| e.display_families.first().cloned())
        };
        find(self.faces(false)).or_else(|| find(self.faces(true)))
    }

    /// `pango_font_map_load_font`: the best font of a font set.
    pub fn base_font(&self, set: &FontSet) -> Option<&'static FontFace> {
        *set.base.get_or_init(|| {
            // LilyPond's own fonts answer the request if they have the
            // most wanted family; otherwise the system has a say.
            if let Some((0, face)) = self.first_face(set, &self.faces(false), None) {
                return Some(face);
            }
            match self.first_face(set, &self.faces(true), None) {
                Some((0, face)) => Some(face),
                // The family may be known by a name that has not been
                // read yet.
                _ => self.first_face(set, &self.faces_with_legacy_names(), None).map(|(_, face)| face),
            }
        })
    }

    /// The font Pango's itemiser picks for a character: the best font if
    /// it has it, else the first font of the font set that has it, or
    /// else the best font.  (Pango trims the sorted fonts: it leaves out
    /// those that add no characters to the ones before them.  That only
    /// makes a difference for characters of the first sorted font, which
    /// is not in the font set, when it is not the best font; this does
    /// not reproduce that.)
    pub fn font_for_char(&self, set: &FontSet, c: char) -> Option<&'static FontFace> {
        if let Some(known) = set.for_char.borrow().get(&c) {
            return *known;
        }
        let base = self.base_font(set);
        let found = match base {
            Some(face) if face.glyph_for_char(c).is_some() => base,
            _ => self.first_face(set, &self.faces(true), Some(c)).map(|(_, face)| face).or(base),
        };
        set.for_char.borrow_mut().insert(c, found);
        found
    }

    /// `All_font_metrics::get_font_file`: the file of the best match for
    /// a family name.  The pattern has no language.
    pub fn get_font_file(&self, name: &str) -> String {
        let set = self.fontset(&[name.to_owned()], PANGO_STYLE_NORMAL, PANGO_WEIGHT_NORMAL, PANGO_WIDTH_NORMAL, "");
        self.base_font(&set).map_or_else(String::new, |face| face.file_name().to_owned())
    }

    /// `All_font_metrics::display_fonts`: the families and styles of all
    /// fonts, and where the configuration comes from.
    pub fn display_fonts(&self) -> String {
        let mut out = String::new();
        let faces = self.faces(true);
        for entry in faces.iter() {
            let style = self
                .db
                .borrow()
                .as_ref()
                .and_then(|db| db.with_face_data(entry.id, style_name))
                .flatten()
                .unwrap_or_else(|| "Regular".to_owned());
            if let Some(family) = entry.display_families.first() {
                out.push_str(&format!("family {family}\n "));
            }
            out.push_str(&format!("{}:style={style}\n", entry.display_families.join(",")));
        }
        for file in &self.conf_files {
            out.push_str(&format!("Config files: {file}\n"));
        }
        for dir in self.font_dirs.borrow().iter() {
            out.push_str(&format!("Font dir: {dir}\n"));
        }
        out
    }
}

/// The style name of a face ("Bold Italic"): the typographic subfamily
/// name if there is one, else the subfamily name.
fn style_name(data: &[u8], index: u32) -> Option<String> {
    let face = ttf_parser::Face::parse(data, index).ok()?;
    let names = face.names();
    let find = |id: u16| names.into_iter().filter(|n| n.name_id == id && n.is_unicode()).find_map(|n| n.to_string());
    find(ttf_parser::name_id::TYPOGRAPHIC_SUBFAMILY).or_else(|| find(ttf_parser::name_id::SUBFAMILY))
}

/// The family names of a face from name ID 1.
pub(super) fn legacy_family_names(data: &[u8], index: u32) -> Vec<String> {
    let Ok(face) = ttf_parser::Face::parse(data, index) else { return Vec::new() };
    face.names().into_iter().filter(|n| n.name_id == ttf_parser::name_id::FAMILY && n.is_unicode()).filter_map(|n| n.to_string()).collect()
}

/// The language Pango tags text with that LilyPond lays out in Latin
/// script or none (`en_US`, see `pango_itemize::derived_language`).
pub const DEFAULT_LANGUAGE: &str = "en-us";

#[derive(Clone, Copy, PartialEq, Eq)]
enum LangResult {
    Equal,
    DifferentTerritory,
    DifferentLang,
}

/// `FcLangCompare` (the tags Pango and the orthographies use are never
/// "und").
fn lang_compare(s1: &str, s2: &str) -> LangResult {
    let is_end = |c: u8| c == b'-' || c == 0;
    let (a, b) = (s1.as_bytes(), s2.as_bytes());
    let mut result = LangResult::DifferentLang;
    for i in 0.. {
        let c1 = a.get(i).copied().unwrap_or(0).to_ascii_lowercase();
        let c2 = b.get(i).copied().unwrap_or(0).to_ascii_lowercase();
        if c1 != c2 {
            if is_end(c1) && is_end(c2) {
                result = LangResult::DifferentTerritory;
            }
            return result;
        }
        if c1 == 0 {
            return LangResult::Equal;
        }
        if c1 == b'-' {
            result = LangResult::DifferentTerritory;
        }
    }
    unreachable!()
}

/// The traits Fontconfig finds when it scans a face
/// (`FcFreeTypeQueryFaceInternal`): [`TRAIT_SYMBOL`] if FreeType selects
/// a symbol character map (there is no Unicode one), and
/// [`TRAIT_DECORATIVE`] if a style name has one of the words of
/// `decorativeConsts`, regardless of case and blanks.
pub(super) fn face_traits(data: &[u8], index: u32) -> u8 {
    let Ok(face) = ttf_parser::Face::parse(data, index) else { return 0 };
    let mut traits = 0;
    if let Some(cmap) = face.tables().cmap {
        let subtables = || cmap.subtables.into_iter();
        if !subtables().any(|t| t.is_unicode())
            && subtables().any(|t| t.platform_id == ttf_parser::PlatformId::Windows && t.encoding_id == 0)
        {
            traits |= TRAIT_SYMBOL;
        }
    }
    const DECORATIVE: [&str; 6] = ["shadow", "caps", "antiqua", "romansc", "embosed", "dunhill"];
    let style_ids = [ttf_parser::name_id::SUBFAMILY, ttf_parser::name_id::TYPOGRAPHIC_SUBFAMILY, ttf_parser::name_id::WWS_SUBFAMILY];
    let decorative = face.names().into_iter().filter(|n| style_ids.contains(&n.name_id)).any(|n| {
        // Names that are not Unicode are Mac Roman, whose ASCII part is
        // all the words need.
        let text = n.to_string().unwrap_or_else(|| n.name.iter().map(|&b| if b.is_ascii() { b as char } else { '\u{fffd}' }).collect());
        let squeezed: String = text.chars().filter(|c| *c != ' ').flat_map(char::to_lowercase).collect();
        DECORATIVE.iter().any(|word| squeezed.contains(word))
    });
    if decorative {
        traits |= TRAIT_DECORATIVE;
    }
    traits
}

const FC_SLANT_ROMAN: f64 = 0.0;
const FC_SLANT_ITALIC: f64 = 100.0;
const FC_SLANT_OBLIQUE: f64 = 110.0;
const FC_WEIGHT_MEDIUM: f64 = 100.0;
const FC_WEIGHT_BOLD: f64 = 200.0;
const FC_WIDTH_NORMAL: f64 = 100.0;

/// `slantConsts`, `weightConsts` and `widthConsts`: the words in style
/// names and the values they give, in the order they are tried.  A word
/// starting with `<` only counts as a whole word.
const SLANT_WORDS: [(&str, f64); 3] = [("italic", FC_SLANT_ITALIC), ("kursiv", FC_SLANT_ITALIC), ("oblique", FC_SLANT_OBLIQUE)];
const WEIGHT_WORDS: [(&str, f64); 23] = [
    ("thin", 0.0),
    ("extralight", 40.0),
    ("ultralight", 40.0),
    ("demilight", 55.0),
    ("semilight", 55.0),
    ("light", 50.0),
    ("book", 75.0),
    ("regular", 80.0),
    ("normal", 80.0),
    ("medium", 100.0),
    ("demibold", 180.0),
    ("demi", 180.0),
    ("semibold", 180.0),
    ("extrabold", 205.0),
    ("superbold", 205.0),
    ("ultrabold", 205.0),
    ("bold", 200.0),
    ("ultrablack", 215.0),
    ("superblack", 215.0),
    ("extrablack", 215.0),
    ("<ultra", 205.0),
    ("black", 210.0),
    ("heavy", 210.0),
];
const WIDTH_WORDS: [(&str, f64); 10] = [
    ("ultracondensed", 50.0),
    ("extracondensed", 63.0),
    ("semicondensed", 87.0),
    ("condensed", 75.0),
    ("normal", 100.0),
    ("semiexpanded", 113.0),
    ("extraexpanded", 150.0),
    ("ultraexpanded", 200.0),
    ("expanded", 125.0),
    ("extended", 125.0),
];

/// `FcCharIsPunct`.
fn is_punct(c: u8) -> bool {
    !c.is_ascii_alphanumeric() && c <= b'~'
}

/// `FcStringContainsConst`: the value of the first word of `words` that
/// `style` contains, regardless of ASCII case (and of blanks, except for
/// whole words).
fn contains_word(style: &str, words: &[(&str, f64)]) -> Option<f64> {
    let lower = style.to_ascii_lowercase();
    let squeezed: String = lower.chars().filter(|c| *c != ' ').collect();
    words.iter().find_map(|&(word, value)| {
        let found = match word.strip_prefix('<') {
            // `FcStrContainsWord`.
            Some(word) => {
                let s = lower.as_bytes();
                (0..=s.len().saturating_sub(word.len())).any(|at| {
                    s.len() >= word.len()
                        && (at == 0 || is_punct(s[at - 1]))
                        && s[at..].starts_with(word.as_bytes())
                        && s.get(at + word.len()).is_none_or(|&c| is_punct(c))
                })
            }
            None => squeezed.contains(word),
        };
        found.then_some(value)
    })
}

/// The style names (name IDs 21, 17 and 2) of a face in the order
/// `FcFreeTypeQueryFaceInternal` adds them as `FC_STYLE`: by platform
/// (Microsoft, Unicode, Macintosh, ISO), then by name ID, encoding, US
/// English first, language and position in the table.  Names in
/// encodings Fontconfig cannot convert are left out; those in multibyte
/// encodings other than UTF-16 keep only their ASCII characters, which is
/// all the style words need.
fn fc_style_names(names: ttf_parser::name::Names) -> Vec<String> {
    use ttf_parser::PlatformId;
    const NAME_IDS: [u16; 3] =
        [ttf_parser::name_id::WWS_SUBFAMILY, ttf_parser::name_id::TYPOGRAPHIC_SUBFAMILY, ttf_parser::name_id::SUBFAMILY];
    const MAC_ENGLISH: u16 = 0;
    const MS_ENGLISH_US: u16 = 0x409;
    let mut names: Vec<_> = names
        .into_iter()
        .enumerate()
        .filter_map(|(idx, name)| {
            let platform = match name.platform_id {
                PlatformId::Windows => 0,
                PlatformId::Unicode => 1,
                PlatformId::Macintosh => 2,
                PlatformId::Iso => 3,
                PlatformId::Custom => return None,
            };
            let name_rank = NAME_IDS.iter().position(|&id| id == name.name_id)?;
            let english = match name.platform_id {
                PlatformId::Macintosh => name.language_id == MAC_ENGLISH,
                PlatformId::Windows => name.language_id == MS_ENGLISH_US,
                _ => false,
            };
            let utf16 = match (name.platform_id, name.encoding_id) {
                (PlatformId::Unicode, _) | (PlatformId::Windows, 0 | 1 | 10) | (PlatformId::Iso, 1) => true,
                (PlatformId::Windows, 2..=6) | (PlatformId::Iso, 0 | 2) => false,
                // Mac Roman, except for the names in Microsoft's language
                // IDs other than US English and Japanese.
                (PlatformId::Macintosh, 0) => {
                    if name.language_id >= 0x100 && ![MS_ENGLISH_US, 0x411].contains(&name.language_id) {
                        return None;
                    }
                    false
                }
                (PlatformId::Macintosh, 1) => false,
                _ => return None,
            };
            let text = if utf16 {
                let units = name.name.as_chunks::<2>().0.iter().map(|pair| u16::from_be_bytes(*pair));
                char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
            } else {
                name.name.iter().map(|&b| if b.is_ascii() { b as char } else { char::REPLACEMENT_CHARACTER }).collect()
            };
            let key = (platform, name_rank, name.encoding_id, !english, name.language_id, idx);
            Some((key, text))
        })
        .collect();
    names.sort_by_key(|(key, _)| *key);
    names.into_iter().map(|(_, text)| text).collect()
}

/// The slant, weight and width Fontconfig gives a face when it scans it
/// (`FcFreeTypeQueryFaceInternal`): the weight and width classes of the
/// OS/2 table, else the first style name with a word for them, else
/// FreeType's style flags; the slant always comes from the style names
/// first.  (Fontconfig also looks at the weight of a PostScript font
/// dictionary when there is no OS/2 table, which no OpenType font lacks.)
pub(super) fn face_style(data: &[u8], index: u32) -> Option<FaceStyle> {
    // The tables are read one by one: FreeType, unlike `ttf_parser::Face`,
    // also takes bitmap fonts with a 'bhed' table instead of 'head'.
    let raw = ttf_parser::RawFace::parse(data, index).ok()?;
    let table = |tag: &[u8; 4]| raw.table(ttf_parser::Tag::from_bytes(tag));
    let u16_at = |bytes: &[u8], at: usize| bytes.get(at..at + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
    // FreeType does not read the OS/2 table of an Apple bitmap font (one
    // with 'bhed' instead of 'head'), and leaves all its fields zero.
    const NO_OS2: [u8; 64] = [0; 64];
    let apple_bitmaps = table(b"head").is_none() && table(b"bhed").is_some();
    let os2 = if apple_bitmaps {
        Some(&NO_OS2[..])
    } else {
        table(b"OS/2").filter(|os2| u16_at(os2, 0).is_some_and(|version| version != 0xffff))
    };

    let mut weight = None;
    let mut width = None;
    if let Some(os2) = os2 {
        weight = u16_at(os2, 4).map(|class| fc_weight(f64::from(class)));
        width = match u16_at(os2, 6) {
            Some(1) => Some(50.0),
            Some(2) => Some(63.0),
            Some(3) => Some(75.0),
            Some(4) => Some(87.0),
            Some(5) => Some(100.0),
            Some(6) => Some(113.0),
            Some(7) => Some(125.0),
            Some(8) => Some(150.0),
            Some(9) => Some(200.0),
            _ => None,
        };
    }

    // `FT_Face::style_flags`, as FreeType's SFNT driver sets them.
    let has_outline = [b"glyf", b"CFF ", b"CFF2"].iter().any(|tag| table(tag).is_some());
    let (bold, italic) = match os2.filter(|_| has_outline).and_then(|os2| u16_at(os2, 62)) {
        Some(selection) => (selection & 32 != 0, selection & (512 | 1) != 0),
        None => {
            let mac_style = table(b"head").or_else(|| table(b"bhed")).and_then(|head| u16_at(head, 44)).unwrap_or(0);
            (mac_style & 1 != 0, mac_style & 2 != 0)
        }
    };

    let names = table(b"name").and_then(ttf_parser::name::Table::parse).map(|name| name.names).unwrap_or_default();
    let mut styles = fc_style_names(names);
    if styles.is_empty() {
        // FreeType's style name for a face without one.
        styles.push(
            match (bold, italic) {
                (true, true) => "Bold Italic",
                (true, false) => "Bold",
                (false, true) => "Italic",
                (false, false) => "Regular",
            }
            .to_owned(),
        );
    }
    let mut slant = None;
    for style in &styles {
        weight = weight.or_else(|| contains_word(style, &WEIGHT_WORDS));
        width = width.or_else(|| contains_word(style, &WIDTH_WORDS));
        slant = slant.or_else(|| contains_word(style, &SLANT_WORDS));
    }
    Some(FaceStyle {
        slant: slant.unwrap_or(if italic { FC_SLANT_ITALIC } else { FC_SLANT_ROMAN }),
        weight: weight.unwrap_or(if bold { FC_WEIGHT_BOLD } else { FC_WEIGHT_MEDIUM }),
        width: width.unwrap_or(FC_WIDTH_NORMAL),
    })
}

/// The orthographies a face covers, as Fontconfig works them out when it
/// scans the face (`FcFreeTypeQueryFaceInternal`, `FcLangSetFromCharSet`):
/// those of which the Unicode character map has every character.  Symbol
/// fonts cover none, and a font that claims a single one of the CJK
/// languages in its OS/2 code page ranges only covers those of them with
/// as many charset leaves as that one.
pub(super) fn face_languages(data: &[u8], index: u32) -> Vec<String> {
    let Ok(face) = ttf_parser::Face::parse(data, index) else { return Vec::new() };
    let Some(exclusive) = exclusive_leaves(&face) else { return Vec::new() };
    ORTHOGRAPHIES.iter().filter(|orthography| covers(&face, exclusive, orthography)).map(|(lang, ..)| (*lang).to_owned()).collect()
}

/// Whether a face covers one orthography, as in [`face_languages`].
fn face_covers(data: &[u8], index: u32, orthography: &Orthography) -> bool {
    let Ok(face) = ttf_parser::Face::parse(data, index) else { return false };
    exclusive_leaves(&face).is_some_and(|exclusive| covers(&face, exclusive, orthography))
}

/// What [`face_languages`] needs to know of a face besides its character
/// map: `None` if it covers no orthography, else the number of charset
/// leaves of the CJK language that the face claims alone, if any.
fn exclusive_leaves(face: &ttf_parser::Face) -> Option<Option<usize>> {
    let cmap = face.tables().cmap?;
    let subtables = || cmap.subtables.into_iter();
    // FreeType selects a Unicode character map, or else a symbol one.
    let symbol =
        !subtables().any(|t| t.is_unicode()) && subtables().any(|t| t.platform_id == ttf_parser::PlatformId::Windows && t.encoding_id == 0);
    if symbol {
        return None;
    }
    // FcLangIsExclusiveFromOs2
    let os2 = face.raw_face().table(ttf_parser::Tag::from_bytes(b"OS/2"));
    let version = os2.and_then(|t| t.get(0..2)).map(|v| u16::from_be_bytes([v[0], v[1]]));
    let code_pages = os2.and_then(|t| t.get(78..82)).map(|v| u32::from_be_bytes([v[0], v[1], v[2], v[3]]));
    let mut exclusive = None;
    if let (Some(version), Some(code_pages)) = (version, code_pages)
        && version >= 1
        && version != 0xffff
    {
        for &(bit, _, leaves) in EXCLUSIVE_LANGUAGES {
            if code_pages & (1 << bit) != 0 {
                if exclusive.is_some() {
                    exclusive = None;
                    break;
                }
                exclusive = Some(leaves);
            }
        }
    }
    Some(exclusive)
}

/// Whether a face that is not a symbol font covers an orthography.
fn covers(face: &ttf_parser::Face, exclusive: Option<usize>, (lang, leaves, ranges): &Orthography) -> bool {
    // Upstream compares the numbers of leaves only.
    let excluded = exclusive
        .is_some_and(|wanted| EXCLUSIVE_LANGUAGES.iter().any(|&(_, l, _)| lang_compare(lang, l) == LangResult::Equal) && *leaves != wanted);
    let has = |c: u32| char::from_u32(c).and_then(|c| face.glyph_index(c)).is_some_and(|g| g.0 != 0);
    !excluded && ranges.iter().all(|&(first, last)| (first..=last).all(has))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_compare() {
        assert!(lang_compare("ja", "ja") == LangResult::Equal);
        assert!(lang_compare("en-us", "en") == LangResult::DifferentTerritory);
        assert!(lang_compare("mn", "mn-mn") == LangResult::DifferentTerritory);
        assert!(lang_compare("mn", "mni") == LangResult::DifferentLang);
        assert!(lang_compare("xx", "en") == LangResult::DifferentLang);
        assert!(lang_compare("", "en") == LangResult::DifferentLang);
    }

    #[test]
    fn orthographies() {
        let ja = ORTHOGRAPHIES.iter().find(|(lang, ..)| *lang == "ja").expect("ja");
        // Hiragana is part of it, ASCII punctuation is not.
        assert!(ja.2.iter().any(|&(first, last)| (first..=last).contains(&0x304f)));
        assert!(!ja.2.iter().any(|&(first, last)| (first..=last).contains(&0x28)));
        // Every language Pango tags Latin text with has an orthography.
        assert!(ORTHOGRAPHIES.iter().any(|(lang, ..)| lang_compare(DEFAULT_LANGUAGE, lang) != LangResult::DifferentLang));
    }

    #[test]
    fn style_words() {
        assert_eq!(contains_word("Oblique", &SLANT_WORDS), Some(FC_SLANT_OBLIQUE));
        assert_eq!(contains_word("Fett, Kursiv", &SLANT_WORDS), Some(FC_SLANT_ITALIC));
        assert_eq!(contains_word("Regular", &SLANT_WORDS), None);
        // Blanks do not count, and the first word of the list wins.
        assert_eq!(contains_word("Semi Bold", &WEIGHT_WORDS), Some(180.0));
        assert_eq!(contains_word("Extra Light", &WEIGHT_WORDS), Some(40.0));
        assert_eq!(contains_word("Semi Condensed", &WIDTH_WORDS), Some(87.0));
        // "ultra" only as a whole word.
        assert_eq!(contains_word("Ultra", &WEIGHT_WORDS), Some(205.0));
        assert_eq!(contains_word("Ultra-Wide", &WEIGHT_WORDS), Some(205.0));
        assert_eq!(contains_word("Ultrawide", &WEIGHT_WORDS), None);
    }

    #[test]
    fn styles_of_faces() {
        // The values `fc-query` gives.
        let style = |file: &str| {
            let data = std::fs::read(format!("{}/data/fonts/otf/{file}", env!("CARGO_MANIFEST_DIR"))).expect("font file");
            let style = face_style(&data, 0).expect("face style");
            (style.slant, style.weight, style.width)
        };
        assert_eq!(style("C059-BdIta.otf"), (100.0, 200.0, 100.0));
        assert_eq!(style("NimbusSans-Italic.otf"), (100.0, 80.0, 100.0));
        assert_eq!(style("emmentaler-20.otf"), (0.0, 80.0, 100.0));
        assert_eq!(style("texgyrecursor-bold.otf"), (0.0, 200.0, 100.0));
    }
}
