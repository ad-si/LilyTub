//! Line breaking by dynamic programming (lily/constrained-breaking.cc,
//! lily/include/constrained-breaking.hh, flower/include/matrix.hh).
//!
//! The optimal substructure: let W (A) be the weight function, and
//! A_{k, n} = (a_{k, n, 1}, ... a_{k, n, k}) the optimal set of line
//! breaks for k systems and n potential breakpoints, with a_{k, n, k} = n
//! (the end of the piece).  Then A_{k+1, m} is constructed from
//!
//! ```text
//! min_ {k < j < m} ( W (A_{k, j} :: m) )
//! ```
//!
//! where A :: m appends m to the list A.
//!
//! This makes it easy to end before the end of the score: just find
//! A_{k, m} for some m < breaks.len () - 1.  For starting after the
//! beginning there is one solution array per allowed starting column:
//! `state[i]` is the array for the solution starting at column
//! `start[i]`.  The arguments `start` and `end` of the methods are
//! indices into `start`.
//!
//! Each solution array looks like
//!
//! ```text
//!  a_{1,1,1} a_{2,1,2} a_{3,1,3} . . .
//!      X     a_{2,2,2} a_{3,2,3} . . .
//!      X         X     a_{3,3,3} . . .
//! ```
//!
//! where the X's mark invalid solutions (there cannot be more systems
//! than breakpoints).  Each cell stores the ending breakpoint of the
//! previous line as `prev`.  With `me` the cell (brk, sys) of
//! `state[start]`: A_{sys, brk} = A_{sys - 1, me.prev} :: me.

use lilytub_scheme::{R, Value, error, sym};

use crate::grob::{ColumnXPositions, VPOS};
use crate::layout::prelude::*;
use crate::output_def::line_dimension_interval;
use crate::paper_score::PaperScore;
use crate::simple_spacer::{get_line_configuration, get_line_forces};
use crate::spring::max;
use crate::stencil::as_stencil;

/// `Page_layout_problem::read_spacing_spec`, for a spec that may be unset.
fn read_spacing_spec(spec: Option<Value>, dest: &mut f64, sym: Value) -> R<bool> {
    Ok(spec.is_some_and(|spec| crate::layout::page_layout_problem::read_spacing_spec(spec, dest, sym)))
}

/// `from_scm<bool>` of a layout variable that may be unset.
fn variable_is_true(layout: &OutputDef, name: &str) -> bool {
    layout.c_variable(name).is_some_and(to_bool)
}

/// `scm_is_bool` of a layout variable that may be unset.
fn variable_is_bool(layout: &OutputDef, name: &str) -> bool {
    layout.c_variable(name).is_some_and(|v| v == Value::TRUE || v == Value::FALSE)
}

/// `Matrix<T>`: stored by columns.
#[derive(Clone, Debug)]
struct Matrix<T> {
    data: Vec<T>,
    rows: usize,
}

impl<T: Clone> Matrix<T> {
    fn new() -> Matrix<T> {
        Matrix { data: Vec::new(), rows: 0 }
    }

    fn index(&self, row: usize, col: usize) -> usize {
        assert!(row < self.rows && col * self.rows + row < self.data.len(), "matrix element ({row}, {col}) does not exist");
        col * self.rows + row
    }

    fn at(&self, row: usize, col: usize) -> &T {
        &self.data[self.index(row, col)]
    }

    fn at_mut(&mut self, row: usize, col: usize) -> &mut T {
        let index = self.index(row, col);
        &mut self.data[index]
    }

    /// Changes the size, keeping the elements that exist in both sizes.
    fn resize(&mut self, rows: usize, columns: usize, t: T) {
        if rows == self.rows {
            self.data.resize(rows * columns, t);
        } else {
            let mut new_data = vec![t; rows * columns];
            let cur_cols = self.data.len().checked_div(self.rows).unwrap_or(0);
            let copy_cols = columns.min(cur_cols);
            let copy_rows = rows.min(self.rows);
            for col in 0..copy_cols {
                new_data[col * rows..col * rows + copy_rows].clone_from_slice(&self.data[col * self.rows..col * self.rows + copy_rows]);
            }
            self.rows = rows;
            self.data = new_data;
        }
    }
}

/// `Line_shape`: the begin-of-line / rest-of-line hack.  This shape is a
/// crude approximation of a skyline, but it is better than a rectangle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LineShape {
    pub begin: Interval,
    pub rest: Interval,
}

impl LineShape {
    pub fn new(begin: Interval, rest: Interval) -> LineShape {
        LineShape { begin, rest }
    }

    pub fn piggyback(&self, mount: LineShape, padding: f64) -> LineShape {
        let elevation = max(self.begin.at(UP) - mount.begin.at(DOWN), self.rest.at(UP) - mount.rest.at(DOWN));
        let begin = Interval::new(self.begin.at(DOWN), elevation + mount.begin.at(UP) + padding);
        let rest = Interval::new(self.rest.at(DOWN), elevation + mount.rest.at(UP) + padding);
        LineShape::new(begin, rest)
    }
}

/// `Line_details`: what line and page breaking know about one line.
#[derive(Clone, Debug)]
pub struct LineDetails {
    pub last_column: Option<PaperColumn>,
    pub force: f64,
    pub shape: LineShape,
    /// The footnotes at the bottom of the page, one height per footnote.
    pub footnote_heights: Vec<f64>,
    /// The in-notes under a system, one height per in-note.
    pub in_note_heights: Vec<f64>,
    /// The refpoints of the first and last spaceable staff in this line.
    /// The minimum distance is measured from the bottom of one line's
    /// extent to the top of the next one's.
    pub refpoint_extent: Interval,
    /// The Y extent, adjusted according to begin and rest of line.
    pub tallness: f64,

    /// Compulsory space after this system (if it is not last on a page).
    pub padding: f64,
    pub title_padding: f64,
    pub min_distance: f64,
    pub title_min_distance: f64,
    pub bottom_padding: f64,
    /// Spring length.
    pub space: f64,
    pub title_space: f64,
    pub inverse_hooke: f64,

    pub break_permission: Value,
    pub page_permission: Value,
    pub turn_permission: Value,
    pub break_penalty: f64,
    pub page_penalty: f64,
    pub turn_penalty: f64,

