//! Command routing.
//!
//! | Command | Does |
//! |---|---|
//! | `KTM_KAEK [codes]` | draws the parcels with these codes; asks when none is given |
//! | `KTM_POINT [x,y]` | draws the parcel under a point |
//! | `KTM_WINDOW [x,y x,y]` | draws every parcel touching a window |
//! | `KTM_ZONES [codes]` | checks parcels against the forest map, Natura and archaeological zones, and draws the zones found |
//! | `KTM_PLAN [code]` | shows the planning rules at a parcel: land use, building terms, decisions |
//! | `KTM_BG [code] [number]` | lays an aerial photograph or a decision's georeferenced diagram under the drawing |
//! | `KTM_PANEL` | shows the list of the drawing's parcels |
//! | `KTM_SET [key value]` | changes a setting; opens the settings dialog when bare |
//! | `KTM_INFO` | lists the commands and the current settings |
//! | `KTM_HELP` | opens the help window |

use ocs_plugin_api::dialog::{DialogControl, DialogDef, DialogValue};
use ocs_plugin_api::host::{Handle, HostApi};

use ktima_engine::{kaek, service};

use crate::pick::{Kind, Picker};
use crate::state::{self, Settings};
use crate::work::{self, Job};

/// What the right-click menu of a parcel offers, as the host reads it: an
/// id for each entry and what it says.
pub const DECLARATIONS: &str = r#"{"context_menu":[
{"id":"panel","label":"My Ktima: Στοιχεία γεωτεμαχίου"},
{"id":"zones","label":"My Ktima: Έλεγχος ζωνών"},
{"id":"plan","label":"My Ktima: Πολεοδομικά"},
{"id":"background","label":"My Ktima: Υπόβαθρο…"}
]}"#;

/// The command each entry of the right-click menu stands for.
const MENU: [(&str, &str); 4] = [
    ("panel", "KTM_PANEL"),
    ("zones", "KTM_ZONES"),
    ("plan", "KTM_PLAN"),
    ("background", "KTM_BG"),
];

/// Run the command a right-click menu entry stands for. The entities the
/// menu was opened on are selected, so the command is about their parcel.
pub fn from_menu(host: &mut dyn HostApi, id: &str, handles: &[Handle]) -> bool {
    let Some((_, command)) = MENU.iter().find(|(entry, _)| *entry == id) else {
        return false;
    };
    // The selection says the same; this holds even if it has moved on.
    crate::host::remember(host);
    crate::panel::sync(host);
    crate::panel::follow(handles);
    dispatch(host, command)
}

/// Route a command. False for anything that is not ours.
pub fn dispatch(host: &mut dyn HostApi, cmd: &str) -> bool {
    let trimmed = cmd.trim();
    let (name, tail) = match trimmed.find(char::is_whitespace) {
        Some(i) => (&trimmed[..i], trimmed[i..].trim()),
        None => (trimmed, ""),
    };
    let name = name.trim_start_matches(['_', '.']).to_ascii_uppercase();
    if !name.starts_with("KTM_") {
        return false;
    }
    crate::host::remember(host);
    // A parcel selected in the drawing is the one a command is about: the
    // list moves to it before anything is asked of the list.
    crate::panel::sync(host);
    let (selected, _) = crate::panel::follow(&host.selection());
    // The panel is written from the same reading soon after: it never
    // shows less than a command just worked from.
    crate::panel::schedule();
    match name.as_str() {
        "KTM_PANEL" => crate::panel::show(host),
        "KTM_ZONES" => zones(host, tail, selected),
        "KTM_PLAN" => plan(host, tail),
        "KTM_BG" => {
            // A number typed last picks the background outright, counted as
            // the window lists them — which is also how a script drives it.
            let (tail, number) = trailing_number(tail);
            if let Ok(code) = code_or_none(host, tail) {
                crate::background::command(host, code, number);
            }
        }
        "KTM_KAEK" => by_code(host, tail),
        // Coordinates typed after the name answer the prompts outright, so the
        // command needs no click — which is also how a script drives it.
        "KTM_POINT" => match typed_points(tail).as_deref() {
            Some([]) => pick(host, Kind::Point),
            Some([p]) => start(host, Job::Point(*p)),
            _ => host.push_error("My Ktima: χρήση: KTM_POINT [x,y]."),
        },
        "KTM_WINDOW" => match typed_points(tail).as_deref() {
            Some([]) => pick(host, Kind::Window),
            Some([a, b]) => start(host, Job::Window(*a, *b)),
            _ => host.push_error("My Ktima: χρήση: KTM_WINDOW [x,y x,y]."),
        },
        "KTM_SET" => set(host, tail),
        "KTM_INFO" => info(host),
        "KTM_HELP" => crate::help::show(host),
        other => host.push_error(&format!(
            "Άγνωστη εντολή My Ktima: {other}. Δείτε τις διαθέσιμες με KTM_HELP."
        )),
    }
    true
}

