//! The typeset result of one score: the root system with all grobs, and
//! after line breaking the paper systems (lily/paper-score.cc,
//! lily/paper-score-scheme.cc).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use lilytub_scheme::{Object, R, Value, prim};

use crate::geometry::{LEFT, RIGHT};
use crate::grob::{ColumnXPositions, PaperColumn, System};
use crate::music_output::MusicOutput;
use crate::output_def::OutputDef;
use crate::scm::assert_smob;
use crate::warn;

pub struct PaperScore {
    me: Cell<Value>,
    layout: &'static OutputDef,
    system: Cell<Option<System>>,
    paper_systems: Cell<Value>,
    // Caches, filled by `find_break_indices`.  Shared rather than copied
    // out: the pure-height and pure-bound callbacks ask for them once per
    // candidate line, and copying all columns each time made long scores
    // quadratic.
    cols: RefCell<Rc<[PaperColumn]>>,
    break_indices: RefCell<Rc<[usize]>>,
    break_ranks: RefCell<Rc<[usize]>>,
}

impl Object for PaperScore {
    fn type_name(&self) -> &'static str {
        "Paper_score"
    }
}

pub fn as_paper_score(v: Value) -> Option<&'static PaperScore> {
    v.downcast::<PaperScore>()
}

impl PaperScore {
    pub fn new(layout: &'static OutputDef) -> &'static PaperScore {
        let v = Value::foreign(PaperScore {
            me: Cell::new(Value::FALSE),
            layout,
            system: Cell::new(None),
            paper_systems: Cell::new(Value::FALSE),
            cols: RefCell::new(Rc::from([])),
            break_indices: RefCell::new(Rc::from([])),
            break_ranks: RefCell::new(Rc::from([])),
        });
        let ps = v.downcast::<PaperScore>().expect("paper score");
        ps.me.set(v);
        ps
    }

    pub fn value(&self) -> Value {
        self.me.get()
    }

    pub fn layout(&self) -> &'static OutputDef {
        self.layout
    }

    /// The system all grobs are typeset in before line breaking.
    pub fn root_system(&self) -> System {
        self.system.get().expect("paper score without root system")
    }

    /// Makes `system` belong to this score; the first one becomes the
    /// root system.
    pub fn typeset_system(&self, system: System) {
        if self.system.get().is_none() {
            self.system.set(Some(system));
        }
        system.set_paper_score(self.value());
        system.set_layout(Some(self.layout));
    }

    fn find_break_indices(&self) -> R<()> {
        let cols = self.root_system().used_columns()?;
        let mut break_indices = Vec::new();
        let mut break_ranks = Vec::new();
        for (i, col) in cols.iter().enumerate() {
            if PaperColumn::is_breakable(col.grob())?
                && (i == 0 || col.find_prebroken_piece(LEFT).is_some())
                && (i == cols.len() - 1 || col.find_prebroken_piece(RIGHT).is_some())
            {
                break_indices.push(i);
                break_ranks.push(col.get_column().map_or(0, PaperColumn::get_rank));
            }
        }
        *self.cols.borrow_mut() = cols.into();
        *self.break_indices.borrow_mut() = break_indices.into();
        *self.break_ranks.borrow_mut() = break_ranks.into();
        Ok(())
    }

    /// Ascending indices into `get_columns` of the breakable columns.
    pub fn get_break_indices(&self) -> R<Rc<[usize]>> {
        if self.break_indices.borrow().is_empty() {
            self.find_break_indices()?;
        }
        Ok(Rc::clone(&self.break_indices.borrow()))
    }

    pub fn get_columns(&self) -> R<Rc<[PaperColumn]>> {
        if self.cols.borrow().is_empty() {
            self.find_break_indices()?;
        }
        Ok(Rc::clone(&self.cols.borrow()))
    }

    /// Ascending ranks of the breakable columns.
    pub fn get_break_ranks(&self) -> R<Rc<[usize]>> {
        if self.break_ranks.borrow().is_empty() {
            self.find_break_indices()?;
        }
        Ok(Rc::clone(&self.break_ranks.borrow()))
    }

    pub fn calc_breaking(&'static self) -> R<Vec<ColumnXPositions>> {
        // Prints "Calculating line breaks..." once the forces of all
        // possible lines are known, as upstream does.
        crate::layout::constrained_breaking::calc_breaking(self)
    }

    /// The paper systems of the score, as a vector; breaks the lines on
    /// first use.
    pub fn get_paper_systems(&'static self) -> R {
        if self.paper_systems.get().is_false() {
            let breaking = self.calc_breaking()?;
            let system = self.root_system();
            system.break_into_pieces(&breaking)?;
            warn::message("Drawing systems... ", true, "");
            system.do_break_substitution_and_fixup_refpoints()?;
            self.paper_systems.set(system.get_paper_systems()?);
        }
        Ok(self.paper_systems.get())
    }
}

impl MusicOutput for PaperScore {
    fn class_name(&self) -> &'static str {
        "Paper_score"
    }

    fn process(&self) -> R<()> {
        let system = self.root_system();
        warn::debug_output(&format!("Element count {} (spanners {}) ", system.element_count()?, system.spanner_count()?), true, "");
        warn::message("Preprocessing graphical objects...", true, "");
        system.pre_processing()
    }
}

pub(crate) fn init() {
    prim!("ly:paper-score-paper-systems", 1, 0, false, |a| {
        assert_smob::<PaperScore>("ly_paper_score_paper_systems", 1, a[0], "Paper_score")?.get_paper_systems()
    });
}
