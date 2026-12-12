//! Plane geometry on parcel rings. Coordinates are metres in ΕΓΣΑ87.

pub type Point2 = [f64; 2];

/// Twice-signed shoelace area, halved: positive for a counter-clockwise ring.
pub fn signed_area(ring: &[Point2]) -> f64 {
    let n = ring.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        sum += a[0] * b[1] - b[0] * a[1];
    }
    sum / 2.0
}

/// Area centroid of a ring; the vertex average when the ring has no area.
pub fn centroid(ring: &[Point2]) -> Point2 {
    let n = ring.len();
    if n == 0 {
        return [0.0, 0.0];
    }
    // Work relative to the first vertex: ΕΓΣΑ87 northings are in the millions,
    // and the cross products of raw coordinates would throw away the digits
    // that locate a point inside a parcel a few metres wide.
    let o = ring[0];
    let (mut a2, mut cx, mut cy) = (0.0, 0.0, 0.0);
    for i in 0..n {
        let (p, q) = (ring[i], ring[(i + 1) % n]);
        let (px, py, qx, qy) = (p[0] - o[0], p[1] - o[1], q[0] - o[0], q[1] - o[1]);
        let cross = px * qy - qx * py;
        a2 += cross;
        cx += (px + qx) * cross;
        cy += (py + qy) * cross;
    }
    if a2.abs() < 1e-9 {
        let (sx, sy) = ring
            .iter()
            .fold((0.0, 0.0), |(sx, sy), p| (sx + p[0], sy + p[1]));
        return [sx / n as f64, sy / n as f64];
    }
    [o[0] + cx / (3.0 * a2), o[1] + cy / (3.0 * a2)]
}

