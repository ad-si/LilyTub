//! Stencils: device-independent drawings with a bounding box
//! (lily/stencil.cc, lily/stencil-scheme.cc, lily/stencil-expression.cc,
//! and the basic shapes of lily/lookup.cc).
//!
//! A stencil's expression is a tree of Scheme lists:
//! `(combine-stencil expr ...)`, `(translate-stencil offset expr)`, or a
//! drawing primitive registered as a stencil head.

use std::cell::{Cell, RefCell};

use lilytub_scheme::prims::control::{object_property, set_object_property};
use lilytub_scheme::{Object, R, Value, apply, error, number, prim, sym};

use crate::bezier::Bezier;
use crate::geometry::{
    Axis, Box, DOWN, Direction, Interval, LEFT, Offset, RIGHT, UP, cross_product, dot_product, is_number_pair, offset_directed, sign,
};
use crate::misc::{contract, contract_mul_sub};
use crate::scm::{assert_type, to_bool, to_real, type_error};
use crate::{lily, program_option, warn};

#[derive(Clone, Copy)]
pub struct Stencil {
    dim: Box,
    expr: Value,
}

impl Default for Stencil {
    fn default() -> Stencil {
        Stencil { dim: Box::default(), expr: Value::NIL }
    }
}

fn real(x: f64) -> Value {
    Value::real(x)
}

fn append2(a: Value, b: Value) -> Value {
    Value::list_with_tail(&a.list_to_vec().unwrap_or_default(), b)
}

impl Stencil {
    pub fn new(dim: Box, expr: Value) -> Stencil {
        Stencil { dim, expr }
    }

    pub fn expr(&self) -> Value {
        self.expr
    }

    pub fn extent(&self, a: Axis) -> Interval {
        self.dim[a]
    }

    pub fn extent_box(&self) -> Box {
        self.dim
    }

    pub fn is_empty(&self) -> bool {
        self.expr.is_nil() || self.dim.is_empty()
    }

    pub fn is_empty_on(&self, a: Axis) -> bool {
        self.dim.is_empty_on(a)
    }

    /// Makes the dimensions empty, or the single point at the origin.
    pub fn set_empty(&mut self, empty: bool) {
        if empty {
            self.dim.set_empty();
        } else {
            self.dim = Box::new(Interval::new(0.0, 0.0), Interval::new(0.0, 0.0));
        }
    }

    /// Rotates by `a` degrees around the point `absolute_off`.
    pub fn rotate_degrees_absolute(&mut self, a: f64, absolute_off: Offset) {
        self.expr = Value::list(&[
            sym!("rotate-stencil"),
            Value::list(&[real(a), Value::cons(real(absolute_off.x), real(absolute_off.y))]),
            self.expr,
        ]);
        let mut shifted = self.dim;
        shifted.translate(-absolute_off);
        let pts = [
            Offset::new(shifted.x.at(LEFT), shifted.y.at(DOWN)),
            Offset::new(shifted.x.at(RIGHT), shifted.y.at(DOWN)),
            Offset::new(shifted.x.at(RIGHT), shifted.y.at(UP)),
            Offset::new(shifted.x.at(LEFT), shifted.y.at(UP)),
        ];
        let rot = offset_directed(a);
        self.dim.set_empty();
        for p in pts {
            self.dim.add_point(p * rot + absolute_off);
        }
    }

    /// Rotates around a point given relative to the extent, where -1 is
    /// the left/lower edge and 1 the right/upper edge.
    pub fn rotate_degrees(&mut self, a: f64, relative_off: Offset) {
        let x = self.extent(Axis::X).linear_combination(relative_off.x);
        let y = self.extent(Axis::Y).linear_combination(relative_off.y);
        self.rotate_degrees_absolute(a, Offset::new(x, y));
    }

    pub fn translate(&mut self, o: Offset) -> R<()> {
        let mut o = o;
        for a in Axis::BOTH {
            if o[a].is_infinite() || o[a].is_nan() || o[a].abs() > 1e6 {
                warn::programming_error(&format!("Improbable offset for stencil: {:.6} staff space\nSetting to zero.", o[a]), "");
                o[a] = 0.0;
                if program_option::STRICT_INFINITY_CHECKING.with(Cell::get) {
                    return error::misc("translate", "Improbable offset.", &[]);
                }
            }
        }
        if !self.expr.is_nil() {
            self.expr = Value::list(&[sym!("translate-stencil"), o.to_value(), self.expr]);
        }
        self.dim.translate(o);
        Ok(())
    }

    pub fn translate_axis(&mut self, x: f64, a: Axis) -> R<()> {
        let mut o = Offset::new(0.0, 0.0);
        o[a] = x;
        self.translate(o)
    }

    pub fn translated(&self, o: Offset) -> R<Stencil> {
        let mut s = *self;
        s.translate(o)?;
        Ok(s)
    }

    pub fn scale(&mut self, x: f64, y: f64) {
        self.expr = Value::list(&[sym!("scale-stencil"), Value::list(&[real(x), real(y)]), self.expr]);
        self.dim.x *= x;
        self.dim.y *= y;
    }