fn by_code(host: &mut dyn HostApi, tail: &str) {
    if !tail.is_empty() {
        let (codes, complaints) = codes_and_complaints(tail);
        complaints.iter().for_each(|c| host.push_error(c));
        if !codes.is_empty() {
            start(host, Job::Codes(codes));
        }
        return;
    }
    let dialog = kaek_dialog();
    crate::ask::ask(host, dialog, |answer, host| {
        let typed = match answer.get("kaek") {
            Some(DialogValue::Text(text)) => text.as_str(),
            _ => "",
        };
        let (codes, complaints) = codes_and_complaints(typed);
        complaints.iter().for_each(|c| host.error(c));
        if !codes.is_empty() {
            work::run_on(host, Job::Codes(codes));
        }
    });
}

/// The window that asks for the codes: it says what a code looks like, so
/// that nobody has to look it up.
fn kaek_dialog() -> DialogDef {
    DialogDef::new("Λήψη γεωτεμαχίου με ΚΑΕΚ")
        .width(460.0)
        .with_control(DialogControl::Text {
            id: "kaek".to_string(),
            label: "ΚΑΕΚ".to_string(),
            default: String::new(),
        })
        .with_control(DialogControl::InfoText {
            text: "Τα 12 ψηφία του γεωτεμαχίου, με ή χωρίς κενά: 060690203004 ή 06 069 02 03 004. \
                   Για περισσότερα γεωτεμάχια χωρίστε τους κωδικούς με κόμμα. Το γεωτεμάχιο σχεδιάζεται \
                   στη θέση του, σε ΕΓΣΑ87."
                .to_string(),
            align_h: None,
        })
        .placeholder("kaek", "π.χ. 060690203004")
        .submit_label("Σχεδίαση")
        .cancel_label("Άκυρο")
}

/// The codes in what was typed, and what to tell the user about the rest
/// of it. Codes typed among things that are not codes are still looked up.
fn codes_and_complaints(typed: &str) -> (Vec<String>, Vec<String>) {
    let (codes, refused) = parse_codes(typed);
    let mut complaints: Vec<String> = refused
        .iter()
        .map(|text| {
            format!("My Ktima: το «{text}» δεν είναι ΚΑΕΚ γεωτεμαχίου (12 ψηφία, ή 5 ψηφία + ΕΚ + 5 ψηφία).")
        })
        .collect();
    if codes.is_empty() && complaints.is_empty() {
        complaints.push("My Ktima: δεν δόθηκε ΚΑΕΚ.".to_string());
    }
    (codes, complaints)
}

/// Split what was typed into parcel codes and the pieces that are not codes.
///
/// Commas, semicolons and line breaks always separate codes. Spaces are
/// ambiguous — `06 069 02 03 004` is one code and `060690203004 060690203005`
/// is two — so a piece is first read whole and only split at its spaces when
/// that fails.
fn parse_codes(typed: &str) -> (Vec<String>, Vec<String>) {
    let mut codes: Vec<String> = Vec::new();
    let mut refused = Vec::new();
    let mut keep = |code: String| {
        if !codes.contains(&code) {
            codes.push(code);
        }
    };
    for piece in typed.split([',', ';', '\n']).map(str::trim) {
        if piece.is_empty() {
            continue;
        }
        if let Some(code) = kaek::normalize(piece) {
            // A run of digits longer than one code is several codes typed
            // with spaces, not one property code — unless it had no spaces.
            let words: Vec<&str> = piece.split_whitespace().collect();
            let each: Vec<Option<String>> = words.iter().map(|w| kaek::normalize(w)).collect();
            if words.len() > 1 && each.iter().all(Option::is_some) {
                each.into_iter().flatten().for_each(&mut keep);
            } else {
                keep(code);
            }
            continue;
        }
        for word in piece.split_whitespace() {
            match kaek::normalize(word) {
                Some(code) => keep(code),
                None => refused.push(word.to_string()),
            }
        }
    }
    (codes, refused)
}

