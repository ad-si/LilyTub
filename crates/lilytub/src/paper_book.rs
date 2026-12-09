//! The typeset and performed result of a book or book part, and its
//! output (lily/paper-book.cc, lily/paper-book-scheme.cc,
//! lily/paper-system.cc, and `scale_output_def` of lily/paper-def.cc).

use std::cell::Cell;

use lilytub_scheme::{Object, R, Value, apply, error, intern, prim, sym};

use crate::book::PageMarker;
use crate::geometry::{Axis, DOWN, LEFT, RIGHT, UP, is_number_pair};
use crate::geometry::{Box as BBox, Interval, Offset};
use crate::grob::Grob;
use crate::layout::page_layout_problem::PageLayoutProblem;
use crate::ly_module::is_module;
use crate::music_output::as_music_output;
use crate::output_def::{OutputDef, as_output_def};
use crate::paper_score::as_paper_score;
use crate::parser::support::is_markup_list;
use crate::prob::{Prob, as_prob};
use crate::scm::{assert_smob, to_bool, to_real};
use crate::skyline::Skyline;
use crate::stencil::{Stencil, as_stencil};
use crate::stencil_integral::skylines_from_stencil;
use crate::{global, lily, program_option, scm_var, time_tracer, warn};

/// `scale_output_def`: a copy of the output definition with its
/// dimensions scaled.
pub fn scale_output_def(
  o: &'static OutputDef,
  amount: f64,
) -> R<&'static OutputDef> {
  let new_pap =
    apply(lily!("scale-layout"), &[o.value(), Value::real(amount)])?;
  match as_output_def(new_pap) {
    Some(def) => Ok(def),
    None => {
      crate::scm::type_error("scale_output_def", 0, new_pap, "Output_def")
    }
  }
}

pub use crate::font::paper_def::output_scale;

pub fn get_output_backend_name() -> String {
  let name = program_option::get_option("backend")
    .symbol_name()
    .unwrap_or("")
    .to_owned();
  if name == "eps" { "ps".to_owned() } else { name }
}

fn get_program_option(name: &str) -> bool {
  to_bool(program_option::get_option(name))
}

pub fn make_paper_system(immutable_init: Value) -> &'static Prob {
  Prob::new(sym!("paper-system"), immutable_init)
}

/// The footnotes embedded in a stencil expression.
pub fn get_footnotes(expr: Value) -> R {
  let Some(p) = expr.as_pair() else {
    return Ok(Value::NIL);
  };
  let head = p.car();
  if head == sym!("delay-stencil-evaluation") {
    return Ok(Value::NIL);
  }
  if head == sym!("combine-stencil") {
    let mut out = Vec::new();
    for x in p.cdr().iter() {
      out.extend(get_footnotes(x)?.iter());
    }
    return Ok(Value::list(&out));
  }
  if head == sym!("translate-stencil") {
    return get_footnotes(p.cdr().cdr()?.car()?);
  }
  if head == sym!("footnote") {
    return Ok(Value::list(&[p.cdr()]));
  }
  Ok(Value::NIL)
}

/// Sets the stencil of a paper system; its `Y-extent` property, if set,
/// overrides the stencil's height.
pub fn paper_system_set_stencil(prob: &Prob, s: Stencil) {
  let yext = prob.get_property(sym!("Y-extent"));
  let s = if is_number_pair(yext) {
    let mut b: BBox = s.extent_box();
    b[Axis::Y] = Interval::from_value(yext);
    Stencil::new(b, s.expr())
  } else {
    s
  };
  prob.set_property(sym!("stencil"), s.to_value());
}

pub struct PaperBook {
  me: Cell<Value>,
  systems: Cell<Value>,
  pages: Cell<Value>,
  performances: Cell<Value>,
  print_elements: Cell<Value>,
  print_bookparts: Cell<bool>,
  parent: Option<&'static PaperBook>,
  paper: &'static OutputDef,
  pub header: Cell<Value>,
  pub header_0: Cell<Value>,
}

