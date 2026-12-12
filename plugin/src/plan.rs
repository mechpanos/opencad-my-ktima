//! The planning rules of a parcel, in a window: what may be built on it and
//! by which decisions.

use ocs_plugin_api::dialog::{DialogControl, DialogDef, DialogResponse, DialogValue, TextStyle};

use ktima_engine::geom::{self, Point2};
use ktima_engine::planning::{self, Decision, Hit, Source};

use crate::draw;
use crate::host::Host;

/// The pick-list of documents in the window.
const OPEN: &str = "ktm_open";

/// Something the window offers to open in the browser.
#[derive(Debug, Clone, PartialEq)]
struct Document {
    title: String,
    url: String,
}

/// Look up the planning rules at a parcel and show them. `code` of `None`
/// is the drawing's only parcel.
pub fn run(host: &Host, code: Option<String>, get: &dyn Fn(&str) -> Result<String, String>) {
    let Some(entities) = host.tagged_entities(draw::XDATA_APP) else {
        host.error("My Ktima: δεν υπάρχει ενεργό σχέδιο.");
        return;
    };
    let parcels = draw::drawn(&entities);
    let parcel = match &code {
        Some(code) => parcels.iter().find(|p| &p.kaek == code),
        None if parcels.len() == 1 => parcels.first(),
        None => None,
    };
    let Some(parcel) = parcel else {
        host.error(&match (&code, parcels.len()) {
            (Some(code), _) => format!(
                "My Ktima: το γεωτεμάχιο {code} δεν είναι στο σχέδιο. Φέρτε το πρώτα με KTM_KAEK."
            ),
            (None, 0) => "My Ktima: το σχέδιο δεν έχει γεωτεμάχια. Φέρτε πρώτα ένα με ΚΑΕΚ, σημείο ή παράθυρο."
                .to_string(),
            (None, n) => format!(
                "My Ktima: το σχέδιο έχει {n} γεωτεμάχια. Δώστε ποιο: KTM_PLAN ΚΑΕΚ, \
                 ή διαλέξτε το στη λίστα και πατήστε «Πολεοδομικά»."
            ),
        });
        return;
    };
    let Some(at) = geom::label_point(&parcel.rings) else {
        host.error(&format!("My Ktima: το γεωτεμάχιο {} δεν έχει περίγραμμα.", parcel.kaek));
        return;
    };

    host.info("My Ktima: αναζήτηση πολεοδομικών στοιχείων στο ΤΕΕ…");
    let mut hits: Vec<Hit> = Vec::new();
    let mut failed: Vec<String> = Vec::new();
    for source in Source::ALL {
        match get(&planning::url(source, at))
            .and_then(|body| planning::parse(source, &body).map_err(|e| e.to_string()))
        {
            Ok(found) => hits.extend(found),
            Err(e) => {
                host.error(&format!("My Ktima: {} — {e}", source.name()));
                failed.push(source.name().to_string());
            }
        }
    }
    let rules: Vec<&Hit> = hits.iter().filter(|h| h.source != Source::Diagrams).collect();
    let documents = documents(&hits);
    host.info(&format!(
        "My Ktima: {} — {}.",
        parcel.kaek,
        match (rules.len(), documents.len()) {
            (0, 0) => "δεν βρέθηκαν πολεοδομικά στοιχεία".to_string(),
            (rules, documents) => format!("{rules} πολεοδομικές ρυθμίσεις, {documents} έγγραφα"),
        }
    ));

    // The window stays up for as long as the user keeps opening documents
    // from it.
    loop {
        let DialogResponse::Submitted(values) = host.show_dialog(window(&parcel.kaek, at, &rules, &documents, &failed))
        else {
            return;
        };
        let Some(DialogValue::Choice { index, .. }) = values.get(OPEN) else {
            return;
        };
        let Some(document) = documents.get(*index) else {
            return;
        };
        match crate::panel::open(&document.url) {
            Ok(()) => host.info(&format!("My Ktima: {} — {}", document.title, document.url)),
            Err(e) => host.error(&format!(
                "My Ktima: ο browser δεν άνοιξε ({e}). Η διεύθυνση: {}",
                document.url
            )),
        }
    }
}

