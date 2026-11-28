//! lily/bar-number-engraver.cc
//!
//! A bar number is allowed if any of these conditions is met:
//!
//! - there is a bar line,
//! - there is a break point,
//! - we are at the start of the piece.
//!
//! Bar numbers must be allowed at breaks without bar lines (created with
//! explicit \break or \allowBreak) so that there can be a parenthesized
//! bar number at the start of the line.  Breaks are known only way later,
//! so the bar number is created now.  Bar numbers must also be allowed at
//! bar lines without a break point since \noBreak should not influence
//! bar numbers.  However, with nothing more, \allowBreak wouldn't play
//! well with
//!
//!   \set Score.barNumberVisibility = #all-bar-numbers-visible
//!   \override Score.BarNumber.break-visibility = #all-visible
//!
//! as that would create bar numbers at all allowed break points.  If a bar
//! number was created only because a break is allowed and not because of
//! a bar line, its only reason to exist is the break, so it shouldn't be
//! printed if the break point eventually doesn't end up as a break: the
//! middle component of its break-visibility is set to false then.
//!
//! In centerBarNumbers mode, the spanner is broken automatically, so there
//! is no need to restart a spanner at a break point without a bar line.

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::value::Vector;
use lilytub_scheme::{R, Value, apply, number, sym};

use crate::context::{Context, break_allowed};
use crate::engraver::{GrobInfo, announce_end_grob, lookup_acknowledger, make_item, make_spanner};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, LEFT, RIGHT, START};
use crate::grob::{Grob, Item, Spanner, grob_list_to_grob_array};
use crate::moment::Moment;
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator};

// TODO upstream: detect the top staff (stavesFound), and acknowledge
// staff-group system-start-delims.  If we find these, and the top staff is
// in the staff-group, add padding to the bar number.
pub struct BarNumberEngraver {
    /// A regular bar number.
    text: Cell<Option<Item>>,
    /// A centered bar number.
    span: Cell<Option<Spanner>>,
    considered_numbering: Cell<bool>,
    /// There is no bar line at the beginning of the piece, and a break
    /// isn't allowed either, but a bar number is wanted nevertheless.
    saw_bar_line: Cell<bool>,
    /// The value read in process-music, kept for
    /// stop-translation-timestep: the Paper_column_engraver unsets
    /// forbidBreak in stop-translation-timestep, and this avoids a
    /// dependency on engraver order.
    break_allowed_now: Cell<bool>,
}