impl Object for PaperBook {
  fn type_name(&self) -> &'static str {
    "Paper_book"
  }
}

pub fn as_paper_book(v: Value) -> Option<&'static PaperBook> {
  v.downcast::<PaperBook>()
}

fn append(list: &Cell<Value>, item: Value) {
  let mut items = list.get().list_to_vec().unwrap_or_default();
  items.push(item);
  list.set(Value::list(&items));
}

fn output_formats() -> Vec<Value> {
  // Upstream conses the formats up, which reverses them.
  global::output_formats()
    .iter()
    .rev()
    .map(|f| Value::str(f))
    .collect()
}

/// The formats named in a comma-separated program option, sorted and
/// without duplicates, in the (reversed) order upstream builds them.
fn lilypond_book_output_formats(option: &str) -> Vec<Value> {
  let arg = program_option::get_option(option)
    .as_string()
    .unwrap_or_default();
  let mut formats: Vec<&str> =
    arg.split(',').filter(|f| !f.is_empty()).collect();
  formats.sort_unstable();
  formats.dedup();
  formats.iter().rev().map(|f| Value::str(f)).collect()
}

fn all_formats() -> Vec<Value> {
  let mut formats = output_formats();
  for option in ["tall-page-formats", "separate-page-formats"] {
    for f in lilypond_book_output_formats(option) {
      if !formats.iter().any(|g| lilytub_scheme::equal(*g, f)) {
        formats.insert(0, f);
      }
    }
  }
  formats
}

fn set_page_permission(sys: Value, symbol: Value, permission: Value) -> R<()> {
  if let Some(ps) = as_paper_score(sys) {
    if let Some(col) = ps.get_columns()?.last() {
      col.set_property(symbol, permission)?;
      // Upstream does not check that the column has a left piece.
      match col.find_prebroken_piece(LEFT) {
        Some(left) => left.set_property(symbol, permission)?,
        None => {
          return error::misc(
            "set_page_permission",
            "the last column of a score has no left piece",
            &[],
          );
        }
      }
    }
  } else if let Some(pb) = as_prob(sys) {
    pb.set_property(symbol, permission);
  }
  Ok(())
}

/// Reads the `breakbefore` field of a score's header and sets up the
/// preceding system spec `sys` to honour it.
fn set_system_penalty(sys: Value, header: Value) -> R<()> {
  if !is_module(header) {
    return Ok(());
  }
  let Some(force) =
    crate::ly_module::module_lookup(header, sym!("breakbefore"))
  else {
    return Ok(());
  };
  if force == Value::TRUE {
    set_page_permission(sys, sym!("page-break-permission"), sym!("force"))?;
    set_page_permission(sys, sym!("line-break-permission"), sym!("force"))?;
  } else if force == Value::FALSE {
    set_page_permission(sys, sym!("page-break-permission"), Value::NIL)?;
  }
  Ok(())
}

fn set_labels(sys: Value, labels: Value) -> R<()> {
  let append = |old: Value| {
    Value::list_with_tail(&old.list_to_vec().unwrap_or_default(), labels)
  };
  if let Some(ps) = as_paper_score(sys) {
    if let Some(col) = ps.get_columns()?.first() {
      col.set_property(
        sym!("labels"),
        append(col.get_property(sym!("labels"))?),
      )?;
      // Upstream does not check that the column has a right piece.
      match col.find_prebroken_piece(RIGHT) {
        Some(right) => right.set_property(
          sym!("labels"),
          append(right.get_property(sym!("labels"))?),
        )?,
        None => {
          return error::misc(
            "set_labels",
            "the first column of a score has no right piece",
            &[],
          );
        }
      }
    }
  } else if let Some(pb) = as_prob(sys) {
    pb.set_property(sym!("labels"), append(pb.get_property(sym!("labels"))));
  }
  Ok(())
}

