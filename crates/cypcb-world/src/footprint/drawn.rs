//! Copper drawn on a pad, beside the shape the pad is named by.
//!
//! KiCad's `custom` pad is an anchor - a small rectangle or circle - with
//! copper drawn on it: `(primitives (gr_poly ...) (gr_arc ...) ...)`. A solder
//! jumper is two such pads, each a half moon; a drawn land is a polygon the
//! part's maker needed. Measured 2026-12-22 on the 132 KiCad boards the checker
//! is compared on: 16 of them carry 154 such pads, whose primitives are 257
//! stroked arcs, 224 filled polygons, 49 circles, 33 stroked lines and one
//! filled rectangle.
//!
//! The pieces are kept in the pad's own frame, before the pad is turned, the
//! way the anchor's size is: whatever places the pad places them with it.

use cypcb_core::{Nm, Point};

/// One piece of copper drawn on a pad, in the pad's own frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DrawnCopper {
    /// A filled polygon, its corners in order round it.
    Filled(Vec<Point>),
    /// A line of copper `width` wide along `path`, round at its ends and at
    /// every corner, the way a pen draws it.
    Stroke { path: Vec<Point>, width: Nm },
    /// A filled disc.
    Dot { centre: Point, radius: Nm },
}

/// A convex piece of copper: its core - one point, the two ends of a line, or
/// the corners of a triangle - grown by `radius`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConvexPiece {
    pub core: Vec<Point>,
    pub radius: Nm,
}

impl DrawnCopper {
    /// The copper as convex pieces, which together cover exactly what it does.
    ///
    /// A dot is its centre grown by its radius, a stroke one line per step of
    /// its path grown by half its width, and a polygon its triangles.
    pub fn convex_pieces(&self) -> Vec<ConvexPiece> {
        match self {
            DrawnCopper::Dot { centre, radius } => vec![ConvexPiece {
                core: vec![*centre],
                radius: *radius,
            }],
            DrawnCopper::Stroke { path, width } => {
                let radius = Nm(width.0 / 2);
                match path.as_slice() {
                    [] => Vec::new(),
                    [only] => vec![ConvexPiece {
                        core: vec![*only],
                        radius,
                    }],
                    _ => path
                        .windows(2)
                        .map(|step| ConvexPiece {
                            core: vec![step[0], step[1]],
                            radius,
                        })
                        .collect(),
                }
            }
            DrawnCopper::Filled(corners) => triangles(corners)
                .into_iter()
                .map(|t| ConvexPiece {
                    core: t.to_vec(),
                    radius: Nm(0),
                })
                .collect(),
        }
    }
}

impl DrawnCopper {
    /// The same copper in as few convex pieces as it allows: a filled polygon
    /// is its triangles joined again across every shared side where the join
    /// stays convex, so a nearly round land of a hundred corners is one piece
    /// rather than ninety-eight. The files and the pour's cut are written from
    /// these. The checker measures the triangles, which its copper type holds.
    ///
    /// Measured 2026-12-23 on `issue5093`, whose 16 drawn lands have 1615
    /// corners: cut round triangle by triangle, a pour filled in 10.2 s
    /// against 1.7 s without them, and its copper file grew from 1.4 to 3.6 MB.
    pub fn convex_parts(&self) -> Vec<ConvexPiece> {
        match self {
            DrawnCopper::Filled(corners) => convex_parts(corners)
                .into_iter()
                .map(|core| ConvexPiece {
                    core,
                    radius: Nm(0),
                })
                .collect(),
            _ => self.convex_pieces(),
        }
    }
}

/// A ring cut into convex parts that cover exactly what it does: its
/// triangles, joined across each side two of them share wherever the join is
/// still convex (Hertel and Mehlhorn). Each part runs anticlockwise.
pub fn convex_parts(ring: &[Point]) -> Vec<Vec<Point>> {
    let mut parts: Vec<Vec<Point>> = triangles(ring)
        .into_iter()
        .map(|t| {
            let mut part = t.to_vec();
            if twice_area(&part) < 0 {
                part.reverse();
            }
            part
        })
        .collect();
    // Which triangle each side belongs to, as it runs round that triangle.
    let mut sides = std::collections::HashMap::new();
    for (index, part) in parts.iter().enumerate() {
        for i in 0..3 {
            sides.insert((part[i], part[(i + 1) % 3]), index);
        }
    }
    let shared: Vec<(Point, Point, usize, usize)> = sides
        .iter()
        .filter_map(|(&(u, v), &one)| {
            let other = *sides.get(&(v, u))?;
            (one < other).then_some((u, v, one, other))
        })
        .collect();
    let mut shared = shared;
    shared.sort_by_key(|&(u, v, one, other)| (one, other, u.x.0, u.y.0, v.x.0, v.y.0));

    // Each triangle points at the part it has been joined into.
    let mut owner: Vec<usize> = (0..parts.len()).collect();
    fn root(owner: &mut [usize], mut at: usize) -> usize {
        while owner[at] != at {
            owner[at] = owner[owner[at]];
            at = owner[at];
        }
        at
    }
    for (u, v, one, other) in shared {
        let (a, b) = (root(&mut owner, one), root(&mut owner, other));
        if a == b {
            continue;
        }
        if let Some(joined) = join_across(&parts[a], &parts[b], u, v) {
            parts[a] = joined;
            parts[b].clear();
            owner[b] = a;
        }
    }
    parts.retain(|part| !part.is_empty());
    parts
}