    pub fn add_stencil(&mut self, s: &Stencil) {
        let cs = sym!("combine-stencil");
        let is_combination = |e: Value| e.as_pair().is_some_and(|p| p.car() == cs);
        if self.expr.is_nil() {
            self.expr = s.expr;
        } else if s.expr.is_nil() {
        } else if is_combination(self.expr) {
            let rest = self.expr.as_pair().expect("pair").cdr();
            self.expr = if is_combination(s.expr) { append2(s.expr, rest) } else { Value::cons(cs, Value::cons(s.expr, rest)) };
        } else if is_combination(s.expr) {
            self.expr = append2(s.expr, Value::list(&[self.expr]));
        } else {
            self.expr = Value::list(&[cs, s.expr, self.expr]);
        }
        self.dim.unite(s.dim);
    }

    pub fn align_to(&mut self, a: Axis, x: f64) -> R<()> {
        if self.is_empty_on(a) {
            return Ok(());
        }
        let i = self.extent(a);
        self.translate_axis(-i.linear_combination(x), a)
    }

    /// Adds `s` next to this stencil in direction `d` along axis `a`.
    pub fn add_at_edge(&mut self, a: Axis, d: Direction, s: &Stencil, padding: f64) -> R<()> {
        if self.is_empty_on(a) {
            self.add_stencil(s);
            return Ok(());
        }
        let first_extent = self.extent(a);
        if s.is_empty_on(a) {
            let mut toadd = *s;
            toadd.translate_axis(first_extent.at(d), a)?;
            self.add_stencil(&toadd);
            return Ok(());
        }
        let next_extent = s.extent(a);
        let first_is_spacing = self.is_empty_on(a.other());
        let next_is_spacing = s.is_empty_on(a.other());
        let mut offset = first_extent.at(d) - next_extent.at(-d);
        if !(first_is_spacing || next_is_spacing) {
            offset = contract(d.sign(), padding, offset);
        }
        let mut toadd = *s;
        toadd.translate_axis(offset, a)?;
        self.add_stencil(&toadd);
        Ok(())
    }

    /// Like [`add_at_edge`](Self::add_at_edge), but aligning reference
    /// points with at least `mindist` between them.
    pub fn stack(&mut self, a: Axis, d: Direction, s: &Stencil, padding: f64, mindist: f64) -> R<()> {
        let mut toadd = *s;
        if self.is_empty_on(a) {
            toadd.add_stencil(self);
            *self = toadd;
            return Ok(());
        }
        let first_extent = self.extent(a);
        if s.is_empty_on(a) {
            toadd.translate_axis(first_extent.at(d), a)?;
            toadd.add_stencil(self);
            *self = toadd;
            return Ok(());
        }
        let next_extent = s.extent(a);
        if self.is_empty_on(a.other()) {
            let offset = first_extent.at(d) - first_extent.at(-d);
            toadd.translate_axis(offset, a)?;
            toadd.add_stencil(self);
            *self = toadd;
            *self.dim[a].at_mut(-d) = next_extent.at(-d);
            *self.dim[a].at_mut(d) = next_extent.at(d) + offset;
            return Ok(());
        }
        if s.is_empty_on(a.other()) {
            let offset = first_extent.at(d);
            toadd.translate_axis(offset, a)?;
            toadd.add_stencil(self);
            *self = toadd;
            *self.dim[a].at_mut(-d) = first_extent.at(-d);
            *self.dim[a].at_mut(d) = first_extent.at(d) + next_extent.at(d) - next_extent.at(-d);
            return Ok(());
        }
        let mut offset = first_extent.at(d);
        if d.sign() * next_extent.at(-d) < 0.0 {
            offset -= next_extent.at(-d);
        }
        offset = contract(d.sign(), padding, offset);
        if offset * d.sign() < mindist {
            offset = d.sign() * mindist;
        }
        toadd.translate_axis(offset, a)?;
        toadd.add_stencil(self);
        *self = toadd;
        *self.dim[a].at_mut(-d) = first_extent.at(-d);
        *self.dim[a].at_mut(d) = next_extent.at(d) + offset;
        Ok(())
    }

    /// The stencil drawn in the given colour (an RGBA list or CSS string).
    pub fn in_color(&self, color: Value) -> R<Stencil> {
        let colored = apply(lily!("stencil-with-color"), &[self.to_value(), color])?;
        match colored.downcast::<Stencil>() {
            Some(s) => Ok(*s),
            None => type_error("stencil-with-color", 0, colored, "Stencil"),
        }
    }

    /// This stencil's drawing with the extent of `outline`.
    pub fn with_outline(&self, outline: &Stencil) -> Stencil {
        Stencil::new(outline.extent_box(), Value::list(&[sym!("with-outline"), outline.expr(), self.expr()]))
    }

    /// Wraps a copy as a Scheme object (`smobbed_copy`).
    pub fn to_value(self) -> Value {
        Value::foreign(self)
    }
}

impl Object for Stencil {
    fn type_name(&self) -> &'static str {
        "Stencil"
    }
}

pub fn as_stencil(v: Value) -> Option<&'static Stencil> {
    v.downcast::<Stencil>()
}

// ---- stencil heads ----------------------------------------------------------

thread_local! {
    static HEADS: RefCell<Vec<Value>> = const { RefCell::new(Vec::new()) };
}

pub fn register_stencil_head(symbol: Value) {
    set_object_property(symbol, sym!("stencil-head?"), Value::TRUE);
    HEADS.with(|h| h.borrow_mut().push(symbol));
}

pub fn is_stencil_head(symbol: Value) -> bool {
    to_bool(object_property(symbol, sym!("stencil-head?")))
}

