//! Page breaking such that page turns only happen in specified places: a
//! dynamic programming solution (lily/page-turn-page-breaking.cc).

use std::cell::Cell;

use lilytub_scheme::{R, Value, sym};

use crate::grob::Grob;
use crate::layout::page_breaking::{LineDivision, PageBreaker, PageBreaking, int_or};
use crate::paper_book::PaperBook;
use crate::prob::Prob;
use crate::program_option::DEBUG_PAGE_BREAKING_SCORING;
use crate::scm::to_bool;
use crate::warn;

/// The `is_break` template: whether a page turn is allowed at an object
/// with the given permissions.
fn is_break(turn_permission: Value, permissions: impl FnOnce() -> R<(Value, Value)>) -> R<bool> {
    let mut turnable = turn_permission.is_symbol();

    if turnable {
        let (page_permission, line_permission) = permissions()?;
        let page_breakable = page_permission.is_symbol();
        let line_breakable = line_permission.is_symbol();
        if !page_breakable || !line_breakable {
            warn::programming_error("found a page-turnable place which was not breakable", "");
            turnable = false;
        }
    }

    Ok(turnable)
}

fn is_grob_break(g: &'static Grob) -> R<bool> {
    is_break(g.get_property(sym!("page-turn-permission"))?, || {
        let page_permission = g.get_property(sym!("page-break-permission"))?;
        Ok((page_permission, g.get_property(sym!("line-break-permission"))?))
    })
}

fn is_prob_break(p: &'static Prob) -> R<bool> {
    is_break(p.get_property(sym!("page-turn-permission")), || {
        Ok((p.get_property(sym!("page-break-permission")), p.get_property(sym!("line-break-permission"))))
    })
}

/// `Page_turn_page_breaking::Break_node`.
#[derive(Clone, Debug)]
struct BreakNode {
    prev: usize,
    first_page_number: i32,
    page_count: usize,

    /// True if every score here is too widely spaced.
    too_many_lines: bool,

    demerits: f64,
    /// Index into the breaks.
    break_pos: usize,

    div: LineDivision,
    /// Systems per page.
    system_count: Vec<usize>,
}

impl BreakNode {
    fn new() -> BreakNode {
        BreakNode {
            prev: usize::MAX,
            break_pos: usize::MAX,
            demerits: f64::INFINITY,
            first_page_number: 0,
            page_count: 0,
            too_many_lines: false,
            div: LineDivision::new(),
            system_count: Vec::new(),
        }
    }
}

pub struct PageTurnPageBreaking {
    base: PageBreaking,
    state: Vec<BreakNode>,
}

/// The number of pages taken up by a break node, including the blank page
/// if there is one.
fn total_page_count(b: &BreakNode) -> usize {
    let first = b.first_page_number as usize;
    let end = first.wrapping_add(b.page_count);
    end.wrapping_sub(1).wrapping_add(end % 2).wrapping_sub(first)
}

fn print_break_node(node: &BreakNode) {
    let mut system_count: usize = 0;
    for count in &node.system_count {
        system_count = system_count.wrapping_add(*count);
    }

    warn::message(&format!("break starting at page {}", node.first_page_number), true, "");
    warn::message(&format!("\tdemerits: {:.6}", node.demerits), true, "");
    warn::message(&format!("\tsystem count: {system_count}"), true, "");
    warn::message(&format!("\tpage count: {}", node.page_count), true, "");
    warn::message(&format!("\tprevious break: {}", node.prev), true, "");
}

impl PageTurnPageBreaking {
    pub fn new(pb: &'static PaperBook) -> R<PageTurnPageBreaking> {
        Ok(PageTurnPageBreaking { base: PageBreaking::new(pb, Some(is_grob_break), Some(is_prob_break))?, state: Vec::new() })
    }

