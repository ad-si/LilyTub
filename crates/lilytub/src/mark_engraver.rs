//! The text of the marks chosen by `Mark_tracking_translator`
//! (the static functions of lily/mark-engraver.cc, which `Mark_performer`
//! and `Jump_engraver` share with the engraver).  The engraver itself is
//! `engravers/mark_engraver.rs`.

use lilytub_scheme::{R, Value, apply, sym};

use crate::context::Context;
use crate::mark_tracking_translator::{
  get_coda_mark_label, get_rehearsal_mark_label, get_segno_mark_label,
};
use crate::prob::as_stream_event;

/// The current mark of one kind: the event (`()` if there is no mark), the
/// name of the grob to create for it and its text (`()` if there is none).
pub struct CurrentMark {
  pub event: Value,
  pub grob_name: Option<&'static str>,
  pub text: Value,
}

impl CurrentMark {
  const NONE: CurrentMark = CurrentMark {
    event: Value::NIL,
    grob_name: None,
    text: Value::NIL,
  };
}

fn format_label(ctx: &'static Context, formatter: Value, label: usize) -> R {
  if label > 0 {
    let proc = ctx.get_property(formatter);
    if proc.is_procedure() {
      return apply(proc, &[Value::int(label as i64), ctx.value()]);
    }
  }
  Ok(Value::NIL)
}

pub fn get_current_performance_mark(ctx: &'static Context) -> R<CurrentMark> {
  // Get the event chosen by Mark_tracking_translator.
  let ev_scm = ctx.get_property(sym!("currentPerformanceMarkEvent"));
  let Some(ev) = as_stream_event(ev_scm) else {
    return Ok(CurrentMark::NONE);
  };

  let mut mark = CurrentMark {
    event: ev_scm,
    grob_name: None,
    text: Value::NIL,
  };
  if ev.in_event_class(sym!("coda-mark-event")) {
    mark.grob_name = Some("CodaMark");
    mark.text = format_label(
      ctx,
      sym!("codaMarkFormatter"),
      get_coda_mark_label(ctx, ev),
    )?;
  } else if ev.in_event_class(sym!("section-label-event")) {
    mark.grob_name = Some("SectionLabel");
    mark.text = ev.get_property(sym!("text"));
  } else if ev.in_event_class(sym!("segno-mark-event")) {
    mark.grob_name = Some("SegnoMark");
    mark.text = format_label(
      ctx,
      sym!("segnoMarkFormatter"),
      get_segno_mark_label(ctx, ev),
    )?;
  }
  Ok(mark)
}

/// The text property of the current performance mark in the given context
/// (`()` if there is no mark).
pub fn get_current_performance_mark_text(context: &'static Context) -> R {
  Ok(get_current_performance_mark(context)?.text)
}

pub fn get_current_rehearsal_mark(ctx: &'static Context) -> R<CurrentMark> {
  // Get the event chosen by Mark_tracking_translator.
  let ev_scm = ctx.get_property(sym!("currentRehearsalMarkEvent"));
  let Some(ev) = as_stream_event(ev_scm) else {
    return Ok(CurrentMark::NONE);
  };

  let mut mark = CurrentMark {
    event: ev_scm,
    grob_name: Some("RehearsalMark"),
    text: Value::NIL,
  };
  if ev.in_event_class(sym!("rehearsal-mark-event")) {
    mark.text = format_label(
      ctx,
      sym!("rehearsalMarkFormatter"),
      get_rehearsal_mark_label(ctx, ev),
    )?;
  } else {
    // ad-hoc-mark-event
    mark.text = ev.get_property(sym!("text"));
  }
  Ok(mark)
}

/// The text property of the current rehearsal mark in the given context
/// (`()` if there is no mark).
pub fn get_current_rehearsal_mark_text(context: &'static Context) -> R {
  Ok(get_current_rehearsal_mark(context)?.text)
}
