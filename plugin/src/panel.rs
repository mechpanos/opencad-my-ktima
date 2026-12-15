//! The side panel: the parcels of the drawing.
//!
//! A pick-list of the parcels, the particulars of the one picked — area,
//! perimeter, the municipality it lies in — and buttons to look at it, select
//! it or see it on a map. Under them, all the parcels in a table.
//!
//! The panel is built from the host's ordinary form controls, so it wears
//! the editor's theme like the editor's own palettes do. Its layout is told
//! to the host once; after that only values are written into it.
//!
//! The list is read from the drawing, never kept beside it: a parcel erased,
//! undone or pasted in shows up or goes away at the next reading.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use ocs_plugin_api::dialog::{DialogControl, DialogValue, PanelDef};
use ocs_plugin_api::host::{Handle, HostApi, HostNotification};

use ktima_engine::admin::{self, Admin};
use ktima_engine::zones::Theme;
use ktima_engine::{geom, wgs84};

use crate::draw::{self, Drawn, DrawnZone};
use crate::host::{self, Host};
use crate::plan::{Background, Found};

pub const PANEL_ID: &str = "myktima_parcels";
const TITLE: &str = "My Ktima";

// Controls.
const SUMMARY: &str = "ktm_summary";
const PICK: &str = "ktm_parcel";
const TABLE: &str = "ktm_parcels";
/// The particulars of the picked parcel: control and what it is called.
const FACTS: [(&str, &str); 9] = [
    ("ktm_area", "Εμβαδόν"),
    ("ktm_perimeter", "Περίμετρος"),
    ("ktm_fetched", "Λήψη"),
    ("ktm_municipality", "Δήμος"),
    ("ktm_unit", "Δημ. ενότητα"),
    ("ktm_community", "Κοινότητα"),
    ("ktm_forest", "Δασικός χάρτης"),
    ("ktm_natura", "Natura 2000"),
    ("ktm_archaeology", "Αρχαιολογικά"),
];
/// Where the municipality fields sit among the particulars.
const ADMIN_FACTS: std::ops::Range<usize> = 3..6;
/// Buttons that start a command: control, what it says, the command.
///
/// The host runs the command itself. A plugin cannot ask the host to run one
/// of its own commands from a worker — the host does not know the plugin's
/// commands while it is serving the plugin — so these are not presses the
/// panel answers.
const COMMANDS: [(&str, &str, &str); 4] = [
    ("ktm_by_code", "ΚΑΕΚ…", "KTM_KAEK"),
    ("ktm_by_point", "Σημείο", "KTM_POINT"),
    ("ktm_by_window", "Παράθυρο", "KTM_WINDOW"),
    ("ktm_help", "Βοήθεια", "KTM_HELP"),
];
const FOCUS: &str = "ktm_focus";
const SELECT: &str = "ktm_select";
const MAP: &str = "ktm_map";
const ZONES: &str = "ktm_zones";
const PLAN: &str = "ktm_plan";
// The planning rules last looked up.
const PLAN_TITLE: &str = "ktm_plan_title";
const PLAN_TABLE: &str = "ktm_plan_table";
const PLAN_PICK: &str = "ktm_plan_document";
const PLAN_OPEN: &str = "ktm_plan_open";
/// What the planning table is headed with before anything was looked up.
const NO_PLAN: &str = "Πατήστε «Πολεοδομικά» για το γεωτεμάχιο του καταλόγου.";
const REFRESH: &str = "ktm_refresh";
/// How the forest map shares out the picked parcel.
const FOREST_TABLE: &str = "ktm_forest_table";

/// What the pick-list and the table say when the drawing has no parcels.
const NONE: &str = "—";
/// What a municipality field says while it is being asked for.
const ASKING: &str = "…";
/// What a zone field says of a parcel that has not been checked.
const UNCHECKED: &str = "δεν ελέγχθηκε";
/// What a zone field says of a parcel that was checked and is clear.
const CLEAR: &str = "καμία ζώνη";

#[derive(Default)]
struct State {
    parcels: Vec<Drawn>,
    /// The code of the parcel the pick-list is on.
    picked: Option<String>,
    /// Municipalities already asked for, by parcel code.
    admin: HashMap<String, Admin>,
    /// The zones drawn in the drawing.
    zones: Vec<DrawnZone>,
    /// Parcels checked against the zone layers in this session, and the
    /// themes that answered. A parcel with no zone over it is clear of a
    /// theme only if it is here with it.
    checked: HashMap<String, Vec<Theme>>,
    /// The planning rules last looked up, and which of their documents the
    /// pick-list is on.
    plan: Option<Found>,
    document: usize,
    /// The fills of the forest map, each with the parcel it lies in.
    fills: HashMap<Handle, String>,
    /// A parcel the list is to move to once it is read from the drawing.
    wanted: Option<String>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(State::default))
}

