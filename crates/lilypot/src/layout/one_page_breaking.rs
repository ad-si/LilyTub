//! A somewhat unconventional page breaking algorithm: everything is put on
//! a single page whose height is made to fit (lily/one-page-breaking.cc).
//!
//! The `paper-height` setting (in the paper block) is automatically
//! modified to fit the height of the content so that everything exactly
//! fits on a single page with no compression.  As usual (in the paper
//! block) the width of the page can be customized with `paper-width` or
//! `set-paper-size`, and the spacing between the footer and the last
//! system (or top level markup) can be customized with
//! `last-bottom-spacing`.
//!
//! It works by (1) temporarily setting the page height to a very large
//! value, (2) doing line breaking and page breaking, much like in
//! `ly:minimal-breaking`, (3) calculating and setting the final height of
//! the page based on the results, taking last-bottom-spacing, footer, top
//! and bottom margins, etc. into account.

use std::cmp::Ordering;

use lilypot_scheme::{R, Value, error, number, sym};

use crate::general::assq;
use crate::geometry::Axis;
use crate::layout::page_breaking::{PageBreaker, PageBreaking, int_or};
use crate::paper_book::PaperBook;
use crate::prob::as_prob;
use crate::spring::to_double;
use crate::stencil::as_stencil;
use crate::warn;

pub struct OnePageBreaking {
    base: PageBreaking,
}

/// `One_page_breaking::read_spacing_alist`: the number `spec` has for
/// `sym`, or 0.
fn read_spacing_alist(spec: Value, sym: Value) -> Value {
    match assq(sym, spec).and_then(|h| h.as_pair()) {
        Some(pair) if number::is_number(pair.cdr()) => pair.cdr(),
        _ => Value::int(0),
    }
}

impl OnePageBreaking {
    pub fn new(pb: &'static PaperBook) -> R<OnePageBreaking> {
        Ok(OnePageBreaking { base: PageBreaking::new(pb, None, None)? })
    }
}

impl PageBreaker for OnePageBreaking {
    fn solve(&mut self) -> R {
        let base = &mut self.base;
        let paper = base.book.paper();
        // TEMPORARILY SET VERY LARGE PAPER HEIGHT
        // Stencil::translate throws a programming error (for the tagline
        // position) if this is set any larger than 1e6.
        paper.set_variable(sym!("paper-height"), Value::real(1e6));

        // LINE BREAKING
        warn::message("Calculating line breaks...", true, "");
        let end = base.last_break_position();
        base.set_to_ideal_line_configuration(0, end)?;
        let division = base.current_configuration(0);
        base.break_into_pieces(0, end, &division)?;

        // PAGE BREAKING
        warn::message("Fitting music on 1 page...", true, "");
        let first_page_num = int_or(paper.c_variable("first-page-number"), 1);
        let res = base.space_systems_on_n_pages(0, 1, first_page_num)?;
        let lines = base.systems()?;
        let pages = base.make_pages(&res.systems_per_page, lines)?;

        // GET VERTICAL POSITIONS
        // Larger values are lower on the page.  We can't just use the last
        // one, because the last does not necessarily have the lowest bound.
        let mut line_posns: Vec<f64> = Vec::new();
        let mut lowest_line_pos = Value::int(0);

        let Some(page_pb) = as_prob(pages.car()?) else {
            return error::misc("One_page_breaking::solve", "the first page is not a page: ~S", &[pages.car()?]);
        };
        let config = page_pb.get_property(sym!("configuration"));

        for this_pos in config.iter() {
            line_posns.push(to_double(this_pos)?);
            if number::compare(">", this_pos, lowest_line_pos)? == Some(Ordering::Greater) {
                lowest_line_pos = this_pos;
            }
        }

        // CALCULATE THE LOWEST LOWER BOUND OF ALL LINES ON THE PAGE
        let mut line_heights: Vec<f64> = Vec::new();
        for spec in &base.system_specs {
            if let Some(ps) = spec.pscore {
                // musical systems
                for system in ps.root_system().broken_intos() {
                    line_heights.push(system.extent(Some(system.grob()), Axis::Y)?.length());
                }
            } else if let Some(pb) = spec.prob {
                // top-level markups
                let Some(stil) = as_stencil(pb.get_property(sym!("stencil"))) else {
                    return error::misc("One_page_breaking::solve", "a paper system without a stencil: ~S", &[pb.value()]);
                };
                line_heights.push(stil.extent(Axis::Y).length());
            }
        }

        let mut lowest_bound = 0.0;
        for (i, line_height) in line_heights.iter().enumerate() {
            // Upstream reads past the end of line_posns if there are more
            // lines than positions.
            let Some(&line_posn) = line_posns.get(i) else {
                return error::misc("One_page_breaking::solve", "more lines than positions on the page", &[]);
            };
            let low_bound = line_height + line_posn;
            if low_bound > lowest_bound {
                lowest_bound = low_bound;
            }
        }

        // HANDLE LAST-BOTTOM-SPACING
        let last_bottom = paper.c_variable("last-bottom-spacing").unwrap_or(Value::UNDEFINED);

        let padding = read_spacing_alist(last_bottom, sym!("padding"));
        lowest_bound += to_double(padding)?;

        let basic_dist = read_spacing_alist(last_bottom, sym!("basic-distance"));
        let minimum_dist = read_spacing_alist(last_bottom, sym!("minimum-distance"));
        // scm_max
        let max_dist = lilypot_scheme::apply(lilypot_scheme::module::core_ref("max"), &[basic_dist, minimum_dist])?;

        // If the last line is a musical system get the distance between
        // its refpoint and its upper bound.  If it is a top level markup
        // its refpoint is 0.
        let mut refpoint_dist = Value::int(0);

        let lines_probs = page_pb.get_property(sym!("lines"));
        let Some(last_line_pb) = lines_probs.iter().last().and_then(as_prob) else {
            return error::misc("One_page_breaking::solve", "the last line of the page is not a paper system", &[]);
        };

        let refpoint_extent = last_line_pb.get_property(sym!("staff-refpoint-extent"));

        if let Some(extent) = refpoint_extent.as_pair()
            && number::is_number(extent.car())
        {
            refpoint_dist = number::mul(extent.car(), Value::int(-1))?;
        }

        let last_bottom_bound = to_double(number::add(lowest_line_pos, number::add(refpoint_dist, max_dist)?)?)?;
        if last_bottom_bound > lowest_bound {
            lowest_bound = last_bottom_bound;
        }

        // SET FINAL PAPER HEIGHT
        let Some(foot_stil) = as_stencil(page_pb.get_property(sym!("foot-stencil"))) else {
            return error::misc("One_page_breaking::solve", "a page without a foot stencil", &[]);
        };
        let foot_height = foot_stil.extent(Axis::Y).length();

        let top_margin = paper.c_variable("top-margin").unwrap_or(Value::UNDEFINED);
        let bottom_margin = paper.c_variable("bottom-margin").unwrap_or(Value::UNDEFINED);
        let margins = number::add(top_margin, bottom_margin)?;

        let ppr_height = number::add(margins, Value::real(lowest_bound + foot_height))?;

        paper.set_variable(sym!("paper-height"), ppr_height);

        // bottom-edge determines placement of footer (tagline, footnotes,
        // etc.)
        page_pb.set_property(sym!("bottom-edge"), number::sub(ppr_height, bottom_margin)?);

        Ok(pages)
    }
}

pub(crate) fn init() {}
