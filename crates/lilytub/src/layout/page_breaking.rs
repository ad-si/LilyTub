//! The base of the page breaking algorithms (lily/page-breaking.cc,
//! lily/include/page-breaking.hh).
//!
//! This is a utility class for page breaking algorithms.  Some of its
//! complexities were introduced in order to break the problem of page
//! breaking into simpler subproblems and to hide some of the bookkeeping
//! from the page breaking algorithms.
//!
//! COMPRESSED LINES
//! Several functions distribute systems across pages (the
//! `space_systems_XXX` and `pack_systems_XXX` functions).  So that not
//! each of them has to handle `\noPageBreak`, the list of systems is
//! "compressed" before doing any layout: any two systems separated by a
//! `\noPageBreak` are concatenated into a single system, and the systems
//! are "uncompressed" at the end.  `cached_line_details` are compressed.
//!
//! CHUNKS
//! The basic operation of a page breaking algorithm is to repeatedly
//! request some systems from the line breaker and place those systems on
//! some pages.  Even if an algorithm only cares about the number of
//! systems, there may be many ways to satisfy its request: with 2 scores
//! and a request for 10 systems, 5 systems from each score or 4 from the
//! first and 6 from the second.  This class takes care of finding these
//! configurations.  It divides the piece into "chunks" and sets up the
//! line breaker in such a way that the number of systems in each chunk
//! can be modified independently.  Chunks never cross score boundaries;
//! each title and markup is its own chunk.
//!
//! LINE_DIVISION
//! A `LineDivision` stores the exact way in which the total number of
//! systems is distributed among the chunks between some fixed starting
//! and ending point.  It should be discarded after a call to
//! `set_current_breakpoints`, since it refers to a subset of chunks which
//! might be different from the current one.
//!
//! HOW TO WRITE A PAGE BREAKING ALGORITHM
//! Request a particular number of systems with
//! `set_current_breakpoints (0, last_break_position (), system_count)`, or
//! let the line breaker choose the number with
//! `set_to_ideal_line_configuration (0, last_break_position ())`.  For
//! every i below `current_configuration_count ()`, see the line division
//! with `current_configuration (i)`, or try out page configurations with
//! one of the `space_systems_xxx` or `pack_systems_xxx` functions.  Having
//! picked a configuration, do
//! `break_into_pieces (0, last_break_position (), line_division)` and
//! return `make_pages (systems_per_page, systems ())`.
//!
//! `set_current_breakpoints` is EXPONENTIALLY SLOW unless it is given a
//! lower or an upper bound on the configurations it looks for.
//!
//! "BREAKS"
//! To run this machinery on a subset of the book, mark "breaks" in the
//! book (different from page breaks) by providing a `BreakPredicate` (and
//! a `ProbBreakPredicate`) to the constructor, and pass the starting and
//! ending breaks to `set_current_breakpoints`.  `PageTurnPageBreaking`
//! has a break everywhere that a page turn is allowed.

use std::cell::RefCell;

use lilytub_scheme::{R, Value, apply, error, number, sym};

use crate::cxx_sort;
use crate::grob::VPOS;
use crate::layout::constrained_breaking::{ConstrainedBreaking, LineDetails};
use crate::layout::page_layout_problem::{self, PageLayoutProblem, read_spacing_spec};
use crate::layout::page_spacing::{BAD_SPACING_PENALTY, PageSpacer, PageSpacing, TERRIBLE_SPACING_PENALTY, max, min};
use crate::layout::page_spacing_result::{PageSpacingResult, SYSTEM_COUNT_OK, SYSTEM_COUNT_TOO_FEW, SYSTEM_COUNT_TOO_MANY};
use crate::layout::prelude::*;
use crate::misc::contract;
use crate::paper_book::PaperBook;
use crate::paper_score::{PaperScore, as_paper_score};
use crate::prob::as_prob;
use crate::scm_var;
use crate::spring::to_double;
use crate::stencil::as_stencil;