/// A button. With a `command`, pressing it has the host run that command,
/// as if it had been typed; without one, the press is reported here.
fn button(id: &str, label: &str, command: Option<&str>) -> DialogControl {
    DialogControl::Button {
        id: id.to_string(),
        label: label.to_string(),
        action: command.map(str::to_string),
        align_h: None,
        width: None,
    }
}

/// The layout of the panel. It never changes; the host keeps what the user
/// has open and picked for as long as it is told the same thing.
fn layout() -> PanelDef {
    let command = |i: usize| button(COMMANDS[i].0, COMMANDS[i].1, Some(COMMANDS[i].2));
    PanelDef::new(PANEL_ID, TITLE)
        .with_width(320.0)
        .with_control(DialogControl::Label {
            id: SUMMARY.to_string(),
            text: "Κανένα γεωτεμάχιο στο σχέδιο".to_string(),
            align_h: None,
        })
        .with_control(DialogControl::Fields {
            id: "ktm_add".to_string(),
            title: Some("Προσθήκη γεωτεμαχίων".to_string()),
            controls: vec![DialogControl::row(vec![command(0), command(1), command(2)])],
            collapsed: false,
        })
        .with_control(DialogControl::Fields {
            id: "ktm_one".to_string(),
            title: Some("Γεωτεμάχιο".to_string()),
            controls: std::iter::once(DialogControl::Choice {
                id: PICK.to_string(),
                label: "ΚΑΕΚ".to_string(),
                options: vec![NONE.to_string()],
                default_index: 0,
            })
            .chain(FACTS.iter().map(|(id, label)| DialogControl::Text {
                id: id.to_string(),
                label: label.to_string(),
                default: String::new(),
            }))
            .chain([
                DialogControl::row(vec![
                    button(FOCUS, "Εστίαση", None),
                    button(SELECT, "Επιλογή", None),
                    button(MAP, "Χάρτης", None),
                ]),
                DialogControl::row(vec![
                    button(ZONES, "Έλεγχος ζωνών", None),
                    button(PLAN, "Πολεοδομικά", None),
                ]),
            ])
            .collect(),
            collapsed: false,
        })
        .with_control(DialogControl::Table {
            id: FOREST_TABLE.to_string(),
            label: Some("Δασικός χαρακτήρας του γεωτεμαχίου".to_string()),
            headers: vec!["Χαρακτήρας".to_string(), "Εμβαδόν".to_string(), "%".to_string()],
            rows: Vec::new(),
            allow_add: false,
            allow_delete: false,
        })
        .with_control(DialogControl::Label {
            id: PLAN_TITLE.to_string(),
            text: NO_PLAN.to_string(),
            align_h: None,
        })
        .with_control(DialogControl::Table {
            id: PLAN_TABLE.to_string(),
            label: Some("Πολεοδομικά στοιχεία".to_string()),
            headers: vec!["Ρύθμιση".to_string(), "Τιμή".to_string()],
            rows: Vec::new(),
            allow_add: false,
            allow_delete: false,
        })
        .with_control(DialogControl::Fields {
            id: "ktm_documents".to_string(),
            title: Some("Έγγραφα πολεοδομικών".to_string()),
            controls: vec![
                DialogControl::Choice {
                    id: PLAN_PICK.to_string(),
                    label: "Έγγραφο".to_string(),
                    options: vec![NONE.to_string()],
                    default_index: 0,
                },
                DialogControl::row(vec![button(PLAN_OPEN, "Άνοιγμα εγγράφου", None)]),
                DialogControl::row(vec![button("ktm_background", "Υπόβαθρο…", Some("KTM_BG"))]),
            ],
            collapsed: false,
        })
        .with_control(DialogControl::Table {
            id: TABLE.to_string(),
            label: Some("Όλα τα γεωτεμάχια".to_string()),
            headers: vec!["ΚΑΕΚ".to_string(), "Εμβαδόν".to_string()],
            rows: Vec::new(),
            allow_add: false,
            allow_delete: false,
        })
        .with_control(DialogControl::row(vec![button(REFRESH, "Ανανέωση", None), command(3)]))
}

/// Tell the host about the panel. Safe to repeat.
pub fn register(host: &mut dyn HostApi) {
    host.register_panel(layout());
}

/// Show the panel and bring it up to date.
pub fn show(host: &mut dyn HostApi) {
    register(host);
    host.toggle_panel(PANEL_ID, Some(true));
    schedule();
}