    pub title: bool,

    // The page breaker deals with forbidden page breaks by "compressing"
    // two line details into one, and keeps track of that in the
    // following fields.
    pub compressed_lines_count: i32,
    pub compressed_nontitle_lines_count: i32,
    pub last_markup_line: bool,
    pub first_markup_line: bool,
    pub tight_spacing: bool,
}

impl Default for LineDetails {
    fn default() -> LineDetails {
        LineDetails {
            last_column: None,
            force: f64::INFINITY,
            shape: LineShape::default(),
            footnote_heights: Vec::new(),
            in_note_heights: Vec::new(),
            refpoint_extent: Interval::new(0.0, 0.0),
            tallness: 0.0,
            padding: 0.0,
            title_padding: 0.0,
            min_distance: 0.0,
            title_min_distance: 0.0,
            bottom_padding: 0.0,
            space: 0.0,
            title_space: 0.0,
            inverse_hooke: 1.0,
            break_permission: sym!("allow"),
            page_permission: sym!("allow"),
            turn_permission: sym!("allow"),
            break_penalty: 0.0,
            page_penalty: 0.0,
            turn_penalty: 0.0,
            title: false,
            compressed_lines_count: 1,
            compressed_nontitle_lines_count: 1,
            last_markup_line: false,
            first_markup_line: false,
            tight_spacing: false,
        }
    }
}

impl LineDetails {
    /// `Line_details::Line_details (Prob *pb, Output_def *paper)`: the
    /// details of a line that is not a system, but a markup or a title.
    pub fn from_prob(pb: &'static Prob, paper: &OutputDef) -> R<LineDetails> {
        let spec = paper.c_variable("markup-system-spacing");
        let title_spec = paper.c_variable("markup-markup-spacing");
        let mut details = LineDetails {
            padding: 0.0,
            title_padding: 0.0,
            min_distance: 0.0,
            title_min_distance: 0.0,
            space: 0.0,
            title_space: 0.0,
            ..LineDetails::default()
        };
        read_spacing_spec(spec, &mut details.space, sym!("basic-distance"))?;
        read_spacing_spec(title_spec, &mut details.title_space, sym!("basic-distance"))?;
        read_spacing_spec(spec, &mut details.padding, sym!("padding"))?;
        read_spacing_spec(title_spec, &mut details.title_padding, sym!("padding"))?;
        read_spacing_spec(spec, &mut details.min_distance, sym!("minimum-distance"))?;
        read_spacing_spec(title_spec, &mut details.title_min_distance, sym!("minimum-distance"))?;

        let footnotes = pb.get_property(sym!("footnotes"));

        let mut s = footnotes;
        while let Some(cell) = s.as_pair() {
            // scm_caddar
            let sten = cell.car().cdr()?.cdr()?.car()?;
            match as_stencil(sten) {
                Some(sten) => details.footnote_heights.push(sten.extent(Axis::Y).length()),
                None => warn::programming_error("expecting stencil, got empty pointer", ""),
            }
            s = cell.cdr();
        }

        details.last_column = None;
        details.force = 0.0;
        // Upstream uses the stencil unchecked.
        let Some(st) = as_stencil(pb.get_property(sym!("stencil"))) else {
            return error::misc(
                "Line_details::Line_details",
                "~a: GNU LilyPond dereferences a null pointer for ~a",
                &[Value::str("Line_details::Line_details"), Value::str("a paper system without stencil")],
            );
        };
        let stencil_extent = if st.is_empty_on(Axis::Y) { Interval::new(0.0, 0.0) } else { st.extent(Axis::Y) };
        // Pretend it goes all the way across.
        details.shape = LineShape::new(stencil_extent, stencil_extent);
        details.tallness = 0.0;
        details.bottom_padding = 0.0;
        details.inverse_hooke = 1.0;
        details.break_permission = sym!("allow");
        details.page_permission = pb.get_property(sym!("page-break-permission"));
        details.turn_permission = pb.get_property(sym!("page-turn-permission"));
        details.break_penalty = 0.0;
        details.page_penalty = to_real(pb.get_property(sym!("page-break-penalty")), 0.0);
        details.turn_penalty = to_real(pb.get_property(sym!("page-turn-penalty")), 0.0);
        details.title = to_bool(pb.get_property(sym!("is-title")));
        details.compressed_lines_count = 1;
        details.compressed_nontitle_lines_count = if details.title { 0 } else { 1 };
        details.last_markup_line = to_bool(pb.get_property(sym!("last-markup-line")));
        details.first_markup_line = to_bool(pb.get_property(sym!("first-markup-line")));
        details.tight_spacing = to_bool(pb.get_property(sym!("tight-spacing")));
        details.refpoint_extent = Interval::new(0.0, 0.0);
        Ok(details)
    }

    pub fn full_height(&self) -> f64 {
        let mut ret = Interval::EMPTY;
        ret.unite(self.shape.begin);
        ret.unite(self.shape.rest);
        ret.length()
    }

    pub fn tallness(&self) -> f64 {
        self.tallness
    }

    /// The stretchable space between the bottom of this line's extent and
    /// the top of the extent of `next_line`.  `space` measures the spring
    /// from the bottom refpoint of this line to the top refpoint of the
    /// next one.
    pub fn spring_length(&self, next_line: &LineDetails) -> f64 {
        let refpoint_dist = self.tallness + self.refpoint_extent.at(DOWN) - next_line.refpoint_extent.at(UP);
        let space = if next_line.title { self.title_space } else { self.space };
        max(0.0, space - refpoint_dist)
    }
}

/// `Constrained_break_node`: helps to trace back an optimal path.
#[derive(Clone, Debug)]
pub struct ConstrainedBreakNode {
    /// The breakpoint at which the previous line ends.
    pub prev: usize,

    /// The sum of all demerits up to, and including, this line.
    pub demerits: f64,
    pub details: LineDetails,
}

impl Default for ConstrainedBreakNode {
    fn default() -> ConstrainedBreakNode {
        ConstrainedBreakNode { prev: VPOS, demerits: f64::INFINITY, details: LineDetails::default() }
    }
}

fn min_permission(perm1: Value, perm2: Value) -> Value {
    if perm1 == sym!("force") {
        return perm2;
    }
    if perm1 == sym!("allow") && perm2 != sym!("force") {
        return perm2;
    }
    Value::NIL
}