// ---- basic shapes (Lookup) -----------------------------------------------------

pub fn round_filled_box(b: Box, blotdiameter: f64) -> Stencil {
    let width = b.x.length();
    let height = b.y.length();
    let blotdiameter = blotdiameter.min(width).min(height);
    if blotdiameter < 0.0 {
        if !blotdiameter.is_infinite() {
            warn::warning(&format!("Not drawing a box with negative dimension, {width:.2} by {height:.2}."), "");
        }
        return Stencil::new(b, Value::NIL);
    }
    let at =
        Value::list(&[sym!("round-filled-box"), real(-b.x.left), real(b.x.right), real(-b.y.left), real(b.y.right), real(blotdiameter)]);
    Stencil::new(b, at)
}

pub fn filled_box(b: Box) -> Stencil {
    round_filled_box(b, 0.0)
}

pub fn circle(rad: f64, thick: f64, filled: bool) -> Stencil {
    let b = Box::new(Interval::new(-rad, rad), Interval::new(-rad, rad));
    Stencil::new(b, Value::list(&[sym!("circle"), real(rad), real(thick), Value::bool(filled)]))
}

/// A straight line of thickness `th` (`Line_interface::make_line`).
pub fn make_line(th: f64, from: Offset, to: Offset) -> Stencil {
    let at = Value::list(&[sym!("draw-line"), real(th), real(from.x), real(from.y), real(to.x), real(to.y)]);
    let mut b = Box::default();
    b.add_point(from);
    b.add_point(to);
    b.x.widen(th / 2.0);
    b.y.widen(th / 2.0);
    Stencil::new(b, at)
}

/// A frame of the given thickness around a box.
pub fn frame(b: Box, thick: f64, blot: f64) -> Stencil {
    let mut m = Stencil::default();
    for a in Axis::BOTH {
        let o = a.other();
        for d in [LEFT, RIGHT] {
            let mut edges = Box::default();
            edges[a] = Interval::new(-1.0, 1.0) * (0.5 * thick) + b[a].at(d);
            *edges[o].at_mut(DOWN) = b[o].at(DOWN) - thick / 2.0;
            *edges[o].at_mut(UP) = b[o].at(UP) + thick / 2.0;
            m.add_stencil(&round_filled_box(edges, blot));
        }
    }
    m
}

/// A bracket along axis `a` spanning `iv`, with ends protruding by `protrude`.
pub fn bracket(a: Axis, iv: Interval, thick: f64, protrude: f64, blot: f64) -> Stencil {
    let other = a.other();
    let mut b = Box::default();
    b[a] = iv;
    b[other] = Interval::new(-1.0, 1.0) * thick * 0.5;
    let mut m = round_filled_box(b, blot);
    b[a] = Interval::new(iv.at(UP) - thick, iv.at(UP));
    let mut oi = Interval::new(-thick / 2.0, thick / 2.0 + protrude.abs());
    oi *= sign(protrude);
    b[other] = oi;
    m.add_stencil(&round_filled_box(b, blot));
    b[a] = Interval::new(iv.at(DOWN), iv.at(DOWN) + thick);
    m.add_stencil(&round_filled_box(b, blot));
    m
}

/// A polygon with rounded corners.  With non-zero `extroversion` the
/// outline is moved inwards (or outwards) by that fraction of half the
/// blot diameter.
pub fn round_polygon(points: &[Offset], blotdiameter: f64, extroversion: f64, filled: bool) -> R<Stencil> {
    match points {
        [] => return Ok(Stencil::default()),
        [single] => {
            let mut circ = circle(0.5 * (1.0 + extroversion) * blotdiameter, 0.0, true);
            circ.translate(*single)?;
            return Ok(circ);
        }
        [from, to] => return Ok(make_line((1.0 + extroversion) * blotdiameter, *from, *to)),
        _ => {}
    }
    let n = points.len();
    let mut shrunk: Vec<Offset> = points.to_vec();
    if extroversion != 0.0 {
        // Determine the orientation from (twice) the oriented area, taken
        // relative to the centre to limit cancellation.
        let mut center = Offset::default();
        for p in points {
            center += *p;
        }
        center /= n as f64;
        let mut area = 0.0;
        let mut last = points[n - 1] - center;
        for p in points {
            let here = *p - center;
            area += cross_product(last, here);
            last = here;
        }
        let ccw = area >= 0.0;
        for i in 0..n {
            let (p0, p1, p2) = (points[i], points[(i + 1) % n], points[(i + 2) % n]);
            let p01 = p1 - p0;
            let p12 = p2 - p1;
            let mut inward0 = Offset::new(-p01.y, p01.x).direction();
            let mut inward2 = Offset::new(-p12.y, p12.x).direction();
            if !ccw {
                inward0 = -inward0;
                inward2 = -inward2;
            }
            let middle = 0.5 * (inward0 + inward2);
            // Keep sharp corners from inverting the shape.
            let mut proj = dot_product(middle, inward0);
            if proj.abs() < 0.03 {
                proj = if proj < 0.0 { -0.03 } else { 0.03 };
            }
            shrunk[(i + 1) % n] = p1 - (0.5 * blotdiameter / proj) * middle * extroversion;
        }
    }
    let mut shrunk_points_scm = Value::NIL;
    let mut b = Box::default();
    let mut shrunk_box = Box::default();
    for (p, s) in points.iter().zip(&shrunk) {
        shrunk_points_scm = Value::cons(real(s.x), Value::cons(real(s.y), shrunk_points_scm));
        b.add_point(*p);
        shrunk_box.add_point(*s);
    }
    shrunk_box.widen(0.5 * blotdiameter, 0.5 * blotdiameter);
    b.unite(shrunk_box);
    Ok(Stencil::new(b, Value::list(&[sym!("polygon"), shrunk_points_scm, real(blotdiameter), Value::bool(filled)])))
}

