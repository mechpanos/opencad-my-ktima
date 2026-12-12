//! The planning rules of a parcel: what may be built on it and by which
//! decisions. The answer is written into the side panel, as a table.

use ktima_engine::geom;
use ktima_engine::planning::{self, Decision, Hit, Source};

use crate::draw;
use crate::host::Host;

/// Something to open in the browser: an issue of the Gazette, a diagram.
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub title: String,
    pub url: String,
}

/// A decision's diagram, fitted to the national grid: an image to lay
/// under the drawing.
#[derive(Debug, Clone, PartialEq)]
pub struct Background {
    pub title: String,
    pub url: String,
}

/// What was found for one parcel.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Found {
    pub kaek: String,
    /// One line about the whole: how much was found, what did not answer.
    pub summary: String,
    /// The table: what a rule is called, and what it says.
    pub rows: Vec<Vec<String>>,
    pub documents: Vec<Document>,
    pub backgrounds: Vec<Background>,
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
        "My Ktima: {} — {}. Τα αποτελέσματα είναι στη λίστα, στον πίνακα «Πολεοδομικά στοιχεία».",
        parcel.kaek,
        match (rules.len(), documents.len()) {
            (0, 0) => "δεν βρέθηκαν πολεοδομικά στοιχεία".to_string(),
            (rules, documents) => format!("{rules} πολεοδομικές ρυθμίσεις, {documents} έγγραφα"),
        }
    ));

    let mut summary = match (rules.len(), documents.len()) {
        (0, 0) => "δεν βρέθηκαν ψηφιοποιημένα πολεοδομικά στοιχεία".to_string(),
        (rules, documents) => format!("{rules} ρυθμίσεις, {documents} έγγραφα"),
    };
    if !failed.is_empty() {
        summary.push_str(&format!(" · δεν απάντησε: {}", failed.join(", ")));
    }
    crate::panel::show_plan(
        host,
        Found {
            kaek: parcel.kaek.clone(),
            summary,
            rows: rows(&rules),
            documents,
            backgrounds: backgrounds(&hits),
        },
    );
}

/// The table: for each rule a line naming it and the issue that set it,
/// then a line for each thing it says.
fn rows(rules: &[&Hit]) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    for hit in rules {
        let issue = hit
            .decision
            .as_ref()
            .map(|d| format!("ΦΕΚ {}", d.issue))
            .unwrap_or_default();
        out.push(vec![hit.layer.clone(), issue]);
        for (name, value) in &hit.values {
            out.push(vec![format!("- {name}"), value.clone()]);
        }
    }
    out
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

/// The diagrams among some hits that can be laid under a drawing, the most
/// detailed first.
pub fn backgrounds(hits: &[Hit]) -> Vec<Background> {
    let mut found: Vec<(u64, Background)> = Vec::new();
    for hit in hits.iter().filter(|h| h.source == Source::Diagrams) {
        let value = |key: &str| hit.values.iter().find(|(k, _)| k.contains(key)).map(|(_, v)| v.as_str());
        let Some((_, url)) = hit.files.iter().find(|(name, _)| name.contains("Γεωαναφ")) else {
            continue;
        };
        if found.iter().any(|(_, b)| &b.url == url) {
            continue;
        }
        let scale: u64 = value("Κλίμακα").and_then(|s| s.trim().parse().ok()).unwrap_or(0);
        let mut title = hit.decision.as_ref().map(|d| d.issue.clone()).unwrap_or_default();
        if scale > 0 {
            title.push_str(&format!(" · 1:{scale}"));
        }
        if let Some(rms) = value("RMS") {
            title.push_str(&format!(" · RMS {rms} μ."));
        }
        if let Some(subject) = hit.decision.as_ref().map(|d| d.subject.as_str()).filter(|s| !s.is_empty()) {
            title.push_str(&format!(" · {subject}"));
        }
        // A diagram of unknown scale goes last.
        found.push((if scale == 0 { u64::MAX } else { scale }, Background { title: shorten(&title, 100), url: url.clone() }));
    }
    found.sort_by_key(|(scale, _)| *scale);
    found.into_iter().map(|(_, b)| b).collect()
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

    #[test]
    fn the_table_names_each_rule_with_its_issue_and_lists_what_it_says() {
        let ratio = hit(Source::TownPlans, "Συντελεστής Δόμησης", &[("Τιμή Σ.Δ", "2")], "769Δ/2003", &[]);
        let limit = hit(Source::TownPlans, "Καθορισμένο Όριο Οικισμού", &[], "63Α/1940", &[]);
        assert_eq!(
            rows(&[&ratio, &limit]),
            [
                vec!["Συντελεστής Δόμησης".to_string(), "ΦΕΚ 769Δ/2003".to_string()],
                vec!["- Τιμή Σ.Δ".to_string(), "2".to_string()],
                vec!["Καθορισμένο Όριο Οικισμού".to_string(), "ΦΕΚ 63Α/1940".to_string()],
            ]
        );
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
    fn the_diagrams_to_lay_under_a_drawing_come_most_detailed_first() {
        let diagram = |issue: &str, scale: &str, file: &str| {
            hit(
                Source::Diagrams,
                "Περιγράμματα Διαγραμμάτων",
                &[("Κλίμακα", scale), ("RMS Γεωαναφ ΕΓΣΑ87 (m)", "0.29")],
                issue,
                &[("Γεωαναφ. Διαγρ. (ΕΓΣΑ87)", file), ("Πρωτότυπο Διάγραμμα", "https://example.test/raw.tif")],
            )
        };
        let hits = [
            diagram("598Δ/1988", "5000", "https://example.test/b.tif"),
            diagram("769Δ/2003", "1000", "https://example.test/a.tif"),
            diagram("769Δ/2003", "1000", "https://example.test/a.tif"),
            hit(Source::TownPlans, "Κάλυψη", &[], "769Δ/2003", &[("Γεωαναφ. Διαγρ. (ΕΓΣΑ87)", "https://example.test/c.tif")]),
        ];
        let found = backgrounds(&hits);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].url, "https://example.test/a.tif");
        assert!(found[0].title.starts_with("769Δ/2003 · 1:1000 · RMS 0.29 μ."), "{}", found[0].title);
        assert_eq!(found[1].url, "https://example.test/b.tif");
    }

    #[test]
    fn a_long_line_is_cut_with_an_ellipsis_on_a_character_boundary() {
        assert_eq!(shorten("Πύργος", 10), "Πύργος");
        assert_eq!(shorten("Πολεοδομική", 5), "Πολε…");
    }
}