fn combine_demerits(ragged_right: bool, force: f64, prev_force: f64) -> f64 {
    if ragged_right {
        return force * force;
    }

    crate::misc::contract(force, force, (prev_force - force) * (prev_force - force))
}

/// `Constrained_breaking`: a dynamic programming solution to breaking
/// scores into lines.
pub struct ConstrainedBreaking {
    pscore: Option<&'static PaperScore>,
    valid_systems: usize,
    systems: usize,
    ragged_right: bool,
    ragged_last: bool,

    system_system_min_distance: f64,
    system_system_padding: f64,
    system_system_space: f64,
    system_markup_space: f64,
    score_system_min_distance: f64,
    score_system_padding: f64,
    score_markup_min_distance: f64,
    score_markup_padding: f64,

    /// The (j, i)th entry is the configuration for a line from break i
    /// to break j.
    lines: Matrix<LineDetails>,

    /// The \[i\](j, k)th entry is the score for fitting the first j bars
    /// onto the first k + 1 systems, starting at the i'th allowed
    /// starting column.
    state: Vec<Matrix<ConstrainedBreakNode>>,

    /// The columns at which we might be asked to start breaking.
    start: Vec<usize>,
    /// The corresponding indices in `breaks`.
    starting_breakpoints: Vec<usize>,

    all: Vec<PaperColumn>,
    breaks: Vec<usize>,
}

impl ConstrainedBreaking {
    /// `Constrained_breaking (Paper_score *ps)`: breaking that starts at
    /// the beginning of the score.
    pub fn new(ps: Option<&'static PaperScore>) -> R<ConstrainedBreaking> {
        ConstrainedBreaking::with_start(ps, &[0])
    }

    /// `Constrained_breaking (Paper_score *ps, std::vector<vsize> const &)`:
    /// breaking that may start at the columns with the indices `start`.
    pub fn with_start(ps: Option<&'static PaperScore>, start: &[usize]) -> R<ConstrainedBreaking> {
        let mut breaking = ConstrainedBreaking {
            pscore: None,
            valid_systems: 0,
            systems: 0,
            ragged_right: false,
            ragged_last: false,
            system_system_min_distance: 0.0,
            system_system_padding: 0.0,
            system_system_space: 0.0,
            system_markup_space: 0.0,
            score_system_min_distance: 0.0,
            score_system_padding: 0.0,
            score_markup_min_distance: 0.0,
            score_markup_padding: 0.0,
            lines: Matrix::new(),
            state: Vec::new(),
            start: Vec::new(),
            starting_breakpoints: Vec::new(),
            all: Vec::new(),
            breaks: Vec::new(),
        };
        breaking.initialize(ps, start)?;
        Ok(breaking)
    }

    /// `start` and `sys` are indexed from 0; `brk` is an index into
    /// `breaks`, where `starting_breakpoints[start]` is the beginning of
    /// the piece: the smallest value to be seen here is one more.
    fn calc_subproblem(&mut self, start: usize, sys: usize, brk: usize) -> bool {
        assert!(sys < self.systems, "Constrained_breaking::calc_subproblem: sys < systems_");
        assert!(start < self.start.len(), "Constrained_breaking::calc_subproblem: start < start_.size ()");
        assert!(brk < self.breaks.len(), "Constrained_breaking::calc_subproblem: brk < breaks_.size ()");

        let mut found_something = false;
        let start_col = self.starting_breakpoints[start];
        let ragged_right = self.ragged_right;
        let lines = &self.lines;
        let st = &mut self.state[start];
        let max_index = brk - start_col;
        let mut j = max_index;
        while j > sys {
            j -= 1;
            // The first line cannot have its first break after the beginning.
            if sys == 0 && j > 0 {
                continue;
            }

            let cur = lines.at(brk, j + start_col);
            if cur.force.is_infinite() {
                break;
            }

            let mut prev_f = 0.0;
            let mut prev_dem = 0.0;

            if sys > 0 {
                prev_f = st.at(j, sys - 1).details.force;
                prev_dem = st.at(j, sys - 1).demerits;
            }
            if prev_dem.is_infinite() {
                continue;
            }

            let dem = combine_demerits(ragged_right, cur.force, prev_f) + prev_dem + cur.break_penalty;
            let n = st.at_mut(max_index, sys);
            if dem < n.demerits {
                found_something = true;
                n.demerits = dem;
                n.details = cur.clone();
                n.prev = j;
            }
        }
        found_something
    }

