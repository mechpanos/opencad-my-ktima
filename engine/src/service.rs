//! The cadastre's parcel layer, as a hosted feature service.
//!
//! The service speaks the common feature-service REST dialect: a `query`
//! endpoint taking an attribute filter or a geometry, answering JSON with one
//! `feature` per parcel — its attributes and its polygon as a list of rings.
//! Asking for `outSR=2100` gives the rings in ΕΓΣΑ87 metres, which is what a
//! Greek survey drawing is in, so nothing is ever reprojected here.
//!
//! The layer is published by the cadastre for its own viewers, not as a
//! documented API. It has been renamed before; the endpoint is therefore a
//! setting, and every failure mode it has shown is told apart below so the
//! user reads *why* nothing was drawn.

use crate::geom::Point2;

/// The parcel layer's query endpoint.
pub const DEFAULT_ENDPOINT: &str = "https://services-eu1.arcgis.com/40tFGWzosjaLJpmn/arcgis/rest/services/LEITOURGOUN_EGSA_gdb/FeatureServer/0/query";

/// EPSG code of ΕΓΣΑ87 / Greek Grid.
pub const EGSA87: u32 = 2100;

/// How many parcels one request asks for. The service caps a response at
/// 2000 features; smaller pages keep a window over a dense town from
/// producing one enormous answer.
pub const PAGE_SIZE: usize = 500;

/// One parcel as the service describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Parcel {
    pub kaek: String,
    /// The service's own area figure, m². Indicative — it is not a survey.
    pub area: Option<f64>,
    pub perimeter: Option<f64>,
    /// Closed rings without a repeated last vertex. More than one ring means
    /// holes or a parcel in several parts.
    pub rings: Vec<Vec<Point2>>,
}

/// One page of an answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub parcels: Vec<Parcel>,
    /// The service held back more parcels than it sent.
    pub more: bool,
}

/// Why an answer could not be used.
#[derive(Debug, Clone, PartialEq)]
pub enum ServiceError {
    /// Not JSON, or not shaped like a query answer.
    Malformed,
    /// The layer now wants a token — it is no longer public.
    TokenRequired,
    /// The service refused the query and said why.
    Refused { code: i64, message: String },
}

impl std::fmt::Display for ServiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ServiceError::Malformed => {
                write!(f, "Μη αναγνώσιμη απάντηση από την υπηρεσία του Κτηματολογίου.")
            }
            ServiceError::TokenRequired => write!(
                f,
                "Η υπηρεσία γεωτεμαχίων του Κτηματολογίου δεν είναι πλέον δημόσια (ζητά διαπιστευτήρια). \
                 Αν έχει αλλάξει διεύθυνση, ορίστε τη νέα με KTM_SET URL."
            ),
            ServiceError::Refused { code, message } => {
                write!(f, "Η υπηρεσία του Κτηματολογίου απέρριψε το ερώτημα ({code}): {message}")
            }
        }
    }
}

impl std::error::Error for ServiceError {}

/// Does a coordinate pair look like ΕΓΣΑ87 inside Greece?
///
/// A drawing in a local or arbitrary system is the usual reason a pick finds
/// no parcel, and "nothing there" would be a misleading thing to say about it.
pub fn plausible_egsa87(x: f64, y: f64) -> bool {
    (90_000.0..=1_100_000.0).contains(&x) && (3_800_000.0..=4_650_000.0).contains(&y)
}

/// The query for one parcel by its code. `kaek` must come from
/// [`crate::kaek::normalize`]: it is placed inside a quoted SQL literal.
pub fn by_kaek(endpoint: &str, kaek: &str) -> String {
    debug_assert!(!kaek.contains('\''));
    format!(
        "{endpoint}?f=json&where={}&{COMMON}",
        encode(&format!("KAEK='{kaek}'"))
    )
}

