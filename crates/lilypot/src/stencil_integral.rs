//! Skylines of stencils: the outline of a stencil expression as line
//! segments (lily/stencil-integral.cc, lily/include/lazy-skyline-pair.hh,
//! the outline walk of lily/freetype.cc, and `ly:skylines-for-stencil` of
//! lily/skyline-scheme.cc).
//!
//! Curves are approximated by chords about [`QUANTIZATION_UNIT`] long,
//! measured after the transform that is in force.
//!
//! Not ported: the `Grob::...skylines...` callbacks in the lower part of
//! lily/stencil-integral.cc, which need grobs.  They build on
//! [`skylines_from_stencil`] and [`SkylinePair`].

use lilypot_scheme::{R, Value, error, number, prim, sym};

use crate::bezier::Bezier;
use crate::font::FontMetric;
use crate::font::face::OutlineSegment;
use crate::geometry::{Axis, Box, CENTER, DOWN, Direction, Interval, LEFT, Offset, RIGHT, UP, offset_directed};
use crate::grob::{Grob, common_refpoint_of_array, extract_grob_set};
use crate::layout::axis_group_interface::vsize_or;
use crate::misc::{contract, linear_interpolate};
use crate::scm::{assert_smob, to_bool, to_real, type_error};
use crate::skyline::{Segment, Skyline, SkylinePair};
use crate::stencil::{Stencil, as_stencil};
use crate::transform::Transform;
use crate::warn;

/// The length of the chords that stand for a curve.
pub const QUANTIZATION_UNIT: f64 = 0.2;

/// `std::max`: unlike `f64::max`, the result is `a` if either is NaN.
fn max(a: f64, b: f64) -> f64 {
    if a < b { b } else { a }
}

fn sqr(x: f64) -> f64 {
    x * x
}

/// `from_scm<double> (v, 0.0)`.
fn real(v: Value) -> f64 {
    to_real(v, 0.0)
}

/// `from_scm (v, Offset (0.0, 0.0))`: anything but a pair of reals is the
/// origin as a whole.
fn offset_or_origin(v: Value) -> Offset {
    match v.as_pair() {
        Some(p) if number::is_real(p.car()) && number::is_real(p.cdr()) => Offset::from_value(v),
        _ => Offset::new(0.0, 0.0),
    }
}

// ---- access to list elements --------------------------------------------------------
//
// Upstream's `scm_car` and `scm_cdr` are its own versions, which do not
// check their argument: given something that is not a pair they read
// memory they should not, which usually ends the program.  Here that is
// the error of `car` and `cdr`.  Guile's `scm_cadr` and its like do check;
// `chase` raises their error.

/// One of Guile's `scm_c[ad]+r`, given by its name.
fn chase(tree: Value, name: &'static str) -> R {
    let mut tree = tree;
    for op in name[1..name.len() - 1].bytes().rev() {
        let Some(p) = tree.as_pair() else {
            return error::scm_error(
                sym!("wrong-type-arg"),
                name,
                "Wrong type (expecting ~A): ~S",
                Value::list(&[Value::str("pair"), tree]),
                Value::list(&[tree]),
            );
        };
        tree = if op == b'a' { p.car() } else { p.cdr() };
    }
    Ok(tree)
}

/// The reals at the front of the list `expr` and what follows them, read
/// with upstream's `scm_car` and `scm_cdr`.
fn reals_and_rest<const N: usize>(expr: Value) -> R<([f64; N], Value)> {
    let mut out = [0.0; N];
    let mut expr = expr;
    for slot in &mut out {
        *slot = real(expr.car()?);
        expr = expr.cdr()?;
    }
    Ok((out, expr))
}

/// The reals at the front of the list `expr`; further elements are ignored.
fn reals<const N: usize>(expr: Value) -> R<[f64; N]> {
    Ok(reals_and_rest(expr)?.0)
}

// ---- Lazy_skyline_pair -----------------------------------------------------------

/// The sense in which a contour runs around the area it encloses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    /// Counterclockwise.
    Ccw = -1,
    /// Clockwise.
    Cw = 1,
}

/// `Lazy_skyline_pair`: collects segments and builds both skylines from
/// all of them at once, which is much faster than merging them one by one.
pub struct LazySkylinePair {
    a: Axis,
    /// Segments that count for both skylines.
    todo: Vec<Segment>,
    /// Segments that can only be seen from one side, indexed like a
    /// `Drul_array`.
    per_dir_todo: [Vec<Segment>; 2],
    skylines: SkylinePair,
}

fn drul_index(d: Direction) -> usize {
    assert!(d != CENTER, "a pair has no centre");
    usize::from(d > CENTER)
}

impl LazySkylinePair {
    pub fn new(a: Axis) -> LazySkylinePair {
        LazySkylinePair { a, todo: Vec::new(), per_dir_todo: [Vec::new(), Vec::new()], skylines: SkylinePair::new() }
    }

    /// Whether no segment is waiting to be merged (upstream's `empty`).
    /// Segments that are already merged do not count.
    pub fn is_empty(&self) -> bool {
        self.todo.is_empty() && self.per_dir_todo[drul_index(UP)].is_empty() && self.per_dir_todo[drul_index(DOWN)].is_empty()
    }

    pub fn axis(&self) -> Axis {
        self.a
    }

    pub fn add_segment(&mut self, tr: &Transform, p1: Offset, p2: Offset) {
        self.todo.push([tr.apply(p1), tr.apply(p2)]);
    }

    /// Adds a segment of a contour, which is only visible from the side
    /// the contour's orientation tells.
    pub fn add_contour_segment(&mut self, tr: &Transform, orientation: Orientation, p1: Offset, p2: Offset) {
        let seg = [tr.apply(p1), tr.apply(p2)];
        // LEFT and DOWN are the same direction, as are RIGHT and UP.
        if (seg[0][self.a] > seg[1][self.a]) == (orientation == Orientation::Ccw) {
            self.per_dir_todo[drul_index(if self.a == Axis::X { UP } else { LEFT })].push(seg);
        } else {
            self.per_dir_todo[drul_index(if self.a == Axis::X { DOWN } else { RIGHT })].push(seg);
        }
    }

