//! Settings, kept between sessions in a small text file beside the host's own
//! configuration.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

use ktima_engine::service;

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// Layer the parcels are drawn on. Created when missing.
    pub layer: String,
    /// Height of the code written inside a parcel, in drawing units. Zero
    /// sizes each label to its parcel.
    pub text_height: f64,
    /// Whether the code is written inside the parcel at all.
    pub label: bool,
    /// The parcel layer's query endpoint.
    pub endpoint: String,
    /// The most parcels one window may bring in.
    pub max_parcels: usize,
    /// Whether the forest map is filled with colour inside the parcels.
    pub forest_fill: bool,
    /// How see-through the fill is, in percent: 0 hides what is under it,
    /// 90 is barely there.
    pub fill_transparency: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            layer: "ΚΤΗΜΑΤΟΛΟΓΙΟ".to_string(),
            text_height: 0.0,
            label: true,
            endpoint: service::DEFAULT_ENDPOINT.to_string(),
            max_parcels: 2000,
            forest_fill: true,
            fill_transparency: 50,
        }
    }
}

/// The live settings.
pub fn settings() -> MutexGuard<'static, Settings> {
    static SETTINGS: OnceLock<Mutex<Settings>> = OnceLock::new();
    SETTINGS
        .get_or_init(|| Mutex::new(Settings::default()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Where the settings file lives: the host's configuration folder.
fn path() -> Option<PathBuf> {
    let base = if cfg!(target_os = "windows") {
        PathBuf::from(std::env::var_os("APPDATA")?)
    } else if cfg!(target_os = "macos") {
        PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support")
    } else if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME") {
        PathBuf::from(dir)
    } else {
        PathBuf::from(std::env::var_os("HOME")?).join(".config")
    };
    Some(base.join("OpenCADStudio").join("myktima.conf"))
}

/// The host's configuration folder, for files that have nowhere better to
/// live.
pub fn folder() -> Option<PathBuf> {
    path().and_then(|p| p.parent().map(|d| d.to_path_buf()))
}

/// Read the saved settings; anything missing or unreadable keeps its default.
pub fn load() -> Settings {
    path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|text| parse(&text))
        .unwrap_or_default()
}

/// Save the settings. The error is a sentence for the user.
pub fn save(settings: &Settings) -> Result<(), String> {
    let path = path().ok_or("δεν βρέθηκε φάκελος ρυθμίσεων")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, render(settings)).map_err(|e| e.to_string())
}

fn render(s: &Settings) -> String {
    format!(
        "layer={}\ntext_height={}\nlabel={}\nendpoint={}\nmax_parcels={}\nforest_fill={}\nfill_transparency={}\n",
        s.layer, s.text_height, s.label, s.endpoint, s.max_parcels, s.forest_fill, s.fill_transparency
    )
}

fn parse(text: &str) -> Settings {
    let mut s = Settings::default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "layer" if !value.is_empty() => s.layer = value.to_string(),
            "text_height" => {
                if let Some(h) = value.parse::<f64>().ok().filter(|h| h.is_finite() && *h >= 0.0) {
                    s.text_height = h;
                }
            }
            "label" => s.label = value != "false",
            "endpoint" if value.starts_with("https://") => s.endpoint = value.to_string(),
            "max_parcels" => {
                if let Some(n) = value.parse::<usize>().ok().filter(|n| *n > 0) {
                    s.max_parcels = n;
                }
            }
            "forest_fill" => s.forest_fill = value != "false",
            "fill_transparency" => {
                if let Some(t) = value.parse::<u8>().ok().filter(|t| *t <= 90) {
                    s.fill_transparency = t;
                }
            }
            _ => {}
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip_through_the_file_format() {
        let s = Settings {
            layer: "ΑΝΑΡΤΗΣΗ - ΟΡΙΣΤΙΚΗ".into(),
            text_height: 2.5,
            label: false,
            endpoint: "https://example.test/q?a=b".into(),
            max_parcels: 300,
            forest_fill: false,
            fill_transparency: 35,
        };
        assert_eq!(parse(&render(&s)), s);
    }

    #[test]
    fn a_damaged_file_falls_back_to_defaults_field_by_field() {
        let s = parse("layer=\ntext_height=-3\nendpoint=ftp://x\nmax_parcels=0\nnonsense\nlabel=false\nfill_transparency=200\n");
        let d = Settings::default();
        assert_eq!(s.layer, d.layer);
        assert_eq!(s.text_height, d.text_height);
        assert_eq!(s.endpoint, d.endpoint);
        assert_eq!(s.max_parcels, d.max_parcels);
        assert!(!s.label);
        assert_eq!(s.fill_transparency, d.fill_transparency);
        assert!(s.forest_fill);
    }
}
