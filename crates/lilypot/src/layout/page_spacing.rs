//! Vertical spacing of lines on pages, as far as page breaking needs it
//! (lily/page-spacing.cc, lily/include/page-spacing.hh).

use lilypot_scheme::{R, sym};

use crate::grob::VPOS;
use crate::layout::constrained_breaking::LineDetails;
use crate::layout::page_breaking::PageBreaking;
use crate::layout::page_spacing_result::{PageSpacingResult, SYSTEM_COUNT_OK};
use crate::misc::contract;
use crate::warn;

// A penalty added whenever a page breaking solution is not bad enough to
// discard completely, but worse than any "proper" solution: for example,
// if the systems did not fit on the desired number of pages.  It is large
// enough to dominate any reasonable penalty, but small enough that
// nothing overflows to infinity, so that bad spacings can still be told
// apart by the number of penalties they incur.
//
// `BAD_SPACING_PENALTY` is for bad spacing; `TERRIBLE_SPACING_PENALTY` is
// for disregarding a user override (such as min-systems-per-page), which
// is more important than getting good spacing.
pub const BAD_SPACING_PENALTY: f64 = 1e6;
pub const TERRIBLE_SPACING_PENALTY: f64 = 1e8;

/// `std::max`: unlike `f64::max`, the result is `a` if either is NaN.
pub(crate) fn max(a: f64, b: f64) -> f64 {
    if a < b { b } else { a }
}

/// `std::min`: unlike `f64::min`, the result is `a` if either is NaN.
pub(crate) fn min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

/// `Matrix` (flower/include/matrix.hh): stored by columns.
#[derive(Clone, Debug, Default)]
struct Matrix<T> {
    data: Vec<T>,
    rows: usize,
}

impl<T: Clone> Matrix<T> {
    fn new() -> Matrix<T> {
        Matrix { data: Vec::new(), rows: 0 }
    }

    fn index(&self, row: usize, col: usize) -> usize {
        assert!(row < self.rows && col * self.rows + row < self.data.len(), "Matrix::at: index out of range");
        col * self.rows + row
    }

    fn at(&self, row: usize, col: usize) -> &T {
        &self.data[self.index(row, col)]
    }

    fn at_mut(&mut self, row: usize, col: usize) -> &mut T {
        let i = self.index(row, col);
        &mut self.data[i]
    }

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

/// `Page_spacer::Page_spacing_node`.
#[derive(Clone, Copy, Debug)]
struct PageSpacingNode {
    demerits: f64,
    force: f64,
    penalty: f64,
    prev: usize,
    page: i32,
    system_count_status: i32,
}

impl Default for PageSpacingNode {
    fn default() -> PageSpacingNode {
        PageSpacingNode {
            demerits: f64::INFINITY,
            force: f64::INFINITY,
            penalty: f64::INFINITY,
            prev: VPOS,
            system_count_status: SYSTEM_COUNT_OK,
            page: 0,
        }
    }
}

/// `Page_spacer`: for page counts above 2, a dynamic algorithm similar to
/// constrained breaking; the intermediate calculations are stored so that
/// they can be reused for querying different page counts.
pub struct PageSpacer<'a> {
    breaker: &'a PageBreaking,
    first_page_num: i32,
    lines: Vec<LineDetails>,

    // If a page count is requested, `state`, which is indexed by
    // system and page, is the intermediate storage of the dynamic
    // programming.  Otherwise it is `simple_state`, which is indexed only
    // by system.
    state: Matrix<PageSpacingNode>,
    simple_state: Vec<PageSpacingNode>,
    max_page_count: usize,

    ragged: bool,
    ragged_last: bool,
}