    /// Adds a segment drawn with a round pen (upstream's `add_segment`
    /// with a thickness).
    pub fn add_thick_segment(&mut self, tr: &Transform, p1: Offset, p2: Offset, thickness: f64) {
        if thickness == 0.0 {
            self.add_segment(tr, p1, p2);
            return;
        }
        // Quirk: the pen is measured along the x axis only, whatever the
        // transform does to the y axis.
        let radius = (tr.apply(Offset::new(thickness / 2.0, 0.0)) - tr.apply(Offset::new(0.0, 0.0))).length();

        let mut widen = Offset::default();
        widen[self.a] = radius;
        let mut pad = Offset::default();
        pad[self.a.other()] = radius;

        let mut p1 = tr.apply(p1);
        let mut p2 = tr.apply(p2);
        if p1[self.a] > p2[self.a] {
            std::mem::swap(&mut p1, &mut p2);
        }
        p1 -= widen;
        p2 += widen;

        // Quirk: a rough picture of the pen.  The segment is lengthened
        // by the radius along the horizon and moved by it either way
        // across, whatever its slope.
        for d in [DOWN, UP] {
            self.per_dir_todo[drul_index(d)].push([p1 + d.sign() * pad, p2 + d.sign() * pad]);
        }
    }

    pub fn add_box(&mut self, tr: &Transform, b: Box) {
        let ps = [
            Offset::new(b.x.at(LEFT), b.y.at(DOWN)),
            Offset::new(b.x.at(LEFT), b.y.at(UP)),
            Offset::new(b.x.at(RIGHT), b.y.at(UP)),
            Offset::new(b.x.at(RIGHT), b.y.at(DOWN)),
        ];
        for i in 0..4 {
            self.add_contour_segment(tr, Orientation::Cw, ps[i], ps[(i + 1) % 4]);
        }
    }

    /// Merges the segments collected so far into the skylines.
    pub fn merge(&mut self) {
        for d in [DOWN, UP] {
            let i = drul_index(d);
            if self.todo.is_empty() && self.per_dir_todo[i].is_empty() {
                continue;
            }

            self.per_dir_todo[i].extend_from_slice(&self.todo);
            self.skylines[d].merge(&Skyline::from_segments(&self.per_dir_todo[i], self.a, d));
            self.per_dir_todo[i].clear();
        }
        self.todo.clear();
    }

    pub fn to_pair(&mut self) -> SkylinePair {
        self.merge();
        self.skylines.clone()
    }
}

// ---- utility functions -----------------------------------------------------------

/// From a nested list, the first list of numbers; `#f` if there is none.
/// Useful for polygons.
pub fn get_number_list(l: Value) -> Value {
    if let Some(p) = l.as_pair() {
        if number::is_number(p.car()) {
            return l;
        }
        let res = get_number_list(p.car());
        if res.is_false() {
            return get_number_list(p.cdr());
        }
        return res;
    }
    Value::FALSE
}

/// From a nested list, the first list that looks like a path expression;
/// `#f` if there is none.
pub fn get_path_list(l: Value) -> Value {
    let mut l = l;
    while let Some(p) = l.as_pair() {
        let head = p.car();
        if head.is_symbol()
            && (head == sym!("moveto")
                || head == sym!("rmoveto")
                || head == sym!("lineto")
                || head == sym!("rlineto")
                || head == sym!("curveto")
                || head == sym!("rcurveto")
                || head == sym!("closepath"))
        {
            return l;
        }
        let res = get_path_list(head);
        if res.is_true() {
            return res;
        }
        l = p.cdr();
    }
    Value::FALSE
}

// ---- segments of the drawing primitives --------------------------------------------

/// `expr`: thickness, start and end point.
pub fn add_draw_line_segments(skyline: &mut LazySkylinePair, transform: &Transform, expr: Value) -> R<()> {
    let [thick, x0, y0, x1, y1] = reals(expr)?;
    skyline.add_thick_segment(transform, Offset::new(x0, y0), Offset::new(x1, y1), thick);
    Ok(())
}

