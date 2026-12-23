//! What lies over the parcels: fetch the zones, draw them, say which parcel
//! falls in which.

use std::collections::HashSet;

use ktima_engine::geom::{self, Point2};
use ktima_engine::zones::{self, Kind, Theme, Zone};

use ocs_plugin_api::host::DrawOrderPlacement;

use crate::draw::{self, Drawn};
use crate::host::Host;

/// A box wider than this is not asked for in one go: the forest layer would
/// cut its answer short long before covering it.
const WIDEST_BOX: f64 = 5_000.0;
/// The most parcels checked one by one when they do not fit a single box.
const MOST_APART: usize = 25;

/// Check these parcels — all the parcels of the drawing when `codes` is
/// `None` — against every layer of zones, draw the zones found and report.
pub fn run(host: &Host, codes: Option<Vec<String>>, get: &dyn Fn(&str) -> Result<String, String>) {
    let Some(entities) = host.drawing(draw::XDATA_APP) else {
        host.error("My Ktima: δεν υπάρχει ενεργό σχέδιο.");
        return;
    };
    let parcels = draw::drawn(&entities);
    let targets: Vec<&Drawn> = match &codes {
        None => parcels.iter().collect(),
        Some(codes) => {
            for code in codes {
                if !parcels.iter().any(|p| &p.kaek == code) {
                    host.error(&format!(
                        "My Ktima: το γεωτεμάχιο {code} δεν είναι στο σχέδιο. Φέρτε το πρώτα με KTM_KAEK."
                    ));
                }
            }
            parcels.iter().filter(|p| codes.contains(&p.kaek)).collect()
        }
    };
    if targets.is_empty() {
        if codes.is_none() {
            host.error(
                "My Ktima: το σχέδιο δεν έχει γεωτεμάχια. Φέρτε πρώτα ένα με ΚΑΕΚ, σημείο ή παράθυρο.",
            );
        }
        return;
    }
    let Some(boxes) = boxes(&targets) else {
        host.error(&format!(
            "My Ktima: τα γεωτεμάχια είναι {} και απλώνονται σε μεγάλη έκταση. \
             Ελέγξτε τα λίγα λίγα: KTM_ZONES ΚΑΕΚ ΚΑΕΚ…",
            targets.len()
        ));
        return;
    };

    host.info("My Ktima: έλεγχος δασικού χάρτη, Natura 2000 και αρχαιολογικών ζωνών…");
    let mut found: Vec<Zone> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut failed: Vec<Theme> = Vec::new();
    for kind in Kind::ALL {
        for (lo, hi) in &boxes {
            let answer = get(&zones::url(kind, *lo, *hi))
                .and_then(|body| zones::parse(kind, &body).map_err(|e| e.to_string()));
            match answer {
                Ok((zones, more)) => {
                    if more {
                        host.info(&format!(
                            "My Ktima: η υπηρεσία «{}» έκοψε την απάντησή της· μπορεί να λείπουν ζώνες.",
                            kind.name()
                        ));
                    }
                    for zone in zones {
                        // The service answers for the box; what counts is
                        // the parcels themselves.
                        if targets.iter().any(|p| geom::overlap(&p.rings, &zone.rings))
                            && seen.insert(zone.identity())
                        {
                            found.push(zone);
                        }
                    }
                }
                Err(e) => {
                    if !failed.contains(&kind.theme()) {
                        failed.push(kind.theme());
                    }
                    host.error(&format!("My Ktima: {} — {e}", kind.name()));
                    break;
                }
            }
        }
    }

    // Draw what is not in the drawing yet: the fills of the forest map
    // inside each parcel first, so that the outlines are drawn over them.
    let already: HashSet<String> = draw::drawn_zones(&entities).into_iter().map(|z| z.identity).collect();
    let new: Vec<&Zone> = found.iter().filter(|z| !already.contains(&z.identity())).collect();
    let (fill, transparency) = {
        let settings = crate::state::settings();
        (settings.forest_fill, settings.fill_transparency)
    };
    let filled = draw::fill_identities(&entities);
    let mut fills = Vec::new();
    let mut layers: Vec<(String, u8)> = Vec::new();
    if fill {
        for parcel in &targets {
            for zone in found.iter().filter(|z| z.kind == Kind::Forest) {
                if filled.contains(&draw::fill_identity(&zone.identity(), &parcel.kaek)) {
                    continue;
                }
                let pieces = draw::fill_entities(zone, &parcel.kaek, &parcel.rings, transparency);
                if !pieces.is_empty() {
                    layers.push(draw::zone_layer(zone.kind, &zone.code));
                    fills.extend(pieces);
                }
            }
        }
    }
    layers.extend(new.iter().map(|z| draw::zone_layer(z.kind, &z.code)));
    layers.sort();
    layers.dedup();
    for (layer, colour) in &layers {
        host.ensure_layer_coloured(layer, *colour);
    }
    let pieces = fills.len();
    let entities: Vec<_> = fills.into_iter().chain(new.iter().flat_map(|z| draw::zone_entities(z))).collect();
    host.add("Ζώνες γεωτεμαχίων", entities);
    // A fill for a polygon that was already drawn comes after its outline:
    // it is sent under the lines, where the others are.
    if pieces > 0 && !already.is_empty() {
        settle_fills(host);
    }

    for parcel in &targets {
        host.info(&report(parcel, &found, &failed));
    }
    host.info(&match (new.len(), found.len() - new.len()) {
        (0, 0) => "My Ktima: καμία ζώνη δεν σχεδιάστηκε.".to_string(),
        (0, old) => format!("My Ktima: καμία νέα ζώνη· {old} υπήρχαν ήδη στο σχέδιο."),
        (new, 0) => format!("My Ktima: σχεδιάστηκαν {new} πολύγωνα ζωνών, το καθένα στο επίπεδο του είδους του."),
        (new, old) => format!("My Ktima: σχεδιάστηκαν {new} πολύγωνα ζωνών· {old} υπήρχαν ήδη στο σχέδιο."),
    });
    if pieces > 0 {
        host.info(&format!(
            "My Ktima: ο δασικός χάρτης χρωματίστηκε μέσα στα γεωτεμάχια ({pieces} τμήματα), κάθε χαρακτήρας στο \
             επίπεδό του «{}-…».",
            draw::FOREST_LAYER
        ));
    }
    crate::panel::checked(targets.iter().map(|p| p.kaek.clone()), &failed);
    // The answer is in the list, on the tab of the zones. A check of one
    // parcel is about that parcel from here on.
    if let [only] = targets.as_slice() {
        crate::panel::move_to(&only.kaek);
    }
    crate::panel::reveal(host, crate::panel::TAB_ZONES);
}

