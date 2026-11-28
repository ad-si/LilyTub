//! lily/span-bar-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::cxx_sort;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::{Grob, Item, pointer_group_interface};
use crate::translator::{Translator, TranslatorImpl, add_translator};

/// Makes bars that span multiple staves: catches bar lines, and spans a
/// span bar over them if there are at least two.  The vertical alignment
/// of the staves changes the appearance of span bars; the aligner
/// (`Vertical_align_engraver`) adds the dependencies.
pub struct SpanBarEngraver {
    spanbar: Cell<Option<Item>>,
    make_spanbar: Cell<bool>,
    bars: RefCell<Vec<Item>>,
    stubs: RefCell<Vec<Item>>,
}

/// `std::stable_sort` of the bars by the index of their vertical axis
/// group.  Looking up that index reports a programming error for a grob
/// outside of the alignment, so the comparisons must be libc++'s.
fn sort_by_vertical_axis_group_index(bars: &mut [Item]) -> R<()> {
    cxx_sort::stable_sort_by(bars, true, |a, b| {
        Ok(Grob::get_vertical_axis_group_index(a.grob())? < Grob::get_vertical_axis_group_index(b.grob())?)
    })
}

impl SpanBarEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(SpanBarEngraver {
            spanbar: Cell::new(None),
            make_spanbar: Cell::new(false),
            bars: RefCell::new(Vec::new()),
            stubs: RefCell::new(Vec::new()),
        }))
    }

    fn acknowledge_bar_line(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let it = info.item_arg()?;
        if !it.internal_has_interface(sym!("span-bar-interface")) {
            self.bars.borrow_mut().push(it);

            if self.bars.borrow().len() >= 2 && self.spanbar.get().is_none() {
                self.make_spanbar.set(true);
            }
        }
        Ok(())
    }

    fn acknowledge_span_bar_stub(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.stubs.borrow_mut().push(info.item_arg()?);
        Ok(())
    }
}

impl TranslatorImpl for SpanBarEngraver {
    fn class_name(&self) -> &'static str {
        "Span_bar_engraver"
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
        let table = engraver_acknowledgers!(SpanBarEngraver, "Span_bar_engraver";
            "bar_line" => acknowledge_bar_line,
            "span_bar_stub" => acknowledge_span_bar_stub,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_acknowledged(&self, tr: &'static Translator) -> R<()> {
        if self.make_spanbar.get() {
            let spanbar = make_item(tr, "SpanBar", Value::NIL)?;
            self.spanbar.set(Some(spanbar));
            let bars: Vec<Item> = self.bars.borrow().clone();
            for bar in bars {
                pointer_group_interface::add_grob(spanbar.grob(), sym!("elements"), bar.grob())?;
            }
            // TODO upstream: more bar lines could be acknowledged, but
            // they would not be added to the group.
            self.make_spanbar.set(false);
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        if let Some(spanbar) = self.spanbar.get() {
            // Span_bar_stub_engraver creates stubs in contexts where no
            // bar line was created.  If that is because a Bar_engraver
            // there was told not to create a BarLine at this point, it
            // sets SpanBarStub.allow-span-bar and .allow-span-bar-above to
            // #f.  Such a stub goes among the SpanBar's elements, so that
            // the SpanBar avoids drawing through the staff.
            let stubs: Vec<Item> = self.stubs.borrow().clone();
            for stub in stubs {
                if !stub.get_property_bool(sym!("allow-span-bar"))? || !stub.get_property_bool(sym!("allow-span-bar-above"))? {
                    self.bars.borrow_mut().push(stub);
                    pointer_group_interface::add_grob(spanbar.grob(), sym!("elements"), stub.grob())?;
                }
            }

            // Because of alignAboveContext and alignBelowContext, grobs
            // are not necessarily announced in the order of their layout.
            let mut bars: Vec<Item> = self.bars.borrow().clone();
            sort_by_vertical_axis_group_index(&mut bars)?;
            *self.bars.borrow_mut() = bars.clone();

            let num_bars = bars.len();
            let mut allow_above = false;
            for i in 0..num_bars {
                let bar = bars[i];
                let is_bottom = i + 1 == num_bars;
                let allow_below = !is_bottom
                    && bar.get_property_bool(sym!("allow-span-bar"))?
                    && bars[i + 1].get_property_bool(sym!("allow-span-bar-above"))?;
                bar.set_object(
                    sym!("has-span-bar"),
                    Value::cons(
                        if allow_below { spanbar.self_scm() } else { Value::FALSE },
                        if allow_above { spanbar.self_scm() } else { Value::FALSE },
                    ),
                );
                allow_above = allow_below;
            }

            self.spanbar.set(None);
        }
        self.bars.borrow_mut().clear();
        self.stubs.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Span_bar_engraver", Value::NIL, SpanBarEngraver::create);
}
