//! `Repeat_styler` announces the boundaries of repeated sections on
//! behalf of the iterators of `\repeat` and `\alternative` music
//! (lily/repeat-styler.cc).
//!
//! Each `Volta_repeat_iterator` creates a styler, and each
//! `Alternative_sequence_iterator` uses the styler of its enclosing
//! repeat.  Upstream has a subclass per style; here the style is a tag.

use std::cell::Cell;

use lilypot_scheme::{R, Value, sym};

use super::send_to_context;
use crate::geometry::{CENTER, Direction, START, STOP};
use crate::moment::Moment;
use crate::music_iterator::MusicIterator;
use crate::prob::{Prob, make_music_by_name};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    /// A no-op styler.
    Null,
    /// The styler of `\repeat segno`.
    Segno,
    /// The styler of `\repeat volta`.
    Volta,
}

pub struct RepeatStyler {
    style: Style,
    owner: &'static MusicIterator,
    spanned_time: Cell<(Moment, Moment)>,
    repeat_count: Cell<i64>,
    alternative_depth: Cell<usize>,
    reported_return_depth: Cell<usize>,
    reported_return: Cell<bool>,
    /// Segno style only.
    coda_marks_enabled: Cell<bool>,
}

impl RepeatStyler {
    fn create(style: Style, owner: &'static MusicIterator) -> &'static RepeatStyler {
        // Stylers are shared between iterators and live as long as they do.
        Box::leak(Box::new(RepeatStyler {
            style,
            owner,
            spanned_time: Cell::new((Moment::INFINITY, Moment::INFINITY)),
            repeat_count: Cell::new(2),
            alternative_depth: Cell::new(0),
            reported_return_depth: Cell::new(0),
            reported_return: Cell::new(false),
            coda_marks_enabled: Cell::new(true),
        }))
    }

    pub fn create_null(owner: &'static MusicIterator) -> &'static RepeatStyler {
        RepeatStyler::create(Style::Null, owner)
    }

    pub fn create_segno(owner: &'static MusicIterator) -> &'static RepeatStyler {
        RepeatStyler::create(Style::Segno, owner)
    }

    pub fn create_volta(owner: &'static MusicIterator) -> &'static RepeatStyler {
        RepeatStyler::create(Style::Volta, owner)
    }

    /// The lifetime of the repeat in the timeline of the score, which was
    /// passed into `report_start`.
    pub fn spanned_time(&self) -> (Moment, Moment) {
        self.spanned_time.get()
    }

    /// Whether `report_return` has been called at least once.
    pub fn reported_return(&self) -> bool {
        self.reported_return.get()
    }

    /// Reports that a repeat has started.  `repeat_count` is the number of
    /// times the section is performed from this starting point.
    pub fn report_start(&self, spanned_time: (Moment, Moment), repeat_count: i64) -> R<()> {
        self.spanned_time.set(spanned_time);
        self.repeat_count.set(repeat_count);
        self.derived_report_start()
    }

    /// Reports that an alternative group is starting.
    ///
    /// `start` is START if the start of the group is aligned with the
    /// start of the repeated section, otherwise CENTER.  `end` is STOP if
    /// the end of the group is aligned with the end of the repeated
    /// section, otherwise CENTER.  `in_order` tells whether the
    /// alternatives are performed in order.
    ///
    /// Returns whether volta brackets should be enabled over this group.
    pub fn report_alternative_group_start(&self, start: Direction, end: Direction, in_order: bool) -> bool {
        self.alternative_depth.set(self.alternative_depth.get() + 1);
        self.derived_report_alternative_group_start(start, end, in_order)
    }

    /// Reports that an alternative has started.  `alt_num` is the index
    /// (1-...) of the alternative within its group.
    pub fn report_alternative_start(&self, alt: Option<&'static Prob>, alt_num: i64, volta_depth: usize, volta_nums: Value) -> R<()> {
        self.derived_report_alternative_start(alt, alt_num, volta_depth, volta_nums)
    }

    /// Reports that it is time to return to the start of the repeated
    /// section.  `alt_num` is the index (1-...) of the alternative that is
    /// ending, or 0 for a simple repeat with no alternatives.
    pub fn report_return(&self, alt_num: i64, return_count: i64) -> R<()> {
        // When two \alternative groups are nested and both are end-aligned,
        // we report returns for the deeper one and then remain silent when
        // the outer one tries to report.
        if self.alternative_depth.get() < self.reported_return_depth.get() {
            return Ok(());
        }
        self.reported_return_depth.set(self.alternative_depth.get());
        self.reported_return.set(true);
        self.derived_report_return(alt_num, return_count)
    }

    /// Reports that the last alternative of a group has ended.
    pub fn report_alternative_group_end(&self, alt: &'static Prob, volta_depth: usize) -> R<()> {
        self.derived_report_alternative_group_end(alt, volta_depth)?;

        // Paranoia.
        if self.alternative_depth.get() > 0 {
            self.alternative_depth.set(self.alternative_depth.get() - 1);
            if self.alternative_depth.get() == 0 {
                self.reported_return_depth.set(0);
            }
        }
        Ok(())
    }

    fn send(&self, ev: &Prob) -> R<()> {
        send_to_context(ev, self.owner.get_context().expect("iterator without context"))
    }

    fn report_end_event(&self, event_name: &str, alt_num: i64, repeat_count: i64, return_count: i64) -> R<()> {
        let ev = make_music_by_name(event_name)?;
        ev.set_spot(self.owner.get_music().origin());

        if alt_num > 0 {
            ev.set_property(sym!("alternative-number"), Value::int(alt_num));
        }
        if repeat_count > 0 {
            ev.set_property(sym!("repeat-count"), Value::int(repeat_count));
        }
        if return_count >= 0 {
            ev.set_property(sym!("return-count"), Value::int(return_count));
        }

        // Currently, repeat-body-start-moment helps detect conflicting
        // jumps.
        ev.set_property(sym!("repeat-body-start-moment"), self.spanned_time.get().0.to_value());

        self.send(ev)
    }

    fn report_alternative_event(&self, element: Option<&'static Prob>, d: Direction, volta_depth: usize, volta_nums: Value) -> R<()> {
        let ev = make_music_by_name("AlternativeEvent")?;
        if let Some(element) = element {
            ev.set_spot(element.origin());
        }
        ev.set_property(sym!("alternative-dir"), d.to_value());
        ev.set_property(sym!("volta-depth"), Value::int(volta_depth as i64));
        ev.set_property(sym!("volta-numbers"), volta_nums);
        self.send(ev)
    }

    /// Segno style: reports a segno mark, or a coda mark for an alternative.
    fn report_mark(&self, music: &Prob, alt_num: i64) -> R<()> {
        let ev = make_music_by_name(if alt_num == 0 { "SegnoMarkEvent" } else { "CodaMarkEvent" })?;
        ev.set_spot(music.origin());
        self.send(ev)
    }

    /// Segno style: whether coda marks stand in for volta brackets at the
    /// current depth.
    fn marks_alternatives_with_codas(&self) -> bool {
        self.coda_marks_enabled.get() && self.alternative_depth.get() < 2
    }

    fn derived_report_start(&self) -> R<()> {
        match self.style {
            Style::Null => Ok(()),
            Style::Segno => {
                if self.repeat_count.get() < 2 {
                    return Ok(());
                }
                self.report_mark(self.owner.get_music(), 0)
            }
            Style::Volta => {
                let ev = make_music_by_name("VoltaRepeatStartEvent")?;
                ev.set_spot(self.owner.get_music().origin());
                if self.repeat_count.get() > 0 {
                    ev.set_property(sym!("repeat-count"), Value::int(self.repeat_count.get()));
                }
                self.send(ev)
            }
        }
    }

    fn derived_report_alternative_group_start(&self, start: Direction, end: Direction, in_order: bool) -> bool {
        match self.style {
            // Disable volta brackets.
            Style::Null => false,
            Style::Segno => {
                if self.repeat_count.get() < 2 {
                    return false;
                }

                // Coda marks are sufficiently informative when the
                // alternatives appear at the tail of the repeated section
                // and are performed in order.  The repeat body must also not
                // be empty.  In other cases, we fall back on volta brackets
                // and simplify our D.S. instructions.
                if self.alternative_depth.get() == 1 {
                    let aligned_at_start = start == START;
                    let aligned_at_end = end == STOP;
                    self.coda_marks_enabled.set(!aligned_at_start && aligned_at_end && in_order);
                }

                // ... and nested alternatives always get volta brackets.
                !self.marks_alternatives_with_codas()
            }
            Style::Volta => self.repeat_count.get() >= 1,
        }
    }

    fn derived_report_alternative_start(
        &self,
        element: Option<&'static Prob>,
        alt_num: i64,
        volta_depth: usize,
        volta_nums: Value,
    ) -> R<()> {
        let dir = if alt_num == 1 { START } else { CENTER };
        match self.style {
            Style::Null => Ok(()),
            Style::Segno => {
                if self.repeat_count.get() < 2 {
                    return Ok(());
                }

                if self.marks_alternatives_with_codas() {
                    // In general, there is no reason to mark an empty
                    // passage.  Importantly, this allows "al Coda"
                    // structures where the final alternative has no music
                    // and a section label is defined at the same moment.
                    if let Some(element) = element
                        && !(element.get_length()?.is_zero() && element.start_mom()?.grace_part.is_zero())
                    {
                        self.report_mark(element, alt_num)?;
                    }
                    Ok(())
                } else {
                    self.report_alternative_event(element, dir, volta_depth, volta_nums)
                }
            }
            Style::Volta => {
                if self.repeat_count.get() < 1 {
                    return Ok(());
                }
                self.report_alternative_event(element, dir, volta_depth, volta_nums)
            }
        }
    }

    fn derived_report_return(&self, alt_num: i64, return_count: i64) -> R<()> {
        match self.style {
            Style::Null => Ok(()),
            Style::Segno => {
                let reps = self.repeat_count.get();
                if reps < 2 {
                    return Ok(());
                }

                if self.marks_alternatives_with_codas() {
                    // Allow a detailed D.S. al ... instruction.
                    self.report_end_event("DalSegnoEvent", alt_num, reps, return_count)
                } else {
                    // We have fallen back on notating alternatives with
                    // volta brackets.  Keep redundant information out of
                    // our D.S. instructions.
                    self.report_end_event("DalSegnoEvent", -1, -1, -1)
                }
            }
            Style::Volta => {
                let reps = if alt_num < 1 { self.repeat_count.get() } else { 0 };
                self.report_end_event("VoltaRepeatEndEvent", alt_num, reps, return_count)
            }
        }
    }

    fn derived_report_alternative_group_end(&self, element: &'static Prob, volta_depth: usize) -> R<()> {
        match self.style {
            Style::Null => Ok(()),
            Style::Segno => {
                if self.repeat_count.get() < 2 {
                    return Ok(());
                }
                // Though marks are enabled, we don't mark the end.
                if self.marks_alternatives_with_codas() {
                    return Ok(());
                }
                self.report_alternative_event(Some(element), STOP, volta_depth, Value::NIL)
            }
            Style::Volta => {
                if self.repeat_count.get() < 1 {
                    return Ok(());
                }
                self.report_alternative_event(Some(element), STOP, volta_depth, Value::NIL)
            }
        }
    }
}