/// `expr`: the radii, the angles of the ends in degrees, the thickness,
/// and whether the ends are connected and whether the shape is filled.
pub fn add_partial_ellipse_segments_scm(skyline: &mut LazySkylinePair, transform: &Transform, expr: Value) -> R<()> {
    let ([x_rad, y_rad, start, end, th], expr) = reals_and_rest(expr)?;
    let connect = to_bool(expr.car()?);
    let expr = expr.cdr()?;
    let fill = to_bool(expr.car()?);
    add_partial_ellipse_segments(skyline, transform, Offset::new(x_rad, y_rad), start, end, th, connect, fill);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn add_partial_ellipse_segments(
    skyline: &mut LazySkylinePair,
    transform: &Transform,
    rad: Offset,
    start: f64,
    end: f64,
    th: f64,
    connect: bool,
    fill: bool,
) {
    let mut end = end;
    if end == start {
        end += 360.0;
    }

    let x_scale = (sqr(transform.get_xx()) + sqr(transform.get_yx())).sqrt();
    let y_scale = (sqr(transform.get_xy()) + sqr(transform.get_yy())).sqrt();

    let quantization =
        max(1.0, contract(rad[Axis::X], x_scale, rad[Axis::Y] * y_scale) * std::f64::consts::PI / QUANTIZATION_UNIT) as usize;

    let mut last = Offset::default();
    let mut first = Offset::default();
    for i in 0..=quantization {
        let ang = linear_interpolate(i as f64, 0.0, quantization as f64, start, end);
        let mut pt = offset_directed(ang);
        pt[Axis::X] *= rad[Axis::X];
        pt[Axis::Y] *= rad[Axis::Y];
        if i > 0 {
            skyline.add_thick_segment(transform, last, pt, th);
        } else {
            first = pt;
        }
        last = pt;
    }

    if connect || fill {
        skyline.add_thick_segment(transform, first, last, th);
    }
}

/// `expr`: the distances of the left, right, bottom and top edges from
/// the origin, and the blot diameter.
pub fn add_round_filled_box_segments(skyline: &mut LazySkylinePair, transform: &Transform, expr: Value) -> R<()> {
    let [left, right, bottom, top, diameter] = reals(expr)?;

    let x = Interval::new(-left, right);
    let y = Interval::new(-bottom, top);
    if x.is_empty() || y.is_empty() {
        return Ok(());
    }

    let x_scale = (sqr(transform.get_xx()) + sqr(transform.get_yx())).sqrt();
    let y_scale = (sqr(transform.get_xy()) + sqr(transform.get_yy())).sqrt();
    let rounded = diameter * max(x_scale, y_scale) > 0.5;
    let rotated = transform.get_yx() != 0.0 || transform.get_xy() != 0.0;

    if !rotated && !rounded {
        // A simple box.
        let b = Box::new(Interval::new(-left, right), Interval::new(-bottom, top));
        skyline.add_box(transform, b);
        return Ok(());
    }

    let quantization =
        max(0.0, f64::from(u8::from(rounded)) * diameter * (x_scale + y_scale) * std::f64::consts::PI / QUANTIZATION_UNIT / 8.0) as usize;
    // Without quantization there is no need to draw rounded corners: the
    // effective radius for the skyline is 0.
    let radius = if quantization != 0 { diameter / 2.0 } else { 0.0 };

    // The straight edges.
    let edges = [
        [Offset::new(-left, -bottom + radius), Offset::new(-left, top - radius)],
        [Offset::new(-left + radius, top), Offset::new(right - radius, top)],
        [Offset::new(right, top - radius), Offset::new(right, -bottom + radius)],
        [Offset::new(right - radius, -bottom), Offset::new(-left + radius, -bottom)],
    ];
    for [from, to] in edges {
        skyline.add_contour_segment(transform, Orientation::Cw, from, to);
    }

    // The rounded corners.
    if radius != 0.0 {
        let cx = Interval::new(-left + radius, right - radius);
        let cy = Interval::new(-bottom + radius, top - radius);

        for v in [DOWN, UP] {
            for h in [LEFT, RIGHT] {
                let mut last = Offset::default();
                for i in 0..=quantization {
                    let ang = linear_interpolate(i as f64, 0.0, quantization as f64, 0.0, 90.0);
                    let mut pt = offset_directed(ang);
                    pt *= radius;
                    let inter = Offset::new(contract(h.sign(), pt[Axis::X], cx.at(h)), contract(v.sign(), pt[Axis::Y], cy.at(v)));

                    // Quirk: unlike the edges, the corners are not added
                    // as contour segments, so they count for both skylines.
                    if i > 0 {
                        skyline.add_segment(transform, last, inter);
                    }
                    last = inter;
                }
            }
        }
    }
    Ok(())
}

/// `expr`: the thickness and the four control points.
pub fn add_draw_bezier_segments_scm(skyline: &mut LazySkylinePair, transform: &Transform, expr: Value) -> R<()> {
    let [th, x0, y0, x1, y1, x2, y2, x3, y3] = reals(expr)?;
    let ps = [Offset::new(x0, y0), Offset::new(x1, y1), Offset::new(x2, y2), Offset::new(x3, y3)];
    add_draw_bezier_segments(skyline, transform, th, &ps);
    Ok(())
}

pub fn add_draw_bezier_segments(skyline: &mut LazySkylinePair, transform: &Transform, th: f64, control: &[Offset; 4]) {
    let curve = Bezier { control: *control };

    // The length of the control polygon bounds that of the curve.
    let mut len = 0.0;
    let mut last = Offset::default();
    for (i, point) in control.iter().enumerate() {
        let transformed = transform.apply(*point);
        if i > 0 {
            len += (transformed - last).length();
        }
        last = transformed;
    }

    let quantization = max(0.0, len / QUANTIZATION_UNIT) as usize;

    last = curve.control[0];
    for i in 1..quantization {
        let t = i as f64 / quantization as f64;
        let pt = curve.curve_point(t);
        skyline.add_thick_segment(transform, last, pt, th);
        last = pt;
    }

    skyline.add_thick_segment(transform, last, curve.control[3], th);
}

/// Converts a path into lists of 4 (line) or 8 (curve) absolute
/// coordinates.  For example,
///
/// ```text
/// (moveto 1 2 lineto 3 4 rlineto -1 -1 curveto
///  3 3 5 5 6 6 rcurveto -1 -1 -1 -1 -1 -1 closepath)
/// ```
///
/// becomes
///
/// ```text
/// ((1 2 3 4)
///  (3 4 2 3)
///  (2 3 3 3 5 5 6 6)
///  (6 6 5 5 5 5 5 5)
///  (5 5 1 2))
/// ```
///
/// (The comment upstream gives `(6 6 5 5 4 4 3 3)` and `(3 3 1 2)` for the
/// last two, but all points of a relative curve are relative to its start.)
pub fn all_commands_to_absolute_and_group(expr: Value) -> R {
    let reals_list = |coordinates: &[f64]| Value::list(&coordinates.iter().map(|c| Value::real(*c)).collect::<Vec<_>>());
    let mut expr = expr;
    let mut out = Value::NIL;
    let mut start = Offset::new(0.0, 0.0);
    let mut current = Offset::new(0.0, 0.0);
    let mut first = true;
    while let Some(p) = expr.as_pair() {
        let head = p.car();
        if head == sym!("moveto") || (head == sym!("rmoveto") && first) {
            let x = real(chase(expr, "cadr")?);
            let y = real(chase(expr, "caddr")?);
            start = Offset::new(x, y);
            current = start;
            expr = chase(expr, "cdddr")?;
        } else if head == sym!("rmoveto") {
            let x = real(chase(expr, "cadr")?);
            let y = real(chase(expr, "caddr")?);
            start = Offset::new(x, y) + current;
            current = start;
            expr = chase(expr, "cdddr")?;
        } else if head == sym!("lineto") {
            let x = real(chase(expr, "cadr")?);
            let y = real(chase(expr, "caddr")?);
            out = Value::cons(reals_list(&[current.x, current.y, x, y]), out);
            current = Offset::new(x, y);
            expr = chase(expr, "cdddr")?;
        } else if head == sym!("rlineto") {
            let x = real(chase(expr, "cadr")?);
            let y = real(chase(expr, "caddr")?);
            out = Value::cons(reals_list(&[current.x, current.y, x + current.x, y + current.y]), out);
            current = Offset::new(x, y) + current;
            expr = chase(expr, "cdddr")?;
        } else if head == sym!("curveto") {
            let x1 = real(chase(expr, "cadr")?);
            let ([y1, x2, y2, x3, y3], rest) = reals_and_rest(chase(expr, "cddr")?)?;
            expr = rest;
            out = Value::cons(reals_list(&[current.x, current.y, x1, y1, x2, y2, x3, y3]), out);
            current = Offset::new(x3, y3);
        } else if head == sym!("rcurveto") {
            let x1 = real(chase(expr, "cadr")?);
            let ([y1, x2, y2, x3, y3], rest) = reals_and_rest(chase(expr, "cddr")?)?;
            expr = rest;
            out = Value::cons(
                reals_list(&[
                    current.x,
                    current.y,
                    x1 + current.x,
                    y1 + current.y,
                    x2 + current.x,
                    y2 + current.y,
                    x3 + current.x,
                    y3 + current.y,
                ]),
                out,
            );
            current = Offset::new(x3, y3) + current;
        } else if head == sym!("closepath") {
            if current.x != start.x || current.y != start.y {
                out = Value::cons(reals_list(&[current.x, current.y, start.x, start.y]), out);
                current = start;
            }
            expr = p.cdr();
        } else {
            warn::warning("Malformed path for path stencil.", "");
            // Quirk: what was understood so far is returned in reverse order.
            return Ok(out);
        }
        first = false;
    }
    Ok(Value::list(&out.iter().collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>()))
}

/// `expr`: the thickness followed by the path commands.
fn internal_add_path_segments(skyline: &mut LazySkylinePair, transform: &Transform, expr: Value) -> R<()> {
    let blot = expr.car()?;
    let path = all_commands_to_absolute_and_group(expr.cdr()?)?;
    for s in path.iter() {
        if s.list_len() == Some(4) {
            add_draw_line_segments(skyline, transform, Value::cons(blot, s))?;
        } else {
            add_draw_bezier_segments_scm(skyline, transform, Value::cons(blot, s))?;
        }
    }
    Ok(())
}

/// `expr`: the thickness and whatever holds the list of path commands;
/// what follows the commands is of no interest here.
pub fn add_path_segments(skyline: &mut LazySkylinePair, transform: &Transform, expr: Value) -> R<()> {
    internal_add_path_segments(skyline, transform, Value::cons(expr.car()?, get_path_list(expr.cdr()?)))
}

/// `expr`: the coordinates and the blot diameter, which is taken as the
/// thickness of the outline.
pub fn add_polygon_segments(skyline: &mut LazySkylinePair, transform: &Transform, expr: Value) -> R<()> {
    let coords = get_number_list(expr.car()?);
    let blot_diameter = expr.cdr()?.car()?;

    let mut l = Vec::new();
    let mut s = coords;
    while let Some(p) = s.as_pair() {
        l.push(if l.is_empty() { sym!("moveto") } else { sym!("lineto") });
        l.push(p.car());
        l.push(chase(s, "cadr")?);
        s = chase(s, "cddr")?;
    }
    l.push(sym!("closepath"));
    internal_add_path_segments(skyline, transform, Value::cons(blot_diameter, Value::list(&l)))
}

// ---- glyphs -----------------------------------------------------------------------

/// `ly_FT_add_outline_to_skyline`: adds the outline of a glyph, given in
/// font units together with whether its contours run the TrueType way.
/// A glyph without outline is represented by `dimensions`, its metrics
/// box.
pub fn add_outline_to_skyline(
    lazy: &mut LazySkylinePair,
    transform: &Transform,
    outline: Option<(Vec<OutlineSegment>, bool)>,
    dimensions: Box,
) {
    let Some((outline, is_tt)) = outline else {
        lazy.add_box(transform, dimensions);
        return;
    };

    // TrueType and PostScript fonts have opposite ideas about contour
    // orientation.
    let orientation = if is_tt { Orientation::Cw } else { Orientation::Ccw };

    for segment in outline {
        match segment {
            OutlineSegment::Line(from, to) => lazy.add_contour_segment(transform, orientation, from, to),
            OutlineSegment::Cubic(control) => {
                let curve = Bezier { control };
                let start = transform.apply(curve.control[0]);
                let end = transform.apply(curve.control[3]);
                // Unlike for the drawing primitives, the chord is measured.
                let quantization = 2.max(((end - start).length() / 0.2) as i32) as usize;

                let mut cur = curve.control[0];
                for i in 1..quantization {
                    let pt = curve.curve_point(i as f64 / quantization as f64);
                    lazy.add_contour_segment(transform, orientation, cur, pt);
                    cur = pt;
                }
                // Quirk: the last piece of every curve is not added as a
                // contour segment, so it counts for both skylines.
                lazy.add_segment(transform, cur, curve.control[3]);
            }
        }
    }
}

/// Whether FreeType can load the glyph.  If it cannot, its glyph slot is
/// left cleared, which upstream reads as a glyph without outline and with
/// an empty metrics box.
fn loadable_glyph(signed_idx: usize, num_glyphs: u32) -> bool {
    // An invalid or negative index has its high bits set, also in the
    // FT_UInt that upstream converts it to.
    u32::try_from(signed_idx).is_ok_and(|idx| idx < num_glyphs)
}

/// `SCM_ASSERT_TYPE` on the font of a glyph expression; the subr is the
/// name of the C++ function as it is.
fn wrong_font<T>(subr: &str, fm_scm: Value, expected: &str) -> R<T> {
    error::wrong_type_expecting(subr, 1, expected, fm_scm)
}

/// `expr`: the font and the glyph name.
pub fn add_named_glyph_segments(skyline: &mut LazySkylinePair, transform: &Transform, expr: Value) -> R<()> {
    const SUBR: &str = "add_named_glyph_segments";
    let fm_scm = expr.car()?;
    let glyph = expr.cdr()?.car()?;
    // Upstream's conversion to a C++ string asserts this.
    assert!(glyph.is_string(), "the name of a glyph must be a string");
    let glyph_s = glyph.as_string().unwrap_or_default();

    // Upstream dereferences a null pointer unless the font is a scaled
    // font; that is reported like a font that is not an OpenType font.
    let Some(modified) = fm_scm.downcast::<FontMetric>().and_then(FontMetric::as_modified) else {
        return wrong_font(SUBR, fm_scm, "OpenType font");
    };
    let Some(open_fm) = modified.original_font().as_open_type() else {
        return wrong_font(SUBR, fm_scm, "OpenType font");
    };

    let gidx = open_fm.name_to_index(&glyph_s);
    // The best approximation of the width, based on how it would be
    // calculated in the OpenType font code if it were based on real extents.
    let dimensions = open_fm.get_unscaled_indexed_char_dimensions(gidx);
    let mut bbox = dimensions;
    bbox.scale(modified.get_magnification() * open_fm.design_size() / open_fm.get_units_per_em());
    // The real bounding box of the outline.
    let real_bbox = open_fm.get_glyph_outline_bbox(gidx);

    let scale = bbox[Axis::X].length() / real_bbox[Axis::X].length();

    let mut local = *transform;
    local.scale(scale, scale);

    let outline = if loadable_glyph(gidx, open_fm.face().num_glyphs()) { open_fm.glyph_outline(gidx) } else { None };
    add_outline_to_skyline(skyline, &local, outline, dimensions);
    Ok(())
}

/// `expr`: the arguments of a `glyph-string` expression, of which the
/// font and the list of glyphs (width, height, offsets and index of each)
/// are used.
pub fn add_glyph_string_segments(skyline: &mut LazySkylinePair, transform: &Transform, expr: Value) -> R<()> {
    const SUBR: &str = "add_glyph_string_segments";
    let fm_scm = expr.car()?;
    // Skip the font name, the size and the CID flag.
    let whxy = expr.cdr()?.cdr()?.cdr()?.cdr()?.car()?;

    let Some(pango_fm) = fm_scm.downcast::<FontMetric>().and_then(FontMetric::as_pango) else {
        return wrong_font(SUBR, fm_scm, "Pango font");
    };

    let mut widths = Vec::new();
    let mut heights = Vec::new();
    let mut xos = Vec::new();
    let mut yos = Vec::new();
    let mut glyph_indices: Vec<i32> = Vec::new();
    for now in whxy.iter() {
        widths.push(real(now.car()?));
        let now = now.cdr()?;
        heights.push(if is_real_pair(now.car()?) { Interval::from_value(now.car()?) } else { Interval::new(0.0, 0.0) });
        let now = now.cdr()?;
        xos.push(real(now.car()?));
        let now = now.cdr()?;
        yos.push(real(now.car()?));
        let now = now.cdr()?;
        glyph_indices.push(int_or_zero(now.car()?));
    }

    let mut cumulative_x = 0.0;
    for i in 0..widths.len() {
        let pt0 = Offset::new(cumulative_x + xos[i], heights[i].at(DOWN) + yos[i]);
        let pt1 = Offset::new(cumulative_x + widths[i] + xos[i], heights[i].at(UP) + yos[i]);
        cumulative_x += widths[i];

        let mut kerned_bbox = Box::default();
        kerned_bbox.add_point(pt0);
        kerned_bbox.add_point(pt1);
        // A negative index wraps around, as it does when upstream converts
        // it to size_t.
        let gidx = glyph_indices[i] as usize;
        let real_bbox = pango_fm.get_scaled_indexed_char_dimensions(gidx);
        let bbox = pango_fm.get_unscaled_indexed_char_dimensions(gidx);

        // The scales may have rounding error but should be close.
        let xlen = real_bbox[Axis::X].length() / bbox[Axis::X].length();
        let ylen = real_bbox[Axis::Y].length() / bbox[Axis::Y].length();

        // The value is NaN for white space, in which case filler is all
        // that is wanted, so the kerned box is fine.  An infinite value
        // likely means a font whose measurements are hard to get from
        // the Pango font; the kerned box has to do for it as well.
        if xlen.is_nan() || ylen.is_nan() || xlen.is_infinite() || ylen.is_infinite() {
            skyline.add_box(transform, kerned_bbox);
        } else {
            assert!((xlen - ylen).abs() < 10e-3, "a glyph must be scaled alike along both axes");

            let scale_factor = max(xlen, ylen);
            // The three operations below move the glyph from its original
            // coordinates to the current ones.  Upstream calls this
            // extremely fishy: the two translations cancel along y only.
            let mut transcopy = *transform;
            transcopy
                .translate(Offset::new(kerned_bbox[Axis::X].at(LEFT), kerned_bbox[Axis::Y].at(DOWN) - real_bbox[Axis::Y].at(DOWN)))
                .translate(Offset::new(real_bbox[Axis::X].at(LEFT), real_bbox[Axis::Y].at(DOWN)))
                .scale(scale_factor, scale_factor)
                .translate(-Offset::new(bbox[Axis::X].at(LEFT), bbox[Axis::Y].at(DOWN)));
            let num_glyphs = pango_fm.face().map_or(0, |face| face.num_glyphs());
            let outline = if loadable_glyph(gidx, num_glyphs) { pango_fm.glyph_outline(gidx) } else { None };
            add_outline_to_skyline(skyline, &transcopy, outline, bbox);
        }
    }
    Ok(())
}

/// `is_scm<Interval>`.
fn is_real_pair(v: Value) -> bool {
    v.as_pair().is_some_and(|p| number::is_real(p.car()) && number::is_real(p.cdr()))
}

/// `from_scm<int> (v, 0)`: an exact integer that fits an `int`, else 0.
fn int_or_zero(v: Value) -> i32 {
    if !number::is_exact_integer(v) {
        return 0;
    }
    number::to_i64(v).and_then(|n| i32::try_from(n).ok()).unwrap_or(0)
}

// ---- stencil expressions ------------------------------------------------------------

/// Dispatches a stencil expression to the function that knows its shape,
/// with the transform accumulated from the enclosing expressions.
fn interpret_stencil_for_skyline(skyline: &mut LazySkylinePair, transform: &Transform, expr: Value) -> R<()> {
    if expr.is_nil() || expr.with_str(str::is_empty) == Some(true) {
        return Ok(());
    }

    let head = expr.car()?;
    let rest = expr.cdr()?;
    if head == sym!("combine-stencil") {
        for s in rest.iter() {
            interpret_stencil_for_skyline(skyline, transform, s)?;
        }
    } else if head == sym!("translate-stencil") {
        let p = offset_or_origin(chase(expr, "cadr")?);
        let mut local = *transform;
        local.translate(p);
        interpret_stencil_for_skyline(skyline, &local, chase(expr, "caddr")?)?;
    } else if head == sym!("scale-stencil") {
        let x = real(chase(expr, "caadr")?);
        let y = real(chase(expr, "cadadr")?);
        let mut local = *transform;
        local.scale(x, y);
        interpret_stencil_for_skyline(skyline, &local, chase(expr, "caddr")?)?;
    } else if head == sym!("rotate-stencil") {
        let ang = real(chase(expr, "caadr")?);
        let center = offset_or_origin(chase(expr, "cadadr")?);
        let mut local = *transform;
        local.rotate(ang, center);
        interpret_stencil_for_skyline(skyline, &local, chase(expr, "caddr")?)?;
    } else if head == sym!("grob-cause") || head == sym!("color") || head == sym!("output-attributes") {
        interpret_stencil_for_skyline(skyline, transform, chase(expr, "caddr")?)?;
    } else if head == sym!("utf-8-string") {
        // The glyphs the string was set in.
        let orig = chase(expr, "cdddr")?.car()?;
        interpret_stencil_for_skyline(skyline, transform, orig)?;
    } else if head == sym!("with-outline") {
        // The outline, not the drawing.
        interpret_stencil_for_skyline(skyline, transform, chase(expr, "cadr")?)?;
    } else if head == sym!("draw-line") {
        add_draw_line_segments(skyline, transform, rest)?;
    } else if head == sym!("dashed-line") {
        // Thickness, the lengths of the dashes and the gaps (which are of
        // no interest), and the end point relative to the start.
        let th = rest.car()?;
        let end = rest.cdr()?.cdr()?.cdr()?;
        let x1 = end.car()?;
        let x2 = end.cdr()?.car()?;
        skyline.add_thick_segment(transform, Offset::new(0.0, 0.0), Offset::new(real(x1), real(x2)), real(th));
    } else if head == sym!("circle") {
        let [rad, th] = reals(rest)?;
        add_partial_ellipse_segments(skyline, transform, Offset::new(rad, rad), 0.0, 360.0, th, false, true);
    } else if head == sym!("ellipse") {
        let [x_rad, y_rad, th] = reals(rest)?;
        add_partial_ellipse_segments(skyline, transform, Offset::new(x_rad, y_rad), 0.0, 360.0, th, false, true);
    } else if head == sym!("partial-ellipse") {
        add_partial_ellipse_segments_scm(skyline, transform, rest)?;
    } else if head == sym!("round-filled-box") {
        add_round_filled_box_segments(skyline, transform, rest)?;
    } else if head == sym!("named-glyph") {
        add_named_glyph_segments(skyline, transform, rest)?;
    } else if head == sym!("polygon") {
        add_polygon_segments(skyline, transform, rest)?;
    } else if head == sym!("path") {
        add_path_segments(skyline, transform, rest)?;
    } else if head == sym!("glyph-string") {
        add_glyph_string_segments(skyline, transform, rest)?;
    }
    // Nothing is said about other expressions: checking stencil
    // expressions is the business of the code that registers their heads.
    Ok(())
}

/// The skylines of the stencil `sten` along the horizon axis `a`; two
/// empty skylines if `sten` is not a stencil.  `rot` is the value of a
/// grob's `rotation` property: unless it is a pair, the stencil is taken
/// as it is.
pub fn skylines_from_stencil(sten: Value, rot: Value, a: Axis) -> R<SkylinePair> {
    let mut lazy = LazySkylinePair::new(a);
    let Some(s) = as_stencil(sten) else { return Ok(lazy.to_pair()) };

    let mut maybe_rotated = *s;
    if rot.is_pair() {
        let angle = real(rot.car()?);
        // The centre of the rotation is relative to the extent of the stencil.
        let x = real(chase(rot, "cadr")?);
        let y = real(chase(rot, "caddr")?);

        maybe_rotated.rotate_degrees(angle, Offset::new(x, y));
    }

    interpret_stencil_for_skyline(&mut lazy, &Transform::IDENTITY, maybe_rotated.expr())?;
    if lazy.is_empty() && !s.is_empty_on(Axis::X) && !s.is_empty_on(Axis::Y) {
        // The fallback if the expression does not tell the outline, as
        // with embedded PostScript.  Quirk: this is the extent of the
        // stencil before the rotation.
        lazy.add_box(&Transform::IDENTITY, s.extent_box());
    }
    Ok(lazy.to_pair())
}

// ---- the skyline callbacks of `Grob` -----------------------------------------------

/// `INT_MAX`, the default end of a pure range.
const INT_MAX: usize = i32::MAX as usize;

/// `Grob::maybe_pure_internal_simple_skylines_from_extents`: skylines of
/// the extent box; an ignored axis counts as infinite.
fn maybe_pure_internal_simple_skylines_from_extents(
    me: &'static Grob,
    a: Axis,
    pure: bool,
    beg: usize,
    end: usize,
    ignore_x: bool,
    ignore_y: bool,
) -> R {
    // We don't know how far spanners stretch along the X axis before line
    // breaking; better have them take up the whole thing.
    let xex = if ignore_x { Interval::new(f64::NEG_INFINITY, f64::INFINITY) } else { me.extent(Some(me), Axis::X)? };
    // The height of a cross-staff grob is known only much later, hence
    // the brute force approximation.
    let yex =
        if ignore_y { Interval::new(f64::NEG_INFINITY, f64::INFINITY) } else { me.maybe_pure_extent(Some(me), Axis::Y, pure, beg, end)? };
    if xex.is_empty() || yex.is_empty() {
        return Ok(SkylinePair::new().to_value());
    }
    Ok(SkylinePair::from_boxes(&[Box::new(xex, yex)], a).to_value())
}

/// `LY_ASSERT_SMOB (Grob, smob, 1)` in the callback `function`.
fn grob_arg(function: &str, smob: Value) -> R<&'static Grob> {
    assert_smob::<Grob>(function, 1, smob, "Grob")
}