/// The query for the parcel(s) containing a point.
pub fn by_point(endpoint: &str, x: f64, y: f64) -> String {
    format!(
        "{endpoint}?f=json&geometry={}&geometryType=esriGeometryPoint&inSR={EGSA87}\
         &spatialRel=esriSpatialRelIntersects&{COMMON}",
        encode(&format!("{x},{y}"))
    )
}

/// The query for one page of the parcels touching a box.
pub fn by_window(endpoint: &str, a: Point2, b: Point2, offset: usize) -> String {
    let (x0, x1) = (a[0].min(b[0]), a[0].max(b[0]));
    let (y0, y1) = (a[1].min(b[1]), a[1].max(b[1]));
    format!(
        "{endpoint}?f=json&geometry={}&geometryType=esriGeometryEnvelope&inSR={EGSA87}\
         &spatialRel=esriSpatialRelIntersects&{COMMON}\
         &orderByFields=OBJECTID&resultOffset={offset}&resultRecordCount={PAGE_SIZE}",
        encode(&format!("{x0},{y0},{x1},{y1}"))
    )
}

const COMMON: &str = "outFields=KAEK,AREA,PERIMETER&returnGeometry=true&outSR=2100";

/// Percent-encode a query value.
pub(crate) fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Read a query answer.
pub fn parse(body: &str) -> Result<Page, ServiceError> {
    let (features, more) = answer(body)?;
    let parcels = features.iter().filter_map(parcel).collect();
    Ok(Page { parcels, more })
}

/// The features of a query answer, and whether the service held some back.
/// Every layer this crate asks — parcels, forest map, protected areas —
/// answers in this one shape.
pub(crate) fn answer(body: &str) -> Result<(Vec<serde_json::Value>, bool), ServiceError> {
    let mut json: serde_json::Value =
        serde_json::from_str(body).map_err(|_| ServiceError::Malformed)?;

    if let Some(error) = json.get("error") {
        let code = error.get("code").and_then(|c| c.as_i64()).unwrap_or(0);
        if code == 498 || code == 499 {
            return Err(ServiceError::TokenRequired);
        }
        let message = error
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("άγνωστο σφάλμα")
            .to_string();
        return Err(ServiceError::Refused { code, message });
    }

    let more = json
        .get("exceededTransferLimit")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    match json.get_mut("features").map(serde_json::Value::take) {
        Some(serde_json::Value::Array(features)) => Ok((features, more)),
        _ => Err(ServiceError::Malformed),
    }
}

/// The rings of a feature's geometry. Empty when it has none.
pub(crate) fn rings(feature: &serde_json::Value) -> Vec<Vec<Point2>> {
    feature
        .get("geometry")
        .and_then(|g| g.get("rings"))
        .and_then(|r| r.as_array())
        .map(|rings| rings.iter().filter_map(ring).collect())
        .unwrap_or_default()
}

fn parcel(feature: &serde_json::Value) -> Option<Parcel> {
    let attributes = feature.get("attributes");
    let attribute = |name: &str| attributes.and_then(|a| a.get(name));
    let rings = rings(feature);
    if rings.is_empty() {
        return None;
    }
    Some(Parcel {
        kaek: attribute("KAEK")
            .and_then(|k| k.as_str())
            .unwrap_or("")
            .trim()
            .to_string(),
        area: attribute("AREA").and_then(|v| v.as_f64()),
        perimeter: attribute("PERIMETER").and_then(|v| v.as_f64()),
        rings,
    })
}

