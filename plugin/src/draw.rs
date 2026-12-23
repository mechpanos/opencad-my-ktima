//! Parcels as drawing entities, and reading back the ones already drawn.

use ocs_plugin_api::host::acadrust::entities::{
    BoundaryEdge, BoundaryPath, Hatch, ImageDisplayFlags, LwPolyline, LwVertex, PolylineEdge, RasterImage, Text,
};
use ocs_plugin_api::host::acadrust::types::{Color, Transparency, Vector2, Vector3};
use ocs_plugin_api::host::{EntityType, ExtendedDataRecord, Handle, XDataValue};

use ktima_engine::geom::{self, Point2};
use ktima_engine::service::Parcel;
use ktima_engine::zones::{self, Kind, Shade, Theme, Zone};

/// The XDATA application every entity of this add-on is tagged under.
pub const XDATA_APP: &str = "MYKTIMA";
/// First XDATA value of a parcel outline. The values after it are the code,
/// the stated area and perimeter, and the day the outline was fetched.
const KIND_PARCEL: &str = "PARCEL";
/// First XDATA value of the code written inside a parcel.
const KIND_LABEL: &str = "LABEL";
/// First XDATA value of a zone outline. The values after it are the layer
/// it came from, its code, what else is known of it, and its identity.
const KIND_ZONE: &str = "ZONE";
/// First XDATA value of the category written inside a forest polygon.
const KIND_ZONE_LABEL: &str = "ZONE_LABEL";
/// First XDATA value of the fill of a forest polygon inside a parcel. The
/// values after it are the category, the parcel's code, and what tells the
/// fill from every other: the polygon's identity and the parcel's code.
const KIND_ZONE_FILL: &str = "ZONE_FILL";
/// First XDATA value of a diagram laid under the drawing. The value after
/// it is the address the image was fetched from.
const KIND_BACKGROUND: &str = "BACKGROUND";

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
        // Outlines first and in handle order, the same on every reading.
        let outlines = parcel.rings.len();
        parcel.handles[..outlines].sort_by_key(|h| h.value());
    }
    parcels
}

/// The drawing layer a zone goes on, and the colour the layer is given
/// when it is created. Each category of the forest map has a layer of its
/// own — `ΔΑΣΙΚΟΣ ΧΑΡΤΗΣ-ΔΔ` — so that one can be shown without the rest.
pub fn zone_layer(kind: Kind, code: &str) -> (String, u8) {
    match kind.theme() {
        Theme::Forest => {
            // Only what a category is written with; anything else could not
            // be told from the punctuation of a layer name.
            let category: String = code.chars().filter(|c| c.is_alphanumeric()).collect();
            let name = if category.is_empty() { FOREST_LAYER.to_string() } else { format!("{FOREST_LAYER}-{category}") };
            (name, 3)
        }
        Theme::Natura => ("NATURA 2000".to_string(), 5),
        Theme::Archaeology => ("ΑΡΧΑΙΟΛΟΓΙΚΕΣ ΖΩΝΕΣ".to_string(), 6),
    }
}

/// What the layers of the forest map are named after.
pub const FOREST_LAYER: &str = "ΔΑΣΙΚΟΣ ΧΑΡΤΗΣ";

/// The colour a shade of the forest map is filled with: greens for what is
/// or was forest, the darker the more it is forest; ochres the same way for
/// grassland.
pub fn shade_colour(shade: Shade) -> [u8; 3] {
    match shade {
        Shade::Forest => [0, 120, 0],
        Shade::ForestFromGrass => [60, 140, 40],
        Shade::ForestLost => [120, 200, 90],
        Shade::ForestNew => [190, 235, 160],
        Shade::Grass => [190, 150, 40],
        Shade::GrassFromForest => [130, 140, 40],
        Shade::GrassLost => [225, 200, 110],
        Shade::GrassNew => [240, 225, 160],
    }
}

/// What tells the fill of one forest polygon in one parcel from the others.
pub fn fill_identity(zone_identity: &str, kaek: &str) -> String {
    format!("{zone_identity}|{kaek}")
}

/// The fills of one forest polygon inside one parcel: the ground they share,
/// in the colour of the category, see-through by `transparency` percent.
/// Nothing for a category that is not shaded, or a polygon that only
/// touches the parcel.
pub fn fill_entities(zone: &Zone, kaek: &str, parcel: &[Vec<Point2>], transparency: u8) -> Vec<EntityType> {
    if zone.kind != Kind::Forest {
        return Vec::new();
    }
    fills_of(&zone.identity(), &zone.code, &zone.rings, kaek, parcel, transparency)
}

