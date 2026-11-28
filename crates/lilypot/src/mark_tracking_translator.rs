//! Chooses which marks `Mark_engraver` should engrave and `Mark_performer`
//! perform (lily/mark-tracking-translator.cc).

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, number, sym};

use crate::context::Context;
use crate::prob::{Prob, assign_event_once};
use crate::scm::is_integer;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

#[derive(Clone, Copy, PartialEq, Eq)]
enum EventType {
    None,
    AdHocMark,
    DefaultCodaMark,
    DefaultRehearsalMark,
    DefaultSegnoMark,
    SectionLabel,
    SpecificCodaMark,
    SpecificRehearsalMark,
    SpecificSegnoMark,
}

pub struct MarkTrackingTranslator {
    // Rehearsal marks, ad-hoc marks.
    rehearsal_ev: Cell<Option<&'static Prob>>,
    rehearsal_ev_type: Cell<EventType>,
    // Coda marks, section labels, segno marks.
    performance_ev: Cell<Option<&'static Prob>>,
    performance_ev_type: Cell<EventType>,
    first_time: Cell<bool>,
}

/// `from_scm<size_t> (v, 0)`: only a non-negative exact integer counts.
fn label_number(v: Value) -> usize {
    if !number::is_exact_integer(v) {
        return 0;
    }
    number::to_i64(v).and_then(|n| usize::try_from(n).ok()).unwrap_or(0)
}

/// The label for a coda mark event during process_music.  It may be
/// specified in the event or come from the context.
pub fn get_coda_mark_label(context: &Context, ev: &Prob) -> usize {
    let mut n = label_number(ev.get_property(sym!("label")));
    if n < 1 {
        n = label_number(context.get_property(sym!("codaMarkCount"))) + 1;
    }
    n
}

/// The label for a rehearsal mark event during process_music.  It may be
/// specified in the event or come from the context.
pub fn get_rehearsal_mark_label(context: &Context, ev: &Prob) -> usize {
    let mut n = label_number(ev.get_property(sym!("label")));
    if n < 1 {
        n = label_number(context.get_property(sym!("rehearsalMark")));
    }
    n
}

/// The label for a segno event during process_music.  It may be specified
/// in the event or come from the context.
pub fn get_segno_mark_label(context: &Context, ev: &Prob) -> usize {
    let mut n = label_number(ev.get_property(sym!("label")));
    if n < 1 {
        n = label_number(context.get_property(sym!("segnoMarkCount"))) + 1;
    }
    n
}

