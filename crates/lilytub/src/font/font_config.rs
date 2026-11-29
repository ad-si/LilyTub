//! Finding fonts (lily/font-config.cc and the Fontconfig calls in
//! lily/all-font-metrics.cc), with `fontdb` in the place of Fontconfig.
//!
//! What is kept of Fontconfig's behaviour:
//!
//! * LilyPond's own configuration files are read (the `<alias>` and
//!   `<dir>` elements); the system's default configuration, which
//!   upstream loads between them, is replaced by `fontdb`'s knowledge of
//!   the system font directories and by the rules of Fontconfig's stock
//!   configuration that pick generic families (`45-latin.conf`,
//!   `48-guessfamily.conf`, `49-sansserif.conf`) and the lists those
//!   stand for (`60-generic.conf`, `60-latin.conf`,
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
//!   request, then by whether they cover the language of the text (as
//!   Fontconfig works it out from its orthographies, `fc_lang_data`),
//!   then by the weakly bound families, slant, weight, width and font
//!   version.  Fonts of families that were not asked for and tie on all
//!   that come in an order that is deterministic but not Fontconfig's.
//! * A character missing in the best font is taken from the first font,
//!   in that order, that has it.
//!
//! System fonts are only scanned when a request cannot be answered from
//! LilyPond's own font directory.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use super::face::{self, FontFace};
use super::fc_generic_data::GENERIC_FAMILY_CLASSES;
use super::fc_lang_data::{EXCLUSIVE_LANGUAGES, ORTHOGRAPHIES};
use super::font_cache::FontCache;
use super::pango_description::{
    PANGO_STYLE_ITALIC, PANGO_STYLE_NORMAL, PANGO_STYLE_OBLIQUE, PANGO_WEIGHT_NORMAL, PANGO_WIDTH_NORMAL, PangoFontDescription,
};
use crate::{program_option, warn};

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
    slant: f64,
    weight: f64,
    width: f64,
    /// Fontconfig's `fontversion` (the 'head' table's font revision);
    /// found out when first needed.
    font_version: Cell<Option<u32>>,
    /// The orthographies the face covers; found out when first needed.
    languages: OnceCell<Vec<String>>,
    /// The face's generic families (`FC_GENERIC_FAMILY`), bit `v` for
    /// the value `v`; found out when first needed.
    generic_families: OnceCell<u16>,
}