/// The points typed after a command name, each as `x,y` (a third ordinate is
/// accepted and ignored). `None` when something there is not a point.
fn typed_points(tail: &str) -> Option<Vec<[f64; 2]>> {
    tail.split_whitespace()
        .map(|word| {
            let mut parts = word.split(',').map(|n| n.parse::<f64>().ok());
            let (x, y) = (parts.next()??, parts.next()??);
            let rest: Vec<_> = parts.collect();
            (rest.len() <= 1 && rest.iter().all(Option::is_some) && x.is_finite() && y.is_finite())
                .then_some([x, y])
        })
        .collect()
}

fn pick(host: &mut dyn HostApi, kind: Kind) {
    // Whoever pressed the button in the list is looking at the list: what
    // to do next is said there too, not only on the command line.
    crate::panel::say(
        host,
        match kind {
            Kind::Point => "Κάντε κλικ μέσα στο γεωτεμάχιο, στο σχέδιο. Esc για άκυρο.",
            Kind::Window => "Κάντε κλικ σε δύο απέναντι γωνίες, στο σχέδιο. Esc για άκυρο.",
        },
    );
    match host.plugin_request_sender() {
        Some(sender) => host.start_interactive(Box::new(Picker::new(kind, sender))),
        None => no_channel(host),
    }
}

fn start(host: &mut dyn HostApi, job: Job) {
    match host.plugin_request_sender() {
        Some(sender) => work::spawn(sender, job, work::From::Dispatch),
        None => no_channel(host),
    }
}

fn zones(host: &mut dyn HostApi, tail: &str, selected: Vec<String>) {
    let codes = if ["ALL", "ΟΛΑ", "*"].contains(&tail.to_uppercase().as_str()) {
        None
    } else if tail.is_empty() {
        // Several parcels selected in the drawing are the ones meant;
        // otherwise the active one, like every other button about a parcel.
        match (selected.len(), crate::panel::picked()) {
            (2.., _) => {
                host.push_info(&format!("My Ktima: έλεγχος για τα {} επιλεγμένα γεωτεμάχια.", selected.len()));
                Some(selected)
            }
            (_, Some(active)) => Some(vec![active]),
            // No parcel at all: the check says so itself.
            (_, None) => None,
        }
    } else {
        let (codes, refused) = parse_codes(tail);
        for text in &refused {
            host.push_error(&format!(
                "My Ktima: το «{text}» δεν είναι ΚΑΕΚ γεωτεμαχίου (12 ψηφία, ή 5 ψηφία + ΕΚ + 5 ψηφία)."
            ));
        }
        if codes.is_empty() {
            return;
        }
        Some(codes)
    };
    match host.plugin_request_sender() {
        Some(sender) => work::spawn_zones(sender, codes),
        None => no_channel(host),
    }
}

/// Split a small whole number off the end of what was typed: `CODE 2`, or
/// `2` alone. A code typed in groups — `06 069 02 03 004` — ends in a small
/// number too, so the number counts only when what stands before it is in
/// one piece.
fn trailing_number(tail: &str) -> (&str, Option<usize>) {
    let last = tail.split_whitespace().next_back().unwrap_or("");
    let rest = tail[..tail.len() - last.len()].trim_end();
    match last.parse::<usize>() {
        Ok(n) if last.len() <= 3 && n >= 1 && !rest.contains(char::is_whitespace) => (rest, Some(n)),
        _ => (tail, None),
    }
}

/// The one code typed after a command, if any. `Err` when what was typed is
/// not a code; the user has been told.
fn code_or_none(host: &mut dyn HostApi, tail: &str) -> Result<Option<String>, ()> {
    if tail.is_empty() {
        return Ok(None);
    }
    match kaek::normalize(tail) {
        Some(code) => Ok(Some(code)),
        None => {
            host.push_error(&format!(
                "My Ktima: το «{tail}» δεν είναι ΚΑΕΚ γεωτεμαχίου (12 ψηφία, ή 5 ψηφία + ΕΚ + 5 ψηφία)."
            ));
            Err(())
        }
    }
}

