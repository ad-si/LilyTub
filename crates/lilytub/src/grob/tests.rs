//! Tests of what Scheme cannot reach: printing, break processing, the
//! seams to unported subsystems, and the Rust-only parts of the interface.
//!
//! The files in `tests/grob-oracle` hold what GNU LilyPond prints for
//! grobs in a real score (`record.sh` there records them); here the same
//! grobs are built by hand and LilyTub's results are compared with them.

use lilytub_scheme::prims::native;
use lilytub_scheme::{
  R, Value, apply, display_string, eval, intern, module, sym, write_string,
};

use crate::geometry::{Axis, CENTER, Interval, LEFT, Offset, RIGHT};
use crate::moment::Moment;
use crate::output_def::OutputDef;
use crate::rational::Rational;

use super::scheme::make_grob_from_alist;
use super::{
  Grob, GrobArray, GrobClass, Item, PaperColumn, RankInterval, Spanner, System,
  VPOS, common_refpoint_of_array, common_refpoint_of_list, extract_grob_set,
  extract_item_set, extract_spanner_set, get_root_system,
  pointer_group_interface, spanned_time_interval, uniquify,
};

/// Runs `body` on an interpreter thread with LilyPond's Scheme runtime
/// loaded and `(lily)` as the current module.
fn with_runtime(body: impl FnOnce() -> R<()> + Send + 'static) {
  lilytub_scheme::run(move || {
    let data_dir = crate::boot::data_dir().expect("data directory");
    let result = crate::boot::init(&data_dir).and_then(|()| {
      module::set_current_module(crate::scm::lily_module());
      body()
    });
    if result.is_err() {
      panic!("{}", lilytub_scheme::report_error());
    }
  });
}

fn oracle_file(name: &str) -> String {
  format!("{}/tests/grob-oracle/{name}", env!("CARGO_MANIFEST_DIR"))
}

fn scheme(text: &str) -> R {
  eval::eval_str(text)
}

/// Announces a warning or programming error that the next step must emit.
fn expect_warning(text: &str) -> R<()> {
  apply(scheme("ly:expect-warning")?, &[Value::str(text)])?;
  Ok(())
}

/// Fails (by a fatal error) unless all announced warnings have occurred.
fn check_expected_warnings() -> R<()> {
  scheme(
    "(ly:set-option 'warning-as-error #t) (ly:check-expected-warnings) (ly:set-option 'warning-as-error #f)",
  )?;
  Ok(())
}

fn layout() -> &'static OutputDef {
  let layout = OutputDef::new();
  layout.set_variable(intern("line-thickness"), Value::real(0.1));
  layout
}

/// A grob with the name and class given, plus the properties in `props`
/// (Scheme source of an alist).
fn grob(name: &str, class: &str, props: &str) -> R<&'static Grob> {
  let alist = scheme(&format!(
    "(append {props} '((meta . ((name . {name}) (classes . ({class})) (interfaces . (grob-interface))))))"
  ))?;
  make_grob_from_alist(alist)
}

fn item(name: &str, props: &str) -> R<Item> {
  Ok(grob(name, "Item", props)?.as_item().expect("item"))
}

fn spanner(name: &str, props: &str) -> R<Spanner> {
  Ok(grob(name, "Spanner", props)?.as_spanner().expect("spanner"))
}

fn column(name: &str, props: &str) -> R<PaperColumn> {
  Ok(
    grob(name, "Paper_column", props)?
      .as_paper_column()
      .expect("paper column"),
  )
}

fn system(layout: &'static OutputDef) -> R<System> {
  let system = grob("System", "System", "'()")?
    .as_system()
    .expect("system");
  // What `Paper_score::typeset_system` does for the root system.
  system.set_layout(Some(layout));
  Ok(system)
}

/// What `Axis_group_interface::add_element` does for a group with both
/// axes, as a system is: the score engraver calls it for every grob that
/// has no Y parent at the end of a time step.
fn add_element(me: &'static Grob, e: &'static Grob) -> R<()> {
  for (a, parent_sym) in [
    (Axis::X, sym!("axis-group-parent-X")),
    (Axis::Y, sym!("axis-group-parent-Y")),
  ] {
    if e.get_parent(a).is_none() {
      e.set_parent(Some(me), a);
    }
    e.set_object(parent_sym, me.self_scm());
  }
  pointer_group_interface::add_grob(me, sym!("elements"), e)
}

/// `System::add_column`, with [`add_element`] in the place of the seam.
fn add_column(system: System, p: PaperColumn) -> R<()> {
  let ga =
    pointer_group_interface::get_grob_array(system.grob(), sym!("columns"))?;
  p.set_rank(ga.size());
  ga.add(p.grob());
  add_element(system.grob(), p.grob())
}