/// Whether a column is a "break" (see the module documentation).
pub type BreakPredicate = fn(&'static Grob) -> R<bool>;
/// Whether a title or markup is a "break".
pub type ProbBreakPredicate = fn(&'static Prob) -> R<bool>;
/// The number of systems in each chunk between two breaks.
pub type LineDivision = Vec<usize>;

/// The virtual `Page_breaking::solve`: determines the page breaking, and
/// breaks scores into lines appropriately; returns the list of pages.
pub trait PageBreaker {
    fn solve(&mut self) -> R;
}

/// `System_spec`: either a paper score, or a markup or header (a prob);
/// neither only as a dummy value in case the book is empty.
#[derive(Clone, Copy)]
pub struct SystemSpec {
    pub pscore: Option<&'static PaperScore>,
    pub prob: Option<&'static Prob>,
}

/// `Break_position`: a break point in a page spacing problem.  If there
/// are N lines/systems, there are N+1 break positions around those lines.
#[derive(Clone, Copy)]
pub struct BreakPosition {
    /// Index into `system_specs`; `VPOS` represents the start of the book.
    pub system_spec_index: usize,
    /// If `system_spec_index` indexes a score, we start at this possible
    /// page break in the score.
    pub score_break: usize,
    /// If `system_spec_index` indexes a score, the broken column.
    pub col: Option<&'static Grob>,
    pub score_ender: bool,
    /// If non-zero, the (fixed, uncompressed) number of lines between this
    /// break position and the previous.
    pub forced_line_count: usize,
}

impl BreakPosition {
    pub fn new(s: usize, brk: usize, g: Option<&'static Grob>, end: bool) -> BreakPosition {
        BreakPosition { system_spec_index: s, score_break: brk, col: g, score_ender: end, forced_line_count: 0 }
    }

    /// `Break_position ()`: the start of the book.
    pub fn start_of_book() -> BreakPosition {
        BreakPosition::new(VPOS, VPOS, None, false)
    }

    /// `operator<`: lexicographic in (`system_spec_index`, `score_break`).
    /// Unlike `operator<=`, upstream does not guard the second case, so
    /// that everything else is also less than the start of the book.
    pub fn lt(&self, other: &BreakPosition) -> bool {
        (self.system_spec_index == VPOS && other.system_spec_index != VPOS)
            || (self.system_spec_index < other.system_spec_index)
            || (self.system_spec_index == other.system_spec_index && self.score_break < other.score_break)
    }

    /// `operator<=`.
    pub fn le(&self, other: &BreakPosition) -> bool {
        (self.system_spec_index == VPOS)
            || (self.system_spec_index < other.system_spec_index && other.system_spec_index != VPOS)
            || (self.system_spec_index == other.system_spec_index && self.score_break <= other.score_break)
    }
}

/// `from_scm (x, fallback)` for an `int`: an exact integer in range.
pub(crate) fn int_or(v: Option<Value>, fallback: i32) -> i32 {
    v.and_then(Value::as_fixnum).and_then(|n| i32::try_from(n).ok()).unwrap_or(fallback)
}

/// `from_scm<vsize>`: an exact non-negative integer; anything else is an
/// error.
pub(crate) fn to_vsize(v: Value) -> R<usize> {
    match v.as_fixnum() {
        Some(n) if n >= 0 => Ok(n as usize),
        Some(_) => error::out_of_range("scm_to_size_t", 1, v),
        None => error::wrong_type("scm_to_size_t", 1, v),
    }
}

/// For each forbidden page break, merges the systems around it into one
/// system.
fn compress_lines(orig: &[LineDetails]) -> Vec<LineDetails> {
    let mut ret: Vec<LineDetails> = Vec::new();

    for line in orig {
        if let Some(old) = ret.last_mut().filter(|old| !old.page_permission.is_symbol()) {
            let mut compressed = line.clone();
            // We must account for the padding between the lines that we
            // are compressing.  The padding values come from "old," which
            // is the upper system here.  Note the meaning of
            // tight-spacing: if a system has tight-spacing, then the
            // padding _before_ it is ignored.
            let mut padding = 0.0;
            if !line.tight_spacing {
                padding = if line.title { old.title_padding } else { old.padding };
            }

            // FIXME upstream: double check these.  Doesn't
            // foo.piggyback (bar) mean that foo goes on top?
            compressed.shape = old.shape.piggyback(line.shape, padding);
            *compressed.refpoint_extent.at_mut(UP) = old.refpoint_extent.at(UP);
            *compressed.refpoint_extent.at_mut(DOWN) += compressed.shape.rest.at(UP) - old.shape.rest.at(UP);
            compressed.space += old.space;
            compressed.inverse_hooke += old.inverse_hooke;

            compressed.compressed_lines_count = old.compressed_lines_count + 1;
            compressed.compressed_nontitle_lines_count = old.compressed_nontitle_lines_count + (if compressed.title { 0 } else { 1 });

            // compressed.title is true if and only if the first of its
            // compressed lines was a title.
            compressed.title = old.title;

            // Adds the footnotes of one line to the footnotes of another.
            compressed.footnote_heights.splice(0..0, old.footnote_heights.iter().copied());
            compressed.in_note_heights.splice(0..0, old.in_note_heights.iter().copied());

            *old = compressed;
        } else {
            ret.push(line.clone());
        }
    }
    ret
}

/// Translates the number of systems per page into something meaningful
/// for the uncompressed lines.
fn uncompress_solution(systems_per_page: &[usize], compressed: &[LineDetails]) -> Vec<usize> {
    let mut ret = Vec::new();
    let mut start_sys = 0;

    for &count in systems_per_page {
        let mut compressed_count = 0;
        for line in &compressed[start_sys..start_sys + count] {
            compressed_count += line.compressed_lines_count - 1;
        }

        ret.push(count.wrapping_add(compressed_count as usize));
        start_sys += count;
    }
    ret
}

/// `Page_breaking`: a page breaking problem.  The algorithms
/// (`OptimalPageBreaking` etc.) represent different strategies.
pub struct PageBreaking {
    // FIXME upstream: this naming sounds weird, shouldn't this be
    // paper_book_?
    pub(crate) book: &'static PaperBook,
    pub(crate) system_specs: Vec<SystemSpec>,

    breaks: Vec<BreakPosition>,
    chunks: Vec<BreakPosition>,
    /// One line breaker for each system spec; none for a prob, where
    /// upstream has a `Constrained_breaking` without a paper score.
    line_breaking: Vec<Option<ConstrainedBreaking>>,
    ragged: bool,
    ragged_last: bool,
    systems_per_page: i32,
    max_systems_per_page: i32,
    min_systems_per_page: i32,
    system_count: usize,
    footnote_separator_stencil_height: f64,
    footnote_padding: f64,
    in_note_padding: f64,
    in_note_system_padding: f64,
    footnote_number_raise: f64,
    footnote_footer_padding: f64,
    orphan_penalty: i32,

    current_configurations: Vec<LineDivision>,
    current_chunks: Vec<BreakPosition>,
    current_start_breakpoint: usize,
    current_end_breakpoint: usize,

    cached_configuration_index: usize,
    cached_line_details: Vec<LineDetails>,
    uncompressed_line_details: Vec<LineDetails>,

    paper_height: f64,
    page_height_cache: RefCell<Vec<f64>>,
    last_page_height_cache: RefCell<Vec<f64>>,
}

// For Page_breaking, the start index (when we are dealing with the stuff
// between a pair of breakpoints) refers to the `breaks` index of the end
// of the previous page.  So the system index of the start of the current
// page could either be the same as the end of the previous page or one
// more than it.

impl PageBreaking {
    /// `Page_breaking (Paper_book *pb, Break_predicate, Prob_break_predicate)`.
    pub fn new(pb: &'static PaperBook, is_break: Option<BreakPredicate>, prob_break: Option<ProbBreakPredicate>) -> R<PageBreaking> {
        let paper = pb.paper();
        let var = |name: &str| paper.c_variable(name).unwrap_or(Value::UNDEFINED);
        let paper_height = to_real(var("paper-height"), 1.0);
        let ragged = to_bool(var("ragged-bottom"));
        let ragged_last = to_bool(var("ragged-last-bottom"));
        let systems_per_page = int_or(paper.c_variable("systems-per-page"), 0).max(0);
        let mut max_systems_per_page = int_or(paper.c_variable("max-systems-per-page"), 0).max(0);
        let mut min_systems_per_page = int_or(paper.c_variable("min-systems-per-page"), 0).max(0);
        let orphan_penalty = int_or(paper.c_variable("orphan-penalty"), 100000);

        let footnote_separator = page_layout_problem::get_footnote_separator_stencil(paper)?;

        let footnote_separator_stencil_height = if !footnote_separator.is_empty() {
            let separator_extent = footnote_separator.extent(Axis::Y);
            separator_extent.length()
        } else {
            0.0
        };

        let footnote_padding = to_real(var("footnote-padding"), 0.0);
        let in_note_padding = to_real(var("in-note-padding"), 0.0);
        let in_note_system_padding = to_real(var("in-note-system-padding"), 0.0);
        let footnote_footer_padding = to_real(var("footnote-footer-padding"), 0.0);

        let footnote_number_raise = to_real(var("footnote-number-raise"), 0.0);

        if systems_per_page != 0 && (max_systems_per_page != 0 || min_systems_per_page != 0) {
            warn::warning("ignoring min-systems-per-page and max-systems-per-page because systems-per-page was set", "");
            min_systems_per_page = 0;
            max_systems_per_page = 0;
        }
        if max_systems_per_page != 0 && min_systems_per_page > max_systems_per_page {
            warn::warning("min-systems-per-page is larger than max-systems-per-page, ignoring both values", "");
            min_systems_per_page = 0;
            max_systems_per_page = 0;
        }

        let mut me = PageBreaking {
            book: pb,
            system_specs: Vec::new(),
            breaks: Vec::new(),
            chunks: Vec::new(),
            line_breaking: Vec::new(),
            ragged,
            ragged_last,
            systems_per_page,
            max_systems_per_page,
            min_systems_per_page,
            system_count: 0,
            footnote_separator_stencil_height,
            footnote_padding,
            in_note_padding,
            in_note_system_padding,
            footnote_number_raise,
            footnote_footer_padding,
            orphan_penalty,
            current_configurations: Vec::new(),
            current_chunks: Vec::new(),
            // Upstream leaves these three uninitialized until
            // set_current_breakpoints or set_to_ideal_line_configuration
            // is called.
            current_start_breakpoint: 0,
            current_end_breakpoint: 0,
            cached_configuration_index: VPOS,
            cached_line_details: Vec::new(),
            uncompressed_line_details: Vec::new(),
            paper_height,
            page_height_cache: RefCell::new(Vec::new()),
            last_page_height_cache: RefCell::new(Vec::new()),
        };
        me.create_system_list()?;
        me.find_chunks_and_breaks(is_break, prob_break)?;
        Ok(me)
    }

    /// Turns a break index into the system index that starts the next
    /// page.
    pub(crate) fn next_system(&self, break_pos: &BreakPosition) -> usize {
        let sys = break_pos.system_spec_index;

        if sys == VPOS {
            // Beginning of the book.
            return 0;
        }
        if self.system_specs[sys].pscore.is_some() && !break_pos.score_ender {
            // The score overflows the previous page.
            return sys;
        }
        // This page starts with a new System_spec.
        sys + 1
    }

    pub fn ragged(&self) -> bool {
        self.ragged
    }

    pub fn ragged_last(&self) -> bool {
        self.ragged_last
    }

    pub fn systems_per_page(&self) -> i32 {
        self.systems_per_page
    }

    pub fn max_systems_per_page(&self) -> i32 {
        if self.systems_per_page != 0 {
            return self.systems_per_page;
        }
        self.max_systems_per_page
    }

    pub fn min_systems_per_page(&self) -> i32 {
        if self.systems_per_page != 0 {
            return self.systems_per_page;
        }
        self.min_systems_per_page
    }

    /// The number of (non-title) systems of the current configurations.
    pub fn system_count(&self) -> usize {
        self.system_count
    }

    pub fn footnote_separator_stencil_height(&self) -> f64 {
        self.footnote_separator_stencil_height
    }

    pub fn in_note_system_padding(&self) -> f64 {
        self.in_note_system_padding
    }

    pub fn footnote_padding(&self) -> f64 {
        self.footnote_padding
    }

    pub fn in_note_padding(&self) -> f64 {
        self.in_note_padding
    }

    pub fn footnote_footer_padding(&self) -> f64 {
        self.footnote_footer_padding
    }

    pub fn footnote_number_raise(&self) -> f64 {
        self.footnote_number_raise
    }

    pub fn too_many_lines(&self, line_count: i32) -> bool {
        self.max_systems_per_page() > 0 && line_count > self.max_systems_per_page()
    }

    pub fn too_few_lines(&self, line_count: i32) -> bool {
        line_count < self.min_systems_per_page()
    }

    pub fn line_count_penalty(&self, line_count: i32) -> f64 {
        if self.too_many_lines(line_count) {
            return f64::from(line_count - self.max_systems_per_page()) * TERRIBLE_SPACING_PENALTY;
        }
        if self.too_few_lines(line_count) {
            return f64::from(self.min_systems_per_page() - line_count) * TERRIBLE_SPACING_PENALTY;
        }

        0.0
    }

    pub fn line_count_status(&self, line_count: i32) -> i32 {
        if self.too_many_lines(line_count) {
            return SYSTEM_COUNT_TOO_MANY;
        }
        if self.too_few_lines(line_count) {
            return SYSTEM_COUNT_TOO_FEW;
        }

        SYSTEM_COUNT_OK
    }

    /// Translates indices into `breaks` into start-end parameters for the
    /// line breaker.
    fn line_breaker_args(&self, sys: usize, start: &BreakPosition, end: &BreakPosition) -> (usize, usize) {
        assert!(self.system_specs[sys].pscore.is_some(), "Page_breaking::line_breaker_args: not a score");
        assert!(
            self.next_system(start) <= sys && sys <= end.system_spec_index,
            "Page_breaking::line_breaker_args: the score is outside of the chunk"
        );

        let line_breaker_start = if start.system_spec_index == sys { start.score_break } else { 0 };
        let line_breaker_end = if end.system_spec_index == sys { end.score_break } else { VPOS };
        (line_breaker_start, line_breaker_end)
    }

    /// The line breaker of the score at `sys`.
    fn line_breaker(&mut self, sys: usize) -> &mut ConstrainedBreaking {
        self.line_breaking[sys].as_mut().expect("Page_breaking: a line breaker without a paper score")
    }

    /// Breaks the scores between the two breaks into lines according to
    /// the line division.
    pub(crate) fn break_into_pieces(&mut self, start_break: usize, end_break: usize, div: &[usize]) -> R<()> {
        let chunks = self.chunk_list(start_break, end_break);
        let mut ignore_div = false;
        if chunks.len() != div.len() + 1 {
            warn::programming_error("did not find a valid page breaking configuration", "");
            ignore_div = true;
        }

        for i in 0..chunks.len().saturating_sub(1) {
            let sys = self.next_system(&chunks[i]);
            if let Some(pscore) = self.system_specs[sys].pscore {
                let (start, end) = self.line_breaker_args(sys, &chunks[i], &chunks[i + 1]);

                let pos = if ignore_div {
                    self.line_breaker(sys).best_solution(start, end)?
                } else {
                    self.line_breaker(sys).solve(start, end, div[i])?
                };
                pscore.root_system().break_into_pieces(&pos)?;
            }
        }
        Ok(())
    }

    /// The list of all systems (grobs) and titles (probs) of the book.
    pub(crate) fn systems(&self) -> R {
        let mut ret: Vec<Value> = Vec::new();
        for spec in &self.system_specs {
            if let Some(pscore) = spec.pscore {
                pscore.root_system().do_break_substitution_and_fixup_refpoints()?;
                let lines = pscore.root_system().get_broken_system_grobs();
                ret.extend(lines.iter());
            } else if let Some(pb) = spec.prob {
                ret.push(pb.value());
            }
        }
        Ok(Value::list(&ret))
    }

    /// The total height of the paper, including margins and space for the
    /// header/footer.  This is an upper bound on `page_height`, and it
    /// doesn't depend on the current page.
    pub fn paper_height(&self) -> f64 {
        self.paper_height
    }

    /// The printable height of a page.
    pub fn page_height(&self, page_num: i32, last: bool) -> R<f64> {
        // The caches allow us to store the page heights for any
        // non-negative page numbers.  We use a negative value in the cache
        // to signal that that position has not yet been initialized.  This
        // means that we won't cache properly if page_num is negative or if
        // calc_height returns a negative number.  But that's likely to be
        // rare, so it shouldn't affect performance.
        let cache = if last { &self.last_page_height_cache } else { &self.page_height_cache };
        if page_num >= 0
            && let Some(&height) = cache.borrow().get(page_num as usize)
            && height >= 0.0
        {
            return Ok(height);
        }

        let page = apply(scm_var!("lily page", "make-page"), &[self.book.value(), Value::int(i64::from(page_num)), Value::bool(last)])?;
        let height_scm = apply(scm_var!("lily page", "calc-printable-height"), &[page])?;
        let height = to_double(height_scm)?;

        if page_num >= 0 {
            let mut cache = cache.borrow_mut();
            if cache.len() <= page_num as usize {
                cache.resize(page_num as usize + 1, -1.0);
            }
            cache[page_num as usize] = height;
        }
        Ok(height)
    }

    /// The property of the column, title or markup at a break; `'()` for
    /// the start of the book.
    pub(crate) fn breakpoint_property(&self, breakpoint: usize, name: &str) -> R {
        let pos = &self.breaks[breakpoint];

        if pos.system_spec_index == VPOS {
            return Ok(Value::NIL);
        }
        let spec = &self.system_specs[pos.system_spec_index];
        if spec.pscore.is_some() {
            return match pos.col {
                Some(col) => col.get_property(intern(name)),
                None => error::misc("Page_breaking::breakpoint_property", "a break in a score without a column", &[]),
            };
        }
        match spec.prob {
            Some(prob) => Ok(prob.get_property(intern(name))),
            None => error::misc("Page_breaking::breakpoint_property", "a break in an empty book", &[]),
        }
    }

    /// Returns a page (a prob) encompassing the given systems.
    fn draw_page(&self, systems: Value, page_num: i32, last: bool, last_page_force: &mut f64) -> R {
        // Create the page.
        let page = apply(scm_var!("lily page", "make-page"), &[self.book.value(), Value::int(i64::from(page_num)), Value::bool(last)])?;

        // Run page layout.
        let rag = self.ragged() || (last && self.ragged_last());
        let mut layout = PageLayoutProblem::new(Some(self.book), page, systems)?;
        let config = if !systems.is_pair() {
            Value::NIL
        } else if rag && !self.ragged() {
            // If we're ragged-last but not ragged, make the last page have
            // the same force as the previous page.
            layout.fixed_force_solution(*last_page_force)?
        } else {
            layout.solution(rag)?
        };

        if (self.ragged() && layout.force() < 0.0) || layout.force().is_infinite() {
            warn::warning(&format!("page {page_num} has been compressed"), "");
        } else {
            *last_page_force = layout.force();
        }

        // Create a stencil for each system.
        let mut paper_systems: Vec<Value> = Vec::new();
        for s in systems.iter() {
            let mut paper_system = s;
            if let Some(g) = Grob::unsmob(s) {
                let Some(sys) = g.as_system() else {
                    return error::misc("Page_breaking::draw_page", "a line that is a grob, but not a System: ~S", &[s]);
                };
                paper_system = sys.get_paper_system()?;
            }

            paper_systems.push(paper_system);
        }

        let Some(p) = as_prob(page) else {
            return error::misc("Page_breaking::draw_page", "make-page did not return a page: ~S", &[page]);
        };
        p.set_property(sym!("lines"), Value::list(&paper_systems));
        p.set_property(sym!("configuration"), config);

        let foot = as_stencil(p.get_property(sym!("foot-stencil"))).copied().unwrap_or_default();

        let footnotes = page_layout_problem::get_footnotes_from_lines(systems)?;

        let foot = page_layout_problem::add_footnotes_to_footer(footnotes, foot, self.book)?;

        p.set_property(sym!("foot-stencil"), foot.to_value());

        Ok(page)
    }

    /// Lays out the systems on pages, `lines_per_page[i]` of them on page
    /// i; returns the list of pages.
    pub(crate) fn make_pages(&self, lines_per_page: &[usize], mut systems: Value) -> R {
        if systems.is_nil() {
            return Ok(Value::NIL);
        }

        let top_paper = self.book.top_paper();
        let paper = self.book.paper();

        // Note that the order in which pages are iterated matters for
        // building this table.  For a label straddling at a page break, we
        // want to choose the last occurrence.
        let mut label_page_table = top_paper.c_variable("label-page-table").unwrap_or(Value::NIL);

        // New tables for absolute page numbers and page appearance strings.
        let mut label_absolute_page_table = top_paper.c_variable("label-absolute-page-table").unwrap_or(Value::NIL);

        let mut label_page_string_table = top_paper.c_variable("label-page-string-table").unwrap_or(Value::NIL);

        // Track the absolute page counter across all bookparts.
        let mut absolute_page_counter: i32 = match top_paper.c_variable("absolute-page-counter") {
            None => 0,
            Some(v) => match v.as_fixnum().and_then(|n| i32::try_from(n).ok()) {
                Some(n) => n,
                None => return error::wrong_type("scm_to_int", 1, v),
            },
        };

        let first_page_number = int_or(paper.c_variable("first-page-number"), 1);
        let mut ret: Vec<Value> = Vec::new();
        let reset_footnotes_on_new_page = to_bool(top_paper.c_variable("reset-footnotes-on-new-page").unwrap_or(Value::UNDEFINED));

        // Note that we lay out the staves and find the configurations, but
        // we do not draw anything in this function.  It is important that
        // all staves are laid out vertically before any are drawn; some
        // grobs (like tuplet brackets) look at their neighbours while
        // drawing themselves.  If this happens before the neighbouring
        // staves have been laid out, bad side-effects could happen (in
        // particular, Align_interface::align_to_ideal_distances might be
        // called).
        let mut footnote_count: usize = 0;
        let mut last_page_force = 0.0;

        let page_count = lines_per_page.len();

        for (i, &line_count) in lines_per_page.iter().enumerate() {
            let page_num = first_page_number.wrapping_add(i as i32);
            let bookpart_last_page = i == page_count - 1;
            // scm_list_head and, below, scm_list_tail
            let mut page_lines: Vec<Value> = Vec::with_capacity(line_count);
            let mut rest = systems;
            for _ in 0..line_count {
                let Some(pair) = rest.as_pair() else { return error::wrong_type("list-head", 1, systems) };
                page_lines.push(pair.car());
                rest = pair.cdr();
            }
            let lines = Value::list(&page_lines);

            let mut rank_on_page = 0;
            for line in &page_lines {
                if let Some(sys) = System::unsmob(*line) {
                    sys.set_property(sym!("rank-on-page"), Value::int(rank_on_page))?;
                    sys.set_property(sym!("page-number"), Value::int(i64::from(page_num)))?;
                    rank_on_page += 1;
                }
            }

            let fn_lines = page_layout_problem::get_footnote_count(lines)?;
            page_layout_problem::add_footnotes_to_lines(lines, if reset_footnotes_on_new_page { 0 } else { footnote_count }, self.book)?;

            let page = self.draw_page(lines, page_num, bookpart_last_page, &mut last_page_force)?;

            // Collect labels.
            let page_num_scm = Value::int(i64::from(page_num));
            // Increment for each page across all bookparts.
            absolute_page_counter += 1;
            // PDF page number.
            let absolute_page_num_scm = Value::int(i64::from(absolute_page_counter));

            // Format the page number using the bookpart's page-number-type.
            let page_number_type = paper.c_variable("page-number-type").unwrap_or(Value::UNDEFINED);
            let number_format = lily!("number-format");
            let page_string = apply(number_format, &[page_number_type, page_num_scm])?;

            // Iterate over lines backwards so that labels come out in the
            // same order as the lines.  This matters for PDF bookmarks.
            for line in page_lines.iter().rev() {
                let mut labels = Value::NIL;
                if let Some(sys) = System::unsmob(*line) {
                    labels = sys.get_property(sym!("labels"))?;
                } else if let Some(prob) = as_prob(*line) {
                    labels = prob.get_property(sym!("labels"));
                }

                // The list of labels is in reverse order.  By aconsing
                // elements one by one onto label_page_table, we get them in
                // forward order.
                for label in labels.iter() {
                    label_page_table = Value::cons(Value::cons(label, page_num_scm), label_page_table);
                    label_absolute_page_table = Value::cons(Value::cons(label, absolute_page_num_scm), label_absolute_page_table);
                    label_page_string_table = Value::cons(Value::cons(label, page_string), label_page_string_table);
                }
            }

            ret.push(page);

            footnote_count += fn_lines;
            systems = rest;
        }

        top_paper.set_variable(sym!("label-page-table"), label_page_table);
        top_paper.set_variable(sym!("label-absolute-page-table"), label_absolute_page_table);
        top_paper.set_variable(sym!("label-page-string-table"), label_page_string_table);
        top_paper.set_variable(sym!("absolute-page-counter"), Value::int(i64::from(absolute_page_counter)));
        Ok(Value::list(&ret))
    }

    fn create_system_list(&mut self) -> R<()> {
        let specs = self.book.get_system_specs()?;
        for s in specs.iter() {
            if let Some(ps) = as_paper_score(s) {
                self.system_specs.push(SystemSpec { pscore: Some(ps), prob: None });
            } else {
                let Some(pb) = as_prob(s) else {
                    return error::misc("Page_breaking::create_system_list", "neither a paper score nor a paper system: ~S", &[s]);
                };

                self.system_specs.push(SystemSpec { pscore: None, prob: Some(pb) });
            }
        }
        if self.system_specs.is_empty() {
            self.system_specs.push(SystemSpec { pscore: None, prob: None });
        }
        Ok(())
    }

    /// The page-turn page breaker needs to have a line breaker between any
    /// two columns with non-NULL page-turn-permission.
    ///
    /// The optimal breaker needs to have a line breaker between any two
    /// columns with page-break-permission = 'force.
    ///
    /// By using a grob predicate, we can accommodate both of these uses.
    ///
    /// `is_break` indicates if the column is an allowed page turn.
    fn find_chunks_and_breaks(&mut self, is_break: Option<BreakPredicate>, prob_is_break: Option<ProbBreakPredicate>) -> R<()> {
        let force_sym = sym!("force");

        self.chunks.push(BreakPosition::start_of_book());
        self.breaks.push(BreakPosition::start_of_book());

        for i in 0..self.system_specs.len() {
            if let Some(pscore) = self.system_specs[i].pscore {
                let cols = pscore.root_system().used_columns()?;
                let mut forced_line_break_cols: Vec<Option<PaperColumn>> = Vec::new();

                let system_count = pscore.layout().c_variable("system-count").unwrap_or(Value::UNDEFINED);
                if number::is_number(system_count) {
                    // With system-count given, the line configuration for
                    // this score is fixed.  We need to ensure that chunk
                    // boundaries only occur at line breaks.
                    let mut breaking = ConstrainedBreaking::new(Some(pscore))?;
                    let details = breaking.line_details(0, VPOS, to_vsize(system_count)?)?;

                    for d in &details {
                        forced_line_break_cols.push(d.last_column);
                    }
                }

                let mut last_forced_line_break_idx = 0;
                let mut forced_line_break_idx = 0;
                let mut line_breaker_columns: Vec<usize> = vec![0];

                for (j, col) in cols.iter().enumerate() {
                    if !forced_line_break_cols.is_empty() {
                        if forced_line_break_idx >= forced_line_break_cols.len()
                            || forced_line_break_cols[forced_line_break_idx] != Some(*col)
                        {
                            continue;
                        } else {
                            forced_line_break_idx += 1;
                        }
                    }

                    let last = j == cols.len() - 1;
                    let break_point = match is_break {
                        Some(is_break) if j > 0 => is_break(col.grob())?,
                        _ => false,
                    };
                    let chunk_end = col.get_property(sym!("page-break-permission"))? == force_sym;
                    let mut cur_pos = BreakPosition::new(i, line_breaker_columns.len(), Some(col.grob()), last);

                    // NOTE: even in the breaks list, forced_line_count
                    // refers to the number of lines between a break
                    // position and the start of that /chunk/.  This is
                    // needed for system_count_bounds to work correctly,
                    // since it mixes break positions from breaks and
                    // chunks.
                    if number::is_number(system_count) {
                        cur_pos.forced_line_count = forced_line_break_idx - last_forced_line_break_idx;
                    }

                    if break_point || (i == self.system_specs.len() - 1 && last) {
                        self.breaks.push(cur_pos);
                    }
                    if chunk_end || last {
                        self.chunks.push(cur_pos);
                        last_forced_line_break_idx = forced_line_break_idx;
                    }

                    if (break_point || chunk_end) && !last {
                        line_breaker_columns.push(j);
                    }
                }
                self.line_breaking.push(Some(ConstrainedBreaking::with_start(Some(pscore), &line_breaker_columns)?));
            } else if let Some(prob) = self.system_specs[i].prob {
                let break_point = match prob_is_break {
                    Some(prob_is_break) => prob_is_break(prob)?,
                    None => false,
                };
                if break_point || i == self.system_specs.len() - 1 {
                    self.breaks.push(BreakPosition::new(i, VPOS, None, false));
                }

                self.chunks.push(BreakPosition::new(i, VPOS, None, false));

                // FIXME upstream: shouldn't we push a Null_breaker or
                // similar dummy class?
                self.line_breaking.push(None);
            }
        }
        Ok(())
    }

    fn chunk_list(&self, start_index: usize, end_index: usize) -> Vec<BreakPosition> {
        let start = self.breaks[start_index];
        let end = self.breaks[end_index];

        // TODO upstream: could use binary search.
        let mut i = 0;
        while i < self.chunks.len() && self.chunks[i].le(&start) {
            i += 1;
        }

        let mut ret = vec![start];
        while i < self.chunks.len() && self.chunks[i].lt(&end) {
            ret.push(self.chunks[i]);
            i += 1;
        }
        ret.push(end);
        ret
    }

    /// The minimum number of _non-title_ lines.
    pub(crate) fn min_system_count(&mut self, start: usize, end: usize) -> R<usize> {
        let chunks = self.chunk_list(start, end);
        let div = self.system_count_bounds(&chunks, true)?;
        let mut ret: usize = 0;

        for count in div {
            ret = ret.wrapping_add(count);
        }
        Ok(ret)
    }

    /// The maximum number of _non-title_ lines.
    pub(crate) fn max_system_count(&mut self, start: usize, end: usize) -> R<usize> {
        let chunks = self.chunk_list(start, end);
        let div = self.system_count_bounds(&chunks, false)?;
        let mut ret: usize = 0;

        for count in div {
            ret = ret.wrapping_add(count);
        }
        Ok(ret)
    }

    /// The numbers returned by this function represent either the maximum
    /// or minimum number of _non-title_ lines per chunk.
    fn system_count_bounds(&mut self, chunks: &[BreakPosition], min: bool) -> R<LineDivision> {
        assert!(chunks.len() >= 2, "Page_breaking::system_count_bounds: no chunk");

        let mut ret: LineDivision = vec![0; chunks.len() - 1];

        for i in 0..chunks.len() - 1 {
            let sys = self.next_system(&chunks[i]);

            if chunks[i + 1].forced_line_count != 0 {
                ret[i] = chunks[i + 1].forced_line_count;
            } else if self.system_specs[sys].pscore.is_some() {
                let (start, end) = self.line_breaker_args(sys, &chunks[i], &chunks[i + 1]);
                ret[i] = if min {
                    self.line_breaker(sys).min_system_count(start, end)
                } else {
                    self.line_breaker(sys).max_system_count(start, end)
                };
            }
        }

        Ok(ret)
    }

    /// Finds the configurations with `system_count` systems between the
    /// two breaks; an empty bound stands for the minimum or maximum the
    /// line breaker allows.
    pub(crate) fn set_current_breakpoints(
        &mut self,
        start: usize,
        end: usize,
        system_count: usize,
        mut lower_bound: LineDivision,
        mut upper_bound: LineDivision,
    ) -> R<()> {
        self.system_count = system_count;
        self.current_chunks = self.chunk_list(start, end);
        self.current_start_breakpoint = start;
        self.current_end_breakpoint = end;
        self.clear_line_details_cache();

        let chunks = self.current_chunks.clone();
        if lower_bound.is_empty() {
            lower_bound = self.system_count_bounds(&chunks, true)?;
        }
        if upper_bound.is_empty() {
            upper_bound = self.system_count_bounds(&chunks, false)?;
        }

        assert!(lower_bound.len() == self.current_chunks.len() - 1, "Page_breaking::set_current_breakpoints: wrong lower bound");
        assert!(upper_bound.len() == self.current_chunks.len() - 1, "Page_breaking::set_current_breakpoints: wrong upper bound");

        let mut work_in_progress = LineDivision::new();
        self.current_configurations.clear();
        self.line_divisions_rec(system_count, &lower_bound, &upper_bound, &mut work_in_progress);

        // We only consider a constant number of configurations.
        // Otherwise, this becomes slow when there are many small scores.
        // The constant 5 is somewhat arbitrary.
        if self.current_configurations.len() > 5 {
            let mut dems_and_indices: Vec<(f64, usize)> = Vec::new();

            for i in 0..self.current_configurations.len() {
                self.cache_line_details(i)?;
                let mut dem = 0.0;
                for line in &self.cached_line_details {
                    dem += contract(line.force, line.force, line.break_penalty);
                }

                dems_and_indices.push((dem, i));
            }
            // `std::pair::operator<`: `a.first < b.first || (!(b.first <
            // a.first) && a.second < b.second)`, NaN included.
            cxx_sort::sort_by_less(&mut dems_and_indices, |a, b| {
                a.0 < b.0 || (b.0.partial_cmp(&a.0) != Some(std::cmp::Ordering::Less) && a.1 < b.1)
            });

            let mut best_5_configurations = Vec::new();
            for &(_, index) in dems_and_indices.iter().take(5) {
                best_5_configurations.push(self.current_configurations[index].clone());
            }

            self.clear_line_details_cache();
            self.current_configurations = best_5_configurations;
        }
        Ok(())
    }

    /// Makes the configuration the line breaker prefers the only current
    /// one.
    pub(crate) fn set_to_ideal_line_configuration(&mut self, start: usize, end: usize) -> R<()> {
        self.current_chunks = self.chunk_list(start, end);
        self.current_start_breakpoint = start;
        self.current_end_breakpoint = end;
        self.clear_line_details_cache();
        self.system_count = 0;

        let mut div = LineDivision::new();
        for i in 0..self.current_chunks.len().saturating_sub(1) {
            let sys = self.next_system(&self.current_chunks[i]);

            let count = if self.current_chunks[i + 1].forced_line_count != 0 {
                self.current_chunks[i + 1].forced_line_count
            } else if self.system_specs[sys].pscore.is_some() {
                let (start, end) = self.line_breaker_args(sys, &self.current_chunks[i], &self.current_chunks[i + 1]);
                self.line_breaker(sys).best_solution(start, end)?.len()
            } else {
                0
            };
            div.push(count);

            self.system_count += count;
        }
        self.current_configurations.clear();
        self.current_configurations.push(div);
        Ok(())
    }

    pub(crate) fn current_configuration_count(&self) -> usize {
        self.current_configurations.len()
    }

    fn cache_line_details(&mut self, configuration_index: usize) -> R<()> {
        if self.cached_configuration_index != configuration_index {
            self.cached_configuration_index = configuration_index;

            let div = self.current_configuration(configuration_index);
            self.uncompressed_line_details.clear();
            for i in 0..self.current_chunks.len().saturating_sub(1) {
                let sys = self.next_system(&self.current_chunks[i]);
                if self.system_specs[sys].pscore.is_some() {
                    let (start, end) = self.line_breaker_args(sys, &self.current_chunks[i], &self.current_chunks[i + 1]);

                    let details = self.line_breaker(sys).line_details(start, end, div[i])?;
                    self.uncompressed_line_details.extend(details);
                } else {
                    assert!(div[i] == 0, "Page_breaking::cache_line_details: a title with lines");
                    self.uncompressed_line_details.push(match self.system_specs[sys].prob {
                        Some(prob) => LineDetails::from_prob(prob, self.book.paper())?,
                        None => LineDetails::default(),
                    });
                }
            }
            self.cached_line_details = compress_lines(&self.uncompressed_line_details);
            self.calc_line_heights();
        }
        Ok(())
    }

    fn clear_line_details_cache(&mut self) {
        self.cached_configuration_index = VPOS;
        self.cached_line_details.clear();
        self.uncompressed_line_details.clear();
    }

    fn line_divisions_rec(&mut self, system_count: usize, min_sys: &[usize], max_sys: &[usize], cur_division: &mut LineDivision) {
        let my_index = cur_division.len();
        let mut others_min: usize = 0;
        let mut others_max: usize = 0;

        for i in my_index + 1..min_sys.len() {
            others_min = others_min.wrapping_add(min_sys[i]);
            others_max = others_max.wrapping_add(max_sys[i]);
        }
        others_max = others_max.min(system_count);
        let real_min = min_sys[my_index].max(system_count - others_max);

        if system_count < others_min {
            // This should never happen within a recursive call.  If it
            // happens at all, it means that we were called with an
            // unsolvable problem and we should return an empty result.
            assert!(my_index == 0, "Page_breaking::line_divisions_rec: unsolvable within a recursive call");
            return;
        }

        let real_max = max_sys[my_index].min(system_count - others_min);

        if real_min > real_max {
            // As above.
            assert!(my_index == 0, "Page_breaking::line_divisions_rec: unsolvable within a recursive call");
            return;
        }

        for i in real_min..=real_max {
            cur_division.push(i);
            if my_index == min_sys.len() - 1 {
                self.current_configurations.push(cur_division.clone());
            } else {
                self.line_divisions_rec(system_count - i, min_sys, max_sys, cur_division);
            }
            cur_division.pop();
        }
    }

    fn calc_line_heights(&mut self) {
        let mut prev_hanging = 0.0;
        let mut prev_hanging_begin = 0.0;
        let mut prev_hanging_rest = 0.0;

        // refpoint_hanging is the y coordinate of the origin of this
        // system.  It may not be the same as refpoint_extent[UP], which is
        // the refpoint of the first spaceable staff in this system.
        let mut prev_refpoint_hanging = 0.0;
        for i in 0..self.cached_line_details.len() {
            let cur = &self.cached_line_details[i];
            let shape = cur.shape;
            let a = shape.begin.at(UP);
            let b = shape.rest.at(UP);
            let title = cur.title;
            let mut refpoint_hanging = max(prev_hanging_begin + a, prev_hanging_rest + b);

            if i > 0 {
                let mut padding = 0.0;
                let prev = &self.cached_line_details[i - 1];
                if !cur.tight_spacing {
                    padding = if title { prev.title_padding } else { prev.padding };
                }
                let min_dist = if title { prev.title_min_distance } else { prev.min_distance };
                refpoint_hanging = max(
                    refpoint_hanging + padding,
                    prev_refpoint_hanging - prev.refpoint_extent.at(DOWN) + cur.refpoint_extent.at(UP) + min_dist,
                );
            }

            let hanging_begin = refpoint_hanging - shape.begin.at(DOWN);
            let hanging_rest = refpoint_hanging - shape.rest.at(DOWN);
            let hanging = max(hanging_begin, hanging_rest);
            self.cached_line_details[i].tallness = hanging - prev_hanging;
            prev_hanging = hanging;
            prev_hanging_begin = hanging_begin;
            prev_hanging_rest = hanging_rest;
            prev_refpoint_hanging = refpoint_hanging;
        }
    }

    /// The least number of pages the configuration fits on.
    pub(crate) fn min_page_count(&mut self, configuration: usize, first_page_num: i32) -> R<usize> {
        let mut ret: usize = 1;
        let mut page_starter = 0;
        let mut cur_rod_height = 0.0;
        let mut cur_spring_height = 0.0;
        let mut cur_page_height = self.page_height(first_page_num, false)?;
        let mut line_count = 0;

        self.cache_line_details(configuration)?;

        if let Some(first) = self.cached_line_details.first() {
            cur_page_height -= self.min_whitespace_at_top_of_page(first);
        }

        for i in 0..self.cached_line_details.len() {
            let cur = &self.cached_line_details[i];
            let prev = if i > 0 { Some(&self.cached_line_details[i - 1]) } else { None };
            let ext_len = if cur_rod_height > 0.0 { cur.tallness } else { cur.full_height() };

            let spring_len = prev.map_or(0.0, |prev| prev.spring_length(cur));
            let next_rod_height = cur_rod_height + ext_len;
            let next_spring_height = cur_spring_height + spring_len;
            let next_height =
                next_rod_height + (if self.ragged() { next_spring_height } else { 0.0 }) + self.min_whitespace_at_bottom_of_page(cur);
            let next_line_count = line_count + cur.compressed_nontitle_lines_count;

            if (!self.too_few_lines(line_count) && (next_height > cur_page_height && cur_rod_height > 0.0))
                || self.too_many_lines(next_line_count)
                || prev.is_some_and(|prev| prev.page_permission == sym!("force"))
            {
                line_count = cur.compressed_nontitle_lines_count;
                cur_rod_height = cur.full_height();
                cur_spring_height = 0.0;
                page_starter = i;

                cur_page_height = self.page_height(first_page_num.wrapping_add(ret as i32), false)?;
                cur_page_height -= self.min_whitespace_at_top_of_page(cur);

                ret += 1;
            } else {
                cur_rod_height = next_rod_height;
                cur_spring_height = next_spring_height;
                line_count = next_line_count;
            }
        }

        // There are two potential problems with the last page (because we
        // didn't know it was the last page until after we managed to fit
        // all the systems to it):
        // - we are ragged-last but the last page has a compressed spring
        // - the value returned by page_height (num, true) is smaller than
        //   the value returned by page_height (num, false) and it causes
        //   the page not to fit.
        //
        // In either case, we just need to add one more page.  This is
        // because the last line will always fit on the extra page and by
        // adding one more page to the end, the previous page is no longer
        // the last page, so our previous calculations that treated it as a
        // non-last page were ok.

        if self.is_last() {
            cur_page_height = self.page_height(first_page_num.wrapping_add(ret as i32).wrapping_sub(1), true)?;
            let last = self.cached_line_details.last().expect("Page_breaking::min_page_count: no lines");
            cur_page_height -= self.min_whitespace_at_top_of_page(&self.cached_line_details[page_starter]);
            cur_page_height -= self.min_whitespace_at_bottom_of_page(last);

            if !self.too_few_lines(line_count - last.compressed_nontitle_lines_count)
                && cur_rod_height > cur_page_height
                // Don't increase the page count if the last page had only
                // one system.
                && cur_rod_height > last.full_height()
            {
                ret += 1;
            }
            assert!(ret <= self.cached_line_details.len(), "Page_breaking::min_page_count: more pages than lines");
        }

        Ok(ret)
    }

    /// Spaces the systems of a configuration on `n` pages.
    ///
    /// If `systems_per_page` is positive, we don't really try to space on
    /// N pages; we just put the requested number of systems on each page
    /// and penalize if the result doesn't have N pages.
    pub(crate) fn space_systems_on_n_pages(&mut self, configuration: usize, n: usize, first_page_num: i32) -> R<PageSpacingResult> {
        if self.systems_per_page > 0 {
            let mut ret = self.space_systems_with_fixed_number_per_page(configuration, first_page_num)?;
            ret.demerits += if ret.force.len() == n { 0.0 } else { BAD_SPACING_PENALTY };
            return Ok(ret);
        }

        self.cache_line_details(configuration)?;

        let min = self.min_page_count(configuration, first_page_num)?;
        let max = self.cached_line_details.len();

        let mut valid_n = true;

        if n < min {
            warn::warning(&format!("too few pages: {n} (should have at least {min})"), "");
            valid_n = false;
        }
        if n > max {
            warn::warning(&format!("too many pages: {n} (should have at most {max})"), "");
            valid_n = false;
        }

        let ret = if n == 1 && valid_n {
            let height = self.page_height(first_page_num, self.is_last())?;
            self.space_systems_on_1_page(&self.cached_line_details, height, self.ragged() || (self.is_last() && self.ragged_last()))
        } else if n == 2 && valid_n {
            self.space_systems_on_2_pages(configuration, first_page_num)?
        } else {
            let mut ps = PageSpacer::new(&self.cached_line_details, first_page_num, self);
            ps.solve(n)?
        };

        self.finalize_spacing_result(configuration, ret)
    }

    pub(crate) fn blank_page_penalty(&self) -> f64 {
        let penalty_sym = if self.is_last() {
            sym!("blank-last-page-penalty")
        } else if self.ends_score() {
            sym!("blank-after-score-page-penalty")
        } else {
            sym!("blank-page-penalty")
        };

        let pos = &self.breaks[self.current_end_breakpoint];
        if let Some(ps) = self.system_specs[pos.system_spec_index].pscore {
            return to_real(ps.layout().lookup_variable(penalty_sym).unwrap_or(Value::UNDEFINED), 0.0);
        }

        to_real(self.book.paper().lookup_variable(penalty_sym).unwrap_or(Value::UNDEFINED), 0.0)
    }

    /// Spaces the systems of a configuration on `n` or `n` + 1 pages,
    /// whichever is better.
    ///
    /// If `systems_per_page` is positive, we don't really try to space on
    /// N or N+1 pages; see the comment to `space_systems_on_n_pages`.
    pub(crate) fn space_systems_on_n_or_one_more_pages(
        &mut self,
        configuration: usize,
        n: usize,
        first_page_num: i32,
        penalty_for_fewer_pages: f64,
    ) -> R<PageSpacingResult> {
        let mut n_res = PageSpacingResult::new();
        let mut m_res = PageSpacingResult::new();

        if self.systems_per_page > 0 {
            let mut ret = self.space_systems_with_fixed_number_per_page(configuration, first_page_num)?;
            ret.demerits += if ret.force.len() == n || ret.force.len() == n.wrapping_sub(1) { 0.0 } else { BAD_SPACING_PENALTY };
            return Ok(ret);
        }

        self.cache_line_details(configuration)?;
        let min_p_count = self.min_page_count(configuration, first_page_num)?;
        // Upstream has "or" here, so that both page counts are never
        // found to be out of bounds.
        let valid_n = n >= min_p_count || n <= self.cached_line_details.len();

        if !valid_n {
            warn::programming_error("both page counts are out of bounds", "");
        }

        if n == 1 && valid_n {
            let rag = self.ragged() || (self.is_last() && self.ragged_last());
            let height = self.page_height(first_page_num, self.is_last())?;

            if 1 >= min_p_count {
                n_res = self.space_systems_on_1_page(&self.cached_line_details, height, rag);
            }
            if 1 < self.cached_line_details.len() {
                m_res = self.space_systems_on_2_pages(configuration, first_page_num)?;
            }
        } else {
            let mut ps = PageSpacer::new(&self.cached_line_details, first_page_num, self);

            if n >= min_p_count || !valid_n {
                n_res = ps.solve(n)?;
            }
            if n < self.cached_line_details.len() || !valid_n {
                m_res = ps.solve(n + 1)?;
            }
        }

        m_res = self.finalize_spacing_result(configuration, m_res)?;
        n_res = self.finalize_spacing_result(configuration, n_res)?;

        let page_spacing_weight = to_real(self.book.paper().c_variable("page-spacing-weight").unwrap_or(Value::UNDEFINED), 10.0);
        n_res.demerits = contract(penalty_for_fewer_pages, page_spacing_weight, n_res.demerits);

        if let Some(force) = n_res.force.last_mut() {
            *force += penalty_for_fewer_pages;
        }

        Ok(if m_res.demerits < n_res.demerits { m_res } else { n_res })
    }

    /// Spaces the systems of a configuration on the best number of pages.
    pub(crate) fn space_systems_on_best_pages(&mut self, configuration: usize, first_page_num: i32) -> R<PageSpacingResult> {
        if self.systems_per_page > 0 {
            return self.space_systems_with_fixed_number_per_page(configuration, first_page_num);
        }

        self.cache_line_details(configuration)?;
        let res = {
            let mut ps = PageSpacer::new(&self.cached_line_details, first_page_num, self);
            ps.solve_best()?
        };

        self.finalize_spacing_result(configuration, res)
    }

    pub(crate) fn space_systems_with_fixed_number_per_page(&mut self, configuration: usize, first_page_num: i32) -> R<PageSpacingResult> {
        let mut res = PageSpacingResult::new();
        let first_page_height = self.page_height(first_page_num, false)?;
        let mut line = 0;
        let mut page_num = first_page_num;
        let mut page_first_line = 0;

        self.cache_line_details(configuration)?;
        {
            let mut space = PageSpacing::new(first_page_height, self);
            while line < self.cached_line_details.len() {
                // The height of the page after the one the systems go on,
                // as upstream.
                page_num += 1;
                space.clear();
                space.resize(self.page_height(page_num, false)?);

                let mut system_count_on_this_page = 0;
                while system_count_on_this_page < self.systems_per_page && line < self.cached_line_details.len() {
                    let cur_line = &self.cached_line_details[line];
                    space.append_system(cur_line);
                    system_count_on_this_page += cur_line.compressed_nontitle_lines_count;
                    line += 1;

                    if cur_line.page_permission == sym!("force") {
                        break;
                    }
                }

                res.systems_per_page.push(line - page_first_line);

                res.force.push(space.force);
                res.penalty += self.cached_line_details[line - 1].page_penalty;
                if system_count_on_this_page != self.systems_per_page {
                    let excess = f64::from((system_count_on_this_page - self.systems_per_page).abs());
                    res.penalty = contract(excess, TERRIBLE_SPACING_PENALTY, res.penalty);
                    res.system_count_status |=
                        if system_count_on_this_page < self.systems_per_page { SYSTEM_COUNT_TOO_FEW } else { SYSTEM_COUNT_TOO_MANY };
                }

                page_first_line = line;
            }

            // Recalculate forces for the last page because we know now
            // that is really the last page.
            space.resize(self.page_height(page_num, true)?);
            *res.force.last_mut().expect("Page_breaking::space_systems_with_fixed_number_per_page: no lines") = space.force;
        }
        self.finalize_spacing_result(configuration, res)
    }

    /// Stacks as many systems on each page as fit.
    pub(crate) fn pack_systems_on_least_pages(&mut self, configuration: usize, first_page_num: i32) -> R<PageSpacingResult> {
        // TODO upstream: add support for min/max-systems-per-page.
        let mut res = PageSpacingResult::new();
        let mut page_num = first_page_num;
        let mut page_first_line = 0;
        let first_page_height = self.page_height(page_num, false)?;

        self.cache_line_details(configuration)?;
        {
            let mut space = PageSpacing::new(first_page_height, self);
            let lines = &self.cached_line_details;
            for line in 0..lines.len() {
                let prev_force = space.force;
                space.append_system(&lines[line]);
                if line > page_first_line && (space.force.is_infinite() || (line > 0 && lines[line - 1].page_permission == sym!("force"))) {
                    res.systems_per_page.push(line - page_first_line);
                    res.force.push(prev_force);
                    res.penalty += lines[line - 1].page_penalty;
                    page_num += 1;
                    space.resize(self.page_height(page_num, false)?);
                    space.clear();
                    space.append_system(&lines[line]);
                    page_first_line = line;
                }

                if line == lines.len() - 1 {
                    // This is the last line.
                    // When the last page height was computed, we did not
                    // know yet that it was the last one.  If the systems
                    // put on it don't fit anymore, the last system is
                    // moved to a new page.
                    space.resize(self.page_height(page_num, true)?);
                    if line > page_first_line && space.force.is_infinite() {
                        res.systems_per_page.push(line - page_first_line);
                        res.force.push(prev_force);
                        // The last page containing the last line.
                        space.resize(self.page_height(page_num + 1, true)?);
                        space.clear();
                        space.append_system(&lines[line]);
                        res.systems_per_page.push(1);
                        res.force.push(space.force);
                        res.penalty += lines[line - 1].page_penalty;
                        res.penalty += lines[line].page_penalty;
                    } else {
                        res.systems_per_page.push(line + 1 - page_first_line);
                        res.force.push(space.force);
                        res.penalty += lines[line].page_penalty;
                    }
                }
            }
        }
        self.finalize_spacing_result(configuration, res)
    }

    /// Calculates demerits and fixes `res.systems_per_page` so that it
    /// refers to the original line numbers, not the ones given by
    /// `compress_lines`.
    fn finalize_spacing_result(&mut self, configuration: usize, mut res: PageSpacingResult) -> R<PageSpacingResult> {
        if res.force.is_empty() {
            return Ok(res);
        }

        self.cache_line_details(configuration)?;
        res.systems_per_page = uncompress_solution(&res.systems_per_page, &self.cached_line_details);

        let mut line_force = 0.0;
        let mut line_penalty = 0.0;
        let mut page_demerits = res.penalty;
        let page_weighting = to_real(self.book.paper().c_variable("page-spacing-weight").unwrap_or(Value::UNDEFINED), 10.0);

        for line in &self.uncompressed_line_details {
            line_force = contract(line.force, line.force, line_force);
            line_penalty += line.break_penalty;
        }

        let first = if self.ragged() { res.force.len() - 1 } else { 0 };
        let end = res.force.len() - usize::from(self.is_last() && self.ragged_last());
        for &f in &res.force[first..end] {
            page_demerits += min(f * f, BAD_SPACING_PENALTY);
        }

        // For a while we tried averaging page and line forces across pages
        // instead of summing them, but it caused a problem: if there is a
        // single page with a very bad page force (for example because of a
        // forced page break), the page breaker will put in a _lot_ of
        // pages so that the bad force becomes averaged out over many
        // pages.
        res.demerits = contract(page_demerits, page_weighting, line_force + line_penalty);
        Ok(res)
    }

    /// The cases for page_count = 1 or 2 can be done in O (n) time.  Since
    /// they are by far the most common cases, we have special functions
    /// for them.
    ///
    /// `space_systems_on_1_page` has a different calling convention than
    /// most of the space_systems functions.  This is because it is (unlike
    /// the other space_systems functions) sometimes called on subsets of a
    /// full configuration.
    fn space_systems_on_1_page(&self, lines: &[LineDetails], page_height: f64, ragged: bool) -> PageSpacingResult {
        let mut space = PageSpacing::new(page_height, self);
        let mut ret = PageSpacingResult::new();
        let mut line_count = 0;

        for line in lines {
            space.append_system(line);
            line_count += line.compressed_nontitle_lines_count;
        }

        let last = lines.last().expect("Page_breaking::space_systems_on_1_page: no lines");
        ret.systems_per_page.push(lines.len());
        ret.force.push(if ragged { min(space.force, 0.0) } else { space.force });
        ret.penalty = self.line_count_penalty(line_count) + last.page_penalty + last.turn_penalty;
        ret.system_count_status |= self.line_count_status(line_count);

        // Don't do finalize_spacing_result () because we are only an
        // internal function.
        ret
    }

    fn space_systems_on_2_pages(&mut self, configuration: usize, first_page_num: i32) -> R<PageSpacingResult> {
        let page1_height = self.page_height(first_page_num, false)?;
        let page2_height = self.page_height(first_page_num + 1, self.is_last())?;
        let ragged1 = self.ragged();
        let ragged2 = self.ragged() || (self.is_last() && self.ragged_last());

        // If there is a forced break, this reduces to 2 1-page problems.
        self.cache_line_details(configuration)?;
        let lines = &self.cached_line_details;
        let last = lines.last().expect("Page_breaking::space_systems_on_2_pages: no lines");
        for i in 0..lines.len() - 1 {
            if lines[i].page_permission == sym!("force") {
                let mut p1 = self.space_systems_on_1_page(&lines[..i + 1], page1_height, ragged1);
                let p2 = self.space_systems_on_1_page(&lines[i + 1..], page2_height, ragged2);

                p1.systems_per_page.push(p2.systems_per_page[0]);
                p1.force.push(p2.force[0]);
                p1.penalty += p2.penalty - lines[i].turn_penalty;
                p1.system_count_status |= p2.system_count_status;
                return Ok(p1);
            }
        }

        let count = lines.len() - 1;
        let mut page1_force = vec![f64::INFINITY; count];
        let mut page2_force = vec![f64::INFINITY; count];

        // page1_penalty and page2_penalty store the penalties based on
        // min-systems-per-page and max-systems-per-page.
        let mut page1_penalty = vec![f64::INFINITY; count];
        let mut page2_penalty = vec![f64::INFINITY; count];

        // page1_status and page2_status keep track of whether the
        // min-systems-per-page and max-systems-per-page constraints are
        // satisfied.
        let mut page1_status = vec![0; count];
        let mut page2_status = vec![0; count];

        let mut page1 = PageSpacing::new(page1_height, self);
        let mut page2 = PageSpacing::new(page2_height, self);
        let mut page1_line_count = 0;
        let mut page2_line_count = 0;

        // Find the page 1 and page 2 forces for each page-breaking
        // position.
        for i in 0..count {
            page1.append_system(&lines[i]);
            page2.prepend_system(&lines[lines.len() - 1 - i]);
            page1_line_count += lines[i].compressed_nontitle_lines_count;
            page2_line_count += lines[lines.len() - 1 - i].compressed_nontitle_lines_count;

            page1_force[i] = if ragged1 && page1.force < 0.0 && i > 0 { f64::INFINITY } else { page1.force };
            page1_penalty[i] = self.line_count_penalty(page1_line_count);
            page1_status[i] = self.line_count_status(page1_line_count);

            if ragged1 {
                page2_force[count - 1 - i] = if page2.force < 0.0 && i + 1 < count { f64::INFINITY } else { 0.0 };
            } else if ragged2 && page2.force > 0.0 {
                page2_force[count - 1 - i] = 0.0;
            } else {
                page2_force[count - 1 - i] = page2.force;
            }
            page2_penalty[count - 1 - i] = self.line_count_penalty(page2_line_count);
            page2_status[count - 1 - i] = self.line_count_status(page2_line_count);
        }

        // Find the position that minimises the sum of the page forces.
        let mut best_sys_count = 1;
        let mut best_demerits = f64::INFINITY;
        for i in 0..count {
            let f = contract(page1_force[i], page1_force[i], page2_force[i] * page2_force[i]);

            // NOTE: we treat max-systems-per-page and min-systems-per-page
            // as soft constraints.  That is, we penalize harshly when they
            // don't happen but we don't completely reject.
            // The page penalty is that of the line after the break here,
            // but that of the line before it in the result below.
            let dem = f + page1_penalty[i] + page2_penalty[i] + lines[i + 1].page_penalty + last.page_penalty + last.turn_penalty;
            if dem < best_demerits {
                best_demerits = dem;
                best_sys_count = i + 1;
            }
        }

        let mut ret = PageSpacingResult::new();
        ret.systems_per_page.push(best_sys_count);
        ret.systems_per_page.push(lines.len() - best_sys_count);
        ret.force.push(page1_force[best_sys_count - 1]);
        ret.force.push(page2_force[best_sys_count - 1]);
        ret.system_count_status = page1_status[best_sys_count - 1] | page2_status[best_sys_count - 1];
        ret.penalty = lines[best_sys_count - 1].page_penalty
            + last.page_penalty
            + last.turn_penalty
            + page1_penalty[best_sys_count - 1]
            + page2_penalty[best_sys_count - 1];

        // Don't do finalize_spacing_result () because we are only an
        // internal function.
        Ok(ret)
    }

    pub(crate) fn all_lines_stretched(&mut self, configuration: usize) -> R<bool> {
        self.cache_line_details(configuration)?;
        for line in &self.cached_line_details {
            if line.force < 0.0 {
                return Ok(false);
            }
        }

        Ok(true)
    }

    pub(crate) fn current_configuration(&self, configuration_index: usize) -> LineDivision {
        self.current_configurations.get(configuration_index).cloned().expect("Page_breaking::current_configuration: no such configuration")
    }

    pub fn is_last(&self) -> bool {
        self.current_end_breakpoint == self.last_break_position()
    }

    pub fn ends_score(&self) -> bool {
        self.breaks[self.current_end_breakpoint].score_ender
    }

    pub(crate) fn last_break_position(&self) -> usize {
        self.breaks.len() - 1
    }

    /// The minimum distance between the top of the printable area (ie. the
    /// bottom of the top-margin) and the extent box of the topmost system.
    pub fn min_whitespace_at_top_of_page(&self, line: &LineDetails) -> f64 {
        let paper = self.book.paper();
        let mut first_system_spacing = paper.c_variable("top-system-spacing").unwrap_or(Value::UNDEFINED);
        if line.title {
            first_system_spacing = paper.c_variable("top-markup-spacing").unwrap_or(Value::UNDEFINED);
        }

        let mut min_distance = f64::NEG_INFINITY;
        let mut padding = 0.0;

        read_spacing_spec(first_system_spacing, &mut min_distance, sym!("minimum-distance"));
        read_spacing_spec(first_system_spacing, &mut padding, sym!("padding"));

        // FIXME upstream: take into account the height of the header.
        let translate = max(line.shape.begin.at(UP), line.shape.rest.at(UP));
        max(0.0, max(padding, min_distance - translate))
    }

    pub fn min_whitespace_at_bottom_of_page(&self, line: &LineDetails) -> f64 {
        let last_system_spacing = self.book.paper().c_variable("last-bottom-spacing").unwrap_or(Value::UNDEFINED);
        let mut min_distance = f64::NEG_INFINITY;
        let mut padding = 0.0;

        read_spacing_spec(last_system_spacing, &mut min_distance, sym!("minimum-distance"));
        read_spacing_spec(last_system_spacing, &mut padding, sym!("padding"));

        // FIXME upstream: take into account the height of the footer.
        let translate = min(line.shape.begin.at(DOWN), line.shape.rest.at(DOWN));
        max(0.0, max(padding, min_distance + translate))
    }

    pub fn orphan_penalty(&self) -> i32 {
        self.orphan_penalty
    }
}

pub(crate) fn init() {}

#[cfg(test)]
mod tests {
    use lilytub_scheme::{Value, sym};

    use super::{BreakPosition, compress_lines, uncompress_solution};
    use crate::geometry::{DOWN, Interval, UP};
    use crate::grob::VPOS;
    use crate::layout::constrained_breaking::{LineDetails, LineShape};

    #[test]
    fn break_positions_are_ordered_by_spec_and_break() {
        let start = BreakPosition::start_of_book();
        let a = BreakPosition::new(0, 1, None, false);
        let b = BreakPosition::new(0, 2, None, true);
        let c = BreakPosition::new(1, VPOS, None, false);
        let d = BreakPosition::new(2, 0, None, false);
        let all = [start, a, b, c, d];
        for (i, x) in all.iter().enumerate() {
            for (j, y) in all.iter().enumerate() {
                // Anything but the start of the book is also less than it.
                assert_eq!(x.lt(y), i < j || (j == 0 && i > 0), "{i} < {j}");
                assert_eq!(x.le(y), i <= j, "{i} <= {j}");
            }
        }
    }

    #[test]
    fn lines_around_forbidden_page_breaks_are_compressed() {
        lilytub_scheme::run(|| {
            let upper = LineDetails {
                shape: LineShape::new(Interval::new(-2.0, 3.0), Interval::new(-1.0, 4.0)),
                refpoint_extent: Interval::new(-1.5, 0.25),
                space: 10.0,
                inverse_hooke: 2.0,
                padding: 0.5,
                title_padding: 0.75,
                footnote_heights: vec![1.0],
                in_note_heights: vec![3.0],
                page_permission: Value::NIL,
                ..LineDetails::default()
            };
            let title = LineDetails {
                shape: LineShape::new(Interval::new(-5.0, 1.0), Interval::new(-6.0, 2.0)),
                refpoint_extent: Interval::new(-4.0, 0.5),
                space: 20.0,
                inverse_hooke: 3.0,
                title: true,
                footnote_heights: vec![2.0],
                ..LineDetails::default()
            };
            let tight = LineDetails { tight_spacing: true, page_permission: sym!("force"), ..title.clone() };
            let lower = LineDetails { shape: LineShape::new(Interval::new(-1.0, 1.0), Interval::new(-1.0, 1.0)), ..LineDetails::default() };

            let compressed = compress_lines(&[upper.clone(), title.clone(), lower.clone()]);
            assert_eq!(compressed.len(), 2);
            let c = &compressed[0];
            // The title is 10 below the upper line, plus the title padding.
            assert_eq!(c.shape, LineShape::new(Interval::new(-2.0, 11.75), Interval::new(-1.0, 12.75)));
            assert_eq!((c.refpoint_extent.at(UP), c.refpoint_extent.at(DOWN)), (0.25, 4.75));
            assert_eq!((c.space, c.inverse_hooke), (30.0, 5.0));
            assert_eq!((c.compressed_lines_count, c.compressed_nontitle_lines_count, c.title), (2, 1, false));
            assert_eq!((c.footnote_heights.clone(), c.in_note_heights.clone()), (vec![1.0, 2.0], vec![3.0]));
            assert_eq!(c.page_permission, sym!("allow"));
            assert_eq!(compressed[1].shape, lower.shape);

            // A line with tight spacing ignores the padding before it; a
            // line that is not a title counts.
            let compressed = compress_lines(&[upper.clone(), tight, lower.clone()]);
            assert_eq!(compressed[0].shape, LineShape::new(Interval::new(-2.0, 11.0), Interval::new(-1.0, 12.0)));
            assert_eq!(compressed[0].page_permission, sym!("force"));
            let compressed = compress_lines(&[upper.clone(), LineDetails { page_permission: Value::FALSE, ..upper }, lower]);
            assert_eq!(compressed.len(), 1);
            assert_eq!((compressed[0].compressed_lines_count, compressed[0].compressed_nontitle_lines_count), (3, 3));
            assert_eq!(compressed[0].footnote_heights, vec![1.0, 1.0]);

            assert_eq!(uncompress_solution(&[1, 1], &compress_lines(&[title.clone(), title.clone()])), vec![1, 1]);
            let two = LineDetails { compressed_lines_count: 2, ..LineDetails::default() };
            let four = LineDetails { compressed_lines_count: 4, ..LineDetails::default() };
            assert_eq!(uncompress_solution(&[1, 2, 0, 1], &[two.clone(), four, LineDetails::default(), two]), vec![2, 5, 0, 2]);
            0
        });
    }
}