/// A beam: a parallelogram of the given width, slope and (vertical)
/// thickness, with corners rounded by `blot`.
pub fn beam(slope: f64, width: f64, thick: f64, blot: f64) -> Stencil {
    let mut b = Box::default();
    let mut points = Value::NIL;
    let mut corner = |corner: Offset, inward: Offset| {
        b.add_point(corner);
        let p = corner + inward * (blot / 2.0);
        points = Value::cons(real(p.x), Value::cons(real(p.y), points));
    };

    corner(Offset::new(0.0, thick / 2.0), Offset::new(1.0, -1.0));
    corner(Offset::new(0.0, -thick / 2.0), Offset::new(1.0, 1.0));
    corner(Offset::new(width, contract_mul_sub(width, slope, thick / 2.0)), Offset::new(-1.0, 1.0));
    corner(Offset::new(width, contract(width, slope, thick / 2.0)), Offset::new(-1.0, -1.0));

    let expr = Value::list(&[sym!("polygon"), points, real(blot), Value::TRUE]);
    Stencil::new(b, expr)
}

/// A box of the given width and thickness, rotated to the given slope.
pub fn rotated_box(slope: f64, width: f64, thick: f64, blot: f64) -> R<Stencil> {
    let rot = Offset::new(1.0, slope).direction();

    let pts = [
        Offset::new(0.0, -thick / 2.0) * rot,
        Offset::new(width, -thick / 2.0) * rot,
        Offset::new(width, thick / 2.0) * rot,
        Offset::new(0.0, thick / 2.0) * rot,
    ];
    round_polygon(&pts, blot, -1.0, true)
}

pub fn horizontal_line(w: Interval, th: f64) -> Stencil {
    // The Y coordinates are exact zeros upstream.
    let at = Value::list(&[sym!("draw-line"), real(th), real(w.at(LEFT)), Value::int(0), real(w.at(RIGHT)), Value::int(0)]);

    let b = Box::new(w, Interval::new(-th / 2.0, th / 2.0));

    Stencil::new(b, at)
}

/// A stencil that draws nothing but has an extent.
pub fn blank(b: Box) -> Stencil {
    Stencil::new(b, Value::str(""))
}

/// A slur: the area between two curves that are `curvethick` apart in the
/// middle, outlined with a pen of `linethick`.  `dash_details` is a list
/// of `(t-min t-max dash-fraction dash-period)` for a dashed slur.
pub fn slur(curve: Bezier, curvethick: f64, linethick: f64, dash_details: Value) -> R<Stencil> {
    let mut curve = curve;
    let mut return_value = Stencil::default();

    // The offset of the two curves that sandwich the slur.
    let dir = (curve.control[3] - curve.control[0]).direction();
    let mut back = curve;
    let perp = 0.5 * curvethick * Offset::new(-dir.y, dir.x);
    back.control[1] += perp;
    back.control[2] += perp;

    curve.control[1] -= perp;
    curve.control[2] -= perp;

    if !dash_details.is_pair() {
        return_value = bezier_sandwich(back, curve, linethick);
    } else {
        let Some(segments) = dash_details.list_to_vec() else { return error::wrong_type("length", 1, dash_details) };
        for dash_pattern in segments {
            let t_min = to_real(dash_pattern.car()?, 0.0);
            let t_max = to_real(dash_pattern.cdr()?.car()?, 1.0);
            let dash_fraction = to_real(dash_pattern.cdr()?.cdr()?.car()?, 1.0);
            let dash_period = to_real(dash_pattern.cdr()?.cdr()?.cdr()?.car()?, 0.75);
            let back_segment = back.extract(t_min, t_max);
            let curve_segment = curve.extract(t_min, t_max);
            if dash_fraction == 1.0 {
                return_value.add_stencil(&bezier_sandwich(back_segment, curve_segment, linethick));
            } else {
                let seg_length = (back_segment.control[3] - back_segment.control[0]).length();
                let pattern_count = (seg_length / dash_period) as i32;
                let pattern_length = 1.0 / (f64::from(pattern_count) + dash_fraction);
                for p in 0..=pattern_count {
                    let start_t = f64::from(p) * pattern_length;
                    let end_t = (f64::from(p) + dash_fraction) * pattern_length;
                    let back_dash = back_segment.extract(start_t, end_t);
                    let curve_dash = curve_segment.extract(start_t, end_t);
                    return_value.add_stencil(&bezier_sandwich(back_dash, curve_dash, linethick));
                }
            }
        }
    }
    Ok(return_value)
}

