//! Iterator of `\alternative { ... }`
//! (lily/alternative-sequence-iterator.cc).

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, apply, module, sym};

use super::repeat_styler::RepeatStyler;
use super::sequential_iterator::SequentialIterator;
use super::volta_repeat_iterator::VoltaRepeatIterator;
use crate::context::as_context;
use crate::geometry::{CENTER, START, STOP};
use crate::iterator_constructor;
use crate::moment::Moment;
use crate::music_iterator::{IteratorImpl, MusicIterator};
use crate::prob::as_music;
use crate::scm::{is_integer, to_bool, to_i64};

struct AlternativeInfo {
    return_count: usize,
}

pub struct AlternativeSequenceIterator {
    base: SequentialIterator,
    first_time: Cell<bool>,
    volta_brackets_enabled: Cell<bool>,
    volta_bracket_depth: Cell<usize>,
    done_count: Cell<usize>,
    /// List of `(context symbol value)`.
    alt_restores: Cell<Value>,
    repeat_styler: Cell<Option<&'static RepeatStyler>>,
    alt_info: RefCell<Vec<AlternativeInfo>>,
}

impl Default for AlternativeSequenceIterator {
    fn default() -> AlternativeSequenceIterator {
        AlternativeSequenceIterator {
            base: SequentialIterator::default(),
            first_time: Cell::new(true),
            volta_brackets_enabled: Cell::new(true),
            volta_bracket_depth: Cell::new(1),
            done_count: Cell::new(0),
            alt_restores: Cell::new(Value::NIL),
            repeat_styler: Cell::new(None),
            alt_info: RefCell::new(Vec::new()),
        }
    }
}

/// `from_scm<size_t>`: a non-negative exact integer.
fn to_size(v: Value) -> Option<usize> {
    if is_integer(v) { usize::try_from(to_i64(v)).ok() } else { None }
}

impl AlternativeSequenceIterator {
    /// The number of enclosing `\alternative`s with volta brackets enabled
    /// (not limited to the current `\repeat`, all the way to the root of
    /// the music), plus one if volta brackets are enabled for this
    /// `\alternative`.  Possibly incorrect before the first call of
    /// `process`.
    pub fn volta_bracket_depth(&self) -> usize {
        self.volta_bracket_depth.get()
    }

    /// True if volta brackets should be created for this group of
    /// alternatives.  Possibly incorrect before the first call of
    /// `process`.
    pub fn volta_brackets_enabled(&self) -> bool {
        self.volta_brackets_enabled.get()
    }