/// One ring, without the closing vertex the service repeats, and without
/// consecutive duplicates. `None` when fewer than three vertices remain.
fn ring(value: &serde_json::Value) -> Option<Vec<Point2>> {
    let mut points: Vec<Point2> = Vec::new();
    for vertex in value.as_array()? {
        let xy = vertex.as_array()?;
        let p = [xy.first()?.as_f64()?, xy.get(1)?.as_f64()?];
        if !(p[0].is_finite() && p[1].is_finite()) {
            return None;
        }
        if points.last() != Some(&p) {
            points.push(p);
        }
    }
    if points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    (points.len() >= 3).then_some(points)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENDPOINT: &str = "https://example.test/FeatureServer/0/query";

    #[test]
    fn the_kaek_query_quotes_and_encodes_the_code() {
        let url = by_kaek(ENDPOINT, "060690203004");
        assert!(url.starts_with("https://example.test/FeatureServer/0/query?f=json&where=KAEK%3D%27060690203004%27&"));
        assert!(url.ends_with("outSR=2100"));
    }

    #[test]
    fn greek_letters_in_a_code_are_sent_as_utf8() {
        let url = by_kaek(ENDPOINT, "06069ΕΚ00012");
        assert!(url.contains("06069%CE%95%CE%9A00012"), "{url}");
    }

    #[test]
    fn the_window_query_orders_its_corners_and_pages() {
        let url = by_window(ENDPOINT, [300.0, 20.0], [100.0, 40.0], 500);
        assert!(url.contains("geometry=100%2C20%2C300%2C40&"), "{url}");
        assert!(url.contains("resultOffset=500&resultRecordCount=500"));
        assert!(url.contains("inSR=2100"));
    }

    #[test]
    fn the_point_query_is_asked_in_egsa87() {
        let url = by_point(ENDPOINT, 287511.5, 4215749.25);
        assert!(url.contains("geometry=287511.5%2C4215749.25&geometryType=esriGeometryPoint&inSR=2100"));
    }

    #[test]
    fn a_parcel_is_read_with_its_ring_opened() {
        let body = r#"{"features":[{"attributes":{"KAEK":"060690203004 ","AREA":100.5,"PERIMETER":40.0},
            "geometry":{"rings":[[[0,0],[10,0],[10,10],[10,10],[0,10],[0,0]]]}}]}"#;
        let page = parse(body).unwrap();
        assert!(!page.more);
        let p = &page.parcels[0];
        assert_eq!(p.kaek, "060690203004");
        assert_eq!(p.area, Some(100.5));
        assert_eq!(p.rings, vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]]);
    }

    #[test]
    fn an_empty_answer_is_not_an_error() {
        let page = parse(r#"{"features":[]}"#).unwrap();
        assert!(page.parcels.is_empty());
    }

    #[test]
    fn a_feature_without_an_outline_is_left_out() {
        let body = r#"{"exceededTransferLimit":true,"features":[
            {"attributes":{"KAEK":"1"},"geometry":{"rings":[[[0,0],[1,1],[0,0]]]}},
            {"attributes":{"KAEK":"2"}},
            {"attributes":{"KAEK":"3"},"geometry":{"rings":[[[0,0],[1,0],[1,1],[0,0]]]}}]}"#;
        let page = parse(body).unwrap();
        assert!(page.more);
        assert_eq!(page.parcels.len(), 1);
        assert_eq!(page.parcels[0].kaek, "3");
    }

    #[test]
    fn a_token_demand_is_told_apart_from_other_refusals() {
        let token = r#"{"error":{"code":499,"message":"Token Required","details":[]}}"#;
        assert_eq!(parse(token), Err(ServiceError::TokenRequired));
        let other = r#"{"error":{"code":400,"message":"Invalid query"}}"#;
        assert_eq!(
            parse(other),
            Err(ServiceError::Refused { code: 400, message: "Invalid query".into() })
        );
    }

    #[test]
    fn what_is_not_a_query_answer_is_malformed() {
        assert_eq!(parse("<html>"), Err(ServiceError::Malformed));
        assert_eq!(parse(r#"{"hello":1}"#), Err(ServiceError::Malformed));
    }

    #[test]
    fn egsa87_plausibility_separates_grid_from_local_coordinates() {
        assert!(plausible_egsa87(287_511.0, 4_215_749.0));
        assert!(!plausible_egsa87(0.0, 0.0));
        assert!(!plausible_egsa87(21.4, 37.6));
    }
}