/// The area between two curves that share their end points, outlined with
/// a round pen of the given thickness.
pub fn bezier_sandwich(top_curve: Bezier, bottom_curve: Bezier, thickness: f64) -> Stencil {
    let t = &top_curve.control;
    let b = &bottom_curve.control;
    let commands = Value::list(&[
        sym!("moveto"),
        real(t[0].x),
        real(t[0].y),
        sym!("curveto"),
        real(t[1].x),
        real(t[1].y),
        real(t[2].x),
        real(t[2].y),
        real(t[3].x),
        real(t[3].y),
        sym!("lineto"),
        real(b[3].x),
        real(b[3].y),
        sym!("curveto"),
        real(b[2].x),
        real(b[2].y),
        real(b[1].x),
        real(b[1].y),
        real(b[0].x),
        real(b[0].y),
        sym!("closepath"),
    ]);

    let horizontal_bend = Value::list(&[sym!("path"), real(thickness), commands, sym!("round"), sym!("round"), Value::TRUE]);

    let mut x_extent = top_curve.extent(Axis::X);
    x_extent.unite(bottom_curve.extent(Axis::X));
    let mut y_extent = top_curve.extent(Axis::Y);
    y_extent.unite(bottom_curve.extent(Axis::Y));
    let mut bbox = Box::new(x_extent, y_extent);

    bbox.widen(0.5 * thickness, 0.5 * thickness);
    Stencil::new(bbox, horizontal_bend)
}

/// The slash of a percent repeat: a parallelogram of width `w` and slope
/// `s`, whose thickness, measured across, is `t`.
pub fn repeat_slash(w: f64, s: f64, t: f64) -> Stencil {
    let x_width = t.hypot(t / s);
    let height = w * s;

    // The zeros are exact upstream.
    let zero = Value::int(0);
    let controls = Value::list(&[
        sym!("moveto"),
        zero,
        zero,
        sym!("rlineto"),
        real(x_width),
        zero,
        sym!("rlineto"),
        real(w),
        real(height),
        sym!("rlineto"),
        real(-x_width),
        zero,
        sym!("closepath"),
    ]);

    let slashnodot = Value::list(&[sym!("path"), zero, controls, sym!("round"), sym!("round"), Value::TRUE]);

    let b = Box::new(Interval::new(0.0, w + x_width), Interval::new(0.0, height));

    Stencil::new(b, slashnodot)
}

/// The outline of a triangle over the interval `iv`, with its apex
/// `protrude` above (or below) the centre.
pub fn triangle(iv: Interval, thick: f64, protrude: f64) -> Stencil {
    let points =
        [Offset::new(iv.at(LEFT), 0.0), Offset::new(iv.at(RIGHT), 0.0), Offset::new(iv.center(), protrude), Offset::new(iv.at(LEFT), 0.0)];

    points_to_line_stencil(thick, &points)
}

/// A line of the given thickness through the points; segments with an
/// infinite or undefined end are left out.
pub fn points_to_line_stencil(thick: f64, points: &[Offset]) -> Stencil {
    let mut ret = Stencil::default();
    for pair in points.windows(2) {
        if pair[0].is_sane() && pair[1].is_sane() {
            let line = make_line(thick, pair[0], pair[1]);
            ret.add_stencil(&line);
        }
    }
    ret
}

// ---- Scheme interface ------------------------------------------------------------

fn stencil_arg(subr: &str, pos: usize, v: Value) -> R<Stencil> {
    match as_stencil(v) {
        Some(s) => Ok(*s),
        None => type_error(subr, pos, v, "Stencil"),
    }
}

fn axis_arg(subr: &str, pos: usize, v: Value) -> R<Axis> {
    match Axis::from_value(v) {
        Some(a) => Ok(a),
        None => type_error(subr, pos, v, "axis"),
    }
}

fn number_arg(subr: &str, pos: usize, v: Value) -> R<f64> {
    assert_type(number::is_number(v), subr, pos, v, "number")?;
    Ok(to_real(v, 0.0))
}

fn pair_arg(subr: &str, pos: usize, v: Value) -> R<Value> {
    assert_type(is_number_pair(v), subr, pos, v, "number pair")?;
    Ok(v)
}

fn optional(a: &[Value], i: usize) -> Option<Value> {
    a.get(i).copied().filter(|v| !v.is_undefined())
}

/// An offset given as a number pair or as two numbers.
fn offset_args(subr: &str, a: &[Value]) -> R<Offset> {
    match optional(a, 1) {
        None => Ok(Offset::from_value(pair_arg(subr, 1, a[0])?)),
        Some(y) => Ok(Offset::new(number_arg(subr, 1, a[0])?, number_arg(subr, 2, y)?)),
    }
}

fn stencil_or_empty(subr: &str, pos: usize, v: Value) -> R<Option<Stencil>> {
    match as_stencil(v) {
        Some(s) => Ok(Some(*s)),
        None if v.is_false() || v.is_nil() => Ok(None),
        None => type_error(subr, pos, v, "Stencil, #f or ()"),
    }
}

fn direction_arg(subr: &str, pos: usize, v: Value) -> R<Direction> {
    assert_type(Direction::is_scm(v), subr, pos, v, "direction")?;
    Ok(Direction::from_value(v))
}

