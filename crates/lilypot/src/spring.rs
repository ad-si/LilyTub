//! Springs (lily/spring.cc, lily/spring-smob.cc).
//!
//! Springs help chains of objects, such as the notes in a line of music,
//! distribute themselves evenly.  Each spring decides the length from the
//! reference point of one object to that of the next, based on a force
//! applied to the entire chain:
//!
//! ```text
//! length = max (ideal_distance + force * inverse_strength, min_distance)
//! ```
//!
//! where the inverse strength (the flexibility) can differ for stretching
//! and for compressing.  Typically the force ranges from about -1 to
//! about 1, though there are no set limits.

use std::cell::Cell;
use std::ops::MulAssign;

use lilypot_scheme::{Object, R, Value, error, number, prim, sym};

use crate::misc::contract;
use crate::scm::{assert_smob, assert_type};
use crate::{smob_predicate, warn};

/// `std::max`: unlike `f64::max`, the result is `a` if either is NaN.
pub(crate) fn max(a: f64, b: f64) -> f64 {
    if a < b { b } else { a }
}

/// `scm_to_double`: the value of a real number; anything else is an error.
pub(crate) fn to_double(v: Value) -> R<f64> {
    match number::to_f64(v) {
        Some(x) => Ok(x),
        None => error::scm_error(
            sym!("wrong-type-arg"),
            "",
            "Wrong type (expecting ~A): ~S",
            Value::list(&[Value::str("real number"), v]),
            Value::list(&[v]),
        ),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    ideal_distance: f64,
    min_distance: f64,
    inverse_stretch_strength: f64,
    inverse_compress_strength: f64,

    /// Derived: the force below which the length is constant.
    blocking_force: f64,
}

/// Upstream's argumentless constructor: all parameters are 1.
impl Default for Spring {
    fn default() -> Spring {
        let mut s = Spring {
            ideal_distance: 1.0,
            min_distance: 1.0,
            inverse_stretch_strength: 1.0,
            inverse_compress_strength: 1.0,
            blocking_force: 0.0,
        };
        s.update_blocking_force();
        s
    }
}

impl Spring {
    pub fn new(dist: f64, min_dist: f64) -> Spring {
        let mut s = Spring {
            ideal_distance: 1.0,
            min_distance: 1.0,
            inverse_stretch_strength: 1.0,
            inverse_compress_strength: 1.0,
            blocking_force: 0.0,
        };
        s.set_ideal_distance(dist);
        s.set_min_distance(min_dist);
        s.set_default_strength();
        s.update_blocking_force();
        s
    }

    pub fn ideal_distance(&self) -> f64 {
        self.ideal_distance
    }

    pub fn min_distance(&self) -> f64 {
        self.min_distance
    }

    pub fn inverse_stretch_strength(&self) -> f64 {
        self.inverse_stretch_strength
    }

    pub fn inverse_compress_strength(&self) -> f64 {
        self.inverse_compress_strength
    }

    pub fn blocking_force(&self) -> f64 {
        self.blocking_force
    }

    /// The blocking force is the force below which `length (force)` is
    /// constant, and above which it varies according to the inverse
    /// strengths, which are assumed to be non-negative.
    /// `SimpleSpacer::compress_line` depends on this.
    fn update_blocking_force(&mut self) {
        if self.min_distance > self.ideal_distance {
            if self.inverse_stretch_strength > 0.0 {
                self.blocking_force = (self.min_distance - self.ideal_distance) / self.inverse_stretch_strength;
            } else {
                // Conceptually this should be +inf, but 0.0 meets the
                // requirements of the spacer and creates fewer cases of
                // 0.0 * inf to handle.
                self.blocking_force = 0.0;
            }
        } else if self.inverse_compress_strength > 0.0 {
            self.blocking_force = (self.min_distance - self.ideal_distance) / self.inverse_compress_strength;
        } else {
            self.blocking_force = 0.0;
        }
    }

    /// Upstream's `operator>`: compares the blocking forces.
    pub fn greater_than(&self, other: &Spring) -> bool {
        self.blocking_force > other.blocking_force
    }

    pub fn set_ideal_distance(&mut self, d: f64) {
        if d < 0.0 || !d.is_finite() {
            warn::programming_error("insane spring distance requested, ignoring it", "");
        } else {
            self.ideal_distance = d;
            self.update_blocking_force();
        }
    }

    pub fn set_min_distance(&mut self, d: f64) {
        if d < 0.0 || !d.is_finite() {
            warn::programming_error("insane spring min_distance requested, ignoring it", "");
        } else {
            self.min_distance = d;
            self.update_blocking_force();
        }
    }

    pub fn ensure_min_distance(&mut self, d: f64) {
        self.set_min_distance(max(d, self.min_distance));
    }

    pub fn set_inverse_stretch_strength(&mut self, f: f64) {
        if !f.is_finite() || f < 0.0 {
            warn::programming_error("insane spring constant", "");
        } else {
            self.inverse_stretch_strength = f;
        }
        self.update_blocking_force();
    }

    pub fn set_inverse_compress_strength(&mut self, f: f64) {
        if !f.is_finite() || f < 0.0 {
            warn::programming_error("insane spring constant", "");
        } else {
            self.inverse_compress_strength = f;
        }
        self.update_blocking_force();
    }

    /// Raises the minimum distance to the length the spring has under
    /// the force `f`.
    pub fn set_blocking_force(&mut self, f: f64) {
        if !f.is_finite() {
            warn::programming_error("insane blocking force", "");
            return;
        }

        self.blocking_force = f64::NEG_INFINITY;
        self.min_distance = self.length(f);
        self.update_blocking_force();
    }

    pub fn set_default_strength(&mut self) {
        self.set_default_stretch_strength();
        self.set_default_compress_strength();
    }

    pub fn set_default_compress_strength(&mut self) {
        self.inverse_compress_strength =
            if self.ideal_distance >= self.min_distance { self.ideal_distance - self.min_distance } else { 0.0 };
        self.update_blocking_force();
    }

    // Unlike the compress strength, this does not update the blocking
    // force, as upstream.
    pub fn set_default_stretch_strength(&mut self) {
        self.inverse_stretch_strength = self.ideal_distance;
    }

    pub fn length(&self, f: f64) -> f64 {
        let mut force = max(f, self.blocking_force);
        let inv_k = if force < 0.0 { self.inverse_compress_strength } else { self.inverse_stretch_strength };

        if force.is_infinite() {
            // This only happens for +inf; -inf is impossible, as the
            // blocking force is finite.
            warn::programming_error("cruelty to springs", "");
            force = 0.0;
        }

        // If the minimum distance is larger than the ideal distance but
        // the spring is fixed, inv_k is zero and the result must be the
        // minimum distance.
        max(self.min_distance, contract(force, inv_k, self.ideal_distance))
    }

    /// Wraps a copy as a Scheme object (`smobbed_copy`).
    pub fn to_value(self) -> Value {
        Value::foreign(SpringObject(Cell::new(self)))
    }

    /// `unsmob<Spring>`, as a copy.
    pub fn from_value(v: Value) -> Option<Spring> {
        v.downcast::<SpringObject>().map(|s| s.0.get())
    }
}

/// Scales a spring, but in a way that does not violate its minimum
/// distance.
impl MulAssign<f64> for Spring {
    fn mul_assign(&mut self, r: f64) {
        self.ideal_distance = max(self.min_distance, self.ideal_distance * r);
        self.inverse_compress_strength = max(0.0, self.ideal_distance - self.min_distance);
        self.inverse_stretch_strength *= r;
        self.update_blocking_force();
    }
}

/// Merges springs, basically by averaging them, but leaves a little
/// headroom above the largest minimum distance so that things do not get
/// too cramped.
pub fn merge_springs(springs: &[Spring]) -> Spring {
    let mut avg_distance = 0.0;
    let mut min_distance = 0.0;
    let mut avg_stretch = 0.0;
    let mut avg_compress = 0.0;

    for s in springs {
        avg_distance += s.ideal_distance();
        avg_stretch += s.inverse_stretch_strength();
        avg_compress += 1.0 / s.inverse_compress_strength();
        min_distance = max(s.min_distance(), min_distance);
    }

    avg_stretch /= springs.len() as f64;
    avg_compress /= springs.len() as f64;
    avg_distance /= springs.len() as f64;
    avg_distance = max(min_distance + 0.3, avg_distance);

    let mut ret = Spring::new(avg_distance, min_distance);
    ret.set_inverse_stretch_strength(avg_stretch);
    ret.set_inverse_compress_strength(1.0 / avg_compress);

    ret
}

/// A spring as a Scheme object.  The `ly:spring-set-...!` procedures
/// change it in place, hence the cell.  Two spring objects are `equal?`
/// only if they are the same object.
pub struct SpringObject(Cell<Spring>);

impl Object for SpringObject {
    fn type_name(&self) -> &'static str {
        "Spring"
    }
}

