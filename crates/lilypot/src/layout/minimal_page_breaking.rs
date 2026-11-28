//! Page breaking without looking for optimal spacing: as many lines as
//! fit are stacked on a page before moving to the next one
//! (lily/minimal-page-breaking.cc).

use lilypot_scheme::R;

use crate::layout::page_breaking::{PageBreaker, PageBreaking, int_or};
use crate::paper_book::PaperBook;
use crate::warn;

pub struct MinimalPageBreaking {
    base: PageBreaking,
}

impl MinimalPageBreaking {
    pub fn new(pb: &'static PaperBook) -> R<MinimalPageBreaking> {
        Ok(MinimalPageBreaking { base: PageBreaking::new(pb, None, None)? })
    }
}

impl PageBreaker for MinimalPageBreaking {
    fn solve(&mut self) -> R {
        let base = &mut self.base;
        let end = base.last_break_position();

        warn::message("Calculating line breaks...", true, "");
        base.set_to_ideal_line_configuration(0, end)?;
        let division = base.current_configuration(0);
        base.break_into_pieces(0, end, &division)?;

        warn::message("Calculating page breaks...", true, "");
        let first_page_num = int_or(base.book.paper().c_variable("first-page-number"), 1);
        let res = base.pack_systems_on_least_pages(0, first_page_num)?;
        let lines = base.systems()?;
        base.make_pages(&res.systems_per_page, lines)
    }
}

pub(crate) fn init() {}