pub(crate) fn init() {
    prim!("ly:stencil?", 1, 0, false, |a| Ok(Value::bool(as_stencil(a[0]).is_some())));
    prim!("ly:angle", 1, 1, false, |a| Ok(real(offset_args("ly_angle", a)?.angle_degrees())));
    prim!("ly:length", 1, 1, false, |a| Ok(real(offset_args("ly_length", a)?.length())));
    prim!("ly:directed", 1, 1, false, |a| {
        const SUBR: &str = "ly_directed";
        let mut res = if a[0].is_pair() {
            Offset::from_value(pair_arg(SUBR, 1, a[0])?).direction()
        } else {
            offset_directed(number_arg(SUBR, 1, a[0])?)
        };
        if let Some(magnitude) = optional(a, 1) {
            if magnitude.is_pair() {
                let m = Offset::from_value(pair_arg(SUBR, 2, magnitude)?);
                res.x *= m.x;
                res.y *= m.y;
            } else {
                res *= number_arg(SUBR, 2, magnitude)?;
            }
        }
        Ok(res.to_value())
    });
    prim!("ly:stencil-translate-axis", 3, 0, false, |a| {
        const SUBR: &str = "ly_stencil_translate_axis";
        let mut s = stencil_arg(SUBR, 1, a[0])?;
        let amount = number_arg(SUBR, 2, a[1])?;
        s.translate_axis(amount, axis_arg(SUBR, 3, a[2])?)?;
        Ok(s.to_value())
    });
    prim!("ly:stencil-translate", 2, 0, false, |a| {
        let mut s = stencil_arg("ly_stencil_translate", 1, a[0])?;
        s.translate(Offset::from_value(pair_arg("ly_stencil_translate", 2, a[1])?))?;
        Ok(s.to_value())
    });
    prim!("ly:stencil-expr", 1, 0, false, |a| Ok(stencil_arg("ly_stencil_expr", 1, a[0])?.expr()));
    prim!("ly:stencil-extent", 2, 0, false, |a| {
        let s = stencil_arg("ly_stencil_extent", 1, a[0])?;
        Ok(s.extent(axis_arg("ly_stencil_extent", 2, a[1])?).to_value())
    });
    prim!("ly:stencil-empty?", 1, 1, false, |a| {
        let s = stencil_arg("ly_stencil_empty_p", 1, a[0])?;
        Ok(Value::bool(match optional(a, 1) {
            None => s.is_empty(),
            Some(axis) => s.is_empty_on(axis_arg("ly_stencil_empty_p", 2, axis)?),
        }))
    });
    prim!("ly:stencil-combine-at-edge", 4, 1, false, |a| {
        const SUBR: &str = "ly_stencil_combine_at_edge";
        let s1 = stencil_or_empty(SUBR, 1, a[0])?;
        let s2 = stencil_or_empty(SUBR, 4, a[3])?;
        let axis = axis_arg(SUBR, 2, a[1])?;
        let direction = direction_arg(SUBR, 3, a[2])?;
        let padding = match optional(a, 4) {
            Some(p) => number_arg(SUBR, 5, p)?,
            None => 0.0,
        };
        let mut result = s1.unwrap_or_default();
        if let Some(second) = s2 {
            result.add_at_edge(axis, direction, &second, padding)?;
        }
        Ok(result.to_value())
    });
    prim!("ly:stencil-stack", 4, 2, false, |a| {
        const SUBR: &str = "ly_stencil_stack";
        let s1 = stencil_or_empty(SUBR, 1, a[0])?;
        let s2 = stencil_or_empty(SUBR, 4, a[3])?;
        let axis = axis_arg(SUBR, 2, a[1])?;
        let direction = direction_arg(SUBR, 3, a[2])?;
        let padding = match optional(a, 4) {
            Some(p) => number_arg(SUBR, 5, p)?,
            None => 0.0,
        };
        let mindist = match optional(a, 5) {
            Some(d) => number_arg(SUBR, 6, d)?,
            None => f64::NEG_INFINITY,
        };
        let mut result = s1.unwrap_or_default();
        if let Some(second) = s2 {
            result.stack(axis, direction, &second, padding, mindist)?;
        }
        Ok(result.to_value())
    });
    prim!("ly:stencil-add", 0, 0, true, |a| {
        let cs = sym!("combine-stencil");
        let mut extent = Box::default();
        let mut exprs: Vec<Value> = Vec::new();
        for &v in a {
            let Some(s) = as_stencil(v) else { return type_error("ly_stencil_add", 0, v, "Stencil") };
            extent.unite(s.extent_box());
            // Upstream compares the whole expression with the symbol here,
            // which never holds, so nested combinations are kept as they are.
            exprs.push(s.expr());
        }
        Ok(Stencil::new(extent, Value::cons(cs, Value::list(&exprs))).to_value())
    });
    prim!("ly:make-stencil", 1, 2, false, |a| {
        const SUBR: &str = "ly_make_stencil";
        if let Some(p) = a[0].as_pair()
            && !is_stencil_head(p.car())
        {
            return type_error(SUBR, 1, a[0], "registered stencil expression");
        }
        let x = match optional(a, 1) {
            Some(xext) => Interval::from_value(pair_arg(SUBR, 2, xext)?),
            None => Interval::EMPTY,
        };
        let y = match optional(a, 2) {
            Some(yext) => Interval::from_value(pair_arg(SUBR, 3, yext)?),
            None => Interval::EMPTY,
        };
        Ok(Stencil::new(Box::new(x, y), a[0]).to_value())
    });
    prim!("ly:stencil-aligned-to", 3, 0, false, |a| {
        const SUBR: &str = "ly_stencil_aligned_to";
        let mut target = stencil_arg(SUBR, 1, a[0])?;
        let axis = axis_arg(SUBR, 2, a[1])?;
        target.align_to(axis, number_arg(SUBR, 3, a[2])?)?;
        Ok(target.to_value())
    });
    prim!("ly:bracket", 4, 0, false, |a| {
        const SUBR: &str = "ly_bracket";
        let axis = axis_arg(SUBR, 1, a[0])?;
        let extent = Interval::from_value(pair_arg(SUBR, 2, a[1])?);
        let t = number_arg(SUBR, 3, a[2])?;
        let p = number_arg(SUBR, 4, a[3])?;
        if extent.left.is_infinite() || extent.right.is_infinite() {
            warn::programming_error("bracket extent may not be infinite", "");
            return Ok(Stencil::default().to_value());
        }
        Ok(bracket(axis, extent, t, p, 0.95 * t).to_value())
    });
    prim!("ly:stencil-rotate", 4, 0, false, |a| {
        const SUBR: &str = "ly_stencil_rotate";
        let mut s = stencil_arg(SUBR, 1, a[0])?;
        let angle = number_arg(SUBR, 2, a[1])?;
        s.rotate_degrees(angle, Offset::new(number_arg(SUBR, 3, a[2])?, number_arg(SUBR, 4, a[3])?));
        Ok(s.to_value())
    });
    prim!("ly:stencil-rotate-absolute", 4, 0, false, |a| {
        const SUBR: &str = "ly_stencil_rotate_absolute";
        let mut s = stencil_arg(SUBR, 1, a[0])?;
        let angle = number_arg(SUBR, 2, a[1])?;
        s.rotate_degrees_absolute(angle, Offset::new(number_arg(SUBR, 3, a[2])?, number_arg(SUBR, 4, a[3])?));
        Ok(s.to_value())
    });
    prim!("ly:round-filled-box", 3, 0, false, |a| {
        const SUBR: &str = "ly_round_filled_box";
        let x = Interval::from_value(pair_arg(SUBR, 1, a[0])?);
        let y = Interval::from_value(pair_arg(SUBR, 2, a[1])?);
        Ok(round_filled_box(Box::new(x, y), number_arg(SUBR, 3, a[2])?).to_value())
    });
    prim!("ly:round-polygon", 2, 2, false, |a| {
        const SUBR: &str = "ly_round_polygon";
        if a[0].list_len().is_none_or(|n| n == 0) {
            return type_error(SUBR, 1, a[0], "list of coordinate pairs");
        }
        let blot = number_arg(SUBR, 2, a[1])?;
        let extroversion = match optional(a, 2) {
            Some(e) => number_arg(SUBR, 3, e)?,
            None => 0.0,
        };
        let filled = match optional(a, 3) {
            Some(f) => {
                assert_type(f == Value::TRUE || f == Value::FALSE, SUBR, 4, f, "boolean")?;
                to_bool(f)
            }
            None => true,
        };
        let points: Vec<Offset> = a[0].iter().filter(|p| p.is_pair()).map(Offset::from_value).collect();
        Ok(round_polygon(&points, blot, extroversion, filled)?.to_value())
    });
    prim!("ly:register-stencil-expression", 1, 0, false, |a| {
        assert_type(a[0].is_symbol(), "ly_register_stencil_expression", 1, a[0], "symbol")?;
        register_stencil_head(a[0]);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:all-stencil-expressions", 0, 0, false, |_| {
        Ok(HEADS.with(|h| {
            let mut heads = h.borrow().clone();
            heads.reverse();
            Value::list(&heads)
        }))
    });
    prim!("ly:stencil-scale", 2, 1, false, |a| {
        const SUBR: &str = "ly_stencil_scale";
        let mut s = stencil_arg(SUBR, 1, a[0])?;
        let x = number_arg(SUBR, 2, a[1])?;
        let y = match optional(a, 2) {
            Some(y) => number_arg(SUBR, 3, y)?,
            None => x,
        };
        s.scale(x, y);
        Ok(s.to_value())
    });
    prim!("ly:stencil-outline", 2, 0, false, |a| {
        let s = stencil_arg("ly_stencil_outline", 1, a[0])?;
        let o = stencil_arg("ly_stencil_outline", 2, a[1])?;
        Ok(s.with_outline(&o).to_value())
    });
}