/// Send every fill under the outlines and the labels: the colour tints
/// what is beneath it and hides nothing drawn on top.
fn settle_fills(host: &Host) {
    let Some(entities) = host.tagged_entities(draw::XDATA_APP) else {
        return;
    };
    let (fills, lines) = (draw::fill_handles(&entities), draw::line_handles(&entities));
    if !fills.is_empty() && !lines.is_empty() {
        host.draw_order(fills, DrawOrderPlacement::Under(lines));
    }
}

/// Bring the fills of the forest map in line with the settings: none when
/// the fill is turned off; otherwise one for every forest polygon over
/// every parcel, as see-through as the setting says.
pub fn recolour(host: &Host) {
    let Some(entities) = host.tagged_entities(draw::XDATA_APP) else {
        return;
    };
    let (fill, transparency) = {
        let settings = crate::state::settings();
        (settings.forest_fill, settings.fill_transparency)
    };
    if !fill {
        let gone = host.remove("Χρώματα δασικού χάρτη", draw::fill_handles(&entities));
        if gone > 0 {
            host.info(&format!(
                "My Ktima: τα χρώματα του δασικού χάρτη σβήστηκαν ({gone} τμήματα). Με το ίδιο σημάδι ξαναγίνονται."
            ));
        }
        return;
    }

    let changed = host.update("Διαφάνεια δασικού χάρτη", draw::fills_with(&entities, transparency));

    let parcels = draw::drawn(&entities);
    let filled = draw::fill_identities(&entities);
    let mut fills = Vec::new();
    let mut layers: Vec<(String, u8)> = Vec::new();
    for zone in draw::drawn_zones(&entities).iter().filter(|z| z.kind == Kind::Forest) {
        for parcel in &parcels {
            if filled.contains(&draw::fill_identity(&zone.identity, &parcel.kaek)) {
                continue;
            }
            let pieces = draw::fill_entities_of_drawn(zone, &parcel.kaek, &parcel.rings, transparency);
            if !pieces.is_empty() {
                layers.push(draw::zone_layer(zone.kind, &zone.code));
                fills.extend(pieces);
            }
        }
    }
    layers.sort();
    layers.dedup();
    for (layer, colour) in &layers {
        host.ensure_layer_coloured(layer, *colour);
    }
    let added = host.add("Χρώματα δασικού χάρτη", fills);
    if added > 0 {
        settle_fills(host);
    }
    match (added, changed) {
        (0, 0) => {}
        (0, changed) => host.info(&format!(
            "My Ktima: η διαφάνεια των χρωμάτων του δασικού χάρτη έγινε {transparency}% ({changed} τμήματα)."
        )),
        (added, _) => host.info(&format!(
            "My Ktima: ο δασικός χάρτης χρωματίστηκε μέσα στα γεωτεμάχια ({added} τμήματα), με διαφάνεια {transparency}%."
        )),
    }
}

/// The boxes to ask the services for: one around all the parcels when they
/// lie together, one around each when they do not. `None` when they are too
/// many to take one by one.
fn boxes(targets: &[&Drawn]) -> Option<Vec<(Point2, Point2)>> {
    let each: Vec<(Point2, Point2)> = targets.iter().filter_map(|p| geom::bounds(&p.rings)).collect();
    let lo = each.iter().fold([f64::MAX; 2], |m, (lo, _)| [m[0].min(lo[0]), m[1].min(lo[1])]);
    let hi = each.iter().fold([f64::MIN; 2], |m, (_, hi)| [m[0].max(hi[0]), m[1].max(hi[1])]);
    if hi[0] - lo[0] <= WIDEST_BOX && hi[1] - lo[1] <= WIDEST_BOX {
        return Some(vec![(lo, hi)]);
    }
    (each.len() <= MOST_APART).then_some(each)
}