fn spring_arg(subr: &str, pos: usize, v: Value) -> R<&'static SpringObject> {
    assert_smob(subr, pos, v, "Spring")
}

pub(crate) fn init() {
    smob_predicate!("ly:spring?", SpringObject);
    prim!("ly:make-spring", 2, 0, false, |a| {
        assert_type(number::is_number(a[0]), "ly_make_spring", 1, a[0], "number")?;
        assert_type(number::is_number(a[1]), "ly_make_spring", 2, a[1], "number")?;
        Ok(Spring::new(to_double(a[0])?, to_double(a[1])?).to_value())
    });
    prim!("ly:spring-set-inverse-compress-strength!", 2, 0, false, |a| {
        const SUBR: &str = "ly_spring_set_inverse_compress_strength_x";
        let object = spring_arg(SUBR, 1, a[0])?;
        assert_type(number::is_number(a[1]), SUBR, 2, a[1], "number")?;
        let mut s = object.0.get();
        s.set_inverse_compress_strength(to_double(a[1])?);
        object.0.set(s);
        Ok(s.to_value())
    });
    prim!("ly:spring-set-inverse-stretch-strength!", 2, 0, false, |a| {
        const SUBR: &str = "ly_spring_set_inverse_stretch_strength_x";
        let object = spring_arg(SUBR, 1, a[0])?;
        assert_type(number::is_number(a[1]), SUBR, 2, a[1], "number")?;
        let mut s = object.0.get();
        s.set_inverse_stretch_strength(to_double(a[1])?);
        object.0.set(s);
        Ok(s.to_value())
    });
}