impl PaperBook {
  pub fn new(
    paper: &'static OutputDef,
    parent_part: Option<&'static PaperBook>,
  ) -> R<&'static PaperBook> {
    let scale = to_real(
      paper.c_variable("output-scale").unwrap_or(Value::UNDEFINED),
      0.0,
    );
    let scaled = scale_output_def(paper, scale)?;
    if let Some(parent) = parent_part {
      scaled.set_parent(Some(parent.paper));
    }
    let v = Value::foreign(PaperBook {
      me: Cell::new(Value::FALSE),
      systems: Cell::new(Value::FALSE),
      pages: Cell::new(Value::FALSE),
      performances: Cell::new(Value::NIL),
      print_elements: Cell::new(Value::NIL),
      print_bookparts: Cell::new(false),
      parent: parent_part,
      paper: scaled,
      header: Cell::new(Value::NIL),
      header_0: Cell::new(Value::NIL),
    });
    let pb = v.downcast::<PaperBook>().expect("paper book");
    pb.me.set(v);
    Ok(pb)
  }

  pub fn value(&self) -> Value {
    self.me.get()
  }

  pub fn paper(&self) -> &'static OutputDef {
    self.paper
  }

  pub fn top_paper(&self) -> &'static OutputDef {
    let mut paper = self.paper;
    while let Some(parent) = paper.parent() {
      paper = parent;
    }
    paper
  }

  pub fn add_score(&self, s: Value) {
    append(&self.print_elements, s);
  }

  pub fn add_bookpart(&self, p: Value) {
    self.print_bookparts.set(true);
    append(&self.print_elements, p);
  }

  pub fn add_performance(&self, s: Value) {
    append(&self.performances, s);
  }

  pub fn performances(&self) -> Value {
    self.performances.get()
  }

  /// The header modules of this book (part) and the books around it,
  /// innermost first.
  pub fn get_scopes(&self) -> Value {
    let mut scopes = match self.parent {
      Some(parent) => parent.get_scopes(),
      None => Value::NIL,
    };
    if is_module(self.header.get()) {
      scopes = Value::cons(self.header.get(), scopes);
    }
    scopes
  }

  /// Writes the MIDI files and lays out the pages; returns the number
  /// of pages.
  fn output_aux(
    &'static self,
    output_channel: Value,
    is_last: bool,
    first_page_number: &mut i64,
    first_performance_number: &mut i64,
  ) -> R<i64> {
    let mut page_number = 0;
    if self.performances.get().is_pair() {
      let _slice = time_tracer::log_scope("midi");
      apply(
        lily!("write-performances-midis"),
        &[
          self.performances(),
          output_channel,
          Value::int(*first_performance_number),
        ],
      )?;
      *first_performance_number +=
        self.performances.get().list_len().unwrap_or(0) as i64;
    }
    if self.print_bookparts.get() {
      let elements =
        self.print_elements.get().list_to_vec().unwrap_or_default();
      for (i, p) in elements.iter().enumerate() {
        if let Some(part) = as_paper_book(*p) {
          let is_last_part = is_last && i + 1 == elements.len();
          page_number += part.output_aux(
            output_channel,
            is_last_part,
            first_page_number,
            first_performance_number,
          )?;
        }
      }
    } else {
      if self.print_elements.get().is_nil() {
        return Ok(0);
      }
      let per_bookpart = to_bool(
        self
          .paper
          .lookup_variable(sym!("bookpart-level-page-numbering"))
          .unwrap_or(Value::FALSE),
      );
      if !per_bookpart {
        self.paper.set_variable(
          sym!("first-page-number"),
          Value::int(*first_page_number),
        );
      }
      self
        .paper
        .set_variable(sym!("is-last-bookpart"), Value::bool(is_last));
      // Generates all stencils, which triggers font loads.
      page_number = self.pages()?.list_len().unwrap_or(0) as i64;
      if !per_bookpart {
        *first_page_number += page_number;
      }
    }
    Ok(page_number)
  }

  pub fn output(&'static self, output_channel: Value) -> R<()> {
    let _slice =
      time_tracer::log_scope(&format!("Output {}", get_output_backend_name()));
    let mut first_page_number = match self.paper.c_variable("first-page-number")
    {
      Some(v) if crate::scm::is_integer(v) => crate::scm::to_i64(v),
      _ => 1,
    };
    let mut first_performance_number = 0;

    // FIXME upstream: the PostScript output needs a line-width; the
    // paper width is used when there is none.
    if self.paper.c_variable("line-width").is_none() {
      self.paper.set_variable(
        sym!("line-width"),
        self
          .paper
          .c_variable("paper-width")
          .unwrap_or(Value::UNDEFINED),
      );
    }
    if self.output_aux(
      output_channel,
      true,
      &mut first_page_number,
      &mut first_performance_number,
    )? == 0
    {
      return Ok(());
    }
    self.dump_header_fields(output_channel, false)?;

    let mut formats = output_formats();
    if get_program_option("print-pages") {
      let mut stencils = Vec::new();
      for page in self.pages()?.iter() {
        stencils.push(
          as_prob(page).map_or(Value::NIL, |p| p.get_property(sym!("stencil"))),
        );
      }
      self.output_stencils(
        output_channel,
        Value::list(&stencils),
        Value::list(&formats),
      )?;
    }
    if get_program_option("clip-systems") {
      let name_stencil_alist = apply(
        lily!("clipped-systems-stencils"),
        &[output_channel, self.systems()?],
      )?;
      // All formats are used; otherwise clipping would lose output.
      for p in name_stencil_alist.iter() {
        self.output_stencil(p.car()?, p.cdr()?, Value::list(&all_formats()))?;
      }
    }
    let png = Value::str("png");
    if !formats.iter().any(|f| lilytub_scheme::equal(*f, png)) {
      formats.insert(0, png);
    }
    let basename = output_channel.as_string().unwrap_or_default();
    if get_program_option("preview") {
      let stencil = apply(lily!("generate-preview-stencil"), &[self.value()])?;
      self.output_stencil(
        Value::string(format!("{basename}.preview")),
        stencil,
        Value::list(&formats),
      )?;
    }
    // -dcrop-spaced is a LilyTub extension; it takes the place of -dcrop.
    let crop_spaced = get_program_option("crop-spaced");
    if crop_spaced || get_program_option("crop") {
      let stencil = if crop_spaced {
        self.spaced_crop_stencil()?
      } else {
        apply(lily!("generate-crop-stencil"), &[self.value()])?
      };
      self.output_stencil(
        Value::string(format!("{basename}.cropped")),
        stencil,
        Value::list(&formats),
      )?;
    }
    if get_program_option("aux-files") {
      let count = Value::int(self.pages()?.list_len().unwrap_or(0) as i64);
      apply(
        lily!("write-lilypond-book-aux-files"),
        &[output_channel, count],
      )?;
    }
    Ok(())
  }

  /// The stencil of `-dcrop-spaced`, a LilyTub extension: like
  /// `generate-crop-stencil` (`-dcrop`), all systems and titles without
  /// the pages, but with the vertical spacing of the page layout between
  /// them instead of none.  The springs between them are at their natural
  /// length, as on a ragged-bottom page: pages that are filled to the
  /// bottom space their systems wider.
  fn spaced_crop_stencil(&'static self) -> R {
    let paper_systems = apply(lily!("relevant-book-systems"), &[self.value()])?
      .iter()
      .collect::<Vec<_>>();
    let lines: Vec<Value> = paper_systems
      .iter()
      .map(|&ps| {
        as_prob(ps)
          .map(|p| p.get_property(sym!("system-grob")))
          .filter(|&g| Grob::unsmob(g).is_some())
          .unwrap_or(ps)
      })
      .collect();
    let problem =
      PageLayoutProblem::new(Some(self), Value::FALSE, Value::list(&lines))?;
    let mut positions = problem.natural_positions()?.into_iter().peekable();

    let mut result = Stencil::default();
    // Everything placed so far, from below.
    let mut placed = Skyline::new(DOWN);
    let mut placed_any = false;
    // The height of the last line's bottom spaceable staff, and its
    // position in the page layout.
    let mut previous_bottom: Option<(f64, f64)> = None;
    for (&ps, &line) in paper_systems.iter().zip(&lines) {
      let Some(prob) = as_prob(ps) else { continue };
      let stencil_value = prob.get_property(sym!("stencil"));
      let Some(stencil) = as_stencil(stencil_value) else {
        continue;
      };
      // A system without a VerticalAxisGroup has no place in the layout.
      let position = positions.next_if(|p| p.line == line);

      // The heights of the first and last spaceable staff in the stencil.
      let refpoints =
        Interval::from_value(prob.get_property(sym!("staff-refpoint-extent")));
      let (top, bottom) =
        if Grob::unsmob(line).is_some() && !refpoints.is_empty() {
          (refpoints.at(UP), refpoints.at(DOWN))
        } else {
          (0.0, 0.0)
        };

      // The staves of a system are where its page put them, which is
      // further apart on a page filled to the bottom, and so are the
      // loose lines (lyrics, for example) between them and the next
      // system.  The skylines of the stencils keep those clear of the
      // next line.
      let skylines =
        skylines_from_stencil(stencil_value, Value::FALSE, Axis::X)?;
      let padding = match &position {
        _ if to_bool(prob.get_property(sym!("tight-spacing"))) => 0.0,
        Some(p) => p.padding,
        None => 0.0,
      };
      let by_spacing = match (&position, previous_bottom) {
        (Some(p), Some((height, layout))) => {
          Some(height - (p.top - layout) - top)
        }
        _ => None,
      };
      let by_skylines =
        placed_any.then(|| -(skylines[UP].distance(&placed, 0.0) + padding));
      let offset = match (by_spacing, by_skylines) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) | (None, Some(a)) => a,
        (None, None) => 0.0,
      };

      let mut below = skylines[DOWN].clone();
      below.raise(offset);
      placed.merge(&below);
      placed_any = true;
      previous_bottom = position.map(|p| (offset + bottom, p.bottom));
      result.add_stencil(&stencil.translated(Offset::new(0.0, offset))?);
    }
    Ok(result.to_value())
  }

  fn dump_header_fields(&self, basename: Value, classic: bool) -> R<()> {
    let mut scopes = Value::NIL;
    if classic && is_module(self.header_0.get()) {
      scopes = Value::cons(self.header_0.get(), scopes);
    }
    if is_module(self.header.get()) {
      scopes = Value::cons(self.header.get(), scopes);
    }
    let mut fields = Value::NIL;
    for field in global::dump_header_fieldnames() {
      fields = Value::cons(intern(&field), fields);
    }
    apply(lily!("output-scopes"), &[scopes, fields, basename])?;
    Ok(())
  }

  /// Output of the systems one by one, without page layout, as used by
  /// lilypond-book.
  pub fn classic_output(&'static self, output: Value) -> R<()> {
    let _slice = time_tracer::log_scope(&format!(
      "Output {} (classic)",
      get_output_backend_name()
    ));
    if self.performances.get().is_pair() {
      let _slice = time_tracer::log_scope("midi");
      apply(
        lily!("write-performances-midis"),
        &[self.performances(), output, Value::int(0)],
      )?;
    }
    // Generates all stencils, which triggers font loads.
    self.systems()?;
    self.dump_header_fields(output, true)?;
    let stencils = apply(lily!("generate-system-stencils"), &[self.value()])?;
    self.output_stencils(output, stencils, Value::list(&output_formats()))?;
    if get_program_option("aux-files") {
      let count = Value::int(self.systems()?.list_len().unwrap_or(0) as i64);
      apply(lily!("write-lilypond-book-aux-files"), &[output, count])?;
    }
    Ok(())
  }

  /// The module of the output framework for the selected backend.
  fn framework_variable(&self, name: &str) -> Option<Value> {
    let module = format!("lily framework-{}", get_output_backend_name());
    crate::scm::module_variable(&module, name).map(|var| var.value.get())
  }

  fn output_stencil(
    &self,
    out_name: Value,
    stencil: Value,
    formats: Value,
  ) -> R<()> {
    let _slice = time_tracer::log_scope("output-stencil");
    let Some(func) = self.framework_variable("output-stencil") else {
      warn::warning(
        &format!(
          "program option -dclip-systems/-dcrop/-dpreview not supported by backend `{}'",
          get_output_backend_name()
        ),
        "",
      );
      return Ok(());
    };
    apply(func, &[out_name, stencil, self.paper.value(), formats])?;
    Ok(())
  }

  fn output_stencils(
    &self,
    out_name: Value,
    stencils: Value,
    formats: Value,
  ) -> R<()> {
    let tall_formats = lilypond_book_output_formats("tall-page-formats");
    let separate_formats =
      lilypond_book_output_formats("separate-page-formats");
    if !tall_formats.is_empty() || !separate_formats.is_empty() {
      let base = out_name.as_string().unwrap_or_default();
      if !tall_formats.is_empty() {
        let mut acc = Stencil::default();
        for s in stencils.iter() {
          if let Some(st) = as_stencil(s) {
            acc.add_at_edge(Axis::Y, DOWN, st, 2.0)?;
          }
        }
        self.output_stencil(
          out_name,
          acc.to_value(),
          Value::list(&tall_formats),
        )?;
      }
      if !separate_formats.is_empty() {
        for (i, s) in stencils.iter().enumerate() {
          self.output_stencil(
            Value::string(format!("{base}-{}", i + 1)),
            s,
            Value::list(&separate_formats),
          )?;
        }
      }
      return Ok(());
    }
    let _slice = time_tracer::log_scope("output-stencils");
    let Some(func) = self.framework_variable("output-stencils") else {
      warn::warning(
        &format!(
          "multi-page output not supported by backend `{}'",
          get_output_backend_name()
        ),
        "",
      );
      return Ok(());
    };
    apply(
      func,
      &[
        out_name,
        stencils,
        self.header.get(),
        self.paper.value(),
        formats,
      ],
    )?;
    Ok(())
  }

  fn title(&self, variable: Value, scopes: Value) -> R<Stencil> {
    let title_func = self
      .paper
      .lookup_variable(variable)
      .unwrap_or(Value::UNDEFINED);
    let mut title = Stencil::default();
    if title_func.is_procedure()
      && let Some(st) =
        as_stencil(apply(title_func, &[self.paper.value(), scopes])?)
    {
      title = *st;
    }
    if !title.is_empty() {
      title.align_to(Axis::Y, UP.sign())?;
    }
    Ok(title)
  }

  pub fn book_title(&self) -> R<Stencil> {
    let mut scopes = Value::NIL;
    if is_module(self.header.get()) {
      scopes = Value::cons(self.header.get(), scopes);
    }
    self.title(sym!("book-title"), scopes)
  }

  pub fn score_title(&self, header: Value) -> R<Stencil> {
    let mut scopes = Value::NIL;
    if is_module(self.header.get()) {
      scopes = Value::cons(self.header.get(), scopes);
    }
    if is_module(header) {
      scopes = Value::cons(header, scopes);
    }
    self.title(sym!("score-title"), scopes)
  }

  fn get_score_title(&self, header: Value) -> R {
    let title = self.score_title(header)?;
    if title.is_empty() {
      return Ok(Value::FALSE);
    }
    // TODO upstream: this should come from the \layout block.
    let props = self
      .paper
      .lookup_variable(sym!("score-title-properties"))
      .unwrap_or(Value::UNDEFINED);
    let ps = make_paper_system(props);
    paper_system_set_stencil(ps, title);
    Ok(ps.value())
  }

  /// The things to lay out on pages, in order: paper systems for
  /// titles and markups, and the typeset scores.
  pub fn get_system_specs(&self) -> R {
    let mut system_specs: Vec<Value> = Vec::new();
    let mut last_system_spec = Value::FALSE;

    let title = self.book_title()?;
    if !title.is_empty() {
      let props = self
        .paper
        .lookup_variable(sym!("book-title-properties"))
        .unwrap_or(Value::UNDEFINED);
      let ps = make_paper_system(props);
      paper_system_set_stencil(ps, title);
      system_specs.push(ps.value());
      last_system_spec = ps.value();
    }

    let page_properties = apply(
      lily!("layout-extract-page-properties"),
      &[self.paper.value()],
    )?;
    let mut header = Value::NIL;
    let mut labels = Value::NIL;
    for elem in self.print_elements.get().iter() {
      if is_module(elem) {
        header = elem;
        if self.header_0.get().is_nil() {
          self.header_0.set(header);
        }
      } else if let Some(page_marker) = elem.downcast::<PageMarker>() {
        // Page markers set the break or turn permission of the
        // previous element, or label the next one.
        if page_marker.permission_symbol().is_symbol()
          && last_system_spec.is_true()
        {
          set_page_permission(
            last_system_spec,
            page_marker.permission_symbol(),
            page_marker.permission_value(),
          )?;
        }
        if page_marker.label().is_symbol() {
          labels = Value::cons(page_marker.label(), labels);
        }
      } else if let Some(output) = as_music_output(elem) {
        // MIDI output is ignored here.
        if output.class_name() == "Paper_score" {
          let title = self.get_score_title(header)?;
          if last_system_spec.is_true() {
            set_system_penalty(last_system_spec, header)?;
          }
          if as_prob(title).is_some() {
            system_specs.push(title);
          }
          header = Value::NIL;
          system_specs.push(elem);
          last_system_spec = elem;
          if labels.is_pair() {
            set_labels(elem, labels)?;
            labels = Value::NIL;
          }
        }
      } else if is_markup_list(elem)? {
        let texts = apply(
          lily!("interpret-markup-list"),
          &[self.paper.value(), page_properties, elem],
        )?;
        let mut first: Option<&'static Prob> = None;
        let mut last: Option<&'static Prob> = None;
        for (i, text) in texts.iter().enumerate() {
          let Some(t) = as_stencil(text) else { continue };
          let ps = make_paper_system(Value::NIL);
          ps.set_property(sym!("page-break-permission"), sym!("allow"));
          ps.set_property(sym!("page-turn-permission"), sym!("allow"));
          ps.set_property(sym!("last-markup-line"), Value::FALSE);
          ps.set_property(sym!("first-markup-line"), Value::FALSE);
          paper_system_set_stencil(ps, *t);
          ps.set_property(sym!("footnotes"), get_footnotes(t.expr())?);
          ps.set_property(sym!("is-title"), Value::TRUE);
          if i == 0 {
            first = Some(ps);
          } else {
            // A further line of a paragraph is placed closely
            // to the previous one, without stretching.
            last = Some(ps);
            ps.set_property(sym!("tight-spacing"), Value::TRUE);
          }
          system_specs.push(ps.value());
          last_system_spec = ps.value();
          if labels.is_pair() {
            set_labels(ps.value(), labels)?;
            labels = Value::NIL;
          }
        }
        // Avoid widowed and orphaned lines of multi-line lists.
        if let (Some(first), Some(last)) = (first, last) {
          last.set_property(sym!("last-markup-line"), Value::TRUE);
          first.set_property(sym!("first-markup-line"), Value::TRUE);
        }
      } else {
        return error::misc(
          "Paper_book::get_system_specs",
          "unexpected book element: ~S",
          &[elem],
        );
      }
    }
    Ok(Value::list(&system_specs))
  }

  pub fn systems(&'static self) -> R {
    if self.systems.get().is_true() {
      return Ok(self.systems.get());
    }
    let _slice = time_tracer::log_scope("systems");
    self.systems.set(Value::NIL);
    let mut systems = Vec::new();
    if self.print_bookparts.get() {
      for p in self.print_elements.get().iter() {
        if let Some(part) = as_paper_book(p) {
          systems.extend(part.systems()?.iter());
        }
      }
    } else {
      for spec in self.get_system_specs()?.iter() {
        match as_paper_score(spec) {
          Some(pscore) => {
            let lines = pscore.get_paper_systems()?;
            systems.extend(
              apply(
                lilytub_scheme::module::core_ref("vector->list"),
                &[lines],
              )?
              .iter(),
            );
          }
          None => systems.push(spec),
        }
      }
    }
    self.systems.set(Value::list(&systems));
    Ok(self.systems.get())
  }

  pub fn pages(&'static self) -> R {
    if self.pages.get().is_true() {
      return Ok(self.pages.get());
    }
    self.pages.set(Value::NIL);
    if self.print_bookparts.get() {
      let mut pages = Vec::new();
      for p in self.print_elements.get().iter() {
        if let Some(part) = as_paper_book(p) {
          pages.extend(part.pages()?.iter());
        }
      }
      self.pages.set(Value::list(&pages));
    } else if self.print_elements.get().is_pair() {
      {
        let _slice = time_tracer::log_scope("page-breaking");
        let page_breaking = self
          .paper
          .c_variable("page-breaking")
          .unwrap_or(Value::UNDEFINED);
        self.pages.set(apply(page_breaking, &[self.value()])?);
      }
      {
        let _slice = time_tracer::log_scope("page-stencil(s)");
        for page in self.pages.get().iter() {
          apply(scm_var!("lily page", "page-stencil"), &[page])?;
        }
      }
      let post_process = self
        .paper
        .c_variable("page-post-process")
        .unwrap_or(Value::UNDEFINED);
      if post_process.is_procedure() {
        let _slice = time_tracer::log_scope("page-post-process");
        apply(post_process, &[self.paper.value(), self.pages.get()])?;
      }
      // Set the systems from the pages.
      if self.systems.get().is_false() {
        let mut systems = Vec::new();
        for p in self.pages.get().iter() {
          if let Some(page) = as_prob(p) {
            systems.extend(page.get_property(sym!("lines")).iter());
          }
        }
        self.systems.set(Value::list(&systems));
      }
    }
    Ok(self.pages.get())
  }
}

