//! The interface to all fonts, both the music fonts and the fonts loaded
//! for text (lily/all-font-metrics.cc, lily/all-font-metrics-scheme.cc,
//! lily/font-config-scheme.cc).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use lilytub_scheme::{R, Value, port, prim};

use super::FontMetric;
use super::font_config::FontConfig;
use super::open_type_font::OpenTypeFont;
use super::pango_description::PangoFontDescription;
use super::pango_font::PangoFont;
use crate::scm::{assert_type, type_error};
use crate::{file_path, warn};

/// `All_font_metrics`.
pub struct AllFontMetrics {
  otf_dict: RefCell<HashMap<String, &'static FontMetric>>,
  pango_dict: RefCell<HashMap<String, &'static FontMetric>>,
  /// Created when a text font is first asked for.
  font_config: RefCell<Option<Rc<FontConfig>>>,
  font_config_has_app_fonts: Cell<bool>,
  /// The music fonts `add_music_text_font` has looked for.
  music_text_fonts: RefCell<HashSet<String>>,
}

thread_local! {
  /// `all_fonts_global`.
  static ALL_FONTS_GLOBAL: RefCell<Option<Rc<AllFontMetrics>>> = const { RefCell::new(None) };
  /// The configuration for the Emmentaler fonts never changes, so it
  /// is shared by all sessions.
  static EMMENTALER_FONT_CONFIG: RefCell<Option<Rc<FontConfig>>> = const { RefCell::new(None) };
}

impl AllFontMetrics {
  /// A previous object (from the last input file) hands over its font
  /// configuration unless application fonts were added to it, which
  /// must not leak into the next file.
  fn new(previous: Option<&AllFontMetrics>) -> AllFontMetrics {
    let font_config = match previous {
      Some(p) if !p.font_config_has_app_fonts.get() => {
        p.font_config.borrow_mut().take()
      }
      _ => None,
    };
    AllFontMetrics {
      otf_dict: RefCell::new(HashMap::new()),
      pango_dict: RefCell::new(HashMap::new()),
      font_config: RefCell::new(font_config),
      font_config_has_app_fonts: Cell::new(false),
      music_text_fonts: RefCell::new(HashSet::new()),
    }
  }

  /// The font configuration.  Upstream builds it in the constructor;
  /// here that waits until it is needed, because most runs of the
  /// tests and tools never set text.
  pub fn font_config(&self) -> Rc<FontConfig> {
    self
      .font_config
      .borrow_mut()
      .get_or_insert_with(|| Rc::new(FontConfig::new(false)))
      .clone()
  }

  fn emmentaler_font_config() -> Rc<FontConfig> {
    EMMENTALER_FONT_CONFIG.with(|c| {
      c.borrow_mut()
        .get_or_insert_with(|| Rc::new(FontConfig::new(true)))
        .clone()
    })
  }

