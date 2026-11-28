//! lily/page-turn-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value, error, sym};

use crate::context::Context;
use crate::duration::Duration;
use crate::engraver::{GrobInfo, lookup_acknowledger};
use crate::geometry::{Direction, START};
use crate::grob::{Grob, Item, PaperColumn};
use crate::moment::Moment;
use crate::prob::Prob;
use crate::rational::Rational;
use crate::scm::{is_rational, to_rational, to_real};
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::{engraver_acknowledgers, translator_listeners};

#[derive(Clone, Copy)]
struct PageTurnEvent {
    permission: Value,
    penalty: f64,
    /// Start and end of the event.
    duration: [Rational; 2],
}

impl PageTurnEvent {
    fn new(start: Rational, end: Rational, permission: Value, penalty: f64) -> PageTurnEvent {
        PageTurnEvent { permission, penalty, duration: [start, end] }
    }

    /// Suppose we have decided on a possible page turn, only to change our
    /// mind later (for example, if there is a volta repeat and it would be
    /// difficult to turn the page back).  Then we need to re-penalize a
    /// region of the piece.  Depending on how the events intersect, we may
    /// have to split it into as many as 3 pieces.
    fn penalize(&self, penalty: &PageTurnEvent) -> Vec<PageTurnEvent> {
        let intersect = [
            if self.duration[0] < penalty.duration[0] { penalty.duration[0] } else { self.duration[0] },
            if penalty.duration[1] < self.duration[1] { penalty.duration[1] } else { self.duration[1] },
        ];
        let mut ret = Vec::new();

        if intersect[0] > intersect[1] {
            ret.push(*self);
            return ret;
        }

        // `std::max`
        let new_pen = if self.penalty < penalty.penalty { penalty.penalty } else { self.penalty };

        if self.duration[0] < penalty.duration[0] {
            ret.push(PageTurnEvent::new(self.duration[0], penalty.duration[0], self.permission, self.penalty));
        }

        if !penalty.permission.is_nil() {
            ret.push(PageTurnEvent::new(intersect[0], intersect[1], self.permission, new_pen));
        }

        if penalty.duration[1] < self.duration[1] {
            ret.push(PageTurnEvent::new(penalty.duration[1], self.duration[1], self.permission, self.penalty));
        }

        ret
    }
}

pub struct PageTurnEngraver {
    rest_begin: Cell<Moment>,
    repeat_begin: Cell<Moment>,
    note_end: Cell<Moment>,
    repeat_begin_rest_length: Cell<Rational>,
    found_special_bar_line: Cell<bool>,

    forced_breaks: RefCell<Vec<PageTurnEvent>>,
    automatic_breaks: RefCell<Vec<PageTurnEvent>>,
    repeat_penalties: RefCell<Vec<PageTurnEvent>>,

    // The next 3 are in sync (i.e. same number of elements, etc.)
    breakable_moments: RefCell<Vec<Rational>>,
    breakable_columns: RefCell<Vec<&'static Grob>>,
    special_barlines: RefCell<Vec<bool>>,
}

fn is_bar_line_special(glyph: &str) -> bool {
    // TODO upstream: This is crude.  In a number of cases (but not when the
    // bar line glyph was forced with the \bar command), there is at least
    // one knowable cause for a bar line, e.g., a \section command.
    // Moreover, an event that might signal a good turning point doesn't
    // necessarily cause a special bar line, e.g., a segno mark aligned on a
    // measure boundary, or an ancient finalis sign that is rendered with
    // BreathingSign.  Page_turn_engraver could listen to those events in
    // addition to watching for bar lines.
    !glyph.is_empty() && glyph != "|"
}

/// `from_scm (x, Rational)`.
fn robust_rational(v: Value, fallback: Rational) -> Rational {
    if is_rational(v) { to_rational(v) } else { fallback }
}

/// The most permissive symbol (where force is the most permissive and
/// forbid is the least).
fn max_permission(perm1: Value, perm2: Value) -> Value {
    if perm1.is_nil() {
        return perm2;
    }
    if perm1 == sym!("allow") && perm2 == sym!("force") {
        return perm2;
    }
    perm1
}

