//! Polygons raised into solids for a 3D view: each cut into triangles, a
//! top and a bottom, and a wall on every edge.

use crate::Shapes;

fn cross(a: (i32, i32), b: (i32, i32), c: (i32, i32)) -> i64 {
    (i64::from(b.0) - i64::from(a.0)) * (i64::from(c.1) - i64::from(a.1))
        - (i64::from(b.1) - i64::from(a.1)) * (i64::from(c.0) - i64::from(a.0))
}

/// `p` inside triangle `a b c` (anticlockwise) or on its edge.
fn inside(p: (i32, i32), a: (i32, i32), b: (i32, i32), c: (i32, i32)) -> bool {
    cross(a, b, p) >= 0 && cross(b, c, p) >= 0 && cross(c, a, p) >= 0
}

/// An anticlockwise polygon cut into anticlockwise triangles, as places in
/// its points, by clipping ears. Points in a line, and spikes going out
/// and back (as where a hole is joined to the outside), are dropped, as
/// they enclose nothing.
pub fn triangles(points: &[(i32, i32)]) -> Vec<[usize; 3]> {
    let mut left: Vec<usize> = (0..points.len()).collect();
    // Points in a line first, so as not to make triangles of them.
    let mut dropped = true;
    while dropped && left.len() > 3 {
        let n = left.len();
        dropped = false;
        if let Some(at) = (0..n).find(|&at| {
            cross(
                points[left[(at + n - 1) % n]],
                points[left[at]],
                points[left[(at + 1) % n]],
            ) == 0
        }) {
            left.remove(at);
            dropped = true;
        }
    }
    let mut out = Vec::with_capacity(points.len().saturating_sub(2));
    let mut at = 0;
    let mut tried = 0;
    while left.len() > 3 && tried < left.len() {
        let n = left.len();
        let (i0, i1, i2) = (left[(at + n - 1) % n], left[at % n], left[(at + 1) % n]);
        let (a, b, c) = (points[i0], points[i1], points[i2]);
        let turn = cross(a, b, c);
        if turn == 0 {
            // Enclosing nothing: dropped.
            left.remove(at % n);
            tried = 0;
            continue;
        }
        let ear = turn > 0
            && left.iter().all(|&other| {
                let p = points[other];
                p == a || p == b || p == c || !inside(p, a, b, c)
            });
        if ear {
            out.push([i0, i1, i2]);
            left.remove(at % n);
            tried = 0;
        } else {
            at = (at + 1) % n;
            tried += 1;
        }
    }
    if left.len() == 3 && cross(points[left[0]], points[left[1]], points[left[2]]) > 0 {
        out.push([left[0], left[1], left[2]]);
    }
    out
}

/// A layer's polygons as solids, as the page draws them: triangles, three
/// points each, each point its x and y in GDS units and 0 at the bottom or
/// 1 at the top. A sheet (no thickness) is its top alone.
pub fn solid(shapes: &Shapes, sheet: bool) -> Vec<f32> {
    let mut out = Vec::new();
    let mut put = |(x, y): (i32, i32), top: bool| {
        out.extend([x as f32, y as f32, if top { 1.0 } else { 0.0 }]);
    };
    for at in 0..shapes.len() {
        let points = shapes.polygon(at);
        for [a, b, c] in triangles(points) {
            for i in [a, b, c] {
                put(points[i], true);
            }
            if !sheet {
                for i in [a, c, b] {
                    put(points[i], false);
                }
            }
        }
        if sheet {
            continue;
        }
        for (i, &p) in points.iter().enumerate() {
            let q = points[(i + 1) % points.len()];
            if p == q {
                continue;
            }
            put(p, false);
            put(q, false);
            put(q, true);
            put(p, false);
            put(q, true);
            put(p, true);
        }
    }
    out
}