/// The fonts matching a request, best first (a `PangoFontset`); the
/// order is worked out as far as it is needed.
pub struct FontSet {
    families: Vec<String>,
    /// Whether each family is bound strongly.
    strong: Vec<bool>,
    /// The generic family of the request (`FC_GENERIC_FAMILY`), if any.
    generic: Option<u8>,
    /// The language of the text (Pango's `FC_LANG`).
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
/// and within groups of equal score (`group_ends`) by font version as
/// far as `resolved` groups.
struct FaceOrder {
    faces: Rc<Vec<FaceEntry>>,
    /// The rank of faces of none of the requested families.
    unrelated_rank: usize,
    /// The rank of each face's family in the request.
    ranks: Vec<usize>,
    order: RefCell<Vec<usize>>,
    group_ends: Vec<usize>,
    resolved: Cell<usize>,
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

/// The well-known families that `45-latin.conf` gives a generic family,
/// in the order of its rules.
const LATIN_GENERIC_FAMILIES: [(&str, &[&str]); 6] = [
    (
        "serif",
        &[
            "Bitstream Vera Serif",
            "Cambria",
            "Constantia",
            "DejaVu Serif",
            "Elephant",
            "Garamond",
            "Georgia",
            "Liberation Serif",
            "Luxi Serif",
            "MS Serif",
            "Nimbus Roman No9 L",
            "Nimbus Roman",
            "Palatino Linotype",
            "Thorndale AMT",
            "Thorndale",
            "Times New Roman",
            "Times",
        ],
    ),
    (
        "sans-serif",
        &[
            "Albany AMT",
            "Albany",
            "Arial Unicode MS",
            "Arial",
            "Bitstream Vera Sans",
            "Britannic",
            "Calibri",
            "Candara",
            "Century Gothic",
            "Corbel",
            "DejaVu Sans",
            "Helvetica LT Std",
            "Helvetica",
            "Haettenschweiler",
            "Liberation Sans",
            "MS Sans Serif",
            "Nimbus Sans L",
            "Nimbus Sans",
            "Luxi Sans",
            "Tahoma",
            "Trebuchet MS",
            "Twentieth Century",
            "Verdana",
        ],
    ),
    (
        "monospace",
        &[
            "Andale Mono",
            "Bitstream Vera Sans Mono",
            "Consolas",
            "Courier New",
            "Courier Std",
            "Courier",
            "Cumberland AMT",
            "Cumberland",
            "DejaVu Sans Mono",
            "Fixedsys",
            "Inconsolata",
            "Liberation Mono",
            "Luxi Mono",
            "Nimbus Mono L",
            "Nimbus Mono",
            "Nimbus Mono PS",
            "Terminal",
        ],
    ),
    ("fantasy", &["Bauhaus Std", "Cooper Std", "Copperplate Gothic Std", "Impact"]),
    ("cursive", &["Comic Sans MS", "ITC Zapf Chancery Std", "Zapfino"]),
    ("system-ui", &["Cantarell", "Noto Sans UI", "Segoe UI", "Segoe UI Historic", "Segoe UI Symbol"]),
];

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

fn fc_width_of_stretch(stretch: fontdb::Stretch) -> f64 {
    match stretch {
        fontdb::Stretch::UltraCondensed => 50.0,
        fontdb::Stretch::ExtraCondensed => 63.0,
        fontdb::Stretch::Condensed => 75.0,
        fontdb::Stretch::SemiCondensed => 87.0,
        fontdb::Stretch::Normal => 100.0,
        fontdb::Stretch::SemiExpanded => 113.0,
        fontdb::Stretch::Expanded => 125.0,
        fontdb::Stretch::ExtraExpanded => 150.0,
        fontdb::Stretch::UltraExpanded => 200.0,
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
        config.font_dirs.borrow_mut().push(dir);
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
                "dir" => self.font_dirs.borrow_mut().push(element.text.trim().to_owned()),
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

    /// `FcConfigAppFontAddDir`.
    pub fn add_font_directory(&self, name: &str) -> bool {
        if !crate::file_path::is_dir(name) {
            return false;
        }
        self.font_dirs.borrow_mut().push(name.to_owned());
        self.invalidate();
        true
    }

    /// `FcConfigAppFontAddFile`.
    pub fn add_font_file(&self, name: &str) -> bool {
        if face::num_faces(name).is_err() {
            return false;
        }
        self.font_files.borrow_mut().push(name.to_owned());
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
            let file_name = path.to_string_lossy().into_owned();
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
                slant: match info.style {
                    fontdb::Style::Normal => 0.0,
                    fontdb::Style::Italic => 100.0,
                    fontdb::Style::Oblique => 110.0,
                },
                weight: fc_weight(f64::from(info.weight.0)),
                width: fc_width_of_stretch(info.stretch),
                font_version: Cell::new(None),
                languages: self
                    .cache
                    .borrow()
                    .languages(path, info.index)
                    .map(<[String]>::to_vec)
                    .map_or_else(OnceCell::new, OnceCell::from),
                generic_families: OnceCell::new(),
            });
        }
        *self.faces.borrow_mut() = Rc::new(faces);
    }