/// `Grob::pure_simple_vertical_skylines_from_extents`.
pub fn pure_simple_vertical_skylines_from_extents(smob: Value, beg: Value, end: Value) -> R {
    let me = grob_arg("pure_simple_vertical_skylines_from_extents", smob)?;
    // The widths cannot be measured before line breaking, so the width is
    // taken to be infinite.
    maybe_pure_internal_simple_skylines_from_extents(me, Axis::X, true, vsize_or(beg, 0), vsize_or(end, INT_MAX), true, false)
}

/// `Grob::simple_vertical_skylines_from_extents`.
pub fn simple_vertical_skylines_from_extents(smob: Value) -> R {
    let me = grob_arg("simple_vertical_skylines_from_extents", smob)?;
    maybe_pure_internal_simple_skylines_from_extents(me, Axis::X, false, 0, 0, false, false)
}

/// `Grob::pure_simple_horizontal_skylines_from_extents`.
pub fn pure_simple_horizontal_skylines_from_extents(smob: Value, beg: Value, end: Value) -> R {
    let me = grob_arg("pure_simple_horizontal_skylines_from_extents", smob)?;
    // The Y extent of a cross-staff grob is known only after the spacing
    // of the axis groups, so it is taken to be infinite.
    let cross_staff = to_bool(me.get_property(sym!("cross-staff"))?);
    maybe_pure_internal_simple_skylines_from_extents(me, Axis::Y, true, vsize_or(beg, 0), vsize_or(end, INT_MAX), false, cross_staff)
}