/// Read the drawing again and rewrite the panel — soon, and once, however
/// many times this is called in the meantime.
pub fn schedule() {
    static PENDING: AtomicBool = AtomicBool::new(false);
    if PENDING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(250));
        PENDING.store(false, Ordering::SeqCst);
        if let Some(host) = host::remembered() {
            refresh(&host);
        }
    });
}

/// Read the drawing's selection — soon, and once — and move the list to the
/// parcel selected there.
fn schedule_selection() {
    static PENDING: AtomicBool = AtomicBool::new(false);
    if PENDING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        // A window drawn over many entities is told of in a burst.
        std::thread::sleep(Duration::from_millis(120));
        PENDING.store(false, Ordering::SeqCst);
        let Some(host) = host::remembered() else {
            return;
        };
        let Some(handles) = host.selection() else {
            return;
        };
        if follow(&handles).1 {
            let values = with_state(|state| {
                let mut values = list_values(&state.parcels, state.picked.as_deref());
                values.extend(fact_values(state));
                values
            });
            host.update_panel(PANEL_ID, values);
            ask_admin(&host);
        }
    });
}

/// The parcels these entities belong to — an outline, the code written
/// inside, or the colour of the forest map inside it counts — each once, in
/// the order they were selected.
fn parcels_of(parcels: &[Drawn], fills: &HashMap<Handle, String>, handles: &[Handle]) -> Vec<String> {
    let mut codes: Vec<String> = Vec::new();
    for handle in handles {
        let code = parcels
            .iter()
            .find(|p| p.handles.contains(handle))
            .map(|p| &p.kaek)
            .or_else(|| fills.get(handle).filter(|code| parcels.iter().any(|p| &p.kaek == *code)));
        if let Some(code) = code {
            if !codes.contains(code) {
                codes.push(code.clone());
            }
        }
    }
    codes
}

/// Have the list move to this parcel the next time the drawing is read.
pub fn move_to(code: &str) {
    with_state(|state| state.wanted = Some(code.to_string()));
}

/// Take note of what is selected in the drawing: the list moves to the
/// parcel selected last. Returns the parcels selected, and whether the list
/// moved. A selection with no parcel in it leaves the list where it was.
pub fn follow(handles: &[Handle]) -> (Vec<String>, bool) {
    with_state(|state| {
        let codes = parcels_of(&state.parcels, &state.fills, handles);
        let moved = match codes.last() {
            Some(last) if state.picked.as_ref() != Some(last) => {
                state.picked = Some(last.clone());
                true
            }
            _ => false,
        };
        (codes, moved)
    })
}

/// What the host tells the plugin, as far as the panel cares.
pub fn on_notification(notification: HostNotification) {
    match notification {
        HostNotification::PanelAction {
            panel_id,
            control_id,
            action,
            value,
        } if panel_id == PANEL_ID => {
            std::thread::spawn(move || {
                if let Some(host) = host::remembered() {
                    act(&host, &control_id, &action, value);
                }
            });
        }
        HostNotification::DocumentChangedDelta {
            added,
            deleted,
            records,
            full_refresh_required,
            ..
        } => {
            let ours = records.iter().any(|(_, app)| app == draw::XDATA_APP);
            if full_refresh_required || ours || !added.is_empty() || !deleted.is_empty() {
                schedule();
            }
        }
        HostNotification::DocumentOpened { .. } | HostNotification::DocumentTabClosed { .. } => {
            schedule()
        }
        // Whichever way the host says it, the selection is read afresh.
        HostNotification::SelectionChanged { .. }
        | HostNotification::SelectionChangedV4 { .. }
        | HostNotification::SelectionChangedDigest { .. } => schedule_selection(),
        _ => {}
    }
}

fn refresh(host: &Host) {
    // No drawing reads as no parcels.
    let entities = host.tagged_entities(draw::XDATA_APP).unwrap_or_default();
    let parcels = draw::drawn(&entities);
    let zones = draw::drawn_zones(&entities);
    let fills = draw::fill_owners(&entities);
    let values = with_state(|state| {
        state.zones = zones;
        state.fills = fills;
        // Move to the parcel just looked up; failing that, stay on the one
        // the user was on, if it is still there.
        let still = [state.wanted.take(), state.picked.take()]
            .into_iter()
            .flatten()
            .find(|code| parcels.iter().any(|p| &p.kaek == code));
        state.picked = still.or_else(|| parcels.first().map(|p| p.kaek.clone()));
        state.parcels = parcels;
        let mut values = list_values(&state.parcels, state.picked.as_deref());
        values.extend(fact_values(state));
        values.extend(plan_values(state.plan.as_ref(), state.document));
        values
    });
    // The particulars are for reading. Being enabled or not is itself a
    // value of the control, so it goes in a write of its own.
    host.update_panel(
        PANEL_ID,
        FACTS.iter().map(|(id, _)| (id.to_string(), DialogValue::Enabled(false))).collect(),
    );
    host.update_panel(PANEL_ID, values);
    ask_admin(host);
}

