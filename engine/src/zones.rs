//! What lies over a parcel: the forest map, Natura 2000 areas, and the
//! protected zones of the archaeological service.
//!
//! Each is a layer of polygons asked for by a box, in the national grid.
//! The forest map and Natura come from the cadastre's own services; the
//! archaeological layers from the map service of the Technical Chamber.

use crate::geom::Point2;
use crate::service::{self, ServiceError};

const CADASTRE: &str = "https://services-eu1.arcgis.com/40tFGWzosjaLJpmn/arcgis/rest/services";
const ARCHAEOLOGY: &str =
    "https://sdigmap.tee.gov.gr/mapping/rest/services/UDM/UDM_SERVICE_ARCHAIOLOGIKO/MapServer";

/// A layer of zones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// The ratified forest map.
    Forest,
    /// Natura 2000, sites of community importance.
    NaturaSci,
    /// Natura 2000, special protection areas for birds.
    NaturaSpa,
    /// Archaeological protection zones (zone A, zone B…).
    ArchZone,
    /// Declared archaeological sites.
    ArchSite,
    /// Declared historic places.
    HistoricPlace,
}

/// What the layers are about, as a user thinks of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Theme {
    Forest,
    Natura,
    Archaeology,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::Forest, Theme::Natura, Theme::Archaeology];
}

impl Kind {
    pub const ALL: [Kind; 6] = [
        Kind::Forest,
        Kind::NaturaSci,
        Kind::NaturaSpa,
        Kind::ArchZone,
        Kind::ArchSite,
        Kind::HistoricPlace,
    ];

    pub fn theme(self) -> Theme {
        match self {
            Kind::Forest => Theme::Forest,
            Kind::NaturaSci | Kind::NaturaSpa => Theme::Natura,
            Kind::ArchZone | Kind::ArchSite | Kind::HistoricPlace => Theme::Archaeology,
        }
    }

    /// A short name that survives being written into a drawing and read
    /// back.
    pub fn id(self) -> &'static str {
        match self {
            Kind::Forest => "FOREST",
            Kind::NaturaSci => "NATURA_SCI",
            Kind::NaturaSpa => "NATURA_SPA",
            Kind::ArchZone => "ARCH_ZONE",
            Kind::ArchSite => "ARCH_SITE",
            Kind::HistoricPlace => "HISTORIC",
        }
    }

    pub fn from_id(id: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.id() == id)
    }

    /// What a zone of this layer is called.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Forest => "Δασικός χάρτης",
            Kind::NaturaSci => "Natura SCI",
            Kind::NaturaSpa => "Natura SPA",
            Kind::ArchZone => "Ζώνη προστασίας",
            Kind::ArchSite => "Αρχαιολογικός χώρος",
            Kind::HistoricPlace => "Ιστορικός τόπος",
        }
    }

    fn endpoint(self) -> String {
        match self {
            Kind::Forest => format!("{CADASTRE}/DASIKA_KYROSH_P_gdb/FeatureServer/0/query"),
            Kind::NaturaSci => format!("{CADASTRE}/NATURA_SCI_P_gdb/FeatureServer/0/query"),
            Kind::NaturaSpa => format!("{CADASTRE}/NATURA_SPA_P_gdb/FeatureServer/0/query"),
            Kind::ArchZone => format!("{ARCHAEOLOGY}/7/query"),
            Kind::ArchSite => format!("{ARCHAEOLOGY}/15/query"),
            Kind::HistoricPlace => format!("{ARCHAEOLOGY}/11/query"),
        }
    }

    fn fields(self) -> &'static str {
        match self {
            Kind::Forest => "KATHGORDX,KATHGORAL1,KATHGORAL2",
            Kind::NaturaSci | Kind::NaturaSpa => "SITECODE,SITETYPE",
            Kind::ArchZone | Kind::ArchSite | Kind::HistoricPlace => "NAME,OTA,FOREAS",
        }
    }
}

/// One polygon of a layer.
#[derive(Debug, Clone, PartialEq)]
pub struct Zone {
    pub kind: Kind,
    /// What identifies it: the forest category, the Natura site code, the
    /// name of the archaeological zone.
    pub code: String,
    /// What else the layer says about it. May be empty.
    pub detail: String,
    pub rings: Vec<Vec<Point2>>,
}

impl Zone {
    /// A string that is the same for the same polygon each time it is
    /// fetched, and different for its neighbours: what keeps a zone from
    /// being drawn twice.
    pub fn identity(&self) -> String {
        identity(self.kind, &self.code, &self.rings)
    }
}