#[cfg(test)]
mod lookup_tests {
    //! The Lookup shapes without a `ly:` procedure.  `tests/grob-oracle`
    //! holds what GNU LilyPond draws for the calls in `lookup.expected`.

    use lilytub_scheme::{R, Value, apply, eval, write_string};

    use super::*;

    fn with_engine(body: impl FnOnce() -> R<()> + Send + 'static) {
        lilytub_scheme::run(move || {
            let data_dir = crate::boot::data_dir().expect("data directory");
            if crate::boot::init_engine(&data_dir).and_then(|()| body()).is_err() {
                panic!("{}", lilytub_scheme::report_error());
            }
        });
    }

    fn real(v: Value) -> f64 {
        to_real(v, f64::NAN)
    }

    #[test]
    fn shapes_match_lilypond() {
        with_engine(|| {
            let dir = format!("{}/tests/grob-oracle", env!("CARGO_MANIFEST_DIR"));
            eval::load_file(&format!("{dir}/lookup-common.scm"))?;
            let describe = eval::eval_str(
                "(lambda (stencil) (lookup-rounded (list (ly:stencil-expr stencil) (ly:stencil-extent stencil 0) (ly:stencil-extent stencil 1))))",
            )?;
            let recorded = std::fs::read_to_string(format!("{dir}/lookup.expected")).expect("recorded output");
            let mut functions = Vec::new();
            for line in recorded.lines() {
                let (call, expected) = line.split_once(" => ").expect("call => result");
                let call = eval::eval_str(&format!("'{call}"))?.list_to_vec().expect("list");
                let function = call[0].symbol_name().expect("symbol");
                let args = call[1].list_to_vec().expect("list");
                let stencil = match function {
                    "slur" => slur(Bezier::from_value(args[0]), real(args[1]), real(args[2]), args[3])?,
                    "beam" => beam(real(args[0]), real(args[1]), real(args[2]), real(args[3])),
                    "horizontal-line" => horizontal_line(Interval::from_value(args[0]), real(args[1])),
                    other => panic!("unknown function {other}"),
                };
                assert_eq!(write_string(apply(describe, &[stencil.to_value()])?), expected, "{}", write_string(Value::list(&call)));
                functions.push(function.to_owned());
            }
            functions.dedup();
            assert_eq!(functions, ["slur", "horizontal-line", "slur", "beam"]);
            Ok(())
        });
    }

