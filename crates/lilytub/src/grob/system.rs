//! Systems: the root of the reference point hierarchy; after line
//! breaking, one line of music (lily/system.cc).
//!
//! What needs page layout, fonts, skylines or the paper score is behind
//! the seams of [`super::missing`].

use std::cell::Cell;
use std::ops::Deref;

use lilytub_scheme::{R, Value, apply, prim, sym};

use crate::cxx_sort;
use crate::geometry::{Axis, Box, CENTER, DOWN, Direction, Interval, LEFT, Offset, RIGHT, UP};
use crate::lily;
use crate::scm::{assert_smob, to_bool, to_real, type_error};
use crate::stencil::Stencil;
use crate::time_tracer;
use crate::warn;

use super::grob_array::GrobArray;
use super::property::scm_to_vsize;
use super::spanner::SpannerData;
use super::{
    ClassData, Grob, Item, PaperColumn, RankInterval, Spanner, VPOS, extract_grob_set, has_interface, missing, null_dereference, uniquify,
};

/// The members `System` adds to `Spanner`.
pub(super) struct SystemData {
    /// The `Paper_score` object this system belongs to, or `#f`.
    pscore: Cell<Value>,
    rank: Cell<usize>,
}

impl SystemData {
    fn new() -> SystemData {
        SystemData { pscore: Cell::new(Value::FALSE), rank: Cell::new(0) }
    }
}

/// `Column_x_positions`: the columns of one line and their positions, as
/// line breaking determines them (lily/include/column-x-positions.hh).
pub struct ColumnXPositions {
    pub cols: Vec<PaperColumn>,
    pub loose_cols: Vec<PaperColumn>,
    pub config: Vec<f64>,
    pub force: f64,
    pub satisfies_constraints: bool,
}

impl Default for ColumnXPositions {
    fn default() -> ColumnXPositions {
        ColumnXPositions { cols: Vec::new(), loose_cols: Vec::new(), config: Vec::new(), force: 0.0, satisfies_constraints: true }
    }
}

/// A grob of class `System` (upstream's `System *`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct System(pub(super) Spanner);

impl Deref for System {
    type Target = Spanner;
    fn deref(&self) -> &Spanner {
        &self.0
    }
}

fn system_arg(subr: &str, pos: usize, v: Value) -> R<System> {
    match System::unsmob(v) {
        Some(system) => Ok(system),
        None => type_error(subr, pos, v, "System"),
    }
}