/// See [`Zone::identity`]. Takes the parts, for a zone read back from a
/// drawing.
pub fn identity(kind: Kind, code: &str, rings: &[Vec<Point2>]) -> String {
    let points: usize = rings.iter().map(Vec::len).sum();
    // The lowest-then-leftmost vertex does not depend on where the ring
    // happens to start.
    let anchor = rings
        .iter()
        .flatten()
        .min_by(|a, b| a[1].total_cmp(&b[1]).then(a[0].total_cmp(&b[0])))
        .copied()
        .unwrap_or([0.0, 0.0]);
    format!("{}|{code}|{points}|{:.1},{:.1}", kind.id(), anchor[0], anchor[1])
}

/// The request for every zone of a layer touching a box.
pub fn url(kind: Kind, lo: Point2, hi: Point2) -> String {
    // No paging is asked for: the forest layer refuses the parameters, and
    // each layer cuts its answer at its own limit and says when it did.
    format!(
        "{}?f=json&geometry={}&geometryType=esriGeometryEnvelope&inSR={sr}\
         &spatialRel=esriSpatialRelIntersects&outFields={}&returnGeometry=true&outSR={sr}",
        kind.endpoint(),
        service::encode(&format!("{:.2},{:.2},{:.2},{:.2}", lo[0], lo[1], hi[0], hi[1])),
        kind.fields(),
        sr = service::EGSA87,
    )
}

/// Read a layer's answer. The flag says the service held some zones back.
pub fn parse(kind: Kind, body: &str) -> Result<(Vec<Zone>, bool), ServiceError> {
    let (features, more) = service::answer(body)?;
    let zones = features
        .iter()
        .filter_map(|feature| {
            let rings = service::rings(feature);
            if rings.is_empty() {
                return None;
            }
            let text = |name: &str| {
                feature
                    .get("attributes")
                    .and_then(|a| a.get(name))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("null"))
                    .unwrap_or("")
                    .to_string()
            };
            let (code, detail) = match kind {
                Kind::Forest => {
                    let later: Vec<String> = [text("KATHGORAL1"), text("KATHGORAL2")]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect();
                    (text("KATHGORDX"), later.join(", "))
                }
                Kind::NaturaSci | Kind::NaturaSpa => (text("SITECODE"), text("SITETYPE")),
                Kind::ArchZone | Kind::ArchSite | Kind::HistoricPlace => (text("NAME"), text("FOREAS")),
            };
            Some(Zone { kind, code, detail, rings })
        })
        .collect();
    Ok((zones, more))
}

/// What a category of the forest map says, in words.
///
/// The category is two letters: what the land was on the old aerial
/// photographs, then what it is on the recent ones.
pub fn forest_meaning(code: &str) -> Option<String> {
    let letter = |c: char| match c {
        'Δ' => Some("δασική"),
        'Χ' => Some("χορτολιβαδική"),
        'Α' => Some("άλλης μορφής"),
        _ => None,
    };
    let mut letters = code.chars();
    let (first, second) = (letters.next()?, letters.next()?);
    if letters.next().is_some() {
        return None;
    }
    if first == 'Π' {
        return Some(format!("πράξη της διοίκησης· σήμερα {}", letter(second)?));
    }
    Some(format!("παλαιά {}, σήμερα {}", letter(first)?, letter(second)?))
}

/// A category in a few words, for a narrow column: what the land was, an
/// arrow, what it is. `None` for anything that is not a category.
pub fn forest_change(code: &str) -> Option<String> {
    // Short words: the column is a hand wide.
    let letter = |c: char| match c {
        'Δ' => Some("δασική"),
        'Χ' => Some("χορτολιβαδική"),
        'Α' => Some("άλλη"),
        'Π' => Some("πράξη διοίκησης"),
        _ => None,
    };
    let mut letters = code.chars();
    let (then, now) = (letters.next()?, letters.next()?);
    if letters.next().is_some() || now == 'Π' {
        return None;
    }
    Some(format!("{} → {}", letter(then)?, letter(now)?))
}

/// How a category of the forest map is shown: by what the land is today,
/// and by what it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shade {
    /// Forest then and now (ΔΔ), or forest by an act of the administration.
    Forest,
    /// Grassland that has become forest (ΧΔ).
    ForestFromGrass,
    /// Other land that has become forest (ΑΔ).
    ForestNew,
    /// Forest that is other land today (ΔΑ).
    ForestLost,
    /// Grassland then and now (ΧΧ), or by an act of the administration.
    Grass,
    /// Forest that is grassland today (ΔΧ).
    GrassFromForest,
    /// Other land that has become grassland (ΑΧ).
    GrassNew,
    /// Grassland that is other land today (ΧΑ).
    GrassLost,
}

