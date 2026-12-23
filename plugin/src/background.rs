//! What is laid under the drawing: the cadastre's aerial photographs of a
//! parcel, and the diagrams of the planning decisions that cover it.
//!
//! The cadastre serves two photographs of the country, a recent one and
//! the flights of 1945–1960; either is cut to the parcel and what lies
//! around it. The Technical Chamber serves the diagrams of the planning
//! decisions as images fitted to the national grid. Whatever is chosen is
//! kept in a folder beside the drawing and placed as an image where it
//! belongs.

use std::path::{Path, PathBuf};

use ocs_plugin_api::host::HostApi;

use ktima_engine::aerial::{self, Photo};
use ktima_engine::geom::Point2;
use ktima_engine::geotiff::Placement;
use ktima_engine::planning::{self, Source};
use ktima_engine::{geom, geotiff};

use crate::draw;
use crate::host::Host;
use crate::plan::{self, Background};

/// The layer the diagrams go on.
pub const LAYER: &str = "ΥΠΟΒΑΘΡΑ ΔΙΑΓΡΑΜΜΑΤΩΝ";
/// The layer the photographs go on.
pub const PHOTO_LAYER: &str = "ΥΠΟΒΑΘΡΑ ΑΕΡΟΦΩΤΟΓΡΑΦΙΩΝ";
/// The folder, beside the drawing, the images are kept in.
const FOLDER: &str = "MyKtima-υπόβαθρα";

/// Whether the old photographs cover a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Covered {
    Yes,
    No,
    /// The service could not be asked.
    Unknown,
}

/// One thing that can be laid under a parcel.
#[derive(Debug, Clone, PartialEq)]
pub enum Offer {
    Photo(Photo),
    Diagram(Background),
}

impl Offer {
    /// What tells this offer, once placed, from every other image of the
    /// drawing.
    fn identity(&self, rings: &[Vec<Point2>]) -> Option<String> {
        match self {
            Offer::Photo(photo) => aerial::frame(rings, *photo).map(|frame| aerial::identity(*photo, &frame)),
            Offer::Diagram(diagram) => Some(diagram.url.clone()),
        }
    }
}

/// What the services said there is to lay under one parcel.
#[derive(Debug, Clone, PartialEq)]
pub struct Offers {
    /// Whether the old flights reached the place.
    pub old: Covered,
    /// The diagrams of the decisions that cover it, or why they could not
    /// be asked for.
    pub diagrams: Result<Vec<Background>, String>,
}

impl Offers {
    /// Everything on offer, in the order it is numbered: the two
    /// photographs, always, then the diagrams.
    pub fn list(&self) -> Vec<Offer> {
        offers(self.diagrams.as_deref().unwrap_or(&[]))
    }
}

/// The offers before anything is known of the diagrams: the photographs.
pub fn offers(diagrams: &[Background]) -> Vec<Offer> {
    Photo::ALL.into_iter().map(Offer::Photo).chain(diagrams.iter().cloned().map(Offer::Diagram)).collect()
}

/// Ask the services what there is for the parcel around `at`. `known` are
/// the diagrams a planning lookup already found for it, which need not be
/// asked for again.
pub fn look_up(at: Point2, known: Option<Vec<Background>>) -> Offers {
    // One small tile says whether the old flights reached the place.
    let old = match crate::http::download_if_there(&aerial::old_probe_url(at)) {
        Ok(Some(_)) => Covered::Yes,
        Ok(None) => Covered::No,
        Err(_) => Covered::Unknown,
    };
    let diagrams = match known {
        Some(diagrams) => Ok(diagrams),
        None => crate::http::get(&planning::url(Source::Diagrams, at))
            .and_then(|body| planning::parse(Source::Diagrams, &body).map_err(|e| e.to_string()))
            .map(|hits| plan::backgrounds(&hits)),
    };
    Offers { old, diagrams }
}

