//! Which municipality a point belongs to.
//!
//! The answer comes from the map service of the Technical Chamber, which
//! publishes the 2021 administrative division of the statistics authority:
//! municipality, municipal unit, community. One `identify` at a point returns
//! all three.

use serde_json::Value;

use crate::geom::Point2;
use crate::service::ServiceError;

/// The map service of the administrative division.
pub const DEFAULT_ENDPOINT: &str =
    "https://sdigmap.tee.gov.gr/mapping/rest/services/UDM/UDM_SERVICE_ELSTAT/MapServer";

const MUNICIPALITY: i64 = 0;
const UNIT: i64 = 5;
const COMMUNITY: i64 = 6;

/// The three levels a point falls in. A level the service did not name is
/// empty.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Admin {
    /// Δήμος.
    pub municipality: String,
    /// Δημοτική ενότητα.
    pub unit: String,
    /// Δημοτική ή τοπική κοινότητα.
    pub community: String,
}

impl Admin {
    pub fn is_empty(&self) -> bool {
        self.municipality.is_empty() && self.unit.is_empty() && self.community.is_empty()
    }
}

/// The `identify` request for a point in ΕΓΣΑ87.
pub fn url(endpoint: &str, p: Point2) -> String {
    // `identify` is a map operation: it wants to know the view it is asked
    // from, and reads the tolerance in pixels of that view. A view of a
    // hundred metres across eight hundred pixels makes two pixels a quarter
    // of a metre.
    let d = 50.0;
    format!(
        "{}/identify?f=json&geometry={:.3},{:.3}&geometryType=esriGeometryPoint&sr=2100\
         &layers=all:{MUNICIPALITY},{UNIT},{COMMUNITY}&tolerance=2\
         &mapExtent={:.3},{:.3},{:.3},{:.3}&imageDisplay=800,600,96&returnGeometry=false",
        endpoint.trim_end_matches('/'),
        p[0],
        p[1],
        p[0] - d,
        p[1] - d,
        p[0] + d,
        p[1] + d,
    )
}

/// Read an `identify` answer.
pub fn parse(body: &str) -> Result<Admin, ServiceError> {
    let json: Value = serde_json::from_str(body).map_err(|_| ServiceError::Malformed)?;
    if let Some(error) = json.get("error") {
        let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
        if code == 498 || code == 499 {
            return Err(ServiceError::TokenRequired);
        }
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        return Err(ServiceError::Refused { code, message });
    }
    let results = json
        .get("results")
        .and_then(Value::as_array)
        .ok_or(ServiceError::Malformed)?;
    let name_of = |layer: i64| {
        results
            .iter()
            .find(|r| r.get("layerId").and_then(Value::as_i64) == Some(layer))
            .and_then(name)
            .unwrap_or_default()
    };
    Ok(Admin {
        municipality: name_of(MUNICIPALITY),
        unit: name_of(UNIT),
        community: name_of(COMMUNITY),
    })
}

/// The name in one result. The field that carries it is called differently
/// on each layer, but always "Ονομασία …"; the result's own `value` is not
/// used, because on the community layer it is a code.
fn name(result: &Value) -> Option<String> {
    let attributes = result.get("attributes")?.as_object()?;
    attributes
        .iter()
        .filter(|(key, _)| key.to_lowercase().contains("ονομασ"))
        .filter_map(|(_, value)| value.as_str())
        .map(str::trim)
        .find(|s| !s.is_empty() && !s.eq_ignore_ascii_case("null"))
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_request_names_the_point_the_grid_and_the_three_layers() {
        let url = url(DEFAULT_ENDPOINT, [302467.5, 4173900.0]);
        assert!(url.starts_with("https://sdigmap.tee.gov.gr/"));
        assert!(url.contains("/MapServer/identify?"));
        assert!(url.contains("geometry=302467.500,4173900.000"));
        assert!(url.contains("sr=2100"));
        assert!(url.contains("layers=all:0,5,6"));
        assert!(url.contains("mapExtent=302417.500,4173850.000,302517.500,4173950.000"));
    }

    #[test]
    fn a_point_outside_every_unit_reads_as_empty_not_as_an_error() {
        let admin = parse(r#"{"results":[]}"#).unwrap();
        assert!(admin.is_empty());
    }

    #[test]
    fn the_name_is_read_from_the_attributes_not_from_the_code() {
        let body = r#"{"results":[{"layerId":6,"value":"39040406",
            "attributes":{"OBJECTID":"4497","Ονομασία Δημοτικής Κοινότητας":" Δημοτική Κοινότητα Νεμούτας "}}]}"#;
        let admin = parse(body).unwrap();
        assert_eq!(admin.community, "Δημοτική Κοινότητα Νεμούτας");
        assert!(admin.municipality.is_empty());
    }

    #[test]
    fn a_null_name_is_no_name() {
        let body = r#"{"results":[{"layerId":0,"attributes":{"Ονομασία Καλλικρατικού Δήμου":"Null"}}]}"#;
        assert!(parse(body).unwrap().is_empty());
    }

    #[test]
    fn a_refusal_is_told_apart_from_an_empty_answer() {
        let refused = parse(r#"{"error":{"code":400,"message":"Invalid layers"}}"#);
        assert!(matches!(refused, Err(ServiceError::Refused { code: 400, .. })));
        assert!(matches!(parse("<html>"), Err(ServiceError::Malformed)));
        assert!(matches!(parse("{}"), Err(ServiceError::Malformed)));
    }
}