pub(crate) fn init() {
  crate::smob_predicate!("ly:paper-book?", PaperBook);
  prim!("ly:paper-book-pages", 1, 0, false, |a| assert_smob::<
    PaperBook,
  >(
    "ly_paper_book_pages",
    1,
    a[0],
    "Paper_book"
  )?
  .pages());
  prim!("ly:paper-book-scopes", 1, 0, false, |a| {
    Ok(
      assert_smob::<PaperBook>("ly_paper_book_scopes", 1, a[0], "Paper_book")?
        .get_scopes(),
    )
  });
  prim!("ly:paper-book-performances", 1, 0, false, |a| {
    Ok(
      assert_smob::<PaperBook>(
        "ly_paper_book_performances",
        1,
        a[0],
        "Paper_book",
      )?
      .performances(),
    )
  });
  prim!("ly:paper-book-systems", 1, 0, false, |a| assert_smob::<
    PaperBook,
  >(
    "ly_paper_book_systems",
    1,
    a[0],
    "Paper_book"
  )?
  .systems());
  prim!("ly:paper-book-paper", 1, 0, false, |a| {
    Ok(
      assert_smob::<PaperBook>("ly_paper_book_paper", 1, a[0], "Paper_book")?
        .paper()
        .value(),
    )
  });
  prim!("ly:paper-book-header", 1, 0, false, |a| {
    Ok(
      assert_smob::<PaperBook>("ly_paper_book_header", 1, a[0], "Paper_book")?
        .header
        .get(),
    )
  });
  prim!("ly:paper-system?", 1, 0, false, |a| Ok(Value::bool(
    as_prob(a[0]).is_some_and(|p| p.prob_type() == sym!("paper-system"))
  )));
}