fn grob_array_of(grobs: &[&'static Grob]) -> Value {
    let array = GrobArray::new();
    array.set_array(grobs);
    array.self_scm()
}

impl System {
    /// `System::System (SCM)`: a new, empty system.
    pub fn new(props: Value) -> R<System> {
        let grob = Grob::construct(props, ClassData::System(SpannerData::new(), SystemData::new()))?;
        grob.add_interface(sym!("spanner-interface"));
        let system = System(Spanner(grob));
        system.init_elements();
        grob.add_interface(sym!("system-interface"));
        Ok(system)
    }

    /// `System::System (System const &)`: the copy has no elements, no
    /// paper score and rank 0.
    pub(super) fn new_copy(src: &Grob) -> System {
        let system = System(Spanner(Grob::construct_copy(src, ClassData::System(SpannerData::new(), SystemData::new()))));
        system.init_elements();
        system
    }

    /// `unsmob<System>`.
    pub fn unsmob(v: Value) -> Option<System> {
        Grob::unsmob(v).and_then(Grob::as_system)
    }

    pub fn grob(self) -> &'static Grob {
        self.0.grob()
    }

    pub fn spanner(self) -> Spanner {
        self.0
    }

    fn data(&self) -> &'static SystemData {
        self.grob().system_data().expect("system")
    }

    /// `clone ()`.
    pub fn clone_system(self) -> System {
        self.grob().clone_grob().as_system().expect("system")
    }

    pub fn original(self) -> Option<System> {
        // A system is only ever cloned from a system.
        self.grob().original().and_then(Grob::as_system)
    }

    /// The grob array in `all-elements`: every grob typeset in this system.
    pub fn all_elements(self) -> R<Option<&'static GrobArray>> {
        Ok(GrobArray::unsmob(self.get_object(sym!("all-elements"))?))
    }

    fn all_elements_or_error(self) -> R<&'static GrobArray> {
        match self.all_elements()? {
            Some(array) => Ok(array),
            None => null_dereference("System::all_elements", "a system whose all-elements is no grob array"),
        }
    }

    fn init_elements(self) {
        let all = GrobArray::new();
        self.set_object(sym!("all-elements"), all.self_scm());
        all.set_ordered(false);
    }

    pub fn element_count(self) -> R<usize> {
        Ok(self.all_elements()?.map_or(0, GrobArray::size))
    }

    pub fn spanner_count(self) -> R<usize> {
        Ok(self.all_elements_or_error()?.array_reference().iter().filter(|g| g.as_spanner().is_some()).count())
    }

    /// The `Paper_score` object this system belongs to; `#f` if none.
    pub fn paper_score(self) -> Value {
        self.data().pscore.get()
    }

    /// Upstream's `Paper_score::typeset_system` sets `pscore_` and the
    /// layout of the system together.
    pub fn set_paper_score(self, pscore: Value) {
        self.data().pscore.set(pscore);
    }

    /// The layout of the paper score.  `Paper_score::typeset_system` hands
    /// it to each of its systems, which is where it is taken from here.
    fn paper_score_layout(self) -> R<&'static crate::output_def::OutputDef> {
        match self.layout() {
            Some(layout) => Ok(layout),
            None => null_dereference("Paper_score::layout", "a system that no paper score has typeset"),
        }
    }

    /// Makes `elem` an element of this system.
    pub fn typeset_grob(self, elem: &'static Grob) -> R<()> {
        if elem.layout().is_some() {
            self.programming_error("adding element twice");
        } else {
            elem.set_layout(Some(self.paper_score_layout()?));
            self.all_elements_or_error()?.add(elem);
        }
        Ok(())
    }

    /// Distributes the grobs over the systems made by
    /// [`break_into_pieces`](Self::break_into_pieces): spanners are
    /// broken, and parents and object properties are redirected to the
    /// pieces on the same system.
    pub fn do_break_substitution_and_fixup_refpoints(self) -> R<()> {
        let all_elts = self.all_elements_or_error()?.array();
        for g in &all_elts {
            g.do_break_processing()?;
        }

        // The pieces were added to the broken systems.
        let mut count = 0;
        for child in self.broken_intos() {
            let child_elts = system_of(child).all_elements_or_error()?.array();

            for g in &child_elts {
                g.fixup_refpoint()?;
            }

            count += child_elts.len();
        }

        // Needed for the items.
        for g in &all_elts {
            g.fixup_refpoint()?;
        }

        for g in &all_elts {
            g.handle_broken_dependencies()?;
        }

        self.handle_broken_dependencies()?;

        // `all-elements` holds items in three versions, which leaves
        // duplicates behind in the systems.
        for child in self.broken_intos() {
            let all_elts_ga = system_of(child).all_elements_or_error()?;
            all_elts_ga.remove_duplicates();
            child.get_property(sym!("after-line-breaking"))?;
            for g in all_elts_ga.array() {
                g.get_property(sym!("after-line-breaking"))?;
            }
        }

        warn::debug_output(&format!("Element count {}\n", count + all_elts.len()), true, "");
        Ok(())
    }

    /// Virtual `accepts_as_bound_item`: a system is bounded by columns only.
    pub fn accepts_as_bound_item(self, _item: Item) -> bool {
        false
    }

    pub fn accepts_as_bound_paper_column(self, _col: PaperColumn) -> bool {
        true
    }

    /// The column at which this system starts or ends.
    pub fn get_bound(self, d: Direction) -> R<Option<PaperColumn>> {
        // Only paper columns are accepted as bounds.
        Ok(self.0.get_bound(d)?.and_then(|item| item.grob().as_paper_column()))
    }

    /// The column that starts or ends a line from rank `start` to `end`.
    pub fn get_pure_bound(self, d: Direction, start: usize, end: usize) -> R<Option<PaperColumn>> {
        let pscore = self.paper_score();
        let ranks = missing::paper_score_get_break_ranks(pscore)?;
        let indices = missing::paper_score_get_break_indices(pscore)?;
        let cols = missing::paper_score_get_columns(pscore)?;

        let target_rank = if d == LEFT { start } else { end };
        let i = ranks.partition_point(|rank| *rank < target_rank);

        if i != ranks.len() && ranks[i] == target_rank { Ok(Some(cols[indices[i]])) } else { Ok(None) }
    }

    pub fn get_maybe_pure_bound(self, d: Direction, pure: bool, start: usize, end: usize) -> R<Option<PaperColumn>> {
        if pure { self.get_pure_bound(d, start, end) } else { self.get_bound(d) }
    }

    /// The number of this line; 0 for the unbroken system.
    pub fn get_rank(self) -> usize {
        self.data().rank.get()
    }

    /// `rank_`, which upstream's `break_into_pieces` sets directly.
    pub fn set_rank(self, rank: usize) {
        self.data().rank.set(rank);
    }

    /// The systems this one was broken into, as a list.
    pub fn get_broken_system_grobs(self) -> Value {
        let systems: Vec<Value> = self.broken_intos().iter().map(|s| s.self_scm()).collect();
        Value::list(&systems)
    }

    /// A vector with the paper system (see
    /// [`get_paper_system`](Self::get_paper_system)) of every line.
    pub fn get_paper_systems(self) -> R {
        let mut lines = Vec::new();
        for (i, child) in self.broken_intos().into_iter().enumerate() {
            warn::debug_output("[", false, "");

            lines.push(system_of(child).get_paper_system()?);

            warn::debug_output(&format!("{i}]"), false, "");
        }
        Ok(Value::vector(lines))
    }

    /// The grobs with footnotes that are on a line from column rank
    /// `start` to `end`.
    pub fn get_footnote_grobs_in_range(self, start: usize, end: usize) -> R<Vec<&'static Grob>> {
        let mut out: Vec<&'static Grob> = Vec::new();
        let footnote_grobs = extract_grob_set(Some(self.grob()), sym!("footnotes-before-line-breaking"))?;
        for grob in footnote_grobs {
            let mut at_bat = grob;
            let mut pos = at_bat.spanned_column_rank_interval()?.at(LEFT);
            let mut end_of_line_visible = true;
            if let Some(s) = at_bat.as_spanner() {
                let mut spanner_placement = s.get_property_direction(sym!("spanner-placement"), LEFT)?;
                if spanner_placement == CENTER {
                    spanner_placement = LEFT;
                }

                pos = s.spanned_column_rank_interval()?.at(spanner_placement);
                if let Some(orig) = s.original() {
                    let pieces = orig.broken_intos();
                    let piece = if spanner_placement == LEFT { pieces.first() } else { pieces.last() };
                    let Some(piece) = piece else {
                        return null_dereference("System::get_footnote_grobs_in_range", "a spanner piece whose original is not broken");
                    };
                    at_bat = piece.grob();
                    pos = at_bat.spanned_column_rank_interval()?.at(RIGHT);
                }
            }

            if let Some(item) = at_bat.as_item() {
                // Tells grobs at the end of a line from those at its start.
                end_of_line_visible = item.break_status_dir() == LEFT;

                if !item.break_visible()? {
                    continue;
                }
                // Keeps end-of-line footnotes on the line they belong to.
                if pos == start && item.break_status_dir() != RIGHT {
                    continue;
                }
                if pos == end && item.break_status_dir() != LEFT {
                    continue;
                }
                if pos != end && pos != start && item.break_status_dir() != CENTER {
                    continue;
                }
            }

            if pos < start {
                continue;
            }
            if pos > end {
                continue;
            }
            if pos == start && end_of_line_visible {
                continue;
            }
            if pos == end && !end_of_line_visible {
                continue;
            }
            if !at_bat.is_live() {
                continue;
            }
            // `all-elements` sometimes lists a grob twice.
            if out.contains(&at_bat) {
                continue;
            }

            out.push(at_bat);
        }
        Ok(out)
    }

    pub fn get_footnote_heights_in_range(self, start: usize, end: usize) -> R<Vec<f64>> {
        self.internal_get_note_heights_in_range(start, end, true)
    }

    pub fn get_in_note_heights_in_range(self, start: usize, end: usize) -> R<Vec<f64>> {
        self.internal_get_note_heights_in_range(start, end, false)
    }

    pub fn internal_get_note_heights_in_range(self, start: usize, end: usize, foot: bool) -> R<Vec<f64>> {
        let mut footnote_grobs = self.get_footnote_grobs_in_range(start, end)?;
        let mut out = Vec::new();

        for i in (0..footnote_grobs.len()).rev() {
            let is_footnote = to_bool(footnote_grobs[i].get_property(sym!("footnote"))?);
            if if foot { !is_footnote } else { is_footnote } {
                footnote_grobs.remove(i);
            }
        }

        for grob in footnote_grobs {
            let footnote_markup = grob.get_property(sym!("footnote-text"))?;

            if !missing::text_interface_is_markup(footnote_markup)? {
                continue;
            }

            let layout = self.paper_score_layout()?;
            let props = apply(lily!("layout-extract-page-properties"), &[layout.value()])?;

            let stencil = missing::text_interface_interpret_markup(layout, props, footnote_markup)?;
            out.push(stencil.extent(Axis::Y).length());
        }

        Ok(out)
    }

    pub fn num_footnotes(self) -> R<usize> {
        Ok(extract_grob_set(Some(self.grob()), sym!("footnotes-after-line-breaking"))?.len())
    }

    /// Makes one system for each line of `breaking`, which may cover only
    /// part of the score.
    pub fn break_into_pieces(self, breaking: &[ColumnXPositions]) -> R<()> {
        for line in breaking {
            let system = self.clone_system();

            system.set_rank(self.broken_intos().len());

            let c = &line.cols;
            missing::paper_score_typeset_system(self.paper_score(), system)?;

            let (Some(first), Some(last)) = (c.first(), c.last()) else {
                return null_dereference("System::break_into_pieces", "a line without columns");
            };
            let st = first.get_rank();
            let end = last.get_rank();
            let iv = self.pure_y_extent(Some(self.grob()), st, end)?;
            system.set_property(sym!("pure-Y-extent"), iv.to_value())?;

            system.set_bound(LEFT, first.grob())?;
            system.set_bound(RIGHT, last.grob())?;
            let mut system_labels = Value::NIL;
            for (j, col) in c.iter().enumerate() {
                col.translate_axis(line.config[j], Axis::X);
                col.set_system(Some(system));
                self.collect_labels(col.grob(), &mut system_labels)?;
            }
            // Loose columns carry labels too: those set on an empty bar
            // line, or on a column that is otherwise unused mid-line.
            for col in &line.loose_cols {
                self.collect_labels(col.grob(), &mut system_labels)?;
            }

            system.set_property(sym!("labels"), system_labels)?;

            missing::set_loose_columns(system, line)?;
            self.push_broken_into(system.spanner());
        }
        Ok(())
    }

    /// Prepends the `labels` of `col` to `labels`.
    pub fn collect_labels(self, col: &Grob, labels: &mut Value) -> R<()> {
        let col_labels = col.get_property(sym!("labels"))?;
        if col_labels.is_pair() {
            *labels = Value::list_with_tail(&col_labels.list_to_vec().unwrap_or_default(), *labels);
        }
        Ok(())
    }

    /// Appends a column, giving it the next rank.
    pub fn add_column(self, p: PaperColumn) -> R<()> {
        let ga = match GrobArray::unsmob(self.get_object(sym!("columns"))?) {
            Some(ga) => ga,
            None => {
                let ga = GrobArray::new();
                self.set_object(sym!("columns"), ga.self_scm());
                ga
            }
        };

        p.set_rank(ga.size());

        ga.add(p.grob());
        missing::axis_group_interface_add_element(self.grob(), p.grob())
    }

    /// Prepares line breaking: breakable items get their copies, and the
    /// `before-line-breaking` and `springs-and-rods` callbacks run.
    pub fn pre_processing(self) -> R<()> {
        let all = self.all_elements_or_error()?;

        // Each breakable item appends two copies of itself.  The copies
        // are not asked to break themselves.
        {
            let _trace_slice = time_tracer::log_scope("Break items");
            let num_original_grobs = all.size();
            for i in 0..num_original_grobs {
                all.grob(i).break_breakable_item(self)?;
            }
        }

        warn::debug_output(&format!("Grob count {}", all.size()), true, "");

        // The copies are at the end and must be processed before their
        // original is potentially killed.
        {
            let _trace_slice = time_tracer::log_scope("Handle dependencies");
            for i in (0..all.size()).rev() {
                all.grob(i).handle_prebroken_dependencies()?;
            }
        }

        {
            let _trace_slice = time_tracer::log_scope("Fix up refpoints");
            for g in all.array() {
                g.fixup_refpoint()?;
            }
        }

        {
            let _trace_slice = time_tracer::log_scope("before-line-breaking");
            self.get_property(sym!("before-line-breaking"))?;
            for g in all.array() {
                g.get_property(sym!("before-line-breaking"))?;
            }
        }

        {
            let _trace_slice = time_tracer::log_scope("springs-and-rods");
            self.get_property(sym!("springs-and-rods"))?;
            for g in all.array() {
                g.get_property(sym!("springs-and-rods"))?;
            }
        }
        Ok(())
    }

    /// Moves the system so that its top is at 0, and makes all stencils,
    /// which loads the fonts they need.
    pub fn post_processing(self) -> R<()> {
        let iv = self.extent(Some(self.grob()), Axis::Y)?;
        if iv.is_empty() {
            self.programming_error("system with empty extent");
        } else {
            self.translate_axis(-iv.at(UP), Axis::Y);
        }

        let mut all_elts_sorted = self.all_elements_or_error()?.array();
        uniquify(&mut all_elts_sorted);
        self.get_stencil()?;
        for g in all_elts_sorted {
            g.get_stencil()?;
        }
        Ok(())
    }

    /// The system as a `paper-system` prob for page layout, holding the
    /// combined stencil and a reference to this grob in `system-grob`.
    pub fn get_paper_system(self) -> R {
        let mut exprs: Vec<Value> = Vec::new();

        self.post_processing()?;

        let mut entries: Vec<(&'static Grob, i32)> = Vec::new();
        for g in self.all_elements_or_error()?.array() {
            entries.push((g, g.get_property_int(sym!("layer"), 1)?));
        }

        // The order of grobs on the same layer is libc++'s.
        cxx_sort::sort_by_less(&mut entries, |a, b| a.1 < b.1);
        let mut stencil_bbox = Box::default();
        for (g, _) in entries {
            let mut st = g.get_print_stencil()?;

            if st.expr().is_nil() {
                continue;
            }

            let mut o = Offset::default();
            for a in Axis::BOTH {
                o[a] = g.relative_coordinate(Some(self.grob()), a)?;
            }

            let extra =
                g.get_property_offset(sym!("extra-offset"), Offset::new(0.0, 0.0))? * missing::staff_symbol_referencer_staff_space(g)?;

            // `st` is a copy: the stencil cached in the grob stays as it is.
            st.translate(o + extra)?;

            // The extent of what is actually drawn.
            for a in Axis::BOTH {
                stencil_bbox[a].unite(st.extent(a));
            }

            exprs.push(st.expr());
        }

        let me = self.get_print_stencil()?;
        if !me.expr().is_nil() {
            exprs.insert(0, me.expr());
            for a in Axis::BOTH {
                stencil_bbox[a].unite(me.extent(a));
            }
        }

        // The system's own extent is what layout works with.  It is
        // enlarged to include everything drawn (extended ledger lines, bar
        // numbers), which matters for cropping.
        let mut x = self.extent(Some(self.grob()), Axis::X)?;
        let mut y = self.extent(Some(self.grob()), Axis::Y)?;

        if !stencil_bbox[Axis::X].is_empty() {
            x.unite(stencil_bbox[Axis::X]);
        }
        if !stencil_bbox[Axis::Y].is_empty() {
            y.unite(stencil_bbox[Axis::Y]);
        }

        let sys_stencil = Stencil::new(Box::new(x, y), Value::cons(sym!("combine-stencil"), Value::list(&exprs)));

        let Some(left_bound) = self.get_bound(LEFT)? else {
            return null_dereference("System::get_paper_system", "a system without a left bound");
        };
        let prop_init = left_bound.get_property(sym!("line-break-system-details"))?;
        let pl = missing::make_paper_system(prop_init)?;
        missing::paper_system_set_stencil(pl, sys_stencil)?;

        // What the page breaker might need.
        let Some(right_bound) = self.get_bound(RIGHT)? else {
            return null_dereference("System::get_paper_system", "a system without a right bound");
        };
        pl.set_property(sym!("vertical-skylines"), self.get_property(sym!("vertical-skylines"))?);
        pl.set_property(sym!("page-break-permission"), right_bound.get_property(sym!("page-break-permission"))?);
        pl.set_property(sym!("page-turn-permission"), right_bound.get_property(sym!("page-turn-permission"))?);
        pl.set_property(sym!("page-break-penalty"), right_bound.get_property(sym!("page-break-penalty"))?);
        pl.set_property(sym!("page-turn-penalty"), right_bound.get_property(sym!("page-turn-penalty"))?);

        let Some(original) = self.original() else {
            return null_dereference("System::get_paper_system", "a system that is not a broken piece");
        };
        if right_bound.original() == original.get_bound(RIGHT)? {
            pl.set_property(sym!("last-in-score"), Value::TRUE);
        }

        let mut staff_refpoints = Interval::EMPTY;
        if let Some(align) = Grob::unsmob(self.get_object(sym!("vertical-alignment"))?) {
            let staves = extract_grob_set(Some(align), sym!("elements"))?;
            for staff in staves {
                if staff.is_live() && missing::page_layout_problem_is_spaceable(staff)? {
                    staff_refpoints.add_point(staff.relative_coordinate(Some(self.grob()), Axis::Y)?);
                }
            }
        }

        pl.set_property(sym!("staff-refpoint-extent"), staff_refpoints.to_value());
        pl.set_property(sym!("system-grob"), self.self_scm());

        Ok(pl.value())
    }

    /// The breakable columns strictly between those of two items that are
    /// not yet assigned to a line.
    pub fn broken_col_range(self, left_item: Item, right_item: Item) -> R<Vec<Item>> {
        let mut ret = Vec::new();

        let (Some(left_col), Some(right_col)) = (left_item.get_column(), right_item.get_column()) else {
            return null_dereference("System::broken_col_range", "an item that is in no column");
        };

        let cols = extract_grob_set(Some(self.grob()), sym!("columns"))?;

        let end_rank = right_col.get_rank().min(cols.len());
        // The rank of a column outside any system wraps around to 0 here.
        let mut i = left_col.get_rank().wrapping_add(1);
        while i < end_rank {
            if let Some(c) = cols[i].as_paper_column()
                && PaperColumn::is_breakable(c.grob())?
                && c.get_system().is_none()
            {
                ret.push(c.item());
            }
            i += 1;
        }

        Ok(ret)
    }

    /// The used columns with ranks from `start` up to, but excluding,
    /// `end`.  Unused columns might disrupt the spacing problem.
    pub fn used_columns_in_range(self, start: usize, end: usize) -> R<Vec<PaperColumn>> {
        let ro_columns = extract_grob_set(Some(self.grob()), sym!("columns"))?;

        // One past the last breakable column; 0 if there is none.
        let mut last_breakable = ro_columns.len();
        loop {
            if last_breakable == 0 {
                last_breakable = VPOS;
                break;
            }
            last_breakable -= 1;
            if let Some(c) = ro_columns[last_breakable].as_paper_column()
                && PaperColumn::is_breakable(c.grob())?
            {
                break;
            }
        }

        let end = end.min(last_breakable.wrapping_add(1));

        let mut columns = Vec::new();
        for column in ro_columns.iter().take(end).skip(start) {
            if let Some(c) = column.as_paper_column()
                && PaperColumn::is_used(c.grob())?
            {
                columns.push(c);
            }
        }

        Ok(columns)
    }

    pub fn used_columns(self) -> R<Vec<PaperColumn>> {
        self.used_columns_in_range(0, usize::MAX)
    }

    /// The column of rank `which`.
    pub fn column(self, which: usize) -> R<Option<PaperColumn>> {
        let columns = extract_grob_set(Some(self.grob()), sym!("columns"))?;
        Ok(columns.get(which).and_then(|c| c.as_paper_column()))
    }

    /// The closest live staff above (`UP`) or below `vertical_axis_group`
    /// that has something in the columns `bounds`.
    pub fn get_neighboring_staff(self, dir: Direction, vertical_axis_group: &Grob, bounds: RankInterval) -> R<Option<&'static Grob>> {
        let Some(align) = Grob::unsmob(self.get_object(sym!("vertical-alignment"))?) else { return Ok(None) };

        let mut bounds = bounds;
        let elts = extract_grob_set(Some(align), sym!("elements"))?;
        let start = if dir == UP { 0 } else { elts.len().wrapping_sub(1) };
        let end = if dir == UP { elts.len() } else { VPOS };

        let mut out = None;

        let mut i = start;
        while i != end {
            if elts[i] == vertical_axis_group {
                return Ok(out);
            }

            if has_interface(Some(elts[i]), sym!("hara-kiri-group-spanner-interface")) {
                missing::hara_kiri_group_spanner_consider_suicide(elts[i])?;
            }

            bounds.intersect(elts[i].spanned_column_rank_interval()?);
            if elts[i].is_live() && !bounds.is_empty() {
                out = Some(elts[i]);
            }
            i = i.wrapping_add_signed(dir.0 as isize);
        }

        Ok(None)
    }

    /// The pure positions of the top-most and bottom-most spaceable staff.
    pub fn pure_refpoint_extent(self, start: usize, end: usize) -> R<Interval> {
        let mut ret = Interval::EMPTY;
        let Some(alignment) = Grob::unsmob(self.get_object(sym!("vertical-alignment"))?) else { return Ok(Interval::EMPTY) };

        let staves = extract_grob_set(Some(alignment), sym!("elements"))?;
        let offsets = missing::align_interface_get_pure_minimum_translations(alignment, &staves, Axis::Y, start, end)?;

        for (i, offset) in offsets.iter().enumerate() {
            if missing::page_layout_problem_is_spaceable(staves[i])? {
                *ret.at_mut(UP) = *offset;
                break;
            }
        }

        for (i, offset) in offsets.iter().enumerate().rev() {
            if missing::page_layout_problem_is_spaceable(staves[i])? {
                *ret.at_mut(DOWN) = *offset;
                break;
            }
        }

        Ok(ret)
    }

    fn part_of_line_pure_height(self, start: usize, end: usize, begin: bool) -> R<Interval> {
        let Some(alignment) = Grob::unsmob(self.get_object(sym!("vertical-alignment"))?) else { return Ok(Interval::EMPTY) };

        let staves = extract_grob_set(Some(alignment), sym!("elements"))?;
        let offsets = missing::align_interface_get_pure_minimum_translations(alignment, &staves, Axis::Y, start, end)?;

        let mut ret = Interval::EMPTY;
        for (i, staff) in staves.iter().enumerate() {
            let mut iv = if begin {
                missing::axis_group_interface_begin_of_line_pure_height(staff, start)?
            } else {
                missing::axis_group_interface_rest_of_line_pure_height(staff, start, end)?
            };
            if i < offsets.len() {
                iv.translate(offsets[i]);
            }
            ret.unite(iv);
        }

        let other_elements = if begin {
            missing::axis_group_interface_begin_of_line_pure_height(self.grob(), start)?
        } else {
            missing::axis_group_interface_rest_of_line_pure_height(self.grob(), start, end)?
        };

        ret.unite(other_elements);

        Ok(ret)
    }

    pub fn begin_of_line_pure_height(self, start: usize, end: usize) -> R<Interval> {
        self.part_of_line_pure_height(start, end, true)
    }

    pub fn rest_of_line_pure_height(self, start: usize, end: usize) -> R<Interval> {
        self.part_of_line_pure_height(start, end, false)
    }
}

