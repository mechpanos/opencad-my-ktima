//! The side panel: the parcels of the drawing, as a list.
//!
//! One row per parcel, with its area. Under it: what the cadastre stated,
//! the municipality it lies in, and three things to do with it — look at it,
//! select it, see it on a map. The municipality is asked for only when the
//! row is opened, since most rows never are.
//!
//! The list is read from the drawing, never kept beside it: a parcel erased,
//! undone or pasted in shows up or goes away at the next reading.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use ocs_plugin_api::dialog::PanelDef;
use ocs_plugin_api::host::{HostApi, HostNotification};
use ocs_plugin_api::scene::{StableId, SurfaceEvent};
use ocs_plugin_api::widget::{WidgetChildren, WidgetPage, WidgetRevision, WidgetRow, WidgetSurface};

use ktima_engine::admin::{self, Admin};
use ktima_engine::{geom, wgs84};

use crate::draw::{self, Drawn};
use crate::host::{self, Host};

pub const PANEL_ID: &str = "myktima_parcels";
const TITLE: &str = "My Ktima";

/// What a row does when it is pressed or opened.
#[derive(Debug, Clone, PartialEq)]
enum Node {
    Refresh,
    /// Start one of the commands that bring parcels in.
    Command(&'static str),
    /// Open: ask which municipality the parcel lies in.
    Admin(String),
    Focus(String),
    Select(String),
    Map(String),
}

// Rows that are always there.
const ROW_SUMMARY: u64 = 1;
const ROW_BY_CODE: u64 = 2;
const ROW_BY_POINT: u64 = 3;
const ROW_BY_WINDOW: u64 = 4;
const ROW_REFRESH: u64 = 5;
const ROW_HELP: u64 = 6;
/// A parcel's rows are numbered from its key times this, so that they stay
/// the same rows — open or closed — from one reading to the next.
const ROWS_PER_PARCEL: u64 = 16;
const SLOT_FACTS: u64 = 1;
const SLOT_ADMIN: u64 = 2;
const SLOT_ADMIN_FIRST: u64 = 3; // three rows: 3, 4, 5
const SLOT_FOCUS: u64 = 6;
const SLOT_SELECT: u64 = 7;
const SLOT_MAP: u64 = 8;

#[derive(Default)]
struct State {
    /// The revision the host holds.
    revision: u64,
    nodes: HashMap<u64, Node>,
    parcels: Vec<Drawn>,
    /// Municipalities already asked for, by parcel code.
    admin: HashMap<String, Admin>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(State::default))
}

/// Tell the host about the panel. Safe to repeat.
pub fn register(host: &mut dyn HostApi) {
    host.register_panel(PanelDef::new(PANEL_ID, TITLE).with_width(300.0));
}

/// Show the panel and bring it up to date.
pub fn show(host: &mut dyn HostApi) {
    register(host);
    host.toggle_panel(PANEL_ID, Some(true));
    schedule();
}

/// Read the drawing again and rewrite the list — soon, and once, however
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