/// `Grob::simple_horizontal_skylines_from_extents`.
pub fn simple_horizontal_skylines_from_extents(smob: Value) -> R {
    let me = grob_arg("simple_horizontal_skylines_from_extents", smob)?;
    let cross_staff = to_bool(me.get_property(sym!("cross-staff"))?);
    maybe_pure_internal_simple_skylines_from_extents(me, Axis::Y, false, 0, 0, false, cross_staff)
}

/// `Grob::vertical_skylines_from_stencil`.
pub fn vertical_skylines_from_stencil(smob: Value) -> R {
    let me = grob_arg("vertical_skylines_from_stencil", smob)?;
    let mut p = skylines_from_stencil(me.get_property(sym!("stencil"))?, me.get_property(sym!("rotation"))?, Axis::X)?;
    p.pad(to_real(me.get_property(sym!("skyline-horizontal-padding"))?, 0.0));
    Ok(p.to_value())
}

/// `Grob::horizontal_skylines_from_stencil`.
pub fn horizontal_skylines_from_stencil(smob: Value) -> R {
    let me = grob_arg("horizontal_skylines_from_stencil", smob)?;
    let mut p = skylines_from_stencil(me.get_property(sym!("stencil"))?, me.get_property(sym!("rotation"))?, Axis::Y)?;
    p.pad(to_real(me.get_property(sym!("skyline-vertical-padding"))?, 0.0));
    Ok(p.to_value())
}