    fn paper_score(&self) -> &'static PaperScore {
        self.pscore.expect("Constrained_breaking without paper score")
    }

    fn space_line(&self, i: usize, j: usize) -> R<ColumnXPositions> {
        let layout = self.paper_score().layout();
        let ragged_right = variable_is_true(layout, "ragged-right");
        let ragged_last = variable_is_true(layout, "ragged-last");

        let line = &self.all[self.breaks[i]..=self.breaks[j]];
        let line_dims = line_dimension_interval(layout, i)?;
        let last = j == self.breaks.len() - 1;
        let mut ragged = ragged_right || (last && ragged_last);

        // As a special case, if there is only one line in the score and
        // ragged-right has not been forbidden explicitly and the line is
        // stretched, use ragged spacing.
        //
        // Upstream reads the force from the element (i, j) of the matrix,
        // while the line from i to j is stored at (j, i): what it reads
        // is a default element, whose force is infinite.
        if last
            && i == 0
            && self.lines.at(i, j).force >= 0.0
            && !variable_is_bool(layout, "ragged-right")
            && !variable_is_bool(layout, "ragged-last")
        {
            ragged = true;
        }

        get_line_configuration(line, line_dims.at(RIGHT) - line_dims.at(LEFT), line_dims.at(LEFT), ragged)
    }

    fn resize(&mut self, systems: usize) {
        self.systems = systems;

        if self.pscore.is_some() && self.systems > self.valid_systems {
            for i in 0..self.state.len() {
                let rows = self.breaks.len() - self.starting_breakpoints[i];
                self.state[i].resize(rows, self.systems, ConstrainedBreakNode::default());
            }

            // Fill out the matrices.
            for i in 0..self.state.len() {
                for j in self.valid_systems..self.systems {
                    for k in self.starting_breakpoints[i] + j + 1..self.breaks.len() {
                        // If this could not be broken, it is too cramped already.
                        if !self.calc_subproblem(i, j, k) {
                            break;
                        }
                    }
                }
            }
            self.valid_systems = self.systems;
        }
    }

    /// The lines of the breaking into `sys_count` systems, from the
    /// `start`th starting column to the `end`th (`VPOS` for the end of
    /// the score).
    pub fn solve(&mut self, start: usize, end: usize, sys_count: usize) -> R<Vec<ColumnXPositions>> {
        let start_brk = self.starting_breakpoints[start];
        let end_brk = self.prepare_solution(start, end, sys_count);

        let mut ret = Vec::new();

        // Find the first solution that satisfies the constraints.
        let mut sys = sys_count.wrapping_sub(1);
        while sys != VPOS {
            let mut brk = end_brk;
            while brk != VPOS {
                if !self.state[start].at(brk, sys).details.force.is_infinite() {
                    if brk != end_brk {
                        brk = self.state[start].at(brk, sys).prev;
                        sys = sys.wrapping_sub(1);
                        warn::warning("cannot find line breaking that satisfies constraints", "");
                        // Unlike below, upstream does not add start_brk here.
                        ret.push(self.space_line(brk, end_brk)?);
                    }

                    // Build up the good part of the solution.
                    let mut cur_sys = sys;
                    while cur_sys != VPOS {
                        let prev_brk = self.state[start].at(brk, cur_sys).prev;
                        assert!(brk != VPOS, "Constrained_breaking::solve: brk != VPOS");
                        ret.push(self.space_line(prev_brk.wrapping_add(start_brk), brk + start_brk)?);
                        brk = prev_brk;
                        cur_sys = cur_sys.wrapping_sub(1);
                    }
                    ret.reverse();
                    return Ok(ret);
                }
                brk = brk.wrapping_sub(1);
            }
            sys = sys.wrapping_sub(1);
        }
        // If we get to here, just put everything on one line.
        if sys_count > 0 {
            warn::warning("cannot find line breaking that satisfies constraints", "");
            ret.push(self.space_line(0, end_brk)?);
        }
        Ok(ret)
    }

    /// The best breaking for any number of systems.
    pub fn best_solution(&mut self, start: usize, end: usize) -> R<Vec<ColumnXPositions>> {
        let min_systems = self.min_system_count(start, end);
        let max_systems = self.max_system_count(start, end);
        let mut best_demerits = f64::INFINITY;
        let mut best_so_far = Vec::new();

        let mut i = min_systems;
        while i <= max_systems {
            let brk = self.prepare_solution(start, end, i);
            let dem = self.state[start].at(brk, i - 1).demerits;

            if dem < best_demerits {
                best_demerits = dem;
                best_so_far = self.solve(start, end, i)?;
            } else {
                let cur = self.solve(start, end, i)?;
                let mut too_many_lines = true;

                for line in &cur {
                    if line.force < 0.0 {
                        too_many_lines = false;
                        break;
                    }
                }
                if too_many_lines {
                    return Ok(best_so_far);
                }
            }
            i += 1;
        }
        if !best_so_far.is_empty() {
            return Ok(best_so_far);
        }
        self.solve(start, end, max_systems)
    }

    /// The details of the lines of the breaking into `sys_count` systems.
    pub fn line_details(&mut self, start: usize, end: usize, sys_count: usize) -> R<Vec<LineDetails>> {
        let end_brk = self.prepare_solution(start, end, sys_count);
        let mut ret = Vec::new();

        // The structure of these loops is that of `solve`.
        // Find the first solution that satisfies the constraints.
        let mut sys = sys_count.wrapping_sub(1);
        while sys != VPOS {
            let mut brk = end_brk;
            while brk != VPOS {
                if !self.state[start].at(brk, sys).details.force.is_infinite() {
                    if brk != end_brk {
                        // `initialize` only fills out the details of
                        // lines that are valid (i.e. not too long), or
                        // line breaking would become O (n^3).  If
                        // sys_count is such that no valid solution is
                        // found, the details are filled in here.
                        let mut details = LineDetails::default();
                        brk = self.state[start].at(brk, sys).prev;
                        sys = sys.wrapping_sub(1);
                        self.fill_line_details(&mut details, brk, end_brk)?;
                        ret.push(details);
                    }

                    // Build up the good part of the solution.
                    let mut cur_sys = sys;
                    while cur_sys != VPOS {
                        let prev_brk = self.state[start].at(brk, cur_sys).prev;
                        assert!(brk != VPOS, "Constrained_breaking::line_details: brk != VPOS");
                        ret.push(self.state[start].at(brk, cur_sys).details.clone());
                        brk = prev_brk;
                        cur_sys = cur_sys.wrapping_sub(1);
                    }
                    ret.reverse();
                    return Ok(ret);
                }
                brk = brk.wrapping_sub(1);
            }
            sys = sys.wrapping_sub(1);
        }

        // If we get to here, just put everything on one line.
        if sys_count > 0 {
            let mut details = LineDetails::default();
            self.fill_line_details(&mut details, 0, end_brk)?;
            ret.push(details);
        }
        Ok(ret)
    }

    pub fn min_system_count(&mut self, start: usize, end: usize) -> usize {
        let brk = self.prepare_solution(start, end, 1);
        let rank = self.breaks.len() - self.starting_breakpoints[start];

        // sys_count < rank: rank is the number of breakpoints, and there
        // cannot be more systems.
        for sys_count in 0..rank {
            if sys_count >= self.valid_systems {
                self.resize(sys_count + 3);
            }
            if !self.state[start].at(brk, sys_count).details.force.is_infinite() {
                return sys_count + 1;
            }
        }
        // No possible breaks satisfy the constraints.
        1
    }

    pub fn max_system_count(&self, start: usize, end: usize) -> usize {
        let brk = if end >= self.start.len() { self.breaks.len() - 1 } else { self.starting_breakpoints[end] };
        brk - self.starting_breakpoints[start]
    }

    fn prepare_solution(&mut self, start: usize, end: usize, sys_count: usize) -> usize {
        assert!(
            start < self.start.len() && (end == VPOS || end <= self.start.len()),
            "Constrained_breaking::prepare_solution: start and end are indices of starting columns"
        );
        assert!(start < end, "Constrained_breaking::prepare_solution: start < end");

        self.resize(sys_count);
        let end = if end == self.start.len() { VPOS } else { end };

        let brk = if end == VPOS { self.breaks.len() - 1 } else { self.starting_breakpoints[end] };
        brk - self.starting_breakpoints[start]
    }

    /// Finds the forces for all possible lines.
    fn initialize(&mut self, ps: Option<&'static PaperScore>, pagebreak_col_indices: &[usize]) -> R<()> {
        self.valid_systems = 0;
        self.systems = 0;
        self.pscore = ps;

        self.system_system_space = 0.0;
        self.system_markup_space = 0.0;
        self.system_system_padding = 0.0;
        self.system_system_min_distance = 0.0;
        self.score_system_padding = 0.0;
        self.score_system_min_distance = 0.0;
        self.score_markup_padding = 0.0;
        self.score_markup_min_distance = 0.0;

        let Some(pscore) = ps else {
            self.ragged_right = false;
            self.ragged_last = false;
            return Ok(());
        };

        let l = pscore.layout();
        self.ragged_right = variable_is_true(l, "ragged-right");
        self.ragged_last = variable_is_true(l, "ragged-last");

        let spacing_spec = l.c_variable("system-system-spacing");
        let between_scores_spec = l.c_variable("score-system-spacing");
        let title_spec = l.c_variable("score-markup-spacing");
        let page_breaking_spacing_spec = l.c_variable("page-breaking-system-system-spacing");

        read_spacing_spec(spacing_spec, &mut self.system_system_space, sym!("basic-distance"))?;
        read_spacing_spec(page_breaking_spacing_spec, &mut self.system_system_space, sym!("basic-distance"))?;
        read_spacing_spec(title_spec, &mut self.system_markup_space, sym!("basic-distance"))?;

        read_spacing_spec(spacing_spec, &mut self.system_system_padding, sym!("padding"))?;
        read_spacing_spec(between_scores_spec, &mut self.score_system_padding, sym!("padding"))?;
        read_spacing_spec(page_breaking_spacing_spec, &mut self.system_system_padding, sym!("padding"))?;
        read_spacing_spec(title_spec, &mut self.score_markup_padding, sym!("padding"))?;

        read_spacing_spec(between_scores_spec, &mut self.score_system_min_distance, sym!("minimum-distance"))?;
        read_spacing_spec(spacing_spec, &mut self.system_system_min_distance, sym!("minimum-distance"))?;
        read_spacing_spec(page_breaking_spacing_spec, &mut self.system_system_min_distance, sym!("minimum-distance"))?;
        read_spacing_spec(title_spec, &mut self.score_markup_min_distance, sym!("minimum-distance"))?;

        let first_line = line_dimension_interval(l, 0)?;
        let other_lines = line_dimension_interval(l, 1)?;
        // Do all the rod/spring problems.
        self.breaks = pscore.get_break_indices()?.to_vec();
        self.all = pscore.root_system().used_columns()?;
        let break_count = self.breaks.len();
        self.lines.resize(break_count, break_count, LineDetails::default());
        let forces = get_line_forces(&self.all, other_lines.length(), other_lines.length() - first_line.length(), self.ragged_right)?;
        for i in 0..break_count.saturating_sub(1) {
            for j in i + 1..break_count {
                let last = j == break_count - 1;
                let ragged = self.ragged_right || (last && self.ragged_last);
                let mut line = self.lines.at(j, i).clone();

                // Upstream reads the array of forces unchecked.
                let Some(&force) = forces.get(i * break_count + j) else {
                    return error::misc(
                        "Constrained_breaking::initialize",
                        "the breakable columns of the score do not match its line forces",
                        &[],
                    );
                };
                line.force = force;
                if ragged && last && !line.force.is_infinite() {
                    line.force = if line.force < 0.0 && j > i + 1 { f64::INFINITY } else { 0.0 };
                }
                if line.force.is_infinite() {
                    *self.lines.at_mut(j, i) = line;
                    break;
                }

                self.fill_line_details(&mut line, i, j)?;
                *self.lines.at_mut(j, i) = line;
            }
        }

        // Work out all the starting indices.
        self.start.reserve(pagebreak_col_indices.len());
        for &pb_col in pagebreak_col_indices {
            // It would seem logical to require that the indices are
            // strictly increasing, but repeated entries can happen, e.g.
            // when a score starts with a \pageBreak.
            let mut j = 0;
            while j + 1 < self.breaks.len() && self.breaks[j] < pb_col {
                j += 1;
            }
            // Upstream reads the array unchecked.
            let Some(&start_col) = self.breaks.get(j) else {
                return error::misc("Constrained_breaking::initialize", "the score has no breakable columns", &[]);
            };
            self.starting_breakpoints.push(j);
            self.start.push(start_col);
        }
        self.state.resize(self.start.len(), Matrix::new());
        Ok(())
    }

    /// Fills out all of the information contained in a `LineDetails`,
    /// except for information about horizontal spacing.
    fn fill_line_details(&self, out: &mut LineDetails, start: usize, end: usize) -> R<()> {
        let start_rank = self.all[self.breaks[start]].get_rank();
        let end_rank = self.all[self.breaks[end]].get_rank();
        let sys = self.paper_score().root_system();
        let mut begin_of_line_extent = sys.begin_of_line_pure_height(start_rank, end_rank)?;
        let mut rest_of_line_extent = sys.rest_of_line_pure_height(start_rank, end_rank)?;
        let last = end == self.breaks.len() - 1;

        let c = self.all[self.breaks[end]];
        out.last_column = Some(c);
        out.break_penalty = c.get_property_real(sym!("line-break-penalty"), 0.0)?;
        out.page_penalty = c.get_property_real(sym!("page-break-penalty"), 0.0)?;
        out.turn_penalty = c.get_property_real(sym!("page-turn-penalty"), 0.0)?;
        out.break_permission = c.get_property(sym!("line-break-permission"))?;
        out.page_permission = c.get_property(sym!("page-break-permission"))?;
        out.turn_permission = c.get_property(sym!("page-turn-permission"))?;

        // Turn permission should always be stricter than page permission,
        // and page permission stricter than line permission.
        out.page_permission = min_permission(out.break_permission, out.page_permission);
        out.turn_permission = min_permission(out.page_permission, out.turn_permission);

        if begin_of_line_extent.is_empty() || begin_of_line_extent.at(LEFT).is_nan() || begin_of_line_extent.at(RIGHT).is_nan() {
            begin_of_line_extent = Interval::new(0.0, 0.0);
        }
        if rest_of_line_extent.is_empty() || rest_of_line_extent.at(LEFT).is_nan() || rest_of_line_extent.at(RIGHT).is_nan() {
            rest_of_line_extent = Interval::new(0.0, 0.0);
        }
        out.shape = LineShape::new(begin_of_line_extent, rest_of_line_extent);
        out.padding = if last { self.score_system_padding } else { self.system_system_padding };
        out.title_padding = self.score_markup_padding;
        out.min_distance = if last { self.score_system_min_distance } else { self.system_system_min_distance };
        out.title_min_distance = self.score_markup_min_distance;
        out.space = self.system_system_space;
        out.title_space = self.system_markup_space;
        out.inverse_hooke = out.full_height() + self.system_system_space;

        out.footnote_heights = sys.get_footnote_heights_in_range(start_rank, end_rank)?;
        out.in_note_heights = sys.get_in_note_heights_in_range(start_rank, end_rank)?;

        out.refpoint_extent = sys.pure_refpoint_extent(start_rank, end_rank)?;
        if out.refpoint_extent.is_empty() {
            out.refpoint_extent = Interval::new(0.0, 0.0);
        }
        Ok(())
    }
}

