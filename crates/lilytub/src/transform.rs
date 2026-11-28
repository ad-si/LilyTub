//! Affine transforms of the plane (lily/transform.cc,
//! lily/transform-scheme.cc).
//!
//! Applied to a point, the transform is
//!
//! ```text
//! [ xx xy x0 ]   [ x ]
//! [ yx yy y0 ] * [ y ]
//! [ 0  0  1  ]   [ 1 ]
//! ```
//!
//! Upstream stores the matrix in a `PangoMatrix` and uses Pango's matrix
//! functions; their arithmetic is reproduced here.  The y axis points
//! upwards, so positive angles rotate counterclockwise.

use lilytub_scheme::value::V;
use lilytub_scheme::{Object, R, Value, number, prim};

use crate::geometry::{Axis, Offset, offset_directed};
use crate::misc::contract;
use crate::scm::{assert_smob, assert_type, to_real};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    xx: f64,
    xy: f64,
    yx: f64,
    yy: f64,
    x0: f64,
    y0: f64,
}

impl Default for Transform {
    fn default() -> Transform {
        Transform::IDENTITY
    }
}

impl Transform {
    pub const IDENTITY: Transform = Transform { xx: 1.0, xy: 0.0, yx: 0.0, yy: 1.0, x0: 0.0, y0: 0.0 };

    /// From the matrix elements, in Pango's order.
    pub fn new(xx: f64, xy: f64, yx: f64, yy: f64, x0: f64, y0: f64) -> Transform {
        Transform { xx, xy, yx, yy, x0, y0 }
    }

    pub fn translation(p: Offset) -> Transform {
        Transform { x0: p[Axis::X], y0: p[Axis::Y], ..Transform::IDENTITY }
    }

    /// Rotation by `angle` degrees around `center`.
    pub fn rotation(angle: f64, center: Offset) -> Transform {
        // Like upstream, this does not use Pango's rotation, which is not
        // exact at multiples of 45 degrees.
        let d = offset_directed(angle);
        let mut t = Transform {
            xx: d[Axis::X],
            // Avoids -0.0.
            xy: 0.0 - d[Axis::Y],
            yx: d[Axis::Y],
            yy: d[Axis::X],
            x0: center[Axis::X],
            y0: center[Axis::Y],
        };
        let moved = t.apply(-center);
        t.x0 = moved[Axis::X];
        t.y0 = moved[Axis::Y];
        t
    }

    /// Changes this transform into: first `t`, then the original.
    pub fn concat(&mut self, t: &Transform) -> &mut Transform {
        let tmp = *self;
        self.xx = dot(tmp.xx, t.xx, tmp.xy, t.yx);
        self.xy = dot(tmp.xx, t.xy, tmp.xy, t.yy);
        self.yx = dot(tmp.yx, t.xx, tmp.yy, t.yx);
        self.yy = dot(tmp.yx, t.xy, tmp.yy, t.yy);
        self.x0 = tmp.x0 + dot(tmp.xx, t.x0, tmp.xy, t.y0);
        self.y0 = tmp.y0 + dot(tmp.yx, t.x0, tmp.yy, t.y0);
        self
    }

    /// Changes this transform into: first translate by `p`, then the
    /// original.
    pub fn translate(&mut self, p: Offset) -> &mut Transform {
        // Written like Pango's code, which adds the old offset last.
        let x0 = self.x0 + dot(self.xx, p[Axis::X], self.xy, p[Axis::Y]);
        let y0 = self.y0 + dot(self.yx, p[Axis::X], self.yy, p[Axis::Y]);
        self.x0 = x0;
        self.y0 = y0;
        self
    }

    pub fn rotate(&mut self, angle: f64, center: Offset) -> &mut Transform {
        self.concat(&Transform::rotation(angle, center))
    }

    pub fn scale(&mut self, xscale: f64, yscale: f64) -> &mut Transform {
        self.xx *= xscale;
        self.xy *= yscale;
        self.yx *= xscale;
        self.yy *= yscale;
        self
    }

    pub fn apply(&self, point: Offset) -> Offset {
        let new_x = dot(self.xx, point[Axis::X], self.xy, point[Axis::Y]);
        let new_y = dot(self.yx, point[Axis::X], self.yy, point[Axis::Y]);
        Offset::new(new_x + self.x0, new_y + self.y0)
    }

