//! A decision's diagram, laid under the drawing where it belongs.
//!
//! The Technical Chamber serves the diagrams of the planning decisions as
//! images fitted to the national grid. One is fetched, kept in a folder
//! beside the drawing, and placed as an image at the spot its own header
//! names.

use std::path::{Path, PathBuf};

use ocs_plugin_api::dialog::{DialogControl, DialogDef, DialogResponse, DialogValue};
use ocs_plugin_api::host::HostApi;

use ktima_engine::planning::{self, Source};
use ktima_engine::{geom, geotiff};

use crate::draw;
use crate::host::Host;
use crate::plan::{self, Background};

/// The layer the diagrams go on.
pub const LAYER: &str = "ΥΠΟΒΑΘΡΑ ΔΙΑΓΡΑΜΜΑΤΩΝ";
/// The folder, beside the drawing, the images are kept in.
const FOLDER: &str = "MyKtima-υπόβαθρα";
const PICK: &str = "ktm_background";

/// `KTM_BG [code] [number]`: offer the diagrams that cover a parcel and
/// place the one chosen. A number chooses without the window.
pub fn command(host: &mut dyn HostApi, code: Option<String>, number: Option<usize>) {
    let parcel = match crate::panel::chosen(code.as_deref()) {
        Ok(parcel) => parcel,
        Err(why) => {
            host.push_error(&format!("My Ktima: {why}"));
            return;
        }
    };
    // What a planning lookup already found for this parcel need not be
    // asked for again.
    let known = crate::panel::known_backgrounds(&parcel.kaek);
    let backgrounds = match known {
        Some(backgrounds) => backgrounds,
        None => {
            let Some(at) = geom::label_point(&parcel.rings) else {
                host.push_error(&format!("My Ktima: το γεωτεμάχιο {} δεν έχει περίγραμμα.", parcel.kaek));
                return;
            };
            let found = crate::http::get(&planning::url(Source::Diagrams, at))
                .and_then(|body| planning::parse(Source::Diagrams, &body).map_err(|e| e.to_string()));
            match found {
                Ok(hits) => plan::backgrounds(&hits),
                Err(e) => {
                    host.push_error(&format!("My Ktima: {} — {e}", Source::Diagrams.name()));
                    return;
                }
            }
        }
    };
    if backgrounds.is_empty() {
        host.push_info(&format!(
            "My Ktima: δεν υπάρχουν γεωαναφερμένα διαγράμματα που να καλύπτουν το γεωτεμάχιο {}.",
            parcel.kaek
        ));
        return;
    }

    let index = match number {
        Some(number) if number <= backgrounds.len() => number - 1,
        Some(number) => {
            host.push_error(&format!(
                "My Ktima: το γεωτεμάχιο {} έχει {} διαγράμματα· δεν υπάρχει το {number}.",
                parcel.kaek,
                backgrounds.len()
            ));
            return;
        }
        None => match ask(host, &parcel.kaek, &backgrounds) {
            Some(index) => index,
            None => return,
        },
    };
    let Some(background) = backgrounds.into_iter().nth(index) else {
        return;
    };
    match host.plugin_request_sender() {
        Some(sender) => {
            std::thread::spawn(move || place(&Host::new(sender), &background, &crate::http::download));
        }
        None => host.push_error(
            "My Ktima: αυτή η έκδοση του προγράμματος δεν δίνει στο πρόσθετο δίαυλο για εργασία στο παρασκήνιο.",
        ),
    }
}

/// Ask which diagram. `None` when the user backs out.
fn ask(host: &mut dyn HostApi, kaek: &str, backgrounds: &[Background]) -> Option<usize> {
    let dialog = DialogDef::new(format!("Υπόβαθρο διαγράμματος — {kaek}"))
        .width(620.0)
        .with_control(DialogControl::InfoText {
            text: "Τα διαγράμματα των αποφάσεων που καλύπτουν το γεωτεμάχιο, από το πιο λεπτομερές. \
                   Το RMS είναι το σφάλμα της γεωαναφοράς: όσο μικρότερο, τόσο καλύτερα κάθεται \
                   το διάγραμμα στο σχέδιο."
                .to_string(),
            align_h: None,
        })
        .with_control(DialogControl::Choice {
            id: PICK.to_string(),
            label: "Διάγραμμα".to_string(),
            options: backgrounds
                .iter()
                .enumerate()
                .map(|(i, b)| format!("{}. {}", i + 1, b.title))
                .collect(),
            default_index: 0,
        })
        .submit_label("Τοποθέτηση")
        .cancel_label("Άκυρο");
    let DialogResponse::Submitted(values) = host.show_dialog(dialog) else {
        return None;
    };
    Some(match values.get(PICK) {
        Some(DialogValue::Choice { index, .. }) => *index,
        _ => 0,
    })
}