/// `from_scm (s, vsize {0})`: an exact integer that fits, else 0.
fn to_vsize(v: Option<Value>) -> usize {
    v.and_then(|v| v.as_fixnum()).and_then(|n| usize::try_from(n).ok()).unwrap_or(0)
}

/// `Paper_score::calc_breaking`: the line breaking of a whole score.
pub fn calc_breaking(pscore: &'static PaperScore) -> R<Vec<ColumnXPositions>> {
    let mut algorithm = ConstrainedBreaking::new(Some(pscore))?;

    warn::message("Calculating line breaks... ", true, "");

    let system_count = to_vsize(pscore.layout().c_variable("system-count"));
    if system_count != 0 {
        return algorithm.solve(0, VPOS, system_count);
    }

    algorithm.best_solution(0, VPOS)
}

pub(crate) fn init() {}

#[cfg(test)]
pub(crate) mod tests {
    use std::fmt::Write;

    use lilytub_scheme::{eval, intern, module};

    use super::*;
    use crate::grob::pointer_group_interface::get_grob_array;
    use crate::layout::spaceable_grob;
    use crate::spring::harness::{Rng, check, flag, num};

    /// Runs `body` on an interpreter thread with LilyPond's Scheme runtime
    /// loaded and `(lily)` as the current module.
    pub(crate) fn with_runtime(body: impl FnOnce() -> R<()> + Send + 'static) {
        lilytub_scheme::run(move || {
            let data_dir = crate::boot::data_dir().expect("data directory");
            let result = crate::boot::init(&data_dir).and_then(|()| {
                module::set_current_module(crate::scm::lily_module());
                body()
            });
            if result.is_err() {
                panic!("{}", lilytub_scheme::report_error());
            }
        });
    }

