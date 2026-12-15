//! The ground two shapes have in common.
//!
//! A zone of the forest map is drawn whole, but what a parcel's owner asks
//! is how much of the parcel it takes. That is the zone cut by the parcel's
//! outline, and its area.

use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::single::SingleFloatOverlay;

use crate::geom::{self, Point2};

/// One piece of ground: its outline first, then the holes in it.
pub type Piece = Vec<Vec<Point2>>;

/// The pieces of ground that lie in both shapes. Each shape is a set of
/// rings as [`geom::inside`] reads them: rings within rings are holes.
/// Shapes that only touch have nothing in common.
pub fn common(a: &[Vec<Point2>], b: &[Vec<Point2>]) -> Vec<Piece> {
    let (Some((alo, ahi)), Some((blo, bhi))) = (geom::bounds(a), geom::bounds(b)) else {
        return Vec::new();
    };
    if alo[0] >= bhi[0] || blo[0] >= ahi[0] || alo[1] >= bhi[1] || blo[1] >= ahi[1] {
        return Vec::new();
    }
    // A ring of fewer than three corners encloses nothing, and the cutting
    // has no use for it.
    let rings = |shape: &[Vec<Point2>]| -> Vec<Vec<Point2>> {
        shape.iter().filter(|ring| ring.len() >= 3).cloned().collect()
    };
    let (a, b) = (rings(a), rings(b));
    if a.is_empty() || b.is_empty() {
        return Vec::new();
    }
    a.overlay(&b, OverlayRule::Intersect, FillRule::EvenOdd)
        .into_iter()
        // A sliver thinner than a hair is the two outlines running together,
        // not ground.
        .filter(|piece| area(std::slice::from_ref(piece)) > SLIVER)
        .collect()
}

/// Square metres below which a piece is taken for rounding, not ground.
const SLIVER: f64 = 0.01;

/// The area of some pieces, holes taken out.
pub fn area(pieces: &[Piece]) -> f64 {
    pieces
        .iter()
        .map(|piece| {
            let mut rings = piece.iter().map(|ring| geom::signed_area(ring).abs());
            let outline = rings.next().unwrap_or(0.0);
            (outline - rings.sum::<f64>()).max(0.0)
        })
        .sum()
}

/// The area of a shape given as rings the way [`geom::inside`] reads them:
/// a ring inside an odd number of others is a hole.
pub fn shape_area(rings: &[Vec<Point2>]) -> f64 {
    rings
        .iter()
        .enumerate()
        .map(|(i, ring)| {
            let area = geom::signed_area(ring).abs();
            let depth = match ring.first() {
                Some(p) => rings.iter().enumerate().filter(|(j, other)| *j != i && geom::contains(other, *p)).count(),
                None => 0,
            };
            if depth % 2 == 0 { area } else { -area }
        })
        .sum::<f64>()
        .max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: f64, y: f64, side: f64) -> Vec<Point2> {
        vec![[x, y], [x + side, y], [x + side, y + side], [x, y + side]]
    }

    #[test]
    fn two_squares_share_the_corner_where_they_lie_over_each_other() {
        // Coordinates the size the national grid has.
        let a = [square(287_000.0, 4_216_000.0, 10.0)];
        let b = [square(287_006.0, 4_216_004.0, 10.0)];
        let pieces = common(&a, &b);
        assert_eq!(pieces.len(), 1);
        assert!((area(&pieces) - 24.0).abs() < 1e-6, "{}", area(&pieces));
        let (lo, hi) = geom::bounds(&pieces[0]).unwrap();
        assert!((lo[0] - 287_006.0).abs() < 1e-6 && (hi[1] - 4_216_010.0).abs() < 1e-6);
    }

    #[test]
    fn shapes_apart_or_only_touching_share_nothing() {
        let a = [square(0.0, 0.0, 10.0)];
        assert!(common(&a, &[square(50.0, 0.0, 10.0)]).is_empty());
        assert!(common(&a, &[square(10.0, 0.0, 10.0)]).is_empty(), "a shared edge is not ground");
        assert!(common(&a, &[]).is_empty());
        assert!(common(&a, &[vec![[1.0, 1.0], [2.0, 2.0]]]).is_empty());
    }

    #[test]
    fn a_shape_inside_another_is_all_of_what_they_share() {
        let a = [square(0.0, 0.0, 100.0)];
        let b = [square(40.0, 40.0, 10.0)];
        assert!((area(&common(&a, &b)) - 100.0).abs() < 1e-6);
        assert!((area(&common(&b, &a)) - 100.0).abs() < 1e-6);
    }

    #[test]
    fn a_hole_stays_a_hole_and_is_not_counted() {
        // A zone with a clearing, over a parcel that covers the clearing.
        let zone = [square(0.0, 0.0, 100.0), square(40.0, 40.0, 20.0)];
        let parcel = [square(30.0, 30.0, 40.0)];
        let pieces = common(&zone, &parcel);
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0].len(), 2, "the outline and the clearing");
        assert!((area(&pieces) - (1600.0 - 400.0)).abs() < 1e-6);
    }

    #[test]
    fn a_parcel_cut_in_two_by_a_narrow_zone_gives_one_piece_and_a_bent_one_gives_two() {
        // A U-shaped zone over a bar: the two arms of the U.
        let u = [vec![[0.0, 0.0], [30.0, 0.0], [30.0, 30.0], [20.0, 30.0], [20.0, 10.0], [10.0, 10.0], [10.0, 30.0], [0.0, 30.0]]];
        let bar = [vec![[-5.0, 15.0], [35.0, 15.0], [35.0, 25.0], [-5.0, 25.0]]];
        let pieces = common(&u, &bar);
        assert_eq!(pieces.len(), 2);
        assert!((area(&pieces) - 200.0).abs() < 1e-6);
    }

    #[test]
    fn the_area_of_a_shape_leaves_its_holes_out() {
        assert_eq!(shape_area(&[square(0.0, 0.0, 10.0), square(2.0, 2.0, 4.0)]), 84.0);
        assert_eq!(shape_area(&[square(0.0, 0.0, 10.0), square(50.0, 0.0, 5.0)]), 125.0);
        assert_eq!(shape_area(&[]), 0.0);
    }
}
