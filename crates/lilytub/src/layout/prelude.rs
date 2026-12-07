//! What almost every layout module needs.

pub use lilytub_scheme::{apply, intern, number};

pub use crate::bezier::Bezier;
pub use crate::context::Context;
pub use crate::duration::Duration;
pub use crate::font::FontMetric;
pub use crate::geometry::{
  Axis, Box, CENTER, DOWN, Direction, Drul, Interval, LEFT, Offset, RIGHT,
  START, STOP, UP,
};
pub use crate::grob::{
  Grob, GrobArray, IntervalT, Item, PaperColumn, RankInterval, Slice, Spanner,
  System, pointer_group_interface,
};
pub use crate::moment::Moment;
pub use crate::output_def::OutputDef;
pub use crate::pitch::Pitch;
pub use crate::prob::Prob;
pub use crate::rational::Rational;
pub use crate::scm::{
  assert_smob, assert_type, to_bool, to_i32, to_i64, to_rational, to_real,
  type_error,
};
pub use crate::skyline::{Skyline, SkylinePair};
pub use crate::spring::Spring;
pub use crate::stencil::Stencil;
pub use crate::{lily, warn};

use lilytub_scheme::R;

/// The error raised by a function whose upstream code has not been ported
/// yet; `function` is the upstream name, e.g. `Stem::get_beam`.
pub fn unported<T>(function: &str) -> R<T> {
  lilytub_scheme::error::misc(
    function,
    &format!("{function} is not implemented in LilyTub yet"),
    &[],
  )
}