fn plan(host: &mut dyn HostApi, tail: &str) {
    let Ok(code) = code_or_none(host, tail) else {
        return;
    };
    // With no code typed, the parcel the list is on is the one meant.
    let code = code.or_else(crate::panel::picked);
    match host.plugin_request_sender() {
        Some(sender) => work::spawn_plan(sender, code),
        None => no_channel(host),
    }
}

fn no_channel(host: &mut dyn HostApi) {
    host.push_error("My Ktima: αυτή η έκδοση του προγράμματος δεν δίνει στο πρόσθετο δίαυλο για εργασία στο παρασκήνιο.");
}

fn set(host: &mut dyn HostApi, tail: &str) {
    let mut settings = state::settings().clone();
    if tail.is_empty() {
        crate::ask::ask(host, settings_dialog(&settings), move |answer, host| {
            let (edited, complaint) = edited_settings(&settings, &answer);
            if let Some(complaint) = complaint {
                host.error(&complaint);
            }
            let (saved, said) = keep(edited);
            if let Err(e) = saved {
                host.error(&e);
            }
            host.info(&said);
        });
        return;
    }
    let (key, value) = match tail.find(char::is_whitespace) {
        Some(i) => (&tail[..i], tail[i..].trim()),
        None => (tail, ""),
    };
    if let Err(problem) = apply(&mut settings, &key.to_uppercase(), value) {
        host.push_error(&format!("My Ktima: {problem}"));
        return;
    }
    let (saved, said) = keep(settings);
    if let Err(e) = saved {
        host.push_error(&e);
    }
    host.push_info(&said);
}

/// Make these the settings, now and for next time. Returns whether they
/// were saved, and what they now are, both as sentences for the user.
fn keep(settings: Settings) -> (Result<(), String>, String) {
    *state::settings() = settings.clone();
    let saved = state::save(&settings).map_err(|e| {
        format!("My Ktima: οι ρυθμίσεις ισχύουν για αυτή τη συνεδρία αλλά δεν αποθηκεύτηκαν ({e}).")
    });
    (saved, describe(&settings))
}

/// Change one setting from the command line.
fn apply(settings: &mut Settings, key: &str, value: &str) -> Result<(), String> {
    let upper = value.to_uppercase();
    match key {
        "LAYER" | "ΕΠΙΠΕΔΟ" if !value.is_empty() => settings.layer = value.to_string(),
        "TEXT" | "ΚΕΙΜΕΝΟ" => {
            settings.text_height = match upper.as_str() {
                "AUTO" | "ΑΥΤΟΜΑΤΟ" => 0.0,
                _ => value
                    .replace(',', ".")
                    .parse::<f64>()
                    .ok()
                    .filter(|h| h.is_finite() && *h >= 0.0)
                    .ok_or("το ύψος κειμένου είναι θετικός αριθμός ή AUTO.")?,
            }
        }
        "LABEL" | "ΕΤΙΚΕΤΑ" => {
            settings.label = match upper.as_str() {
                "ON" | "ΝΑΙ" | "1" => true,
                "OFF" | "ΟΧΙ" | "0" => false,
                _ => return Err("η ετικέτα είναι ON ή OFF.".into()),
            }
        }
        "MAX" => {
            settings.max_parcels = value
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=20_000).contains(n))
                .ok_or("το όριο είναι ακέραιος από 1 έως 20000.")?
        }
        "FILL" | "ΓΕΜΙΣΜΑ" => {
            settings.forest_fill = match upper.as_str() {
                "ON" | "ΝΑΙ" | "1" => true,
                "OFF" | "ΟΧΙ" | "0" => false,
                _ => return Err("το γέμισμα του δασικού χάρτη είναι ON ή OFF.".into()),
            }
        }
        "TRANSPARENCY" | "ΔΙΑΦΑΝΕΙΑ" => {
            settings.fill_transparency = value
                .trim_end_matches('%')
                .parse::<u8>()
                .ok()
                .filter(|t| *t <= 90)
                .ok_or("η διαφάνεια είναι ακέραιος από 0 έως 90 (τοις εκατό).")?
        }
        // The command line upper-cases what is typed, which a web address
        // does not survive — a new address is entered in the dialog. Going
        // back to the built-in one is safe to type.
        "URL" if upper == "DEFAULT" => settings.endpoint = service::DEFAULT_ENDPOINT.to_string(),
        "URL" => {
            return Err(
                "η διεύθυνση της υπηρεσίας αλλάζει από το παράθυρο ρυθμίσεων (KTM_SET χωρίς ορίσματα)· \
                 KTM_SET URL DEFAULT επαναφέρει την αρχική."
                    .into(),
            )
        }
        _ => return Err("χρήση: KTM_SET <LAYER|TEXT|LABEL|MAX|FILL|TRANSPARENCY|URL> <τιμή>.".into()),
    }
    Ok(())
}

