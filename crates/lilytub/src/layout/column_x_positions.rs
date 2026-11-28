//! `Column_x_positions`: the columns of one line and where line breaking
//! puts them (lily/column-x-positions.cc, lily/include/column-x-positions.hh).
//!
//! The type lives with the grob model, because `System::break_into_pieces`
//! consumes it; upstream's constructor is its `Default`.

pub use crate::grob::ColumnXPositions;