/// The same fills for a forest polygon that is already in the drawing.
pub fn fill_entities_of_drawn(
    zone: &DrawnZone,
    kaek: &str,
    parcel: &[Vec<Point2>],
    transparency: u8,
) -> Vec<EntityType> {
    if zone.kind != Kind::Forest {
        return Vec::new();
    }
    fills_of(&zone.identity, &zone.code, &zone.rings, kaek, parcel, transparency)
}

fn fills_of(
    zone_identity: &str,
    code: &str,
    rings: &[Vec<Point2>],
    kaek: &str,
    parcel: &[Vec<Point2>],
    transparency: u8,
) -> Vec<EntityType> {
    let Some(shade) = zones::forest_shade(code) else {
        return Vec::new();
    };
    let (layer, _) = zone_layer(Kind::Forest, code);
    let [r, g, b] = shade_colour(shade);
    let identity = fill_identity(zone_identity, kaek);
    ktima_engine::clip::common(rings, parcel)
        .into_iter()
        .map(|piece| {
            let mut e = Hatch::solid();
            e.common.layer = layer.clone();
            e.common.color = Color::from_rgb(r, g, b);
            e.common.transparency = Transparency::from_percent(transparency.min(90) as f64 / 100.0);
            // The outline of the piece first, then the holes in it.
            for (i, ring) in piece.iter().enumerate() {
                let mut path = if i == 0 { BoundaryPath::external() } else { BoundaryPath::new() };
                path.add_edge(BoundaryEdge::Polyline(PolylineEdge::new(
                    ring.iter().map(|p| Vector2::new(p[0], p[1])).collect(),
                    true,
                )));
                e.add_path(path);
            }
            let mut record = ExtendedDataRecord::new(XDATA_APP);
            record.add_value(XDataValue::String(KIND_ZONE_FILL.to_string()));
            record.add_value(XDataValue::String(code.to_string()));
            record.add_value(XDataValue::String(kaek.to_string()));
            record.add_value(XDataValue::String(identity.clone()));
            e.common.extended_data.upsert_record(record);
            EntityType::Hatch(Box::new(e))
        })
        .collect()
}

/// Is this entity one of the fills of the forest map?
fn is_fill(entity: &EntityType) -> bool {
    entity.common().extended_data.get_record(XDATA_APP).is_some_and(|record| {
        matches!(record.values.first(), Some(XDataValue::String(kind)) if kind == KIND_ZONE_FILL)
    })
}

/// Every fill of the forest map in the drawing.
pub fn fill_handles(entities: &[EntityType]) -> Vec<Handle> {
    entities.iter().filter(|e| is_fill(e)).map(|e| e.common().handle).collect()
}

/// The fills that are not see-through by `transparency` percent, as they
/// should be written back to be so.
pub fn fills_with(entities: &[EntityType], transparency: u8) -> Vec<EntityType> {
    let wanted = Transparency::from_percent(transparency.min(90) as f64 / 100.0);
    entities
        .iter()
        .filter(|e| is_fill(e))
        .filter_map(|entity| match entity {
            EntityType::Hatch(hatch) if hatch.common.transparency != wanted => {
                let mut changed = hatch.clone();
                changed.common.transparency = wanted;
                Some(EntityType::Hatch(changed))
            }
            _ => None,
        })
        .collect()
}

/// Every outline and label this add-on drew: what a fill goes under.
pub fn line_handles(entities: &[EntityType]) -> Vec<Handle> {
    entities
        .iter()
        .filter(|e| matches!(e, EntityType::LwPolyline(_) | EntityType::Text(_)))
        .filter(|e| e.common().extended_data.get_record(XDATA_APP).is_some())
        .map(|e| e.common().handle)
        .collect()
}

/// The identities of the fills already in the drawing; see [`fill_identity`].
pub fn fill_identities(entities: &[EntityType]) -> std::collections::HashSet<String> {
    entities
        .iter()
        .filter_map(|entity| {
            let record = entity.common().extended_data.get_record(XDATA_APP)?;
            let strings: Vec<&str> = record
                .values
                .iter()
                .filter_map(|v| match v {
                    XDataValue::String(s) => Some(s.as_str()),
                    _ => None,
                })
                .collect();
            match strings[..] {
                [KIND_ZONE_FILL, _, _, identity] => Some(identity.to_string()),
                _ => None,
            }
        })
        .collect()
}