/// `KTM_BG [code] [number]`: with a number, place that background outright;
/// without, open the list on its backgrounds, where what there is for the
/// parcel is told and chosen from.
pub fn command(host: &mut dyn HostApi, code: Option<String>, number: Option<usize>) {
    let parcel = match crate::panel::chosen(code.as_deref()) {
        Ok(parcel) => parcel,
        Err(why) => {
            host.push_error(&format!("My Ktima: {why}"));
            return;
        }
    };
    let Some(at) = geom::label_point(&parcel.rings) else {
        host.push_error(&format!("My Ktima: το γεωτεμάχιο {} δεν έχει περίγραμμα.", parcel.kaek));
        return;
    };
    let Some(sender) = host.plugin_request_sender() else {
        host.push_error(
            "My Ktima: αυτή η έκδοση του προγράμματος δεν δίνει στο πρόσθετο δίαυλο για εργασία στο παρασκήνιο.",
        );
        return;
    };
    crate::panel::move_to(&parcel.kaek);
    std::thread::spawn(move || {
        let host = Host::new(sender);
        let Some(number) = number else {
            crate::panel::open_backgrounds(&host);
            return;
        };
        // The photographs are always the first two; a diagram has to be
        // asked for before it can be counted to.
        let offer = match number {
            1 | 2 => Some(Offer::Photo(Photo::ALL[number - 1])),
            _ => {
                let offers = look_up(at, crate::panel::known_backgrounds(&parcel.kaek));
                if let Err(e) = &offers.diagrams {
                    host.error(&format!("My Ktima: {} — {e}", Source::Diagrams.name()));
                }
                let list = offers.list();
                if number > list.len() {
                    host.error(&format!(
                        "My Ktima: για το γεωτεμάχιο {} υπάρχουν {} υπόβαθρα· δεν υπάρχει το {number}.",
                        parcel.kaek,
                        list.len()
                    ));
                }
                list.get(number - 1).cloned()
            }
        };
        if let Some(offer) = offer {
            lay(&host, &offer, &parcel.kaek, &parcel.rings);
        }
    });
}

/// Place what was chosen, over the network as it is.
pub fn lay(host: &Host, offer: &Offer, kaek: &str, rings: &[Vec<Point2>]) {
    match offer {
        Offer::Photo(photo) => place_photo(host, *photo, kaek, rings, &crate::http::download_if_there),
        Offer::Diagram(diagram) => place(host, diagram, &crate::http::download),
    }
}

/// A length on the ground, or the size of a pixel, the way it is written
/// here: `0,25`.
fn metres(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').replace('.', ",")
}

/// The most a line of the list holds before it is cut: what fits the
/// panel on one row.
const LINE: usize = 46;

/// One line of the list of what there is: short enough for one row.
/// `placed` are the images already in the drawing, each by what tells it
/// from the others; such a line ends in a tick.
pub fn line(number: usize, offer: &Offer, rings: &[Vec<Point2>], old: Covered, placed: &[String]) -> String {
    let text = match offer {
        Offer::Photo(Photo::Old) if old == Covered::No => {
            format!("{number}. {} · δεν υπάρχει εδώ", Photo::Old.title())
        }
        Offer::Photo(photo) => format!("{number}. {}", photo.title()),
        // A diagram is known by the issue of the gazette its decision
        // was published in, which is what its title opens with.
        Offer::Diagram(diagram) if diagram.title.starts_with(" · ") => format!("{number}. Διάγραμμα{}", diagram.title),
        Offer::Diagram(diagram) => format!("{number}. ΦΕΚ {}", diagram.title),
    };
    let mut line: String = text.chars().take(LINE).collect();
    if text.chars().count() > LINE {
        // Cut at the end of a part, where nothing looks cut off: the rest
        // is told under the list. Failing that, in the middle of a word,
        // and marked as cut.
        match line.rfind(" · ") {
            Some(at) => line.truncate(at),
            None => line.push('…'),
        }
    }
    if offer.identity(rings).is_some_and(|identity| placed.contains(&identity)) {
        line.push_str(" ✓");
    }
    line
}

