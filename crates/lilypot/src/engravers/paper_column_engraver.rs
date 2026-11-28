//! lily/paper-column-engraver.cc (lily/include/paper-column-engraver.hh)

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value, error, intern, number, sym};

use crate::context::{Context, break_allowed, measure_length, measure_position};
use crate::engraver::{GrobInfo, lookup_acknowledger, make_column};
use crate::geometry::{Direction, LEFT, RIGHT, START};
use crate::grob::{Grob, Item, PaperColumn, System, pointer_group_interface};
use crate::layout::separation_item;
use crate::moment::Moment;
use crate::prob::Prob;
use crate::scm::{is_integer, to_bool, to_real};
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::{engraver_acknowledgers, translator_listeners, warn};

pub struct PaperColumnEngraver {
    system: Cell<Option<System>>,
    break_events: RefCell<Vec<&'static Prob>>,
    label_events: RefCell<Vec<&'static Prob>>,
    /// Used for stat printing.
    breaks: Cell<i32>,
    command_column: Cell<Option<PaperColumn>>,
    musical_column: Cell<Option<PaperColumn>>,
    items: RefCell<Vec<Item>>,
    first_time: Cell<bool>,
    have_timing: Cell<bool>,
    skiptypesetting_at_start_of_timestep: Cell<bool>,
}

impl PaperColumnEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(PaperColumnEngraver {
            system: Cell::new(None),
            break_events: RefCell::new(Vec::new()),
            label_events: RefCell::new(Vec::new()),
            breaks: Cell::new(0),
            command_column: Cell::new(None),
            musical_column: Cell::new(None),
            items: RefCell::new(Vec::new()),
            first_time: Cell::new(true),
            have_timing: Cell::new(false),
            skiptypesetting_at_start_of_timestep: Cell::new(false),
        }))
    }

    /// Upstream uses the columns and the system without checking that they
    /// exist; they are missing while typesetting is skipped from the start
    /// of the score.
    fn command_column(&self) -> R<PaperColumn> {
        match self.command_column.get() {
            Some(column) => Ok(column),
            None => error::misc("Paper_column_engraver", "no command column", &[]),
        }
    }

    fn musical_column(&self) -> R<PaperColumn> {
        match self.musical_column.get() {
            Some(column) => Ok(column),
            None => error::misc("Paper_column_engraver", "no musical column", &[]),
        }
    }

    fn system(&self) -> R<System> {
        match self.system.get() {
            Some(system) => Ok(system),
            None => error::misc("Paper_column_engraver", "no root system", &[]),
        }
    }

    fn listen_break(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.break_events.borrow_mut().push(ev);
        Ok(())
    }

    fn listen_label(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.label_events.borrow_mut().push(ev);
        Ok(())
    }

    fn handle_manual_breaks(&self, tr: &'static Translator, only_do_permissions: bool) -> R<()> {
        let break_events: Vec<&'static Prob> = self.break_events.borrow().clone();
        for break_event in break_events {
            let name_sym = break_event.get_property(sym!("class")).car()?;
            let name = name_sym.symbol_name().unwrap_or("");
            // Quirk: upstream tests the position of "-event" for being
            // nonzero, so a name without it is used whole, and only a name
            // starting with it is refused.
            let prefix = match name.rfind("-event") {
                Some(0) => {
                    warn::programming_error("Paper_column_engraver doesn't know about this break-event", "");
                    return Ok(());
                }
                Some(end) => &name[..end],
                None => name,
            };

            let perm_sym = intern(&format!("{prefix}-permission"));
            let pen_sym = intern(&format!("{prefix}-penalty"));

            let command_column = self.command_column()?;
            let cur_pen = command_column.get_property(pen_sym)?;
            let pen = break_event.get_property(sym!("break-penalty"));
            let perm = break_event.get_property(sym!("break-permission"));

            let force_break_permission = if !only_do_permissions && number::is_number(pen) {
                let new_pen = to_real(cur_pen, 0.0) + to_real(pen, 0.0);
                command_column.set_property(pen_sym, Value::real(new_pen))?;
                command_column.set_property(perm_sym, sym!("allow"))?;
                true
            } else {
                command_column.set_property(perm_sym, perm)?;
                !perm.is_nil()
            };
            if force_break_permission {
                tr.context().set_property(sym!("forceBreak"), Value::TRUE)?;
            }
        }
        Ok(())
    }

    fn acknowledge_item(&self, _tr: &'static Translator, gi: GrobInfo) -> R<()> {
        self.items.borrow_mut().push(gi.item_arg()?);
        Ok(())
    }

    fn acknowledge_staff_spacing(&self, _tr: &'static Translator, gi: GrobInfo) -> R<()> {
        pointer_group_interface::add_grob(self.command_column()?.grob(), sym!("spacing-wishes"), gi.grob())
    }

    fn acknowledge_note_spacing(&self, _tr: &'static Translator, gi: GrobInfo) -> R<()> {
        pointer_group_interface::add_grob(self.musical_column()?.grob(), sym!("spacing-wishes"), gi.grob())
    }

    fn acknowledge_break_alignment(&self, _tr: &'static Translator, gi: GrobInfo) -> R<()> {
        self.command_column()?.set_object(sym!("break-alignment"), gi.grob().self_scm());
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(PaperColumnEngraver, "Paper_column_engraver";
        "break" => listen_break,
        "label" => listen_label,
    )
}