/// `System::break_into_pieces` without its two seams: `Paper_score`
/// (which hands the new system its layout) and the loose columns.  Each
/// line is given by its columns, as `Simple_spacer` chooses them: the
/// start-of-line piece of the first, the end-of-line piece of the last.
fn break_into_pieces(root: System, lines: &[Vec<PaperColumn>]) -> R<()> {
  for cols in lines {
    let system = root.clone_system();
    system.set_rank(root.broken_intos().len());
    system.set_layout(root.layout());

    let (first, last) = (cols[0], cols[cols.len() - 1]);
    let iv = root.pure_y_extent(
      Some(root.grob()),
      first.get_rank(),
      last.get_rank(),
    )?;
    system.set_property(sym!("pure-Y-extent"), iv.to_value())?;

    system.set_bound(LEFT, first.grob())?;
    system.set_bound(RIGHT, last.grob())?;
    let mut system_labels = Value::NIL;
    for (j, col) in cols.iter().enumerate() {
      col.translate_axis(10.0 * j as f64, Axis::X);
      col.set_system(Some(system));
      root.collect_labels(col.grob(), &mut system_labels)?;
    }
    system.set_property(sym!("labels"), system_labels)?;
    root.push_broken_into(system.spanner());
  }
  Ok(())
}

/// The message of the error `result` holds.
fn error_message<T>(result: R<T>) -> String {
  assert!(result.is_err(), "expected an error");
  lilytub_scheme::error::describe(lilytub_scheme::error::pending())
}

#[test]
fn print_stencil_matches_lilypond() {
  with_runtime(|| {
    eval::load_file(&oracle_file("print-stencil-cases.scm"))?;
    let layout = layout();
    let rounded = scheme("print-stencil-rounded")?;
    let base = scheme("print-stencil-base")?;
    let with_meta = scheme(
      "(lambda (props) (append props '((meta . ((name . NoteHead) (classes . (Item)) (interfaces . (grob-interface)))))))",
    )?;
    let mut report = String::new();
    for case in scheme("print-stencil-cases")?.iter() {
      let props = Value::cons(Value::cons(sym!("stencil"), base), case.cdr()?);
      let g = make_grob_from_alist(apply(with_meta, &[props])?)?;
      g.set_layout(Some(layout));
      let printed = g.get_print_stencil()?;
      report.push_str(&format!(
        "{}: {}\n",
        write_string(case.car()?),
        write_string(apply(rounded, &[printed.expr()])?)
      ));
    }
    let expected =
      std::fs::read_to_string(oracle_file("print-stencil.expected"))
        .expect("recorded output");
    assert_eq!(report, expected);

    // What does not show in a system: transparency and the extent.
    let g = grob(
      "G",
      "Item",
      "`((stencil . ,print-stencil-base) (transparent . #t) (color . \"red\") (whiteout . #t))",
    )?;
    let printed = g.get_print_stencil()?;
    assert_eq!(write_string(printed.expr()), "(color (1 0 0 1.0) ())");
    assert_eq!(printed.extent(Axis::X), Interval::new(-1.0, 1.0));
    let g = grob(
      "G",
      "Item",
      "`((stencil . ,print-stencil-base) (rotation . (90 -1 -1)))",
    )?;
    let printed = g.get_print_stencil()?;
    assert_eq!(
      (printed.extent(Axis::X), printed.extent(Axis::Y)),
      (Interval::new(-3.0, -1.0), Interval::new(-1.0, 1.0))
    );
    // Without a stencil nothing is printed, and nothing else is looked at.
    let g = grob(
      "G",
      "Item",
      "`((stencil . #f) (color . ,(lambda (grob) (error \"not called\"))))",
    )?;
    assert!(g.get_print_stencil()?.is_empty());
    assert!(g.get_stencil()?.is_none());
    // Whiteout needs the layout.
    let g = grob(
      "G",
      "Item",
      "`((stencil . ,print-stencil-base) (whiteout . #t))",
    )?;
    assert!(error_message(g.get_print_stencil()).contains("has no layout"));
    // Malformed colours and rotations are errors, as upstream.
    let g = grob(
      "G",
      "Item",
      "`((stencil . ,print-stencil-base) (color . (1 2)))",
    )?;
    assert!(g.get_print_stencil().is_err());
    let g = grob(
      "G",
      "Item",
      "`((stencil . ,print-stencil-base) (rotation . (1 x 2)))",
    )?;
    assert!(g.get_print_stencil().is_err());
    Ok(())
  });
}