impl BarNumberEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(BarNumberEngraver {
            text: Cell::new(None),
            span: Cell::new(None),
            considered_numbering: Cell::new(false),
            saw_bar_line: Cell::new(true),
            // Upstream leaves this uninitialized; it is read only after
            // process_music has set it.
            break_allowed_now: Cell::new(false),
        }))
    }

    /// The current command column.  Upstream passes a null pointer on when
    /// the context has none.
    fn command_column(tr: &'static Translator) -> R<&'static Grob> {
        match Grob::unsmob(tr.get_property(sym!("currentCommandColumn"))) {
            Some(column) => Ok(column),
            None => lilytub_scheme::error::misc("Bar_number_engraver", "no current command column", &[]),
        }
    }

    fn create_bar_number(&self, tr: &'static Translator, text: Value) -> R<()> {
        // Quirk kept: an unset centerBarNumbers ('()) counts as true here.
        if tr.get_property(sym!("centerBarNumbers")) != Value::FALSE {
            let column = Grob::unsmob(tr.get_property(sym!("currentCommandColumn")));
            let span = make_spanner(tr, "CenteredBarNumber", Value::NIL)?;
            self.span.set(Some(span));
            let Some(column) = column else {
                return lilytub_scheme::error::misc("Bar_number_engraver", "no current command column", &[]);
            };
            span.set_bound(LEFT, column)?;
            span.set_property(sym!("text"), text)?;
        } else {
            let item = make_item(tr, "BarNumber", Value::NIL)?;
            self.text.set(Some(item));
            item.set_property(sym!("text"), text)?;
        }
        Ok(())
    }

    fn consider_creating_bar_number(&self, tr: &'static Translator) -> R<()> {
        self.considered_numbering.set(true);

        // Time to terminate the previous spanner if applicable.
        if let Some(span) = self.span.get() {
            span.set_bound(RIGHT, BarNumberEngraver::command_column(tr)?)?;
            announce_end_grob(tr, span.grob(), Value::NIL)?;
            self.span.set(None);
        }

        let vis_p = tr.get_property(sym!("barNumberVisibility"));
        if vis_p.is_procedure() {
            let bn = tr.get_property(sym!("currentBarNumber"));
            if number::is_number(bn) {
                let mp = Moment::from_value(tr.get_property(sym!("measurePosition")), Moment::ZERO);
                let mp_scm = mp.to_value();

                if to_bool(apply(vis_p, &[bn, mp_scm])?) {
                    let formatter = tr.get_property(sym!("barNumberFormatter"));
                    let mut formatted_text = Value::NIL;
                    if formatter.is_procedure() {
                        let alt_number = Value::int(i64::from(self.get_alt_number(tr)) - 1);
                        formatted_text = apply(formatter, &[bn, mp_scm, alt_number, tr.context().value()])?;
                    }
                    self.create_bar_number(tr, formatted_text)?;
                }
            }
        }
        Ok(())
    }

    fn acknowledge_bar_line(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        info.item_arg()?;
        self.saw_bar_line.set(true);
        Ok(())
    }

    fn get_alt_number(&self, tr: &'static Translator) -> i32 {
        let alt = tr.get_property(sym!("alternativeNumber"));
        let mut alt_num =
            if number::is_exact_integer(alt) { number::to_i64(alt).and_then(|n| i32::try_from(n).ok()).unwrap_or(0) } else { 0 };

        // TODO upstream: here we have things baked into C++ that should
        // probably be done in Scheme.  Why not just pass the alternative
        // number to the formatter and let the formatter decide whether to
        // use it?
        if alt_num > 0 && tr.get_property(sym!("alternativeNumberingStyle")) != sym!("numbers-with-letters") {
            alt_num = 0;
        }
        alt_num
    }
}

impl TranslatorImpl for BarNumberEngraver {
    fn class_name(&self) -> &'static str {
        "Bar_number_engraver"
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
    fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
        if start_end != START {
            return Value::UNDEFINED;
        }
        let table = engraver_acknowledgers!(BarNumberEngraver, "Bar_number_engraver";
            "bar_line" => acknowledge_bar_line,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        self.break_allowed_now.set(break_allowed(tr.context()));
        if self.break_allowed_now.get() && tr.context().get_property(sym!("centerBarNumbers")) == Value::FALSE {
            self.consider_creating_bar_number(tr)?;
        }
        Ok(())
    }

    fn process_acknowledged(&self, tr: &'static Translator) -> R<()> {
        if !self.considered_numbering.get() && self.saw_bar_line.get() {
            self.consider_creating_bar_number(tr)?;
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        if let Some(text) = self.text.get() {
            text.set_object(sym!("side-support-elements"), grob_list_to_grob_array(tr.get_property(sym!("stavesFound"))));

            if self.break_allowed_now.get()
                && !self.saw_bar_line.get()
                && tr.context().get_property(sym!("centerBarNumbers")) == Value::FALSE
            {
                let bk_vis = text.get_property(sym!("break-visibility"))?;
                let items = match bk_vis.get::<Vector>() {
                    // The general default for break-visibility is
                    // all-visible.
                    None => vec![Value::TRUE; 3],
                    Some(v) => v.to_vec(),
                };
                let bk_vis = Value::vector(items);
                let vector = bk_vis.get::<Vector>().expect("a vector was made");
                if vector.len() < 2 {
                    return lilytub_scheme::error::out_of_range("vector-set!", 2, Value::int(1));
                }
                vector.set(1, Value::FALSE);
                text.set_property(sym!("break-visibility"), bk_vis)?;
            }

            self.text.set(None);
        }

        self.considered_numbering.set(false);
        self.saw_bar_line.set(false);
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Bar_number_engraver", Value::NIL, BarNumberEngraver::create);
}