impl<'a> PageSpacer<'a> {
    pub fn new(lines: &[LineDetails], first_page_num: i32, breaker: &'a PageBreaking) -> PageSpacer<'a> {
        PageSpacer {
            breaker,
            first_page_num,
            lines: lines.to_vec(),
            state: Matrix::new(),
            simple_state: Vec::new(),
            max_page_count: 0,
            ragged: breaker.ragged(),
            ragged_last: breaker.is_last() && breaker.ragged_last(),
        }
    }

    /// `Page_spacer::solve ()`: the best distribution over any number of
    /// pages.
    pub fn solve_best(&mut self) -> R<PageSpacingResult> {
        if self.simple_state.is_empty() {
            self.simple_state.resize(self.lines.len(), PageSpacingNode::default());
            for i in 0..self.lines.len() {
                self.calc_subproblem(VPOS, i)?;
            }
        }

        let mut ret = PageSpacingResult::new();
        let (Some(last_state), Some(last_line)) = (self.simple_state.last(), self.lines.last()) else { return Ok(ret) };

        ret.penalty = last_state.penalty + last_line.page_penalty + last_line.turn_penalty;
        ret.system_count_status = last_state.system_count_status;

        let mut system = self.lines.len() - 1;
        while system != VPOS {
            let cur = &self.simple_state[system];
            let system_count = if cur.prev == VPOS { system + 1 } else { system.wrapping_sub(cur.prev) };

            ret.force.push(cur.force);
            ret.systems_per_page.push(system_count);
            ret.demerits = contract(cur.force, cur.force, ret.demerits);
            system = cur.prev;
        }

        ret.force.reverse();
        ret.systems_per_page.reverse();
        Ok(ret)
    }

    /// `Page_spacer::solve (vsize page_count)`: the best distribution over
    /// exactly `page_count` pages.
    pub fn solve(&mut self, mut page_count: usize) -> R<PageSpacingResult> {
        if page_count > self.max_page_count {
            self.resize(page_count)?;
        }

        let mut ret = PageSpacingResult::new();

        let mut system = self.lines.len().wrapping_sub(1);
        let mut extra_systems = 0;
        let mut extra_pages = 0;

        if self.state.at(system, page_count.wrapping_sub(1)).demerits.is_infinite() {
            warn::warning("tried to space systems on a bad number of pages", "");
            // Usually, this means that we tried to cram too many systems
            // into too few pages (can happen if the requested page count is
            // unreasonable).  To avoid crashing, we look for the largest
            // number of systems that we can fit properly onto the right
            // number of pages.  All the systems that don't fit get tacked
            // onto the last page.
            let mut i = system;
            while self.state.at(i, page_count - 1).demerits.is_infinite() && i != 0 {
                i -= 1;
            }

            if i != 0 {
                extra_systems = system - i;
                system = i;
            } else {
                // Try chopping off pages from the end.
                let mut j = page_count;
                while j != 0 && self.state.at(system, j - 1).demerits.is_infinite() {
                    j -= 1;
                }

                if j != 0 {
                    extra_pages = page_count - j;
                    page_count = j;
                } else {
                    // Couldn't salvage it.
                    return Ok(PageSpacingResult::new());
                }
            }
        }

        ret.force.resize(page_count, 0.0);
        ret.systems_per_page.resize(page_count, 0);
        ret.system_count_status = self.state.at(system, page_count - 1).system_count_status;
        let last_line = self.lines.last().expect("Page_spacer::solve: no lines");
        ret.penalty = self.state.at(system, page_count - 1).penalty + last_line.page_penalty + last_line.turn_penalty;

        ret.demerits = 0.0;
        for p in (0..page_count).rev() {
            assert!(system != VPOS, "Page_spacer::solve: ran out of systems");

            let ps = self.state.at(system, p);
            ret.force[p] = ps.force;
            ret.demerits = contract(ps.force, ps.force, ret.demerits);
            if p == 0 {
                ret.systems_per_page[p] = system + 1;
            } else {
                ret.systems_per_page[p] = system.wrapping_sub(ps.prev);
            }
            system = ps.prev;
        }

        if extra_systems != 0 {
            *ret.systems_per_page.last_mut().expect("at least one page") += extra_systems;
            *ret.force.last_mut().expect("at least one page") = BAD_SPACING_PENALTY;
        }
        if extra_pages != 0 {
            ret.force.extend(std::iter::repeat_n(BAD_SPACING_PENALTY, extra_pages));
            ret.systems_per_page.extend(std::iter::repeat_n(0, extra_pages));
        }

        Ok(ret)
    }

    fn resize(&mut self, page_count: usize) -> R<()> {
        assert!(page_count > 0, "Page_spacer::resize: no pages");

        if self.max_page_count >= page_count {
            return Ok(());
        }

        self.state.resize(self.lines.len(), page_count, PageSpacingNode::default());
        for page in self.max_page_count..page_count {
            for line in page..self.lines.len() {
                if !self.calc_subproblem(page, line)? {
                    break;
                }
            }
        }

        self.max_page_count = page_count;
        Ok(())
    }

    /// Carries out one step in the dynamic programming algorithm for
    /// putting systems on a fixed number of pages.  One call calculates
    /// the best configuration for putting lines 0 through `line`-1 on
    /// `page`+1 pages, provided that `calc_subproblem (page-1, k)` was
    /// called for every k < `line`.
    ///
    /// If `page` is `VPOS`, this acts on `simple_state` instead of
    /// `state`, for solutions whose number of pages is not constrained.
    fn calc_subproblem(&mut self, page: usize, line: usize) -> R<bool> {
        let breaker = self.breaker;
        let last = line == self.lines.len() - 1;

        // Note: if page == VPOS then we don't actually know yet which page
        // number we're working on, so we have to recalculate the page
        // height in the loop.  Therefore our early-exit condition from the
        // loop depends on paper_height rather than page_height (ie. we
        // break only if we would overfill a page without margins or
        // headers/footers).  Otherwise, the algorithm would not be optimal:
        // if our page has a very large header then perhaps we should look
        // ahead a few systems in order to find the best solution.
        let page_num = if page == VPOS { 0 } else { page };
        let paper_height = breaker.paper_height();
        // With page == VPOS, the page number is one less than the first.
        let mut space = PageSpacing::new(breaker.page_height(self.first_page_num.wrapping_add(page as i32), last)?, breaker);
        // `cur` and `prev` never are the same node: `prev` is the node of
        // an earlier line.
        let mut cur = if page == VPOS { self.simple_state[line] } else { *self.state.at(line, page) };
        let ragged = self.ragged || (self.ragged_last && last);
        let mut line_count = 0;

        let mut page_start = line + 1;
        while page_start > page_num {
            page_start -= 1;
            let mut prev: Option<PageSpacingNode> = None;

            if page == VPOS {
                if page_start > 0 {
                    let p = self.simple_state[page_start - 1];
                    prev = Some(p);
                    space.resize(breaker.page_height(p.page + 1, last)?);
                } else {
                    space.resize(breaker.page_height(self.first_page_num, last)?);
                }
            } else if page > 0 {
                prev = Some(*self.state.at(page_start - 1, page - 1));
            }

            space.prepend_system(&self.lines[page_start]);

            let overfull = space.rod_height > paper_height || (self.ragged && (space.rod_height + space.spring_len > paper_height));
            // This won't consider this configuration if it is overfull
            // unless the current configuration is the first one with this
            // start point.  We also make an exception (and consider this
            // configuration) if the previous configuration we tried had
            // fewer lines than min-systems-per-page.
            if !breaker.too_few_lines(line_count) && page_start < line && overfull {
                break;
            }

            line_count += self.lines[page_start].compressed_nontitle_lines_count;
            if page > 0 || page_start == 0 {
                // If the last page is ragged, set its force to zero.  This
                // way, we will leave the last page half-empty rather than
                // trying to balance things out (which only makes sense in
                // non-ragged situations).
                if line == self.lines.len() - 1 && ragged && last && space.force > 0.0 {
                    space.force = 0.0;
                }

                let mut demerits = space.force * space.force;

                // Clamp the demerits at BAD_SPACING_PENALTY, even if the
                // page is overfull.  This ensures that
                // TERRIBLE_SPACING_PENALTY takes precedence over overfull
                // pages.
                demerits = min(demerits, BAD_SPACING_PENALTY);
                demerits += prev.map_or(0.0, |p| p.demerits);

                let mut penalty = breaker.line_count_penalty(line_count);
                if page_start > 0 {
                    // With page == VPOS (an odd number), the turn penalty
                    // never counts.
                    penalty += self.lines[page_start - 1].page_penalty
                        + (if page.is_multiple_of(2) { self.lines[page_start - 1].turn_penalty } else { 0.0 });
                }

                // Deal with widow/orphan lines.
                // Last line of paragraph is first line on the new page.
                if page_start > 0 && page_start < self.lines.len() && self.lines[page_start].last_markup_line {
                    penalty += f64::from(breaker.orphan_penalty());
                }
                // First line of paragraph is last line on the previous page.
                if page_start > 0 && page_start < self.lines.len() && self.lines[page_start - 1].first_markup_line {
                    penalty += f64::from(breaker.orphan_penalty());
                }

                demerits += penalty;
                if demerits < cur.demerits || page_start == line {
                    cur.demerits = demerits;
                    cur.force = space.force;
                    cur.penalty = penalty + prev.map_or(0.0, |p| p.penalty);
                    cur.system_count_status = breaker.line_count_status(line_count) | prev.map_or(0, |p| p.system_count_status);
                    cur.prev = page_start.wrapping_sub(1);
                    cur.page = prev.map_or(self.first_page_num, |p| p.page + 1);
                }
            }

            if page_start > 0 && self.lines[page_start - 1].page_permission == sym!("force") {
                break;
            }
        }

        if page == VPOS {
            self.simple_state[line] = cur;
        } else {
            *self.state.at_mut(line, page) = cur;
        }
        Ok(!cur.demerits.is_infinite())
    }
}

/// `Page_spacing`: calculates the force of a rods/springs problem.
///
/// This is similar to the horizontal problem, but each line only has rods
/// to its predecessor and successor, so data can be aggregated as lines
/// are added.
pub struct PageSpacing<'a> {
    pub force: f64,
    pub page_height: f64,
    pub rod_height: f64,
    pub spring_len: f64,
    pub inverse_spring_k: f64,
    pub has_footnotes: bool,