/// The shade of a category, or `None` for one that was never forest or
/// grassland — ΑΑ, ΠΑ — and for anything that is not a category.
pub fn forest_shade(code: &str) -> Option<Shade> {
    let mut letters = code.chars();
    let (then, now) = (letters.next()?, letters.next()?);
    if letters.next().is_some() {
        return None;
    }
    match (then, now) {
        ('Δ' | 'Π', 'Δ') => Some(Shade::Forest),
        ('Χ', 'Δ') => Some(Shade::ForestFromGrass),
        ('Α', 'Δ') => Some(Shade::ForestNew),
        ('Δ', 'Α') => Some(Shade::ForestLost),
        ('Χ' | 'Π', 'Χ') => Some(Shade::Grass),
        ('Δ', 'Χ') => Some(Shade::GrassFromForest),
        ('Α', 'Χ') => Some(Shade::GrassNew),
        ('Χ', 'Α') => Some(Shade::GrassLost),
        _ => None,
    }
}

/// How much of a parcel one category of the forest map takes.
#[derive(Debug, Clone, PartialEq)]
pub struct Share {
    pub code: String,
    /// Square metres of the parcel under this category.
    pub area: f64,
}

/// The categories of the forest map over a parcel and the ground each takes
/// of it, the largest first. `polygons` are the map's polygons, each with
/// its category; those that only touch the parcel take nothing and are left
/// out.
pub fn forest_shares(parcel: &[Vec<Point2>], polygons: &[(&str, &[Vec<Point2>])]) -> Vec<Share> {
    let mut shares: Vec<Share> = Vec::new();
    for (code, rings) in polygons {
        let area = crate::clip::area(&crate::clip::common(rings, parcel));
        if area <= 0.0 {
            continue;
        }
        match shares.iter_mut().find(|share| share.code == *code) {
            Some(share) => share.area += area,
            None => shares.push(Share { code: code.to_string(), area }),
        }
    }
    shares.sort_by(|a, b| b.area.total_cmp(&a.area).then_with(|| a.code.cmp(&b.code)));
    shares
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_layer_is_asked_at_its_own_address_for_its_own_fields() {
        let forest = url(Kind::Forest, [100.0, 200.0], [300.0, 400.0]);
        assert!(forest.contains("/DASIKA_KYROSH_P_gdb/FeatureServer/0/query?"));
        assert!(forest.contains("geometry=100.00%2C200.00%2C300.00%2C400.00&"));
        assert!(forest.contains("outFields=KATHGORDX,KATHGORAL1,KATHGORAL2"));
        assert!(forest.contains("inSR=2100") && forest.ends_with("outSR=2100"));
        // The forest layer refuses paging parameters.
        assert!(!forest.contains("resultRecordCount"));

        assert!(url(Kind::NaturaSpa, [0.0; 2], [1.0; 2]).contains("/NATURA_SPA_P_gdb/"));
        let zone = url(Kind::ArchZone, [0.0; 2], [1.0; 2]);
        assert!(zone.contains("UDM_SERVICE_ARCHAIOLOGIKO/MapServer/7/query?"));
        assert!(zone.contains("outFields=NAME,OTA,FOREAS"));
    }

    #[test]
    fn every_layer_has_a_name_that_reads_back() {
        for kind in Kind::ALL {
            assert_eq!(Kind::from_id(kind.id()), Some(kind));
        }
        assert_eq!(Kind::from_id("PARCEL"), None);
    }

    #[test]
    fn a_forest_polygon_reads_with_its_category() {
        let body = r#"{"features":[{"attributes":{"KATHGORDX":"ΔΑ","KATHGORAL1":"ΑΝ","KATHGORAL2":" "},
            "geometry":{"rings":[[[0,0],[10,0],[10,10],[0,10],[0,0]]]}}]}"#;
        let (zones, more) = parse(Kind::Forest, body).unwrap();
        assert!(!more);
        assert_eq!(zones.len(), 1);
        assert_eq!(zones[0].code, "ΔΑ");
        assert_eq!(zones[0].detail, "ΑΝ");
        assert_eq!(zones[0].rings[0].len(), 4);
    }

    #[test]
    fn an_answer_cut_short_says_so() {
        let body = r#"{"exceededTransferLimit":true,"features":[]}"#;
        assert_eq!(parse(Kind::NaturaSci, body).unwrap(), (Vec::new(), true));
    }

    #[test]
    fn a_zone_is_itself_wherever_its_ring_starts_and_not_its_neighbour() {
        let a = vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]];
        let turned = vec![vec![[10.0, 10.0], [0.0, 10.0], [0.0, 0.0], [10.0, 0.0]]];
        let beside = vec![vec![[10.0, 0.0], [20.0, 0.0], [20.0, 10.0], [10.0, 10.0]]];
        assert_eq!(identity(Kind::Forest, "ΔΔ", &a), identity(Kind::Forest, "ΔΔ", &turned));
        assert_ne!(identity(Kind::Forest, "ΔΔ", &a), identity(Kind::Forest, "ΔΔ", &beside));
        assert_ne!(identity(Kind::Forest, "ΔΔ", &a), identity(Kind::Forest, "ΑΑ", &a));
    }

    #[test]
    fn a_forest_category_is_put_in_words() {
        assert_eq!(forest_meaning("ΔΑ").as_deref(), Some("παλαιά δασική, σήμερα άλλης μορφής"));
        assert_eq!(forest_meaning("ΑΑ").as_deref(), Some("παλαιά άλλης μορφής, σήμερα άλλης μορφής"));
        assert_eq!(forest_meaning("ΠΑ").as_deref(), Some("πράξη της διοίκησης· σήμερα άλλης μορφής"));
        assert_eq!(forest_meaning("??"), None);
        assert_eq!(forest_meaning(""), None);
    }

    #[test]
    fn a_category_is_told_in_a_few_words_as_then_and_now() {
        assert_eq!(forest_change("ΔΑ").as_deref(), Some("δασική → άλλη"));
        assert_eq!(forest_change("ΧΔ").as_deref(), Some("χορτολιβαδική → δασική"));
        assert_eq!(forest_change("ΠΑ").as_deref(), Some("πράξη διοίκησης → άλλη"));
        assert_eq!(forest_change("ΑΠ"), None);
        assert_eq!(forest_change("ΑΝ"), None);
        assert_eq!(forest_change(""), None);
    }

    #[test]
    fn a_category_is_shaded_by_what_the_land_is_and_was() {
        assert_eq!(forest_shade("ΔΔ"), Some(Shade::Forest));
        assert_eq!(forest_shade("ΠΔ"), Some(Shade::Forest));
        assert_eq!(forest_shade("ΔΑ"), Some(Shade::ForestLost));
        assert_eq!(forest_shade("ΑΔ"), Some(Shade::ForestNew));
        assert_eq!(forest_shade("ΧΧ"), Some(Shade::Grass));
        assert_eq!(forest_shade("ΧΑ"), Some(Shade::GrassLost));
        // Never forest or grassland: nothing to shade.
        assert_eq!(forest_shade("ΑΑ"), None);
        assert_eq!(forest_shade("ΠΑ"), None);
        assert_eq!(forest_shade("ΑΝ"), None);
        assert_eq!(forest_shade(""), None);
        assert_eq!(forest_shade("ΔΔΔ"), None);
    }

    #[test]
    fn a_parcel_is_shared_out_among_the_categories_over_it() {
        let square = |x: f64, side: f64| vec![vec![[x, 0.0], [x + side, 0.0], [x + side, side], [x, side]]];
        let parcel = square(0.0, 10.0);
        // Forest over the left three metres, in two polygons; other land
        // over the rest; a polygon next door that only touches.
        let (a, b, c, d) = (
            vec![vec![[-5.0, 0.0], [3.0, 0.0], [3.0, 4.0], [-5.0, 4.0]]],
            vec![vec![[-5.0, 4.0], [3.0, 4.0], [3.0, 10.0], [-5.0, 10.0]]],
            vec![vec![[3.0, 0.0], [20.0, 0.0], [20.0, 10.0], [3.0, 10.0]]],
            square(10.0, 10.0),
        );
        let shares = forest_shares(&parcel, &[("ΔΔ", &a), ("ΑΑ", &c), ("ΔΔ", &b), ("ΔΑ", &d)]);
        assert_eq!(shares.len(), 2);
        assert_eq!(shares[0].code, "ΑΑ");
        assert!((shares[0].area - 70.0).abs() < 1e-6);
        assert_eq!(shares[1].code, "ΔΔ");
        assert!((shares[1].area - 30.0).abs() < 1e-6);
        assert!(forest_shares(&parcel, &[]).is_empty());
    }
}