    /// The faces known so far; application fonts come first.
    fn faces(&self, with_system: bool) -> Rc<Vec<FaceEntry>> {
        let need_system = with_system && !self.emmentaler && !self.system_loaded.get();
        if self.db.borrow().is_none() {
            let mut db = fontdb::Database::new();
            // WebAssembly has no system fonts: the generic families stand
            // for LilyPond's own text fonts, as the playground's CSS does.
            #[cfg(target_family = "wasm")]
            {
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
        // The stock configuration: well-known families get a generic
        // family at the end (`45-latin.conf`).
        for (generic, members) in LATIN_GENERIC_FAMILIES {
            if members.iter().any(|member| list.iter().any(|(f, _)| normalize_family(f) == normalize_family(member))) {
                list.push(((*generic).to_owned(), false));
            }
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
        // (aliases of the stock configuration) are bound weakly.
        let mut expanded = Vec::new();
        for (family, strong) in list {
            let normalized = normalize_family(&family);
            if is_generic(&normalized) {
                expanded.extend(generic_family_preferences(&normalized).iter().map(|f| (normalize_family(f), false)));
                if let Some(db) = self.db.borrow().as_ref() {
                    let generic = match normalized.as_str() {
                        "serif" => fontdb::Family::Serif,
                        "monospace" | "mono" => fontdb::Family::Monospace,
                        "cursive" => fontdb::Family::Cursive,
                        "fantasy" => fontdb::Family::Fantasy,
                        _ => fontdb::Family::SansSerif,
                    };
                    expanded.push((normalize_family(db.family_name(&generic)), false));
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

    fn languages<'a>(&self, entry: &'a FaceEntry) -> &'a [String] {
        entry
            .languages
            .get_or_init(|| self.db.borrow().as_ref().and_then(|db| db.with_face_data(entry.id, face_languages)).unwrap_or_default())
    }

    /// `FcCompareLang` of the language of a font set with a face's
    /// languages (`FcLangSetHasLang`): 0 if the face covers it, 1 if it
    /// covers the language of another territory, 2 otherwise.
    fn language_score(&self, set: &FontSet, entry: &FaceEntry) -> u8 {
        // No face covers a language without an orthography; that spares
        // opening the files.
        if !ORTHOGRAPHIES.iter().any(|(lang, ..)| lang_compare(set.language, lang) != LangResult::DifferentLang) {
            return 2;
        }
        let covered = self.languages(entry);
        ORTHOGRAPHIES
            .iter()
            .filter(|(lang, ..)| covered.iter().any(|c| c == lang))
            .map(|(lang, ..)| match lang_compare(set.language, lang) {
                LangResult::Equal => 0,
                LangResult::DifferentTerritory => 1,
                LangResult::DifferentLang => 2,
            })
            .min()
            .unwrap_or(2)
    }

    fn has_char(&self, entry: &FaceEntry, c: char) -> bool {
        self.db
            .borrow()
            .as_ref()
            .and_then(|db| {
                db.with_face_data(entry.id, |data, index| ttf_parser::Face::parse(data, index).is_ok_and(|f| f.glyph_index(c).is_some()))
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

    /// The position of a face in the order of `FcFontSort`: the rank of
    /// its strongly bound family, whether it has the generic family of
    /// the request, its coverage of the language, the rank of its weakly
    /// bound family, then the distances in slant, weight and width (the
    /// font version comes last, see `order_group`).
    fn score(&self, set: &FontSet, entry: &FaceEntry) -> (usize, u8, u8, usize, f64, f64, f64) {
        (
            Self::family_rank(set, entry, true),
            self.generic_score(set, entry),
            self.language_score(set, entry),
            Self::family_rank(set, entry, false),
            (entry.slant - set.slant).abs(),
            (entry.weight - set.weight).abs(),
            (entry.width - set.width).abs(),
        )
    }

    /// The order of `FcFontSort` of `faces` for `set`, as far as worked
    /// out.
    fn face_order(&self, set: &FontSet, faces: &Rc<Vec<FaceEntry>>) -> Rc<FaceOrder> {
        if let Some(known) = set.orders.borrow().iter().find(|known| Rc::ptr_eq(&known.faces, faces)) {
            return known.clone();
        }
        let scores: Vec<_> = faces.iter().map(|entry| self.score(set, entry)).collect();
        let cmp = |i: usize, j: usize| {
            let (sa, sb) = (&scores[i], &scores[j]);
            (sa.0, sa.1, sa.2, sa.3)
                .cmp(&(sb.0, sb.1, sb.2, sb.3))
                .then(sa.4.total_cmp(&sb.4))
                .then(sa.5.total_cmp(&sb.5))
                .then(sa.6.total_cmp(&sb.6))
        };
        let mut order: Vec<usize> = (0..faces.len()).collect();
        order.sort_by(|&i, &j| cmp(i, j));
        let mut group_ends: Vec<usize> = (1..order.len()).filter(|&k| cmp(order[k - 1], order[k]).is_ne()).collect();
        if !order.is_empty() {
            group_ends.push(order.len());
        }
        let known = Rc::new(FaceOrder {
            faces: faces.clone(),
            unrelated_rank: set.families.len(),
            ranks: faces.iter().map(|entry| Self::rank(set, entry)).collect(),
            order: RefCell::new(order),
            group_ends,
            resolved: Cell::new(0),
        });
        set.orders.borrow_mut().push(known.clone());
        known
    }

    /// Calls `found` on the faces in the order of `FcFontSort` for `set`
    /// until it returns something.
    fn find_in_order<T>(&self, set: &FontSet, faces: &Rc<Vec<FaceEntry>>, mut found: impl FnMut(&FaceEntry) -> Option<T>) -> Option<T> {
        let known = self.face_order(set, faces);
        let mut start = 0;
        for (k, &end) in known.group_ends.iter().enumerate() {
            if known.resolved.get() == k {
                self.order_group(&known, start, end);
                known.resolved.set(k + 1);
            }
            let group = known.order.borrow()[start..end].to_vec();
            if let Some(result) = group.iter().find_map(|&i| found(&faces[i])) {
                return Some(result);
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
        self.find_in_order(set, faces, |entry| {
            if c.is_some_and(|c| !self.has_char(entry, c)) {
                return None;
            }
            Some((Self::rank(set, entry), face::try_open_face(&entry.file_name, entry.index).ok()?))
        })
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

    /// The font Pango's itemiser picks for a character: the first font
    /// of the font set that has it, or else the best font.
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

/// The orthographies a face covers, as Fontconfig works them out when it
/// scans the face (`FcFreeTypeQueryFaceInternal`, `FcLangSetFromCharSet`):
/// those of which the Unicode character map has every character.  Symbol
/// fonts cover none, and a font that claims a single one of the CJK
/// languages in its OS/2 code page ranges only covers those of them with
/// as many charset leaves as that one.
pub(super) fn face_languages(data: &[u8], index: u32) -> Vec<String> {
    let Ok(face) = ttf_parser::Face::parse(data, index) else { return Vec::new() };
    let Some(cmap) = face.tables().cmap else { return Vec::new() };
    let subtables = || cmap.subtables.into_iter();
    // FreeType selects a Unicode character map, or else a symbol one.
    let symbol =
        !subtables().any(|t| t.is_unicode()) && subtables().any(|t| t.platform_id == ttf_parser::PlatformId::Windows && t.encoding_id == 0);
    if symbol {
        return Vec::new();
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
    let has = |c: u32| char::from_u32(c).and_then(|c| face.glyph_index(c)).is_some_and(|g| g.0 != 0);
    ORTHOGRAPHIES
        .iter()
        .filter(|(lang, leaves, ranges)| {
            // Upstream compares the numbers of leaves only.
            let excluded = exclusive.is_some_and(|wanted| {
                EXCLUSIVE_LANGUAGES.iter().any(|&(_, l, _)| lang_compare(lang, l) == LangResult::Equal) && *leaves != wanted
            });
            !excluded && ranges.iter().all(|&(first, last)| (first..=last).all(has))
        })
        .map(|(lang, ..)| (*lang).to_owned())
        .collect()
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
}