/// Builds the grobs of `breaking-common.scm` in a hand-made system with
/// the columns of the score in `breaking.ly`, and breaks it into the same
/// two lines.
fn breaking_model() -> R<System> {
  eval::load_file(&oracle_file("breaking-common.scm"))?;
  let root = system(layout())?;

  // The grobs are typeset in the root system as they are made, which
  // the score engraver does when a new grob is announced.
  let root_scm = root.self_scm();
  let make_grob = native("make-grob", move |a| {
    let g = make_grob_from_alist(a[0])?;
    System::unsmob(root_scm).expect("system").typeset_grob(g)?;
    Ok(g.self_scm())
  });

  // Each time step starts with a non-musical and a musical column.
  // LilyPond's score has three steps (the last musical column stays
  // unused); the line is broken at the column of rank 2.
  let mut columns = Vec::new();
  let mut made = 0;
  for step in 0..3 {
    let permission = if step == 1 { "force" } else { "allow" };
    for musical in [false, true] {
      let props = if musical {
        "'()".to_owned()
      } else {
        format!("'((non-musical . #t) (line-break-permission . {permission}))")
      };
      let col = column("Column", &props)?;
      root.typeset_grob(col.grob())?;
      add_column(root, col)?;
      columns.push(col);
    }
    if step == 0 {
      root.set_bound(LEFT, columns[0].grob())?;
    }
    if step < 2 {
      let step_proc = scheme(if step == 0 {
        "breaking-step-0"
      } else {
        "breaking-step-1"
      })?;
      apply(
        step_proc,
        &[
          make_grob,
          columns[2 * step].self_scm(),
          columns[2 * step + 1].self_scm(),
        ],
      )?;
      // At the end of the time step, grobs without a Y parent become
      // elements of the system.
      for entry in scheme("breaking-originals")?.iter().skip(made) {
        let g = Grob::unsmob(entry.cdr()?).expect("grob");
        made += 1;
        if g.get_y_parent().is_none() {
          add_element(root.grob(), g)?;
        }
      }
    }
  }
  root.set_bound(RIGHT, columns[4].grob())?;
  assert_eq!(root.element_count()?, 6 + made);
  assert_eq!(root.spanner_count()?, 5);

  root.pre_processing()?;

  let piece = |rank: usize, d| {
    columns[rank]
      .find_prebroken_piece(d)
      .expect("broken column")
  };
  break_into_pieces(
    root,
    &[
      vec![piece(0, RIGHT), columns[1], piece(2, LEFT)],
      vec![piece(2, RIGHT), columns[3], piece(4, LEFT)],
    ],
  )?;

  root.do_break_substitution_and_fixup_refpoints()?;
  Ok(root)
}

#[test]
fn breaking_matches_lilypond() {
  with_runtime(|| {
    let root = breaking_model()?;
    let report = apply(
      scheme(
        "(lambda (root) (with-output-to-string (lambda () (breaking-report root))))",
      )?,
      &[root.self_scm()],
    )?;
    let report = report.as_string().expect("string");
    let expected = std::fs::read_to_string(oracle_file("breaking.expected"))
      .expect("recorded output");
    for (line, (actual, expected)) in
      report.lines().zip(expected.lines()).enumerate()
    {
      assert_eq!(actual, expected, "line {}", line + 1);
    }
    assert_eq!(report.lines().count(), expected.lines().count());
    Ok(())
  });
}

