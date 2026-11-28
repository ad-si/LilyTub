//! A somewhat unconventional page breaking algorithm: every score is put
//! on a single page, whose width is enough to fit the entire score on one
//! line (lily/one-line-page-breaking.cc).

use lilypot_scheme::{R, Value, sym};

use crate::geometry::Axis;
use crate::layout::page_breaking::{PageBreaker, PageBreaking};
use crate::layout::page_spacing::max;
use crate::paper_book::PaperBook;
use crate::scm::to_real;
use crate::simple_spacer::get_line_configuration;

pub struct OneLinePageBreaking {
    base: PageBreaking,
}

impl OneLinePageBreaking {
    pub fn new(pb: &'static PaperBook) -> R<OneLinePageBreaking> {
        Ok(OneLinePageBreaking { base: PageBreaking::new(pb, None, None)? })
    }

    pub(crate) fn base(&self) -> &PageBreaking {
        &self.base
    }

    /// Line breaks and page breaks are ignored, and the paper-width
    /// setting in the paper block is modified to fit the music.  The
    /// height of the tallest system is added to `max_height` if it is
    /// larger.
    pub(crate) fn solve_and_provide_max_height(&mut self, max_height: &mut f64) -> R {
        let base = &self.base;
        let mut max_width = 0.0;
        let mut all_pages: Vec<Value> = Vec::new();
        for spec in &base.system_specs {
            if let Some(ps) = spec.pscore {
                let cols = ps.root_system().used_columns()?;

                // No indent, "infinite" line width, ragged.
                let pos = get_line_configuration(&cols, f64::MAX, 0.0, true)?;
                let positions = vec![pos];

                ps.root_system().break_into_pieces(&positions)?;
                ps.root_system().do_break_substitution_and_fixup_refpoints()?;
                let Some(system) = ps.root_system().broken_intos().first().copied() else {
                    return lilypot_scheme::error::misc("One_line_page_breaking::solve", "a score that was not broken into a line", &[]);
                };

                let lines_per_page = vec![1];
                let systems = Value::list(&[system.self_scm()]);
                let pages = base.make_pages(&lines_per_page, systems)?;

                max_width = max(max_width, system.extent(Some(system.grob()), Axis::X)?.length());
                *max_height = max(*max_height, system.extent(Some(system.grob()), Axis::Y)?.length());
                all_pages.push(pages.car()?);
            }
            // Upstream unprotects the titles here, because this algorithm
            // does not call Page_breaking::systems; they are left out.
        }

        // Alter paper-width so that it is large enough to fit every system.
        // TODO upstream: it might be nice to allow different pages to have
        // different widths.  This would need support in the backends.
        let paper = base.book.paper();
        let right_margin = to_real(paper.c_variable("right-margin").unwrap_or(Value::UNDEFINED), 0.0);
        let left_margin = to_real(paper.c_variable("left-margin").unwrap_or(Value::UNDEFINED), 0.0);
        let width = max_width + right_margin + left_margin;
        paper.set_variable(sym!("paper-width"), Value::real(width));

        Ok(Value::list(&all_pages))
    }
}

impl PageBreaker for OneLinePageBreaking {
    fn solve(&mut self) -> R {
        let mut unused_max_height = 0.0;
        self.solve_and_provide_max_height(&mut unused_max_height)
    }
}

pub(crate) fn init() {}