    /// Fails (by a fatal error) unless all warnings announced with
    /// `warn::expect_warning` have occurred.
    pub(crate) fn check_expected_warnings() -> R<()> {
        eval::eval_str("(ly:set-option 'warning-as-error #t) (ly:check-expected-warnings) (ly:set-option 'warning-as-error #f)")?;
        Ok(())
    }

    /// The `meta` property of a grob made by hand.
    pub(crate) fn meta(name: &str, class: &str) -> R {
        eval::eval_str(&format!("'(meta . ((name . {name}) (classes . ({class})) (interfaces . (grob-interface))))"))
    }

    fn permission(p: Value) -> i32 {
        if p.is_nil() {
            0
        } else if p == sym!("allow") {
            1
        } else if p == sym!("force") {
            2
        } else {
            3
        }
    }

    fn column_id(out: &mut String, c: PaperColumn) {
        let kind = match c.break_status_dir() {
            LEFT => 1,
            RIGHT => 2,
            _ => 0,
        };
        let _ = write!(out, " {}/{}", c.get_rank(), kind);
    }

    fn dump_lines(out: &mut String, lines: &[ColumnXPositions]) {
        let _ = writeln!(out, "lines {}", lines.len());
        for line in lines {
            out.push_str("cols");
            for c in &line.cols {
                column_id(out, *c);
            }
            out.push_str(" loose");
            for c in &line.loose_cols {
                column_id(out, *c);
            }
            out.push_str(" config");
            for x in &line.config {
                num(out, *x);
            }
            out.push_str(" force");
            num(out, line.force);
            flag(out, line.satisfies_constraints);
            out.push('\n');
        }
    }

    fn dump_details(out: &mut String, lines: &[LineDetails]) {
        let _ = writeln!(out, "details {}", lines.len());
        for d in lines {
            let _ = write!(out, "last {} force", d.last_column.map_or(99999, PaperColumn::get_rank));
            num(out, d.force);
            let _ = write!(
                out,
                " permissions {} {} {} penalties",
                permission(d.break_permission),
                permission(d.page_permission),
                permission(d.turn_permission)
            );
            num(out, d.break_penalty);
            num(out, d.page_penalty);
            num(out, d.turn_penalty);
            out.push_str(" spacing");
            num(out, d.padding);
            num(out, d.title_padding);
            num(out, d.min_distance);
            num(out, d.title_min_distance);
            num(out, d.bottom_padding);
            num(out, d.space);
            num(out, d.title_space);
            num(out, d.inverse_hooke);
            out.push_str(" shape");
            num(out, d.shape.begin.at(LEFT));
            num(out, d.shape.begin.at(RIGHT));
            num(out, d.shape.rest.at(LEFT));
            num(out, d.shape.rest.at(RIGHT));
            num(out, d.refpoint_extent.at(LEFT));
            num(out, d.refpoint_extent.at(RIGHT));
            num(out, d.tallness());
            let _ = writeln!(
                out,
                " notes {} {} flags {} {} {} {} {} {}",
                d.footnote_heights.len(),
                d.in_note_heights.len(),
                i32::from(d.title),
                d.compressed_lines_count,
                d.compressed_nontitle_lines_count,
                i32::from(d.last_markup_line),
                i32::from(d.first_markup_line),
                i32::from(d.tight_spacing)
            );
        }
    }