/// What the host tells the plugin, as far as the panel cares.
pub fn on_notification(notification: HostNotification) {
    match notification {
        HostNotification::PanelSurfaceEvent { panel_id, event, .. } if panel_id == PANEL_ID => {
            let (SurfaceEvent::NodeActivated { node } | SurfaceEvent::NodeExpanded { node }) = event
            else {
                return;
            };
            let id = node.0;
            std::thread::spawn(move || {
                if let Some(host) = host::remembered() {
                    act(&host, id);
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
        _ => {}
    }
}

fn refresh(host: &Host) {
    // No drawing reads as no parcels: the list then says how to get some.
    let entities = host.tagged_entities(draw::XDATA_APP).unwrap_or_default();
    let parcels = draw::drawn(&entities);
    with_state(|state| {
        let (mut surface, nodes) = rows(&parcels, &state.admin, state.revision + 1);
        let revision = match host.publish_rows(PANEL_ID, surface.clone()) {
            Ok(revision) => Some(revision),
            // The host is ahead of what was counted here — a panel from an
            // earlier run of the plugin, say. Go one past what it holds.
            Err(Some(held)) => {
                surface.revision = WidgetRevision(held + 1);
                host.publish_rows(PANEL_ID, surface).ok()
            }
            Err(None) => None,
        };
        if let Some(revision) = revision {
            state.revision = revision;
            state.nodes = nodes;
            state.parcels = parcels;
        }
    });
}

fn act(host: &Host, id: u64) {
    let Some(node) = with_state(|state| state.nodes.get(&id).cloned()) else {
        return;
    };
    let parcel = |kaek: &str| {
        with_state(|state| state.parcels.iter().find(|p| p.kaek == kaek).cloned())
    };
    match node {
        Node::Refresh => refresh(host),
        Node::Command(line) => host.command(line),
        Node::Select(kaek) | Node::Focus(kaek) if parcel(&kaek).is_none() => {
            host.error(&format!("My Ktima: το γεωτεμάχιο {kaek} δεν είναι πια στο σχέδιο."));
            refresh(host);
        }
        Node::Select(kaek) => {
            if let Some(p) = parcel(&kaek) {
                host.select(p.handles);
            }
        }
        Node::Focus(kaek) => {
            if let Some(p) = parcel(&kaek) {
                if host.select(p.handles) {
                    host.command("ZOOM OBJECT");
                }
            }
        }
        Node::Map(kaek) => match parcel(&kaek).and_then(|p| geom::label_point(&p.rings)) {
            Some(at) => {
                let (lat, lon) = wgs84::from_egsa87(at);
                let url = format!("https://www.google.com/maps?q={lat:.6},{lon:.6}&t=k");
                if let Err(e) = open(&url) {
                    host.error(&format!("My Ktima: δεν άνοιξε ο χάρτης ({e}). {url}"));
                }
            }
            None => host.error(&format!("My Ktima: το γεωτεμάχιο {kaek} δεν έχει περίγραμμα.")),
        },
        // Opening the row is what asks. Once answered, the rows are there
        // and asking again would only try to add them twice.
        Node::Admin(kaek) => {
            if !with_state(|state| state.admin.contains_key(&kaek)) {
                load_admin(host, id, &kaek, parcel(&kaek));
            }
        }
    }
}

/// Ask which municipality a parcel lies in, and write it under its row.
fn load_admin(host: &Host, row: u64, kaek: &str, parcel: Option<Drawn>) {
    let found = parcel
        .and_then(|p| geom::label_point(&p.rings))
        .ok_or_else(|| "το γεωτεμάχιο δεν έχει περίγραμμα".to_string())
        .and_then(|at| crate::http::get(&admin::url(admin::DEFAULT_ENDPOINT, at)))
        .and_then(|body| admin::parse(&body).map_err(|e| e.to_string()));
    let base = row - SLOT_ADMIN;
    let lines = match &found {
        Ok(admin) => admin_lines(admin),
        Err(e) => {
            host.error(&format!("My Ktima: διοικητική υπαγωγή του {kaek}: {e}"));
            vec!["Δεν ήταν δυνατή η λήψη — δοκιμάστε «Ανανέωση»".to_string()]
        }
    };
    with_state(|state| {
        let page = WidgetPage {
            base_revision: WidgetRevision(state.revision),
            parent: Some(StableId(row)),
            after: None,
            rows: lines
                .into_iter()
                .enumerate()
                .map(|(i, label)| (StableId(base + SLOT_ADMIN_FIRST + i as u64), leaf(label, None)))
                .collect(),
            next: None,
        };
        if let Some(revision) = host.add_rows(PANEL_ID, page) {
            state.revision = revision;
        }
        // A failure is not remembered: the next reading offers the row
        // closed again, and opening it asks again.
        if let Ok(admin) = found {
            state.admin.insert(kaek.to_string(), admin);
        }
    });
}

fn admin_lines(admin: &Admin) -> Vec<String> {
    let lines: Vec<String> = [&admin.municipality, &admin.unit, &admin.community]
        .into_iter()
        .filter(|s| !s.is_empty())
        .cloned()
        .collect();
    if lines.is_empty() {
        vec!["Δεν βρέθηκε δήμος στο σημείο αυτό".to_string()]
    } else {
        lines
    }
}

fn leaf(label: impl Into<String>, action: Option<&str>) -> WidgetRow {
    WidgetRow {
        label: label.into(),
        children: WidgetChildren::Leaf,
        action: action.map(str::to_string),
    }
}

/// The list for these parcels, and what each of its rows does.
fn rows(
    parcels: &[Drawn],
    known: &HashMap<String, Admin>,
    revision: u64,
) -> (WidgetSurface, HashMap<u64, Node>) {
    let mut rows: BTreeMap<StableId, WidgetRow> = BTreeMap::new();
    let mut roots = Vec::new();
    let mut nodes = HashMap::new();
    let mut put = |rows: &mut BTreeMap<StableId, WidgetRow>, id: u64, row: WidgetRow, node: Option<Node>| {
        rows.insert(StableId(id), row);
        if let Some(node) = node {
            nodes.insert(id, node);
        }
        StableId(id)
    };

    let summary = match parcels.len() {
        0 => "Κανένα γεωτεμάχιο στο σχέδιο".to_string(),
        1 => format!("1 γεωτεμάχιο · {}", draw::area_text(area(&parcels[0]))),
        n => format!(
            "{n} γεωτεμάχια · {}",
            draw::area_text(parcels.iter().map(area).sum())
        ),
    };
    roots.push(put(&mut rows, ROW_SUMMARY, leaf(summary, None), None));
    for (id, label, command) in [
        (ROW_BY_CODE, "Προσθήκη με ΚΑΕΚ…", "KTM_KAEK"),
        (ROW_BY_POINT, "Προσθήκη με σημείο", "KTM_POINT"),
        (ROW_BY_WINDOW, "Προσθήκη με παράθυρο", "KTM_WINDOW"),
    ] {
        roots.push(put(&mut rows, id, leaf(label, Some(command)), Some(Node::Command(command))));
    }
    roots.push(put(&mut rows, ROW_REFRESH, leaf("Ανανέωση λίστας", Some("refresh")), Some(Node::Refresh)));
    roots.push(put(&mut rows, ROW_HELP, leaf("Βοήθεια", Some("KTM_HELP")), Some(Node::Command("KTM_HELP"))));

    for parcel in parcels {
        let base = parcel.key() * ROWS_PER_PARCEL;
        let kaek = &parcel.kaek;
        let mut children = Vec::new();

        let mut facts = Vec::new();
        if parcel.perimeter > 0.0 {
            facts.push(format!("Περίμετρος {:.2} μ.", parcel.perimeter));
        }
        if !parcel.fetched.is_empty() {
            facts.push(format!("λήψη {}", parcel.fetched));
        }
        if !facts.is_empty() {
            children.push(put(&mut rows, base + SLOT_FACTS, leaf(facts.join(" · "), None), None));
        }

        let admin_children = match known.get(kaek) {
            Some(admin) => WidgetChildren::Loaded(
                admin_lines(admin)
                    .into_iter()
                    .enumerate()
                    .map(|(i, line)| put(&mut rows, base + SLOT_ADMIN_FIRST + i as u64, leaf(line, None), None))
                    .collect(),
            ),
            None => WidgetChildren::Unloaded,
        };
        children.push(put(
            &mut rows,
            base + SLOT_ADMIN,
            WidgetRow {
                label: "Διοικητική υπαγωγή".to_string(),
                children: admin_children,
                action: None,
            },
            Some(Node::Admin(kaek.clone())),
        ));

        for (slot, label, action, node) in [
            (SLOT_FOCUS, "Εστίαση στο σχέδιο", "focus", Node::Focus(kaek.clone())),
            (SLOT_SELECT, "Επιλογή στο σχέδιο", "select", Node::Select(kaek.clone())),
            (SLOT_MAP, "Άνοιγμα σε χάρτη", "map", Node::Map(kaek.clone())),
        ] {
            children.push(put(&mut rows, base + slot, leaf(label, Some(action)), Some(node)));
        }

        roots.push(put(
            &mut rows,
            base,
            WidgetRow {
                label: format!("{kaek} · {}", draw::area_text(area(parcel))),
                children: WidgetChildren::Loaded(children),
                action: None,
            },
            None,
        ));
    }

    let surface = WidgetSurface {
        revision: WidgetRevision(revision),
        rows,
        roots,
    };
    (surface, nodes)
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

/// Hand an address to the system's browser.
fn open(url: &str) -> std::io::Result<()> {
    let mut command = if cfg!(target_os = "windows") {
        let mut c = std::process::Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else {
        std::process::Command::new("xdg-open")
    };
    command.arg(url).spawn().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ocs_plugin_api::host::Handle;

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

    #[test]
    fn an_empty_drawing_still_offers_the_ways_to_bring_parcels_in() {
        let (surface, nodes) = rows(&[], &HashMap::new(), 1);
        surface.validate().expect("a list the host accepts");
        assert_eq!(surface.rows[&StableId(ROW_SUMMARY)].label, "Κανένα γεωτεμάχιο στο σχέδιο");
        assert_eq!(nodes[&ROW_BY_CODE], Node::Command("KTM_KAEK"));
        assert_eq!(nodes[&ROW_REFRESH], Node::Refresh);
        assert_eq!(nodes[&ROW_HELP], Node::Command("KTM_HELP"));
        assert_eq!(surface.roots.len(), 6);
    }

    #[test]
    fn each_parcel_is_a_row_with_its_area_and_its_three_actions() {
        let parcels = [parcel("060690203004", 100, 618.7), parcel("060690203005", 200, 381.3)];
        let (surface, nodes) = rows(&parcels, &HashMap::new(), 7);
        surface.validate().expect("a list the host accepts");
        assert_eq!(surface.revision, WidgetRevision(7));
        assert_eq!(surface.rows[&StableId(ROW_SUMMARY)].label, "2 γεωτεμάχια · 1.000 τ.μ.");

        let row = &surface.rows[&StableId(100 * ROWS_PER_PARCEL)];
        assert_eq!(row.label, "060690203004 · 619 τ.μ.");
        let WidgetChildren::Loaded(children) = &row.children else {
            panic!("a parcel row has its details under it")
        };
        assert_eq!(children.len(), 5);
        assert_eq!(nodes[&(100 * ROWS_PER_PARCEL + SLOT_FOCUS)], Node::Focus("060690203004".into()));
        assert_eq!(nodes[&(200 * ROWS_PER_PARCEL + SLOT_MAP)], Node::Map("060690203005".into()));
        // Pressing a row is only possible where the row says what it does.
        for (id, row) in &surface.rows {
            assert_eq!(row.action.is_some(), matches!(
                nodes.get(&id.0),
                Some(Node::Refresh | Node::Command(_) | Node::Focus(_) | Node::Select(_) | Node::Map(_))
            ), "row {}", id.0);
        }
    }

    #[test]
    fn the_municipality_waits_to_be_asked_for_and_is_then_kept() {
        let parcels = [parcel("060690203004", 100, 618.7)];
        let admin_row = StableId(100 * ROWS_PER_PARCEL + SLOT_ADMIN);

        let (closed, nodes) = rows(&parcels, &HashMap::new(), 1);
        assert_eq!(closed.rows[&admin_row].children, WidgetChildren::Unloaded);
        assert_eq!(nodes[&admin_row.0], Node::Admin("060690203004".into()));

        let mut known = HashMap::new();
        known.insert(
            "060690203004".to_string(),
            Admin {
                municipality: "ΔΗΜΟΣ ΑΡΧΑΙΑΣ ΟΛΥΜΠΙΑΣ".into(),
                unit: String::new(),
                community: "Δημοτική Κοινότητα Νεμούτας".into(),
            },
        );
        let (open, _) = rows(&parcels, &known, 2);
        open.validate().expect("a list the host accepts");
        let WidgetChildren::Loaded(lines) = &open.rows[&admin_row].children else {
            panic!("a known municipality is written out")
        };
        let labels: Vec<&str> = lines.iter().map(|id| open.rows[id].label.as_str()).collect();
        assert_eq!(labels, ["ΔΗΜΟΣ ΑΡΧΑΙΑΣ ΟΛΥΜΠΙΑΣ", "Δημοτική Κοινότητα Νεμούτας"]);
    }

    #[test]
    fn rows_keep_their_numbers_from_one_reading_to_the_next() {
        let before = [parcel("060690203005", 200, 1.0)];
        let after = [parcel("060690203004", 100, 1.0), parcel("060690203005", 200, 1.0)];
        let (a, _) = rows(&before, &HashMap::new(), 1);
        let (b, _) = rows(&after, &HashMap::new(), 2);
        for (id, row) in &a.rows {
            if id.0 != ROW_SUMMARY {
                assert_eq!(&b.rows[id], row);
            }
        }
    }

    #[test]
    fn a_parcel_with_no_stated_area_shows_the_one_its_outline_encloses() {
        let mut p = parcel("060690203004", 100, 0.0);
        p.rings.push(vec![[4.0, 4.0], [6.0, 4.0], [6.0, 6.0], [4.0, 6.0]]);
        assert!((area(&p) - 96.0).abs() < 1e-9);
    }
}