/// A broken piece of a system is a system.
fn system_of(piece: Spanner) -> System {
    piece.grob().as_system().expect("systems are broken into systems")
}

/// The system at the top of the Y parents of `me`, if that is one.
pub fn get_root_system(me: &Grob) -> Option<System> {
    let mut system_grob = me.me();

    while let Some(parent) = system_grob.get_y_parent() {
        system_grob = parent;
    }

    system_grob.as_system()
}

/// Orders footnote grobs by column and, within one, from top to bottom.
pub fn grob_2d_less(g1: &'static Grob, g2: &'static Grob) -> R<bool> {
    let mut sri = [0usize, 0];
    let mut gs = [g1, g2];

    for i in 0..2 {
        sri[i] = gs[i].spanned_column_rank_interval()?.at(LEFT);
        if let Some(mut s) = gs[i].as_spanner() {
            let pieces = s.broken_intos();
            if let (Some(first), Some(last)) = (pieces.first(), pieces.last()) {
                let placement = first.get_property_direction(sym!("spanner-placement"), CENTER)?;
                s = if placement == LEFT { *first } else { *last };
            }
            gs[i] = s.grob();
            if to_real(s.get_property(sym!("X-offset"))?, 0.0) > 0.0 {
                sri[i] = s.spanned_column_rank_interval()?.at(RIGHT);
            }
        }
    }

    if sri[0] == sri[1] {
        return Grob::vertical_less(gs[0], gs[1]);
    }

    Ok(sri[0] < sri[1])
}

