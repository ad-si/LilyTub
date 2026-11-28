//! lily/figured-bass-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value, apply, equal, sym};

use crate::context::Context;
use crate::engraver::{announce_end_grob, make_item, make_spanner, non_null};
use crate::font::text_interface;
use crate::geometry::{LEFT, RIGHT};
use crate::grob::{Grob, GrobArray, Item, Spanner, pointer_group_interface};
use crate::layout::{align_interface, axis_group_interface};
use crate::moment::Moment;
use crate::prob::{Prob, as_stream_event};
use crate::rational::Rational;
use crate::scm::to_bool;
use crate::simple_event_listener::BooleanEventListener;
use crate::translator::{Translator, TranslatorImpl, add_translator, get_event_length_at};
use crate::translator_listeners;

#[derive(Clone, Copy)]
struct FigureGroup {
    group: Option<Spanner>,
    continuation_line: Option<Spanner>,

    number: Value,
    alteration: Value,
    augmented: Value,
    diminished: Value,
    augmented_slash: Value,
    text: Value,

    figure_item: Option<Item>,
    current_event: Option<&'static Prob>,
}

impl FigureGroup {
    fn new() -> FigureGroup {
        FigureGroup {
            group: None,
            continuation_line: None,
            number: Value::FALSE,
            alteration: Value::FALSE,
            augmented: Value::FALSE,
            diminished: Value::FALSE,
            augmented_slash: Value::FALSE,
            text: Value::FALSE,
            figure_item: None,
            current_event: None,
        }
    }

    /// Resets all figure information to `#f`.
    fn reset_figure(&mut self) {
        self.number = Value::FALSE;
        self.alteration = Value::FALSE;
        self.augmented = Value::FALSE;
        self.diminished = Value::FALSE;
        self.augmented_slash = Value::FALSE;
        self.text = Value::FALSE;
    }

    fn group_is_equal_to(&self, evt: &Prob) -> bool {
        equal(self.number, evt.get_property(sym!("figure")))
            && equal(self.alteration, evt.get_property(sym!("alteration")))
            && equal(self.augmented, evt.get_property(sym!("augmented")))
            && equal(self.diminished, evt.get_property(sym!("diminished")))
            && equal(self.augmented_slash, evt.get_property(sym!("augmented-slash")))
            && equal(self.text, evt.get_property(sym!("text")))
    }

    fn is_continuation(&self) -> bool {
        self.current_event.is_some_and(|ev| self.group_is_equal_to(ev))
    }

    fn assign_from_event(&mut self, currevt: &Prob, item: Item) {
        // Upstream reads the figure from the group's current event and the
        // rest from the argument; the only caller passes the same event.
        if let Some(current_event) = self.current_event {
            self.number = current_event.get_property(sym!("figure"));
        }
        self.alteration = currevt.get_property(sym!("alteration"));
        self.augmented = currevt.get_property(sym!("augmented"));
        self.diminished = currevt.get_property(sym!("diminished"));
        self.augmented_slash = currevt.get_property(sym!("augmented-slash"));
        self.text = currevt.get_property(sym!("text"));
        self.figure_item = Some(item);
    }
}

pub struct FiguredBassEngraver {
    groups: RefCell<Vec<FigureGroup>>,
    alignment: Cell<Option<Spanner>>,
    new_events: RefCell<Vec<&'static Prob>>,
    continuation: Cell<bool>,
    new_event_found: Cell<bool>,

    stop_moment: Cell<Moment>,
    rest_listener: BooleanEventListener,
}

