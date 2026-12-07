//! Tests of what the differential Scheme tests (`tests/ly/layout-*.scm`)
//! cannot reach: functions without a Scheme interface, and those that need
//! a system with its paper score.  The expected values are worked out by
//! hand from the upstream code.

use lilytub_scheme::{R, Value, apply, eval_str, intern, module, sym};

use crate::geometry::{Axis, Interval, LEFT, RIGHT};
use crate::grob::{Grob, GrobArray, System, extract_grob_set};
use crate::output_def::OutputDef;
use crate::paper_score::PaperScore;
use crate::prob::as_stream_event;

use super::{
  accidental_placement, articulations, axis_group_interface, fingering_column,
  script_column, self_alignment_interface,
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

fn layout() -> &'static OutputDef {
  let layout = OutputDef::new();
  layout.set_variable(intern("line-thickness"), Value::real(0.1));
  layout
}

/// A grob of the class given, with the interfaces and properties given as
/// Scheme source.
fn make(
  layout: &'static OutputDef,
  class: &str,
  name: &str,
  interfaces: &str,
  props: &str,
) -> R<&'static Grob> {
  let alist = eval_str(&format!(
    "(append {props} '((meta . ((name . {name}) (classes . ({class})) (interfaces . (grob-interface {interfaces}))))))"
  ))?;
  let g = apply(eval_str("lilytub:make-grob")?, &[alist, layout.value()])?;
  Ok(Grob::unsmob(g).expect("grob"))
}

/// What the score engraver does for a new grob.
fn typeset(root: System, g: &'static Grob) -> R<()> {
  // `lilytub:make-grob` has set the layout, which the system wants to do.
  g.set_layout(None);
  root.typeset_grob(g)
}

