//! What the planning rules say at a point: land use, building terms, the
//! block it falls in, and the decisions that set them.
//!
//! The Technical Chamber publishes the digitised town plans as map services.
//! One `identify` at a point returns every polygon of every layer under it,
//! each with what it prescribes and the decision — the issue of the
//! Government Gazette — it comes from.

use serde_json::Value;

use crate::geom::Point2;
use crate::service::ServiceError;

const BASE: &str = "https://sdigmap.tee.gov.gr/mapping/rest/services/UDM";

/// A map service of planning information.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Town plans: land use, building terms, blocks, settlement limits.
    TownPlans,
    /// Rules for land outside the plans: zones of building control and the
    /// like.
    OutsidePlans,
    /// The outlines of the diagrams that accompany the decisions.
    Diagrams,
}

impl Source {
    pub const ALL: [Source; 3] = [Source::TownPlans, Source::OutsidePlans, Source::Diagrams];

    /// What the service is, for a message about it.
    pub fn name(self) -> &'static str {
        match self {
            Source::TownPlans => "πολεοδομική πληροφορία",
            Source::OutsidePlans => "ρυθμίσεις εξωαστικού χώρου",
            Source::Diagrams => "διαγράμματα αποφάσεων",
        }
    }

    fn path(self) -> &'static str {
        match self {
            Source::TownPlans => "UDM_SERVICE_POLEODOMIKI_PLIROFORIA",
            Source::OutsidePlans => "UDM_SERVICE_RYTHMISEIS_EXOASTIKOU_CHOROU",
            Source::Diagrams => "UDM_SERVICE_SXEDIA_DOCS",
        }
    }
}

/// The decision a rule comes from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Decision {
    /// The issue of the Gazette, as the service writes it: `769Δ/2003`.
    pub issue: String,
    /// What kind of act it is: presidential decree, prefect's decision…
    pub kind: String,
    pub subject: String,
    /// Where the issue can be read. Empty when the service gives no file.
    pub url: String,
}

/// One polygon under the point.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub source: Source,
    /// The layer it belongs to: "Συντελεστής Δόμησης", "Χρήσεις Γης ΓΠΣ"…
    pub layer: String,
    /// What it prescribes, as the service names and words it.
    pub values: Vec<(String, String)>,
    pub decision: Option<Decision>,
    /// Files that go with it — the diagram of the decision, as drawn and as
    /// fitted to the national grid — by what the service calls them.
    pub files: Vec<(String, String)>,
}

/// The `identify` request for a point in ΕΓΣΑ87.
pub fn url(source: Source, p: Point2) -> String {
    // See `admin::url` for why a map view is described: here it is 120 m
    // across 800 pixels, and a tolerance of four pixels is 0.6 m.
    let d = 60.0;
    format!(
        "{BASE}/{}/MapServer/identify?f=json&geometry={:.3},{:.3}&geometryType=esriGeometryPoint&sr=2100\
         &layers=all&tolerance=4&mapExtent={:.3},{:.3},{:.3},{:.3}&imageDisplay=800,600,96&returnGeometry=false",
        source.path(),
        p[0],
        p[1],
        p[0] - d,
        p[1] - d,
        p[0] + d,
        p[1] + d,
    )
}

// The fields that describe the decision rather than the rule.
const ISSUE: &str = "Έγκριση";
const ISSUE_FILE: &str = "Αρχείο ΦΕΚ";
const KIND: &str = "Τύπος Έγκρισης";
const SUBJECT: &str = "Θέμα";
const ABOUT_THE_DECISION: [&str; 6] = [
    "Ημ/νία Έναρξης Ισχύος",
    "Αριθμός Απόφασης",
    "Ημ/νία Απόφασης",
    "Κατηγορία Θέματος Απόφασης",
    "Καλλικρατικός Δήμος",
    "Προεδρικά Διατάγματα Χρήσεων Γης",
];

/// Read an `identify` answer.
pub fn parse(source: Source, body: &str) -> Result<Vec<Hit>, ServiceError> {
    let json: Value = serde_json::from_str(body).map_err(|_| ServiceError::Malformed)?;
    if let Some(error) = json.get("error") {
        let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
        if code == 498 || code == 499 {
            return Err(ServiceError::TokenRequired);
        }
        let message = error.get("message").and_then(Value::as_str).unwrap_or("").to_string();
        return Err(ServiceError::Refused { code, message });
    }
    let results = json
        .get("results")
        .and_then(Value::as_array)
        .ok_or(ServiceError::Malformed)?;

    let mut hits: Vec<Hit> = Vec::new();
    for result in results {
        let Some(attributes) = result.get("attributes").and_then(Value::as_object) else {
            continue;
        };
        let said = |key: &str| {
            attributes
                .get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("null"))
        };
        let mut hit = Hit {
            source,
            layer: result
                .get("layerName")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string(),
            values: Vec::new(),
            decision: said(ISSUE).map(|issue| Decision {
                issue: issue.to_string(),
                kind: said(KIND).unwrap_or("").to_string(),
                subject: said(SUBJECT).unwrap_or("").to_string(),
                url: said(ISSUE_FILE).filter(|u| u.starts_with("https://")).unwrap_or("").to_string(),
            }),
            files: Vec::new(),
        };
        for key in attributes.keys() {
            let Some(value) = said(key) else {
                continue;
            };
            let key = key.trim();
            // The service's own bookkeeping is named in Latin capitals:
            // OBJECTID, SHAPE, KEY_FLAG. What it tells people is in Greek.
            if key.is_ascii() || [ISSUE, ISSUE_FILE, KIND, SUBJECT].contains(&key) || ABOUT_THE_DECISION.contains(&key) {
                continue;
            }
            if value.starts_with("https://") {
                hit.files.push((key.to_string(), value.to_string()));
            } else if !value.starts_with("http") {
                hit.values.push((key.to_string(), value.to_string()));
            }
        }
        // Layers overlap, and the same polygon can come back twice.
        if !hits.contains(&hit) {
            hits.push(hit);
        }
    }
    Ok(hits)
}