impl MarkTrackingTranslator {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(MarkTrackingTranslator {
            rehearsal_ev: Cell::new(None),
            rehearsal_ev_type: Cell::new(EventType::None),
            performance_ev: Cell::new(None),
            performance_ev_type: Cell::new(EventType::None),
            first_time: Cell::new(true),
        }))
    }

    fn clear_events(&self, tr: &'static Translator) -> R<()> {
        if self.performance_ev_type.get() != EventType::None {
            self.performance_ev.set(None);
            self.performance_ev_type.set(EventType::None);
            tr.context().unset_property(sym!("currentPerformanceMarkEvent"))?;
        }

        if self.rehearsal_ev_type.get() != EventType::None {
            self.rehearsal_ev.set(None);
            self.rehearsal_ev_type.set(EventType::None);
            tr.context().unset_property(sym!("currentRehearsalMarkEvent"))?;
        }
        Ok(())
    }

    fn set_performance_event(&self, tr: &'static Translator, type_: EventType, ev: &'static Prob) -> R<()> {
        self.performance_ev.set(Some(ev));
        self.performance_ev_type.set(type_);
        tr.context().set_property(sym!("currentPerformanceMarkEvent"), ev.value())
    }

    fn set_rehearsal_event(&self, tr: &'static Translator, type_: EventType, ev: &'static Prob) -> R<()> {
        self.rehearsal_ev.set(Some(ev));
        self.rehearsal_ev_type.set(type_);
        tr.context().set_property(sym!("currentRehearsalMarkEvent"), ev.value())
    }

    fn set_performance_event_once(&self, tr: &'static Translator, type_: EventType, ev: &'static Prob) -> R<bool> {
        if !assign_event_once(&self.performance_ev, ev) {
            return Ok(false);
        }
        self.set_performance_event(tr, type_, ev)?;
        Ok(true)
    }

    fn set_rehearsal_event_once(&self, tr: &'static Translator, type_: EventType, ev: &'static Prob) -> R<bool> {
        if !assign_event_once(&self.rehearsal_ev, ev) {
            return Ok(false);
        }
        self.set_rehearsal_event(tr, type_, ev)?;
        Ok(true)
    }

    fn listen_ad_hoc_mark(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        // Ad-hoc marks are not rehearsal marks, but they lead to the
        // creation of RehearsalMark grobs for backward compatibility, so
        // this conflict check is simple: complain about everything to
        // incentivize using something else, such as \sectionLabel, \jump,
        // \textMark or \textEndMark.
        self.set_rehearsal_event_once(tr, EventType::AdHocMark, ev)?;
        Ok(())
    }

    fn listen_coda_mark(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        let label = ev.get_property(sym!("label"));
        if !is_integer(label) {
            // \codaMark \default
            //
            // Ignore a default coda mark at the beginning of a piece.
            // There is no use case in mind here; this is merely for
            // consistency with segni.
            if !self.first_time.get() {
                match self.performance_ev_type.get() {
                    // Silently ignore default coda mark events after we
                    // have any coda mark event.
                    EventType::DefaultCodaMark | EventType::SpecificCodaMark => {}
                    // Check others.
                    _ => {
                        self.set_performance_event_once(tr, EventType::DefaultCodaMark, ev)?;
                    }
                }
            }
        } else {
            // A specific coda mark.
            match self.performance_ev_type.get() {
                // Silently replace a default coda mark.
                EventType::DefaultCodaMark => self.set_performance_event(tr, EventType::SpecificCodaMark, ev)?,
                // Check others.
                _ => {
                    self.set_performance_event_once(tr, EventType::SpecificCodaMark, ev)?;
                }
            }
        }
        Ok(())
    }

    fn listen_rehearsal_mark(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        let label = ev.get_property(sym!("label"));
        if !is_integer(label) {
            // \mark \default
            //
            // Silently ignore default rehearsal mark events after we have
            // any rehearsal mark.
            match self.rehearsal_ev_type.get() {
                EventType::DefaultRehearsalMark | EventType::SpecificRehearsalMark => {}
                _ => {
                    self.set_rehearsal_event_once(tr, EventType::DefaultRehearsalMark, ev)?;
                }
            }
        } else {
            // A specific mark.
            match self.rehearsal_ev_type.get() {
                // Silently replace a default rehearsal mark.
                EventType::DefaultRehearsalMark => self.set_rehearsal_event(tr, EventType::SpecificRehearsalMark, ev)?,
                // Check others.
                _ => {
                    self.set_rehearsal_event_once(tr, EventType::SpecificRehearsalMark, ev)?;
                }
            }
        }
        Ok(())
    }

    fn listen_section_label(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.set_performance_event_once(tr, EventType::SectionLabel, ev)?;
        Ok(())
    }

    fn listen_segno_mark(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        let label = ev.get_property(sym!("label"));
        if !is_integer(label) {
            // \segnoMark \default
            //
            // Ignore a default segno at the beginning of a piece.
            if !self.first_time.get() {
                match self.performance_ev_type.get() {
                    // Silently ignore default segno events after we have
                    // any segno event.
                    EventType::DefaultSegnoMark | EventType::SpecificSegnoMark => {}
                    // Check others.
                    _ => {
                        self.set_performance_event_once(tr, EventType::DefaultSegnoMark, ev)?;
                    }
                }
            }
        } else {
            // A specific segno.
            match self.performance_ev_type.get() {
                // Silently replace a default segno.
                EventType::DefaultSegnoMark => self.set_performance_event(tr, EventType::SpecificSegnoMark, ev)?,
                // Check others.
                _ => {
                    self.set_performance_event_once(tr, EventType::SpecificSegnoMark, ev)?;
                }
            }
        }
        Ok(())
    }
}

impl TranslatorImpl for MarkTrackingTranslator {
    fn class_name(&self) -> &'static str {
        "Mark_tracking_translator"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn listener_list(&self) -> Value {
        listeners()
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        let context = tr.context();
        // Initialize segnoMarkCount to indicate that we are no longer at
        // the beginning.
        if self.first_time.get() {
            context.set_property(sym!("codaMarkCount"), Value::int(0))?;
            context.set_property(sym!("segnoMarkCount"), Value::int(0))?;
        }

        // Update the counter for the chosen mark.  Those for segno and
        // coda marks are incremented at the end of the timestep so that
        // there is no inconsistency in value during iteration or
        // translators' process_music.
        //
        // The rehearsal mark count is handled differently to support its
        // legacy interface: the user may set the property directly rather
        // than with \mark.
        match (self.performance_ev_type.get(), self.performance_ev.get()) {
            (EventType::DefaultCodaMark | EventType::SpecificCodaMark, Some(ev)) => {
                let label = get_coda_mark_label(context, ev);
                if label > 0 {
                    context.set_property(sym!("codaMarkCount"), Value::int(label as i64))?;
                }
            }
            (EventType::DefaultSegnoMark | EventType::SpecificSegnoMark, Some(ev)) => {
                let label = get_segno_mark_label(context, ev);
                if label > 0 {
                    context.set_property(sym!("segnoMarkCount"), Value::int(label as i64))?;
                }
            }
            _ => {}
        }

        if let (EventType::DefaultRehearsalMark | EventType::SpecificRehearsalMark, Some(ev)) =
            (self.rehearsal_ev_type.get(), self.rehearsal_ev.get())
        {
            let label = get_rehearsal_mark_label(context, ev);
            if label > 0 {
                context.set_property(sym!("rehearsalMark"), Value::int(label as i64 + 1))?;
            }
        }

        self.clear_events(tr)?;
        self.first_time.set(false);
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(MarkTrackingTranslator, "Mark_tracking_translator";
        "ad_hoc_mark" => listen_ad_hoc_mark,
        "coda_mark" => listen_coda_mark,
        "rehearsal_mark" => listen_rehearsal_mark,
        "section_label" => listen_section_label,
        "segno_mark" => listen_segno_mark,
    )
}

pub(crate) fn init() {
    add_translator("Mark_tracking_translator", listeners(), MarkTrackingTranslator::create);
}