fn names(grobs: &[&'static Grob]) -> Vec<String> {
  grobs.iter().map(|g| g.name()).collect()
}

fn intervals(vector: Value) -> Vec<Interval> {
  vector
    .get::<lilytub_scheme::value::Vector>()
    .expect("vector")
    .iter()
    .map(Interval::from_value)
    .collect()
}

#[test]
fn pure_heights_of_a_group_in_a_score() {
  with_runtime(|| {
    let layout = layout();
    let ps = PaperScore::new(layout);
    let root = make(
      layout,
      "System",
      "System",
      "axis-group-interface",
      "'((axes . (0 1)))",
    )?
    .as_system()
    .expect("system");
    root.set_layout(None);
    ps.typeset_system(root);

    // Five columns; a line may be broken at those of rank 0, 2 and 4.
    let mut columns = Vec::new();
    for rank in 0..5 {
      let props = if rank % 2 == 0 {
        "'((axes . (0)) (non-musical . #t) (line-break-permission . allow))"
      } else {
        "'((axes . (0)))"
      };
      let col = make(
        layout,
        "Paper_column",
        "Column",
        "paper-column-interface axis-group-interface",
        props,
      )?;
      let col = col.as_paper_column().expect("paper column");
      typeset(root, col.grob())?;
      root.add_column(col)?;
      columns.push(col);
    }
    root.set_bound(LEFT, columns[0].grob())?;
    root.set_bound(RIGHT, columns[4].grob())?;

    let g = make(
      layout,
      "Spanner",
      "VerticalAxisGroup",
      "axis-group-interface",
      "'((axes . (1)))",
    )?;
    typeset(root, g)?;
    axis_group_interface::add_element(root.grob(), g)?;

    // A spans the score and grows with the line; B covers the last
    // measure; C is outside the staff, below the first measure; D sits
    // in the breakable column in the middle.
    let a = make(
      layout,
      "Spanner",
      "A",
      "",
      "`((Y-extent . ,(ly:make-unpure-pure-container (lambda (g) '(0 . 0)) (lambda (g start end) (cons (- (+ start 1)) end)))))",
    )?;
    let b = make(layout, "Spanner", "B", "", "'((Y-extent . (5 . 6)))")?;
    let c = make(
      layout,
      "Spanner",
      "C",
      "",
      "'((Y-extent . (0 . 1)) (outside-staff-priority . 100) (direction . -1))",
    )?;
    let d = make(layout, "Item", "D", "", "'((Y-extent . (10 . 11)))")?;
    for (sp, left, right) in [(a, 0, 4), (b, 3, 4), (c, 0, 1)] {
      let sp = sp.as_spanner().expect("spanner");
      sp.set_bound(LEFT, columns[left].grob())?;
      sp.set_bound(RIGHT, columns[right].grob())?;
    }
    d.set_x_parent(Some(columns[2].grob()));
    // C comes first, to see the grobs sorted by priority.
    for e in [c, a, b, d] {
      typeset(root, e)?;
      axis_group_interface::add_element(g, e)?;
    }

    root.pre_processing()?;
    assert_eq!(
      crate::grob::missing::paper_score_get_break_ranks(ps.value())?[..],
      [0, 2, 4]
    );

    let relevant =
      axis_group_interface::calc_pure_relevant_grobs(g.self_scm())?;
    assert_eq!(
      names(&GrobArray::unsmob(relevant).expect("grob array").array()),
      ["A", "B", "D", "C"]
    );
    g.set_object(sym!("pure-relevant-grobs"), relevant);
    g.set_object(
      sym!("pure-Y-common"),
      axis_group_interface::calc_pure_y_common(g.self_scm())?,
    );
    assert_eq!(Grob::unsmob(g.get_object(sym!("pure-Y-common"))?), Some(g));

    // C is moved below the staff heights of its measure by
    // `Interval::unite_disjoint`, which (as upstream) translates it
    // upwards by the distance it should go down.
    let moved = -(-1.0 + -0.46 - 1.0);
    let heights = axis_group_interface::adjacent_pure_heights(g.self_scm())?;
    assert_eq!(
      intervals(heights.car()?),
      [Interval::new(-1.0, 1.0 + moved), Interval::new(-3.0, 11.0)]
    );
    assert_eq!(
      intervals(heights.cdr()?),
      [Interval::new(-1.0, 11.0), Interval::new(-3.0, 6.0)]
    );

    g.set_property(sym!("adjacent-pure-heights"), heights)?;
    for _ in 0..2 {
      // The second round reads the cache of the spanner.
      assert_eq!(
        axis_group_interface::begin_of_line_pure_height(g, 0)?,
        Interval::new(-1.0, 1.0 + moved)
      );
      assert_eq!(
        axis_group_interface::begin_of_line_pure_height(g, 2)?,
        Interval::new(-3.0, 11.0)
      );
      assert_eq!(
        axis_group_interface::rest_of_line_pure_height(g, 0, 2)?,
        Interval::new(-1.0, 11.0)
      );
      assert_eq!(
        axis_group_interface::rest_of_line_pure_height(g, 2, 4)?,
        Interval::new(-3.0, 6.0)
      );
      assert_eq!(
        axis_group_interface::rest_of_line_pure_height(g, 0, 4)?,
        Interval::new(-3.0, 11.0)
      );
      assert!(
        axis_group_interface::rest_of_line_pure_height(g, 4, 4)?.is_empty()
      );
    }

    // A group below a vertical alignment sums up the two parts.
    let alignment = make(
      layout,
      "Spanner",
      "VerticalAlignment",
      "align-interface axis-group-interface",
      "'((axes . (1)))",
    )?;
    g.set_y_parent(Some(alignment));
    assert_eq!(
      axis_group_interface::relative_pure_height(g, 0, 2)?,
      Interval::new(-1.0, 11.0)
    );
    assert_eq!(
      axis_group_interface::relative_pure_height(g, 2, 4)?,
      Interval::new(-3.0, 11.0)
    );

    // Something that is no spanner has no such heights.
    assert_eq!(
      axis_group_interface::begin_of_line_pure_height(d, 0)?,
      Interval::new(0.0, 0.0)
    );

    let mut children = Vec::new();
    axis_group_interface::get_children(g, &mut children)?;
    assert_eq!(names(&children), ["VerticalAxisGroup", "C", "A", "B", "D"]);
    assert!(
      axis_group_interface::has_axis(g, Axis::Y)?
        && !axis_group_interface::has_axis(g, Axis::X)?
    );
    assert_eq!(
      axis_group_interface::staff_extent(
        root.grob(),
        None,
        Axis::Y,
        g,
        Axis::Y
      )?,
      Interval::EMPTY
    );
    Ok(())
  });
}

#[test]
fn accidentals_are_grouped_by_note_name() {
  with_runtime(|| {
    let layout = layout();
    let placement = make(
      layout,
      "Item",
      "AccidentalPlacement",
      "accidental-placement-interface",
      "'()",
    )?;
    let accidental = |octave: i32,
                      step: i32,
                      tied: bool,
                      forced: bool|
     -> R<&'static Grob> {
      let head = make(
        layout,
        "Item",
        "NoteHead",
        "",
        &format!(
          "`((cause . ,(ly:make-stream-event (ly:make-event-class 'note-event) `((pitch . ,(ly:make-pitch {octave} {step} 1/2))))))"
        ),
      )?;
      let acc = make(
        layout,
        "Item",
        "Accidental",
        "accidental-interface",
        if forced { "'((forced . #t))" } else { "'()" },
      )?;
      acc.set_y_parent(Some(head));
      if tied {
        acc.set_object(
          sym!("tie"),
          make(layout, "Spanner", "Tie", "", "'()")?.self_scm(),
        );
      }
      Ok(acc)
    };
    let (c0, c1, e0, c2) = (
      accidental(0, 0, false, false)?,
      accidental(1, 0, true, false)?,
      accidental(0, 2, true, true)?,
      accidental(2, 0, false, false)?,
    );
    accidental_placement::add_accidental(placement, c0, false, 7)?;
    accidental_placement::add_accidental(placement, c1, false, 8)?;
    accidental_placement::add_accidental(placement, e0, true, 7)?;
    accidental_placement::add_accidental(placement, c2, true, 7)?;
    assert_eq!(c0.get_x_parent(), Some(placement));

    // New note names go to the front; within one, the latest accidental does.
    let groups: Vec<(Value, Vec<&'static Grob>)> = placement
      .get_object(sym!("accidental-grobs"))?
      .iter()
      .map(|entry| {
        (
          entry.car().expect("key"),
          entry
            .cdr()
            .expect("grobs")
            .iter()
            .filter_map(Grob::unsmob)
            .collect(),
        )
      })
      .collect();
    let key = |notename: i64, source: i64| {
      Value::cons(Value::int(notename), Value::int(source))
    };
    assert_eq!(groups.len(), 3);
    assert!(
      lilytub_scheme::equal(groups[0].0, key(0, 7)) && groups[0].1 == [c2]
    );
    assert!(
      lilytub_scheme::equal(groups[1].0, key(2, 7)) && groups[1].1 == [e0]
    );
    assert!(
      lilytub_scheme::equal(groups[2].0, key(0, 1)) && groups[2].1 == [c1, c0]
    );

    // An accidental without a pitch is left alone.
    let orphan = make(layout, "Item", "Accidental", "", "'()")?;
    orphan.set_y_parent(Some(make(layout, "Item", "NoteHead", "", "'()")?));
    apply(
      eval_str("ly:expect-warning")?,
      &[Value::str("note head has no event cause")],
    )?;
    accidental_placement::add_accidental(placement, orphan, false, 7)?;
    assert_eq!(orphan.get_x_parent(), None);

    // Tied accidentals that are not forced only remind after a break.
    let (mut reminders, mut real) = (Vec::new(), Vec::new());
    accidental_placement::split_accidentals(
      placement,
      &mut reminders,
      &mut real,
    )?;
    assert_eq!((reminders, real), (vec![c1], vec![c2, e0, c0]));

    let item = make(layout, "Item", "Left", "", "'()")?;
    // Upstream does not empty its lists between placements: the second
    // placement adds the accidentals of the first once more.
    assert_eq!(
      accidental_placement::get_relevant_accidentals(
        &[placement, placement],
        item
      )?,
      vec![c2, e0, c0, c2, e0, c0, c2, e0, c0]
    );
    eval_str(
      "(ly:set-option 'warning-as-error #t) (ly:check-expected-warnings) (ly:set-option 'warning-as-error #f)",
    )?;
    Ok(())
  });
}

#[test]
fn articulations_inside_and_outside_of_chords() {
  with_runtime(|| {
    let event = |class: &str, props: &str| -> R<&'static crate::prob::Prob> {
      Ok(
        as_stream_event(eval_str(&format!(
          "(ly:make-stream-event (ly:make-event-class '{class}) {props})"
        ))?)
        .expect("stream event"),
      )
    };
    let inside = event("string-number-event", "'((string-number . 2))")?;
    let fingering = event("fingering-event", "'((digit . 1))")?;
    let notes = [
      event("note-event", "'()")?,
      event("note-event", "'()")?,
      event("note-event", "'()")?,
      event("note-event", "'()")?,
    ];
    notes[1].set_property(
      sym!("articulations"),
      Value::list(&[fingering.value(), inside.value()]),
    );
    notes[2]
      .set_property(sym!("articulations"), Value::list(&[fingering.value()]));
    let outside = [
      event("string-number-event", "'((string-number . 5))")?,
      event("string-number-event", "'((string-number . 6))")?,
    ];

    // The events from outside the chord go to the notes without one of
    // their own, in order; the last one serves all remaining notes.
    let list =
      articulations::articulation_list(&notes, &outside, "string-number-event");
    let expected = Value::list(&[
      outside[0].value(),
      inside.value(),
      outside[1].value(),
      outside[1].value(),
    ]);
    assert!(lilytub_scheme::equal(list, expected));
    let list =
      articulations::articulation_list(&notes, &[], "string-number-event");
    assert!(lilytub_scheme::equal(
      list,
      Value::list(&[Value::NIL, inside.value(), Value::NIL, Value::NIL])
    ));
    Ok(())
  });
}