#[test]
fn broken_grobs() {
  with_runtime(|| {
    let root = breaking_model()?;
    let named = |name: &str| {
      Grob::unsmob(scheme(&format!("(breaking-ref '{name})")).expect("grob"))
        .expect("grob")
    };
    let systems: Vec<System> = root
      .broken_intos()
      .iter()
      .map(|s| s.grob().as_system().expect("system"))
      .collect();
    assert_eq!(systems.len(), 2);
    assert_eq!(
      display_string(root.get_broken_system_grobs()),
      "(#<Grob System > #<Grob System >)"
    );
    assert_eq!((systems[0].get_rank(), systems[1].get_rank()), (0, 1));
    assert!(systems.iter().all(|s| s.original() == Some(root)
      && s.layout().map(OutputDef::value)
        == root.layout().map(OutputDef::value)));
    assert!(!root.is_live() && root.is_broken());
    assert_eq!(
      root.spanned_system_rank_interval()?,
      RankInterval::new(0, 1)
    );
    // A dead grob keeps its parents.
    assert_eq!(get_root_system(named("K")), Some(root));

    // Columns: each line has its own.
    let columns_of = |system: System| -> R<Vec<PaperColumn>> {
      Ok(
        extract_grob_set(Some(system.grob()), sym!("columns"))?
          .iter()
          .filter_map(|c| c.as_paper_column())
          .collect(),
      )
    };
    let ranks_and_dirs = |columns: &[PaperColumn]| {
      columns
        .iter()
        .map(|c| (c.get_rank(), c.break_status_dir().0))
        .collect::<Vec<_>>()
    };
    let (line0, line1) = (columns_of(systems[0])?, columns_of(systems[1])?);
    assert_eq!(ranks_and_dirs(&line0), vec![(0, 1), (1, 0), (2, -1)]);
    assert_eq!(ranks_and_dirs(&line1), vec![(2, 1), (3, 0), (4, -1)]);
    let c1 = line0[1];
    assert_eq!(c1.get_system(), Some(systems[0]));
    assert!(!c1.is_broken());
    let end_of_line = systems[0].get_bound(RIGHT)?.expect("bound");
    assert_eq!(end_of_line, line0[2]);
    let c2 = end_of_line.original().expect("original");
    assert!(c2.is_broken() && c2.get_system().is_none());
    assert_eq!(c2.find_prebroken_piece(LEFT), Some(end_of_line));
    assert_eq!(c2.find_prebroken_piece(RIGHT), Some(line1[0]));
    assert_eq!(c2.find_prebroken_piece(CENTER), Some(c2));
    assert_eq!(c2.find_broken_piece(systems[1])?, Some(line1[0].item()));
    assert_eq!(c2.spanned_system_rank_interval()?, RankInterval::new(0, 1));
    assert_eq!(c1.spanned_system_rank_interval()?, RankInterval::new(0, 0));
    assert_eq!(systems[1].column(0)?, Some(line1[0]));
    assert!(PaperColumn::rank_less(c1, c2) && !PaperColumn::rank_less(c2, c1));

    // Spanners.
    let s = named("S").as_spanner().expect("spanner");
    let pieces = s.broken_intos();
    assert_eq!(pieces.len(), 2);
    assert_eq!(
      (pieces[0].get_break_index(), pieces[1].get_break_index()),
      (0, 1)
    );
    assert_eq!(pieces[0].broken_neighbor(RIGHT), Some(pieces[1]));
    assert_eq!(pieces[1].broken_neighbor(RIGHT), None);
    assert_eq!(s.broken_neighbor(RIGHT), None);
    assert_eq!(s.find_broken_piece(systems[1])?, Some(pieces[1]));
    assert_eq!(
      s.grob().find_broken_piece(systems[0])?,
      Some(pieces[0].grob())
    );
    assert_eq!(pieces[1].original(), Some(s));
    assert_eq!(pieces[1].get_system()?, Some(systems[1]));
    assert_eq!(s.spanned_system_rank_interval()?, RankInterval::new(0, 1));
    assert_eq!(
      pieces[1].spanned_system_rank_interval()?,
      RankInterval::new(1, 1)
    );
    assert!(
      Spanner::less(pieces[0], pieces[1])?
        && !Spanner::less(pieces[1], pieces[0])?
    );
    assert!(
      error_message(Spanner::less(s, pieces[0]))
        .contains("dereferences a null pointer")
    );

    // Items.
    let v = named("V").as_item().expect("item");
    let (end, start) = (
      v.find_prebroken_piece(LEFT).expect("piece"),
      v.find_prebroken_piece(RIGHT).expect("piece"),
    );
    assert!(v.is_broken() && !end.is_broken());
    assert_eq!(
      (
        end.break_status_dir(),
        start.break_status_dir(),
        v.break_status_dir()
      ),
      (LEFT, RIGHT, CENTER)
    );
    assert_eq!(
      (end.original(), start.grob().original()),
      (Some(v), Some(v.grob()))
    );
    assert_eq!(v.find_broken_piece(systems[0])?, Some(end));
    assert_eq!(v.pure_find_visible_prebroken_piece(2, 4)?, Some(start));
    assert_eq!(v.pure_find_visible_prebroken_piece(0, 2)?, Some(end));
    assert_eq!(
      v.grob().pure_find_visible_prebroken_piece(0, 1)?,
      Some(v.grob())
    );
    assert_eq!(
      pieces[0].grob().pure_find_visible_prebroken_piece(0, 1)?,
      Some(pieces[0].grob())
    );
    // N is visible at the start of a line only.  Its end-of-line piece
    // was killed for that, and a dead item counts as visible.
    let n = named("N").as_item().expect("item");
    let dead_piece = n.find_prebroken_piece(LEFT).expect("piece");
    assert!(!dead_piece.is_live() && dead_piece.break_visible()?);
    assert_eq!(n.pure_find_visible_prebroken_piece(0, 2)?, Some(dead_piece));
    assert_eq!(
      n.pure_find_visible_prebroken_piece(2, 4)?,
      n.find_prebroken_piece(RIGHT)
    );
    assert_eq!(end.get_column(), Some(end_of_line));
    assert!(
      Grob::less(named("A"), end.grob())?
        && !Grob::less(end.grob(), named("A"))?
    );
    assert_eq!(Grob::get_system_of(end.grob()), Some(systems[0]));

    // Breaking and typesetting again are refused.
    expect_warning("item is already broken")?;
    v.break_breakable_item(root)?;
    expect_warning("item is a clone; refusing to break")?;
    end.break_breakable_item(root)?;
    expect_warning("adding element twice")?;
    systems[0].typeset_grob(end.grob())?;
    check_expected_warnings()?;

    // The callbacks working on broken spanners.
    let endpoints = scheme("ly:spanner::calc-normalized-endpoints")?;
    pieces[0].set_property(sym!("X-positions"), scheme("'(0 . 1)")?)?;
    pieces[1].set_property(sym!("X-positions"), scheme("'(0 . 3)")?)?;
    assert_eq!(
      write_string(apply(endpoints, &[pieces[1].self_scm()])?),
      "(0.25 . 1.0)"
    );
    assert_eq!(
      write_string(pieces[0].get_property(sym!("normalized-endpoints"))?),
      "(0.0 . 0.25)"
    );
    assert_eq!(pieces[1].spanner_length()?, 3.0);
    // The second piece starts at the break, at the time of its right bound.
    let when = |n: i64| Moment::from_main(Rational::from_int(n));
    for c in line0.iter().chain(&line1) {
      c.set_property(sym!("when"), when((c.get_rank() / 2) as i64).to_value())?;
    }
    let kill = scheme("ly:spanner::kill-zero-spanned-time")?;
    apply(kill, &[pieces[0].self_scm()])?;
    assert!(pieces[0].is_live());
    let time = pieces[1].spanned_time()?;
    assert_eq!((time.left, time.right), (when(1), when(1)));
    apply(kill, &[pieces[1].self_scm()])?;
    assert!(!pieces[1].is_live());
    Ok(())
  });
}