fn settings_dialog(current: &Settings) -> DialogDef {
    DialogDef::new("Ρυθμίσεις My Ktima")
        .with_control(DialogControl::Text {
            id: "layer".to_string(),
            label: "Επίπεδο γεωτεμαχίων".to_string(),
            default: current.layer.clone(),
        })
        .with_control(DialogControl::Checkbox {
            id: "label".to_string(),
            label: "Γραφή του ΚΑΕΚ μέσα στο γεωτεμάχιο".to_string(),
            default: current.label,
        })
        .with_control(DialogControl::Number {
            id: "text".to_string(),
            label: "Ύψος κειμένου (0 = ανάλογα με το γεωτεμάχιο)".to_string(),
            default: current.text_height,
            min: Some(0.0),
            max: None,
            step: Some(0.5),
        })
        .with_control(DialogControl::Number {
            id: "max".to_string(),
            label: "Μέγιστο πλήθος γεωτεμαχίων ανά παράθυρο".to_string(),
            default: current.max_parcels as f64,
            min: Some(1.0),
            max: Some(20_000.0),
            step: Some(100.0),
        })
        .with_control(DialogControl::Checkbox {
            id: "fill".to_string(),
            label: "Γέμισμα του δασικού χάρτη μέσα στα γεωτεμάχια".to_string(),
            default: current.forest_fill,
        })
        .with_control(DialogControl::Number {
            id: "transparency".to_string(),
            label: "Διαφάνεια γεμίσματος % (0 = αδιαφανές, έως 90)".to_string(),
            default: current.fill_transparency as f64,
            min: Some(0.0),
            max: Some(90.0),
            step: Some(10.0),
        })
        .with_control(DialogControl::Text {
            id: "url".to_string(),
            label: "Διεύθυνση υπηρεσίας γεωτεμαχίων".to_string(),
            default: current.endpoint.clone(),
        })
        .submit_label("Αποθήκευση")
        .cancel_label("Άκυρο")
}

/// The settings as the window was filled in, and a complaint about anything
/// in it that could not be taken.
fn edited_settings(current: &Settings, values: &crate::ask::Answer) -> (Settings, Option<String>) {
    let mut edited = current.clone();
    let mut complaint = None;
    if let Some(DialogValue::Text(layer)) = values.get("layer") {
        if !layer.trim().is_empty() {
            edited.layer = layer.trim().to_string();
        }
    }
    if let Some(DialogValue::Bool(label)) = values.get("label") {
        edited.label = *label;
    }
    if let Some(DialogValue::Number(h)) = values.get("text") {
        if h.is_finite() && *h >= 0.0 {
            edited.text_height = *h;
        }
    }
    if let Some(DialogValue::Number(n)) = values.get("max") {
        if n.is_finite() && *n >= 1.0 {
            edited.max_parcels = (n.round() as usize).min(20_000);
        }
    }
    if let Some(DialogValue::Bool(fill)) = values.get("fill") {
        edited.forest_fill = *fill;
    }
    if let Some(DialogValue::Number(t)) = values.get("transparency") {
        if t.is_finite() && *t >= 0.0 {
            edited.fill_transparency = t.round().min(90.0) as u8;
        }
    }
    if let Some(DialogValue::Text(url)) = values.get("url") {
        let url = url.trim();
        if url.is_empty() {
            edited.endpoint = service::DEFAULT_ENDPOINT.to_string();
        } else if url.starts_with("https://") {
            edited.endpoint = url.to_string();
        } else {
            complaint = Some(
                "My Ktima: η διεύθυνση της υπηρεσίας πρέπει να αρχίζει με https:// — έμεινε η προηγούμενη."
                    .to_string(),
            );
        }
    }
    (edited, complaint)
}