/// One line about one parcel.
fn report(parcel: &Drawn, found: &[Zone], failed: &[Theme]) -> String {
    let mut parts = Vec::new();
    for (theme, title) in [
        (Theme::Forest, "δασικός χάρτης"),
        (Theme::Natura, "Natura 2000"),
        (Theme::Archaeology, "αρχαιολογικά"),
    ] {
        let mut words: Vec<String> = if theme == Theme::Forest {
            // The forest map by how much of the parcel each category takes.
            let polygons: Vec<(&str, &[Vec<Point2>])> = found
                .iter()
                .filter(|z| z.kind == Kind::Forest)
                .map(|z| (z.code.as_str(), z.rings.as_slice()))
                .collect();
            let whole = ktima_engine::clip::shape_area(&parcel.rings);
            zones::forest_shares(&parcel.rings, &polygons)
                .iter()
                .map(|share| {
                    let size = format!("{}, {}", draw::area_text(share.area), draw::percent(share.area, whole));
                    match zones::forest_meaning(&share.code) {
                        Some(meaning) => format!("{} {size} ({meaning})", share.code),
                        None => format!("{} {size}", share.code),
                    }
                })
                .collect()
        } else {
            let mut words: Vec<String> = found
                .iter()
                .filter(|z| z.kind.theme() == theme && geom::overlap(&parcel.rings, &z.rings))
                .map(|z| draw::zone_words(z.kind, &z.code))
                .collect();
            words.sort();
            words.dedup();
            words
        };
        words.dedup();
        parts.push(format!(
            "{title}: {}",
            match (words.is_empty(), failed.contains(&theme)) {
                (true, true) => "δεν ελέγχθηκε".to_string(),
                (true, false) => "καμία ζώνη".to_string(),
                // Names of archaeological zones have commas of their own.
                (false, _) => words.join("; "),
            }
        ));
    }
    format!("My Ktima: {} — {}.", parcel.kaek, parts.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ocs_plugin_api::host::Handle;

    fn parcel(kaek: &str, x: f64, y: f64) -> Drawn {
        Drawn {
            kaek: kaek.to_string(),
            area: 100.0,
            perimeter: 40.0,
            fetched: String::new(),
            handles: vec![Handle::new(1)],
            rings: vec![vec![[x, y], [x + 10.0, y], [x + 10.0, y + 10.0], [x, y + 10.0]]],
        }
    }

    fn zone(kind: Kind, code: &str, x: f64) -> Zone {
        Zone {
            kind,
            code: code.into(),
            detail: String::new(),
            rings: vec![vec![[x, 0.0], [x + 8.0, 0.0], [x + 8.0, 8.0], [x, 8.0]]],
        }
    }

    #[test]
    fn parcels_that_lie_together_are_asked_for_in_one_box() {
        let (a, b) = (parcel("1", 0.0, 0.0), parcel("2", 300.0, 50.0));
        assert_eq!(boxes(&[&a, &b]), Some(vec![([0.0, 0.0], [310.0, 60.0])]));
    }

    #[test]
    fn parcels_far_apart_are_asked_for_one_by_one_up_to_a_point() {
        let (a, b) = (parcel("1", 0.0, 0.0), parcel("2", 20_000.0, 0.0));
        assert_eq!(boxes(&[&a, &b]).map(|b| b.len()), Some(2));
        let many: Vec<Drawn> = (0..30).map(|i| parcel("x", i as f64 * 1000.0, 0.0)).collect();
        assert_eq!(boxes(&many.iter().collect::<Vec<_>>()), None);
    }

    #[test]
    fn the_report_names_what_lies_over_the_parcel_and_what_does_not() {
        let p = parcel("060690203004", 0.0, 0.0);
        let found = [
            zone(Kind::Forest, "ΔΑ", 5.0),
            zone(Kind::Forest, "ΔΔ", 100.0),
            zone(Kind::NaturaSpa, "GR2320012", 2.0),
        ];
        assert_eq!(
            report(&p, &found, &[]),
            "My Ktima: 060690203004 — δασικός χάρτης: ΔΑ 40 τ.μ., 40% (παλαιά δασική, σήμερα άλλης μορφής) · \
             Natura 2000: GR2320012 (SPA) · αρχαιολογικά: καμία ζώνη."
        );
    }

    #[test]
    fn a_layer_that_could_not_be_asked_is_not_reported_as_clear() {
        let p = parcel("060690203004", 0.0, 0.0);
        let line = report(&p, &[], &[Theme::Archaeology]);
        assert!(line.contains("δασικός χάρτης: καμία ζώνη"));
        assert!(line.contains("αρχαιολογικά: δεν ελέγχθηκε"));
    }
}