#[derive(Clone, Copy, PartialEq)]
enum StaffFilter {
    Spaceable,
    Nonspaceable,
    All,
}

fn get_maybe_spaceable_staves(smob: Value, filter: StaffFilter) -> R {
    let me = system_arg("get_maybe_spaceable_staves", 1, smob)?;
    // Quirk kept from upstream: the property is `vertical-alignment`, so
    // this lookup with an underscore finds nothing and the result is `'()`.
    let align = Grob::unsmob(me.get_object(sym!("vertical_alignment"))?);
    let mut ret = Vec::new();

    if let Some(align) = align {
        let staves = extract_grob_set(Some(align), sym!("elements"))?;

        for staff in staves {
            let spaceable = missing::page_layout_problem_is_spaceable(staff)?;
            if staff.is_live()
                && (filter == StaffFilter::All
                    || (filter == StaffFilter::Spaceable && spaceable)
                    || (filter == StaffFilter::Nonspaceable && !spaceable))
            {
                ret.push(staff.self_scm());
            }
        }
    }

    Ok(Value::list(&ret))
}

/// The callbacks made with `MAKE_SCHEME_CALLBACK`; the Scheme procedure
/// of each is `ly:system::` plus its name with dashes.
impl System {
    /// The grobs among `all-elements` that have the `footnote-interface`.
    pub fn footnotes_before_line_breaking(smob: Value) -> R {
        let me = assert_smob::<Grob>("footnotes_before_line_breaking", 1, smob, "Grob")?;
        let mut footnotes = Vec::new();
        for elt in extract_grob_set(Some(me), sym!("all-elements"))? {
            if elt.internal_has_interface(sym!("footnote-interface")) {
                footnotes.push(elt);
            }
        }
        Ok(grob_array_of(&footnotes))
    }

