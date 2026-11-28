//! Units of length (lily/include/dimensions.hh, lily/dimensions-scheme.cc).
//! The internal unit is the millimetre.

use lilytub_scheme::{Value, number, prim};

use crate::scm::{assert_type, to_real};

pub const INCH_TO_PT: f64 = 72.270;
pub const CM_TO_PT: f64 = INCH_TO_PT / 2.54;
pub const MM_TO_PT: f64 = CM_TO_PT / 10.0;
pub const PT_TO_PT: f64 = 1.0;
pub const INCH_TO_BP: f64 = 72.0;
pub const BIGPOINT_TO_POINT: f64 = INCH_TO_PT / INCH_TO_BP;
pub const CHAR_TO_PT: f64 = 1.0;
pub const PT_TO_MM: f64 = 1.0 / MM_TO_PT;

pub const POINT_CONSTANT: f64 = 1.0 * (PT_TO_PT * PT_TO_MM);
pub const INCH_CONSTANT: f64 = 1.0 * (INCH_TO_PT * PT_TO_MM);
pub const CM_CONSTANT: f64 = 1.0 * (CM_TO_PT * PT_TO_MM);
pub const MM_CONSTANT: f64 = 1.0 * (MM_TO_PT * PT_TO_MM);
pub const BIGPOINT_CONSTANT: f64 = 1.0 * (BIGPOINT_TO_POINT * PT_TO_MM);

pub(crate) fn init() {
    macro_rules! unit {
        ($name:literal, $subr:literal, $constant:expr) => {
            prim!($name, 1, 0, false, |a| {
                assert_type(number::is_number(a[0]), $subr, 1, a[0], "number")?;
                Ok(Value::real($constant * to_real(a[0], 0.0)))
            });
        };
    }
    unit!("ly:pt", "ly_pt", POINT_CONSTANT);
    unit!("ly:cm", "ly_cm", CM_CONSTANT);
    unit!("ly:inch", "ly_inch", INCH_CONSTANT);
    unit!("ly:mm", "ly_mm", MM_CONSTANT);
    unit!("ly:bp", "ly_bp", BIGPOINT_CONSTANT);
}