/// Fetch a diagram and place it in the drawing.
pub fn place(host: &Host, background: &Background, download: &dyn Fn(&str) -> Result<Vec<u8>, String>) {
    let Some(entities) = host.tagged_entities(draw::XDATA_APP) else {
        host.error("My Ktima: δεν υπάρχει ενεργό σχέδιο.");
        return;
    };
    if draw::background_urls(&entities).contains(&background.url) {
        host.info("My Ktima: το διάγραμμα αυτό είναι ήδη στο σχέδιο.");
        return;
    }

    host.info(&format!("My Ktima: λήψη διαγράμματος {}…", background.title));
    let bytes = match download(&background.url) {
        Ok(bytes) => bytes,
        Err(e) => {
            host.error(&format!("My Ktima: {e}"));
            return;
        }
    };
    let placement = match geotiff::read(&bytes) {
        Ok(placement) => placement,
        Err(e) => {
            host.error(&format!("My Ktima: το διάγραμμα δεν τοποθετήθηκε — {e}."));
            return;
        }
    };

    // The kind the diagrams are served in is one the host does not read:
    // it is written out again as a plain JPEG. Anything else is kept as it
    // came, for the host to read if it can.
    let (bytes, placement, name) = match geotiff::tiles(&bytes) {
        Some(tiles) => {
            host.info("My Ktima: μετατροπή του διαγράμματος σε μορφή που διαβάζει το πρόγραμμα…");
            match crate::convert::to_jpeg(&bytes, &tiles, &placement) {
                Ok(converted) => {
                    let name = Path::new(&file_name(&background.url)).with_extension("jpg");
                    (converted.jpeg, converted.placement, name.to_string_lossy().into_owned())
                }
                Err(e) => {
                    host.error(&format!("My Ktima: το διάγραμμα δεν μετατράπηκε — {e}."));
                    return;
                }
            }
        }
        None => (bytes, placement, file_name(&background.url)),
    };

    let (folder, beside) = match host.document_folder() {
        Some(folder) => (folder.join(FOLDER), true),
        None => match crate::state::folder() {
            Some(folder) => (folder.join(FOLDER), false),
            None => {
                host.error("My Ktima: δεν βρέθηκε φάκελος για την αποθήκευση του διαγράμματος.");
                return;
            }
        },
    };
    let path = folder.join(&name);
    if let Err(e) = save(&path, &bytes) {
        host.error(&format!(
            "My Ktima: το διάγραμμα δεν αποθηκεύτηκε στο {} ({e}).",
            path.display()
        ));
        return;
    }
    // A world file beside it, for any other program the image is opened in.
    // Losing it loses nothing here.
    if path.extension().is_some_and(|e| e == "jpg") {
        let _ = std::fs::write(path.with_extension("jgw"), crate::convert::world_file(&placement));
    }

    host.ensure_layer(LAYER);
    let entity = draw::background_entity(&path.to_string_lossy(), &placement, LAYER, &background.url);
    if host.add("Υπόβαθρο διαγράμματος", vec![entity]) != 1 {
        host.error(&format!(
            "My Ktima: το πρόγραμμα δεν δέχτηκε την εικόνα — πιθανότατα δεν διαβάζει τη μορφή της. \
             Το αρχείο έμεινε στο {}",
            path.display()
        ));
        return;
    }
    let [across, up] = placement.size();
    host.info(&format!(
        "My Ktima: το διάγραμμα τοποθετήθηκε στο επίπεδο «{LAYER}» ({across:.0} × {up:.0} μ.). Αρχείο: {}",
        path.display()
    ));
    if !beside {
        host.info(
            "My Ktima: το σχέδιο δεν έχει αποθηκευτεί ακόμη, οπότε η εικόνα μπήκε στον φάκελο ρυθμίσεων \
             του προγράμματος. Αν μεταφέρετε το σχέδιο, μεταφέρετε και την εικόνα.",
        );
    }
}

/// The name a diagram is kept under: the last part of its address, with
/// nothing in it that a file system could take amiss.
fn file_name(url: &str) -> String {
    let last = url.rsplit('/').next().unwrap_or("");
    let last = last.split(['?', '#']).next().unwrap_or("");
    let mut name: String = last
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
        .collect();
    name = name.trim_matches('.').to_string();
    if name.is_empty() {
        name = "diagram".to_string();
    }
    let lower = name.to_ascii_lowercase();
    if !(lower.ends_with(".tif") || lower.ends_with(".tiff")) {
        name.push_str(".tif");
    }
    name
}

fn save(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(path, bytes)
}

/// The folder of a drawing, given its path.
pub fn folder_of(drawing: &Path) -> Option<PathBuf> {
    drawing.parent().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diagram_is_kept_under_the_name_it_is_served_as() {
        assert_eq!(
            file_name("https://sdigmap.tee.gov.gr/_Digitize_LOW/2_GEOREF_EGSA_LOW/047841FS000063-1940E.tif"),
            "047841FS000063-1940E.tif"
        );
    }

    #[test]
    fn a_name_cannot_climb_out_of_the_folder_or_lose_its_kind() {
        assert_eq!(file_name("https://example.test/a/..%2F..%2Fetc%2Fpasswd"), "_2F.._2Fetc_2Fpasswd.tif");
        assert_eq!(file_name("https://example.test/x/.."), "diagram.tif");
        assert_eq!(file_name("https://example.test/map.TIF?token=1#frag"), "map.TIF");
        assert_eq!(file_name("https://example.test/"), "diagram.tif");
        assert!(!file_name("https://example.test/a\\b:c.tif").contains(['\\', ':', '/']));
    }

    #[test]
    fn a_drawing_with_no_folder_of_its_own_has_none() {
        assert_eq!(folder_of(Path::new("/home/x/plans/a.dwg")), Some(PathBuf::from("/home/x/plans")));
        assert_eq!(folder_of(Path::new("a.dwg")), None);
    }
}