    /// The footnote grobs of this line, in the order of their footnotes.
    pub fn footnotes_after_line_breaking(smob: Value) -> R {
        let sys = system_arg("footnotes_after_line_breaking", 1, smob)?;

        let sri = sys.spanned_column_rank_interval()?;
        let mut footnote_grobs = sys.get_footnote_grobs_in_range(sri.at(LEFT), sri.at(RIGHT))?;
        cxx_sort::sort_by(&mut footnote_grobs, |a, b| grob_2d_less(a, b))?;

        Ok(grob_array_of(&footnote_grobs))
    }

    /// The system start delimiters and the staves: what makes up the
    /// vertical skylines of the system.
    pub fn vertical_skyline_elements(smob: Value) -> R {
        let me = system_arg("vertical_skyline_elements", 1, smob)?;

        let mut vertical_skyline_grobs = Vec::new();
        for elt in extract_grob_set(Some(me.grob()), sym!("elements"))? {
            if has_interface(Some(elt), sym!("system-start-delimiter-interface")) {
                vertical_skyline_grobs.push(elt);
            }
        }

        let Some(align) = Grob::unsmob(me.get_object(sym!("vertical-alignment"))?) else {
            return Ok(grob_array_of(&vertical_skyline_grobs));
        };

        for elt in extract_grob_set(Some(align), sym!("elements"))? {
            if has_interface(Some(elt), sym!("hara-kiri-group-spanner-interface")) {
                vertical_skyline_grobs.push(elt);
            }
        }

        Ok(grob_array_of(&vertical_skyline_grobs))
    }