    fn spacing_spec(r: &mut Rng, basic: bool, minimum: bool, padding: bool) -> Value {
        let mut spec = Value::NIL;
        for (wanted, name) in [(basic, "basic-distance"), (minimum, "minimum-distance"), (padding, "padding")] {
            if wanted {
                spec = Value::cons(Value::cons(intern(name), Value::real(f64::from(r.below(100)) / 4.0)), spec);
            }
        }
        spec
    }

    /// The scenario of `tests/cxx/breaking.cc` with the same number, on
    /// real grobs.
    fn scenario(seed: i32) -> R<String> {
        let mut r = Rng::new(seed);
        let mut out = String::new();

        let allow = sym!("allow");
        let force = sym!("force");
        let column_meta = meta("PaperColumn", "Paper_column")?;

        let layout = OutputDef::new();
        let pscore = PaperScore::new(layout);
        let system = System::new(Value::list(&[meta("System", "System")?]))?;
        pscore.typeset_system(system);

        let bars = 1 + r.below(6) as usize;
        let n = 2 * bars + 1;
        let mut cols: Vec<PaperColumn> = Vec::new();
        let mut loose = Vec::new();
        for i in 0..n {
            let mut props = vec![column_meta, Value::cons(sym!("used"), Value::TRUE)];
            let mut is_loose = false;
            if i % 2 == 0 {
                props.push(Value::cons(sym!("non-musical"), Value::TRUE));

                let mut perm = allow;
                if i != 0 && i != n - 1 {
                    let pick = r.below(8);
                    if pick == 0 {
                        perm = Value::NIL;
                        is_loose = r.below(2) == 1;
                    } else if pick == 1 {
                        perm = force;
                    }
                }
                props.push(Value::cons(sym!("line-break-permission"), perm));
                if r.below(4) == 0 {
                    props.push(Value::cons(sym!("line-break-penalty"), Value::real((f64::from(r.below(321)) - 160.0) / 4.0)));
                }
                let page = r.below(3);
                if page != 0 {
                    props.push(Value::cons(sym!("page-break-permission"), if page == 1 { allow } else { force }));
                }
                let turn = r.below(3);
                if turn != 0 {
                    props.push(Value::cons(sym!("page-turn-permission"), if turn == 1 { allow } else { force }));
                }
                if r.below(4) == 0 {
                    props.push(Value::cons(sym!("page-break-penalty"), Value::real(f64::from(r.below(400)) / 4.0)));
                }
                if r.below(4) == 0 {
                    props.push(Value::cons(sym!("page-turn-penalty"), Value::real(f64::from(r.below(400)) / 4.0)));
                }
            }
            let c = PaperColumn::new(Value::list(&props))?;
            // What System::add_column does.
            c.set_rank(i);
            get_grob_array(system.grob(), sym!("columns"))?.add(c.grob());
            c.set_x_parent(Some(system.grob()));
            c.set_y_parent(Some(system.grob()));
            cols.push(c);
            loose.push(is_loose);
        }
        for col in cols.iter().take(n - 1).skip(1) {
            if r.below(6) == 0 {
                col.set_property(sym!("keep-inside-line"), Value::TRUE)?;
                let left = -(f64::from(1 + r.below(8)) / 4.0);
                let right = f64::from(r.below(9)) / 4.0;
                col.set_property(sym!("X-extent"), Interval::new(left, right).to_value())?;
            }
        }

        // Non-musical columns are broken.
        for col in cols.iter().step_by(2) {
            col.break_breakable_item(system)?;
        }
        for i in 0..n {
            if loose[i] {
                cols[i].set_object(sym!("between-cols"), Value::cons(cols[i - 1].self_scm(), cols[i + 1].self_scm()));
            }
        }

        for i in 0..n - 1 {
            for j in i + 1..(i + 3).min(n) {
                for from in 0..2 {
                    for to in 0..2 {
                        let l = if from == 1 { cols[i].find_prebroken_piece(RIGHT) } else { Some(cols[i]) };
                        let rc = if to == 1 { cols[j].find_prebroken_piece(LEFT) } else { Some(cols[j]) };
                        let (Some(l), Some(rc)) = (l, rc) else { continue };
                        if r.below(12) == 0 {
                            continue;
                        }
                        let ideal = f64::from(1 + r.below(20000)) / 977.0;
                        let mut min_dist = ideal * (f64::from(r.below(100)) / 128.0);
                        if r.below(8) == 0 {
                            min_dist = ideal * 1.5;
                        }
                        let mut sp = Spring::new(ideal, min_dist);
                        if r.below(3) == 0 {
                            sp.set_inverse_stretch_strength(f64::from(r.below(20000)) / 977.0);
                        }
                        if r.below(3) == 0 {
                            sp.set_inverse_compress_strength(f64::from(r.below(20000)) / 977.0);
                        }
                        spaceable_grob::add_spring(l.grob(), rc.grob(), sp)?;
                    }
                }
            }
        }

        let rods = r.below(n as u32);
        for _ in 0..rods {
            let i = r.below((n - 1) as u32) as usize;
            let j = i + 1 + r.below(3) as usize;
            let from_piece = r.below(2) == 1;
            let to_piece = r.below(2) == 1;
            let dist = f64::from(r.below(2000)) / 64.0;
            if j >= n {
                continue;
            }
            let l = if from_piece { cols[i].find_prebroken_piece(RIGHT).unwrap_or(cols[i]) } else { cols[i] };
            let rc = if to_piece { cols[j].find_prebroken_piece(LEFT).unwrap_or(cols[j]) } else { cols[j] };
            spaceable_grob::add_rod(l, rc, dist)?;
        }

        let line_width = 20.0 + f64::from(r.below(1600)) / 8.0;
        layout.set_variable(intern("line-width"), Value::real(line_width));
        // The harness's Output_def reads unset dimensions as 0; LilyPond's
        // paper defaults always set them.
        let mut indent = 0.0;
        if r.below(3) == 0 {
            indent = f64::from(r.below(80)) / 8.0;
        }
        layout.set_variable(intern("indent"), Value::real(indent));
        let mut short_indent = 0.0;
        if r.below(4) == 0 {
            short_indent = f64::from(r.below(40)) / 8.0;
        }
        layout.set_variable(intern("short-indent"), Value::real(short_indent));
        let ragged_right = r.below(4);
        if ragged_right < 2 {
            layout.set_variable(intern("ragged-right"), Value::bool(ragged_right == 0));
        }
        let ragged_last = r.below(4);
        if ragged_last < 2 {
            layout.set_variable(intern("ragged-last"), Value::bool(ragged_last == 0));
        }
        if r.below(2) == 0 {
            layout.set_variable(intern("system-system-spacing"), spacing_spec(&mut r, true, true, true));
        }
        if r.below(3) == 0 {
            layout.set_variable(intern("page-breaking-system-system-spacing"), spacing_spec(&mut r, false, false, true));
        }
        if r.below(2) == 0 {
            layout.set_variable(intern("score-system-spacing"), spacing_spec(&mut r, false, true, true));
        }
        if r.below(2) == 0 {
            layout.set_variable(intern("score-markup-spacing"), spacing_spec(&mut r, true, true, true));
        }

        let _ = writeln!(out, "columns {n}");

        let forces = get_line_forces(&cols, line_width, indent, ragged_right == 0)?;
        out.push_str("forces");
        for f in forces {
            num(&mut out, f);
        }
        out.push('\n');

        for ragged in [false, true] {
            let whole = get_line_configuration(&cols, line_width - indent, indent, ragged)?;
            dump_lines(&mut out, &[whole]);
        }

        {
            let mut breaking = ConstrainedBreaking::new(Some(pscore))?;
            // C++ leaves the order of the two calls open; they do not depend on each other.
            let min = breaking.min_system_count(0, VPOS);
            let max = breaking.max_system_count(0, VPOS);
            let _ = writeln!(out, "systems {min} {max}");
            dump_lines(&mut out, &breaking.best_solution(0, VPOS)?);
            for count in 1..=4 {
                dump_lines(&mut out, &breaking.solve(0, VPOS, count)?);
                dump_details(&mut out, &breaking.line_details(0, VPOS, count)?);
            }
        }

        let breaks = pscore.get_break_indices()?;
        if breaks.len() >= 3 {
            let starts = [0, breaks[1 + r.below((breaks.len() - 2) as u32) as usize]];
            let mut breaking = ConstrainedBreaking::with_start(Some(pscore), &starts)?;
            for (start, end) in [(0, 1), (1, 2), (0, VPOS), (1, VPOS)] {
                let min = breaking.min_system_count(start, end);
                let max = breaking.max_system_count(start, end);
                let _ = writeln!(out, "part {start} {} systems {min} {max}", if end == VPOS { -1 } else { end as i64 });
                for count in 1..=3 {
                    dump_details(&mut out, &breaking.line_details(start, end, count)?);
                    dump_lines(&mut out, &breaking.solve(start, end, count)?);
                }
                dump_lines(&mut out, &breaking.best_solution(start, end)?);
            }
        }
        Ok(out)
    }

