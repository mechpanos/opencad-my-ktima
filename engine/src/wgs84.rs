//! From the national grid to latitude and longitude.
//!
//! A web map wants degrees on WGS84. The grid is a transverse Mercator on
//! GRS80 whose datum sits a few hundred metres off WGS84; the official
//! relation between the two is a plain shift of the ellipsoid's centre. That
//! is good to about a metre, which is plenty for pointing a map at a parcel
//! and nothing to survey with.

use crate::geom::Point2;

// GRS80.
const A: f64 = 6_378_137.0;
const F: f64 = 1.0 / 298.257_222_101;
// The grid: one zone for the whole country.
const K0: f64 = 0.9996;
const LON0_DEG: f64 = 24.0;
const FALSE_EASTING: f64 = 500_000.0;
// Centre of the grid's ellipsoid, seen from WGS84's, in metres.
const SHIFT: [f64; 3] = [-199.87, 74.79, 246.62];

/// Latitude and longitude on WGS84, in degrees, of a point in ΕΓΣΑ87.
pub fn from_egsa87(p: Point2) -> (f64, f64) {
    let (lat, lon) = unproject(p);
    let e2 = F * (2.0 - F);

    // To the centre of the earth and back, moving the centre on the way.
    let n = A / (1.0 - e2 * lat.sin().powi(2)).sqrt();
    let x = n * lat.cos() * lon.cos() + SHIFT[0];
    let y = n * lat.cos() * lon.sin() + SHIFT[1];
    let z = n * (1.0 - e2) * lat.sin() + SHIFT[2];

    let lon = y.atan2(x);
    let r = x.hypot(y);
    // WGS84 and GRS80 differ by a tenth of a millimetre; one ellipsoid serves
    // both ways. The latitude settles in a few rounds.
    let mut lat = (z / (r * (1.0 - e2))).atan();
    for _ in 0..5 {
        let n = A / (1.0 - e2 * lat.sin().powi(2)).sqrt();
        lat = ((z + e2 * n * lat.sin()) / r).atan();
    }
    (lat.to_degrees(), lon.to_degrees())
}

/// Latitude and longitude, in radians, on the grid's own datum.
fn unproject(p: Point2) -> (f64, f64) {
    let e2 = F * (2.0 - F);
    let ep2 = e2 / (1.0 - e2);
    let x = p[0] - FALSE_EASTING;
    let m = p[1] / K0;

    // The latitude whose meridian arc is `m`.
    let mu = m / (A * (1.0 - e2 / 4.0 - 3.0 * e2 * e2 / 64.0 - 5.0 * e2.powi(3) / 256.0));
    let e1 = (1.0 - (1.0 - e2).sqrt()) / (1.0 + (1.0 - e2).sqrt());
    let foot = mu
        + (3.0 * e1 / 2.0 - 27.0 * e1.powi(3) / 32.0) * (2.0 * mu).sin()
        + (21.0 * e1 * e1 / 16.0 - 55.0 * e1.powi(4) / 32.0) * (4.0 * mu).sin()
        + (151.0 * e1.powi(3) / 96.0) * (6.0 * mu).sin()
        + (1097.0 * e1.powi(4) / 512.0) * (8.0 * mu).sin();

    let (sin, cos, tan) = (foot.sin(), foot.cos(), foot.tan());
    let c = ep2 * cos * cos;
    let t = tan * tan;
    let n = A / (1.0 - e2 * sin * sin).sqrt();
    let r = A * (1.0 - e2) / (1.0 - e2 * sin * sin).powf(1.5);
    let d = x / (n * K0);

    let lat = foot
        - (n * tan / r)
            * (d * d / 2.0
                - (5.0 + 3.0 * t + 10.0 * c - 4.0 * c * c - 9.0 * ep2) * d.powi(4) / 24.0
                + (61.0 + 90.0 * t + 298.0 * c + 45.0 * t * t - 252.0 * ep2 - 3.0 * c * c)
                    * d.powi(6)
                    / 720.0);
    let lon = LON0_DEG.to_radians()
        + (d - (1.0 + 2.0 * t + c) * d.powi(3) / 6.0
            + (5.0 - 2.0 * c + 28.0 * t - 3.0 * c * c + 8.0 * ep2 + 24.0 * t * t) * d.powi(5)
                / 120.0)
            / cos;
    (lat, lon)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A degree of latitude is about 111 km, so 2e-5° is about two metres.
    const TWO_METRES: f64 = 2e-5;

    #[test]
    fn a_vertex_lands_where_the_cadastre_itself_puts_it() {
        // The first vertex of parcel 060690203004, as the cadastre's service
        // returned it in the grid and in degrees on 2026-12-12.
        let (lat, lon) = from_egsa87([287_056.316, 4_216_454.925]);
        assert!((lat - 38.073_445_26).abs() < TWO_METRES, "lat {lat}");
        assert!((lon - 21.574_068_93).abs() < TWO_METRES, "lon {lon}");
    }

    #[test]
    fn the_central_meridian_stays_at_twenty_four_degrees() {
        // The datum shift moves it by a few seconds of arc, no more.
        let (_, lon) = from_egsa87([500_000.0, 4_200_000.0]);
        assert!((lon - 24.0).abs() < 0.01, "lon {lon}");
    }
}
