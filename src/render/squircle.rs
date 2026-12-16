//! Continuous-corner ("squircle") rounded rectangles.
//!
//! Port of Figma's corner-smoothing algorithm: each corner is a circular arc
//! eased into the straight edges by two cubic Béziers, so curvature changes
//! continuously instead of jumping at the tangent points.

/// A point in DIPs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// One segment of the outline, in drawing order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    Line(Point),
    Cubic(Point, Point, Point),
    /// Clockwise circular arc of the given radius ending at the point.
    Arc(Point, f32),
}

#[derive(Clone, Copy, Debug)]
struct CornerParams {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    p: f32,
    arc: f32,
    radius: f32,
}

fn corner_params(radius: f32, smoothing: f32, budget: f32) -> CornerParams {
    let radius = radius.min(budget);
    if radius <= f32::EPSILON {
        return CornerParams {
            a: 0.0,
            b: 0.0,
            c: 0.0,
            d: 0.0,
            p: 0.0,
            arc: 0.0,
            radius: 0.0,
        };
    }
    // Shrink the smoothing when the corner doesn't have room for it (pills).
    let smoothing = smoothing.min(budget / radius - 1.0).max(0.0);
    let p = ((1.0 + smoothing) * radius).min(budget);

    let arc_measure = 90.0 * (1.0 - smoothing);
    let arc = (arc_measure / 2.0).to_radians().sin() * radius * std::f32::consts::SQRT_2;
    let angle_alpha = (90.0 - arc_measure) / 2.0;
    let p3_to_p4 = radius * (angle_alpha / 2.0).to_radians().tan();
    let angle_beta = 45.0 * smoothing;
    let c = p3_to_p4 * angle_beta.to_radians().cos();
    let d = c * angle_beta.to_radians().tan();
    let b = (p - arc - c - d) / 3.0;
    let a = 2.0 * b;
    CornerParams {
        a,
        b,
        c,
        d,
        p,
        arc,
        radius,
    }
}

/// Outline of a squircle, clockwise from the top edge. Returns the start
/// point and the segments; the figure must be closed by the caller.
pub fn outline(
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    radius: f32,
    smoothing: f32,
) -> (Point, Vec<Segment>) {
    let budget = width.min(height) / 2.0;
    let k = corner_params(radius, smoothing, budget);
    let (r, b) = (left + width, top + height);

    // Each corner: its vertex, the direction of the incoming edge (e1) and of
    // the outgoing edge (e2).
    let corners = [
        ((r, top), (1.0, 0.0), (0.0, 1.0)),
        ((r, b), (0.0, 1.0), (-1.0, 0.0)),
        ((left, b), (-1.0, 0.0), (0.0, -1.0)),
        ((left, top), (0.0, -1.0), (1.0, 0.0)),
    ];

    let at = |v: (f32, f32), e1: (f32, f32), e2: (f32, f32), s: f32, t: f32| Point {
        x: v.0 + e1.0 * s + e2.0 * t,
        y: v.1 + e1.1 * s + e2.1 * t,
    };

    let start = at((left, top), (0.0, -1.0), (1.0, 0.0), 0.0, k.p);
    let mut segments = Vec::with_capacity(16);
    for (v, e1, e2) in corners {
        // Offsets along e1 measured from the vertex (negative = before it).
        let s0 = -k.p;
        segments.push(Segment::Line(at(v, e1, e2, s0, 0.0)));
        if k.p <= f32::EPSILON {
            continue;
        }
        let s1 = s0 + k.a + k.b + k.c;
        segments.push(Segment::Cubic(
            at(v, e1, e2, s0 + k.a, 0.0),
            at(v, e1, e2, s0 + k.a + k.b, 0.0),
            at(v, e1, e2, s1, k.d),
        ));
        let (s2, t2) = (s1 + k.arc, k.d + k.arc);
        if k.arc > f32::EPSILON {
            segments.push(Segment::Arc(at(v, e1, e2, s2, t2), k.radius));
        }
        segments.push(Segment::Cubic(
            at(v, e1, e2, s2 + k.d, t2 + k.c),
            at(v, e1, e2, s2 + k.d, t2 + k.b + k.c),
            at(v, e1, e2, s2 + k.d, t2 + k.a + k.b + k.c),
        ));
    }
    (start, segments)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(seg: &Segment) -> Point {
        match *seg {
            Segment::Line(p) | Segment::Arc(p, _) | Segment::Cubic(_, _, p) => p,
        }
    }

    fn close(a: Point, b: Point) -> bool {
        (a.x - b.x).abs() < 1e-3 && (a.y - b.y).abs() < 1e-3
    }

    #[test]
    fn corners_end_on_the_next_edge() {
        let (start, segs) = outline(0.0, 0.0, 400.0, 180.0, 44.0, 0.6);
        // Last segment returns to the start point.
        assert!(close(end(segs.last().unwrap()), start));
        // After the top-right corner we are on the right edge.
        let after_tr = end(&segs[3]);
        assert!((after_tr.x - 400.0).abs() < 1e-3, "{after_tr:?}");
    }

    #[test]
    fn pill_has_no_room_for_smoothing() {
        let k = corner_params(18.0, 0.6, 18.0);
        assert!((k.p - 18.0).abs() < 1e-4);
        assert!(k.b.abs() < 1e-4 && k.c.abs() < 1e-4 && k.d.abs() < 1e-4);
    }

    #[test]
    fn smoothing_extends_the_corner() {
        let k = corner_params(44.0, 0.6, 90.0);
        assert!((k.p - 44.0 * 1.6).abs() < 1e-3);
        assert!(k.a > 0.0 && k.b > 0.0);
    }
}