impl TranslatorImpl for PaperColumnEngraver {
    fn class_name(&self) -> &'static str {
        "Paper_column_engraver"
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
        let table = engraver_acknowledgers!(PaperColumnEngraver, "Paper_column_engraver";
            "item" => acknowledge_item,
            "note_spacing" => acknowledge_note_spacing,
            "staff_spacing" => acknowledge_staff_spacing,
            "break_alignment" => acknowledge_break_alignment,
        );
        lookup_acknowledger(table, sym)
    }

    fn initialize(&self, tr: &'static Translator) -> R<()> {
        self.system.set(System::unsmob(tr.get_property(sym!("rootSystem"))));
        Ok(())
    }

    fn start_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        self.break_events.borrow_mut().clear();
        self.skiptypesetting_at_start_of_timestep.set(to_bool(tr.context().get_property(sym!("skipTypesetting"))));
        Ok(())
    }

    fn pre_process_music(&self, tr: &'static Translator) -> R<()> {
        if self.first_time.get() {
            // internalBarNumber is evidence that Timing_translator is
            // working in this context.  Not finding it means that we are
            // processing a polymetric score.
            self.have_timing.set(tr.context().where_defined(sym!("internalBarNumber")).is_some());
        }

        // Use the value of skipTypesetting at the start of this time step.
        // The effect is that columns are created at the beginning of a
        // skipped section, and when music stops being skipped, the columns
        // used are those created at the beginning of the skipped section.
        // DOCME upstream: why is this necessary?
        if !self.skiptypesetting_at_start_of_timestep.get() {
            let system = self.system()?;

            let command_column = make_column(tr, "NonMusicalPaperColumn")?;
            self.command_column.set(Some(command_column));
            tr.context().set_property(sym!("currentCommandColumn"), command_column.self_scm())?;
            system.add_column(command_column)?;

            let musical_column = make_column(tr, "PaperColumn")?;
            self.musical_column.set(Some(musical_column));
            tr.context().set_property(sym!("currentMusicalColumn"), musical_column.self_scm())?;
            system.add_column(musical_column)?;

            // first time step
            if system.get_bound(LEFT)?.is_none() {
                system.spanner().set_bound(LEFT, command_column.grob())?;
                command_column.set_property(sym!("line-break-permission"), sym!("allow"))?;
            }
        }

        self.handle_manual_breaks(tr, false)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        let label_events: Vec<&'static Prob> = self.label_events.borrow().clone();
        for label_event in label_events {
            let label = label_event.get_property(sym!("page-label"));
            let command_column = self.command_column()?;
            let labels = command_column.get_property(sym!("labels"))?;
            command_column.set_property(sym!("labels"), Value::cons(label, labels))?;
        }

        // Record the measure length in the first command column of every
        // measure.
        //
        // We can't do this in start_translation_timestep () because meter
        // changes may occur between there and here.
        //
        // TODO upstream: In normal scores, this achieves a goal.  In
        // polymetric scores, there is probably more than one measure length
        // in effect at any moment, and there is certainly no
        // Timing_translator maintaining properties in Score context (where
        // we are looking for them).  This is the reason for Issue #4633 and
        // maybe other issues.
        //
        // In polymetric scores, measureStartNow will never be set in this
        // context, and that happens to make some things look worse, so we
        // check a legacy condition.
        //
        // Fixing the issues might involve changing this to use
        // measureStartNow unconditionally and revising downstream logic to
        // cope better without measure length, or it might involve removing
        // this entirely and communicating measure length via a path that
        // works in all cases.
        let measure_start_now = if self.have_timing.get() {
            to_bool(tr.context().get_property(sym!("measureStartNow")))
        } else {
            measure_position(tr.context()).main_part.is_zero()
        };
        if measure_start_now {
            let mlen = Moment::from_main(measure_length(tr.context()));
            match Grob::unsmob(tr.get_property(sym!("currentCommandColumn"))) {
                Some(column) => column.set_property(sym!("measure-length"), mlen.to_value())?,
                None => warn::programming_error("No command column?", ""),
            }
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        self.first_time.set(false);

        if to_bool(tr.get_property(sym!("skipTypesetting"))) {
            return Ok(());
        }

        let command_column = self.command_column()?;
        let musical_column = self.musical_column()?;

        // It would be safe to set "when" earlier, but there is no obvious
        // need.
        let m = tr.now_mom().to_value();
        command_column.set_property(sym!("when"), m)?;
        musical_column.set_property(sym!("when"), m)?;

        let mpos = tr.get_property(sym!("measurePosition"));
        let barnum = tr.get_property(sym!("internalBarNumber"));
        if mpos.downcast::<Moment>().is_some() && is_integer(barnum) {
            let where_ = Value::cons(barnum, mpos);

            command_column.set_property(sym!("rhythmic-location"), where_)?;
            musical_column.set_property(sym!("rhythmic-location"), where_)?;
        }

        let items = std::mem::take(&mut *self.items.borrow_mut());
        for elem in items {
            let col = if Item::is_non_musical(elem.grob())? { command_column.grob() } else { musical_column.grob() };

            if elem.get_x_parent().is_none() {
                elem.set_x_parent(Some(col));
            }
            if Grob::unsmob(elem.get_object(sym!("axis-group-parent-X"))?).is_none() {
                elem.set_object(sym!("axis-group-parent-X"), col.self_scm());
            }
            if elem.internal_has_interface(sym!("accidental-placement-interface"))
                || elem.internal_has_interface(sym!("arpeggio-interface"))
            {
                separation_item::add_conditional_item(col, elem.grob())?;
            } else if !elem.internal_has_interface(sym!("accidental-interface")) {
                separation_item::add_item(col, elem)?;
            }
        }

        // don't honour forbidBreak if it occurs on the first moment of a
        // score
        if !break_allowed(tr.context()) && self.breaks.get() != 0 {
            command_column.set_property(sym!("page-turn-permission"), Value::NIL)?;
            command_column.set_property(sym!("page-break-permission"), Value::NIL)?;
            command_column.set_property(sym!("line-break-permission"), Value::NIL)?;
        } else if PaperColumn::is_breakable(command_column.grob())? {
            self.breaks.set(self.breaks.get() + 1);

            if self.breaks.get() % 8 == 0 {
                warn::progress_indication(&format!("[{}]", self.breaks.get()), false, "");
            }
        }

        let score = tr.find_score_context()?;
        score.unset_property(sym!("forbidBreak"))?;
        score.unset_property(sym!("forceBreak"))?;

        self.label_events.borrow_mut().clear();
        Ok(())
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        let command_column = self.command_column()?;

        // At the end of the score, allow page breaks and turns by default,
        // but...
        command_column.set_property(sym!("page-break-permission"), sym!("allow"))?;
        command_column.set_property(sym!("page-turn-permission"), sym!("allow"))?;

        // ...allow the user to override them.
        self.handle_manual_breaks(tr, true)?;

        // On the other hand, line breaks are always allowed at the end of a
        // score, even if they try to stop us.
        if !command_column.get_property(sym!("line-break-permission"))?.is_symbol() {
            command_column.set_property(sym!("line-break-permission"), sym!("allow"))?;
        }

        self.system()?.spanner().set_bound(RIGHT, command_column.grob())
    }
}

pub(crate) fn init() {
    add_translator("Paper_column_engraver", listeners(), PaperColumnEngraver::create);
}
