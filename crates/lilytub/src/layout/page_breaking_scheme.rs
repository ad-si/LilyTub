//! The page breaking procedures a `\paper` block chooses from with its
//! `page-breaking` variable (lily/page-breaking-scheme.cc).

use lilytub_scheme::prim;

use crate::layout::minimal_page_breaking::MinimalPageBreaking;
use crate::layout::one_line_auto_height_breaking::OneLineAutoHeightBreaking;
use crate::layout::one_line_page_breaking::OneLinePageBreaking;
use crate::layout::one_page_breaking::OnePageBreaking;
use crate::layout::optimal_page_breaking::OptimalPageBreaking;
use crate::layout::page_breaking::PageBreaker;
use crate::layout::page_turn_page_breaking::PageTurnPageBreaking;
use crate::paper_book::PaperBook;
use crate::scm::assert_smob;

pub(crate) fn init() {
    prim!("ly:page-turn-breaking", 1, 0, false, |a| {
        let pb = assert_smob::<PaperBook>("ly_page_turn_breaking", 1, a[0], "Paper_book")?;
        PageTurnPageBreaking::new(pb)?.solve()
    });
    prim!("ly:optimal-breaking", 1, 0, false, |a| {
        let pb = assert_smob::<PaperBook>("ly_optimal_breaking", 1, a[0], "Paper_book")?;
        OptimalPageBreaking::new(pb)?.solve()
    });
    prim!("ly:minimal-breaking", 1, 0, false, |a| {
        let pb = assert_smob::<PaperBook>("ly_minimal_breaking", 1, a[0], "Paper_book")?;
        MinimalPageBreaking::new(pb)?.solve()
    });
    prim!("ly:one-page-breaking", 1, 0, false, |a| {
        let pb = assert_smob::<PaperBook>("ly_one_page_breaking", 1, a[0], "Paper_book")?;
        OnePageBreaking::new(pb)?.solve()
    });
    prim!("ly:one-line-breaking", 1, 0, false, |a| {
        let pb = assert_smob::<PaperBook>("ly_one_line_breaking", 1, a[0], "Paper_book")?;
        OneLinePageBreaking::new(pb)?.solve()
    });
    prim!("ly:one-line-auto-height-breaking", 1, 0, false, |a| {
        let pb = assert_smob::<PaperBook>("ly_one_line_auto_height_breaking", 1, a[0], "Paper_book")?;
        OneLineAutoHeightBreaking::new(pb)?.solve()
    });
}