/// The summary line, the pick-list and the table.
fn list_values(parcels: &[Drawn], picked: Option<&str>) -> HashMap<String, DialogValue> {
    let summary = match parcels.len() {
        0 => "Κανένα γεωτεμάχιο στο σχέδιο".to_string(),
        1 => format!("1 γεωτεμάχιο · {}", draw::area_text(area(&parcels[0]))),
        n => format!("{n} γεωτεμάχια · {}", draw::area_text(parcels.iter().map(area).sum())),
    };
    let mut options: Vec<String> = parcels.iter().map(|p| p.kaek.clone()).collect();
    if options.is_empty() {
        options.push(NONE.to_string());
    }
    let selected_index = picked
        .and_then(|code| parcels.iter().position(|p| p.kaek == code))
        .unwrap_or(0);
    let rows = parcels
        .iter()
        .map(|p| vec![p.kaek.clone(), draw::area_text(area(p))])
        .collect();
    HashMap::from([
        (SUMMARY.to_string(), DialogValue::Text(summary)),
        (PICK.to_string(), DialogValue::ChoiceOptions { options, selected_index }),
        (TABLE.to_string(), DialogValue::Table(rows)),
    ])
}

/// The particulars of the picked parcel.
fn fact_values(state: &State) -> HashMap<String, DialogValue> {
    let parcel = state
        .picked
        .as_ref()
        .and_then(|code| state.parcels.iter().find(|p| &p.kaek == code));
    let mut forest_rows: Vec<Vec<String>> = Vec::new();
    let texts: [String; 9] = match parcel {
        None => Default::default(),
        Some(p) => {
            let admin = match state.admin.get(&p.kaek) {
                Some(a) => [a.municipality.clone(), a.unit.clone(), a.community.clone()]
                    .map(|s| if s.is_empty() { NONE.to_string() } else { s }),
                None => [ASKING.to_string(), ASKING.to_string(), ASKING.to_string()],
            };
            let [municipality, unit, community] = admin;
            let answered = state.checked.get(&p.kaek);
            let mut found = draw::findings(&p.rings, &state.zones).into_iter().zip(Theme::ALL).map(
                |(codes, theme)| match (codes.is_empty(), answered.is_some_and(|a| a.contains(&theme))) {
                    (false, _) => codes.join("; "),
                    (true, true) => CLEAR.to_string(),
                    (true, false) => UNCHECKED.to_string(),
                },
            );
            let mut next = || found.next().unwrap_or_default();
            let (forest, natura, archaeology) = (next(), next(), next());
            // The forest map is told by how much of the parcel each category
            // takes, when the polygons drawn say so.
            let whole = ktima_engine::clip::shape_area(&p.rings);
            let shares = draw::forest_shares(&p.rings, &state.zones);
            let forest = match shares.is_empty() {
                true => forest,
                false => shares.iter().map(|s| draw::share_words(s, whole)).collect::<Vec<_>>().join(" · "),
            };
            forest_rows = shares
                .iter()
                .map(|share| {
                    let name = match ktima_engine::zones::forest_meaning(&share.code) {
                        Some(meaning) => format!("{} — {meaning}", share.code),
                        None => share.code.clone(),
                    };
                    vec![name, draw::area_text(share.area), draw::percent(share.area, whole)]
                })
                .collect();
            [
                draw::area_text(area(p)),
                if p.perimeter > 0.0 { format!("{:.2} μ.", p.perimeter) } else { NONE.to_string() },
                if p.fetched.is_empty() { NONE.to_string() } else { p.fetched.clone() },
                municipality,
                unit,
                community,
                forest,
                natura,
                archaeology,
            ]
        }
    };
    FACTS
        .iter()
        .zip(texts)
        .map(|((id, _), text)| (id.to_string(), DialogValue::Text(text)))
        .chain([(FOREST_TABLE.to_string(), DialogValue::Table(forest_rows))])
        .collect()
}

