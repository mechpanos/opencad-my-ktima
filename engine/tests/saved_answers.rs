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

/// The forest map around 287455, 4215840, asked on 2026-12-12.
const FOREST: &str = include_str!("fixtures/forest_287455_4215840.json");

#[test]
fn a_saved_forest_answer_reads_as_polygons_with_categories() {
    use ktima_engine::zones::{self, Kind};
    let (found, more) = zones::parse(Kind::Forest, FOREST).expect("a query answer");
    assert!(!more);
    assert!(!found.is_empty());
    for zone in &found {
        assert!(zones::forest_meaning(&zone.code).is_some(), "category {:?}", zone.code);
        let (lo, hi) = geom::bounds(&zone.rings).unwrap();
        assert!(service::plausible_egsa87(lo[0], lo[1]) && service::plausible_egsa87(hi[0], hi[1]));
    }
    // No two polygons of one answer pass for the same zone.
    let mut identities: Vec<String> = found.iter().map(|z| z.identity()).collect();
    identities.sort();
    identities.dedup();
    assert_eq!(identities.len(), found.len());
}

/// The town-plan layers at 274900, 4172000 — the middle of Pyrgos — asked on
/// 2026-12-12.
const PLANNING: &str = include_str!("fixtures/planning_274900_4172000.json");

#[test]
fn a_saved_planning_answer_reads_as_rules_with_their_decisions() {
    use ktima_engine::planning::{self, Source};
    let hits = planning::parse(Source::TownPlans, PLANNING).expect("an identify answer");
    let value = |layer: &str, key: &str| {
        hits.iter()
            .filter(|h| h.layer == layer)
            .flat_map(|h| &h.values)
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(value("Συντελεστής Δόμησης", "Τιμή Σ.Δ"), Some("2"));
    assert_eq!(value("Πολύγωνα Όρων Δόμησης Κάλυψη", "Συντελεστής Κάλυψης Οικοπέδου (%)"), Some("40"));
    assert_eq!(value("Οικοδομικά Τετράγωνα", "Αρίθμηση ΟΤ"), Some("144"));
    // Nothing of the service's bookkeeping is passed on as a rule.
    assert!(hits.iter().flat_map(|h| &h.values).all(|(k, v)| !k.is_ascii() && !v.starts_with("http")));

    let decisions = planning::decisions(&hits);
    assert_eq!(decisions[0].issue, "572Δ/2006");
    assert!(decisions.iter().all(|d| d.url.starts_with("https://sdigmap.tee.gov.gr/FEK/")));
}