/// What there is to open: the issue of the Gazette behind each decision,
/// then the diagrams that go with them.
fn documents(hits: &[Hit]) -> Vec<Document> {
    let mut out: Vec<Document> = planning::decisions(hits)
        .into_iter()
        .filter(|d| !d.url.is_empty())
        .map(|d| Document {
            title: format!("ΦΕΚ {}", decision_words(&d)),
            url: d.url,
        })
        .collect();
    for hit in hits.iter().filter(|h| h.source == Source::Diagrams) {
        let value = |key: &str| hit.values.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
        let issue = hit.decision.as_ref().map(|d| d.issue.as_str()).unwrap_or("");
        let scale = value("Κλίμακα").map(|s| format!(", κλ. 1:{s}")).unwrap_or_default();
        for (name, url) in &hit.files {
            // The diagram fitted to the national grid is an image to put
            // under a drawing, not one to read in a browser.
            if name.contains("Γεωαναφ") {
                continue;
            }
            let document = Document {
                title: format!("{name} {issue}{scale}"),
                url: url.clone(),
            };
            if !out.contains(&document) {
                out.push(document);
            }
        }
    }
    out
}

/// A decision in one line: its issue, what kind of act it is, what about.
fn decision_words(decision: &Decision) -> String {
    let mut words = decision.issue.clone();
    for part in [&decision.kind, &decision.subject] {
        if !part.is_empty() {
            words.push_str(" · ");
            words.push_str(part);
        }
    }
    shorten(&words, 110)
}

/// At most `most` characters, ending in an ellipsis when cut.
fn shorten(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(most - 1).collect();
    cut.push('…');
    cut
}