    /// The transform that first applies `t` and then this one.
    pub fn compose(&self, t: &Transform) -> Transform {
        let mut result = *self;
        result.concat(t);
        result
    }

    pub fn get_xx(&self) -> f64 {
        self.xx
    }
    pub fn get_xy(&self) -> f64 {
        self.xy
    }
    pub fn get_yx(&self) -> f64 {
        self.yx
    }
    pub fn get_yy(&self) -> f64 {
        self.yy
    }
    pub fn get_x0(&self) -> f64 {
        self.x0
    }
    pub fn get_y0(&self) -> f64 {
        self.y0
    }

    pub fn to_value(self) -> Value {
        Value::foreign(self)
    }
}

impl std::fmt::Display for Transform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[[{:.6} {:.6} {:.6}] [{:.6} {:.6} {:.6}]]", self.xx, self.xy, self.x0, self.yx, self.yy, self.y0)
    }
}

/// `a * b + c * d` in Pango's matrix functions, which the C compiler
/// contracts.
fn dot(a: f64, b: f64, c: f64, d: f64) -> f64 {
    contract(a, b, c * d)
}

/// A point given as a complex number.
fn complex_parts(v: Value) -> (f64, f64) {
    match v.view() {
        V::Complex(c) => (c.re, c.im),
        _ => (to_real(v, 0.0), 0.0),
    }
}

impl Object for Transform {
    fn type_name(&self) -> &'static str {
        "Transform"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str(&format!("#<Transform {self}>"));
    }
    /// A transform is a procedure applicable to another transform, a
    /// complex number or a pair of reals.
    fn apply(&self, this: Value, args: &[Value]) -> Option<R> {
        let &[arg] = args else {
            return Some(lilytub_scheme::error::wrong_num_args(this));
        };
        if let Some(tr) = as_transform(arg) {
            return Some(Ok(self.compose(tr).to_value()));
        }
        if number::is_number(arg) {
            let (re, im) = complex_parts(arg);
            let res = Transform::apply(self, Offset::new(re, im));
            return Some(lilytub_scheme::apply(
                lilytub_scheme::module::core_ref("make-rectangular"),
                &[Value::real(res[Axis::X]), Value::real(res[Axis::Y])],
            ));
        }
        if !is_real_pair(arg) {
            return Some(crate::scm::type_error("call", 1, arg, "pair of reals"));
        }
        Some(Ok(Transform::apply(self, Offset::from_value(arg)).to_value()))
    }
    fn is_procedure(&self) -> bool {
        true
    }
}

pub fn as_transform(v: Value) -> Option<&'static Transform> {
    v.downcast::<Transform>()
}

/// `is_scm<Offset>`.
fn is_real_pair(v: Value) -> bool {
    v.as_pair().is_some_and(|p| number::is_real(p.car()) && number::is_real(p.cdr()))
}

/// Applies the transform `trans` to `p` if it is one.
pub fn scm_transform_point(trans: Value, p: Offset) -> Offset {
    match as_transform(trans) {
        Some(t) => t.apply(p),
        None => p,
    }
}

/// `trans` composed with `t` if it is a transform, else `t`.
pub fn scm_transform(trans: Value, t: &Transform) -> Transform {
    match as_transform(trans) {
        Some(tp) => tp.compose(t),
        None => *t,
    }
}

fn optional(a: &[Value], i: usize) -> Option<Value> {
    a.get(i).copied().filter(|v| !v.is_undefined())
}