/// `a` and `b` joined across the side `a` runs from `u` to `v` and `b` back
/// from `v` to `u`, when what they make is convex.
fn join_across(a: &[Point], b: &[Point], u: Point, v: Point) -> Option<Vec<Point>> {
    let (na, nb) = (a.len(), b.len());
    let i = (0..na).find(|&i| a[i] == u && a[(i + 1) % na] == v)?;
    let k = (0..nb).find(|&k| b[k] == v && b[(k + 1) % nb] == u)?;
    // Round `a` from `v` to `u`, then round `b` from past `u` to before `v`.
    let mut joined: Vec<Point> = (0..na).map(|s| a[(i + 1 + s) % na]).collect();
    joined.extend((2..nb).map(|s| b[(k + s) % nb]));
    // A corner the join leaves in a line with its neighbours is no corner.
    let mut at = 0;
    while joined.len() > 3 && at < joined.len() {
        let n = joined.len();
        if turn(joined[(at + n - 1) % n], joined[at], joined[(at + 1) % n]) == 0 {
            joined.remove(at);
        } else {
            at += 1;
        }
    }
    let n = joined.len();
    (0..n)
        .all(|at| turn(joined[(at + n - 1) % n], joined[at], joined[(at + 1) % n]) > 0)
        .then_some(joined)
}

/// Twice the signed area of a ring: positive when it runs anticlockwise.
fn twice_area(ring: &[Point]) -> i128 {
    let n = ring.len();
    (0..n)
        .map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            i128::from(a.x.0) * i128::from(b.y.0) - i128::from(b.x.0) * i128::from(a.y.0)
        })
        .sum()
}

/// Which way `a`, `b`, `c` turn: positive anticlockwise, 0 in a line.
fn turn(a: Point, b: Point, c: Point) -> i128 {
    let (abx, aby) = (i128::from(b.x.0 - a.x.0), i128::from(b.y.0 - a.y.0));
    let (acx, acy) = (i128::from(c.x.0 - a.x.0), i128::from(c.y.0 - a.y.0));
    abx * acy - aby * acx
}

/// Whether `p` lies in the triangle `a b c`, which turns anticlockwise, or on
/// its edge.
fn in_triangle(p: Point, a: Point, b: Point, c: Point) -> bool {
    turn(a, b, p) >= 0 && turn(b, c, p) >= 0 && turn(c, a, p) >= 0
}