#[test]
fn seams_raise_errors() {
  with_runtime(|| {
    let layout = layout();
    let root = system(layout)?;
    let col = column("Column", "'()")?;
    // This system has no `axes`: it lists the column as an element
    // without becoming its parent.
    expect_warning("axes should be nonempty")?;
    root.add_column(col)?;
    assert_eq!((col.get_rank(), root.column(0)?), (0, Some(col)));
    assert_eq!(
      (
        extract_grob_set(Some(root.grob()), sym!("elements"))?.into_vec(),
        col.get_y_parent()
      ),
      (vec![col.grob()], None)
    );

    // A child of an alignment needs the alignment's pure translation.
    let alignment = make_grob_from_alist(scheme(
      "'((meta . ((name . A) (classes . (Spanner)) (interfaces . (align-interface)))))",
    )?)?;
    let child = item("Child", "'()")?;
    child.set_y_parent(Some(alignment));
    // The alignment has no elements, and so no translations.
    assert_eq!(
      child.pure_relative_y_coordinate(Some(alignment), 0, 1)?,
      0.0
    );
    // With a cached offset the alignment is not asked.
    child.translate_axis(2.0, Axis::Y);
    assert_eq!(
      child.pure_relative_y_coordinate(Some(alignment), 0, 1)?,
      2.0
    );
    assert!(
      child.check_cross_staff(Some(alignment))
        && child.check_cross_staff(None)
        && alignment.check_cross_staff(None)
    );
    assert!(
      !col.check_cross_staff(None) && !col.check_cross_staff(Some(root.grob()))
    );

    let g = grob(
      "G",
      "Item",
      "'((show-horizontal-skylines . #t) (horizontal-skylines . #f))",
    )?;
    // Without skylines there is nothing to draw on top of the stencil.
    assert!(g.get_print_stencil()?.is_empty());
    // Columns without skylines can touch; their conditional elements
    // are asked for accidentals, whose placement is ported separately.
    let bare = column("Column", "'((horizontal-skylines . #f))")?;
    match PaperColumn::minimum_distance(bare.grob(), bare.grob()) {
      Ok(distance) => assert_eq!(distance, 0.0),
      Err(_) => {
        let message =
          lilytub_scheme::error::describe(lilytub_scheme::error::pending());
        assert!(
          message.contains(
            "Accidental_placement::get_relevant_accidentals is not implemented"
          ),
          "{message}"
        );
      }
    }
    assert!(root.pure_refpoint_extent(0, 1)?.is_empty());
    assert!(root.get_footnote_heights_in_range(0, 1)?.is_empty());
    root.set_object(sym!("vertical-alignment"), alignment.self_scm());
    // An alignment without staves; the system itself has no `adjacent-pure-heights`.
    assert!(root.pure_refpoint_extent(0, 1)?.is_empty());
    assert_eq!(
      root.begin_of_line_pure_height(0, 1)?,
      Interval::new(0.0, 0.0)
    );

    // A system is printed with the staff space of each grob.
    assert!(
      root
        .get_paper_systems()?
        .get::<lilytub_scheme::value::Vector>()
        .is_some_and(|lines| lines.is_empty())
    );
    let printed = item(
      "Printed",
      "`((stencil . ,(ly:make-stencil '(circle 1 0.1 #t) '(-1 . 1) '(-1 . 1))))",
    )?;
    root.typeset_grob(printed.grob())?;
    expect_warning("system with empty extent")?;
    // The staff space is known now (1 without a staff symbol); the next
    // obstacle is that this hand-made system has no bounds.
    assert!(
      error_message(root.get_paper_system())
        .contains("a system without a left bound")
    );
    check_expected_warnings()?;

    let s = spanner("S", "'((minimum-length . 5))")?;
    let (a, b) = (item("A", "'()")?, item("B", "'()")?);
    let (ca, cb) = (column("Column", "'()")?, column("Column", "'()")?);
    for c in [ca, cb] {
      c.set_rank(pointer_group_interface::count(
        root.grob(),
        sym!("columns"),
      )?);
      c.set_y_parent(Some(root.grob()));
      pointer_group_interface::add_grob(
        root.grob(),
        sym!("columns"),
        c.grob(),
      )?;
    }
    a.set_x_parent(Some(ca.grob()));
    b.set_x_parent(Some(cb.grob()));
    s.set_y_parent(Some(root.grob()));
    s.set_bound(LEFT, a.grob())?;
    s.set_bound(RIGHT, b.grob())?;
    // The rod between the bounds ends up between their columns.
    let rods = scheme("ly:spanner::set-spacing-rods")?;
    apply(rods, &[s.self_scm()])?;
    let distances = ca.get_object(sym!("minimum-distances"))?;
    assert_eq!(distances.list_len(), Some(1));
    assert_eq!(
      (
        distances.car()?.car()?,
        write_string(distances.car()?.cdr()?)
      ),
      (cb.self_scm(), "5.0".to_owned())
    );

    Ok(())
  });
}