/// Is `p` strictly inside the ring? (Even-odd rule.)
pub fn contains(ring: &[Point2], p: Point2) -> bool {
    let n = ring.len();
    let mut inside = false;
    let mut j = n.wrapping_sub(1);
    for i in 0..n {
        let (a, b) = (ring[i], ring[j]);
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
            if p[0] < x {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

/// The axis-aligned box around some rings, as `(min, max)`.
pub fn bounds(rings: &[Vec<Point2>]) -> Option<(Point2, Point2)> {
    let mut it = rings.iter().flatten();
    let first = *it.next()?;
    Some(it.fold((first, first), |(lo, hi), p| {
        (
            [lo[0].min(p[0]), lo[1].min(p[1])],
            [hi[0].max(p[0]), hi[1].max(p[1])],
        )
    }))
}

/// Is `p` inside the shape these rings draw? Rings inside rings are holes,
/// and a shape may be in several pieces (even-odd rule over all the rings).
pub fn inside(rings: &[Vec<Point2>], p: Point2) -> bool {
    rings.iter().filter(|ring| contains(ring, p)).count() % 2 == 1
}

/// Do two shapes share any ground?
///
/// Each shape is a set of rings as [`inside`] reads them. Shapes that only
/// touch along an edge do not overlap.
pub fn overlap(a: &[Vec<Point2>], b: &[Vec<Point2>]) -> bool {
    let (Some((alo, ahi)), Some((blo, bhi))) = (bounds(a), bounds(b)) else {
        return false;
    };
    if alo[0] > bhi[0] || blo[0] > ahi[0] || alo[1] > bhi[1] || blo[1] > ahi[1] {
        return false;
    }
    // Boundaries that cross: the shapes overlap on either side of the
    // crossing.
    for ra in a {
        for i in 0..ra.len() {
            let (p, q) = (ra[i], ra[(i + 1) % ra.len()]);
            // Most edges of a large shape are nowhere near a small one.
            if p[0].max(q[0]) < blo[0] || p[0].min(q[0]) > bhi[0] || p[1].max(q[1]) < blo[1] || p[1].min(q[1]) > bhi[1] {
                continue;
            }
            for rb in b {
                for j in 0..rb.len() {
                    if cross(p, q, rb[j], rb[(j + 1) % rb.len()]) {
                        return true;
                    }
                }
            }
        }
    }
    // Boundaries that do not cross: one shape lies wholly inside the other,
    // or they are apart. Any one point of each tells which.
    let first = |rings: &[Vec<Point2>]| rings.iter().find_map(|r| r.first().copied());
    first(a).is_some_and(|p| inside(b, p)) || first(b).is_some_and(|p| inside(a, p))
}

/// Do two segments cross at a point interior to both?
fn cross(p: Point2, q: Point2, r: Point2, s: Point2) -> bool {
    let side = |a: Point2, b: Point2, c: Point2| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    let (d1, d2) = (side(p, q, r), side(p, q, s));
    let (d3, d4) = (side(r, s, p), side(r, s, q));
    (d1 > 0.0) != (d2 > 0.0) && (d3 > 0.0) != (d4 > 0.0) && d1 != 0.0 && d2 != 0.0 && d3 != 0.0 && d4 != 0.0
}

/// Where to write a parcel's label: a point inside its largest ring and
/// outside every other ring that lies within it (its holes).
///
/// The centroid is the natural place and is used when it qualifies. For an
/// L-shaped or ring-shaped parcel it does not, and the label goes to the
/// middle of the widest stretch of the parcel along the horizontal line
/// through the centroid.
pub fn label_point(rings: &[Vec<Point2>]) -> Option<Point2> {
    let outer = rings
        .iter()
        .filter(|r| r.len() >= 3)
        .max_by(|a, b| signed_area(a).abs().total_cmp(&signed_area(b).abs()))?;
    let c = centroid(outer);
    let holes: Vec<&Vec<Point2>> = rings
        .iter()
        .filter(|r| !std::ptr::eq(*r, outer) && r.len() >= 3 && contains(outer, r[0]))
        .collect();
    let free = |p: Point2| contains(outer, p) && !holes.iter().any(|h| contains(h, p));
    if free(c) {
        return Some(c);
    }

    // Every crossing of the horizontal through the centroid, outer ring and
    // holes alike: between consecutive crossings the line is alternately
    // inside and outside the parcel.
    let mut xs: Vec<f64> = Vec::new();
    for ring in std::iter::once(outer).chain(holes.iter().copied()) {
        let n = ring.len();
        for i in 0..n {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            if (a[1] > c[1]) != (b[1] > c[1]) {
                xs.push(a[0] + (c[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]));
            }
        }
    }
    xs.sort_by(f64::total_cmp);
    xs.chunks_exact(2)
        .map(|w| (w[1] - w[0], [(w[0] + w[1]) / 2.0, c[1]]))
        .filter(|(_, p)| free(*p))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, p)| p)
        // A sliver so thin that nothing qualifies still gets a label.
        .or(Some(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: f64, y: f64, s: f64) -> Vec<Point2> {
        vec![[x, y], [x + s, y], [x + s, y + s], [x, y + s]]
    }

    #[test]
    fn area_sign_follows_winding() {
        let ccw = square(0.0, 0.0, 10.0);
        let mut cw = ccw.clone();
        cw.reverse();
        assert!((signed_area(&ccw) - 100.0).abs() < 1e-9);
        assert!((signed_area(&cw) + 100.0).abs() < 1e-9);
    }

    #[test]
    fn centroid_keeps_its_precision_at_national_grid_coordinates() {
        let c = centroid(&square(287_500.0, 4_215_700.0, 3.0));
        assert!((c[0] - 287_501.5).abs() < 1e-6);
        assert!((c[1] - 4_215_701.5).abs() < 1e-6);
    }

    #[test]
    fn a_convex_parcel_is_labelled_at_its_centroid() {
        let p = label_point(&[square(0.0, 0.0, 10.0)]).unwrap();
        assert!((p[0] - 5.0).abs() < 1e-9 && (p[1] - 5.0).abs() < 1e-9);
    }

    #[test]
    fn an_l_shaped_parcel_is_labelled_inside_itself() {
        // The centroid of this L falls in the notch.
        let l = vec![
            [0.0, 0.0],
            [100.0, 0.0],
            [100.0, 10.0],
            [10.0, 10.0],
            [10.0, 100.0],
            [0.0, 100.0],
        ];
        assert!(!contains(&l, centroid(&l)));
        let p = label_point(&[l.clone()]).unwrap();
        assert!(contains(&l, p), "{p:?}");
    }

    #[test]
    fn a_label_avoids_a_hole_around_the_centroid() {
        let outer = square(0.0, 0.0, 100.0);
        let hole = square(40.0, 40.0, 20.0);
        let p = label_point(&[outer.clone(), hole.clone()]).unwrap();
        assert!(contains(&outer, p) && !contains(&hole, p), "{p:?}");
    }

    #[test]
    fn the_largest_part_of_a_split_parcel_carries_the_label() {
        let small = square(0.0, 0.0, 5.0);
        let large = square(50.0, 50.0, 40.0);
        let p = label_point(&[small, large.clone()]).unwrap();
        assert!(contains(&large, p));
    }

    #[test]
    fn bounds_cover_every_ring() {
        let (lo, hi) = bounds(&[square(0.0, 0.0, 5.0), square(50.0, 50.0, 40.0)]).unwrap();
        assert_eq!((lo, hi), ([0.0, 0.0], [90.0, 90.0]));
        assert!(bounds(&[]).is_none());
    }

    #[test]
    fn shapes_overlap_when_they_cross_or_one_holds_the_other() {
        let a = vec![square(0.0, 0.0, 10.0)];
        assert!(overlap(&a, &[square(5.0, 5.0, 10.0)]), "crossing");
        assert!(overlap(&a, &[square(2.0, 2.0, 3.0)]), "the other inside");
        assert!(overlap(&[square(2.0, 2.0, 3.0)], &a), "inside the other");
        assert!(!overlap(&a, &[square(20.0, 0.0, 5.0)]), "apart");
        assert!(!overlap(&a, &[square(10.0, 0.0, 5.0)]), "sharing an edge only");
    }

    #[test]
    fn a_shape_sitting_in_the_hole_of_another_does_not_overlap_it() {
        let ring = vec![square(0.0, 0.0, 10.0), square(3.0, 3.0, 4.0)];
        assert!(!overlap(&ring, &[square(4.0, 4.0, 2.0)]));
        assert!(overlap(&ring, &[square(1.0, 1.0, 1.0)]));
        assert!(inside(&ring, [1.0, 1.0]) && !inside(&ring, [5.0, 5.0]));
    }
}