/// `Grob::internal_skylines_from_element_stencils`: the skylines of the
/// elements, merged in the coordinates of `me`.
fn internal_skylines_from_element_stencils(me: &'static Grob, a: Axis, pure: bool, beg: usize, end: usize) -> R {
    let elts = extract_grob_set(Some(me), sym!("elements"))?;
    let x_common = common_refpoint_of_array(&elts, Some(me), Axis::X);
    let y_common = common_refpoint_of_array(&elts, Some(me), Axis::Y);
    let mut x_pos = Vec::with_capacity(elts.len());
    let mut y_pos = Vec::with_capacity(elts.len());
    for elt in &elts {
        x_pos.push(elt.relative_coordinate(x_common, Axis::X)?);
        y_pos.push(elt.maybe_pure_coordinate(y_common, Axis::Y, pure, beg, end)?);
    }
    let my_x = me.relative_coordinate(x_common, Axis::X)?;
    let my_y = me.maybe_pure_coordinate(y_common, Axis::Y, pure, beg, end)?;

    let sym = if a == Axis::X { sym!("vertical-skylines") } else { sym!("horizontal-skylines") };
    let mut res = SkylinePair::new();
    for (i, elt) in elts.iter().enumerate() {
        let skyp_scm = elt.get_maybe_pure_property(sym, pure, beg, end)?;
        if SkylinePair::is_scm(skyp_scm) {
            let mut skyp = SkylinePair::from_value(skyp_scm)?;
            let off = Offset::new(x_pos[i] - my_x, y_pos[i] - my_y);
            skyp.shift(off[a]);
            skyp.raise(off[a.other()]);
            res.merge(&skyp);
        }
    }
    Ok(res.to_value())
}