#[test]
fn clones() {
  with_runtime(|| {
    let layout = layout();
    let parent = item("Parent", "'()")?;
    let g = item("G", "'((thickness . 1) (X-extent . (0 . 1)))")?;
    g.set_layout(Some(layout));
    g.set_parent(Some(parent.grob()), Axis::X);
    g.translate_axis(3.0, Axis::X);
    g.set_property(sym!("color"), Value::str("red"))?;
    g.set_object(sym!("stem"), parent.self_scm());
    assert_eq!(
      g.extent(Some(parent.grob()), Axis::X)?,
      Interval::new(3.0, 4.0)
    );

    let copy = g.clone_item();
    assert_eq!(copy.original(), Some(g));
    assert!(copy != g && copy.grob().original() == Some(g.grob()));
    // Shared: the immutable properties and the interfaces; copied: the
    // mutable properties, parents, offsets and extents.
    assert_eq!(
      copy.immutable_property_alist(),
      g.immutable_property_alist()
    );
    assert_eq!(copy.interfaces(), g.interfaces());
    assert_eq!(write_string(copy.get_property(sym!("color"))?), "\"red\"");
    copy.set_property(sym!("color"), Value::str("blue"))?;
    assert_eq!(write_string(g.get_property(sym!("color"))?), "\"red\"");
    assert_eq!(copy.get_x_parent(), Some(parent.grob()));
    g.translate_axis(1.0, Axis::X);
    assert_eq!(
      copy.extent(Some(parent.grob()), Axis::X)?,
      Interval::new(3.0, 4.0)
    );
    // Not copied: objects, the layout, and what makes a broken item.
    assert!(
      copy.get_object(sym!("stem"))?.is_nil() && copy.object_alist().is_nil()
    );
    assert!(copy.layout().is_none());
    // A clone that is not the end-of-line piece of its original counts
    // as the start-of-line piece.
    assert!(!copy.is_broken() && copy.break_status_dir() == RIGHT);

    let col = column("Column", "'()")?;
    assert_eq!(col.get_rank(), VPOS);
    col.set_rank(7);
    let col_copy = col.clone_paper_column();
    assert_eq!(
      (
        col_copy.get_rank(),
        col_copy.get_system(),
        col_copy.original()
      ),
      (7, None, Some(col))
    );
    assert_eq!(col_copy.grob().class(), GrobClass::PaperColumn);

    let s = spanner("S", "'()")?;
    s.set_bound(LEFT, g.grob())?;
    s.cache_pure_property(sym!("height"), 1, 2, Value::int(5));
    let s_copy = s.clone_spanner();
    assert_eq!(
      (
        s_copy.get_bound(LEFT)?,
        s_copy.original(),
        s_copy.get_x_parent()
      ),
      (None, Some(s), Some(g.grob()))
    );
    assert_eq!(
      s.get_cached_pure_property(sym!("height"), 1, 2),
      Some(Value::int(5))
    );
    assert_eq!(s.get_cached_pure_property(sym!("height"), 1, 3), None);
    assert_eq!(s_copy.get_cached_pure_property(sym!("height"), 1, 2), None);

    let root = system(layout)?;
    root.typeset_grob(s.grob())?;
    let root_copy = root.clone_system();
    assert_eq!(
      (
        root_copy.element_count()?,
        root.element_count()?,
        root_copy.get_rank()
      ),
      (0, 1, 0)
    );
    assert!(root_copy.paper_score().is_false() && root_copy.layout().is_none());
    assert_eq!(root_copy.class_name(), "System");
    assert_eq!(
      display_string(root_copy.interfaces()),
      "(system-interface spanner-interface grob-interface)"
    );
    // A system is bounded by columns only, and is not their child.
    expect_warning("cannot set G as bound of System")?;
    root.set_bound(LEFT, g.grob())?;
    root.set_bound(LEFT, col.grob())?;
    assert_eq!(
      (root.get_bound(LEFT)?, root.get_x_parent()),
      (Some(col), None)
    );
    check_expected_warnings()?;
    Ok(())
  });
}