    /// Spaces the systems between `start` and `end` on pages, and
    /// calculates aggregate demerits taking the demerits of the break at
    /// `start` with the configuration of putting [start..end] on pages.
    fn put_systems_on_pages(&mut self, start: usize, end: usize, configuration: usize, page_number: i32) -> R<BreakNode> {
        let base = &mut self.base;
        let min_p_count = base.min_page_count(configuration, page_number)?;
        let auto_first = to_bool(base.book.paper().c_variable("auto-first-page-number").unwrap_or(Value::UNDEFINED));

        // If [START, END] does not contain an intermediate breakpoint, we
        // may need to consider solutions that result in a bad turn.  In
        // this case, we won't abort if the min_page_count is too big.
        if start < end - 1 && min_p_count.wrapping_add(if auto_first { 0 } else { (page_number % 2) as usize }) > 2 {
            return Ok(BreakNode::new());
        }

        // If PAGE-NUMBER is odd, we are starting on a right hand page.
        // That is, we have the options
        // PAGE-NUMBER odd:
        //   - even number of pages + a blank page
        //   - odd number of pages
        // PAGE-NUMBER even:
        //   - odd number of pages + a blank page
        //   - even number of pages
        //
        // No matter which case PAGE-NUMBER falls into, we take the second
        // choice if min_p_count has that evenness.  (For example, if
        // PAGE-NUMBER is even and min_p_count is even, we don't even
        // consider the blank page option).

        let result = if start == 0 && auto_first {
            if min_p_count % 2 != 0 {
                base.space_systems_on_n_or_one_more_pages(configuration, min_p_count, page_number, 0.0)?
            } else {
                base.space_systems_on_n_pages(configuration, min_p_count, page_number)?
            }
        } else if ((page_number % 2) == 0) == ((min_p_count % 2) == 0) {
            base.space_systems_on_n_pages(configuration, min_p_count, page_number)?
        } else {
            let penalty = base.blank_page_penalty();
            base.space_systems_on_n_or_one_more_pages(configuration, min_p_count, page_number, penalty)?
        };

        let mut ret = BreakNode::new();
        ret.prev = start.wrapping_sub(1);
        ret.break_pos = end;
        ret.page_count = result.force.len();
        ret.first_page_number = page_number;
        if auto_first && start == 0 && ret.page_count.is_multiple_of(2) {
            ret.first_page_number += 1;
        }

        ret.div = base.current_configuration(configuration);
        ret.system_count = result.systems_per_page;

        ret.too_many_lines = base.all_lines_stretched(configuration)?;
        ret.demerits = result.demerits;
        if start > 0 {
            ret.demerits += self.state[start - 1].demerits;
        }

        Ok(ret)
    }