    fn styler(&self) -> &'static RepeatStyler {
        self.repeat_styler.get().expect("repeat styler")
    }

    fn alt_count(&self) -> usize {
        self.alt_info.borrow().len()
    }

    /// Peeks at the alternatives to figure out how they should be
    /// presented.
    fn analyze(&self, it: &'static MusicIterator) -> R<()> {
        let mut start_alignment = CENTER;
        let mut end_alignment = CENTER;

        {
            // This won't compute the correct endpoint inside \grace.
            let start = it.get_context().expect("iterator without context").now_mom();
            let len = it.music_get_length() - it.music_start_mom();
            let end = start + len;
            let (left, right) = self.styler().spanned_time();

            // Do these alternatives start at the start of the repeated
            // section?
            if start == left {
                start_alignment = START;
            }

            // Do these alternatives end at the end of the repeated section?
            if end == right {
                end_alignment = STOP;
            }
        }

        let mut alts_in_order = true;

        {
            let repeat_count = to_size(it.get_property(sym!("repeat-count"))).unwrap_or(1);
            let alts = it.get_music().get_property(sym!("elements"));
            let mut next_expected_volta_num: usize = 1;
            for alt in alts.iter() {
                let alt = as_music(alt);
                let mut info = AlternativeInfo { return_count: 0 };

                let mut volta_nums = alt.map_or(Value::NIL, |alt| alt.get_property(sym!("volta-numbers")));
                if !volta_nums.is_pair() {
                    if let Some(alt) = alt {
                        alt.warning("missing volta specification on alternative element");
                    }
                    alts_in_order = false;
                } else {
                    volta_nums = apply(module::core_ref("sort-list"), &[volta_nums, module::core_ref("<")])?;
                    for num in volta_nums.iter() {
                        let num = to_size(num).unwrap_or(0);
                        // In tail alternatives, we repeat after every volta
                        // except the last.
                        if end_alignment == STOP && num < repeat_count {
                            info.return_count += 1;
                        }

                        if num == next_expected_volta_num {
                            next_expected_volta_num += 1;
                        } else {
                            alts_in_order = false;
                        }
                    }
                }
                self.alt_info.borrow_mut().push(info);
            }

            if alts_in_order && next_expected_volta_num == repeat_count + 1 && self.alt_count() == 1 {
                // The same alternative is used for all volte.  A coda mark
                // would mislead: no material needs to be skipped.  We fall
                // back to a bracket.
                alts_in_order = false;
            }
        }

        self.volta_brackets_enabled.set(self.styler().report_alternative_group_start(start_alignment, end_alignment, alts_in_order));

        // The local volta bracket depth is whatever it was for the nearest
        // enclosing \alternative, plus one if volta brackets are enabled
        // here.
        let mut depth = usize::from(self.volta_brackets_enabled.get());
        let mut mi = it.get_parent();
        while let Some(parent) = mi {
            if let Some(asi) = parent.downcast::<AlternativeSequenceIterator>() {
                depth += asi.volta_bracket_depth();
                break;
            }
            mi = parent.get_parent();
        }
        self.volta_bracket_depth.set(depth);
        Ok(())
    }

    fn end_alternative(&self, it: &'static MusicIterator) -> R<()> {
        let done_count = self.done_count.get();
        let alt_count = self.alt_count();
        // Paranoia.
        if done_count > alt_count {
            return Ok(());
        }

        let return_count = self.alt_info.borrow()[done_count - 1].return_count;
        if return_count > 0 {
            self.styler().report_return(done_count as i64, return_count as i64)?;
        }

        if done_count == alt_count {
            // Ending the final alternative.
            self.styler().report_alternative_group_end(it.get_music(), self.volta_bracket_depth.get())?;
        } else if to_bool(it.get_context().expect("iterator without context").get_property(sym!("timing"))) {
            // Ending an earlier alternative.
            self.restore_context_properties(it)?;
        }
        Ok(())
    }

    fn restore_context_properties(&self, it: &'static MusicIterator) -> R<()> {
        for ls in self.alt_restores.get().iter() {
            let (context, sym, val) = (ls.car()?, ls.cdr()?.car()?, ls.cdr()?.cdr()?.car()?);
            let Some(context) = as_context(context) else { continue };
            // Repeats may have different grace timing, so we need to adjust
            // the measurePosition grace timing to that of the current
            // alternative rather than that of the first.  The
            // Timing_translator does this already but is too late to avoid
            // bad side effects.
            if sym == sym!("measurePosition")
                && let Some(saved) = val.downcast::<Moment>()
            {
                let now = it.get_context().expect("iterator without context").now_mom();
                let mp = Moment::new(saved.main_part, now.grace_part);
                context.set_property(sym, mp.to_value())?;
            } else {
                context.set_property(sym, val)?;
            }
        }
        Ok(())
    }

    /// Saves the starting values of the context properties named in
    /// alternativeRestores.  These will be restored at the end of each
    /// alternative but the last.
    fn save_context_properties(&self, it: &'static MusicIterator) {
        let context = it.get_context().expect("iterator without context");
        let prop_syms = context.get_property(sym!("alternativeRestores"));
        for sym in prop_syms.iter() {
            // Only the innermost definition is recorded.
            if let Some((c, val)) = context.where_defined(sym) {
                self.alt_restores.set(Value::cons(Value::list(&[c.value(), sym, val]), self.alt_restores.get()));
            }
        }
    }

    fn start_alternative(&self) -> R<()> {
        if self.done_count.get() >= self.alt_count() {
            return Ok(());
        }

        // Examining the child music is ugly but effective.
        let music = self.base.get_child().map(MusicIterator::get_music);

        let mut volta_nums = music.map_or(Value::NIL, |m| m.get_property(sym!("volta-numbers")));
        if !volta_nums.is_pair() {
            // We already warned about this in analyze.
            volta_nums = Value::NIL;
        }

        self.styler().report_alternative_start(music, (self.done_count.get() + 1) as i64, self.volta_bracket_depth.get(), volta_nums)
    }
}

impl IteratorImpl for AlternativeSequenceIterator {
    fn class_name(&self) -> &'static str {
        // Upstream does not override the class name.
        self.base.class_name()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn base(&self) -> Option<&dyn IteratorImpl> {
        Some(&self.base)
    }
    fn create_children(&self, it: &'static MusicIterator) -> R<()> {
        self.base.create_children(it)?;

        // \alternative can be used with \repeat unfold in ly code, but
        // those are transformed before the music is iterated; therefore,
        // searching here for the nearest enclosing folded repeat is the
        // same as searching for the nearest enclosing repeat.
        let styler = it
            .find_above_by_music_type(sym!("folded-repeated-music"))
            .and_then(|repeat_iter| repeat_iter.downcast::<VoltaRepeatIterator>())
            .and_then(VoltaRepeatIterator::get_repeat_styler);
        // The null styler is defensive.
        self.repeat_styler.set(Some(styler.unwrap_or_else(|| RepeatStyler::create_null(it))));
        Ok(())
    }
    fn process(&self, it: &'static MusicIterator, m: Moment) -> R<()> {
        if self.first_time.get() {
            self.first_time.set(false);
            self.analyze(it)?;

            // Ignoring context properties when timing is disabled is the
            // legacy behavior, but it is questionable.
            if self.alt_count() > 1 && to_bool(it.get_context().expect("iterator without context").get_property(sym!("timing"))) {
                self.save_context_properties(it);
            }

            self.start_alternative()?;
        }

        self.base.process(it, m)
    }
    fn next_element(&self, it: &'static MusicIterator) -> R<()> {
        self.done_count.set(self.done_count.get() + 1);
        self.base.next_element(it)?;
        self.end_alternative(it)?;
        self.start_alternative()
    }
}

pub(crate) fn init() {
    iterator_constructor!("ly:alternative-sequence-iterator::constructor", AlternativeSequenceIterator);
}
