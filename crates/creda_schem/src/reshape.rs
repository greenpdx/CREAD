//! Changing the shape of a wire while it stays a wire: orthogonal, on
//! the grid, with its ends where they were unless an end is what moves.
//!
//! These work on paths alone. `fixed` says which points of a path must
//! stay corners of it, because a pin of the wire's net is there.

type Point = (i32, i32);

fn level(a: Point, b: Point) -> bool {
    a.1 == b.1
}

/// True if the three points are on one line of the grid.
fn straight(a: Point, b: Point, c: Point) -> bool {
    (a.0 == b.0 && b.0 == c.0) || (a.1 == b.1 && b.1 == c.1)
}

/// The same path with nothing in it that does not show: no point twice
/// in a row, no spike out and back, no corner that is not a corner. The
/// ends stay, and so does any point `fixed` asks for.
pub fn tidy(mut path: Vec<Point>, fixed: &dyn Fn(Point) -> bool) -> Vec<Point> {
    loop {
        let before = path.len();
        path.dedup();
        let mut at = 1;
        while at + 1 < path.len() {
            if straight(path[at - 1], path[at], path[at + 1]) && !fixed(path[at]) {
                path.remove(at);
            } else {
                at += 1;
            }
        }
        if path.len() == before {
            return path;
        }
    }
}

/// The path with one of its segments moved sideways by as much of `by`
/// as is across it. The segments on either side stretch. Where the
/// segment ends at an end of the wire, or at a fixed point, that point
/// stays and a new piece joins it to the moved segment.
pub fn drag_segment(
    path: &[Point],
    segment: usize,
    by: Point,
    fixed: &dyn Fn(Point) -> bool,
) -> Vec<Point> {
    let (from, to) = (path[segment], path[segment + 1]);
    let across = if level(from, to) {
        (0, by.1)
    } else {
        (by.0, 0)
    };
    if across == (0, 0) {
        return path.to_vec();
    }
    let moved = |point: Point| (point.0 + across.0, point.1 + across.1);
    // A point stays if it is an end, or fixed, or the path goes straight
    // on through it, so that moving it would leave a slanted piece.
    let stays_from = segment == 0 || fixed(from) || straight(path[segment - 1], from, to);
    let stays_to = segment + 2 == path.len() || fixed(to) || straight(from, to, path[segment + 2]);
    let mut out = path[..segment].to_vec();
    out.extend(stays_from.then_some(from));
    out.extend([moved(from), moved(to)]);
    out.extend(stays_to.then_some(to));
    out.extend_from_slice(&path[segment + 2..]);
    tidy(out, fixed)
}

/// The path with its first end, or its last, moved to `to`, as when the
/// pin it is on moves. The segment at that end keeps its direction and
/// the next one stretches; if there is no next one to stretch, the wire
/// gets a step in the middle.
pub fn move_end(
    path: &[Point],
    first: bool,
    to: Point,
    fixed: &dyn Fn(Point) -> bool,
) -> Vec<Point> {
    let mut path = path.to_vec();
    if !first {
        path.reverse();
    }
    let (end, corner) = (path[0], path[1]);
    let lies_level = level(end, corner);
    // The corner can slide along the next segment if there is one, it
    // turns there, and nothing holds it.
    let slides = path.len() > 2 && !fixed(corner) && !straight(end, corner, path[2]);
    let mut out = vec![to];
    if slides {
        out.push(if lies_level {
            (corner.0, to.1)
        } else {
            (to.0, corner.1)
        });
    } else {
        // A step half way between the new end and the corner.
        if lies_level && to.1 != corner.1 {
            let middle = (to.0 + corner.0).div_euclid(2);
            out.extend([(middle, to.1), (middle, corner.1)]);
        } else if !lies_level && to.0 != corner.0 {
            let middle = (to.1 + corner.1).div_euclid(2);
            out.extend([(to.0, middle), (corner.0, middle)]);
        }
        out.push(corner);
    }
    out.extend_from_slice(&path[2..]);
    if !first {
        out.reverse();
    }
    tidy(out, &|point| fixed(point) && point != end)
}

