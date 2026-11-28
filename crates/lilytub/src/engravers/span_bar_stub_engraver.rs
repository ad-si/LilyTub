//! lily/span-bar-stub-engraver.cc

use std::any::Any;
use std::cell::RefCell;

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::context_property::GrobPropertyInfo;
use crate::engraver::{GrobInfo, announce_grob_in_context, lookup_acknowledger, make_grob_info};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::{Grob, Item, extract_grob_set};
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::warn;

/// Creates SpanBarStub grobs in the contexts that a grouping context
/// contains and a SpanBar traverses, but that have no bar lines of their
/// own (e.g. the Dynamics and Lyrics between the staves of a PianoStaff).
///
/// Contexts do not know whether they end up above or below other
/// contexts.  The VerticalAxisGroup created in each context tells:
/// `axis_groups` relates them to their contexts, and is weeded of unused
/// contexts after each time step.
///
/// SpanBarStubs exist for pure height calculations only.  They are never
/// visible, and never made in contexts where BarLines are engraved.
pub struct SpanBarStubEngraver {
    spanbars: RefCell<Vec<&'static Grob>>,
    /// The axis groups with the contexts of their engravers, latest first.
    axis_groups: RefCell<Vec<(&'static Grob, &'static Context)>>,
}

impl SpanBarStubEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(SpanBarStubEngraver { spanbars: RefCell::new(Vec::new()), axis_groups: RefCell::new(Vec::new()) }))
    }

    fn acknowledge_span_bar(&self, _tr: &'static Translator, i: GrobInfo) -> R<()> {
        self.spanbars.borrow_mut().push(i.grob());
        Ok(())
    }

    fn acknowledge_hara_kiri_group_spanner(&self, _tr: &'static Translator, i: GrobInfo) -> R<()> {
        self.axis_groups.borrow_mut().insert(0, (i.grob(), i.origin_engraver().context()));
        Ok(())
    }
}

impl TranslatorImpl for SpanBarStubEngraver {
    fn class_name(&self) -> &'static str {
        "Span_bar_stub_engraver"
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
        let table = engraver_acknowledgers!(SpanBarStubEngraver, "Span_bar_stub_engraver";
            "span_bar" => acknowledge_span_bar,
            "hara_kiri_group_spanner" => acknowledge_hara_kiri_group_spanner,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_acknowledged(&self, tr: &'static Translator) -> R<()> {
        if self.spanbars.borrow().is_empty() {
            return Ok(());
        }

        let axis_groups: Vec<(&'static Grob, &'static Context)> = self.axis_groups.borrow().clone();
        let Some(&(first_group, _)) = axis_groups.first() else {
            warn::programming_error("At least one vertical axis group needs to be created in the first time step.", "");
            return Ok(());
        };
        // At the beginning of a score there is no alignment yet, and no
        // need for stubs.
        if Grob::get_root_vertical_alignment(Some(first_group)).is_none() {
            return Ok(());
        }

        let spanbars: Vec<&'static Grob> = self.spanbars.borrow().clone();
        for spanbar in spanbars {
            let bars = extract_grob_set(Some(spanbar), sym!("elements"))?;
            let mut bar_axis_indices: Vec<usize> = Vec::new();
            for bar in &bars {
                let i = Grob::get_vertical_axis_group_index(bar)?;
                if i >= 0 {
                    bar_axis_indices.push(i as usize);
                }
            }
            let mut affected_contexts: Vec<&'static Context> = Vec::new();
            let mut keep_extent: Vec<bool> = Vec::new();
            for &(g, c) in &axis_groups {
                if c.is_removable() {
                    continue;
                }

                // An index of -1 (no axis group found) becomes the
                // largest `vsize`, as upstream.
                let j = Grob::get_vertical_axis_group_index(g)? as isize as usize;
                // Upstream reads the first and last index unchecked.
                let (Some(&first), Some(&last)) = (bar_axis_indices.first(), bar_axis_indices.last()) else {
                    return lilytub_scheme::error::misc(
                        "Span_bar_stub_engraver::process_acknowledged",
                        "no bar line of ~a is in a vertical axis group: GNU LilyPond reads past the end of an empty vector",
                        &[spanbar.self_scm()],
                    );
                };
                if j > first && j < last && !bar_axis_indices.contains(&j) {
                    let mut k = 0;
                    while k < bar_axis_indices.len() {
                        if bar_axis_indices[k] > j {
                            break;
                        }
                        k += 1;
                    }
                    // `j > first` makes k at least 1.
                    k -= 1;

                    if c.get_parent().is_some() {
                        // Quirk: k counts the bars that are in an axis
                        // group, but indexes all bars.
                        keep_extent.push(bars[k].get_property_bool(sym!("allow-span-bar"))?);
                        affected_contexts.push(c);
                    }
                }
            }

            for (j, ctx) in affected_contexts.iter().enumerate() {
                let it = Item::new(GrobPropertyInfo::new(ctx, sym!("SpanBarStub")).updated()?)?;
                it.set_x_parent(Some(spanbar));
                let gi = make_grob_info(tr, it.grob(), spanbar.self_scm())?;
                announce_grob_in_context(gi, START, Some(ctx))?;
                if !keep_extent[j] {
                    it.suicide();
                }
            }
        }

        self.spanbars.borrow_mut().clear();
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        // Forget unused contexts.
        self.axis_groups.borrow_mut().retain(|(_, c)| !c.is_removable());
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Span_bar_stub_engraver", Value::NIL, SpanBarStubEngraver::create);
}