/// Support for replaying the scenarios of
/// `crates/lilypot/tests/cxx/harness.cc`, which records what upstream's
/// classes compute; see `run.sh` there.
#[cfg(test)]
pub(crate) mod harness {
    use std::fmt::Write;

    /// The pseudo-random numbers of the harness.
    pub struct Rng {
        s: u64,
    }

    impl Rng {
        pub fn new(seed: i32) -> Rng {
            Rng { s: (seed as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(1) }
        }

        fn next(&mut self) -> u32 {
            self.s = self.s.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (self.s >> 33) as u32
        }

        /// An integer from 0 up to `n - 1`.
        pub fn below(&mut self, n: u32) -> u32 {
            self.next() % n
        }

        /// A multiple of `1 / denom` from `-range / denom` to `range / denom`.
        pub fn grid(&mut self, range: i32, denom: f64) -> f64 {
            let k = self.below((2 * range + 1) as u32) as i32 - range;
            f64::from(k) / denom
        }
    }

    /// Appends the bit pattern of `x`, or `nan` whatever the sign of a NaN.
    pub fn num(out: &mut String, x: f64) {
        if x.is_nan() {
            out.push_str(" nan");
        } else {
            let _ = write!(out, " {:016x}", x.to_bits());
        }
    }

    pub fn flag(out: &mut String, b: bool) {
        out.push_str(if b { " 1" } else { " 0" });
    }

    /// Runs each scenario listed in `expected` (lines of seed, FNV-1a
    /// digest and length of the results) and compares.  Seed -1 stands for
    /// the special cases.
    pub fn check(section: &str, expected: &str, scenario: impl Fn(i32) -> String) {
        // The scenarios provoke many warnings; keep them out of the test output.
        crate::warn::set_loglevel(crate::warn::LOGLEVEL_NONE);
        let mut count = 0;
        for line in expected.lines() {
            let fields: Vec<&str> = line.split(' ').collect();
            let seed: i32 = fields[0].parse().expect("seed");
            let digest = u64::from_str_radix(fields[1], 16).expect("digest");
            let len: usize = fields[2].parse().expect("length");

            let text = scenario(seed);
            let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, c| (h ^ u64::from(c)).wrapping_mul(0x0100_0000_01b3));
            if hash != digest || text.len() != len {
                let path = std::env::temp_dir().join(format!("lilypot-{section}-{seed}.txt"));
                let _ = std::fs::write(&path, &text);
                panic!(
                    "{section} scenario {seed} differs from upstream; see {} and the output of `harness {section} full`",
                    path.display()
                );
            }
            count += 1;
        }
        assert!(count > 0, "no scenarios for {section}");
    }
}

#[cfg(test)]
mod tests {
    use super::harness::{Rng, check, flag, num};
    use super::*;