    /// Line forces, line configurations and the breaking itself agree bit
    /// for bit with upstream's simple-spacer.cc and constrained-breaking.cc
    /// (see `tests/cxx/breaking.cc`).
    #[test]
    fn agrees_with_upstream() {
        with_runtime(|| {
            check("breaking", include_str!("../../tests/cxx/breaking.expected"), |seed| match scenario(seed) {
                Ok(text) => text,
                Err(_) => panic!("scenario {seed}: {}", lilytub_scheme::report_error()),
            });
            Ok(())
        });
    }

    #[test]
    fn matrix_keeps_elements_when_resized() {
        let mut m: Matrix<i32> = Matrix::new();
        m.resize(2, 3, 0);
        for col in 0..3 {
            for row in 0..2 {
                *m.at_mut(row, col) = (10 * col + row) as i32;
            }
        }
        // More columns with the same number of rows: the data are extended.
        m.resize(2, 4, -1);
        assert_eq!((*m.at(1, 2), *m.at(0, 3), *m.at(1, 3)), (21, -1, -1));
        // Another number of rows: the common part is copied.
        m.resize(3, 2, -2);
        assert_eq!((*m.at(0, 0), *m.at(1, 1), *m.at(2, 0), *m.at(2, 1)), (0, 11, -2, -2));
        m.resize(1, 5, -3);
        assert_eq!((*m.at(0, 0), *m.at(0, 1), *m.at(0, 2), *m.at(0, 4)), (0, 10, -3, -3));
    }

    #[test]
    fn line_shapes_and_springs() {
        let below = LineShape::new(Interval::new(-2.0, 1.0), Interval::new(-1.0, 3.0));
        let mount = LineShape::new(Interval::new(-4.0, 2.0), Interval::new(-0.5, 0.5));
        // The mount rests where it comes closest: at the begin (1 + 4 > 3 + 0.5).
        let both = below.piggyback(mount, 0.25);
        assert_eq!((both.begin, both.rest), (Interval::new(-2.0, 7.25), Interval::new(-1.0, 5.75)));

        let line = LineDetails {
            shape: below,
            tallness: 4.0,
            space: 10.0,
            title_space: 6.0,
            refpoint_extent: Interval::new(-3.0, 0.0),
            ..LineDetails::default()
        };
        assert_eq!(line.full_height(), 5.0);
        let next = LineDetails { refpoint_extent: Interval::new(-1.0, 2.0), ..LineDetails::default() };
        assert_eq!(line.spring_length(&next), 10.0 - (4.0 - 3.0 - 2.0));
        let title = LineDetails { title: true, refpoint_extent: Interval::new(0.0, -8.0), ..LineDetails::default() };
        assert_eq!(line.spring_length(&title), 0.0);
        assert_eq!(min_permission(sym!("force"), sym!("allow")), sym!("allow"));
        assert_eq!(min_permission(sym!("allow"), sym!("force")), Value::NIL);
        assert_eq!(min_permission(sym!("allow"), Value::NIL), Value::NIL);
        assert_eq!(min_permission(Value::NIL, sym!("allow")), Value::NIL);
    }
}
