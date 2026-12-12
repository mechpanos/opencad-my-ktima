//! Parcels as drawing entities, and reading back the ones already drawn.

use ocs_plugin_api::host::acadrust::entities::{LwPolyline, LwVertex, Text};
use ocs_plugin_api::host::acadrust::types::{Vector2, Vector3};
use ocs_plugin_api::host::{EntityType, ExtendedDataRecord, Handle, XDataValue};

use ktima_engine::geom::{self, Point2};
use ktima_engine::service::Parcel;

/// The XDATA application every entity of this add-on is tagged under.
pub const XDATA_APP: &str = "MYKTIMA";
/// First XDATA value of a parcel outline. The values after it are the code,
/// the stated area and perimeter, and the day the outline was fetched.
const KIND_PARCEL: &str = "PARCEL";
/// First XDATA value of the code written inside a parcel.
const KIND_LABEL: &str = "LABEL";

/// The entities that draw one parcel: a closed polyline per ring, and the
/// code written inside the largest one when `label` is set.
///
/// `text_height` of zero sizes the label to the parcel.
pub fn parcel_entities(
    parcel: &Parcel,
    layer: &str,
    label: bool,
    text_height: f64,
    fetched: &str,
) -> Vec<EntityType> {
    let mut out: Vec<EntityType> = parcel
        .rings
        .iter()
        .map(|ring| {
            let mut e = LwPolyline::new();
            e.common.layer = layer.to_string();
            e.is_closed = true;
            e.vertices = ring
                .iter()
                .map(|p| LwVertex::new(Vector2::new(p[0], p[1])))
                .collect();
            let mut record = ExtendedDataRecord::new(XDATA_APP);
            record.add_value(XDataValue::String(KIND_PARCEL.to_string()));
            record.add_value(XDataValue::String(parcel.kaek.clone()));
            record.add_value(XDataValue::Real(parcel.area.unwrap_or(0.0)));
            record.add_value(XDataValue::Real(parcel.perimeter.unwrap_or(0.0)));
            record.add_value(XDataValue::String(fetched.to_string()));
            e.common.extended_data.upsert_record(record);
            EntityType::LwPolyline(e)
        })
        .collect();

    if label && !parcel.kaek.is_empty() {
        if let Some(at) = geom::label_point(&parcel.rings) {
            let height = if text_height > 0.0 {
                text_height
            } else {
                fitted_height(&parcel.rings)
            };
            let mut e = Text::new();
            e.common.layer = layer.to_string();
            e.value = parcel.kaek.clone();
            e.height = height;
            // The text is left at its default anchor — start of the baseline —
            // and moved so that its middle falls on the point. An anchor of
            // "middle centre" would say the same thing, but it is read
            // differently from one program to the next, and a code hanging
            // out of its parcel is worse than one a hair off centre.
            let width = CHAR_WIDTH * height * parcel.kaek.chars().count() as f64;
            e.insertion_point = Vector3::new(at[0] - width / 2.0, at[1] - height / 2.0, 0.0);
            let mut record = ExtendedDataRecord::new(XDATA_APP);
            record.add_value(XDataValue::String(KIND_LABEL.to_string()));
            record.add_value(XDataValue::String(parcel.kaek.clone()));
            e.common.extended_data.upsert_record(record);
            out.push(EntityType::Text(e));
        }
    }
    out
}

/// How wide one character of a code is drawn, in text heights. Measured on
/// the host's standard font; digits are all one width.
const CHAR_WIDTH: f64 = 0.6;

/// A text height that lets a twelve-character code fit its parcel.
fn fitted_height(rings: &[Vec<Point2>]) -> f64 {
    let Some((lo, hi)) = geom::bounds(rings) else {
        return 1.0;
    };
    let (width, depth) = (hi[0] - lo[0], hi[1] - lo[1]);
    // Twelve characters run a little over seven text heights wide.
    (width / 9.0).min(depth / 4.0).clamp(0.4, 25.0)
}

/// The code of the parcel an outline was drawn for, if it is one of ours.
pub fn parcel_code(entity: &EntityType) -> Option<String> {
    let record = entity.common().extended_data.get_record(XDATA_APP)?;
    let mut strings = record.values.iter().filter_map(|v| match v {
        XDataValue::String(s) => Some(s.as_str()),
        _ => None,
    });
    (strings.next()? == KIND_PARCEL)
        .then(|| strings.next().map(str::to_string))
        .flatten()
}

/// A parcel as it stands in the drawing: what its outlines say about it.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawn {
    pub kaek: String,
    /// Square metres, as the cadastre stated them. Zero when it did not.
    pub area: f64,
    /// Metres, as the cadastre stated them. Zero when it did not.
    pub perimeter: f64,
    /// The day the outline was fetched, `YYYY-MM-DD`.
    pub fetched: String,
    /// Every entity of the parcel: its outlines, then its label.
    pub handles: Vec<Handle>,
    /// The outlines, as they are now in the drawing.
    pub rings: Vec<Vec<Point2>>,
}

impl Drawn {
    /// A number that stays the parcel's own for as long as its first outline
    /// lives: what a list keys its row on.
    pub fn key(&self) -> u64 {
        self.handles.first().map(|h| h.value()).unwrap_or(0)
    }
}