/// The fills in the drawing and the parcel each lies in: a click on the
/// colour inside a parcel is a click on the parcel.
pub fn fill_owners(entities: &[EntityType]) -> std::collections::HashMap<Handle, String> {
    entities
        .iter()
        .filter_map(|entity| {
            let record = entity.common().extended_data.get_record(XDATA_APP)?;
            let strings: Vec<&str> = record
                .values
                .iter()
                .filter_map(|v| match v {
                    XDataValue::String(s) => Some(s.as_str()),
                    _ => None,
                })
                .collect();
            match strings[..] {
                [KIND_ZONE_FILL, _, kaek, _] => Some((entity.common().handle, kaek.to_string())),
                _ => None,
            }
        })
        .collect()
}

/// The categories of the forest map over a parcel and the ground each takes
/// of it, from the polygons drawn.
pub fn forest_shares(parcel: &[Vec<Point2>], zones: &[DrawnZone]) -> Vec<zones::Share> {
    let polygons: Vec<(&str, &[Vec<Point2>])> = zones
        .iter()
        .filter(|zone| zone.kind == Kind::Forest)
        .map(|zone| (zone.code.as_str(), zone.rings.as_slice()))
        .collect();
    zones::forest_shares(parcel, &polygons)
}

/// A share of a parcel in a few words: `ΔΔ 35%`.
pub fn share_words(share: &zones::Share, parcel_area: f64) -> String {
    format!("{} {}", share.code, percent(share.area, parcel_area))
}

/// A part of a whole as a percentage: `35%`, `<1%`.
pub fn percent(part: f64, whole: f64) -> String {
    if whole <= 0.0 {
        return "—".to_string();
    }
    match (part / whole * 100.0).min(100.0) {
        p if p > 0.0 && p < 0.5 => "<1%".to_string(),
        p => format!("{p:.0}%"),
    }
}

/// The entities that draw one zone: a closed polyline per ring, and, for a
/// polygon of the forest map, its category written inside it.
pub fn zone_entities(zone: &Zone) -> Vec<EntityType> {
    let (layer, _) = zone_layer(zone.kind, &zone.code);
    let identity = zone.identity();
    let mut out: Vec<EntityType> = zone
        .rings
        .iter()
        .map(|ring| {
            let mut e = LwPolyline::new();
            e.common.layer = layer.clone();
            e.is_closed = true;
            e.vertices = ring
                .iter()
                .map(|p| LwVertex::new(Vector2::new(p[0], p[1])))
                .collect();
            let mut record = ExtendedDataRecord::new(XDATA_APP);
            record.add_value(XDataValue::String(KIND_ZONE.to_string()));
            record.add_value(XDataValue::String(zone.kind.id().to_string()));
            record.add_value(XDataValue::String(zone.code.clone()));
            record.add_value(XDataValue::String(zone.detail.clone()));
            record.add_value(XDataValue::String(identity.clone()));
            e.common.extended_data.upsert_record(record);
            EntityType::LwPolyline(e)
        })
        .collect();

    // A Natura site or an archaeological zone runs for kilometres; its name
    // in its middle would be nowhere near the parcel. A forest polygon is
    // parcel-sized, and its category is what one reads the map for.
    if zone.kind == Kind::Forest && !zone.code.is_empty() {
        if let (Some(at), Some((lo, hi))) = (geom::label_point(&zone.rings), geom::bounds(&zone.rings)) {
            let height = ((hi[0] - lo[0]) / 6.0).min((hi[1] - lo[1]) / 3.0).clamp(0.3, 4.0);
            let width = CHAR_WIDTH * height * zone.code.chars().count() as f64;
            let mut e = Text::new();
            e.common.layer = layer.clone();
            e.value = zone.code.clone();
            e.height = height;
            e.insertion_point = Vector3::new(at[0] - width / 2.0, at[1] - height / 2.0, 0.0);
            let mut record = ExtendedDataRecord::new(XDATA_APP);
            record.add_value(XDataValue::String(KIND_ZONE_LABEL.to_string()));
            record.add_value(XDataValue::String(zone.kind.id().to_string()));
            record.add_value(XDataValue::String(zone.code.clone()));
            e.common.extended_data.upsert_record(record);
            out.push(EntityType::Text(e));
        }
    }
    out
}

