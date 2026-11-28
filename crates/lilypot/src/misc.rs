//! Small numeric helpers (lily/misc.cc, lily/least-squares.cc,
//! lily/interval-minefield.cc).

use crate::geometry::{Axis, CENTER, DOWN, Direction, Interval, Offset, UP};
use crate::warn;

/// Rounds towards the direction: down for a negative direction, else up.
pub fn directed_round(f: f64, d: Direction) -> f64 {
    if d < CENTER { f.floor() } else { f.ceil() }
}

/// 0 at `threshold`, 1 at 0, with 1/x falloff.
pub fn peak_around(epsilon: f64, threshold: f64, x: f64) -> f64 {
    if x < 0.0 {
        return 1.0;
    }
    f64::max(-epsilon * (x - threshold) / ((x + epsilon) * threshold), 0.0)
}

/// 0 at 0, 1 at `standard_x`, and increasing thereafter.
pub fn convex_amplifier(standard_x: f64, increase_factor: f64, x: f64) -> f64 {
    ((increase_factor * x / standard_x).exp() - 1.0) / (increase_factor.exp() - 1.0)
}

/// Fits `y = coef * x + offset` to the points; returns `(coef, offset)`.
pub fn minimise_least_squares(input: &[Offset]) -> (f64, f64) {
    let mut sx = 0.0;
    let mut sy = 0.0;
    let mut sqx = 0.0;
    let mut sxy = 0.0;
    for p in input {
        let x = p[Axis::X];
        let y = p[Axis::Y];
        sx += x;
        sy += y;
        // `sqr (x)` is not fused into the sum, `x * y` is.
        sqx += x * x;
        sxy = contract(x, y, sxy);
    }
    let count = input.len() as f64;
    let den = contract_mul_sub(count, sqx, sx * sx);
    if count == 0.0 || den == 0.0 {
        warn::programming_error(
            "minimise_least_squares ():  Nothing to minimise\nThis means that vertical spacing is triggered\nbefore line breaking\n",
            "",
        );
        (0.0, if count != 0.0 { sy / count } else { 0.0 })
    } else {
        let coef = contract_mul_sub(count, sxy, sx * sy) / den;
        (coef, contract_sub_mul(sy, coef, sx) / count)
    }
}

/// `a * b + c` as C compilers translate it by default (`-ffp-contract=on`):
/// fused into one multiply-add, rounded once, on arm64, but not on
/// x86-64, whose baseline has no such instruction.  For expressions that
/// LilyPond's (or Pango's) binary is known to contract; where the C++ has
/// `p * q + r * s`, Clang fuses the left product: `contract(p, q, r * s)`.
#[inline]
pub fn contract(a: f64, b: f64, c: f64) -> f64 {
    if cfg!(target_arch = "aarch64") { a.mul_add(b, c) } else { a * b + c }
}

/// `a * b - c`, contracted like [`contract`] (arm64 `fnmsub`).
#[inline]
pub fn contract_mul_sub(a: f64, b: f64, c: f64) -> f64 {
    if cfg!(target_arch = "aarch64") { a.mul_add(b, -c) } else { a * b - c }
}

/// `c - a * b`, contracted like [`contract`] (arm64 `fmsub`).
#[inline]
pub fn contract_sub_mul(c: f64, a: f64, b: f64) -> f64 {
    if cfg!(target_arch = "aarch64") { (-a).mul_add(b, c) } else { c - a * b }
}

/// `linear_interpolate` (lily/include/misc.hh): the value at `x` of the
/// line through `(x1, y1)` and `(x2, y2)`.
pub fn linear_interpolate(x: f64, x1: f64, x2: f64, y1: f64, y2: f64) -> f64 {
    contract((x2 - x) / (x2 - x1), y1, (x - x1) / (x2 - x1) * y2)
}

/// `normalize` (lily/include/misc.hh): where `x` lies between `x1` (0) and
/// `x2` (1).
pub fn normalize(x: f64, x1: f64, x2: f64) -> f64 {
    (x - x1) / (x2 - x1)
}

/// `round_halfway_up` (flower/libc-extension.cc): rounds to the nearest
/// integer; halfway cases go up, also negative ones.
pub fn round_halfway_up(x: f64) -> f64 {
    (x - 0.5).floor() + 1.0
}

/// Finds placements for something of a given bulk (e.g. a beam end)
/// outside a set of forbidden intervals.
pub struct IntervalMinefield {
    forbidden_intervals: Vec<Interval>,
    feasible_placements: Interval,
    bulk: f64,
}

impl IntervalMinefield {
    pub fn new(feasible_placements: Interval, bulk: f64) -> IntervalMinefield {
        IntervalMinefield { forbidden_intervals: Vec::new(), feasible_placements, bulk }
    }

    pub fn add_forbidden_interval(&mut self, forbidden: Interval) {
        self.forbidden_intervals.push(forbidden);
    }

    pub fn feasible_placements(&self) -> Interval {
        self.feasible_placements
    }

    /// Pushes each end of the feasible placements out of the forbidden
    /// intervals it collides with, repeating until nothing moves.
    pub fn solve(&mut self) {
        let epsilon = 1.0e-10;
        loop {
            let mut dirty = false;
            for i in 0..self.forbidden_intervals.len() {
                let forbidden = self.forbidden_intervals[i];
                for d in [DOWN, UP] {
                    let at = self.feasible_placements.at(d);
                    let mut feasible_widened = Interval::new(at, at);
                    feasible_widened.widen(self.bulk / 2.0);
                    if forbidden.at(d) == d.sign() * f64::INFINITY {
                        *self.feasible_placements.at_mut(d) = d.sign() * f64::INFINITY;
                    } else if forbidden.contains(feasible_widened.at(d))
                        || forbidden.contains(feasible_widened.at(-d))
                        || feasible_widened.contains(forbidden.at(d))
                        || feasible_widened.contains(forbidden.at(-d))
                    {
                        *self.feasible_placements.at_mut(d) = contract(d.sign(), epsilon + self.bulk / 2.0, forbidden.at(d));
                        dirty = true;
                    }
                }
            }
            if !dirty {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_and_curves() {
        assert_eq!(directed_round(1.5, UP), 2.0);
        assert_eq!(directed_round(1.5, DOWN), 1.0);
        assert_eq!(directed_round(1.5, CENTER), 2.0);
        assert_eq!(peak_around(0.1, 1.0, -1.0), 1.0);
        assert_eq!(peak_around(0.1, 1.0, 1.0), 0.0);
        assert_eq!(peak_around(0.1, 1.0, 2.0), 0.0);
        assert_eq!(convex_amplifier(2.0, 1.0, 2.0), 1.0);
        assert_eq!(convex_amplifier(2.0, 1.0, 0.0), 0.0);
    }

    #[test]
    fn least_squares() {
        let points = [Offset::new(0.0, 1.0), Offset::new(1.0, 3.0), Offset::new(2.0, 5.0)];
        assert_eq!(minimise_least_squares(&points), (2.0, 1.0));
        // All points at one x: no slope can be determined.
        assert_eq!(minimise_least_squares(&[Offset::new(1.0, 2.0), Offset::new(1.0, 4.0)]), (0.0, 3.0));
    }

    #[test]
    fn minefield() {
        let mut field = IntervalMinefield::new(Interval::new(0.0, 0.0), 1.0);
        field.add_forbidden_interval(Interval::new(-0.25, 0.25));
        field.solve();
        let placements = field.feasible_placements();
        assert!(placements.left <= -0.75 && placements.right >= 0.75);
    }
}