/// The window.
fn window(kaek: &str, at: Point2, rules: &[&Hit], documents: &[Document], failed: &[String]) -> DialogDef {
    let styled = |text: String, style| DialogControl::StyledText {
        text,
        style,
        align_h: None,
    };
    let mut dialog = DialogDef::new(format!("Πολεοδομικά στοιχεία — {kaek}"))
        .width(640.0)
        .with_control(styled(
            format!(
                "Ό,τι ισχύει στο σημείο {:.2}, {:.2} — ένα σημείο μέσα στο γεωτεμάχιο. Ένα γεωτεμάχιο \
                 που το τέμνει όριο ζώνης μπορεί να υπάγεται και σε άλλες ρυθμίσεις.",
                at[0], at[1]
            ),
            TextStyle::Muted,
        ));
    for name in failed {
        dialog = dialog.with_control(styled(
            format!("Η υπηρεσία «{name}» δεν απάντησε· τα παρακάτω δεν την περιλαμβάνουν."),
            TextStyle::Warning,
        ));
    }
    if rules.is_empty() {
        dialog = dialog.with_control(styled(
            "Δεν βρέθηκαν ψηφιοποιημένες πολεοδομικές ρυθμίσεις στο σημείο αυτό. Η περιοχή μπορεί να \
             είναι εκτός σχεδίου ή να μην έχει ακόμη καταχωριστεί στην υπηρεσία του ΤΕΕ."
                .to_string(),
            TextStyle::Normal,
        ));
    }
    for hit in rules {
        dialog = dialog.with_control(styled(hit.layer.clone(), TextStyle::Strong));
        if !hit.values.is_empty() {
            let lines: Vec<String> = hit.values.iter().map(|(k, v)| format!("{k}: {v}")).collect();
            dialog = dialog.with_control(styled(lines.join("\n"), TextStyle::Normal));
        }
        if let Some(decision) = &hit.decision {
            dialog = dialog.with_control(styled(format!("ΦΕΚ {}", decision_words(decision)), TextStyle::Muted));
        }
    }
    if documents.is_empty() {
        return dialog.submit_label("Κλείσιμο").cancel_label("");
    }
    dialog
        .with_control(styled("Έγγραφα".to_string(), TextStyle::Heading))
        .with_control(DialogControl::Choice {
            id: OPEN.to_string(),
            label: "Έγγραφο".to_string(),
            options: documents.iter().map(|d| shorten(&d.title, 90)).collect(),
            default_index: 0,
        })
        .with_control(styled(
            "Τα στοιχεία προέρχονται από την υπηρεσία χαρτών του ΤΕΕ και είναι ενδεικτικά· \
             ισχύει το κείμενο του ΦΕΚ και η βεβαίωση της Υπηρεσίας Δόμησης."
                .to_string(),
            TextStyle::Muted,
        ))
        .submit_label("Άνοιγμα εγγράφου")
        .cancel_label("Κλείσιμο")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(source: Source, layer: &str, values: &[(&str, &str)], issue: &str, files: &[(&str, &str)]) -> Hit {
        Hit {
            source,
            layer: layer.into(),
            values: values.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            decision: Some(Decision {
                issue: issue.into(),
                kind: "ΑΠΟΦΑΣΗ ΝΟΜΑΡΧΗ".into(),
                subject: "Έγκριση Πολεοδομικής μελέτης".into(),
                url: format!("https://example.test/{}.pdf", issue.len()),
            }),
            files: files.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        }
    }

    fn texts(dialog: &DialogDef) -> Vec<String> {
        dialog
            .rows
            .iter()
            .flat_map(|row| &row.controls)
            .filter_map(|c| match c {
                DialogControl::StyledText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_window_lists_each_rule_with_its_values_and_its_decision() {
        let rule = hit(Source::TownPlans, "Συντελεστής Δόμησης", &[("Τιμή Σ.Δ", "2")], "769Δ/2003", &[]);
        let documents = documents(std::slice::from_ref(&rule));
        let dialog = window("060690203004", [1.0, 2.0], &[&rule], &documents, &[]);
        let texts = texts(&dialog);
        assert!(texts.contains(&"Συντελεστής Δόμησης".to_string()));
        assert!(texts.contains(&"Τιμή Σ.Δ: 2".to_string()));
        assert!(texts.iter().any(|t| t.starts_with("ΦΕΚ 769Δ/2003 · ΑΠΟΦΑΣΗ ΝΟΜΑΡΧΗ")));
        assert_eq!(dialog.submit_label, "Άνοιγμα εγγράφου");
        assert_eq!(dialog.cancel_label, "Κλείσιμο");
    }

    #[test]
    fn a_point_with_no_rules_says_so_and_has_nothing_to_open() {
        let dialog = window("060690203004", [1.0, 2.0], &[], &[], &["πολεοδομική πληροφορία".to_string()]);
        let texts = texts(&dialog);
        assert!(texts.iter().any(|t| t.starts_with("Δεν βρέθηκαν ψηφιοποιημένες")));
        assert!(texts.iter().any(|t| t.contains("«πολεοδομική πληροφορία» δεν απάντησε")));
        assert_eq!(dialog.submit_label, "Κλείσιμο");
        assert!(dialog.cancel_label.is_empty());
    }

    #[test]
    fn the_documents_are_each_issue_once_then_the_diagrams() {
        let hits = [
            hit(Source::TownPlans, "Συντελεστής Δόμησης", &[("Τιμή Σ.Δ", "2")], "769Δ/2003", &[]),
            hit(Source::TownPlans, "Κάλυψη", &[], "769Δ/2003", &[]),
            hit(
                Source::Diagrams,
                "Περιγράμματα Διαγραμμάτων",
                &[("Κλίμακα", "1000")],
                "769Δ/2003",
                &[
                    ("Γεωαναφ. Διαγρ. (ΕΓΣΑ87)", "https://example.test/egsa.jpg"),
                    ("Πρωτότυπο Διάγραμμα", "https://example.test/raw.jpg"),
                ],
            ),
        ];
        let documents = documents(&hits);
        assert_eq!(documents.len(), 2);
        assert!(documents[0].title.starts_with("ΦΕΚ 769Δ/2003"));
        assert_eq!(documents[1].title, "Πρωτότυπο Διάγραμμα 769Δ/2003, κλ. 1:1000");
        assert_eq!(documents[1].url, "https://example.test/raw.jpg");
    }

    #[test]
    fn a_long_line_is_cut_with_an_ellipsis_on_a_character_boundary() {
        assert_eq!(shorten("Πύργος", 10), "Πύργος");
        assert_eq!(shorten("Πολεοδομική", 5), "Πολε…");
    }
}