#[test]
fn grobs_join_their_columns() {
  with_runtime(|| {
    let layout = layout();

    let column = make(
      layout,
      "Item",
      "ScriptColumn",
      "script-column-interface",
      "'()",
    )?;
    let script = make(
      layout,
      "Item",
      "Script",
      "script-interface",
      "'((script-priority . 100))",
    )?;
    let text = make(layout, "Item", "TextScript", "", "'()")?;
    script_column::add_side_positioned(column, script)?;
    // Without a script priority a grob does not take part.
    script_column::add_side_positioned(column, text)?;
    assert_eq!(
      extract_grob_set(Some(column), sym!("scripts"))?,
      vec![script]
    );
    assert_eq!(
      Grob::unsmob(script.get_object(sym!("script-column"))?),
      Some(column)
    );
    assert!(text.get_object(sym!("script-column"))?.is_nil());

    let fingerings = make(
      layout,
      "Item",
      "FingeringColumn",
      "fingering-column-interface",
      "'()",
    )?;
    let fingering = make(layout, "Item", "Fingering", "", "'()")?;
    fingering_column::add_fingering(fingerings, fingering)?;
    assert_eq!(
      extract_grob_set(Some(fingerings), sym!("fingerings"))?,
      vec![fingering]
    );
    assert_eq!(fingering.get_x_parent(), Some(fingerings));
    assert_eq!(
      fingering.get_property_data(sym!("Y-offset")),
      eval_str("ly:grob::x-parent-positioning")?
    );

    // Aligning on the parent adds to the offset there is.
    let parent =
      make(layout, "Item", "Parent", "", "'((X-extent . (0 . 10)))")?;
    let child = make(
      layout,
      "Item",
      "Child",
      "",
      "'((X-extent . (0 . 4)) (self-alignment-X . 1) (parent-alignment-X . 0) (X-offset . 0.5))",
    )?;
    child.set_x_parent(Some(parent));
    self_alignment_interface::set_aligned_on_parent(child, Axis::X)?;
    assert!(child.get_property_data(sym!("X-offset")).is_procedure());
    assert_eq!(
      child.relative_coordinate(Some(parent), Axis::X)?,
      0.5 + (5.0 - 4.0)
    );
    Ok(())
  });
}