#[test]
fn rust_interface() {
  with_runtime(|| {
    let g = grob(
      "G",
      "Item",
      "`((thickness . 1.5) (layer . 3) (direction . -1) (transparent . #t) (X-extent . (1 . 2)) (extra-offset . (3 . 4)) \
              (text . \"hi\") (padding . ,(lambda (grob) 1/2)))",
    )?;
    assert_eq!(g.get_property_real(sym!("thickness"), 0.0)?, 1.5);
    assert_eq!(g.get_property_real(sym!("padding"), 0.0)?, 0.5);
    assert_eq!(g.get_property_real(sym!("text"), 7.0)?, 7.0);
    assert_eq!(
      (
        g.get_property_int(sym!("layer"), 1)?,
        g.get_property_int(sym!("thickness"), 1)?
      ),
      (3, 1)
    );
    assert_eq!(g.get_property_direction(sym!("direction"), CENTER)?, LEFT);
    assert_eq!(g.get_property_direction(sym!("layer"), RIGHT)?, RIGHT);
    assert!(
      g.get_property_bool(sym!("transparent"))?
        && !g.get_property_bool(sym!("layer"))?
        && g.is_transparent()?
    );
    assert_eq!(
      g.get_property_interval(sym!("X-extent"), Interval::EMPTY)?,
      Interval::new(1.0, 2.0)
    );
    assert!(
      g.get_property_interval(sym!("text"), Interval::EMPTY)?
        .is_empty()
    );
    assert_eq!(
      g.get_property_offset(sym!("extra-offset"), Offset::default())?,
      Offset::new(3.0, 4.0)
    );
    assert_eq!(g.get_property_string(sym!("text"), "")?, "hi");
    assert_eq!(g.get_property_string(sym!("layer"), "none")?, "none");
    assert_eq!(
      g.get_maybe_pure_property(sym!("layer"), true, 0, 1)?,
      g.get_maybe_pure_property(sym!("layer"), false, 0, 1)?
    );
    assert_eq!(
      g.maybe_pure_extent(Some(g), Axis::X, true, 0, 1)?,
      Interval::new(1.0, 2.0)
    );
    assert_eq!(g.maybe_pure_coordinate(Some(g), Axis::Y, true, 0, 1)?, 0.0);
    assert_eq!(g.parent_relative(None, Axis::X)?, 0.0);
    assert_eq!(
      (g.name(), g.class_name(), g.class()),
      ("G".to_owned(), "Item", GrobClass::Item)
    );
    assert!(
      g.as_item().is_some()
        && g.as_spanner().is_none()
        && g.as_paper_column().is_none()
        && g.as_system().is_none()
    );
    // Flushing removes a mutable extent only; the immutable one is found again.
    g.flush_extent_cache(Axis::X);
    assert_eq!(g.extent(Some(g), Axis::X)?, Interval::new(1.0, 2.0));
    g.flush_extent_cache(Axis::X);
    assert_eq!(g.extent(Some(g), Axis::X)?, Interval::new(1.0, 2.0));

    // The cause of a grob may be a grob; the event is at the end of the chain.
    assert!(g.event_cause()?.is_none() && g.ultimate_event_cause()?.is_none());
    let event =
      scheme("(ly:make-stream-event (ly:make-event-class 'note-event) '())")?;
    let cause = item("Cause", "'()")?;
    cause.set_property(sym!("cause"), event)?;
    g.set_property(sym!("cause"), cause.self_scm())?;
    assert!(g.event_cause()?.is_none());
    assert_eq!(g.ultimate_event_cause()?.map(|e| e.value()), Some(event));
    assert_eq!(cause.event_cause()?.map(|e| e.value()), Some(event));

    // Arrays and sets.
    let (a, b, s) =
      (item("A", "'()")?, item("B", "'()")?, spanner("S", "'()")?);
    let holder = item("Holder", "'()")?;
    for e in [a.grob(), s.grob(), b.grob(), a.grob()] {
      pointer_group_interface::add_grob(holder.grob(), sym!("elements"), e)?;
    }
    assert_eq!(
      pointer_group_interface::count(holder.grob(), sym!("elements"))?,
      4
    );
    assert_eq!(
      pointer_group_interface::count(holder.grob(), sym!("stems"))?,
      0
    );
    expect_warning("unexpected grob subtype in grob array")?;
    assert_eq!(
      extract_item_set(holder.grob(), sym!("elements"))?,
      vec![a, b, a]
    );
    for _ in 0..3 {
      expect_warning("unexpected grob subtype in grob array")?;
    }
    assert_eq!(
      extract_spanner_set(holder.grob(), sym!("elements"))?,
      vec![s]
    );
    check_expected_warnings()?;
    assert!(extract_grob_set(None, sym!("elements"))?.is_empty());
    let found = pointer_group_interface::find_grob(
      holder.grob(),
      sym!("elements"),
      |g| g.as_spanner().is_some(),
    )?;
    assert_eq!(found, Some(s.grob()));
    pointer_group_interface::add_unordered_grob(
      holder.grob(),
      sym!("elements"),
      b.grob(),
    )?;
    let array =
      pointer_group_interface::get_grob_array(holder.grob(), sym!("elements"))?;
    assert!(!array.ordered());
    array.remove_duplicates();
    assert_eq!(array.array(), vec![a.grob(), s.grob(), b.grob()]);
    let copy = GrobArray::unsmob(array.smobbed_copy()).expect("grob array");
    array.clear();
    assert!(array.empty() && copy.size() == 3 && !copy.ordered());
    pointer_group_interface::set_ordered(
      holder.grob(),
      sym!("elements"),
      true,
    )?;
    assert!(array.ordered());
    let mut grobs = vec![b.grob(), a.grob(), b.grob(), b.grob(), a.grob()];
    uniquify(&mut grobs);
    assert_eq!(grobs, vec![b.grob(), a.grob()]);

    // Reference points.
    let top = item("Top", "'()")?;
    a.set_x_parent(Some(top.grob()));
    b.set_x_parent(Some(top.grob()));
    assert_eq!(
      common_refpoint_of_array(&[a.grob(), b.grob()], None, Axis::X),
      Some(top.grob())
    );
    assert_eq!(common_refpoint_of_array(&[], None, Axis::X), None);
    assert_eq!(
      common_refpoint_of_list(
        Value::list(&[a.self_scm(), Value::int(1), b.self_scm()]),
        None,
        Axis::X
      ),
      Some(top.grob())
    );
    assert_eq!(
      common_refpoint_of_list(Value::NIL, Some(a.grob()), Axis::X),
      Some(a.grob())
    );
    assert!(
      a.has_in_ancestry(Some(top.grob()), Axis::X)
        && !a.has_in_ancestry(Some(top.grob()), Axis::Y)
    );
    assert!(!a.has_in_ancestry(None, Axis::X));
    assert_eq!(a.common_refpoint(None, Axis::X), None);

    // Paper columns.
    let c = column("Column", "'((non-musical . #t))")?;
    assert!(
      !PaperColumn::is_used(c.grob())?
        && !PaperColumn::is_breakable(c.grob())?
        && !PaperColumn::is_musical(c.grob())?
    );
    assert_eq!(PaperColumn::when_mom(c.grob())?, Moment::ZERO);
    let child = item("Child", "'()")?;
    assert!(!Item::is_non_musical(child.grob())?);
    child.set_x_parent(Some(c.grob()));
    assert!(
      Item::is_non_musical(child.grob())? && child.get_column() == Some(c)
    );
    c.set_property(sym!("labels"), scheme("'(a)")?)?;
    assert!(PaperColumn::is_used(c.grob())?);
    let c = column(
      "Column",
      "'((line-break-permission . allow) (shortest-starter-duration . 1/4))",
    )?;
    assert!(
      PaperColumn::is_used(c.grob())?
        && PaperColumn::is_breakable(c.grob())?
        && PaperColumn::is_musical(c.grob())?
    );
    assert!(!PaperColumn::is_extraneous_column_from_ligature(c.grob())?);
    let head = make_grob_from_alist(scheme(
      "'((X-extent . (0 . 2)) (meta . ((name . Head) (classes . (Item)) (interfaces . (rhythmic-head-interface)))))",
    )?)?;
    pointer_group_interface::add_grob(c.grob(), sym!("elements"), head)?;
    assert!(PaperColumn::is_extraneous_column_from_ligature(c.grob())?);
    head.set_x_parent(Some(c.grob()));
    assert!(!PaperColumn::is_extraneous_column_from_ligature(c.grob())?);
    assert_eq!(
      PaperColumn::get_interface_extent(
        c.grob(),
        sym!("rhythmic-head-interface"),
        Axis::X
      )?,
      Interval::new(0.0, 2.0)
    );
    assert!(
      PaperColumn::get_interface_extent(
        c.grob(),
        sym!("note-head-interface"),
        Axis::X
      )?
      .is_empty()
    );

    // Times.
    let when = |n: i64| Moment::from_main(Rational::from_int(n));
    let (ca, cb) = (column("Column", "'()")?, column("Column", "'()")?);
    ca.set_property(sym!("when"), when(1).to_value())?;
    cb.set_property(sym!("when"), when(3).to_value())?;
    let time = spanned_time_interval(Some(ca.item()), Some(cb.item()))?;
    assert_eq!(
      (time.left, time.right, time.length()),
      (when(1), when(3), when(2))
    );
    let time = spanned_time_interval(Some(ca.item()), None)?;
    assert_eq!((time.left, time.right), (when(1), when(1)));
    // Without any column, both ends are the lower bound of the empty interval.
    let time = spanned_time_interval(Some(a), None)?;
    assert_eq!(
      (time.left, time.right),
      (-Moment::INFINITY, -Moment::INFINITY)
    );

    // Columns of a system.
    let root = system(layout())?;
    let mut columns = Vec::new();
    let column_props = [
      "'((line-break-permission . allow))",
      "'()",
      "'((used . #t))",
      "'((line-break-permission . allow))",
      "'((used . #t))",
    ];
    for (i, props) in column_props.into_iter().enumerate() {
      let c = column("Column", props)?;
      c.set_rank(i);
      pointer_group_interface::add_grob(
        root.grob(),
        sym!("columns"),
        c.grob(),
      )?;
      columns.push(c);
    }
    // Up to the last breakable column, unused ones left out.
    assert_eq!(
      root.used_columns()?,
      vec![columns[0], columns[2], columns[3]]
    );
    assert_eq!(root.used_columns_in_range(1, 3)?, vec![columns[2]]);
    assert_eq!(
      root.broken_col_range(columns[0].item(), columns[4].item())?,
      vec![columns[3].item()]
    );
    assert!(
      root
        .broken_col_range(columns[3].item(), columns[4].item())?
        .is_empty()
    );
    assert_eq!((root.column(4)?, root.column(5)?), (Some(columns[4]), None));
    assert_eq!(root.num_footnotes()?, 0);
    assert!(root.get_footnote_grobs_in_range(0, 4)?.is_empty());
    assert_eq!(
      root.get_neighboring_staff(LEFT, a.grob(), RankInterval::longest())?,
      None
    );
    assert!(system(layout())?.used_columns()?.is_empty());
    Ok(())
  });
}