fn act(host: &Host, control: &str, action: &str, value: Option<DialogValue>) {
    if control == PICK {
        if let Some(DialogValue::Choice { index, text }) = value {
            let values = with_state(|state| {
                // By what the entry says; by where it stands if the list on
                // screen is a moment behind the drawing. A pick that matches
                // nothing leaves the panel where it was.
                let chosen = state
                    .parcels
                    .iter()
                    .find(|p| p.kaek == text)
                    .or_else(|| state.parcels.get(index))
                    .map(|p| p.kaek.clone());
                if chosen.is_some() {
                    state.picked = chosen;
                }
                fact_values(state)
            });
            host.update_panel(PANEL_ID, values);
            ask_admin(host);
        }
        return;
    }
    if control == PLAN_PICK {
        if let Some(DialogValue::Choice { index, .. }) = value {
            with_state(|state| state.document = index);
        }
        return;
    }
    if action != "click" {
        return;
    }
    if control == PLAN_OPEN {
        let document = with_state(|state| {
            state.plan.as_ref().and_then(|plan| plan.documents.get(state.document).cloned())
        });
        match document {
            None => host.info("My Ktima: δεν υπάρχει έγγραφο να ανοίξει. Πατήστε πρώτα «Πολεοδομικά»."),
            Some(document) => match open(&document.url) {
                Ok(()) => host.info(&format!("My Ktima: {} — {}", document.title, document.url)),
                Err(e) => host.error(&format!(
                    "My Ktima: ο browser δεν άνοιξε ({e}). Η διεύθυνση: {}",
                    document.url
                )),
            },
        }
        return;
    }
    if control == REFRESH {
        refresh(host);
        return;
    }
    let picked = with_state(|state| {
        state
            .picked
            .as_ref()
            .and_then(|code| state.parcels.iter().find(|p| &p.kaek == code))
            .cloned()
    });
    let Some(parcel) = picked else {
        host.info("My Ktima: δεν υπάρχει γεωτεμάχιο στο σχέδιο. Προσθέστε ένα με ΚΑΕΚ, σημείο ή παράθυρο.");
        return;
    };
    match control {
        ZONES => crate::overlay::run(host, Some(vec![parcel.kaek]), &crate::http::get),
        PLAN => crate::plan::run(host, Some(parcel.kaek), &crate::http::get),
        SELECT => {
            host.select(parcel.handles);
        }
        FOCUS => {
            if host.select(parcel.handles) {
                host.command("ZOOM OBJECT");
            }
        }
        MAP => match geom::label_point(&parcel.rings) {
            Some(at) => {
                let (lat, lon) = wgs84::from_egsa87(at);
                let url = format!("https://www.google.com/maps?q={lat:.6},{lon:.6}&t=k");
                // The address is written out either way: a browser that does
                // not come up leaves the user with something to paste.
                match open(&url) {
                    Ok(()) => host.info(&format!("My Ktima: χάρτης του {} — {url}", parcel.kaek)),
                    Err(e) => host.error(&format!(
                        "My Ktima: ο browser δεν άνοιξε ({e}). Η διεύθυνση του χάρτη: {url}"
                    )),
                }
            }
            None => host.error(&format!(
                "My Ktima: το γεωτεμάχιο {} δεν έχει περίγραμμα.",
                parcel.kaek
            )),
        },
        _ => {}
    }
}

/// Ask which municipality the picked parcel lies in, unless that is known,
/// and write it into the panel.
fn ask_admin(host: &Host) {
    let wanted = with_state(|state| {
        let code = state.picked.clone()?;
        if state.admin.contains_key(&code) {
            return None;
        }
        state.parcels.iter().find(|p| p.kaek == code).cloned()
    });
    let Some(parcel) = wanted else {
        return;
    };
    let found = geom::label_point(&parcel.rings)
        .ok_or_else(|| "το γεωτεμάχιο δεν έχει περίγραμμα".to_string())
        .and_then(|at| crate::http::get(&admin::url(admin::DEFAULT_ENDPOINT, at)))
        .and_then(|body| admin::parse(&body).map_err(|e| e.to_string()));
    let values = with_state(|state| {
        match found {
            Ok(admin) => {
                state.admin.insert(parcel.kaek.clone(), admin);
            }
            // A failure is not remembered: picking the parcel again, or
            // «Ανανέωση», asks again.
            Err(e) => host.error(&format!(
                "My Ktima: διοικητική υπαγωγή του {}: {e}",
                parcel.kaek
            )),
        }
        // The user may have moved on to another parcel in the meantime.
        (state.picked.as_deref() == Some(parcel.kaek.as_str())).then(|| {
            let mut values = fact_values(state);
            if !state.admin.contains_key(&parcel.kaek) {
                for (id, _) in &FACTS[ADMIN_FACTS] {
                    values.insert(id.to_string(), DialogValue::Text(NONE.to_string()));
                }
            }
            values
        })
    });
    if let Some(values) = values {
        host.update_panel(PANEL_ID, values);
    }
}

