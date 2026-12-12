//! The reader against an answer the live service actually gave.

use ktima_engine::{admin, geom, service};

/// Parcel 060690203004, asked for by a point inside it on 2026-12-11.
const BY_POINT: &str = include_str!("fixtures/by_point_060690203004.json");

#[test]
fn a_saved_answer_reads_as_the_parcel_that_was_asked_for() {
    let page = service::parse(BY_POINT).expect("a query answer");
    assert!(!page.more);
    assert_eq!(page.parcels.len(), 1);
    let parcel = &page.parcels[0];
    assert_eq!(parcel.kaek, "060690203004");

    // The outline is in the national grid, not in degrees or web mercator.
    let (lo, hi) = geom::bounds(&parcel.rings).unwrap();
    assert!(service::plausible_egsa87(lo[0], lo[1]) && service::plausible_egsa87(hi[0], hi[1]));

    // The rings add up to the area the service states: outer ring minus holes.
    let stated = parcel.area.expect("an area");
    let computed: f64 = parcel.rings.iter().map(|r| geom::signed_area(r)).sum();
    assert!(
        (computed.abs() - stated).abs() / stated < 1e-3,
        "computed {computed}, stated {stated}"
    );

    // And the label lands on the parcel.
    let label = geom::label_point(&parcel.rings).unwrap();
    let outer = parcel
        .rings
        .iter()
        .max_by(|a, b| geom::signed_area(a).abs().total_cmp(&geom::signed_area(b).abs()))
        .unwrap();
    assert!(geom::contains(outer, label));
}

/// The administrative units at 302467.5, 4173900, asked on 2026-12-12.
const ADMIN: &str = include_str!("fixtures/admin_302467_4173900.json");

#[test]
fn a_saved_identify_answer_names_all_three_levels() {
    let found = admin::parse(ADMIN).expect("an identify answer");
    assert_eq!(found.municipality, "ΔΗΜΟΣ ΑΡΧΑΙΑΣ ΟΛΥΜΠΙΑΣ");
    assert_eq!(found.unit, "ΔΗΜΟΤΙΚΗ ΕΝΟΤΗΤΑ ΦΟΛΟΗΣ");
    assert_eq!(found.community, "Δημοτική Κοινότητα Νεμούτας");
}
