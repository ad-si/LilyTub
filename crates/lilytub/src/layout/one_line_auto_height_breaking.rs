//! Like one-line page breaking, but the paper-height setting in the paper
//! block is also modified to fit the music
//! (lily/one-line-auto-height-breaking.cc).

use lilytub_scheme::{R, Value, sym};

use crate::layout::one_line_page_breaking::OneLinePageBreaking;
use crate::layout::page_breaking::PageBreaker;
use crate::paper_book::PaperBook;
use crate::scm::to_real;

pub struct OneLineAutoHeightBreaking {
  base: OneLinePageBreaking,
}

impl OneLineAutoHeightBreaking {
  pub fn new(pb: &'static PaperBook) -> R<OneLineAutoHeightBreaking> {
    Ok(OneLineAutoHeightBreaking {
      base: OneLinePageBreaking::new(pb)?,
    })
  }
}

impl PageBreaker for OneLineAutoHeightBreaking {
  fn solve(&mut self) -> R {
    let mut max_height = 0.0;
    let pages = self.base.solve_and_provide_max_height(&mut max_height)?;

    // Alter paper-height so that it fits the height of the tallest
    // system.
    let paper = self.base.base().book.paper();
    let top_margin = to_real(
      paper.c_variable("top-margin").unwrap_or(Value::UNDEFINED),
      0.0,
    );
    let bottom_margin = to_real(
      paper
        .c_variable("bottom-margin")
        .unwrap_or(Value::UNDEFINED),
      0.0,
    );
    let height = max_height + top_margin + bottom_margin;
    paper.set_variable(sym!("paper-height"), Value::real(height));

    Ok(pages)
  }
}

pub(crate) fn init() {}