fn describe(s: &Settings) -> String {
    let text = if s.text_height > 0.0 {
        format!("{}", s.text_height)
    } else {
        "αυτόματο".to_string()
    };
    let endpoint = if s.endpoint == service::DEFAULT_ENDPOINT {
        "προεπιλεγμένη".to_string()
    } else {
        s.endpoint.clone()
    };
    format!(
        "My Ktima: επίπεδο «{}», ετικέτα ΚΑΕΚ {}, ύψος κειμένου {text}, όριο παραθύρου {} γεωτεμάχια, \
         γέμισμα δασικού χάρτη {}, υπηρεσία {endpoint}.",
        s.layer,
        if s.label { "ναι" } else { "όχι" },
        s.max_parcels,
        if s.forest_fill { format!("ναι με διαφάνεια {}%", s.fill_transparency) } else { "όχι".to_string() }
    )
}

fn info(host: &mut dyn HostApi) {
    host.push_info(
        "My Ktima — εντολές: KTM_KAEK [ΚΑΕΚ…] · KTM_POINT (σημείο μέσα στο γεωτεμάχιο) · \
         KTM_WINDOW (δύο γωνίες) · KTM_ZONES [ΚΑΕΚ…] (δασικά, Natura, αρχαιολογικά) · KTM_PLAN [ΚΑΕΚ] (πολεοδομικά στοιχεία) · KTM_BG [ΚΑΕΚ] (υπόβαθρο: αεροφωτογραφία ή διάγραμμα) · KTM_PANEL (λίστα γεωτεμαχίων) · KTM_SET [LAYER|TEXT|LABEL|MAX|FILL|TRANSPARENCY|URL τιμή] · KTM_HELP (βοήθεια).",
    );
    let settings = state::settings().clone();
    host.push_info(&describe(&settings));
    host.push_info(
        "Τα περιγράμματα και τα εμβαδά προέρχονται από τη δημόσια υπηρεσία θέασης του Κτηματολογίου, \
         είναι ενδεικτικά και δεν υποκαθιστούν τοπογραφική αποτύπωση ή επίσημο απόσπασμα.",
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_window_changes_what_it_was_filled_in_with_and_refuses_a_bad_address() {
        let current = Settings::default();
        let answer = crate::ask::Answer::from([
            ("layer".to_string(), DialogValue::Text(" ΑΝΑΡΤΗΣΗ - ΟΡΙΣΤΙΚΗ ".to_string())),
            ("label".to_string(), DialogValue::Bool(false)),
            ("text".to_string(), DialogValue::Number(2.5)),
            ("max".to_string(), DialogValue::Number(300.0)),
            ("url".to_string(), DialogValue::Text("ftp://example.test".to_string())),
        ]);
        let (edited, complaint) = edited_settings(&current, &answer);
        assert_eq!(edited.layer, "ΑΝΑΡΤΗΣΗ - ΟΡΙΣΤΙΚΗ");
        assert!(!edited.label);
        assert_eq!((edited.text_height, edited.max_parcels), (2.5, 300));
        assert_eq!(edited.endpoint, current.endpoint);
        assert!(complaint.unwrap().contains("https://"));
        // The window offers every setting it reads back.
        let dialog = settings_dialog(&current);
        let ids: Vec<&str> = dialog.rows.iter().flat_map(|r| &r.controls).filter_map(|c| c.id()).collect();
        assert_eq!(ids, ["layer", "label", "text", "max", "fill", "transparency", "url"]);
    }

    #[test]
    fn what_is_typed_for_codes_is_looked_up_and_the_rest_complained_about() {
        let (codes, complaints) = codes_and_complaints("060690203004, 06069ΕΚ00012");
        assert_eq!((codes.len(), complaints.len()), (2, 0));
        assert_eq!(codes_and_complaints(""), (Vec::new(), vec!["My Ktima: δεν δόθηκε ΚΑΕΚ.".to_string()]));
        // A code among things that are not codes is still looked up.
        let (codes, complaints) = codes_and_complaints("060690203004, abc");
        assert_eq!(codes, ["060690203004"]);
        assert!(complaints.len() == 1 && complaints[0].contains("«abc»"));
    }

    #[test]
    fn a_small_number_typed_last_is_a_choice_and_a_code_is_not() {
        assert_eq!(trailing_number("060690203004 2"), ("060690203004", Some(2)));
        assert_eq!(trailing_number("3"), ("", Some(3)));
        assert_eq!(trailing_number("060690203004"), ("060690203004", None));
        assert_eq!(trailing_number("06 069 02 03 004"), ("06 069 02 03 004", None));
        assert_eq!(trailing_number(""), ("", None));
        assert_eq!(trailing_number("0"), ("0", None));
    }

    #[test]
    fn one_code_typed_in_groups_is_one_code() {
        let (codes, refused) = parse_codes("06 069 02 03 004");
        assert_eq!(codes, ["060690203004"]);
        assert!(refused.is_empty());
    }

    #[test]
    fn codes_separate_at_commas_or_at_spaces() {
        let expected = ["060690203004", "060690203005"];
        assert_eq!(parse_codes("060690203004, 060690203005").0, expected);
        assert_eq!(parse_codes("060690203004 060690203005").0, expected);
        assert_eq!(parse_codes("060690203004;060690203005\n").0, expected);
    }

    #[test]
    fn a_property_code_is_its_parcel_not_several_codes() {
        assert_eq!(parse_codes("060690203004/0/12").0, ["060690203004"]);
        assert_eq!(parse_codes("060690203004 / 0 / 12").0, ["060690203004"]);
    }

    #[test]
    fn a_repeated_code_is_asked_for_once() {
        assert_eq!(parse_codes("060690203004, 06 069 02 03 004").0, ["060690203004"]);
    }

    #[test]
    fn what_is_not_a_code_is_named_and_the_rest_kept() {
        let (codes, refused) = parse_codes("060690203004 ΑΓΡΟΣ 06069ek00012");
        assert_eq!(codes, ["060690203004", "06069ΕΚ00012"]);
        assert_eq!(refused, ["ΑΓΡΟΣ"]);
    }

    #[test]
    fn points_typed_after_a_command_are_read_as_points() {
        assert_eq!(typed_points(""), Some(vec![]));
        assert_eq!(typed_points("287000,4216000"), Some(vec![[287000.0, 4216000.0]]));
        assert_eq!(
            typed_points("1.5,2 3,4,0"),
            Some(vec![[1.5, 2.0], [3.0, 4.0]])
        );
        for bad in ["287000", "a,b", "1,2,3,4", "1,", "1,2 ΕΔΩ"] {
            assert_eq!(typed_points(bad), None, "{bad}");
        }
    }

    #[test]
    fn settings_change_from_the_command_line() {
        let mut s = Settings::default();
        apply(&mut s, "LAYER", "ΑΝΑΡΤΗΣΗ - ΟΡΙΣΤΙΚΗ").unwrap();
        apply(&mut s, "TEXT", "2,5").unwrap();
        apply(&mut s, "LABEL", "OFF").unwrap();
        apply(&mut s, "MAX", "300").unwrap();
        assert_eq!(s.layer, "ΑΝΑΡΤΗΣΗ - ΟΡΙΣΤΙΚΗ");
        assert_eq!(s.text_height, 2.5);
        assert!(!s.label);
        assert_eq!(s.max_parcels, 300);
        apply(&mut s, "TEXT", "AUTO").unwrap();
        assert_eq!(s.text_height, 0.0);
    }

    #[test]
    fn a_bad_setting_changes_nothing() {
        let mut s = Settings::default();
        for (key, value) in [("TEXT", "-1"), ("LABEL", "ΙΣΩΣ"), ("MAX", "0"), ("LAYER", ""), ("URL", "HTTPS://X"), ("ΚΑΤΙ", "1")] {
            assert!(apply(&mut s, key, value).is_err(), "{key} {value}");
        }
        assert_eq!(s, Settings::default());
    }

    #[test]
    fn the_service_address_can_be_reset_by_typing() {
        let mut s = Settings {
            endpoint: "https://example.test/q".into(),
            ..Settings::default()
        };
        apply(&mut s, "URL", "default").unwrap();
        assert_eq!(s.endpoint, service::DEFAULT_ENDPOINT);
    }
}