/// A zone as it stands in the drawing.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawnZone {
    pub kind: Kind,
    pub code: String,
    pub detail: String,
    /// What it was drawn as; see [`Zone::identity`].
    pub identity: String,
    /// Its outlines, as they are now in the drawing.
    pub rings: Vec<Vec<Point2>>,
}

/// The zones among these entities.
pub fn drawn_zones(entities: &[EntityType]) -> Vec<DrawnZone> {
    let mut by_identity: std::collections::BTreeMap<String, DrawnZone> = Default::default();
    for entity in entities {
        let EntityType::LwPolyline(outline) = entity else {
            continue;
        };
        let Some(record) = outline.common.extended_data.get_record(XDATA_APP) else {
            continue;
        };
        let strings: Vec<&str> = record
            .values
            .iter()
            .filter_map(|v| match v {
                XDataValue::String(s) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        let [KIND_ZONE, kind, code, detail, identity] = strings[..] else {
            continue;
        };
        let Some(kind) = Kind::from_id(kind) else {
            continue;
        };
        by_identity
            .entry(identity.to_string())
            .or_insert_with(|| DrawnZone {
                kind,
                code: code.to_string(),
                detail: detail.to_string(),
                identity: identity.to_string(),
                rings: Vec::new(),
            })
            .rings
            .push(outline.vertices.iter().map(|v| [v.location.x, v.location.y]).collect());
    }
    by_identity.into_values().collect()
}

/// What lies over a parcel, theme by theme: the codes of the zones that
/// share ground with it, each once, in order.
pub fn findings(parcel_rings: &[Vec<Point2>], zones: &[DrawnZone]) -> [Vec<String>; 3] {
    let mut out: [Vec<String>; 3] = Default::default();
    for zone in zones {
        if !geom::overlap(parcel_rings, &zone.rings) {
            continue;
        }
        let slot = Theme::ALL.iter().position(|t| *t == zone.kind.theme()).unwrap_or(0);
        out[slot].push(zone_words(zone.kind, &zone.code));
    }
    for list in &mut out {
        list.sort();
        list.dedup();
    }
    out
}

/// A zone in a few words, for a list: the forest category, the Natura site
/// with its type, the name of the archaeological zone.
pub fn zone_words(kind: Kind, code: &str) -> String {
    let code = if code.is_empty() { "χωρίς ονομασία" } else { code };
    match kind {
        Kind::Forest => code.to_string(),
        Kind::NaturaSci => format!("{code} (SCI)"),
        Kind::NaturaSpa => format!("{code} (SPA)"),
        Kind::ArchZone => code.to_string(),
        Kind::ArchSite => format!("{code} (αρχαιολογικός χώρος)"),
        Kind::HistoricPlace => format!("{code} (ιστορικός τόπος)"),
    }
}

/// The image entity that shows a georeferenced file at its own place.
pub fn background_entity(
    path: &str,
    placement: &ktima_engine::geotiff::Placement,
    layer: &str,
    url: &str,
) -> EntityType {
    let [across, down] = placement.pixels;
    let mut e = RasterImage::new(
        path,
        Vector3::new(placement.lower_left[0], placement.lower_left[1], 0.0),
        across as f64,
        down as f64,
    );
    // One pixel across, and one pixel up, on the ground.
    e.u_vector = Vector3::new(placement.pixel[0], 0.0, 0.0);
    e.v_vector = Vector3::new(0.0, placement.pixel[1], 0.0);
    e.flags = ImageDisplayFlags::SHOW_IMAGE
        | ImageDisplayFlags::SHOW_NOT_ALIGNED
        | ImageDisplayFlags::USE_CLIPPING_BOUNDARY;
    e.common.layer = layer.to_string();
    let mut record = ExtendedDataRecord::new(XDATA_APP);
    record.add_value(XDataValue::String(KIND_BACKGROUND.to_string()));
    record.add_value(XDataValue::String(url.to_string()));
    e.common.extended_data.upsert_record(record);
    EntityType::RasterImage(e)
}

/// The addresses of the diagrams already laid under the drawing.
pub fn background_urls(entities: &[EntityType]) -> Vec<String> {
    entities
        .iter()
        .filter_map(|entity| {
            let record = entity.common().extended_data.get_record(XDATA_APP)?;
            let mut strings = record.values.iter().filter_map(|v| match v {
                XDataValue::String(s) => Some(s.as_str()),
                _ => None,
            });
            (strings.next()? == KIND_BACKGROUND).then(|| strings.next().map(str::to_string)).flatten()
        })
        .collect()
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

    fn forest(code: &str, x: f64) -> Zone {
        Zone {
            kind: Kind::Forest,
            code: code.into(),
            detail: String::new(),
            rings: vec![vec![[x, 0.0], [x + 60.0, 0.0], [x + 60.0, 60.0], [x, 60.0]]],
        }
    }

    #[test]
    fn each_category_of_the_forest_map_has_a_layer_of_its_own() {
        assert_eq!(zone_layer(Kind::Forest, "ΔΔ").0, "ΔΑΣΙΚΟΣ ΧΑΡΤΗΣ-ΔΔ");
        assert_eq!(zone_layer(Kind::Forest, "").0, "ΔΑΣΙΚΟΣ ΧΑΡΤΗΣ");
        assert_eq!(zone_layer(Kind::Forest, "Δ|Α*").0, "ΔΑΣΙΚΟΣ ΧΑΡΤΗΣ-ΔΑ", "nothing a layer name cannot hold");
        assert_eq!(zone_layer(Kind::NaturaSpa, "GR2320012").0, "NATURA 2000");
    }

    #[test]
    fn the_forest_map_is_filled_inside_the_parcel_only_and_only_where_it_is_shaded() {
        // A parcel 0..10 square; the polygon covers x from 6 on.
        let parcel = vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]];
        let zone = forest("ΔΔ", 6.0);
        let fills = fill_entities(&zone, "060690203004", &parcel, 50);
        assert_eq!(fills.len(), 1);
        let EntityType::Hatch(hatch) = &fills[0] else { panic!("expected a fill") };
        assert!(hatch.is_solid);
        assert_eq!(hatch.common.layer, "ΔΑΣΙΚΟΣ ΧΑΡΤΗΣ-ΔΔ");
        assert_eq!(hatch.common.color, Color::from_rgb(0, 120, 0));
        assert_eq!(hatch.common.transparency, Transparency::from_percent(0.5));
        assert_eq!(hatch.paths.len(), 1);
        let BoundaryEdge::Polyline(edge) = &hatch.paths[0].edges[0] else { panic!("expected an outline") };
        assert!(edge.is_closed);
        // Cut to the parcel: nothing east of x = 10, nothing west of x = 6.
        assert!(edge.vertices.iter().all(|v| v.x >= 6.0 - 1e-6 && v.x <= 10.0 + 1e-6 && v.y <= 10.0 + 1e-6));

        // It is told from the fill of the same polygon in another parcel.
        let identity = fill_identity(&zone.identity(), "060690203004");
        assert_eq!(fill_identities(&fills), std::collections::HashSet::from([identity]));
        assert!(fill_identities(&zone_entities(&zone)).is_empty());
        assert_eq!(fill_owners(&fills).values().collect::<Vec<_>>(), ["060690203004"]);

        // Only fills are fills, and only one that differs is written back.
        let mut all = zone_entities(&zone);
        all.extend(fills.clone());
        assert_eq!(fill_handles(&all).len(), 1);
        assert_eq!(line_handles(&all).len(), 2, "the outline and the category written inside");
        assert!(fills_with(&all, 50).is_empty());
        let lighter = fills_with(&all, 80);
        assert_eq!(lighter.len(), 1);
        assert_eq!(lighter[0].common().transparency, Transparency::from_percent(0.8));

        // A polygon read back from the drawing fills the same way.
        let drawn = &drawn_zones(&zone_entities(&zone))[0];
        let again = fill_entities_of_drawn(drawn, "060690203004", &parcel, 50);
        assert_eq!(fill_identities(&again), fill_identities(&fills));
        assert!(fill_owners(&zone_entities(&zone)).is_empty());

        // Never forest or grassland: no fill. Away from the parcel: none.
        assert!(fill_entities(&forest("ΑΑ", 6.0), "x", &parcel, 50).is_empty());
        assert!(fill_entities(&forest("ΠΑ", 6.0), "x", &parcel, 50).is_empty());
        assert!(fill_entities(&forest("ΔΔ", 500.0), "x", &parcel, 50).is_empty());
        // The darker the green, the more it is forest.
        let green = |shade| shade_colour(shade)[1];
        assert!(green(Shade::Forest) < green(Shade::ForestLost) && green(Shade::ForestLost) < green(Shade::ForestNew));
    }

    #[test]
    fn a_share_is_told_as_a_percentage() {
        assert_eq!(percent(35.2, 100.0), "35%");
        assert_eq!(percent(0.2, 100.0), "<1%");
        assert_eq!(percent(100.4, 100.0), "100%");
        assert_eq!(percent(5.0, 0.0), "—");
    }

    #[test]
    fn a_forest_polygon_is_drawn_with_its_category_and_reads_back_as_itself() {
        let zone = forest("ΔΑ", 50.0);
        let entities = zone_entities(&zone);
        assert_eq!(entities.len(), 2);
        assert_eq!(entities[0].common().layer, "ΔΑΣΙΚΟΣ ΧΑΡΤΗΣ-ΔΑ");
        assert_eq!(entities[1].common().layer, "ΔΑΣΙΚΟΣ ΧΑΡΤΗΣ-ΔΑ");
        let EntityType::Text(t) = &entities[1] else {
            panic!("expected the category as text")
        };
        assert_eq!(t.value, "ΔΑ");

        let back = drawn_zones(&entities);
        assert_eq!(back.len(), 1);
        assert_eq!((back[0].kind, back[0].code.as_str()), (Kind::Forest, "ΔΑ"));
        assert_eq!(back[0].identity, zone.identity());
        assert_eq!(back[0].rings, zone.rings);
        // And none of it passes for a parcel.
        assert!(drawn(&entities).is_empty());
        assert!(entities.iter().all(|e| parcel_code(e).is_none()));
    }

    #[test]
    fn a_site_that_runs_for_kilometres_gets_no_label() {
        let zone = Zone {
            kind: Kind::NaturaSpa,
            code: "GR2320012".into(),
            detail: "SPA".into(),
            rings: vec![
                vec![[0.0, 0.0], [9000.0, 0.0], [9000.0, 9000.0], [0.0, 9000.0]],
                vec![[100.0, 100.0], [200.0, 100.0], [200.0, 200.0], [100.0, 200.0]],
            ],
        };
        let entities = zone_entities(&zone);
        assert_eq!(entities.len(), 2);
        assert!(entities.iter().all(|e| matches!(e, EntityType::LwPolyline(_))));
        assert_eq!(entities[0].common().layer, "NATURA 2000");
        // Both rings read back as the one zone they are.
        let back = drawn_zones(&entities);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].rings.len(), 2);
    }

    #[test]
    fn a_parcel_is_told_which_zones_share_ground_with_it() {
        let mut entities = zone_entities(&forest("ΔΑ", 50.0));
        entities.extend(zone_entities(&forest("ΑΑ", -20.0)));
        entities.extend(zone_entities(&forest("ΔΔ", 500.0)));
        let zones = drawn_zones(&entities);
        // The parcel of these tests is the square 0..100 with a hole.
        let [forest, natura, archaeology] = findings(&parcel().rings, &zones);
        assert_eq!(forest, ["ΑΑ", "ΔΑ"]);
        assert!(natura.is_empty() && archaeology.is_empty());
    }

    #[test]
    fn a_diagram_is_an_image_at_its_own_place_and_remembers_where_it_came_from() {
        let placement = ktima_engine::geotiff::Placement {
            pixels: [200, 100],
            lower_left: [274000.0, 4173000.0],
            pixel: [0.5, 0.5],
        };
        let entity = background_entity("/tmp/a.tif", &placement, "ΥΠΟΒΑΘΡΑ", "https://example.test/a.tif");
        let EntityType::RasterImage(image) = &entity else {
            panic!("expected an image")
        };
        assert_eq!(image.file_path, "/tmp/a.tif");
        assert_eq!((image.insertion_point.x, image.insertion_point.y), (274000.0, 4173000.0));
        assert_eq!((image.width(), image.height()), (100.0, 50.0));
        assert_eq!(image.common.layer, "ΥΠΟΒΑΘΡΑ");
        assert_eq!(background_urls(std::slice::from_ref(&entity)), ["https://example.test/a.tif"]);
        // It is neither a parcel nor a zone.
        assert!(drawn(std::slice::from_ref(&entity)).is_empty());
        assert!(drawn_zones(std::slice::from_ref(&entity)).is_empty());
    }
}