    fn calc_subproblem(&mut self, ending_breakpoint: usize) -> R<()> {
        let debug_page_breaking_scoring = DEBUG_PAGE_BREAKING_SCORING.with(Cell::get);
        let end = ending_breakpoint + 1;
        let mut best = BreakNode::new();
        // Only the demerits of this node are reset for each start.
        let mut this_start_best = BreakNode::new();
        let mut prev_best_system_count = 0;

        let mut start = end;
        while start > 0 {
            start -= 1;
            if start < end - 1 && self.base.breakpoint_property(start + 1, "page-turn-permission")? == sym!("force") {
                break;
            }

            if start > 0 && best.demerits < self.state[start - 1].demerits {
                continue;
            }

            let mut p_num = int_or(self.base.book.paper().c_variable("first-page-number"), 1);
            if start > 0 {
                // Except possibly for the first page, enforce the fact
                // that first_page_number should always be even (left hand
                // page).
                // TODO upstream: are there different conventions in
                // right-to-left languages?
                p_num = self.state[start - 1].first_page_number;
                p_num = p_num.wrapping_add(self.state[start - 1].page_count as i32);
                p_num += p_num % 2;
            }

            let mut min_division = LineDivision::new();
            let max_division = LineDivision::new();

            let mut min_sys_count = self.base.min_system_count(start, end)?;
            let max_sys_count = self.base.max_system_count(start, end)?;
            this_start_best.demerits = f64::INFINITY;

            let mut ok_page = true;

            if debug_page_breaking_scoring {
                warn::message(&format!("page-turn-page-breaking: breaking from {start} to {end}"), true, "");
            }

            // Heuristic: we've just added a breakpoint, we'll need at
            // least as many systems as before.
            min_sys_count = min_sys_count.max(prev_best_system_count);
            let mut sys_count = min_sys_count;
            while sys_count <= max_sys_count && ok_page {
                self.base.set_current_breakpoints(start, end, sys_count, min_division.clone(), max_division.clone())?;
                let mut found = false;

                for i in 0..self.base.current_configuration_count() {
                    let cur = self.put_systems_on_pages(start, end, i, p_num)?;

                    if cur.demerits.is_infinite()
                        || (cur.page_count.wrapping_add((p_num % 2) as usize) > 2
                            && !this_start_best.demerits.is_infinite()
                            && total_page_count(&cur) > total_page_count(&this_start_best))
                    {
                        ok_page = false;
                        break;
                    }

                    if cur.demerits < this_start_best.demerits {
                        if debug_page_breaking_scoring {
                            print_break_node(&cur);
                        }

                        found = true;
                        this_start_best = cur;
                        prev_best_system_count = sys_count;

                        // Heuristic: if we increase the number of systems,
                        // we can bound the division from below by our
                        // current best division.
                        min_division = self.base.current_configuration(i);
                    }
                }
                if !found && this_start_best.too_many_lines {
                    break;
                }
                sys_count += 1;
            }

            if this_start_best.demerits.is_infinite() {
                assert!(!best.demerits.is_infinite() && start < end - 1, "Page_turn_page_breaking::calc_subproblem: no solution");
                break;
            }

            if start == 0 && end == 1 && this_start_best.first_page_number == 1 && this_start_best.page_count > 1 {
                warn::warning(
                    "cannot fit the first page turn onto a single page.  Consider setting first-page-number to an even number.",
                    "",
                );
            }

            if this_start_best.demerits < best.demerits {
                best = this_start_best.clone();
            }
        }
        self.state.push(best);
        Ok(())
    }

    /// Does the line breaking in all the scores and returns a big list of
    /// systems.
    fn make_lines(&mut self, soln: &[BreakNode]) -> R {
        for n in 0..soln.len() {
            let start = if n > 0 { soln[n - 1].break_pos } else { 0 };
            let end = soln[n].break_pos;

            self.base.break_into_pieces(start, end, &soln[n].div)?;
        }

        self.base.systems()
    }

    fn make_pages(&self, soln: &[BreakNode], systems: Value) -> R {
        if systems.is_nil() {
            return Ok(Value::NIL);
        }

        let mut lines_per_page: Vec<usize> = Vec::new();
        for (i, node) in soln.iter().enumerate() {
            lines_per_page.extend_from_slice(&node.system_count[..node.page_count]);

            if i + 1 < soln.len() && (node.first_page_number as usize).wrapping_add(node.page_count) % 2 != 0 {
                // Add a blank page.
                lines_per_page.push(0);
            }
        }

        // This should only actually modify first-page-number if
        // auto-first-page-number was true.
        let first = soln.first().expect("Page_turn_page_breaking::make_pages: no solution");
        self.base.book.paper().set_variable(sym!("first-page-number"), Value::int(i64::from(first.first_page_number)));
        self.base.make_pages(&lines_per_page, systems)
    }
}

impl PageBreaker for PageTurnPageBreaking {
    fn solve(&mut self) -> R {
        self.state.clear();
        let last = self.base.last_break_position();
        warn::message(&format!("Calculating page and line breaks ({last} possible page breaks)..."), true, "");
        for i in 0..last {
            self.calc_subproblem(i)?;
            warn::progress_indication(&format!("[{}]", i + 1), false, "");
        }

        let mut breaking: Vec<BreakNode> = Vec::new();
        let mut i = self.state.len() as i32 - 1;
        while i >= 0 {
            breaking.push(self.state[i as usize].clone());
            i = self.state[i as usize].prev as i32;
        }
        breaking.reverse();

        warn::message("Drawing systems...", true, "");
        let systems = self.make_lines(&breaking)?;
        self.make_pages(&breaking, systems)
    }
}

pub(crate) fn init() {}