    pub last_line: LineDetails,
    pub first_line: LineDetails,
    breaker: &'a PageBreaking,
}

impl<'a> PageSpacing<'a> {
    pub fn new(page_height: f64, breaker: &'a PageBreaking) -> PageSpacing<'a> {
        let mut space = PageSpacing {
            force: 0.0,
            page_height,
            rod_height: 0.0,
            spring_len: 0.0,
            inverse_spring_k: 0.0,
            has_footnotes: false,
            last_line: LineDetails::default(),
            first_line: LineDetails::default(),
            breaker,
        };
        space.clear();
        space
    }

    pub fn calc_force(&mut self) {
        let height = self.page_height
            - self.breaker.min_whitespace_at_top_of_page(&self.first_line)
            - self.breaker.min_whitespace_at_bottom_of_page(&self.last_line);

        if self.rod_height + self.last_line.bottom_padding >= height {
            self.force = f64::NEG_INFINITY;
        } else {
            self.force = (height - self.rod_height - self.last_line.bottom_padding - self.spring_len) / max(0.1, self.inverse_spring_k);
        }
    }

    pub fn resize(&mut self, new_height: f64) {
        self.page_height = new_height;
        self.calc_force();
    }

    pub fn append_system(&mut self, line: &LineDetails) {
        if self.rod_height != 0.0 {
            self.rod_height += line.tallness;
            self.spring_len += self.last_line.spring_length(line);
        } else {
            self.rod_height += line.full_height();
            self.first_line = line.clone();
        }

        self.rod_height += self.account_for_footnotes(line);
        self.inverse_spring_k += line.inverse_hooke;

        self.last_line = line.clone();

        self.calc_force();
    }

    pub fn account_for_footnotes(&mut self, line: &LineDetails) -> f64 {
        let breaker = self.breaker;
        let mut footnote_height = 0.0;
        let mut in_note_height = 0.0;
        let mut has_in_notes = false;
        for height in &line.in_note_heights {
            in_note_height += if has_in_notes { 0.0 } else { breaker.in_note_system_padding() };
            has_in_notes = true;
            in_note_height += height;
            in_note_height += breaker.in_note_padding();
        }

        for height in &line.footnote_heights {
            footnote_height += if self.has_footnotes {
                0.0
            } else {
                breaker.footnote_separator_stencil_height() + breaker.footnote_padding() + breaker.footnote_number_raise()
            };
            self.has_footnotes = true;
            footnote_height += height;
            footnote_height += breaker.footnote_padding();
        }

        (in_note_height + (if has_in_notes { -breaker.in_note_padding() + breaker.in_note_system_padding() } else { 0.0 }))
            + (footnote_height + (if self.has_footnotes { -breaker.footnote_padding() + breaker.footnote_footer_padding() } else { 0.0 }))
    }

    pub fn prepend_system(&mut self, line: &LineDetails) {
        if self.rod_height != 0.0 {
            self.spring_len += line.spring_length(&self.first_line);
        } else {
            self.last_line = line.clone();
        }

        self.rod_height -= self.first_line.full_height();
        self.rod_height += self.first_line.tallness;
        self.rod_height += line.full_height();
        self.rod_height += self.account_for_footnotes(line);
        self.inverse_spring_k += line.inverse_hooke;

        self.first_line = line.clone();

        self.calc_force();
    }

    pub fn clear(&mut self) {
        self.force = 0.0;
        self.rod_height = 0.0;
        self.spring_len = 0.0;
        self.inverse_spring_k = 0.0;
        self.has_footnotes = false;
    }
}

pub(crate) fn init() {}

#[cfg(test)]
mod tests {
    use super::Matrix;

    #[test]
    fn matrix_resize_keeps_the_common_part() {
        let mut m: Matrix<i32> = Matrix::new();
        m.resize(2, 2, 0);
        *m.at_mut(0, 0) = 1;
        *m.at_mut(1, 0) = 2;
        *m.at_mut(0, 1) = 3;
        *m.at_mut(1, 1) = 4;
        // Same number of rows: columns are appended.
        m.resize(2, 3, 9);
        assert_eq!((*m.at(0, 0), *m.at(1, 0), *m.at(0, 1), *m.at(1, 1), *m.at(0, 2), *m.at(1, 2)), (1, 2, 3, 4, 9, 9));
        // More rows: every column grows.
        m.resize(3, 2, 7);
        assert_eq!((*m.at(0, 0), *m.at(1, 0), *m.at(2, 0), *m.at(0, 1), *m.at(1, 1), *m.at(2, 1)), (1, 2, 7, 3, 4, 7));
        // Fewer rows and columns.
        m.resize(1, 1, 0);
        assert_eq!(*m.at(0, 0), 1);
    }
}