    fn dump(out: &mut String, tag: &str, s: &Spring) {
        out.push_str(tag);
        num(out, s.ideal_distance());
        num(out, s.min_distance());
        num(out, s.inverse_stretch_strength());
        num(out, s.inverse_compress_strength());
        num(out, s.blocking_force());
        out.push('\n');
    }

    /// Mostly ordinary values, sometimes ones that the setters must refuse.
    fn spring_value(r: &mut Rng) -> f64 {
        match r.below(16) {
            0 => 0.0,
            1 => -1.5,
            2 => f64::INFINITY,
            3 => f64::NEG_INFINITY,
            4 => f64::NAN,
            5 => 1e300,
            6 => r.grid(40, 7.0),
            _ => f64::from(r.below(41)) / 8.0,
        }
    }

    fn random_spring(r: &mut Rng) -> Spring {
        let ideal = spring_value(r);
        let min_dist = spring_value(r);
        Spring::new(ideal, min_dist)
    }

    fn special_cases() -> String {
        let mut out = String::new();
        dump(&mut out, "default", &Spring::default());
        dump(&mut out, "zero", &Spring::new(0.0, 0.0));
        dump(&mut out, "blocked", &Spring::new(1.0, 2.0));
        let mut fixed = Spring::new(1.0, 2.0);
        fixed.set_inverse_stretch_strength(0.0);
        dump(&mut out, "fixed", &fixed);
        out.push_str("fixed-lengths");
        num(&mut out, fixed.length(-1.0));
        num(&mut out, fixed.length(10.0));
        num(&mut out, fixed.length(f64::INFINITY));
        out.push('\n');
        out
    }

    fn scenario(seed: i32) -> String {
        if seed < 0 {
            return special_cases();
        }
        let mut r = Rng::new(seed);
        let mut out = String::new();

        let mut s = random_spring(&mut r);
        dump(&mut out, "new", &s);
        for _ in 0..8 {
            let op = r.below(8);
            let v = spring_value(&mut r);
            match op {
                0 => s *= v,
                1 => s.set_blocking_force(v),
                2 => s.ensure_min_distance(v),
                3 => s.set_inverse_stretch_strength(v),
                4 => s.set_inverse_compress_strength(v),
                5 => s.set_default_strength(),
                6 => s.set_min_distance(v),
                _ => s.set_ideal_distance(v),
            }
            out.push_str(&format!("op {op} "));
            dump(&mut out, "state", &s);
            out.push_str("lengths");
            num(&mut out, s.length(v));
            num(&mut out, s.length(f64::NEG_INFINITY));
            num(&mut out, s.length(-0.5));
            num(&mut out, s.length(0.0));
            num(&mut out, s.length(0.75));
            out.push('\n');
        }

        let count = r.below(5);
        let springs: Vec<Spring> = (0..count).map(|_| random_spring(&mut r)).collect();
        dump(&mut out, "merged", &merge_springs(&springs));
        let t = random_spring(&mut r);
        out.push_str("greater");
        flag(&mut out, s.greater_than(&t));
        flag(&mut out, t.greater_than(&s));
        out.push('\n');
        out
    }

    #[test]
    fn agrees_with_upstream() {
        check("spring", include_str!("../tests/cxx/spring.expected"), scenario);
    }

    #[test]
    fn defaults() {
        let s = Spring::default();
        assert_eq!((s.ideal_distance(), s.min_distance(), s.blocking_force()), (1.0, 1.0, 0.0));
        let s = Spring::new(3.0, 1.0);
        assert_eq!((s.inverse_stretch_strength(), s.inverse_compress_strength(), s.blocking_force()), (3.0, 2.0, -1.0));
        assert_eq!((s.length(-2.0), s.length(-0.5), s.length(0.0), s.length(1.0)), (1.0, 2.0, 3.0, 6.0));
    }

    #[test]
    fn scheme_object() {
        let v = Spring::new(2.0, 1.0).to_value();
        assert_eq!(Spring::from_value(v), Some(Spring::new(2.0, 1.0)));
        assert_eq!(Spring::from_value(Value::fixnum(1)), None);
        assert_eq!(lilypot_scheme::write_string(v), "#<Spring>");
        // Only the same object is equal?, as upstream.
        assert!(lilypot_scheme::equal(v, v));
        assert!(!lilypot_scheme::equal(v, Spring::new(2.0, 1.0).to_value()));
    }
}
