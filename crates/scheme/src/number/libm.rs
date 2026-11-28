//! The C math library functions libguile uses that Rust's standard library
//! either lacks (complex functions, `ldexp`) or implements itself instead of
//! calling the C library (the inverse hyperbolic functions).  Calling the
//! same implementations is the only way to get the same results.

use std::ffi::c_int;

/// C99 `double _Complex`, which has the layout and calling convention of a
/// struct of two doubles.
#[repr(C)]
#[derive(Clone, Copy)]
struct CComplex {
    re: f64,
    im: f64,
}

unsafe extern "C" {
    #[link_name = "cexp"]
    fn c_cexp(z: CComplex) -> CComplex;
    #[link_name = "clog"]
    fn c_clog(z: CComplex) -> CComplex;
    #[link_name = "csqrt"]
    fn c_csqrt(z: CComplex) -> CComplex;
    #[link_name = "asinh"]
    fn c_asinh(x: f64) -> f64;
    #[link_name = "acosh"]
    fn c_acosh(x: f64) -> f64;
    #[link_name = "atanh"]
    fn c_atanh(x: f64) -> f64;
    #[link_name = "ldexp"]
    fn c_ldexp(x: f64, exp: c_int) -> f64;
}

#[cfg(target_vendor = "apple")]
#[repr(C)]
struct SinCos {
    sin: f64,
    cos: f64,
}

#[cfg(target_vendor = "apple")]
unsafe extern "C" {
    fn __sincos_stret(x: f64) -> SinCos;
}

// libguile passes `re + I * im` to the complex functions, which computes
// the real part as `re + im * 0.0`: NaN when `im` is infinite.

pub fn cexp(re: f64, im: f64) -> (f64, f64) {
    let re = re + im * 0.0;
    // SAFETY: a pure C library function.
    let z = unsafe { c_cexp(CComplex { re, im }) };
    (z.re, z.im)
}

pub fn clog(re: f64, im: f64) -> (f64, f64) {
    let re = re + im * 0.0;
    // SAFETY: a pure C library function.
    let z = unsafe { c_clog(CComplex { re, im }) };
    (z.re, z.im)
}

pub fn csqrt(re: f64, im: f64) -> (f64, f64) {
    let re = re + im * 0.0;
    // SAFETY: a pure C library function.
    let z = unsafe { c_csqrt(CComplex { re, im }) };
    (z.re, z.im)
}

pub fn asinh(x: f64) -> f64 {
    // SAFETY: a pure C library function.
    unsafe { c_asinh(x) }
}

pub fn acosh(x: f64) -> f64 {
    // SAFETY: a pure C library function.
    unsafe { c_acosh(x) }
}

pub fn atanh(x: f64) -> f64 {
    // SAFETY: a pure C library function.
    unsafe { c_atanh(x) }
}

pub fn ldexp(x: f64, exp: i64) -> f64 {
    let exp = exp.clamp(c_int::MIN as i64, c_int::MAX as i64) as c_int;
    // SAFETY: a pure C library function.
    unsafe { c_ldexp(x, exp) }
}

/// `(sin x, cos x)`, computed as libguile's `sincos` calls are.
pub fn sincos(x: f64) -> (f64, f64) {
    #[cfg(target_vendor = "apple")]
    {
        // SAFETY: a pure C library function.
        let r = unsafe { __sincos_stret(x) };
        (r.sin, r.cos)
    }
    #[cfg(not(target_vendor = "apple"))]
    {
        x.sin_cos()
    }
}
