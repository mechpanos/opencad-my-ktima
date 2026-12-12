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
}