pub(crate) fn init() {
    crate::smob_predicate!("ly:transform?", Transform);

    prim!("ly:make-transform", 0, 6, false, |a| {
        const SUBR: &str = "ly_make_transform";
        let Some(xx) = optional(a, 0) else { return Ok(Transform::IDENTITY.to_value()) };
        for i in 0..4 {
            let v = optional(a, i).unwrap_or(Value::UNDEFINED);
            assert_type(number::is_real(v), SUBR, i + 1, v, "real number")?;
        }
        // The Scheme argument order is xx yx xy yy; the constructor's
        // follows Pango.
        let (yx, xy, yy) = (to_real(a[1], 0.0), to_real(a[2], 0.0), to_real(a[3], 0.0));
        let xx = to_real(xx, 0.0);
        let Some(x0) = optional(a, 4) else { return Ok(Transform::new(xx, xy, yx, yy, 0.0, 0.0).to_value()) };
        let y0 = optional(a, 5).unwrap_or(Value::UNDEFINED);
        assert_type(number::is_real(x0), SUBR, 5, x0, "real number")?;
        assert_type(number::is_real(y0), SUBR, 6, y0, "real number")?;
        Ok(Transform::new(xx, xy, yx, yy, to_real(x0, 0.0), to_real(y0, 0.0)).to_value())
    });
    prim!("ly:make-scaling", 1, 1, false, |a| {
        const SUBR: &str = "ly_make_scaling";
        let scale = a[0];
        let Some(scaley) = optional(a, 1) else {
            if scale.is_pair() {
                assert_type(is_real_pair(scale), SUBR, 1, scale, "pair of reals")?;
                let xy = Offset::from_value(scale);
                return Ok(Transform::new(xy[Axis::X], 0.0, 0.0, xy[Axis::Y], 0.0, 0.0).to_value());
            }
            assert_type(number::is_number(scale), SUBR, 1, scale, "number")?;
            // A complex number scales and rotates; 0.0 - im avoids -0.0.
            let (re, im) = complex_parts(scale);
            return Ok(Transform::new(re, im, 0.0 - im, re, 0.0, 0.0).to_value());
        };
        assert_type(number::is_real(scale), SUBR, 1, scale, "real number")?;
        assert_type(number::is_real(scaley), SUBR, 2, scaley, "real number")?;
        Ok(Transform::new(to_real(scale, 0.0), 0.0, 0.0, to_real(scaley, 0.0), 0.0, 0.0).to_value())
    });
    prim!("ly:make-rotation", 1, 1, false, |a| {
        assert_type(number::is_real(a[0]), "ly_make_rotation", 1, a[0], "real number")?;
        let center = match optional(a, 1) {
            Some(c) => {
                assert_type(is_real_pair(c), "ly_make_rotation", 2, c, "pair of reals")?;
                Offset::from_value(c)
            }
            None => Offset::new(0.0, 0.0),
        };
        Ok(Transform::rotation(to_real(a[0], 0.0), center).to_value())
    });
    prim!("ly:make-translation", 1, 1, false, |a| {
        const SUBR: &str = "ly_make_translation";
        let x = a[0];
        if let Some(y) = optional(a, 1) {
            assert_type(number::is_real(x), SUBR, 1, x, "real number")?;
            assert_type(number::is_real(y), SUBR, 2, y, "real number")?;
            return Ok(Transform::translation(Offset::new(to_real(x, 0.0), to_real(y, 0.0))).to_value());
        }
        if number::is_number(x) {
            let (re, im) = complex_parts(x);
            return Ok(Transform::translation(Offset::new(re, im)).to_value());
        }
        assert_type(is_real_pair(x), SUBR, 1, x, "pair of reals")?;
        Ok(Transform::translation(Offset::from_value(x)).to_value())
    });
    prim!("ly:transform->list", 1, 0, false, |a| {
        let tr = assert_smob::<Transform>("ly_transform_2_list", 1, a[0], "Transform")?;
        Ok(Value::list(&[tr.xx, tr.yx, tr.xy, tr.yy, tr.x0, tr.y0].map(Value::real)))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composition() {
        let mut t = Transform::IDENTITY;
        t.translate(Offset::new(1.0, 2.0)).scale(2.0, 3.0);
        // First scale, then translate.
        assert_eq!(t.apply(Offset::new(1.0, 1.0)), Offset::new(3.0, 5.0));
        let r = Transform::rotation(90.0, Offset::new(0.0, 0.0));
        assert_eq!(r.apply(Offset::new(1.0, 0.0)), Offset::new(0.0, 1.0));
        let about = Transform::rotation(180.0, Offset::new(1.0, 1.0));
        assert_eq!(about.apply(Offset::new(0.0, 0.0)), Offset::new(2.0, 2.0));
        assert_eq!(r.compose(&Transform::translation(Offset::new(1.0, 0.0))).apply(Offset::new(0.0, 0.0)), Offset::new(0.0, 1.0));
    }
}
