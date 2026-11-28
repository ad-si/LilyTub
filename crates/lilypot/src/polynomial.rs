//! Polynomials in one variable and their real roots (flower/polynomial.cc).

use std::f64::consts::PI;

use crate::misc::{contract, contract_mul_sub};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Polynomial {
    /// Coefficients, lowest degree first.
    pub coefs: Vec<f64>,
}

const FUDGE: f64 = 1e-8;

fn cubic_root(x: f64) -> f64 {
    if x > 0.0 {
        x.powf(1.0 / 3.0)
    } else if x < 0.0 {
        -(-x).powf(1.0 / 3.0)
    } else {
        0.0
    }
}

impl Polynomial {
    /// The polynomial `a + b x`.
    pub fn new(a: f64, b: f64) -> Polynomial {
        let mut coefs = vec![a];
        if b != 0.0 {
            coefs.push(b);
        }
        Polynomial { coefs }
    }

    pub fn degree(&self) -> usize {
        self.coefs.len() - 1
    }

    pub fn eval(&self, x: f64) -> f64 {
        // Horner's scheme.
        self.coefs.iter().rev().fold(0.0, |p, &c| contract(x, p, c))
    }

    pub fn multiply(p1: &Polynomial, p2: &Polynomial) -> Polynomial {
        let deg = p1.degree() + p2.degree();
        let mut coefs = Vec::with_capacity(deg + 1);
        for i in 0..=deg {
            let mut c = 0.0;
            for j in 0..=i {
                if i - j <= p2.degree() && j <= p1.degree() {
                    c = contract(p1.coefs[j], p2.coefs[i - j], c);
                }
            }
            coefs.push(c);
        }
        Polynomial { coefs }
    }

    pub fn differentiate(&mut self) {
        for i in 1..=self.degree() {
            self.coefs[i - 1] = self.coefs[i] * i as f64;
        }
        self.coefs.pop();
    }

    pub fn power(exponent: u32, src: &Polynomial) -> Polynomial {
        let mut e = exponent;
        let mut dest = Polynomial::new(1.0, 0.0);
        let mut base = src.clone();
        // Invariant: src^exponent = dest * base^e.
        while e > 0 {
            if e % 2 == 1 {
                dest = Polynomial::multiply(&dest, &base);
                e -= 1;
            } else {
                base = Polynomial::multiply(&base, &base);
                e /= 2;
            }
        }
        dest
    }

    /// Drops negligible leading coefficients.  Only relative comparisons
    /// are made; absolute ones break down in degenerate cases.
    pub fn clean(&mut self) {
        while self.degree() > 0 {
            let n = self.coefs.len();
            let last = self.coefs[n - 1];
            if last.abs() < FUDGE * self.coefs[n - 2].abs() || last == 0.0 {
                self.coefs.pop();
            } else {
                break;
            }
        }
    }

    pub fn add_assign(&mut self, p: &Polynomial) {
        while self.degree() < p.degree() {
            self.coefs.push(0.0);
        }
        for (c, d) in self.coefs.iter_mut().zip(&p.coefs) {
            *c += d;
        }
    }

    pub fn sub_assign(&mut self, p: &Polynomial) {
        while self.degree() < p.degree() {
            self.coefs.push(0.0);
        }
        for (c, d) in self.coefs.iter_mut().zip(&p.coefs) {
            *c -= d;
        }
    }

    pub fn scalar_multiply(&mut self, fact: f64) {
        for c in &mut self.coefs {
            *c *= fact;
        }
    }

    pub fn scaled(mut self, fact: f64) -> Polynomial {
        self.scalar_multiply(fact);
        self
    }