    /// The element with the `align-interface`.
    pub fn get_vertical_alignment(smob: Value) -> R {
        let me = assert_smob::<Grob>("get_vertical_alignment", 1, smob, "Grob")?;
        let mut ret: Option<&'static Grob> = None;
        for elt in extract_grob_set(Some(me), sym!("elements"))? {
            if has_interface(Some(elt), sym!("align-interface")) {
                if ret.is_some() {
                    me.programming_error("found multiple vertical alignments in this system");
                }
                ret = Some(elt);
            }
        }

        match ret {
            Some(alignment) => Ok(alignment.self_scm()),
            None => {
                me.programming_error("didn't find a vertical alignment in this system");
                Ok(Value::NIL)
            }
        }
    }

    /// Unlike `Axis_group_interface::calc_pure_relevant_grobs`, this is
    /// about the few elements that do not descend from the vertical
    /// alignment, such as rehearsal marks and bar lines.
    pub fn calc_pure_relevant_grobs(smob: Value) -> R {
        let me = assert_smob::<Grob>("calc_pure_relevant_grobs", 1, smob, "Grob")?;

        let mut relevant_grobs = Vec::new();
        for elt in extract_grob_set(Some(me), sym!("elements"))? {
            if !has_interface(Some(elt), sym!("axis-group-interface")) {
                if let Some(it) = elt.as_item()
                    && it.original().is_some()
                {
                    continue;
                }
                relevant_grobs.push(elt);
            }
        }

        Ok(grob_array_of(&relevant_grobs))
    }