/// `Grob::vertical_skylines_from_element_stencils`.
pub fn vertical_skylines_from_element_stencils(smob: Value) -> R {
    let me = grob_arg("vertical_skylines_from_element_stencils", smob)?;
    internal_skylines_from_element_stencils(me, Axis::X, false, 0, INT_MAX)
}

/// `Grob::horizontal_skylines_from_element_stencils`.
pub fn horizontal_skylines_from_element_stencils(smob: Value) -> R {
    let me = grob_arg("horizontal_skylines_from_element_stencils", smob)?;
    internal_skylines_from_element_stencils(me, Axis::Y, false, 0, INT_MAX)
}

/// `Grob::pure_vertical_skylines_from_element_stencils`.
pub fn pure_vertical_skylines_from_element_stencils(smob: Value, beg: Value, end: Value) -> R {
    let me = grob_arg("pure_vertical_skylines_from_element_stencils", smob)?;
    // Quirk: unlike the extent-based callbacks, the end defaults to 0.
    internal_skylines_from_element_stencils(me, Axis::X, true, vsize_or(beg, 0), vsize_or(end, 0))
}

/// `Grob::pure_horizontal_skylines_from_element_stencils`.
pub fn pure_horizontal_skylines_from_element_stencils(smob: Value, beg: Value, end: Value) -> R {
    let me = grob_arg("pure_horizontal_skylines_from_element_stencils", smob)?;
    internal_skylines_from_element_stencils(me, Axis::Y, true, vsize_or(beg, 0), vsize_or(end, 0))
}

pub(crate) fn init() {
    prim!("ly:skylines-for-stencil", 2, 0, false, |a| {
        const SUBR: &str = "ly_skylines_for_stencil";
        assert_smob::<Stencil>(SUBR, 1, a[0], "Stencil")?;
        let Some(axis) = Axis::from_value(a[1]) else { return type_error(SUBR, 2, a[1], "axis") };
        Ok(skylines_from_stencil(a[0], Value::NIL, axis)?.to_value())
    });
    prim!("ly:grob::pure-simple-vertical-skylines-from-extents", 3, 0, false, |a| {
        pure_simple_vertical_skylines_from_extents(a[0], a[1], a[2])
    });
    prim!("ly:grob::simple-vertical-skylines-from-extents", 1, 0, false, |a| simple_vertical_skylines_from_extents(a[0]));
    prim!("ly:grob::pure-simple-horizontal-skylines-from-extents", 3, 0, false, |a| {
        pure_simple_horizontal_skylines_from_extents(a[0], a[1], a[2])
    });
    prim!("ly:grob::simple-horizontal-skylines-from-extents", 1, 0, false, |a| simple_horizontal_skylines_from_extents(a[0]));
    prim!("ly:grob::vertical-skylines-from-stencil", 1, 0, false, |a| vertical_skylines_from_stencil(a[0]));
    prim!("ly:grob::horizontal-skylines-from-stencil", 1, 0, false, |a| horizontal_skylines_from_stencil(a[0]));
    prim!("ly:grob::vertical-skylines-from-element-stencils", 1, 0, false, |a| vertical_skylines_from_element_stencils(a[0]));
    prim!("ly:grob::horizontal-skylines-from-element-stencils", 1, 0, false, |a| horizontal_skylines_from_element_stencils(a[0]));
    prim!("ly:grob::pure-vertical-skylines-from-element-stencils", 3, 0, false, |a| {
        pure_vertical_skylines_from_element_stencils(a[0], a[1], a[2])
    });
    prim!("ly:grob::pure-horizontal-skylines-from-element-stencils", 3, 0, false, |a| {
        pure_horizontal_skylines_from_element_stencils(a[0], a[1], a[2])
    });
}

#[cfg(test)]
mod tests {
    use lilypot_scheme::write_string;

    use super::*;
    use crate::stencil::make_line;

    fn datum(text: &str) -> Value {
        lilypot_scheme::reader::read_all(text).expect("datum")[0]
    }