  /// `All_font_metrics::find_pango_font`.  The cache key is the file
  /// name form of the description alone: a second request with another
  /// output scale gets the font made for the first.
  pub fn find_pango_font(
    &self,
    description: &PangoFontDescription,
    is_emmentaler: bool,
    output_scale: f64,
  ) -> &'static FontMetric {
    let pango_fn = description.to_filename();
    if let Some(found) = self.pango_dict.borrow().get(&pango_fn).copied() {
      return found;
    }
    warn::debug_output(&format!("[{pango_fn}"), true, "");
    let config = if is_emmentaler {
      Self::emmentaler_font_config()
    } else {
      self.font_config()
    };
    let pf = PangoFont::make(config, description, output_scale);
    self.pango_dict.borrow_mut().insert(pango_fn, pf);
    warn::debug_output("]", false, "");
    pf.set_description(Value::cons(Value::FALSE, Value::real(1.0)));
    pf
  }

  /// `All_font_metrics::find_otf_font`: the font `NAME.otf` from the
  /// search path.
  pub fn find_otf_font(&self, name: &str) -> R<&'static FontMetric> {
    if let Some(found) = self.otf_dict.borrow().get(name).copied() {
      return Ok(found);
    }
    let file_name = file_path::find(&format!("{name}.otf"));
    if file_name.is_empty() {
      warn::error(
        &format!(
          "cannot find font '{name}' (search path: {})",
          file_path::to_string()
        ),
        "",
      );
    }
    warn::debug_output(&format!("[{file_name}"), true, "");
    let ret = OpenTypeFont::open(&file_name)?;
    warn::debug_output("]", false, "");
    ret.set_description(Value::cons(Value::str(name), Value::real(1.0)));
    self.otf_dict.borrow_mut().insert(name.to_owned(), ret);
    Ok(ret)
  }

  fn font_config_changed(&self) {
    // This configuration now contains application fonts and must not
    // be reused for the next input file.
    self.font_config_has_app_fonts.set(true);
  }

  pub fn display_fonts(&self) -> String {
    self.font_config().display_fonts()
  }

  pub fn get_font_file(&self, name: &str) -> String {
    self.font_config().get_font_file(name)
  }

  pub fn add_font_directory(&self, name: &str) {
    if !self.font_config().add_font_directory(name) {
      warn::error(&format!("failed adding font directory: {name}"), "");
    }
    warn::debug_output(&format!("Adding font directory: {name}"), true, "");
    self.font_config_changed();
  }

  pub fn add_font_file(&self, name: &str) {
    if !self.font_config().add_font_file(name) {
      warn::error(&format!("failed adding font file: {name}"), "");
    }
    warn::debug_output(&format!("Adding font file: {name}"), true, "");
    self.font_config_changed();
  }

  /// Makes the music font `NAME.otf` from the search path known to the
  /// font configuration for text.  The `fetaText` glyphs of a music font
  /// (time signatures, fingerings, `\number`) are set as text in the
  /// font family `NAME`, which upstream only finds in LilyPond's own
  /// font directory: an alternative music font in an `-I` directory
  /// gave its `fetaMusic` glyphs but fell back to a text font for these.
  pub fn add_music_text_font(&self, name: &str) {
    if !self.music_text_fonts.borrow_mut().insert(name.to_owned()) {
      return;
    }
    let file_name = file_path::find(&format!("{name}.otf"));
    if !file_name.is_empty() && !self.font_config().has_font_file(&file_name) {
      self.add_font_file(&file_name);
    }
  }
}

/// `ly:reset-all-fonts`.
pub fn reset_all_fonts() {
  ALL_FONTS_GLOBAL.with(|global| {
    let mut global = global.borrow_mut();
    let new = AllFontMetrics::new(global.as_deref());
    *global = Some(Rc::new(new));
  });
}

/// `all_fonts_global`.  Upstream requires `ly:reset-all-fonts` to have
/// run, which the Scheme runtime sees to; here the object is made on
/// demand if it has not.
pub fn all_fonts_global() -> Rc<AllFontMetrics> {
  ALL_FONTS_GLOBAL.with(|global| {
    global
      .borrow_mut()
      .get_or_insert_with(|| Rc::new(AllFontMetrics::new(None)))
      .clone()
  })
}

fn string_arg(subr: &str, v: Value) -> R<String> {
  assert_type(v.is_string(), subr, 1, v, "string")?;
  Ok(v.as_string().unwrap_or_default())
}

pub(crate) fn init() {
  prim!("ly:reset-all-fonts", 0, 0, false, |_| {
    reset_all_fonts();
    Ok(Value::UNSPECIFIED)
  });
  prim!("ly:system-font-load", 1, 0, false, |a| {
    let name = string_arg("ly_system_font_load", a[0])?;
    Ok(all_fonts_global().find_otf_font(&name)?.value())
  });
  prim!("ly:font-config-get-font-file", 1, 0, false, |a| {
    let name = string_arg("ly_font_config_get_font_file", a[0])?;
    Ok(Value::str(&all_fonts_global().get_font_file(&name)))
  });
  prim!("ly:font-config-display-fonts", 0, 1, false, |a| {
    let use_port = match a.first().copied().filter(|v| !v.is_undefined()) {
      Some(p) => p,
      None => port::current_error_port(),
    };
    let Some(out) = port::as_port(use_port) else {
      return type_error("ly_font_config_display_fonts", 1, use_port, "port");
    };
    out.write_str(&all_fonts_global().display_fonts())?;
    Ok(Value::UNSPECIFIED)
  });
  prim!("ly:font-config-add-directory", 1, 0, false, |a| {
    let dir = string_arg("ly_font_config_add_directory", a[0])?;
    all_fonts_global().add_font_directory(&dir);
    Ok(Value::UNSPECIFIED)
  });
  prim!("ly:font-config-add-font", 1, 0, false, |a| {
    let font = string_arg("ly_font_config_add_font", a[0])?;
    all_fonts_global().add_font_file(&font);
    Ok(Value::UNSPECIFIED)
  });
}
