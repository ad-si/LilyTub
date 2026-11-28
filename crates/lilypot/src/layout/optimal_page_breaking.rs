//! Page breaking that minimizes the badness of both the vertical and the
//! horizontal spacing (lily/optimal-page-breaking.cc).

use std::cell::Cell;

use lilypot_scheme::{R, Value, number};

use crate::layout::page_breaking::{LineDivision, PageBreaker, PageBreaking, int_or, to_vsize};
use crate::layout::page_spacing::BAD_SPACING_PENALTY;
use crate::layout::page_spacing_result::{PageSpacingResult, SYSTEM_COUNT_TOO_FEW, SYSTEM_COUNT_TOO_MANY};
use crate::paper_book::PaperBook;
use crate::program_option::DEBUG_PAGE_BREAKING_SCORING;
use crate::scm::is_integer;
use crate::warn;

pub struct OptimalPageBreaking {
    base: PageBreaking,
}

impl OptimalPageBreaking {
    pub fn new(pb: &'static PaperBook) -> R<OptimalPageBreaking> {
        Ok(OptimalPageBreaking { base: PageBreaking::new(pb, None, None)? })
    }
}

impl PageBreaker for OptimalPageBreaking {
    fn solve(&mut self) -> R {
        let base = &mut self.base;
        let debug_page_breaking_scoring = DEBUG_PAGE_BREAKING_SCORING.with(Cell::get);
        let end = base.last_break_position();
        let mut max_sys_count = base.max_system_count(0, end)?;
        let first_page_num = int_or(base.book.paper().c_variable("first-page-number"), 1);

        base.set_to_ideal_line_configuration(0, end)?;

        let mut best;
        let forced_page_count = base.book.paper().c_variable("page-count").unwrap_or(Value::UNDEFINED);
        let forced_page_count_is_integer = is_integer(forced_page_count);
        let mut page_count_is_forced = forced_page_count_is_integer;
        let mut page_count: usize = 0;
        let mut ideal_line_division = base.current_configuration(0);
        let mut best_division = ideal_line_division.clone();
        // Upstream starts this at 1; every path below sets it.
        let mut min_sys_count: usize;

        // Note that system_count () only counts non-title systems.
        let mut ideal_sys_count = base.system_count();

        if page_count_is_forced {
            if !number::to_f64(forced_page_count).is_some_and(|n| n > 0.0) {
                warn::warning("page-count must be positive", "");
                page_count_is_forced = false;
            } else {
                page_count = to_vsize(forced_page_count)?;
            }
        }

        if page_count_is_forced {
            // If systems-per-page and page-count are both specified, we
            // know exactly how many systems should be present.
            if base.systems_per_page() > 0 {
                ideal_sys_count = (base.systems_per_page() as usize).wrapping_mul(page_count);

                if ideal_sys_count > base.max_system_count(0, end)? || ideal_sys_count < base.min_system_count(0, end)? {
                    warn::warning("could not satisfy systems-per-page and page-count at the same time, ignoring systems-per-page", "");
                    ideal_sys_count = base.system_count();
                    min_sys_count = page_count;
                } else {
                    base.set_current_breakpoints(0, end, ideal_sys_count, LineDivision::new(), LineDivision::new())?;
                    min_sys_count = ideal_sys_count;
                    max_sys_count = ideal_sys_count;
                    best_division = base.current_configuration(0);
                    ideal_line_division = best_division.clone();
                }
            } else {
                min_sys_count = page_count;
            }

            // TODO upstream: the following line will spit out programming
            // errors if the ideal line spacing doesn't fit on PAGE_COUNT
            // pages.
            best = base.space_systems_on_n_pages(0, page_count, first_page_num)?;
        } else {
            // Find out the ideal number of pages.
            warn::message("Finding the ideal number of pages...", true, "");

            best = base.space_systems_on_best_pages(0, first_page_num)?;

            page_count = best.systems_per_page.len();
            if page_count == 0 {
                min_sys_count = 0;
            } else {
                min_sys_count = ideal_sys_count.wrapping_sub(best.systems_per_page[page_count - 1]);

                if page_count > 1 && best.systems_per_page[page_count - 2] > 1 {
                    min_sys_count = min_sys_count.wrapping_sub(best.systems_per_page[page_count - 2]);
                }

                // The subtraction may have wrapped around.
                if min_sys_count > ideal_sys_count || min_sys_count == 0 {
                    min_sys_count = 1;
                }
            }
        }

        if page_count == 1 {
            warn::message("Fitting music on 1 page...", true, "");
        } else if forced_page_count_is_integer || page_count == 0 {
            warn::message(&format!("Fitting music on {page_count} pages..."), true, "");
        } else {
            warn::message(&format!("Fitting music on {} or {} pages...", page_count - 1, page_count), true, "");
        }

        // Try a smaller number of systems than the ideal number for line
        // breaking.
        let mut bound = ideal_line_division.clone();
        let mut sys_count = ideal_sys_count.wrapping_add(1);
        loop {
            // With a minimum of 0, this wraps around below 0, as upstream.
            sys_count = sys_count.wrapping_sub(1);
            if sys_count < min_sys_count {
                break;
            }
            let mut best_for_this_sys_count = PageSpacingResult::new();
            base.set_current_breakpoints(0, end, sys_count, LineDivision::new(), bound.clone())?;

            if debug_page_breaking_scoring {
                warn::message(&format!("trying {sys_count} systems"), true, "");
            }

            for i in 0..base.current_configuration_count() {
                // A page-count that is not positive still counts here.
                let cur = if forced_page_count_is_integer {
                    base.space_systems_on_n_pages(i, page_count, first_page_num)?
                } else {
                    base.space_systems_on_best_pages(i, first_page_num)?
                };

                if cur.demerits < best_for_this_sys_count.demerits {
                    best_for_this_sys_count = cur;
                    bound = base.current_configuration(i);
                }
            }

            if debug_page_breaking_scoring {
                warn::message(&format!("best score for this sys-count: {:.6}", best_for_this_sys_count.demerits), true, "");
            }

            if best_for_this_sys_count.demerits < best.demerits {
                best = best_for_this_sys_count.clone();
                best_division = bound.clone();
            }

            // Check to see if we already have too few systems.  There are
            // two ways we check this: if we are trying one less than the
            // ideal number of pages and the pages are stretched on average
            // then we have too few systems.  If the spacing is worse than
            // BAD_SPACING_PENALTY, then we have too few systems.  In either
            // case, though, we need to continue reducing the number of
            // systems if max-systems-per-page requires it.
            if best.system_count_status & SYSTEM_COUNT_TOO_MANY == 0 {
                if best_for_this_sys_count.page_count() < page_count && best_for_this_sys_count.average_force() > 0.0 {
                    break;
                }

                if best_for_this_sys_count.demerits >= BAD_SPACING_PENALTY {
                    break;
                }
            }
        }

        // Try a larger number of systems than the ideal line breaking
        // number.  This is more or less C&P.
        bound = ideal_line_division;
        let mut prev_actual_sys_count = 0;
        let mut sys_count = ideal_sys_count.wrapping_add(1);
        while sys_count <= max_sys_count {
            let mut best_demerits_for_this_sys_count = f64::INFINITY;
            base.set_current_breakpoints(0, end, sys_count, bound.clone(), LineDivision::new())?;

            if debug_page_breaking_scoring {
                warn::message(&format!("trying {sys_count} systems"), true, "");
            }

            for i in 0..base.current_configuration_count() {
                let min_p_count = base.min_page_count(i, first_page_num)?;

                if min_p_count > page_count {
                    continue;
                }
                let cur = if forced_page_count_is_integer {
                    base.space_systems_on_n_pages(i, page_count, first_page_num)?
                } else {
                    base.space_systems_on_best_pages(i, first_page_num)?
                };

                if cur.demerits < best.demerits {
                    best = cur.clone();
                    best_division = base.current_configuration(i);
                }

                if cur.demerits < best_demerits_for_this_sys_count {
                    best_demerits_for_this_sys_count = cur.demerits;
                    bound = base.current_configuration(i);
                }
            }

            if debug_page_breaking_scoring {
                warn::message(&format!("best score for this sys-count: {best_demerits_for_this_sys_count:.6}"), true, "");
            }

            let mut actual_sys_count: usize = 0;
            for v in &best.systems_per_page {
                actual_sys_count = actual_sys_count.wrapping_add(*v);
            }
            // If results are infinitely bad, break if either:
            // - we don't have too few systems (i.e. we have a previous good
            //   result and there is no point trying more and more systems
            //   at this point)
            // - we have too few systems, but we also can't increase the
            //   system count (i.e. increasing sys_count isn't actually
            //   resulting in there being more systems for some reason)
            if best_demerits_for_this_sys_count >= BAD_SPACING_PENALTY
                && (best.system_count_status & SYSTEM_COUNT_TOO_FEW == 0 || actual_sys_count == prev_actual_sys_count)
            {
                break;
            }
            prev_actual_sys_count = actual_sys_count;
            sys_count += 1;
        }

        warn::message("Drawing systems...", true, "");
        base.break_into_pieces(0, end, &best_division)?;
        let lines = base.systems()?;
        base.make_pages(&best.systems_per_page, lines)
    }
}

pub(crate) fn init() {}