    #[test]
    fn lists_in_expressions() {
        assert_eq!(write_string(get_number_list(datum("((x) ((1 2 3) 4) 5)"))), "(1 2 3)");
        assert_eq!(write_string(get_number_list(datum("(x (y . 1) 2 3)"))), "(2 3)");
        assert_eq!(write_string(get_number_list(datum("(x \"y\" ())"))), "#f");
        assert_eq!(write_string(get_number_list(datum("1"))), "#f");
        assert_eq!(write_string(get_path_list(datum("(1 (x (lineto 1 2)) (moveto 3 4))"))), "(lineto 1 2)");
        assert_eq!(write_string(get_path_list(datum("(1 2 closepath)"))), "(closepath)");
        assert_eq!(write_string(get_path_list(datum("(1 (2) x)"))), "#f");

        // The example upstream gives, with the result its code has.
        let path = "(moveto 1 2 lineto 3 4 rlineto -1 -1 curveto 3 3 5 5 6 6 rcurveto -1 -1 -1 -1 -1 -1 closepath)";
        assert_eq!(
            write_string(all_commands_to_absolute_and_group(datum(path)).expect("path")),
            "((1.0 2.0 3.0 4.0) (3.0 4.0 2.0 3.0) (2.0 3.0 3.0 3.0 5.0 5.0 6.0 6.0) (6.0 6.0 5.0 5.0 5.0 5.0 5.0 5.0) (5.0 5.0 1.0 2.0))"
        );
        // Only the first move may be relative to nothing; closing a path
        // that is closed adds nothing.
        let path = "(rmoveto 1 1 rlineto 1 0 rmoveto 1 1 lineto 1 1 closepath closepath)";
        assert_eq!(
            write_string(all_commands_to_absolute_and_group(datum(path)).expect("path")),
            "((1.0 1.0 2.0 1.0) (3.0 2.0 1.0 1.0) (1.0 1.0 3.0 2.0))"
        );
        assert!(all_commands_to_absolute_and_group(datum("(lineto 1)")).is_err());
        let (key, args) = error::pending();
        assert_eq!(key, sym!("wrong-type-arg"));
        assert_eq!(write_string(args), "(\"caddr\" \"Wrong type (expecting ~A): ~S\" (\"pair\" ()) (()))");
    }

    #[test]
    fn collecting_segments() {
        let b = Box::new(Interval::new(0.0, 2.0), Interval::new(1.0, 3.0));
        for a in Axis::BOTH {
            let mut lazy = LazySkylinePair::new(a);
            assert!(lazy.is_empty());
            assert_eq!(lazy.axis(), a);
            lazy.add_box(&Transform::IDENTITY, b);
            assert!(!lazy.is_empty());
            assert_eq!(lazy.to_pair(), SkylinePair::from_boxes(&[b], a));
            // What is merged does not count any more.
            assert!(lazy.is_empty());
            // Later segments are merged with the earlier ones.
            let mut moved = Transform::IDENTITY;
            moved.translate(Offset::new(1.0, 1.0));
            lazy.add_box(&moved, b);
            let mut moved_box = b;
            moved_box.translate(Offset::new(1.0, 1.0));
            assert_eq!(lazy.to_pair(), SkylinePair::from_boxes(&[b, moved_box], a));
        }

        // A contour only counts for the side its orientation tells: the
        // edges of a box given counterclockwise face inwards.
        let mut lazy = LazySkylinePair::new(Axis::X);
        let (bottom_left, bottom_right) = (Offset::new(0.0, 1.0), Offset::new(2.0, 1.0));
        let (top_left, top_right) = (Offset::new(0.0, 3.0), Offset::new(2.0, 3.0));
        lazy.add_contour_segment(&Transform::IDENTITY, Orientation::Cw, bottom_left, bottom_right);
        lazy.add_contour_segment(&Transform::IDENTITY, Orientation::Cw, top_right, top_left);
        let inside_out = lazy.to_pair();
        assert_eq!((inside_out[UP].max_height(), inside_out[DOWN].max_height()), (1.0, 3.0));

        // A segment without orientation counts for both sides, as does a
        // thick segment without thickness.
        let mut plain = LazySkylinePair::new(Axis::X);
        plain.add_segment(&Transform::IDENTITY, bottom_left, top_right);
        let mut thin = LazySkylinePair::new(Axis::X);
        thin.add_thick_segment(&Transform::IDENTITY, top_right, bottom_left, 0.0);
        let pair = plain.to_pair();
        assert_eq!(pair, thin.to_pair());
        assert_eq!((pair[UP].max_height(), pair[DOWN].max_height()), (3.0, 1.0));
    }

    #[test]
    fn rotation_of_a_grob() {
        let line = make_line(0.25, Offset::new(0.0, 0.0), Offset::new(3.0, 1.0));
        let plain = skylines_from_stencil(line.to_value(), Value::NIL, Axis::X).expect("skylines");
        assert!(!plain.is_empty());
        // Anything but a pair leaves the stencil as it is.
        assert_eq!(skylines_from_stencil(line.to_value(), Value::FALSE, Axis::X).expect("skylines"), plain);

        // The centre is relative to the extent of the stencil.
        let mut rotated = line;
        rotated.rotate_degrees(30.0, Offset::new(-1.0, 1.0));
        for a in Axis::BOTH {
            let expected = skylines_from_stencil(rotated.to_value(), Value::NIL, a).expect("skylines");
            assert_eq!(skylines_from_stencil(line.to_value(), datum("(30 -1 1)"), a).expect("skylines"), expected);
            assert_ne!(expected, skylines_from_stencil(line.to_value(), Value::NIL, a).expect("skylines"));
        }
        assert!(skylines_from_stencil(line.to_value(), datum("(30 -1)"), Axis::X).is_err());

        // What is not a stencil has empty skylines.
        assert_eq!(skylines_from_stencil(Value::FALSE, Value::NIL, Axis::X).expect("skylines"), SkylinePair::new());
        assert_eq!(skylines_from_stencil(Value::NIL, datum("(30 0 0)"), Axis::Y).expect("skylines"), SkylinePair::new());

        // An expression that does not tell the outline is represented by
        // the extent, which is not rotated.
        let extent = Box::new(Interval::new(0.0, 4.0), Interval::new(0.0, 1.0));
        let opaque = Stencil::new(extent, datum("(embedded-ps \"0 0 moveto\")"));
        assert_eq!(
            skylines_from_stencil(opaque.to_value(), datum("(90 0 0)"), Axis::X).expect("skylines"),
            SkylinePair::from_boxes(&[extent], Axis::X)
        );
    }
}