/// The decisions behind some hits, each once, newest first.
pub fn decisions(hits: &[Hit]) -> Vec<Decision> {
    let mut out: Vec<Decision> = Vec::new();
    for decision in hits.iter().filter_map(|h| h.decision.as_ref()) {
        match out.iter_mut().find(|d| d.issue == decision.issue) {
            // The same issue is described more fully by some layers than by
            // others.
            Some(known) => {
                if known.url.is_empty() {
                    known.url = decision.url.clone();
                }
                if known.subject.len() < decision.subject.len() {
                    known.subject = decision.subject.clone();
                }
            }
            None => out.push(decision.clone()),
        }
    }
    out.sort_by_key(|d| std::cmp::Reverse(year(&d.issue)));
    out
}

/// The year of an issue written `769Δ/2003`. Zero when it has none.
fn year(issue: &str) -> u32 {
    issue.rsplit('/').next().and_then(|y| y.trim().parse().ok()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_request_asks_every_layer_of_the_service_at_the_point() {
        let url = url(Source::TownPlans, [274900.0, 4172000.0]);
        assert!(url.contains("/UDM/UDM_SERVICE_POLEODOMIKI_PLIROFORIA/MapServer/identify?"));
        assert!(url.contains("geometry=274900.000,4172000.000"));
        assert!(url.contains("layers=all") && url.contains("sr=2100"));
        assert!(url.contains("mapExtent=274840.000,4171940.000,274960.000,4172060.000"));
        assert!(super::url(Source::OutsidePlans, [0.0; 2]).contains("RYTHMISEIS_EXOASTIKOU_CHOROU"));
    }

    const ONE: &str = r#"{"results":[{"layerId":20,"layerName":"Συντελεστής Δόμησης","attributes":{
        "OBJECTID":"7","Έγκριση":"769Δ/2003","Αρχείο ΦΕΚ":"https://example.test/FEK/a.pdf",
        "Ημ/νία Έναρξης Ισχύος":"22-07-2003","Τιμή Σ.Δ":"2","Τύπος Έγκρισης":"ΑΠΟΦΑΣΗ ΝΟΜΑΡΧΗ",
        "Θέμα":"Έγκριση Πολεοδομικής μελέτης","Σχόλια":"Null","KEY_FLAG":"1",
        "Πρωτότυπο Διάγραμμα":"https://example.test/raw.jpg","SHAPE":"Polygon"}}]}"#;

    #[test]
    fn a_rule_is_told_apart_from_the_decision_behind_it_and_from_bookkeeping() {
        let hits = parse(Source::TownPlans, ONE).unwrap();
        assert_eq!(hits.len(), 1);
        let hit = &hits[0];
        assert_eq!(hit.layer, "Συντελεστής Δόμησης");
        assert_eq!(hit.values, [("Τιμή Σ.Δ".to_string(), "2".to_string())]);
        assert_eq!(hit.files, [("Πρωτότυπο Διάγραμμα".to_string(), "https://example.test/raw.jpg".to_string())]);
        let decision = hit.decision.as_ref().unwrap();
        assert_eq!(decision.issue, "769Δ/2003");
        assert_eq!(decision.kind, "ΑΠΟΦΑΣΗ ΝΟΜΑΡΧΗ");
        assert_eq!(decision.url, "https://example.test/FEK/a.pdf");
    }

    #[test]
    fn nothing_under_the_point_is_an_empty_answer_and_a_refusal_is_not() {
        assert_eq!(parse(Source::TownPlans, r#"{"results":[]}"#).unwrap(), Vec::new());
        assert!(matches!(
            parse(Source::TownPlans, r#"{"error":{"code":499,"message":"Token Required"}}"#),
            Err(ServiceError::TokenRequired)
        ));
        assert!(matches!(parse(Source::TownPlans, "{}"), Err(ServiceError::Malformed)));
    }

    #[test]
    fn each_decision_is_listed_once_newest_first() {
        let hit = |issue: &str, subject: &str, url: &str| Hit {
            source: Source::TownPlans,
            layer: String::new(),
            values: Vec::new(),
            decision: Some(Decision {
                issue: issue.into(),
                kind: String::new(),
                subject: subject.into(),
                url: url.into(),
            }),
            files: Vec::new(),
        };
        let hits = [
            hit("63Α/1940", "Περί αναθεωρήσεως", "https://example.test/1940.pdf"),
            hit("769Δ/2003", "Έγκριση", ""),
            hit("769Δ/2003", "Έγκριση Πολεοδομικής μελέτης", "https://example.test/2003.pdf"),
        ];
        let listed = decisions(&hits);
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].issue, "769Δ/2003");
        assert_eq!(listed[0].subject, "Έγκριση Πολεοδομικής μελέτης");
        assert_eq!(listed[0].url, "https://example.test/2003.pdf");
        assert_eq!(listed[1].issue, "63Α/1940");
    }
}