    #[test]
    fn shapes() {
        with_engine(|| {
            let show = |s: Stencil| format!("{} {:?} {:?}", write_string(s.expr()), s.extent(Axis::X), s.extent(Axis::Y));

            assert_eq!(
                show(repeat_slash(1.0, 1.0, 0.5)),
                "(path 0 (moveto 0 0 rlineto 0.7071067811865476 0 rlineto 1.0 1.0 rlineto -0.7071067811865476 0 closepath) round round #t) \
                 Interval { left: 0.0, right: 1.7071067811865475 } Interval { left: 0.0, right: 1.0 }"
            );
            assert_eq!(
                show(triangle(Interval::new(1.0, 3.0), 0.5, 1.5)),
                "(combine-stencil (draw-line 0.5 2.0 1.5 1.0 0.0) (draw-line 0.5 3.0 0.0 2.0 1.5) (draw-line 0.5 1.0 0.0 3.0 0.0)) \
                 Interval { left: 0.75, right: 3.25 } Interval { left: -0.25, right: 1.75 }"
            );
            // Segments with an end that is not finite are left out.
            let points = [
                Offset::new(0.0, 0.0),
                Offset::new(1.0, 0.0),
                Offset::new(f64::INFINITY, 0.0),
                Offset::new(1.0, 1.0),
                Offset::new(2.0, 1.0),
            ];
            assert_eq!(
                write_string(points_to_line_stencil(0.5, &points).expr()),
                "(combine-stencil (draw-line 0.5 1.0 1.0 2.0 1.0) (draw-line 0.5 0.0 0.0 1.0 0.0))"
            );
            assert!(points_to_line_stencil(0.5, &points[..1]).is_empty());
            assert_eq!(
                show(blank(Box::new(Interval::new(0.0, 1.0), Interval::new(-1.0, 2.0)))),
                "\"\" Interval { left: 0.0, right: 1.0 } Interval { left: -1.0, right: 2.0 }"
            );
            assert_eq!(
                show(horizontal_line(Interval::new(-1.0, 2.0), 0.5)),
                "(draw-line 0.5 -1.0 0 2.0 0) Interval { left: -1.0, right: 2.0 } Interval { left: -0.25, right: 0.25 }"
            );

            // An unrotated box is the polygon of its corners, drawn inside them.
            let corners = [Offset::new(0.0, -0.5), Offset::new(2.0, -0.5), Offset::new(2.0, 0.5), Offset::new(0.0, 0.5)];
            assert_eq!(show(rotated_box(0.0, 2.0, 1.0, 0.25)?), show(round_polygon(&corners, 0.25, -1.0, true)?));
            assert_eq!(
                write_string(rotated_box(0.0, 2.0, 1.0, 0.25)?.expr()),
                "(polygon (0.125 0.375 1.875 0.375 1.875 -0.375 0.125 -0.375) 0.25 #t)"
            );
            // At slope 1 the corners are turned by 45 degrees around the origin.
            let turned = rotated_box(1.0, 2.0, 1.0, 0.25)?;
            let h = std::f64::consts::FRAC_1_SQRT_2;
            for (extent, expected) in [(turned.extent(Axis::X), (-0.5 * h, 2.5 * h)), (turned.extent(Axis::Y), (-0.5 * h, 2.5 * h))] {
                assert!((extent.left - expected.0).abs() < 1e-12 && (extent.right - expected.1).abs() < 1e-12, "{extent:?}");
            }

            // A solid slur between two curves a thickness apart; a dash
            // pattern that is not a proper list is an error.
            let curve = Bezier { control: [Offset::new(0.0, 0.0), Offset::new(1.0, 1.0), Offset::new(3.0, 1.0), Offset::new(4.0, 0.0)] };
            assert_eq!(
                write_string(slur(curve, 0.5, 0.125, Value::NIL)?.expr()),
                "(path 0.125 (moveto 0.0 0.0 curveto 1.0 1.25 3.0 1.25 4.0 0.0 lineto 4.0 0.0 curveto 3.0 0.75 1.0 0.75 0.0 0.0 closepath) round round #t)"
            );
            assert!(slur(curve, 0.5, 0.125, Value::cons(Value::int(1), Value::int(2))).is_err());
            Ok(())
        });
    }
}
