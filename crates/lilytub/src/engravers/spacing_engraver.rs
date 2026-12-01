//! lily/spacing-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_spanner, property_grob};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, LEFT, RIGHT, START};
use crate::grob::{PaperColumn, Spanner, pointer_group_interface};
use crate::moment::Moment;
use crate::prob::{Prob, assign_event_once};
use crate::rational::Rational;
use crate::scm::{from_rational, is_rational, to_rational};
use crate::translator::{Translator, TranslatorImpl, add_translator, get_event_length};
use crate::translator_listeners;

/// A rhythmic grob and the moment at which it ends.
#[derive(Clone, Copy)]
struct RhythmicTuple {
    info: GrobInfo,
    end: Rational,
}

/// `std::min`: the first argument wins a tie.
fn min(a: Rational, b: Rational) -> Rational {
    if b < a { b } else { a }
}

/// Acknowledges rhythmic elements, for initialising the spacing fields
/// of the columns.
pub struct SpacingEngraver {
    /// Upstream keeps these in a heap ordered by `end`.  Only the minimum
    /// is ever asked for, and the order among equal ends is not
    /// observable, so a plain vector does.
    playing_durations: RefCell<Vec<RhythmicTuple>>,
    now_durations: RefCell<Vec<RhythmicTuple>>,
    /// Filled, but never read, upstream as well.
    stopped_durations: RefCell<Vec<RhythmicTuple>>,
    now: Cell<Moment>,
    spacing: Cell<Option<Spanner>>,
    start_section: Cell<Option<&'static Prob>>,
}

impl SpacingEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(SpacingEngraver {
            playing_durations: RefCell::new(Vec::new()),
            now_durations: RefCell::new(Vec::new()),
            stopped_durations: RefCell::new(Vec::new()),
            now: Cell::new(Moment::ZERO),
            spacing: Cell::new(None),
            start_section: Cell::new(None),
        }))
    }

    fn listen_spacing_section(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        assign_event_once(&self.start_section, ev);
        Ok(())
    }

    fn start_spanner(&self, tr: &'static Translator) -> R<Spanner> {
        assert!(self.spacing.get().is_none(), "Spacing_engraver::start_spanner: there is a spacing spanner already");

        let spacing = make_spanner(tr, "SpacingSpanner", Value::NIL)?;
        self.spacing.set(Some(spacing));
        let col = property_grob(tr, sym!("currentCommandColumn"))?;
        spacing.set_bound(LEFT, col)?;
        Ok(spacing)
    }

    fn stop_spanner(&self, tr: &'static Translator) -> R<()> {
        if let Some(spacing) = self.spacing.get() {
            let p = property_grob(tr, sym!("currentCommandColumn"))?;

            spacing.set_bound(RIGHT, p)?;
            self.spacing.set(None);
        }
        Ok(())
    }

    /// The spacing spanner; upstream uses it unchecked in the
    /// acknowledgers.
    fn spacing_for_wish(&self) -> R<Spanner> {
        match self.spacing.get() {
            Some(spacing) => Ok(spacing),
            None => lilytub_scheme::error::misc(
                "Spacing_engraver",
                "no SpacingSpanner to add a wish to: GNU LilyPond dereferences a null pointer",
                &[],
            ),
        }
    }

    fn acknowledge_note_spacing(&self, _tr: &'static Translator, i: GrobInfo) -> R<()> {
        pointer_group_interface::add_grob(self.spacing_for_wish()?.grob(), sym!("wishes"), i.grob())
    }

    fn acknowledge_staff_spacing(&self, _tr: &'static Translator, i: GrobInfo) -> R<()> {
        pointer_group_interface::add_grob(self.spacing_for_wish()?.grob(), sym!("wishes"), i.grob())
    }

    fn acknowledge_rhythmic_grob(&self, _tr: &'static Translator, i: GrobInfo) -> R<()> {
        self.add_starter_duration(i)
    }

    fn acknowledge_rhythmic_head(&self, _tr: &'static Translator, i: GrobInfo) -> R<()> {
        self.add_starter_duration(i)
    }

    fn add_starter_duration(&self, i: GrobInfo) -> R<()> {
        if i.grob().internal_has_interface(sym!("lyric-syllable-interface"))
            || i.grob().internal_has_interface(sym!("multi-measure-interface"))
        {
            return Ok(());
        }

        // Only durations that are not grace notes count.
        let now = self.now.get();
        if now.grace_part.is_zero()
            && let Some(r) = i.event_cause()?
            && r.in_event_class(sym!("rhythmic-event"))
        {
            let len = get_event_length(r).main_part;
            self.now_durations.borrow_mut().push(RhythmicTuple { info: i, end: now.main_part + len });
        }
        Ok(())
    }

    /// The index of an entry of `playing_durations` with the least end.
    fn front(&self) -> Option<usize> {
        let playing = self.playing_durations.borrow();
        let mut best: Option<usize> = None;
        for (i, t) in playing.iter().enumerate() {
            if best.is_none_or(|b| t.end < playing[b].end) {
                best = Some(i);
            }
        }
        best
    }
}