/// Everything about one offer, for the line under the list: what the short
/// line had no room for.
pub fn detail(offer: &Offer, rings: &[Vec<Point2>], old: Covered, placed: &[String]) -> String {
    let here = offer.identity(rings).is_some_and(|identity| placed.contains(&identity));
    let mark = if here { " Είναι ήδη στο σχέδιο." } else { "" };
    match offer {
        Offer::Photo(photo) => {
            let what = match (photo, old, aerial::frame(rings, *photo)) {
                (Photo::Old, Covered::No, _) => "δεν υπάρχει λήψη για την περιοχή".to_string(),
                (_, _, Some(frame)) => {
                    let [across, up] = frame.size();
                    format!(
                        "{} μ./pixel, {across:.0} × {up:.0} μ. γύρω από το γεωτεμάχιο",
                        metres(frame.pixel[0])
                    )
                }
                (_, _, None) => String::new(),
            };
            let source = match photo {
                Photo::Recent => "έγχρωμη",
                Photo::Old => "ασπρόμαυρη",
            };
            format!("{} του Κτηματολογίου, {source}: {what}.{mark}", photo.title())
        }
        Offer::Diagram(diagram) => format!("Διάγραμμα απόφασης {}.{mark}", diagram.title),
    }
}

/// What there is for the parcel, in a sentence: `None` while the services
/// have not answered yet.
pub fn summary(kaek: &str, offers: Option<&Offers>) -> String {
    let Some(offers) = offers else {
        return format!("Αναζήτηση υποβάθρων για το {kaek}…");
    };
    let photos = match offers.old {
        Covered::Yes => "αεροφωτογραφία πρόσφατη και 1945–1960",
        Covered::No => "αεροφωτογραφία πρόσφατη (παλαιά δεν υπάρχει εδώ)",
        Covered::Unknown => "αεροφωτογραφία πρόσφατη (για την παλαιά η υπηρεσία δεν απάντησε)",
    };
    let diagrams = match &offers.diagrams {
        Ok(diagrams) if diagrams.is_empty() => "κανένα διάγραμμα απόφασης".to_string(),
        Ok(diagrams) if diagrams.len() == 1 => "1 διάγραμμα απόφασης".to_string(),
        Ok(diagrams) => format!("{} διαγράμματα αποφάσεων", diagrams.len()),
        Err(e) => format!("τα διαγράμματα αποφάσεων δεν διαβάστηκαν ({e})"),
    };
    format!("Για το {kaek}: {photos} · {diagrams}.")
}

/// How many tiles are fetched at a time.
const AT_ONCE: usize = 6;

/// Fetch a photograph of a parcel and place it in the drawing. `fetch`
/// answers `None` for an address the service has nothing under.
pub fn place_photo(
    host: &Host,
    photo: Photo,
    kaek: &str,
    rings: &[Vec<Point2>],
    fetch: &(dyn Fn(&str) -> Result<Option<Vec<u8>>, String> + Sync),
) {
    let Some(frame) = aerial::frame(rings, photo) else {
        host.error(&format!("My Ktima: το γεωτεμάχιο {kaek} δεν έχει περίγραμμα."));
        return;
    };
    let Some(entities) = host.drawing(draw::XDATA_APP) else {
        host.error("My Ktima: δεν υπάρχει ενεργό σχέδιο.");
        return;
    };
    let identity = aerial::identity(photo, &frame);
    if draw::background_urls(&entities).contains(&identity) {
        host.info("My Ktima: η αεροφωτογραφία αυτή είναι ήδη στο σχέδιο.");
        return;
    }

    let title = photo.title().to_lowercase();
    host.info(&format!("My Ktima: λήψη — {title}, γεωτεμάχιο {kaek}…"));
    let jpeg = match photo {
        Photo::Recent => recent(&frame, fetch),
        Photo::Old => old(host, &frame, fetch),
    };
    let jpeg = match jpeg {
        Ok(jpeg) => jpeg,
        Err(why) => {
            host.error(&format!("My Ktima: {why}"));
            return;
        }
    };
    let name = format!("aerofoto-{}-{}.jpg", photo.slug(), file_safe(kaek));
    put(host, &name, &jpeg, &frame, PHOTO_LAYER, &identity, "η αεροφωτογραφία", "Υπόβαθρο αεροφωτογραφίας");
}