    fn solve_cubic(&self) -> Vec<f64> {
        let mut sol = Vec::new();

        // Normal form: x^3 + Ax^2 + Bx + C = 0.
        let a = self.coefs[2] / self.coefs[3];
        let b = self.coefs[1] / self.coefs[3];
        let c = self.coefs[0] / self.coefs[3];

        // Substitute x = y - A/3 to eliminate the quadratic term:
        // x^3 + px + q = 0.
        let sq_a = a * a;
        let p = 1.0 / 3.0 * contract(-1.0 / 3.0, sq_a, b);
        let q = 1.0 / 2.0 * (contract_mul_sub(2.0 / 27.0 * a, sq_a, 1.0 / 3.0 * a * b) + c);

        // Cardano's formula.
        let cb = p * p * p;
        let d = contract(q, q, cb);

        if d == 0.0 {
            if q == 0.0 {
                // One triple solution.
                sol.extend([0.0, 0.0, 0.0]);
            } else {
                // One single and one double solution.
                let u = cubic_root(-q);
                sol.push(2.0 * u);
                sol.push(-u);
            }
        } else if d < 0.0 {
            // Casus irreducibilis: three real solutions.
            let phi = 1.0 / 3.0 * (-q / (-cb).sqrt()).acos();
            let t = 2.0 * (-p).sqrt();
            sol.push(t * phi.cos());
            sol.push(-t * (phi + PI / 3.0).cos());
            sol.push(-t * (phi - PI / 3.0).cos());
        } else {
            // One real solution.
            let sqrt_d = d.sqrt();
            let u = cubic_root(sqrt_d - q);
            let v = -cubic_root(sqrt_d + q);
            sol.push(u + v);
        }

        // Resubstitute.
        let sub = 1.0 / 3.0 * a;
        for s in &mut sol {
            *s -= sub;
        }
        sol
    }

    fn solve_quadric(&self) -> Vec<f64> {
        // Normal form: x^2 + px + q = 0.
        let p = self.coefs[1] / (2.0 * self.coefs[2]);
        let q = self.coefs[0] / self.coefs[2];
        let d = contract_mul_sub(p, p, q);
        if d > 0.0 {
            let d = d.sqrt();
            vec![d - p, -d - p]
        } else {
            Vec::new()
        }
    }

    fn solve_linear(&self) -> Vec<f64> {
        if self.coefs[1] != 0.0 { vec![-self.coefs[0] / self.coefs[1]] } else { Vec::new() }
    }

    /// Real roots.  A double root of a quadratic is not reported, as in
    /// upstream.
    pub fn solve(&self) -> Vec<f64> {
        let mut p = self.clone();
        p.clean();
        match p.degree() {
            1 => p.solve_linear(),
            2 => p.solve_quadric(),
            3 => p.solve_cubic(),
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poly(coefs: &[f64]) -> Polynomial {
        Polynomial { coefs: coefs.to_vec() }
    }

    fn sorted(mut v: Vec<f64>) -> Vec<f64> {
        v.sort_by(f64::total_cmp);
        v
    }

    #[test]
    fn arithmetic() {
        let p = Polynomial::multiply(&poly(&[1.0, 1.0]), &poly(&[-1.0, 1.0]));
        assert_eq!(p.coefs, [-1.0, 0.0, 1.0]);
        assert_eq!(Polynomial::power(3, &Polynomial::new(1.0, -1.0)).coefs, [1.0, -3.0, 3.0, -1.0]);
        assert_eq!(p.eval(3.0), 8.0);
        let mut d = poly(&[5.0, 4.0, 3.0, 2.0]);
        d.differentiate();
        assert_eq!(d.coefs, [4.0, 6.0, 6.0]);
        assert_eq!(Polynomial::new(2.0, 0.0).coefs, [2.0]);
    }

    #[test]
    fn roots() {
        assert_eq!(poly(&[-4.0, 2.0]).solve(), [2.0]);
        assert_eq!(sorted(poly(&[-1.0, 0.0, 1.0]).solve()), [-1.0, 1.0]);
        assert!(poly(&[1.0, 0.0, 1.0]).solve().is_empty());
        // (x - 1)(x - 2)(x - 3)
        let roots = sorted(poly(&[-6.0, 11.0, -6.0, 1.0]).solve());
        assert_eq!(roots.len(), 3);
        for (r, expected) in roots.iter().zip([1.0, 2.0, 3.0]) {
            assert!((r - expected).abs() < 1e-9);
        }
        // A negligible cubic coefficient is dropped before solving.
        assert_eq!(sorted(poly(&[-1.0, 0.0, 1.0, 1e-12]).solve()), [-1.0, 1.0]);
    }
}
