//! A lookup from start to finish: ask the cadastre, then draw what it said.

use std::collections::HashSet;

use ocs_plugin_api::host::PluginRequestSender;

use ktima_engine::geom::Point2;
use ktima_engine::service::{self, Parcel};

use crate::draw;
use crate::host::Host;
use crate::state::Settings;

/// What the user asked for.
pub enum Job {
    /// Parcels by code. The codes are already normalised.
    Codes(Vec<String>),
    /// The parcel under a point.
    Point(Point2),
    /// Every parcel touching a box.
    Window(Point2, Point2),
}

/// Where a job was started from.
#[derive(Clone, Copy, PartialEq)]
pub enum From {
    /// A command typed or clicked: `dispatch`.
    Dispatch,
    /// The last pick of an interactive command.
    Pick,
}

/// Run a job on its own thread and return at once.
pub fn spawn(sender: Box<dyn PluginRequestSender>, job: Job, from: From) {
    let settings = crate::state::settings().clone();
    std::thread::spawn(move || {
        let host = Host::new(sender);
        // Until a pick's callback has returned, the host answers this
        // plugin's requests with a stand-in that has no drawing behind it.
        // Give the callback time to return before the first request.
        if from == From::Pick {
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        run(&host, job, &settings, &crate::http::get);
        crate::panel::schedule();
    });
}

/// Check parcels against the zone layers on a thread of its own. `codes`
/// of `None` is every parcel of the drawing.
pub fn spawn_zones(sender: Box<dyn PluginRequestSender>, codes: Option<Vec<String>>) {
    std::thread::spawn(move || {
        let host = Host::new(sender);
        crate::overlay::run(&host, codes, &crate::http::get);
    });
}

/// Look up a parcel's planning rules on a thread of its own and show them.
/// `code` of `None` is the drawing's only parcel.
pub fn spawn_plan(sender: Box<dyn PluginRequestSender>, code: Option<String>) {
    std::thread::spawn(move || {
        let host = Host::new(sender);
        crate::plan::run(&host, code, &crate::http::get);
    });
}

/// Run a job here and now, on a thread that is already the job's own.
pub fn run_on(host: &Host, job: Job) {
    let settings = crate::state::settings().clone();
    run(host, job, &settings, &crate::http::get);
    crate::panel::schedule();
}

/// What a lookup found, before anything is drawn.
struct Found {
    parcels: Vec<Parcel>,
    /// Sentences for the user about what was *not* found, and why.
    notes: Vec<String>,
    /// A failure that ended the lookup early.
    error: Option<String>,
}

fn run(host: &Host, job: Job, settings: &Settings, get: &dyn Fn(&str) -> Result<String, String>) {
    // Read the drawing first: it is quick, and without a drawing there is no
    // point in asking the cadastre anything.
    let tagged = host.drawing(draw::XDATA_APP);
    let Some(tagged) = tagged else {
        host.error("My Ktima: δεν υπάρχει ενεργό σχέδιο.");
        return;
    };
    let mut drawn: HashSet<String> = tagged.iter().filter_map(draw::parcel_code).collect();

    host.info("My Ktima: αναζήτηση στο Κτηματολόγιο…");
    let found = lookup(&job, settings, get);
    for note in &found.notes {
        host.info(note);
    }

    let mut entities = Vec::new();
    let mut placed: Vec<&Parcel> = Vec::new();
    let mut skipped = 0usize;
    let today = draw::today();
    for parcel in &found.parcels {
        // A window brings in parcels that an earlier lookup already drew, and
        // two lookups of the same code should not stack two outlines.
        if !parcel.kaek.is_empty() && !drawn.insert(parcel.kaek.clone()) {
            skipped += 1;
            continue;
        }
        entities.extend(draw::parcel_entities(
            parcel,
            &settings.layer,
            settings.label,
            settings.text_height,
            &today,
        ));
        placed.push(parcel);
    }

    if !entities.is_empty() {
        host.ensure_layer(&settings.layer);
        let expected = entities.len();
        let added = host.add("Γεωτεμάχια Κτηματολογίου", entities);
        if added != expected {
            host.error(&format!(
                "My Ktima: το σχέδιο δέχτηκε {added} από {expected} αντικείμενα."
            ));
        }
    }

    // A lookup of one parcel — by its code, or under a point — says which
    // parcel the user is on now, whether it was drawn just now or before.
    if let [only] = found.parcels.as_slice() {
        if !only.kaek.is_empty() {
            crate::panel::move_to(&only.kaek);
        }
    }

    // A lookup that failed outright has nothing to summarise.
    if found.error.is_none() || !placed.is_empty() || skipped > 0 {
        host.info(&summary(&placed, skipped, &settings.layer));
    }
    if let Some(error) = &found.error {
        host.error(&format!("My Ktima: {error}"));
    }
}

fn lookup(job: &Job, settings: &Settings, get: &dyn Fn(&str) -> Result<String, String>) -> Found {
    let mut found = Found {
        parcels: Vec::new(),
        notes: Vec::new(),
        error: None,
    };
    let ask = |url: String| -> Result<service::Page, String> {
        service::parse(&get(&url)?).map_err(|e| e.to_string())
    };
    let endpoint = settings.endpoint.as_str();

    match job {
        Job::Codes(codes) => {
            for code in codes {
                match ask(service::by_kaek(endpoint, code)) {
                    Ok(page) if page.parcels.is_empty() => found.notes.push(format!(
                        "My Ktima: το ΚΑΕΚ {code} δεν βρέθηκε στη βάση του Κτηματολογίου."
                    )),
                    Ok(page) => found.parcels.extend(page.parcels),
                    Err(e) => {
                        // The service is down or changed; the remaining codes
                        // would fail the same way.
                        found.error = Some(e);
                        break;
                    }
                }
            }
        }
        Job::Point(p) => {
            if !service::plausible_egsa87(p[0], p[1]) {
                found.error = Some(not_egsa87(*p));
                return found;
            }
            match ask(service::by_point(endpoint, p[0], p[1])) {
                Ok(page) if page.parcels.is_empty() => found.notes.push(format!(
                    "My Ktima: δεν υπάρχει καταχωρισμένο γεωτεμάχιο στο σημείο {:.2}, {:.2}.",
                    p[0], p[1]
                )),
                Ok(page) => found.parcels.extend(page.parcels),
                Err(e) => found.error = Some(e),
            }
        }
        Job::Window(a, b) => {
            for p in [a, b] {
                if !service::plausible_egsa87(p[0], p[1]) {
                    found.error = Some(not_egsa87(*p));
                    return found;
                }
            }
            loop {
                match ask(service::by_window(endpoint, *a, *b, found.parcels.len())) {
                    Ok(page) => {
                        let got = page.parcels.len();
                        found.parcels.extend(page.parcels);
                        if found.parcels.len() >= settings.max_parcels {
                            if page.more || found.parcels.len() > settings.max_parcels {
                                found.parcels.truncate(settings.max_parcels);
                                found.notes.push(format!(
                                    "My Ktima: το παράθυρο έχει περισσότερα γεωτεμάχια από το όριο των {}· \
                                     σχεδιάστηκαν τα πρώτα. Μικρύνετε το παράθυρο ή αλλάξτε το όριο με KTM_SET MAX.",
                                    settings.max_parcels
                                ));
                            }
                            break;
                        }
                        if !page.more || got == 0 {
                            break;
                        }
                    }
                    Err(e) => {
                        found.error = Some(e);
                        break;
                    }
                }
            }
            if found.parcels.is_empty() && found.error.is_none() {
                found
                    .notes
                    .push("My Ktima: δεν υπάρχουν καταχωρισμένα γεωτεμάχια στο παράθυρο.".into());
            }
        }
    }
    found
}

fn not_egsa87(p: Point2) -> String {
    format!(
        "το σημείο {:.2}, {:.2} δεν είναι συντεταγμένες ΕΓΣΑ87 μέσα στην Ελλάδα. \
         Το Κτηματολόγιο ρωτιέται σε ΕΓΣΑ87, άρα το σχέδιο πρέπει να είναι σε αυτό το σύστημα.",
        p[0], p[1]
    )
}

fn summary(placed: &[&Parcel], skipped: usize, layer: &str) -> String {
    let already = match skipped {
        0 => String::new(),
        1 => " 1 υπήρχε ήδη στο σχέδιο.".to_string(),
        n => format!(" {n} υπήρχαν ήδη στο σχέδιο."),
    };
    match placed {
        [] if skipped == 0 => "My Ktima: δεν σχεδιάστηκε κανένα γεωτεμάχιο.".to_string(),
        [] => format!("My Ktima: δεν σχεδιάστηκε κανένα νέο γεωτεμάχιο.{already}"),
        [one] => {
            let area = one
                .area
                .map(|a| format!(", {} (ενδεικτικό)", draw::area_text(a)))
                .unwrap_or_default();
            format!(
                "My Ktima: ΚΑΕΚ {}{area} — στο επίπεδο «{layer}».{already}",
                one.kaek
            )
        }
        many => format!(
            "My Ktima: σχεδιάστηκαν {} γεωτεμάχια στο επίπεδο «{layer}».{already}",
            many.len()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feature(kaek: &str, x: f64) -> String {
        format!(
            r#"{{"attributes":{{"KAEK":"{kaek}","AREA":100.0,"PERIMETER":40.0}},
               "geometry":{{"rings":[[[{x},4200000],[{x1},4200000],[{x1},4200010],[{x},4200010],[{x},4200000]]]}}}}"#,
            x1 = x + 10.0
        )
    }

    fn answer(features: &[String], more: bool) -> String {
        format!(
            r#"{{"exceededTransferLimit":{more},"features":[{}]}}"#,
            features.join(",")
        )
    }

    fn settings(max: usize) -> Settings {
        Settings {
            max_parcels: max,
            ..Settings::default()
        }
    }

    #[test]
    fn a_code_the_cadastre_does_not_know_is_reported_and_the_rest_still_drawn() {
        let get = |url: &str| -> Result<String, String> {
            Ok(if url.contains("111111111111") {
                answer(&[], false)
            } else {
                answer(&[feature("222222222222", 300_000.0)], false)
            })
        };
        let job = Job::Codes(vec!["111111111111".into(), "222222222222".into()]);
        let found = lookup(&job, &settings(10), &get);
        assert_eq!(found.parcels.len(), 1);
        assert_eq!(found.notes.len(), 1);
        assert!(found.notes[0].contains("111111111111"));
        assert!(found.error.is_none());
    }

    #[test]
    fn a_service_failure_stops_a_list_of_codes_and_keeps_what_was_found() {
        let calls = std::cell::Cell::new(0);
        let get = |_: &str| -> Result<String, String> {
            calls.set(calls.get() + 1);
            match calls.get() {
                1 => Ok(answer(&[feature("111111111111", 300_000.0)], false)),
                _ => Ok(r#"{"error":{"code":499,"message":"Token Required"}}"#.to_string()),
            }
        };
        let job = Job::Codes(vec!["1".into(), "2".into(), "3".into()]);
        let found = lookup(&job, &settings(10), &get);
        assert_eq!(calls.get(), 2);
        assert_eq!(found.parcels.len(), 1);
        assert!(found.error.unwrap().contains("δημόσια"));
    }

    #[test]
    fn a_point_outside_the_national_grid_is_never_sent() {
        let get = |_: &str| -> Result<String, String> { panic!("must not ask") };
        let found = lookup(&Job::Point([12.0, 34.0]), &settings(10), &get);
        assert!(found.error.unwrap().contains("ΕΓΣΑ87"));
    }

    #[test]
    fn a_window_follows_the_pages_until_the_service_has_no_more() {
        let urls = std::cell::RefCell::new(Vec::new());
        let get = |url: &str| -> Result<String, String> {
            urls.borrow_mut().push(url.to_string());
            Ok(match urls.borrow().len() {
                1 => answer(&[feature("1", 300_000.0), feature("2", 300_020.0)], true),
                _ => answer(&[feature("3", 300_040.0)], false),
            })
        };
        let job = Job::Window([300_000.0, 4_200_000.0], [300_100.0, 4_200_100.0]);
        let found = lookup(&job, &settings(10), &get);
        assert_eq!(found.parcels.len(), 3);
        assert!(found.notes.is_empty());
        assert!(urls.borrow()[0].contains("resultOffset=0&"));
        assert!(urls.borrow()[1].contains("resultOffset=2&"));
    }

    #[test]
    fn a_window_stops_at_the_limit_and_says_so() {
        let get = |_: &str| -> Result<String, String> {
            Ok(answer(&[feature("1", 300_000.0), feature("2", 300_020.0)], true))
        };
        let job = Job::Window([300_000.0, 4_200_000.0], [300_100.0, 4_200_100.0]);
        let found = lookup(&job, &settings(3), &get);
        assert_eq!(found.parcels.len(), 3);
        assert!(found.notes[0].contains("όριο των 3"));
    }

    #[test]
    fn the_summary_names_a_single_parcel_and_counts_several() {
        let p = Parcel {
            kaek: "060690203004".into(),
            area: Some(618_721.12),
            perimeter: None,
            rings: Vec::new(),
        };
        let one = summary(&[&p], 0, "ΚΤΗΜΑΤΟΛΟΓΙΟ");
        assert!(one.contains("060690203004") && one.contains("618.721 τ.μ."), "{one}");
        assert!(summary(&[&p, &p], 1, "L").contains("2 γεωτεμάχια"));
        assert!(summary(&[], 2, "L").contains("2 υπήρχαν ήδη"));
        assert!(summary(&[], 0, "L").contains("κανένα"));
    }
}