impl FiguredBassEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(FiguredBassEngraver {
            groups: RefCell::new(Vec::new()),
            alignment: Cell::new(None),
            new_events: RefCell::new(Vec::new()),
            continuation: Cell::new(false),
            new_event_found: Cell::new(false),
            stop_moment: Cell::new(Moment::ZERO),
            rest_listener: BooleanEventListener::new(),
        }))
    }

    // The groups are copied out and written back, so that the list is not
    // borrowed while grobs are made or Scheme code runs.
    fn group_count(&self) -> usize {
        self.groups.borrow().len()
    }

    fn group(&self, i: usize) -> FigureGroup {
        self.groups.borrow()[i]
    }

    fn set_group(&self, i: usize, group: FigureGroup) {
        self.groups.borrow_mut()[i] = group;
    }

    /// Whether the time of the events heard last is still running.
    fn before_stop_moment(&self, tr: &'static Translator) -> bool {
        tr.now_mom().main_part < self.stop_moment.get().main_part || tr.now_mom().grace_part < Rational::ZERO
    }

    fn listen_rest(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.rest_listener.listen(ev);
        Ok(())
    }

    fn listen_bass_figure(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.new_event_found.set(true);
        let stop = tr.now_mom() + get_event_length_at(ev, tr.now_mom());
        if self.stop_moment.get() < stop {
            self.stop_moment.set(stop);
        }

        // A figure without continuation is not even added to the existing
        // spanner: it is placed separately, which fixes some layout issues.
        if to_bool(tr.get_property(sym!("useBassFigureExtenders"))) && !to_bool(ev.get_property(sym!("no-continuation"))) {
            let mut groups = self.groups.borrow_mut();
            for group in groups.iter_mut() {
                if group.current_event.is_none() && group.group_is_equal_to(ev) {
                    group.current_event = Some(ev);
                    self.continuation.set(true);
                    return Ok(());
                }
            }
        }
        self.new_events.borrow_mut().push(ev);
        Ok(())
    }

    fn center_continuations(&self, consecutive_lines: &[Spanner]) -> R<()> {
        let mut left_figs: Vec<&'static Grob> = Vec::new();
        for line in consecutive_lines.iter().rev() {
            let left =
                non_null(line.get_bound(LEFT)?, "Figured_bass_engraver::center_continuations", "the left bound of a continuation line")?;
            left_figs.push(left.grob());
        }

        let ga = GrobArray::new();
        ga.set_array(&left_figs);

        for line in consecutive_lines.iter().rev() {
            line.set_object(sym!("figures"), ga.smobbed_copy());
        }
        Ok(())
    }

    fn center_repeated_continuations(&self) -> R<()> {
        const FUNCTION: &str = "Figured_bass_engraver::center_repeated_continuations";
        let column_of =
            |line: Spanner, d| -> R<_> { Ok(non_null(line.get_bound(d)?, FUNCTION, "a bound of a continuation line")?.get_column()) };

        let mut consecutive_lines: Vec<Spanner> = Vec::new();
        for i in 0..self.group_count() {
            let cont_line = self.group(i).continuation_line;
            let mut extends = false;
            if let Some(cont_line) = cont_line {
                extends = consecutive_lines.is_empty()
                    || (column_of(consecutive_lines[0], LEFT)? == column_of(cont_line, LEFT)?
                        && column_of(consecutive_lines[0], RIGHT)? == column_of(cont_line, RIGHT)?);
            }
            match cont_line {
                Some(cont_line) if extends => consecutive_lines.push(cont_line),
                _ => {
                    self.center_continuations(&consecutive_lines)?;
                    consecutive_lines.clear();
                }
            }
        }

        self.center_continuations(&consecutive_lines)
    }

    fn clear_spanners(&self, tr: &'static Translator) -> R<()> {
        let Some(alignment) = self.alignment.get() else { return Ok(()) };

        announce_end_grob(tr, alignment.grob(), Value::NIL)?;
        self.alignment.set(None);

        if to_bool(tr.get_property(sym!("figuredBassCenterContinuations"))) {
            self.center_repeated_continuations()?;
        }

        for i in 0..self.group_count() {
            if let Some(group) = self.group(i).group {
                announce_end_grob(tr, group.grob(), Value::NIL)?;
                self.groups.borrow_mut()[i].group = None;
            }

            if let Some(line) = self.group(i).continuation_line {
                announce_end_grob(tr, line.grob(), Value::NIL)?;
                self.groups.borrow_mut()[i].continuation_line = None;
            }
        }

        // Upstream: "Check me, groups_.clear () ?"
        Ok(())
    }

    fn create_grobs(&self, tr: &'static Translator) -> R<()> {
        const FUNCTION: &str = "Figured_bass_engraver::create_grobs";
        let muscol = Item::unsmob(tr.get_property(sym!("currentMusicalColumn")));
        let muscol = || non_null(muscol, FUNCTION, "currentMusicalColumn").map(Item::grob);
        let alignment = match self.alignment.get() {
            Some(alignment) => alignment,
            None => {
                let alignment = make_spanner(tr, "BassFigureAlignment", Value::NIL)?;
                self.alignment.set(Some(alignment));
                alignment.set_bound(LEFT, muscol()?)?;
                alignment
            }
        };
        alignment.set_bound(RIGHT, muscol()?)?;

        let proc = tr.get_property(sym!("figuredBassFormatter"));
        for i in 0..self.group_count() {
            let mut group = self.group(i);

            if let Some(current_event) = group.current_event {
                let item = make_item(tr, "BassFigure", current_event.value())?;
                group.assign_from_event(current_event, item);

                let line = match group.group {
                    Some(line) => line,
                    None => {
                        let line = make_spanner(tr, "BassFigureLine", Value::NIL)?;
                        group.group = Some(line);
                        line.set_bound(LEFT, muscol()?)?;
                        align_interface::add_element(alignment.grob(), line.grob())?;
                        line
                    }
                };
                self.set_group(i, group);

                if tr.get_property(sym!("implicitBassFigures")).iter().any(|figure| figure == group.number) {
                    item.set_property(sym!("transparent"), Value::TRUE)?;
                    item.set_property(sym!("implicit"), Value::TRUE)?;
                }

                let mut number = group.number;
                if group.number.is_nil()
                    && group.text.is_nil()
                    && group.alteration.is_nil()
                    && group.augmented.is_nil()
                    && group.diminished.is_nil()
                    && group.augmented_slash.is_nil()
                {
                    // Convert `<_>` to an invisible digit.
                    number = Value::int(0);
                    item.set_property(sym!("transparent"), Value::TRUE)?;
                    item.set_property(sym!("implicit"), Value::TRUE)?;
                }

                let mut text = group.text;
                if !text_interface::is_markup(text)? && proc.is_procedure() {
                    text = apply(proc, &[number, current_event.value(), tr.context().value()])?;
                }

                item.set_property(sym!("text"), text)?;

                axis_group_interface::add_element(line.grob(), item.grob())?;
            }

            if let Some(continuation_line) = group.continuation_line {
                // UGH upstream: this should connect to the bass staff and
                // get the note heads.  For now the hidden figure gets a
                // default value, so that the extenders of different figures
                // always end at the same position, e.g. in <12 5> <12 5>.
                let text = if proc.is_procedure() {
                    let event = non_null(group.current_event, FUNCTION, "the event of a continued figure")?;
                    let event_scm = event.clone_prob();
                    let event = as_stream_event(event_scm).expect("the copy of a stream event");
                    event.set_property(sym!("alteration"), Value::FALSE);
                    event.set_property(sym!("augmented"), Value::FALSE);
                    event.set_property(sym!("diminished"), Value::FALSE);
                    event.set_property(sym!("augmented-slash"), Value::FALSE);

                    apply(proc, &[Value::int(0), event_scm, tr.context().value()])?
                } else {
                    Value::str("0")
                };

                let figure_item = non_null(group.figure_item, FUNCTION, "the figure of a continuation line")?;
                figure_item.set_property(sym!("transparent"), Value::TRUE)?;
                figure_item.set_property(sym!("text"), text)?;
                continuation_line.set_bound(RIGHT, figure_item.grob())?;
            }

            if let Some(line) = group.group {
                line.set_bound(RIGHT, muscol()?)?;
            }
        }
        Ok(())
    }

    fn add_brackets(&self, tr: &'static Translator) -> R<()> {
        let mut encompass: Vec<&'static Grob> = Vec::new();
        let mut inside = false;
        for i in 0..self.group_count() {
            let group = self.group(i);
            let Some(current_event) = group.current_event else { continue };

            if to_bool(current_event.get_property(sym!("bracket-start"))) {
                inside = true;
            }

            if inside && let Some(figure_item) = group.figure_item {
                encompass.push(figure_item.grob());
            }

            if to_bool(current_event.get_property(sym!("bracket-stop"))) {
                inside = false;

                let brack = make_item(tr, "BassFigureBracket", current_event.value())?;
                for &elt in &encompass {
                    pointer_group_interface::add_grob(brack.grob(), sym!("elements"), elt)?;
                }
                encompass.clear();
            }
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(FiguredBassEngraver, "Figured_bass_engraver";
        "rest" => listen_rest,
        "bass_figure" => listen_bass_figure,
    )
}

impl TranslatorImpl for FiguredBassEngraver {
    fn class_name(&self) -> &'static str {
        "Figured_bass_engraver"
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

    fn start_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        if self.before_stop_moment(tr) {
            return Ok(());
        }

        self.rest_listener.reset();
        self.new_events.borrow_mut().clear();
        for group in self.groups.borrow_mut().iter_mut() {
            group.current_event = None;
        }

        self.continuation.set(false);
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        if self.groups.borrow().is_empty() || self.before_stop_moment(tr) {
            return Ok(());
        }

        let found = self.groups.borrow().iter().any(|group| group.current_event.is_some());

        if !found {
            self.clear_spanners(tr)?;
        }
        Ok(())
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        let use_extenders = to_bool(tr.get_property(sym!("useBassFigureExtenders")));
        if self.alignment.get().is_some() && !use_extenders && !self.before_stop_moment(tr) {
            self.clear_spanners(tr)?;
        }

        // With a rest, or without new or continued events, all spanners end.
        if (!self.continuation.get() && self.new_events.borrow().is_empty())
            || (self.rest_listener.heard() && to_bool(tr.get_property(sym!("ignoreFiguredBassRest"))))
        {
            self.clear_spanners(tr)?;
            self.groups.borrow_mut().clear();
            return Ok(());
        }

        if !self.new_event_found.get() {
            return Ok(());
        }

        self.new_event_found.set(false);

        // Alignments need no syncing without extenders.
        if !use_extenders {
            self.clear_spanners(tr)?;
        }

        if !self.continuation.get() {
            self.clear_spanners(tr)?;
            self.groups.borrow_mut().clear();
        }

        {
            let mut groups = self.groups.borrow_mut();
            let mut k = 0;
            for &new_event in self.new_events.borrow().iter() {
                while k < groups.len() && groups[k].current_event.is_some() {
                    k += 1;
                }

                if k >= groups.len() {
                    groups.push(FigureGroup::new());
                }

                groups[k].reset_figure();
                groups[k].current_event = Some(new_event);
                groups[k].figure_item = None;
                k += 1;
            }

            for group in groups.iter_mut() {
                if !group.is_continuation() {
                    group.reset_figure();
                }
            }
        }

        if use_extenders {
            let mut junk_continuations: Vec<usize> = Vec::new();
            for i in 0..self.group_count() {
                let mut group = self.group(i);

                if group.is_continuation() {
                    if group.continuation_line.is_none() {
                        let line = make_spanner(tr, "BassFigureContinuation", Value::NIL)?;
                        let item = group.figure_item;
                        group.continuation_line = Some(line);
                        self.set_group(i, group);
                        let item = non_null(item, "Figured_bass_engraver::process_music", "the figure a continuation line starts at")?;
                        line.set_bound(LEFT, item.grob())?;

                        // Not added as a child: that would cache the wrong
                        // (pre-break) stencil when callbacks are triggered.
                        line.set_y_parent(group.group.map(Spanner::grob));
                        pointer_group_interface::add_grob(line.grob(), sym!("figures"), item.grob())?;

                        group.figure_item = None;
                        self.set_group(i, group);
                    }
                } else if group.continuation_line.is_some() {
                    junk_continuations.push(i);
                }
            }

            // Upstream: "Ugh, repeated code."
            let mut consecutive: Vec<Spanner> = Vec::new();
            let line_of = |i: usize| -> Spanner {
                self.group(junk_continuations[i]).continuation_line.expect("a junked group has a continuation line")
            };
            if to_bool(tr.get_property(sym!("figuredBassCenterContinuations"))) {
                for i in 0..=junk_continuations.len() {
                    if i < junk_continuations.len() && (i == 0 || junk_continuations[i - 1] == junk_continuations[i] - 1) {
                        consecutive.push(line_of(i));
                    } else {
                        self.center_continuations(&consecutive)?;
                        consecutive.clear();
                        if i < junk_continuations.len() {
                            consecutive.push(line_of(i));
                        }
                    }
                }
            }
            for &i in &junk_continuations {
                self.groups.borrow_mut()[i].continuation_line = None;
            }
        }

        self.create_grobs(tr)?;
        self.add_brackets(tr)
    }
}

pub(crate) fn init() {
    add_translator("Figured_bass_engraver", listeners(), FiguredBassEngraver::create);
}