/// The recent photograph over a window: the service draws it to order.
fn recent(
    frame: &Placement,
    fetch: &(dyn Fn(&str) -> Result<Option<Vec<u8>>, String> + Sync),
) -> Result<Vec<u8>, String> {
    let bytes = fetch(&aerial::recent_url(frame))?
        .ok_or_else(|| "η υπηρεσία αεροφωτογραφιών του Κτηματολογίου δεν βρέθηκε.".to_string())?;
    // A refusal comes as a page of text with a good status: only a picture
    // of the size asked for is one.
    if crate::convert::jpeg_size(&bytes) != Some(frame.pixels) {
        return Err("η υπηρεσία αεροφωτογραφιών του Κτηματολογίου δεν έδωσε εικόνα για την περιοχή.".to_string());
    }
    Ok(bytes)
}

/// The old photograph over a window: its tiles, fetched and laid side by
/// side, then seen from the national grid.
fn old(
    host: &Host,
    frame: &Placement,
    fetch: &(dyn Fn(&str) -> Result<Option<Vec<u8>>, String> + Sync),
) -> Result<Vec<u8>, String> {
    let block = aerial::block(frame, aerial::old_level(frame));
    let [wide, _] = block.pixels();
    let tile = aerial::TILE as usize;

    // Each tile: its pixels, nothing where none was photographed, or why it
    // could not be fetched.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let fetched = std::sync::Mutex::new(Vec::with_capacity(block.count()));
    std::thread::scope(|scope| {
        for _ in 0..AT_ONCE.min(block.count()) {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if index >= block.count() {
                    break;
                }
                // A tile that is there and cannot be read is a failure, not
                // a place nobody photographed.
                let answer = fetch(&aerial::old_tile_url(block.level, block.tile(index))).and_then(|bytes| {
                    bytes
                        .map(|b| {
                            crate::convert::decode_tile(&b, aerial::TILE)
                                .ok_or_else(|| "ένα τμήμα της εικόνας δεν διαβάστηκε.".to_string())
                        })
                        .transpose()
                });
                fetched.lock().unwrap_or_else(|e| e.into_inner()).push((index, answer));
            });
        }
    });
    let fetched = fetched.into_inner().unwrap_or_else(|e| e.into_inner());

    // Paper white where there is no photograph.
    let mut mosaic = vec![255u8; block.pixels().iter().map(|n| *n as usize).product::<usize>() * 3];
    let (mut there, mut failed) = (0usize, None);
    for (index, answer) in fetched {
        match answer {
            Ok(Some(pixels)) => {
                there += 1;
                let (left, top) = (index % block.tiles[0] as usize * tile, index / block.tiles[0] as usize * tile);
                for row in 0..tile {
                    let to = ((top + row) * wide as usize + left) * 3;
                    mosaic[to..to + tile * 3].copy_from_slice(&pixels[row * tile * 3..(row + 1) * tile * 3]);
                }
            }
            Ok(None) => {}
            Err(why) => failed = Some(why),
        }
    }
    if there == 0 {
        return Err(match failed {
            Some(why) => why,
            None => "δεν υπάρχει αεροφωτογραφία 1945–1960 για την περιοχή του γεωτεμαχίου.".to_string(),
        });
    }
    if let Some(why) = failed {
        host.info(&format!("My Ktima: μέρος της αεροφωτογραφίας δεν κατέβηκε και έμεινε λευκό — {why}"));
    } else if there < block.count() {
        host.info("My Ktima: η αεροφωτογραφία 1945–1960 δεν καλύπτει όλη την περιοχή· το υπόλοιπο έμεινε λευκό.");
    }
    let picture = aerial::resample(&mosaic, &block, frame);
    crate::convert::encode(&picture, frame.pixels[0], frame.pixels[1])
}

/// A code as part of a file name.
fn file_safe(text: &str) -> String {
    text.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect()
}