/// The triangles of a simple polygon, by cutting off one ear at a time.
///
/// A corner is an ear when it turns the way the ring runs and no other corner
/// lies in the triangle it makes with its two neighbours; cutting it off leaves
/// a simple polygon one corner shorter. Corners in a line with their
/// neighbours are dropped first, and so are repeated ones. A ring that crosses
/// itself has no ear at some point; what is left is then cut as a fan from its
/// first corner, which covers it, so no copper is lost.
pub fn triangles(ring: &[Point]) -> Vec<[Point; 3]> {
    let mut left: Vec<Point> = Vec::with_capacity(ring.len());
    for &p in ring {
        if left.last() != Some(&p) {
            left.push(p);
        }
    }
    while left.len() > 1 && left.first() == left.last() {
        left.pop();
    }
    if left.len() < 3 {
        return Vec::new();
    }
    if twice_area(&left) < 0 {
        left.reverse();
    }

    let mut out = Vec::with_capacity(left.len().saturating_sub(2));
    while left.len() > 3 {
        let n = left.len();
        let ear = (0..n).find(|&i| {
            let (a, b, c) = (left[(i + n - 1) % n], left[i], left[(i + 1) % n]);
            if turn(a, b, c) <= 0 {
                return false;
            }
            (0..n)
                .filter(|&j| j != i && j != (i + n - 1) % n && j != (i + 1) % n)
                .all(|j| !in_triangle(left[j], a, b, c))
        });
        match ear {
            Some(i) => {
                let n = left.len();
                out.push([left[(i + n - 1) % n], left[i], left[(i + 1) % n]]);
                left.remove(i);
            }
            None => {
                // A corner in a line with its neighbours is no ear and no
                // copper either: drop it and look again.
                if let Some(i) =
                    (0..n).find(|&i| turn(left[(i + n - 1) % n], left[i], left[(i + 1) % n]) == 0)
                {
                    left.remove(i);
                    continue;
                }
                for i in 1..n - 1 {
                    out.push([left[0], left[i], left[i + 1]]);
                }
                return out;
            }
        }
    }
    if turn(left[0], left[1], left[2]) != 0 {
        out.push([left[0], left[1], left[2]]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: i64, y: i64) -> Point {
        Point::new(Nm(x), Nm(y))
    }

    fn area_of(triangles: &[[Point; 3]]) -> i128 {
        triangles.iter().map(|t| turn(t[0], t[1], t[2]).abs()).sum()
    }

    fn area_of_parts(parts: &[Vec<Point>]) -> i128 {
        parts.iter().map(|part| twice_area(part)).sum()
    }

    #[test]
    fn a_convex_ring_is_one_part() {
        let square = [p(0, 0), p(10, 0), p(10, 10), p(0, 10)];
        let parts = convex_parts(&square);
        assert_eq!(parts.len(), 1, "{parts:?}");
        assert_eq!(parts[0].len(), 4);
        assert_eq!(area_of_parts(&parts), twice_area(&square));
        // A hundred corners on a circle, drawn clockwise.
        let round: Vec<Point> = (0..100)
            .map(|i| {
                crate::components::place_pad(
                    Point::ORIGIN,
                    p(1_000_000, 0),
                    crate::components::Rotation(-i * 3_600),
                )
            })
            .collect();
        let parts = convex_parts(&round);
        assert_eq!(parts.len(), 1, "{parts:?}");
        assert_eq!(parts[0].len(), 100);
        assert_eq!(area_of_parts(&parts), twice_area(&round).abs());
    }

    #[test]
    fn corners_left_in_a_line_by_a_join_do_not_stop_the_next_one() {
        // A rectangle with a corner halfway along each long side, the way a
        // drawn land often comes: one part, of four corners.
        let ring = [p(0, 0), p(10, 0), p(20, 0), p(20, 10), p(10, 10), p(0, 10)];
        for start in 0..ring.len() {
            let turned: Vec<Point> = ring[start..]
                .iter()
                .chain(&ring[..start])
                .copied()
                .collect();
            let parts = convex_parts(&turned);
            assert_eq!(parts.len(), 1, "from {start}: {parts:?}");
            assert_eq!(parts[0].len(), 4, "from {start}: {parts:?}");
            assert_eq!(area_of_parts(&parts), twice_area(&ring), "from {start}");
        }
    }

    #[test]
    fn a_hollowed_corner_is_two_convex_parts_and_not_the_hollow() {
        let l = [p(0, 0), p(20, 0), p(20, 10), p(10, 10), p(10, 20), p(0, 20)];
        for start in 0..l.len() {
            let ring: Vec<Point> = l[start..].iter().chain(&l[..start]).copied().collect();
            let parts = convex_parts(&ring);
            assert_eq!(parts.len(), 2, "from {start}: {parts:?}");
            assert_eq!(area_of_parts(&parts), twice_area(&l), "from {start}");
            for part in &parts {
                let n = part.len();
                assert!((0..n).all(|i| turn(part[i], part[(i + 1) % n], part[(i + 2) % n]) > 0));
            }
        }
    }

    #[test]
    fn a_square_is_two_triangles_of_its_area() {
        let square = [p(0, 0), p(10, 0), p(10, 10), p(0, 10)];
        let cut = triangles(&square);
        assert_eq!(cut.len(), 2);
        assert_eq!(area_of(&cut), twice_area(&square).abs());
    }

    #[test]
    fn a_ring_drawn_clockwise_is_cut_the_same() {
        let square = [p(0, 0), p(0, 10), p(10, 10), p(10, 0)];
        assert_eq!(area_of(&triangles(&square)), 200);
    }

    #[test]
    fn a_hollowed_corner_is_cut_without_covering_the_hollow() {
        // An L: the square 0..20 with the quarter 10..20 x 10..20 taken out,
        // started from each corner in turn so the hollowed one is looked at
        // first once.
        let l = [p(0, 0), p(20, 0), p(20, 10), p(10, 10), p(10, 20), p(0, 20)];
        for start in 0..l.len() {
            let ring: Vec<Point> = l[start..].iter().chain(&l[..start]).copied().collect();
            let cut = triangles(&ring);
            assert_eq!(area_of(&cut), twice_area(&l), "from {start}: {cut:?}");
            for hollow in [p(15, 15), p(12, 12)] {
                assert!(
                    !cut.iter().any(|t| {
                        let [a, b, c] = *t;
                        let (a, b, c) = if turn(a, b, c) < 0 {
                            (a, c, b)
                        } else {
                            (a, b, c)
                        };
                        in_triangle(hollow, a, b, c)
                    }),
                    "from {start}: {cut:?}"
                );
            }
        }
    }

    #[test]
    fn corners_in_a_line_and_repeated_ones_add_nothing() {
        let square = [
            p(0, 0),
            p(5, 0),
            p(10, 0),
            p(10, 0),
            p(10, 10),
            p(0, 10),
            p(0, 0),
        ];
        assert_eq!(area_of(&triangles(&square)), 200);
    }

    #[test]
    fn a_stroke_is_one_piece_a_step_grown_by_half_its_width() {
        let stroke = DrawnCopper::Stroke {
            path: vec![p(0, 0), p(10, 0), p(10, 10)],
            width: Nm(4),
        };
        let pieces = stroke.convex_pieces();
        assert_eq!(pieces.len(), 2);
        assert!(pieces.iter().all(|piece| piece.radius == Nm(2)));
        assert_eq!(pieces[1].core, vec![p(10, 0), p(10, 10)]);
    }
}