/// The parcel a command is about: the one with this code, or — when none
/// is given — the one the panel is on, or the drawing's only one. The error
/// is a sentence for the user, less its opening.
pub fn chosen(code: Option<&str>) -> Result<Drawn, String> {
    with_state(|state| match code {
        Some(code) => state.parcels.iter().find(|p| p.kaek == code).cloned().ok_or_else(|| {
            format!("το γεωτεμάχιο {code} δεν είναι στο σχέδιο. Φέρτε το πρώτα με KTM_KAEK.")
        }),
        None => state
            .picked
            .as_ref()
            .and_then(|code| state.parcels.iter().find(|p| &p.kaek == code))
            .or(state.parcels.first())
            .cloned()
            .ok_or_else(|| {
                "το σχέδιο δεν έχει γεωτεμάχια. Φέρτε πρώτα ένα με ΚΑΕΚ, σημείο ή παράθυρο.".to_string()
            }),
    })
}

/// The code of the parcel the panel is on.
pub fn picked() -> Option<String> {
    with_state(|state| state.picked.clone())
}

/// The diagrams the last planning lookup found for this parcel, if it was
/// about this parcel.
pub fn known_backgrounds(kaek: &str) -> Option<Vec<Background>> {
    with_state(|state| {
        state.plan.as_ref().filter(|plan| plan.kaek == kaek).map(|plan| plan.backgrounds.clone())
    })
}

/// Write the planning rules just looked up into the panel and bring the
/// panel into view.
pub fn show_plan(host: &Host, found: Found) {
    let values = with_state(|state| {
        // The table is about this parcel; the rest of the panel follows it.
        if state.parcels.iter().any(|p| p.kaek == found.kaek) {
            state.picked = Some(found.kaek.clone());
        }
        state.plan = Some(found);
        state.document = 0;
        let mut values = list_values(&state.parcels, state.picked.as_deref());
        values.extend(fact_values(state));
        values.extend(plan_values(state.plan.as_ref(), 0));
        values
    });
    host.update_panel(PANEL_ID, values);
    host.show_panel(PANEL_ID);
    ask_admin(host);
}

/// The planning table, its heading and its documents.
fn plan_values(plan: Option<&Found>, document: usize) -> HashMap<String, DialogValue> {
    let (title, rows, mut options) = match plan {
        None => (NO_PLAN.to_string(), Vec::new(), Vec::new()),
        Some(found) => (
            format!("{} · {}", found.kaek, found.summary),
            found.rows.clone(),
            found.documents.iter().map(|d| d.title.clone()).collect(),
        ),
    };
    let selected_index = if document < options.len() { document } else { 0 };
    if options.is_empty() {
        options.push(NONE.to_string());
    }
    HashMap::from([
        (PLAN_TITLE.to_string(), DialogValue::Text(title)),
        (PLAN_TABLE.to_string(), DialogValue::Table(rows)),
        (PLAN_PICK.to_string(), DialogValue::ChoiceOptions { options, selected_index }),
    ])
}

/// Note that these parcels were checked against the zone layers, of which
/// the themes in `failed` did not answer.
pub fn checked(codes: impl Iterator<Item = String>, failed: &[Theme]) {
    let answered: Vec<Theme> = Theme::ALL.into_iter().filter(|t| !failed.contains(t)).collect();
    with_state(|state| {
        for code in codes {
            state.checked.insert(code, answered.clone());
        }
    });
    schedule();
}

/// The area the cadastre stated, or the one the outlines enclose when it
/// stated none.
fn area(parcel: &Drawn) -> f64 {
    if parcel.area > 0.0 {
        return parcel.area;
    }
    // The largest ring is the boundary; the rest are holes in it.
    let areas: Vec<f64> = parcel.rings.iter().map(|r| geom::signed_area(r).abs()).collect();
    let outer = areas.iter().cloned().fold(0.0, f64::max);
    (2.0 * outer - areas.iter().sum::<f64>()).max(0.0)
}