impl PageTurnEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(PageTurnEngraver {
            rest_begin: Cell::new(Moment::ZERO),
            repeat_begin: Cell::new(Moment::from_main(Rational::from_int(-1))),
            note_end: Cell::new(Moment::ZERO),
            repeat_begin_rest_length: Cell::new(Rational::ZERO),
            found_special_bar_line: Cell::new(false),
            forced_breaks: RefCell::new(Vec::new()),
            automatic_breaks: RefCell::new(Vec::new()),
            repeat_penalties: RefCell::new(Vec::new()),
            breakable_moments: RefCell::new(Vec::new()),
            breakable_columns: RefCell::new(Vec::new()),
            special_barlines: RefCell::new(Vec::new()),
        }))
    }

    fn breakable_column(&self, brk: &PageTurnEvent) -> Option<&'static Grob> {
        let moments = self.breakable_moments.borrow();
        let start = moments.partition_point(|m| *m < brk.duration[0]);
        let end = moments.partition_point(|m| *m <= brk.duration[1]);

        if start == moments.len() {
            return None;
        }
        if end == 0 {
            return None;
        }

        let end_idx = end - 1;
        let special_barlines = self.special_barlines.borrow();
        let columns = self.breakable_columns.borrow();
        for i in (start..=end_idx).rev() {
            if special_barlines[i] {
                return Some(columns[i]);
            }
        }

        Some(columns[end_idx])
    }

    fn penalty(&self, tr: &'static Translator, rest_len: Rational) -> f64 {
        let min_turn = robust_rational(tr.get_property(sym!("pageTurnMinimumRestLength")), Rational::from_int(1));
        if rest_len < min_turn { f64::INFINITY } else { 0.0 }
    }

    fn acknowledge_bar_line(&self, _tr: &'static Translator, gi: GrobInfo) -> R<()> {
        let bar = gi.item_arg()?;
        if !self.found_special_bar_line.get() {
            let glyph = bar.get_property_string(sym!("glyph"), "")?;
            self.found_special_bar_line.set(is_bar_line_special(&glyph));
        }
        Ok(())
    }

    fn acknowledge_note_head(&self, tr: &'static Translator, gi: GrobInfo) -> R<()> {
        let cause = gi.event_cause()?;
        let Some(dur) = cause.and_then(|c| c.get_property(sym!("duration")).downcast::<Duration>()) else { return Ok(()) };

        let now = tr.now_mom();
        let rest_begin = self.rest_begin.get();
        if rest_begin < now {
            let pen = self.penalty(tr, (now - rest_begin).main_part);
            if !pen.is_infinite() {
                self.automatic_breaks.borrow_mut().push(PageTurnEvent::new(rest_begin.main_part, now.main_part, sym!("allow"), 0.0));
            }
        }

        if rest_begin <= self.repeat_begin.get() {
            self.repeat_begin_rest_length.set((now - self.repeat_begin.get()).main_part);
        }
        self.note_end.set(now + dur.length());
        Ok(())
    }

    fn listen_break(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        let name = ev.get_property(sym!("class")).car()?;
        if name.symbol_name() == Some("page-turn-event") {
            let permission = ev.get_property(sym!("break-permission"));
            let penalty = to_real(ev.get_property(sym!("break-penalty")), 0.0);
            let now = tr.now_mom().main_part;

            self.forced_breaks.borrow_mut().push(PageTurnEvent::new(now, now, permission, penalty));
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(PageTurnEngraver, "Page_turn_engraver";
        "break" => listen_break,
    )
}

/// `from_scm (x, long)`.
fn robust_long(v: Value, fallback: i64) -> i64 {
    v.as_fixnum().unwrap_or(fallback)
}

impl TranslatorImpl for PageTurnEngraver {
    fn class_name(&self) -> &'static str {
        "Page_turn_engraver"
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
        let table = engraver_acknowledgers!(PageTurnEngraver, "Page_turn_engraver";
            "bar_line" => acknowledge_bar_line,
            "note_head" => acknowledge_note_head,
        );
        lookup_acknowledger(table, sym)
    }

    fn start_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        // What we want to do is to build a list of all the breakable paper
        // columns.  In general, paper-columns won't be marked as such until
        // the Paper_column_engraver has done stop_translation_timestep.
        //
        // Therefore, we just grab /all/ paper columns (in the
        // stop_translation_timestep, since they're not created here yet)
        // and remove the non-breakable ones at the beginning of the
        // following timestep.
        let last = self.breakable_columns.borrow().last().copied();
        if let Some(last) = last
            && !PaperColumn::is_breakable(last)?
        {
            self.breakable_columns.borrow_mut().pop();
            self.breakable_moments.borrow_mut().pop();
            self.special_barlines.borrow_mut().pop();
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        if let Some(pc) = Grob::unsmob(tr.get_property(sym!("currentCommandColumn"))) {
            // In a context below where bar lines are engraved (e.g. Voice),
            // no bar lines will be acknowledged, but if one was created
            // above, we will find it in currentBarLine.
            if !self.found_special_bar_line.get()
                && let Some(bar) = Item::unsmob(tr.get_property(sym!("currentBarLine")))
            {
                let glyph = bar.get_property_string(sym!("glyph"), "")?;
                self.found_special_bar_line.set(is_bar_line_special(&glyph));
            }

            self.breakable_columns.borrow_mut().push(pc);
            self.breakable_moments.borrow_mut().push(tr.now_mom().main_part);
            self.special_barlines.borrow_mut().push(self.found_special_bar_line.get());
        }

        // very similar to Bar_engraver
        let mut start = false;
        let mut end = false;

        let mut repeat_commands = tr.get_property(sym!("repeatCommands"));
        while let Some(p) = repeat_commands.as_pair() {
            repeat_commands = p.cdr();
            let mut command = p.car();
            let mut options = Value::NIL;
            // (command option...)
            if let Some(c) = command.as_pair() {
                options = c.cdr();
                command = c.car();
            }

            if command == sym!("start-repeat") {
                let rep_count = options.as_pair().map_or(2, |o| robust_long(o.car(), 2));
                // ignore trivial repeats
                if rep_count >= 2 {
                    start = true;
                }
            } else if command == sym!("end-repeat") {
                let ret_count = options.as_pair().map_or(1, |o| robust_long(o.car(), 1));
                // ignore trivial repeats
                if ret_count >= 1 {
                    end = true;
                }
            }
        }

        if end && self.repeat_begin.get().main_part >= Rational::ZERO {
            let now_mom = tr.now_mom();
            let now = now_mom.main_part;
            let mut pen = self.penalty(tr, (now_mom - self.rest_begin.get()).main_part + self.repeat_begin_rest_length.get());
            let minimum_repeat_length = robust_rational(tr.get_property(sym!("pageTurnMinimumRepeatLength")), Rational::ZERO);
            if minimum_repeat_length > (now_mom - self.repeat_begin.get()).main_part {
                pen = f64::INFINITY;
            }

            let repeat_begin = self.repeat_begin.get().main_part;
            if pen == f64::INFINITY {
                self.repeat_penalties.borrow_mut().push(PageTurnEvent::new(repeat_begin, now, Value::NIL, f64::NEG_INFINITY));
            } else {
                self.repeat_penalties.borrow_mut().push(PageTurnEvent::new(repeat_begin, now, sym!("allow"), pen));
            }

            self.repeat_begin.set(Moment::from_main(Rational::from_int(-1)));
        }

        if start {
            self.repeat_begin.set(tr.now_mom());
            self.repeat_begin_rest_length.set(Rational::ZERO);
        }
        self.rest_begin.set(self.note_end.get());
        self.found_special_bar_line.set(false);
        Ok(())
    }

    fn finalize(&self, _tr: &'static Translator) -> R<()> {
        let mut rep_index = 0;
        let mut auto_breaks: Vec<PageTurnEvent> = Vec::new();
        let repeat_penalties = self.repeat_penalties.borrow().clone();
        let mut automatic_breaks = self.automatic_breaks.borrow_mut();

        // filter the automatic breaks through the repeat penalties
        let mut i = 0;
        while i < automatic_breaks.len() {
            let brk = automatic_breaks[i];

            // find the next applicable repeat penalty
            while rep_index < repeat_penalties.len() && repeat_penalties[rep_index].duration[1] <= brk.duration[0] {
                rep_index += 1;
            }

            if rep_index >= repeat_penalties.len() || brk.duration[1] <= repeat_penalties[rep_index].duration[0] {
                auto_breaks.push(brk);
            } else {
                let mut split = brk.penalize(&repeat_penalties[rep_index]);

                // it's possible that the last of my newly-split events
                // overlaps the next repeat_penalty, in which case we need to
                // refilter that event
                if rep_index + 1 < repeat_penalties.len()
                    && let Some(last) = split.last().copied()
                    && last.duration[1] > repeat_penalties[rep_index + 1].duration[0]
                {
                    automatic_breaks[i] = last;
                    split.pop();
                    auto_breaks.append(&mut split);
                    // The same index is filtered again.
                    continue;
                }
                auto_breaks.append(&mut split);
            }
            i += 1;
        }
        drop(automatic_breaks);

        // apply the automatic breaks
        for brk in &auto_breaks {
            if let Some(pc) = self.breakable_column(brk) {
                let perm = max_permission(pc.get_property(sym!("page-turn-permission"))?, brk.permission);
                let old_pen = to_real(pc.get_property(sym!("page-turn-penalty"))?, f64::INFINITY);
                // `std::min`
                let pen = if brk.penalty < old_pen { brk.penalty } else { old_pen };
                pc.set_property(sym!("page-turn-permission"), perm)?;
                pc.set_property(sym!("page-turn-penalty"), Value::real(pen))?;
            }
        }

        // unless a manual break overrides it, allow a page turn at the end
        // of the piece
        let last = self.breakable_columns.borrow().last().copied();
        // Upstream takes the last column without checking that there is one.
        let Some(last) = last else {
            return error::misc("Page_turn_engraver::finalize", "no breakable columns", &[]);
        };
        last.set_property(sym!("page-turn-permission"), sym!("allow"))?;

        // apply the manual breaks
        let forced_breaks = self.forced_breaks.borrow().clone();
        for brk in &forced_breaks {
            if let Some(pc) = self.breakable_column(brk) {
                pc.set_property(sym!("page-turn-permission"), brk.permission)?;
                pc.set_property(sym!("page-turn-penalty"), Value::real(brk.penalty))?;
            }
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Page_turn_engraver", listeners(), PageTurnEngraver::create);
}