fn listeners() -> Value {
    translator_listeners!(SpacingEngraver, "Spacing_engraver";
        "spacing_section" => listen_spacing_section,
    )
}

impl TranslatorImpl for SpacingEngraver {
    fn class_name(&self) -> &'static str {
        "Spacing_engraver"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn is_engraver(&self) -> bool {
        true
    }
    fn is_midi(&self) -> bool {
        false
    }
    fn listener_list(&self) -> Value {
        listeners()
    }
    fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
        if start_end != START {
            return Value::UNDEFINED;
        }
        let table = engraver_acknowledgers!(SpacingEngraver, "Spacing_engraver";
            "staff_spacing" => acknowledge_staff_spacing,
            "note_spacing" => acknowledge_note_spacing,
            "rhythmic_head" => acknowledge_rhythmic_head,
            "rhythmic_grob" => acknowledge_rhythmic_grob,
        );
        lookup_acknowledger(table, sym)
    }

    fn initialize(&self, tr: &'static Translator) -> R<()> {
        self.now.set(tr.now_mom());
        Ok(())
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        self.stop_spanner(tr)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if self.start_section.get().is_some() && self.spacing.get().is_some() {
            self.stop_spanner(tr)?;
        }

        if self.spacing.get().is_none() {
            self.start_spanner(tr)?;
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        let musical_column = PaperColumn::unsmob(tr.get_property(sym!("currentMusicalColumn")));

        let spacing = match self.spacing.get() {
            Some(spacing) => spacing,
            None => self.start_spanner(tr)?,
        };

        // Upstream uses both columns unchecked.
        let Some(musical_column) = musical_column else {
            return lilytub_scheme::error::misc(
                "Spacing_engraver::stop_translation_timestep",
                "currentMusicalColumn is not a paper column: GNU LilyPond dereferences a null pointer",
                &[],
            );
        };
        musical_column.set_object(sym!("spacing"), spacing.self_scm());
        property_grob(tr, sym!("currentCommandColumn"))?.set_object(sym!("spacing"), spacing.self_scm());

        let proportional_scm = tr.get_property(sym!("proportionalNotationDuration"));
        let proportional = if is_rational(proportional_scm) { to_rational(proportional_scm) } else { -Rational::INFINITY };
        if proportional >= Rational::ZERO {
            let scm = from_rational(proportional)?;
            musical_column.set_property(sym!("shortest-playing-duration"), scm)?;
            musical_column.set_property(sym!("shortest-starter-duration"), scm)?;
            musical_column.set_property(sym!("used"), Value::TRUE)?;
            return Ok(());
        }

        let mut shortest_playing = Rational::INFINITY;
        let playing: Vec<RhythmicTuple> = self.playing_durations.borrow().clone();
        for t in &playing {
            if let Some(ev) = t.info.event_cause()? {
                let len = get_event_length(ev).main_part;
                shortest_playing = min(shortest_playing, len);
            }
        }
        let mut starter = Rational::INFINITY;

        let now_durations: Vec<RhythmicTuple> = self.now_durations.borrow().clone();
        for nd in &now_durations {
            // Upstream passes the cause on unchecked.
            let Some(ev) = nd.info.event_cause()? else {
                return lilytub_scheme::error::misc(
                    "Spacing_engraver::stop_translation_timestep",
                    "rhythmic grob ~a has lost its cause: GNU LilyPond dereferences a null pointer",
                    &[nd.info.grob().self_scm()],
                );
            };
            let len = get_event_length(ev).main_part;
            if !len.is_zero() {
                starter = min(starter, len);
                self.playing_durations.borrow_mut().push(*nd);
            }
        }
        self.now_durations.borrow_mut().clear();

        shortest_playing = min(shortest_playing, starter);

        // Upstream asserts that `starter` is not zero here; it cannot be.
        musical_column.set_property(sym!("shortest-playing-duration"), from_rational(shortest_playing)?)?;
        musical_column.set_property(sym!("shortest-starter-duration"), from_rational(starter)?)?;
        Ok(())
    }

    fn start_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        self.start_section.set(None);

        let now = tr.now_mom();
        self.now.set(now);
        self.stopped_durations.borrow_mut().clear();

        while let Some(i) = self.front()
            && self.playing_durations.borrow()[i].end < now.main_part
        {
            self.playing_durations.borrow_mut().swap_remove(i);
        }
        while let Some(i) = self.front()
            && self.playing_durations.borrow()[i].end == now.main_part
        {
            let t = self.playing_durations.borrow_mut().swap_remove(i);
            self.stopped_durations.borrow_mut().push(t);
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Spacing_engraver", listeners(), SpacingEngraver::create);
}