/// Hand an address to the system's browser. The error is a phrase for the
/// user.
pub fn open(url: &str) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let mut command = if cfg!(target_os = "windows") {
        let mut c = Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else if cfg!(target_os = "macos") {
        Command::new("open")
    } else {
        Command::new("xdg-open")
    };
    // The plugin's own output is a line to the host; the browser gets none
    // of it.
    let mut child = command
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    // The opener hands the address on and ends at once; one that fails says
    // so by how it ends. A browser it started itself may keep it alive, and
    // that is not a failure.
    for _ in 0..20 {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(format!("ο μηχανισμός ανοίγματος απέτυχε: {status}")),
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}

/// What every button of the panel says, for the help to be checked against.
#[cfg(test)]
pub fn button_labels() -> Vec<String> {
    fn walk(controls: &[DialogControl], out: &mut Vec<String>) {
        for control in controls {
            match control {
                DialogControl::Button { label, .. } => out.push(label.clone()),
                DialogControl::Row { controls, .. }
                | DialogControl::Column { controls, .. }
                | DialogControl::Fields { controls, .. } => walk(controls, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&layout().controls, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parcel(kaek: &str, handle: u64, area: f64) -> Drawn {
        Drawn {
            kaek: kaek.to_string(),
            area,
            perimeter: 40.0,
            fetched: "2026-12-12".to_string(),
            handles: vec![Handle::new(handle), Handle::new(handle + 1)],
            rings: vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]],
        }
    }

    fn text(values: &HashMap<String, DialogValue>, id: &str) -> String {
        match &values[id] {
            DialogValue::Text(s) => s.clone(),
            other => panic!("{id} is {other:?}"),
        }
    }

    #[test]
    fn the_layout_is_the_same_every_time_it_is_told() {
        // The host keeps the user's place in a panel only while the panel
        // it is told about does not change.
        assert_eq!(layout(), layout());
        assert_eq!(button_labels().len(), 12);
    }

    #[test]
    fn an_empty_drawing_says_so_and_offers_nothing_to_pick() {
        let values = list_values(&[], None);
        assert_eq!(text(&values, SUMMARY), "Κανένα γεωτεμάχιο στο σχέδιο");
        assert_eq!(
            values[PICK],
            DialogValue::ChoiceOptions { options: vec![NONE.to_string()], selected_index: 0 }
        );
        assert_eq!(values[TABLE], DialogValue::Table(Vec::new()));
        // And the particulars are blank, not those of a parcel long gone.
        let facts = fact_values(&State::default());
        assert!(FACTS.iter().all(|(id, _)| text(&facts, id).is_empty()));
    }

    #[test]
    fn the_parcels_are_counted_summed_listed_and_the_picked_one_stays_picked() {
        let parcels = [parcel("060690203004", 100, 618.7), parcel("060690203005", 200, 381.3)];
        let values = list_values(&parcels, Some("060690203005"));
        assert_eq!(text(&values, SUMMARY), "2 γεωτεμάχια · 1.000 τ.μ.");
        assert_eq!(
            values[PICK],
            DialogValue::ChoiceOptions {
                options: vec!["060690203004".into(), "060690203005".into()],
                selected_index: 1,
            }
        );
        assert_eq!(
            values[TABLE],
            DialogValue::Table(vec![
                vec!["060690203004".into(), "619 τ.μ.".into()],
                vec!["060690203005".into(), "381 τ.μ.".into()],
            ])
        );
    }

    #[test]
    fn the_municipality_shows_as_being_asked_for_until_it_is_known() {
        let mut state = State {
            parcels: vec![parcel("060690203004", 100, 618.7)],
            picked: Some("060690203004".into()),
            ..State::default()
        };
        let facts = fact_values(&state);
        assert_eq!(text(&facts, "ktm_area"), "619 τ.μ.");
        assert_eq!(text(&facts, "ktm_perimeter"), "40.00 μ.");
        assert_eq!(text(&facts, "ktm_fetched"), "2026-12-12");
        assert_eq!(text(&facts, "ktm_municipality"), ASKING);

        state.admin.insert(
            "060690203004".into(),
            Admin {
                municipality: "ΔΗΜΟΣ ΑΡΧΑΙΑΣ ΟΛΥΜΠΙΑΣ".into(),
                unit: String::new(),
                community: "Δημοτική Κοινότητα Νεμούτας".into(),
            },
        );
        let facts = fact_values(&state);
        assert_eq!(text(&facts, "ktm_municipality"), "ΔΗΜΟΣ ΑΡΧΑΙΑΣ ΟΛΥΜΠΙΑΣ");
        assert_eq!(text(&facts, "ktm_unit"), NONE);
        assert_eq!(text(&facts, "ktm_community"), "Δημοτική Κοινότητα Νεμούτας");
    }

    #[test]
    fn a_parcel_is_clear_of_zones_only_once_it_has_been_checked() {
        let mut state = State {
            parcels: vec![parcel("060690203004", 100, 618.7)],
            picked: Some("060690203004".into()),
            ..State::default()
        };
        assert_eq!(text(&fact_values(&state), "ktm_forest"), UNCHECKED);

        // The forest layer and Natura answered; the archaeological one did not.
        state.checked.insert("060690203004".into(), vec![Theme::Forest, Theme::Natura]);
        let facts = fact_values(&state);
        assert_eq!(text(&facts, "ktm_forest"), CLEAR);
        assert_eq!(text(&facts, "ktm_natura"), CLEAR);
        assert_eq!(text(&facts, "ktm_archaeology"), UNCHECKED);

        // A zone drawn over the parcel speaks for itself, checked or not.
        state.checked.clear();
        state.zones = vec![DrawnZone {
            kind: ktima_engine::zones::Kind::Forest,
            code: "ΔΑ".into(),
            detail: String::new(),
            identity: "x".into(),
            rings: vec![vec![[5.0, 5.0], [50.0, 5.0], [50.0, 50.0], [5.0, 50.0]]],
        }];
        // The zone takes the 5 × 5 corner of the 10 × 10 parcel.
        let facts = fact_values(&state);
        assert_eq!(text(&facts, "ktm_forest"), "ΔΑ 25%");
        assert_eq!(
            facts[FOREST_TABLE],
            DialogValue::Table(vec![vec![
                "ΔΑ — παλαιά δασική, σήμερα άλλης μορφής".to_string(),
                "25 τ.μ.".to_string(),
                "25%".to_string()
            ]])
        );
        state.zones.clear();
        assert_eq!(fact_values(&state)[FOREST_TABLE], DialogValue::Table(Vec::new()));
    }

    #[test]
    fn the_planning_table_says_whose_it_is_and_offers_its_documents() {
        let empty = plan_values(None, 0);
        assert_eq!(text(&empty, PLAN_TITLE), NO_PLAN);
        assert_eq!(empty[PLAN_TABLE], DialogValue::Table(Vec::new()));

        let found = Found {
            kaek: "151775402005".into(),
            summary: "8 ρυθμίσεις, 2 έγγραφα".into(),
            rows: vec![vec!["Συντελεστής Δόμησης".into(), "ΦΕΚ 769Δ/2003".into()]],
            documents: vec![
                crate::plan::Document { title: "ΦΕΚ 769Δ/2003".into(), url: "https://example.test/a".into() },
                crate::plan::Document { title: "ΦΕΚ 63Α/1940".into(), url: "https://example.test/b".into() },
            ],
            backgrounds: Vec::new(),
        };
        let values = plan_values(Some(&found), 1);
        assert_eq!(text(&values, PLAN_TITLE), "151775402005 · 8 ρυθμίσεις, 2 έγγραφα");
        assert_eq!(values[PLAN_TABLE], DialogValue::Table(found.rows.clone()));
        assert_eq!(
            values[PLAN_PICK],
            DialogValue::ChoiceOptions {
                options: vec!["ΦΕΚ 769Δ/2003".into(), "ΦΕΚ 63Α/1940".into()],
                selected_index: 1,
            }
        );
    }

    #[test]
    fn a_parcel_with_no_stated_area_shows_the_one_its_outline_encloses() {
        let mut p = parcel("060690203004", 100, 0.0);
        p.rings.push(vec![[4.0, 4.0], [6.0, 4.0], [6.0, 6.0], [4.0, 6.0]]);
        assert!((area(&p) - 96.0).abs() < 1e-9);
    }

    #[test]
    fn the_list_moves_to_the_parcel_selected_in_the_drawing() {
        // Handles 100/101 are the first parcel's outline and code, 200/201
        // the second's.
        let parcels = vec![parcel("060690203004", 100, 618.7), parcel("150320612133", 200, 23.2)];
        let one = |h: u64| vec![Handle::new(h)];
        // 300 is the forest map's colour inside the second parcel; 301 a
        // fill left behind by a parcel that is gone.
        let fills = HashMap::from([(Handle::new(300), "150320612133".to_string()), (Handle::new(301), "x".to_string())]);
        assert_eq!(parcels_of(&parcels, &fills, &one(200)), ["150320612133"]);
        assert_eq!(parcels_of(&parcels, &fills, &one(101)), ["060690203004"], "the code inside counts too");
        assert_eq!(parcels_of(&parcels, &fills, &one(300)), ["150320612133"], "and so does the colour");
        assert!(parcels_of(&parcels, &fills, &one(301)).is_empty());
        assert!(parcels_of(&parcels, &fills, &one(999)).is_empty());
        // Both entities of one parcel are one parcel; the order selected is kept.
        let many = [200, 201, 999, 100].map(Handle::new);
        assert_eq!(parcels_of(&parcels, &fills, &many), ["150320612133", "060690203004"]);

        with_state(|state| {
            *state = State { parcels: parcels.clone(), picked: Some("060690203004".into()), ..State::default() }
        });
        assert_eq!(follow(&one(200)), (vec!["150320612133".to_string()], true));
        assert_eq!(picked().as_deref(), Some("150320612133"));
        // The same again moves nothing; nor does a selection with no parcel.
        assert!(!follow(&one(201)).1);
        assert_eq!(follow(&one(999)), (Vec::new(), false));
        assert_eq!(follow(&[]), (Vec::new(), false));
        assert_eq!(picked().as_deref(), Some("150320612133"));
        // Of several, the one selected last.
        assert!(follow(&many).1);
        assert_eq!(picked().as_deref(), Some("060690203004"));
        with_state(|state| *state = State::default());
    }
}