/// The parcels among these entities, in the order of their codes.
pub fn drawn(entities: &[EntityType]) -> Vec<Drawn> {
    let mut by_code: std::collections::BTreeMap<String, Drawn> = Default::default();
    let mut labels: Vec<(String, Handle)> = Vec::new();
    for entity in entities {
        let Some(record) = entity.common().extended_data.get_record(XDATA_APP) else {
            continue;
        };
        let mut strings = record.values.iter().filter_map(|v| match v {
            XDataValue::String(s) => Some(s.as_str()),
            _ => None,
        });
        let mut reals = record.values.iter().filter_map(|v| match v {
            XDataValue::Real(r) => Some(*r),
            _ => None,
        });
        let (Some(kind), Some(kaek)) = (strings.next(), strings.next()) else {
            continue;
        };
        if kaek.is_empty() {
            continue;
        }
        let handle = entity.common().handle;
        match (kind, entity) {
            (KIND_PARCEL, EntityType::LwPolyline(outline)) => {
                let parcel = by_code.entry(kaek.to_string()).or_insert_with(|| Drawn {
                    kaek: kaek.to_string(),
                    area: reals.next().unwrap_or(0.0),
                    perimeter: reals.next().unwrap_or(0.0),
                    fetched: strings.next().unwrap_or("").to_string(),
                    handles: Vec::new(),
                    rings: Vec::new(),
                });
                parcel.handles.push(handle);
                parcel
                    .rings
                    .push(outline.vertices.iter().map(|v| [v.location.x, v.location.y]).collect());
            }
            (KIND_LABEL, _) => labels.push((kaek.to_string(), handle)),
            _ => {}
        }
    }
    for (kaek, handle) in labels {
        if let Some(parcel) = by_code.get_mut(&kaek) {
            parcel.handles.push(handle);
        }
    }
    let mut parcels: Vec<Drawn> = by_code.into_values().collect();
    for parcel in &mut parcels {
        // Outlines first and in handle order, so the key is the same on
        // every reading.
        let outlines = parcel.rings.len();
        parcel.handles[..outlines].sort_by_key(|h| h.value());
    }
    parcels
}

/// An area the way a Greek drawing writes it: `618.721 τ.μ.`
pub fn area_text(m2: f64) -> String {
    let whole = m2.round().abs() as u64;
    let digits = whole.to_string();
    let mut grouped = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            grouped.push('.');
        }
        grouped.push(c);
    }
    format!("{grouped} τ.μ.")
}

/// Today's date, UTC, as `YYYY-MM-DD`.
pub fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    date_of_day((secs / 86_400) as i64)
}

/// The civil date of a day counted from 1970-01-01.
fn date_of_day(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parcel() -> Parcel {
        Parcel {
            kaek: "060690203004".into(),
            area: Some(10_000.0),
            perimeter: Some(400.0),
            rings: vec![
                vec![[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]],
                vec![[40.0, 40.0], [60.0, 40.0], [60.0, 60.0], [40.0, 60.0]],
            ],
        }
    }

    #[test]
    fn a_parcel_becomes_a_closed_polyline_per_ring_and_one_label() {
        let entities = parcel_entities(&parcel(), "ΚΤΗΜΑΤΟΛΟΓΙΟ", true, 0.0, "2026-12-11");
        assert_eq!(entities.len(), 3);
        for e in &entities[..2] {
            let EntityType::LwPolyline(p) = e else {
                panic!("expected a polyline")
            };
            assert!(p.is_closed);
            assert_eq!(p.vertices.len(), 4);
            assert_eq!(p.common.layer, "ΚΤΗΜΑΤΟΛΟΓΙΟ");
            assert_eq!(parcel_code(e).as_deref(), Some("060690203004"));
        }
        let EntityType::Text(t) = &entities[2] else {
            panic!("expected a text")
        };
        assert_eq!(t.value, "060690203004");
        assert!(t.height > 0.0);
        // The hole sits on the centroid, so the label must have moved off it:
        // the middle of the text is on the solid strip beside the hole.
        let middle = t.insertion_point.x + CHAR_WIDTH * t.height * 12.0 / 2.0;
        assert!((middle - 20.0).abs() < 1e-9 || (middle - 80.0).abs() < 1e-9, "{middle}");
        assert!((t.insertion_point.y + t.height / 2.0 - 50.0).abs() < 1e-9);
    }

    #[test]
    fn the_label_is_not_mistaken_for_an_outline() {
        let entities = parcel_entities(&parcel(), "L", true, 2.0, "2026-12-11");
        assert_eq!(parcel_code(&entities[2]), None);
        let EntityType::Text(t) = &entities[2] else {
            panic!("expected a text")
        };
        assert_eq!(t.height, 2.0);
    }

    #[test]
    fn labels_can_be_switched_off() {
        assert_eq!(parcel_entities(&parcel(), "L", false, 0.0, "d").len(), 2);
    }

    #[test]
    fn areas_are_grouped_in_thousands_with_dots() {
        assert_eq!(area_text(618_721.12), "618.721 τ.μ.");
        assert_eq!(area_text(950.4), "950 τ.μ.");
        assert_eq!(area_text(1_000.0), "1.000 τ.μ.");
        assert_eq!(area_text(12_345_678.0), "12.345.678 τ.μ.");
    }

    #[test]
    fn day_counts_turn_into_calendar_dates() {
        assert_eq!(date_of_day(0), "1970-01-01");
        assert_eq!(date_of_day(19_782), "2024-02-29");
        assert_eq!(date_of_day(20_798), "2026-12-11");
    }
}