/// The path with a new point on one of its segments, which can then be
/// dragged as two. `None` if the point is not inside the segment.
pub fn add_bend(path: &[Point], segment: usize, at: Point) -> Option<Vec<Point>> {
    let (from, to) = (path[segment], path[segment + 1]);
    let inside = straight(from, at, to)
        && at != from
        && at != to
        && (from.0.min(to.0)..=from.0.max(to.0)).contains(&at.0)
        && (from.1.min(to.1)..=from.1.max(to.1)).contains(&at.1);
    inside.then(|| {
        let mut out = path.to_vec();
        out.insert(segment + 1, at);
        out
    })
}

/// The path with one corner fewer: the corner at `corner` and the one
/// after it, or before it, are replaced by the single corner that still
/// joins what is on either side. Fails if the corner is at an end, is
/// fixed, or is the only one between two ends.
pub fn remove_bend(
    path: &[Point],
    corner: usize,
    fixed: &dyn Fn(Point) -> bool,
) -> Result<Vec<Point>, String> {
    if corner == 0 || corner + 1 >= path.len() {
        return Err("the end of a wire is not a bend".into());
    }
    let on_pin = || Err("a bend on a pin cannot be removed".to_owned());
    let (before, here, after) = (path[corner - 1], path[corner], path[corner + 1]);
    if fixed(here) {
        return on_pin();
    }
    let mut out = path.to_vec();
    if straight(before, here, after) {
        out.remove(corner);
    } else if corner + 2 < path.len() {
        // Before, here, after, beyond: here and after become one corner.
        if fixed(after) {
            return on_pin();
        }
        let beyond = path[corner + 2];
        let joint = if level(before, here) {
            (beyond.0, before.1)
        } else {
            (before.0, beyond.1)
        };
        out.splice(corner..corner + 2, [joint]);
    } else if corner >= 2 {
        // Behind, before, here, after: before and here become one.
        if fixed(before) {
            return on_pin();
        }
        let behind = path[corner - 2];
        let joint = if level(here, after) {
            (behind.0, after.1)
        } else {
            (after.0, behind.1)
        };
        out.splice(corner - 1..corner + 1, [joint]);
    } else {
        return Err("this bend cannot be removed: both ends of the wire are held".into());
    }
    Ok(tidy(out, fixed))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FREE: &dyn Fn(Point) -> bool = &|_| false;

    fn orthogonal(path: &[Point]) -> bool {
        path.len() >= 2
            && path
                .windows(2)
                .all(|pair| (pair[0].0 == pair[1].0) != (pair[0].1 == pair[1].1))
    }

    #[test]
    fn tidying_keeps_only_what_shows() {
        assert_eq!(
            tidy(vec![(0, 0), (0, 0), (5, 0), (9, 0), (9, 4)], FREE),
            [(0, 0), (9, 0), (9, 4)]
        );
        // A spike out and back.
        assert_eq!(
            tidy(vec![(0, 0), (5, 0), (5, 3), (5, 0), (9, 0)], FREE),
            [(0, 0), (9, 0)]
        );
        // A fixed point stays though the wire goes straight through it.
        assert_eq!(
            tidy(vec![(0, 0), (5, 0), (9, 0)], &|point| point == (5, 0)),
            [(0, 0), (5, 0), (9, 0)]
        );
        // The ends always stay.
        assert_eq!(tidy(vec![(0, 0), (9, 0)], FREE), [(0, 0), (9, 0)]);
    }

    #[test]
    fn a_dragged_segment_stretches_its_neighbors() {
        let path = [(0, 0), (4, 0), (4, 6), (9, 6)];
        // The middle one, sideways. What is along it is ignored.
        assert_eq!(
            drag_segment(&path, 1, (2, 7), FREE),
            [(0, 0), (6, 0), (6, 6), (9, 6)]
        );
        assert_eq!(drag_segment(&path, 1, (0, 7), FREE), path);
        // Onto the line of a neighbor: the corner goes.
        assert_eq!(
            drag_segment(&path, 1, (5, 0), FREE),
            [(0, 0), (9, 0), (9, 6)]
        );
        // An end segment: the end stays, and a new piece joins it.
        assert_eq!(
            drag_segment(&path, 0, (0, -3), FREE),
            [(0, 0), (0, -3), (4, -3), (4, 6), (9, 6)]
        );
        assert_eq!(
            drag_segment(&path, 2, (0, 2), FREE),
            [(0, 0), (4, 0), (4, 8), (9, 8), (9, 6)]
        );
        // A wire of one segment keeps both ends.
        assert_eq!(
            drag_segment(&[(0, 0), (8, 0)], 0, (1, 3), FREE),
            [(0, 0), (0, 3), (8, 3), (8, 0)]
        );
        // A fixed corner stays too.
        let held = |point: Point| point == (4, 0);
        assert_eq!(
            drag_segment(&path, 1, (2, 0), &held),
            [(0, 0), (4, 0), (6, 0), (6, 6), (9, 6)]
        );
        // A segment made by a bend added on a straight piece.
        let bent = add_bend(&[(0, 0), (8, 0)], 0, (5, 0)).unwrap();
        assert_eq!(
            drag_segment(&bent, 1, (0, 2), FREE),
            [(0, 0), (5, 0), (5, 2), (8, 2), (8, 0)]
        );
    }

    #[test]
    fn a_moved_end_takes_the_wire_with_it() {
        let path = [(0, 0), (4, 0), (4, 6), (9, 6)];
        // Sideways: the corner slides along the next segment.
        assert_eq!(
            move_end(&path, true, (0, 2), FREE),
            [(0, 2), (4, 2), (4, 6), (9, 6)]
        );
        assert_eq!(
            move_end(&path, false, (11, 3), FREE),
            [(0, 0), (4, 0), (4, 3), (11, 3)]
        );
        // Along its segment: it only gets longer or shorter.
        assert_eq!(
            move_end(&path, true, (-3, 0), FREE),
            [(-3, 0), (4, 0), (4, 6), (9, 6)]
        );
        // Level with the far corner: a corner goes.
        assert_eq!(move_end(&path, true, (1, 6), FREE), [(1, 6), (9, 6)]);
        // A wire of one segment gets a step in the middle.
        assert_eq!(
            move_end(&[(0, 0), (8, 0)], true, (0, 3), FREE),
            [(0, 3), (4, 3), (4, 0), (8, 0)]
        );
        assert_eq!(
            move_end(&[(0, 0), (0, 8)], false, (5, 9), FREE),
            [(0, 0), (0, 4), (5, 4), (5, 9)]
        );
        assert_eq!(
            move_end(&[(0, 0), (8, 0)], false, (12, 0), FREE),
            [(0, 0), (12, 0)]
        );
        // So does one whose corner is held.
        let held = |point: Point| point == (4, 0);
        assert_eq!(
            move_end(&path, true, (0, 2), &held),
            [(0, 2), (2, 2), (2, 0), (4, 0), (4, 6), (9, 6)]
        );
    }

    #[test]
    fn bends_are_added_and_removed() {
        let line = [(0, 0), (8, 0)];
        assert_eq!(
            add_bend(&line, 0, (5, 0)),
            Some(vec![(0, 0), (5, 0), (8, 0)])
        );
        for outside in [(0, 0), (8, 0), (9, 0), (5, 1)] {
            assert_eq!(add_bend(&line, 0, outside), None, "{outside:?}");
        }
        // A step: either of its corners removes it.
        let step = [(0, 0), (4, 0), (4, 6), (9, 6)];
        assert_eq!(
            remove_bend(&step, 1, FREE).unwrap(),
            [(0, 0), (9, 0), (9, 6)]
        );
        assert_eq!(
            remove_bend(&step, 2, FREE).unwrap(),
            [(0, 0), (0, 6), (9, 6)]
        );
        // A step between two ends in line goes altogether.
        let bump = [(0, 0), (3, 0), (3, 2), (6, 2), (6, 0), (9, 0)];
        assert_eq!(remove_bend(&bump, 2, FREE).unwrap(), [(0, 0), (9, 0)]);
        // A point on a straight piece.
        assert_eq!(
            remove_bend(&[(0, 0), (5, 0), (8, 0)], 1, FREE).unwrap(),
            line
        );
        // What cannot be.
        assert_eq!(
            remove_bend(&step, 0, FREE).unwrap_err(),
            "the end of a wire is not a bend"
        );
        assert_eq!(
            remove_bend(&step, 3, FREE).unwrap_err(),
            "the end of a wire is not a bend"
        );
        let corner = [(0, 0), (4, 0), (4, 6)];
        assert_eq!(
            remove_bend(&corner, 1, FREE).unwrap_err(),
            "this bend cannot be removed: both ends of the wire are held"
        );
        assert_eq!(
            remove_bend(&step, 1, &|point| point == (4, 6)).unwrap_err(),
            "a bend on a pin cannot be removed"
        );
    }

    /// Whatever is asked, the result is a wire with the ends it should
    /// have.
    #[test]
    fn every_reshape_gives_a_wire() {
        let mut seed = 5u64;
        let mut random = |bound: i32| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((seed >> 33) % bound as u64) as i32
        };
        for _ in 0..20_000 {
            // A random wire: steps that turn, or sometimes go straight on.
            let mut path = vec![(random(20), random(20))];
            let mut across = random(2) == 0;
            for _ in 0..1 + random(6) {
                let last = *path.last().unwrap();
                let far = (1 + random(8)) * if random(2) == 0 { 1 } else { -1 };
                path.push(if across {
                    (last.0 + far, last.1)
                } else {
                    (last.0, last.1 + far)
                });
                if random(5) != 0 {
                    across = !across;
                }
            }
            let path = tidy(path, FREE);
            if !orthogonal(&path) {
                continue;
            }
            let pin = path[random(path.len() as i32) as usize];
            let fixed: &dyn Fn(Point) -> bool = if random(2) == 0 {
                FREE
            } else {
                &|point| point == pin
            };
            let (first, last) = (path[0], *path.last().unwrap());
            let by = (random(9) - 4, random(9) - 4);

            let segment = random(path.len() as i32 - 1) as usize;
            let dragged = drag_segment(&path, segment, by, fixed);
            assert!(
                dragged.len() < 2 || orthogonal(&dragged),
                "{path:?} segment {segment} by {by:?}: {dragged:?}"
            );
            assert_eq!(
                (dragged[0], *dragged.last().unwrap()),
                (first, last),
                "{path:?} segment {segment} by {by:?}"
            );

            let to = (first.0 + by.0, first.1 + by.1);
            let moved = move_end(&path, true, to, fixed);
            assert!(
                moved.len() < 2 || orthogonal(&moved),
                "{path:?} first to {to:?}: {moved:?}"
            );
            assert_eq!(
                (moved[0], *moved.last().unwrap()),
                (to, last),
                "{path:?} first to {to:?}: {moved:?}"
            );
            let to = (last.0 + by.0, last.1 + by.1);
            let moved = move_end(&path, false, to, fixed);
            assert!(
                moved.len() < 2 || orthogonal(&moved),
                "{path:?} last to {to:?}: {moved:?}"
            );
            assert_eq!(
                (moved[0], *moved.last().unwrap()),
                (first, to),
                "{path:?} last to {to:?}: {moved:?}"
            );

            let corner = random(path.len() as i32) as usize;
            if let Ok(removed) = remove_bend(&path, corner, fixed)
                && removed.len() >= 2
            {
                assert!(
                    orthogonal(&removed),
                    "{path:?} without {corner}: {removed:?}"
                );
                assert_eq!((removed[0], *removed.last().unwrap()), (first, last));
                assert!(removed.len() < path.len());
            }
        }
    }
}