/// Fetch a diagram and place it in the drawing.
pub fn place(host: &Host, background: &Background, download: &dyn Fn(&str) -> Result<Vec<u8>, String>) {
    let Some(entities) = host.drawing(draw::XDATA_APP) else {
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

    put(host, &name, &bytes, &placement, LAYER, &background.url, "το διάγραμμα", "Υπόβαθρο διαγράμματος");
}

/// Keep an image beside the drawing and place it. `what` names it in a
/// sentence; `identity` tells it from the others already placed.
#[allow(clippy::too_many_arguments)]
fn put(
    host: &Host,
    name: &str,
    bytes: &[u8],
    placement: &Placement,
    layer: &str,
    identity: &str,
    what: &str,
    undo_label: &str,
) {
    let (folder, beside) = match host.document_folder() {
        Some(folder) => (folder.join(FOLDER), true),
        None => match crate::state::folder() {
            Some(folder) => (folder.join(FOLDER), false),
            None => {
                host.error("My Ktima: δεν βρέθηκε φάκελος για την αποθήκευση της εικόνας.");
                return;
            }
        },
    };
    let path = folder.join(name);
    if let Err(e) = save(&path, bytes) {
        host.error(&format!("My Ktima: η εικόνα δεν αποθηκεύτηκε στο {} ({e}).", path.display()));
        return;
    }
    // A world file beside it, for any other program the image is opened in.
    // Losing it loses nothing here.
    if path.extension().is_some_and(|e| e == "jpg") {
        let _ = std::fs::write(path.with_extension("jgw"), crate::convert::world_file(placement));
    }

    host.ensure_layer(layer);
    let entity = draw::background_entity(&path.to_string_lossy(), placement, layer, identity);
    if host.add_at_the_back(undo_label, vec![entity]) != 1 {
        host.error(&format!(
            "My Ktima: το πρόγραμμα δεν δέχτηκε την εικόνα — πιθανότατα δεν διαβάζει τη μορφή της. \
             Το αρχείο έμεινε στο {}",
            path.display()
        ));
        return;
    }
    let [across, up] = placement.size();
    host.info(&format!(
        "My Ktima: {what} τοποθετήθηκε στο επίπεδο «{layer}» ({across:.0} × {up:.0} μ.). Αρχείο: {}",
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

    fn field() -> Vec<Vec<Point2>> {
        vec![vec![[287_100.0, 4_216_400.0], [287_140.0, 4_216_400.0], [287_140.0, 4_216_460.0], [287_100.0, 4_216_460.0]]]
    }

    fn diagram(title: &str) -> Background {
        Background { title: title.to_string(), url: format!("https://example.test/{title}.tif") }
    }

    #[test]
    fn the_photographs_are_always_offered_first_and_the_diagrams_after_them() {
        let all = offers(&[diagram("a"), diagram("b")]);
        assert_eq!(all.len(), 4);
        assert_eq!(all[0], Offer::Photo(Photo::Recent));
        assert_eq!(all[1], Offer::Photo(Photo::Old));
        assert_eq!(all[3], Offer::Diagram(diagram("b")));
        assert_eq!(offers(&[]).len(), 2, "a parcel with no diagrams still has its photographs");
        // Diagrams that could not be asked for cost the diagrams, not the photographs.
        let failed = Offers { old: Covered::Yes, diagrams: Err("x".into()) };
        assert_eq!(failed.list().len(), 2);
    }

    #[test]
    fn the_list_says_what_there_is_for_the_parcel_and_what_is_already_placed() {
        let long = "483Δ/1993 · 1:500 · RMS 0.62 μ. · Τροποποίηση σχεδίου πόλεως Πύργου Ν. Ηλείας";
        let found = Offers { old: Covered::No, diagrams: Ok(vec![diagram(long)]) };
        let all = found.list();
        let lines: Vec<String> =
            all.iter().enumerate().map(|(i, offer)| line(i + 1, offer, &field(), found.old, &[])).collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "1. Αεροφωτογραφία πρόσφατης λήψης");
        assert_eq!(lines[1], "2. Αεροφωτογραφία 1945–1960 · δεν υπάρχει εδώ");
        // A long title is cut at the end of a part, to fit one row.
        assert_eq!(lines[2], "3. ΦΕΚ 483Δ/1993 · 1:500 · RMS 0.62 μ.");
        assert!(lines.iter().all(|l| l.chars().count() <= LINE + 3), "{lines:?}");
        assert_eq!(line(2, &Offer::Photo(Photo::Old), &field(), Covered::Yes, &[]), "2. Αεροφωτογραφία 1945–1960");

        // What the row has no room for is told under the list.
        assert_eq!(
            detail(&all[0], &field(), found.old, &[]),
            "Αεροφωτογραφία πρόσφατης λήψης του Κτηματολογίου, έγχρωμη: 0,25 μ./pixel, 100 × 120 μ. γύρω από το γεωτεμάχιο."
        );
        assert!(detail(&all[1], &field(), found.old, &[]).contains("δεν υπάρχει λήψη για την περιοχή"));
        assert!(detail(&all[1], &field(), Covered::Yes, &[]).contains("ασπρόμαυρη: 1 μ./pixel"));
        assert_eq!(detail(&all[2], &field(), found.old, &[]), format!("Διάγραμμα απόφασης {long}."));

        // An image of the drawing is told by its window or its address.
        let recent = aerial::identity(Photo::Recent, &aerial::frame(&field(), Photo::Recent).unwrap());
        let placed = [recent, format!("https://example.test/{long}.tif")];
        assert!(line(1, &all[0], &field(), found.old, &placed).ends_with(" ✓"));
        assert!(!line(2, &all[1], &field(), found.old, &placed).contains('✓'));
        assert!(line(3, &all[2], &field(), found.old, &placed).ends_with("μ. ✓"));
        // A title with no part to cut at is cut where the row ends, and says so.
        let endless = Offer::Diagram(diagram(&"Α".repeat(80)));
        let cut = line(4, &endless, &field(), found.old, &[]);
        assert!(cut.ends_with('…') && cut.chars().count() == LINE + 1, "{cut}");
        assert!(detail(&all[0], &field(), found.old, &placed).ends_with("Είναι ήδη στο σχέδιο."));
    }

    #[test]
    fn what_there_is_is_summed_up_in_a_sentence() {
        assert_eq!(summary("060690203004", None), "Αναζήτηση υποβάθρων για το 060690203004…");
        let found = Offers { old: Covered::Yes, diagrams: Ok(vec![diagram("a"), diagram("b")]) };
        assert_eq!(
            summary("060690203004", Some(&found)),
            "Για το 060690203004: αεροφωτογραφία πρόσφατη και 1945–1960 · 2 διαγράμματα αποφάσεων."
        );
        let none = Offers { old: Covered::No, diagrams: Ok(Vec::new()) };
        assert!(summary("x", Some(&none)).contains("παλαιά δεν υπάρχει εδώ"));
        assert!(summary("x", Some(&none)).contains("κανένα διάγραμμα απόφασης"));
        let failed = Offers { old: Covered::Unknown, diagrams: Err("HTTP 500".into()) };
        assert!(summary("x", Some(&failed)).contains("δεν διαβάστηκαν (HTTP 500)"));
    }

    #[test]
    fn lengths_are_written_with_a_comma_and_no_idle_zeros() {
        assert_eq!(metres(0.25), "0,25");
        assert_eq!(metres(1.0), "1");
        assert_eq!(metres(2.5), "2,5");
    }

    #[test]
    fn a_refusal_in_place_of_the_recent_photograph_is_not_taken_for_one() {
        let frame = aerial::frame(&field(), Photo::Recent).unwrap();
        let page = |_: &str| Ok(Some(b"<ServiceExceptionReport/>".to_vec()));
        assert!(recent(&frame, &page).is_err());
        let nothing = |_: &str| Ok(None);
        assert!(recent(&frame, &nothing).is_err());
        // A picture, but not the one asked for.
        let small = crate::convert::encode(&[90u8; 8 * 8 * 3], 8, 8).unwrap();
        let wrong = move |_: &str| Ok(Some(small.clone()));
        assert!(recent(&frame, &wrong).is_err());
        let right = crate::convert::encode(
            &vec![90u8; (frame.pixels[0] * frame.pixels[1] * 3) as usize],
            frame.pixels[0],
            frame.pixels[1],
        )
        .unwrap();
        let good = move |_: &str| Ok(Some(right.clone()));
        assert!(recent(&frame, &good).is_ok());
    }

    #[test]
    fn a_parcel_code_makes_a_plain_file_name() {
        assert_eq!(file_safe("06069ΕΚ00012"), "06069ΕΚ00012");
        assert_eq!(file_safe("../x"), "___x");
    }
}