    pub fn height(smob: Value) -> R {
        missing::axis_group_interface_height(smob)
    }

    pub fn calc_pure_height(smob: Value, start_scm: Value, end_scm: Value) -> R {
        let me = system_arg("calc_pure_height", 1, smob)?;
        let start = scm_to_vsize(start_scm)?;
        let end = scm_to_vsize(end_scm)?;

        let mut begin = me.begin_of_line_pure_height(start, end)?;
        let rest = me.rest_of_line_pure_height(start, end)?;
        begin.unite(rest);

        Ok(begin.to_value())
    }

    pub fn get_staves(smob: Value) -> R {
        get_maybe_spaceable_staves(smob, StaffFilter::All)
    }

    pub fn get_spaceable_staves(smob: Value) -> R {
        get_maybe_spaceable_staves(smob, StaffFilter::Spaceable)
    }

    pub fn get_nonspaceable_staves(smob: Value) -> R {
        get_maybe_spaceable_staves(smob, StaffFilter::Nonspaceable)
    }
}

pub(crate) fn init() {
    prim!("ly:system::footnotes-before-line-breaking", 1, 0, false, |a| System::footnotes_before_line_breaking(a[0]));
    prim!("ly:system::footnotes-after-line-breaking", 1, 0, false, |a| System::footnotes_after_line_breaking(a[0]));
    prim!("ly:system::vertical-skyline-elements", 1, 0, false, |a| System::vertical_skyline_elements(a[0]));
    prim!("ly:system::get-vertical-alignment", 1, 0, false, |a| System::get_vertical_alignment(a[0]));
    prim!("ly:system::calc-pure-relevant-grobs", 1, 0, false, |a| System::calc_pure_relevant_grobs(a[0]));
    prim!("ly:system::height", 1, 0, false, |a| System::height(a[0]));
    prim!("ly:system::calc-pure-height", 3, 0, false, |a| System::calc_pure_height(a[0], a[1], a[2]));
    prim!("ly:system::get-staves", 1, 0, false, |a| System::get_staves(a[0]));
    prim!("ly:system::get-spaceable-staves", 1, 0, false, |a| System::get_spaceable_staves(a[0]));
    prim!("ly:system::get-nonspaceable-staves", 1, 0, false, |a| System::get_nonspaceable_staves(a[0]));
}
