//! The side panel: the parcel in hand and everything asked about it.
//!
//! The panel is laid out the way the work goes. On top, always in view: how
//! many parcels the drawing has, the buttons that bring more in, the parcel
//! the rest is about, and a line that says what is going on. Under that,
//! one tab per thing an engineer asks of a parcel — its particulars, the
//! zones over it, the planning rules, the backgrounds — each with its one
//! button at the top and its answer right under the button.
//!
//! A drawing with no parcel yet shows only how to bring the first one in.
//!
//! The panel is built from the host's ordinary form controls, so it wears
//! the editor's theme like the editor's own palettes do. Its layout is told
//! to the host once; after that only values are written into it.
//!
//! The list is read from the drawing, never kept beside it: a parcel erased,
//! undone or pasted in shows up or goes away at the next reading.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use ocs_plugin_api::dialog::{ButtonStyle, DialogControl, DialogValue, PanelDef, TableColumnKind};
use ocs_plugin_api::host::{Handle, HostApi, HostNotification};

use ktima_engine::admin::{self, Admin};
use ktima_engine::zones::{Shade, Theme};
use ktima_engine::{geom, wgs84};

use crate::background::{self, Offers};
use crate::draw::{self, Drawn, DrawnZone};
use crate::host::{self, Host};
use crate::plan::{Background, Found};

pub const PANEL_ID: &str = "myktima_parcels";
const TITLE: &str = "My Ktima";

// Controls: what is always in view.
const SUMMARY: &str = "ktm_summary";
const START: &str = "ktm_start";
const ONE: &str = "ktm_one";
const PICK: &str = "ktm_parcel";
const FOCUS: &str = "ktm_focus";
const MAP: &str = "ktm_map";
const STATUS: &str = "ktm_status";
const TABS: &str = "ktm_tabs";
const REFRESH: &str = "ktm_refresh";
/// Buttons that start a command: control, what it says, the command.
///
/// The host runs the command itself. A plugin cannot ask the host to run one
/// of its own commands from a worker — the host does not know the plugin's
/// commands while it is serving the plugin — so these are not presses the
/// panel answers.
const COMMANDS: [(&str, &str, &str); 5] = [
    ("ktm_by_code", "ΚΑΕΚ…", "KTM_KAEK"),
    ("ktm_by_point", "Σημείο", "KTM_POINT"),
    ("ktm_by_window", "Παράθυρο", "KTM_WINDOW"),
    ("ktm_settings", "Ρυθμίσεις…", "KTM_SET"),
    ("ktm_help", "Βοήθεια", "KTM_HELP"),
];

// The tabs, in the order they stand.
const TAB_LABELS: [&str; 4] = ["Στοιχεία", "Ζώνες", "Πολεοδομικά", "Υπόβαθρα"];
pub const TAB_ZONES: usize = 1;
pub const TAB_PLAN: usize = 2;
pub const TAB_BACKGROUNDS: usize = 3;

// Controls of the tab «Στοιχεία».
const TABLE: &str = "ktm_parcels";
/// The particulars of the picked parcel: control and what it is called.
const FACTS: [(&str, &str); 9] = [
    ("ktm_area", "Εμβαδόν"),
    ("ktm_perimeter", "Περίμετρος"),
    ("ktm_municipality", "Δήμος"),
    ("ktm_unit", "Δημ. ενότητα"),
    ("ktm_community", "Κοινότητα"),
    ("ktm_fetched", "Λήψη"),
    ("ktm_forest", "Δασικός χάρτης"),
    ("ktm_natura", "Natura 2000"),
    ("ktm_archaeology", "Αρχαιολογικά"),
];
/// Where the municipality fields sit among the particulars.
const ADMIN_FACTS: std::ops::Range<usize> = 2..5;
/// The particulars shown on the first tab; the rest are what the zones tab
/// found.
const OWN_FACTS: std::ops::Range<usize> = 0..6;
const ZONE_FACTS: std::ops::Range<usize> = 6..9;

// Controls of the tab «Ζώνες».
const ZONES: &str = "ktm_zones";
/// How the forest map shares out the picked parcel.
const FOREST_TABLE: &str = "ktm_forest_table";
const FILL: &str = "ktm_fill";
const TRANSPARENCY: &str = "ktm_transparency";

// Controls of the tab «Πολεοδομικά».
const PLAN: &str = "ktm_plan";
const PLAN_TITLE: &str = "ktm_plan_title";
const PLAN_TABLE: &str = "ktm_plan_table";
const PLAN_PICK: &str = "ktm_plan_document";
const PLAN_OPEN: &str = "ktm_plan_open";
const DOCUMENTS: &str = "ktm_documents";
/// What the planning table is headed with before anything was looked up.
const NO_PLAN: &str = "Πατήστε «Αναζήτηση πολεοδομικών» για το ενεργό γεωτεμάχιο.";

// Controls of the tab «Υπόβαθρα».
const OFFER_LIST: &str = "ktm_offers";
const OFFER_NOTE: &str = "ktm_offers_note";
const OFFER_DETAIL: &str = "ktm_offer_detail";
const PLACE: &str = "ktm_place";

/// What the pick-list and the table say when the drawing has no parcels.
const NONE: &str = "—";
/// What a municipality field says while it is being asked for.
const ASKING: &str = "…";
/// What a zone field says of a parcel that has not been checked.
const UNCHECKED: &str = "δεν ελέγχθηκε";
/// What a zone field says of a parcel that was checked and is clear.
const CLEAR: &str = "καμία ζώνη";
/// What the status line says when nothing is going on.
const READY: &str = "Έτοιμο.";

/// What each control is for, shown when the pointer rests on it: the help,
/// where the question comes up.
const TIPS: [(&str, &str); 18] = [
    ("ktm_by_code", "Γράψτε έναν ή περισσότερους ΚΑΕΚ και τα γεωτεμάχια σχεδιάζονται στη θέση τους."),
    ("ktm_by_point", "Κάντε κλικ μέσα σε ένα γεωτεμάχιο στο σχέδιο και σχεδιάζεται το περίγραμμά του."),
    ("ktm_by_window", "Ορίστε δύο απέναντι γωνίες και σχεδιάζονται όλα τα γεωτεμάχια που αγγίζει το παράθυρο."),
    (
        PICK,
        "Το γεωτεμάχιο για το οποίο δουλεύουν οι καρτέλες από κάτω. Όποιο διαλέξετε εδώ επιλέγεται και στο \
         σχέδιο· και αντίστροφα, κλικ πάνω του στο σχέδιο το φέρνει εδώ.",
    ),
    (FOCUS, "Φέρνει το ενεργό γεωτεμάχιο στο κέντρο της οθόνης και το επιλέγει."),
    (MAP, "Ανοίγει τον browser σε δορυφορικό χάρτη, στη θέση του ενεργού γεωτεμαχίου."),
    (TABLE, "Κλικ σε μια γραμμή κάνει ενεργό το γεωτεμάχιό της· διπλό κλικ το φέρνει και στην οθόνη."),
    (
        ZONES,
        "Ελέγχει το ενεργό γεωτεμάχιο στον κυρωμένο δασικό χάρτη, στις περιοχές Natura 2000 και στις \
         αρχαιολογικές ζώνες, και σχεδιάζει όσες το τέμνουν.",
    ),
    (FOREST_TABLE, "Πόσο μέρος του ενεργού γεωτεμαχίου πιάνει κάθε χαρακτήρας του δασικού χάρτη."),
    (FILL, "Χρωματίζει μέσα σε κάθε γεωτεμάχιο το τμήμα κάθε χαρακτήρα του δασικού χάρτη. Χωρίς το σημάδι, τα χρώματα σβήνονται."),
    (TRANSPARENCY, "Πόσο φαίνεται ό,τι βρίσκεται κάτω από το χρώμα: 0 καθόλου, 90 σχεδόν όλο. Αλλάζει και τα χρώματα που υπάρχουν ήδη."),
    (
        PLAN,
        "Ρωτά την υπηρεσία χαρτών του ΤΕΕ τι ισχύει στο ενεργό γεωτεμάχιο: χρήσεις γης, όροι δόμησης, \
         αποφάσεις και τα ΦΕΚ τους.",
    ),
    (PLAN_PICK, "Τα ΦΕΚ και τα διαγράμματα των αποφάσεων που βρέθηκαν."),
    (PLAN_OPEN, "Ανοίγει στον browser το έγγραφο που είναι διαλεγμένο στον κατάλογο."),
    (OFFER_LIST, "Ό,τι μπορεί να μπει κάτω από το σχέδιο για το ενεργό γεωτεμάχιο. Διπλό κλικ το τοποθετεί."),
    (PLACE, "Κατεβάζει το διαλεγμένο υπόβαθρο και το βάζει ως εικόνα στη θέση του, σε ΕΓΣΑ87."),
    (REFRESH, "Διαβάζει ξανά το σχέδιο. Χρειάζεται σπάνια: η λίστα ενημερώνεται μόνη της."),
    ("ktm_settings", "Επίπεδο σχεδίασης, ετικέτες, όρια και διεύθυνση της υπηρεσίας."),
];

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
    /// The planning rules looked up in this session, by parcel code, and
    /// which of the active parcel's documents the pick-list is on.
    plans: HashMap<String, Found>,
    document: usize,
    /// The fills of the forest map, each with the parcel it lies in.
    fills: HashMap<Handle, String>,
    /// A parcel the list is to move to once it is read from the drawing.
    wanted: Option<String>,
    /// The selection the list last took note of. The same selection seen
    /// again says nothing new: the user may have moved the list on since.
    seen: Vec<Handle>,
    /// The tab in view.
    tab: usize,
    /// The images laid under the drawing, each by what tells it apart.
    placed: Vec<String>,
    /// What the services said there is to lay under a parcel, by its code.
    offers: HashMap<String, Offers>,
    /// The line of the backgrounds list that is picked.
    offer: usize,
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

/// The one button of a tab: what the tab is for, drawn as the thing to
/// press.
fn main_button(id: &str, label: &str) -> DialogControl {
    DialogControl::StyledButton {
        id: id.to_string(),
        label: label.to_string(),
        style: ButtonStyle::Primary,
        action: None,
        align_h: None,
        width: None,
    }
}

fn hint(text: &str) -> DialogControl {
    DialogControl::InfoText {
        text: text.to_string(),
        align_h: None,
    }
}

/// A table for reading: nothing in it is typed into, and a press on one
/// of its rows is reported, where a cell that takes text would keep the
/// press to itself.
fn table(id: &str, label: &str, headers: &[&str]) -> DialogControl {
    DialogControl::TypedTable {
        id: id.to_string(),
        label: Some(label.to_string()),
        headers: headers.iter().map(|h| h.to_string()).collect(),
        rows: Vec::new(),
        allow_add: false,
        allow_delete: false,
        columns: vec![TableColumnKind::ReadOnly; headers.len()],
    }
}

fn page(controls: Vec<DialogControl>) -> DialogControl {
    DialogControl::Column {
        controls,
        align_h: None,
        align_v: None,
    }
}

/// A group of particulars, each a line of name and value.
fn facts(id: &str, title: Option<&str>, which: std::ops::Range<usize>) -> DialogControl {
    DialogControl::Fields {
        id: id.to_string(),
        title: title.map(str::to_string),
        controls: FACTS[which]
            .iter()
            .map(|(id, label)| DialogControl::Text {
                id: id.to_string(),
                label: label.to_string(),
                default: String::new(),
            })
            .collect(),
        collapsed: false,
    }
}

/// The colours of the forest map with the categories they stand for, as a
/// small picture: the key to what the fills in the drawing say.
fn legend() -> String {
    const KEY: [(Shade, &str); 8] = [
        (Shade::Forest, "ΔΔ ΠΔ"),
        (Shade::ForestFromGrass, "ΧΔ"),
        (Shade::ForestLost, "ΔΑ"),
        (Shade::ForestNew, "ΑΔ"),
        (Shade::Grass, "ΧΧ ΠΧ"),
        (Shade::GrassFromForest, "ΔΧ"),
        (Shade::GrassLost, "ΧΑ"),
        (Shade::GrassNew, "ΑΧ"),
    ];
    let mut svg = String::from(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="304" height="38" viewBox="0 0 304 38" font-family="sans-serif" font-size="12">"##,
    );
    for (i, (shade, label)) in KEY.iter().enumerate() {
        let (x, y) = ((i % 4) * 76, (i / 4) * 20);
        let [r, g, b] = draw::shade_colour(*shade);
        svg.push_str(&format!(
            r##"<rect x="{x}" y="{}" width="14" height="12" fill="rgb({r},{g},{b})" stroke="#888888" stroke-width="0.5"/><text x="{}" y="{}" fill="#999999">{label}</text>"##,
            y + 2,
            x + 19,
            y + 12
        ));
    }
    svg.push_str("</svg>");
    svg
}

/// The layout of the panel. It never changes; the host keeps what the user
/// has open and picked for as long as it is told the same thing.
fn layout() -> PanelDef {
    let command = |i: usize| button(COMMANDS[i].0, COMMANDS[i].1, Some(COMMANDS[i].2));
    let tabs = DialogControl::Tabs {
        id: TABS.to_string(),
        labels: TAB_LABELS.iter().map(|l| l.to_string()).collect(),
        pages: vec![
            page(vec![
                facts("ktm_facts", None, OWN_FACTS),
                table(TABLE, "Όλα τα γεωτεμάχια του σχεδίου", &["ΚΑΕΚ", "Εμβαδόν"]),
            ]),
            page(vec![
                main_button(ZONES, "Έλεγχος ζωνών"),
                facts("ktm_zone_facts", None, ZONE_FACTS),
                table(
                    FOREST_TABLE,
                    "Δασικός χαρακτήρας μέσα στο γεωτεμάχιο",
                    &["Χαρακτήρας: τότε → σήμερα", "Εμβαδόν", "%"],
                ),
                DialogControl::Fields {
                    id: "ktm_colours".to_string(),
                    title: Some("Χρώματα δασικού χάρτη".to_string()),
                    controls: vec![
                        DialogControl::Svg {
                            id: "ktm_legend".to_string(),
                            svg: legend(),
                            height: Some(38.0),
                        },
                        DialogControl::Checkbox {
                            id: FILL.to_string(),
                            label: "Γέμισμα".to_string(),
                            default: true,
                        },
                        DialogControl::Slider {
                            id: TRANSPARENCY.to_string(),
                            label: "Διαφάνεια %".to_string(),
                            default: 50.0,
                            min: 0.0,
                            max: 90.0,
                            step: Some(5.0),
                        },
                    ],
                    collapsed: false,
                },
            ]),
            page(vec![
                main_button(PLAN, "Αναζήτηση πολεοδομικών"),
                DialogControl::Label {
                    id: PLAN_TITLE.to_string(),
                    text: NO_PLAN.to_string(),
                    align_h: None,
                },
                // The documents come before the table: the table can run
                // to many rows, and what is under it would have to be
                // scrolled to.
                DialogControl::Fields {
                    id: DOCUMENTS.to_string(),
                    title: Some("ΦΕΚ και διαγράμματα των αποφάσεων".to_string()),
                    controls: vec![
                        DialogControl::Choice {
                            id: PLAN_PICK.to_string(),
                            label: "Έγγραφο".to_string(),
                            options: vec![NONE.to_string()],
                            default_index: 0,
                        },
                        DialogControl::row(vec![button(PLAN_OPEN, "Άνοιγμα στον browser", None)]),
                    ],
                    collapsed: false,
                },
                table(PLAN_TABLE, "Τι ισχύει στο γεωτεμάχιο", &["Ρύθμιση", "Τιμή"]),
            ]),
            page(vec![
                DialogControl::Label {
                    id: OFFER_NOTE.to_string(),
                    text: String::new(),
                    align_h: None,
                },
                DialogControl::ListBox {
                    id: OFFER_LIST.to_string(),
                    label: "Τι υπάρχει".to_string(),
                    options: Vec::new(),
                    default_selected: vec![0],
                    multi_select: false,
                    height: Some(150.0),
                },
                DialogControl::Label {
                    id: OFFER_DETAIL.to_string(),
                    text: String::new(),
                    align_h: None,
                },
                main_button(PLACE, "Τοποθέτηση στο σχέδιο"),
                hint(
                    "Η εικόνα μπαίνει κάτω από το σχέδιο, στη θέση της. Αποθηκεύεται στον φάκελο \
                     «MyKtima-υπόβαθρα», δίπλα στο σχέδιο. Το ✓ δείχνει ό,τι έχει ήδη μπει.",
                ),
            ]),
        ],
        default_index: 0,
    };
    let mut panel = PanelDef::new(PANEL_ID, TITLE)
        .with_width(340.0)
        .with_control(DialogControl::Label {
            id: SUMMARY.to_string(),
            text: "Το σχέδιο δεν έχει ακόμη γεωτεμάχια.".to_string(),
            align_h: None,
        })
        .with_control(DialogControl::Fields {
            id: "ktm_add".to_string(),
            title: Some("Λήψη γεωτεμαχίου από το Κτηματολόγιο".to_string()),
            controls: vec![DialogControl::row(vec![command(0), command(1), command(2)])],
            collapsed: false,
        })
        .with_control(DialogControl::Label {
            id: START.to_string(),
            text: "Ξεκινήστε από εδώ: πατήστε «ΚΑΕΚ…» και γράψτε τον κωδικό ενός γεωτεμαχίου, ή «Σημείο» \
                   και κάντε κλικ μέσα του στο σχέδιο. Το σχέδιο πρέπει να είναι σε ΕΓΣΑ87."
                .to_string(),
            align_h: None,
        })
        .with_control(DialogControl::Fields {
            id: ONE.to_string(),
            title: Some("Ενεργό γεωτεμάχιο".to_string()),
            controls: vec![
                DialogControl::Choice {
                    id: PICK.to_string(),
                    label: "ΚΑΕΚ".to_string(),
                    options: vec![NONE.to_string()],
                    default_index: 0,
                },
                DialogControl::row(vec![button(FOCUS, "Εστίαση", None), button(MAP, "Χάρτης", None)]),
                hint("Αλλάζει και με κλικ σε ένα γεωτεμάχιο στο σχέδιο."),
            ],
            collapsed: false,
        })
        // What is going on is said above the tabs: a long table under it
        // would push it out of sight.
        .with_control(DialogControl::Label {
            id: STATUS.to_string(),
            text: READY.to_string(),
            align_h: None,
        })
        .with_control(tabs)
        .with_control(DialogControl::row(vec![button(REFRESH, "Ανανέωση", None), command(3), command(4)]))
        .with_searchable(PICK)
        .with_sortable_table(TABLE)
        // The words get the room; the numbers need little.
        .with_column_widths(TABLE, vec![3, 2])
        .with_column_widths(FOREST_TABLE, vec![7, 3, 2])
        .with_column_widths(PLAN_TABLE, vec![1, 1]);
    // The particulars are for reading.
    for (id, _) in FACTS {
        panel = panel.with_disabled(id);
    }
    for (id, tip) in TIPS {
        panel = panel.with_tooltip(id, tip);
    }
    panel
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

/// Bring the panel into view on one of its tabs: where the answer to what
/// was just asked is about to be written.
pub fn reveal(host: &Host, tab: usize) {
    let tab = tab.min(TAB_LABELS.len() - 1);
    with_state(|state| state.tab = tab);
    host.update_panel(
        PANEL_ID,
        HashMap::from([(
            TABS.to_string(),
            DialogValue::Choice {
                index: tab,
                text: TAB_LABELS[tab].to_string(),
            },
        )]),
    );
    host.show_panel(PANEL_ID);
}

/// Open the panel on what can be laid under the parcel in hand, and ask
/// the services what that is.
pub fn open_backgrounds(host: &Host) {
    reveal(host, TAB_BACKGROUNDS);
    refresh(host);
}

/// Write a message on the panel's status line. It is the same sentence the
/// command line gets, less the plugin's name in front of it.
pub fn status(host: &Host, message: &str, failed: bool) {
    host.update_panel(PANEL_ID, HashMap::from([(STATUS.to_string(), DialogValue::Text(status_text(message, failed)))]));
}

/// The same, from inside a command, through the host the command was
/// handed.
pub fn say(host: &mut dyn HostApi, message: &str) {
    host.update_panel(PANEL_ID, HashMap::from([(STATUS.to_string(), DialogValue::Text(status_text(message, false)))]));
}

fn status_text(message: &str, failed: bool) -> String {
    let text = message.strip_prefix("My Ktima: ").unwrap_or(message);
    // A sentence of its own starts with a capital.
    let mut letters = text.chars();
    let text = match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect::<String>(),
        None => String::new(),
    };
    // The status line is one or two rows: where a file ended up, and the
    // tail of a long sentence, stay on the command line.
    let text = match text.find(" Αρχείο:") {
        Some(at) => text[..at].to_string(),
        None => text,
    };
    let text = if text.chars().count() > STATUS_LENGTH {
        text.chars().take(STATUS_LENGTH).chain(['…']).collect()
    } else {
        text
    };
    if failed {
        format!("Πρόβλημα: {text}")
    } else {
        text
    }
}

/// The most the status line holds.
const STATUS_LENGTH: usize = 150;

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
            picked_changed(&host);
        }
    });
}

/// Bring the fills of the forest map in line with the settings — once the
/// slider has been still for a moment, not at every step of a drag.
fn schedule_recolour() {
    static LATEST: AtomicU64 = AtomicU64::new(0);
    let mine = LATEST.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        if LATEST.load(Ordering::SeqCst) != mine {
            return;
        }
        if let Some(host) = host::remembered() {
            keep_settings(&host);
            crate::overlay::recolour(&host);
        }
    });
}

/// Save the settings as they stand, saying so only if it fails.
fn keep_settings(host: &Host) {
    let settings = crate::state::settings().clone();
    if let Err(e) = crate::state::save(&settings) {
        host.error(&format!(
            "My Ktima: οι ρυθμίσεις ισχύουν για αυτή τη συνεδρία αλλά δεν αποθηκεύτηκαν ({e})."
        ));
    }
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
/// moved. A selection with no parcel in it leaves the list where it was,
/// and so does one the list has already taken note of: since then the user
/// may have picked another parcel in the list itself, or fetched a new one.
pub fn follow(handles: &[Handle]) -> (Vec<String>, bool) {
    with_state(|state| {
        let codes = parcels_of(&state.parcels, &state.fills, handles);
        if state.seen == handles {
            return (codes, false);
        }
        state.seen = handles.to_vec();
        let moved = match codes.last() {
            Some(last) if state.picked.as_ref() != Some(last) => {
                state.picked = Some(last.clone());
                (state.offer, state.document) = (0, 0);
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
        // Another drawing came in front: the panel is about that one now.
        HostNotification::DocumentOpened { .. }
        | HostNotification::DocumentTabClosed { .. }
        | HostNotification::TabActivated { .. } => schedule(),
        // Whichever way the host says it, the selection is read afresh.
        HostNotification::SelectionChanged { .. }
        | HostNotification::SelectionChangedV4 { .. }
        | HostNotification::SelectionChangedDigest { .. } => schedule_selection(),
        _ => {}
    }
}

/// Take in what the drawing holds: its parcels, zones, fills and images.
fn take(state: &mut State, entities: &[ocs_plugin_api::host::EntityType]) {
    let parcels = draw::drawn(entities);
    state.zones = draw::drawn_zones(entities);
    state.fills = draw::fill_owners(entities);
    state.placed = draw::background_urls(entities);
    // Move to the parcel just looked up; failing that, stay on the one the
    // user was on, if it is still there.
    let before = state.picked.clone();
    let still = [state.wanted.take(), state.picked.take()]
        .into_iter()
        .flatten()
        .find(|code| parcels.iter().any(|p| &p.kaek == code));
    state.picked = still.or_else(|| parcels.first().map(|p| p.kaek.clone()));
    if state.picked != before {
        (state.offer, state.document) = (0, 0);
    }
    state.parcels = parcels;
}

/// Read the drawing through the host a command was handed, so that the
/// command works from what the drawing holds now and not from the last
/// time the panel looked. A drawing that cannot be read leaves what is
/// known as it was.
pub fn sync(host: &mut dyn HostApi) {
    let mut entities = Vec::new();
    let mut offset = 0u64;
    loop {
        let query = format!(r#"{{"xdata_app":"{}","offset":{offset},"limit":5000}}"#, draw::XDATA_APP);
        match host.query_entities(&query) {
            Ok(page) => {
                entities.extend(page.entities);
                match page.next_offset {
                    Some(next) if next > offset => offset = next,
                    _ => break,
                }
            }
            Err(_) => return,
        }
    }
    with_state(|state| {
        // The parcel a lookup asked the list to move to stays asked for:
        // it may not be in the drawing yet.
        let wanted = state.wanted.clone();
        take(state, &entities);
        if state.wanted.is_none() && wanted.as_ref() != state.picked.as_ref() {
            state.wanted = wanted;
        }
    });
}

/// Read the drawing and write the whole panel from it.
fn refresh(host: &Host) {
    // A drawing that cannot be read — the host is busy handing the plugin
    // its first drawing, say — is tried again; one that stays unreadable
    // reads as no parcels.
    let entities = host.drawing(draw::XDATA_APP).unwrap_or_default();
    let (values, any) = with_state(|state| {
        take(state, &entities);
        (all_values(state), !state.parcels.is_empty())
    });
    host.update_panel(PANEL_ID, values);
    // With no parcel in the drawing, the buttons that are about one are
    // greyed out: what is left is how to bring one in.
    for tool in crate::ribbon::NEED_A_PARCEL {
        host.ribbon_enabled(tool, any);
    }
    ask_admin(host);
    load_offers(host);
}

/// The active parcel changed: write what the panel says of it, and fetch
/// what the tab in view shows.
fn picked_changed(host: &Host) {
    let values = with_state(|state| all_values(state));
    host.update_panel(PANEL_ID, values);
    ask_admin(host);
    load_offers(host);
}

/// Every value the panel shows.
fn all_values(state: &State) -> HashMap<String, DialogValue> {
    let mut values = list_values(&state.parcels, state.picked.as_deref());
    values.extend(fact_values(state));
    values.extend(plan_values(active_plan(state), state.document));
    values.extend(offer_values(state));
    values.extend(mode_values(state));
    values
}

/// The parcel the pick-list is on.
fn active(state: &State) -> Option<&Drawn> {
    state.picked.as_ref().and_then(|code| state.parcels.iter().find(|p| &p.kaek == code))
}

/// The planning rules of the active parcel, if they were looked up.
fn active_plan(state: &State) -> Option<&Found> {
    state.picked.as_ref().and_then(|code| state.plans.get(code))
}

/// The summary line, the pick-list and the table.
fn list_values(parcels: &[Drawn], picked: Option<&str>) -> HashMap<String, DialogValue> {
    let summary = match parcels.len() {
        0 => "Το σχέδιο δεν έχει ακόμη γεωτεμάχια.".to_string(),
        1 => format!("1 γεωτεμάχιο στο σχέδιο · {}", draw::area_text(area(&parcels[0]))),
        n => format!("{n} γεωτεμάχια στο σχέδιο · {}", draw::area_text(parcels.iter().map(area).sum())),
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

/// What shows and what can be pressed: a drawing with no parcel shows how
/// to bring the first one in and nothing that needs one.
fn mode_values(state: &State) -> HashMap<String, DialogValue> {
    let any = !state.parcels.is_empty();
    let plan = active_plan(state);
    let documents = plan.is_some_and(|plan| !plan.documents.is_empty());
    let forest = active(state).is_some_and(|p| !draw::forest_shares(&p.rings, &state.zones).is_empty());
    let (fill, transparency) = {
        let settings = crate::state::settings();
        (settings.forest_fill, settings.fill_transparency)
    };
    let mut values = HashMap::from([
        (format!("{START}:visible"), DialogValue::Visible(!any)),
        (format!("{ONE}:visible"), DialogValue::Visible(any)),
        (format!("{TABS}:visible"), DialogValue::Visible(any)),
        // What has nothing to show yet is not shown: an empty table reads
        // as "nothing found", which is not what "not asked yet" means.
        (format!("{PLAN_TABLE}:visible"), DialogValue::Visible(plan.is_some())),
        (format!("{DOCUMENTS}:visible"), DialogValue::Visible(documents)),
        (format!("{FOREST_TABLE}:visible"), DialogValue::Visible(forest)),
        (format!("{PLAN_OPEN}:enabled"), DialogValue::Enabled(documents)),
        (FILL.to_string(), DialogValue::Bool(fill)),
        (TRANSPARENCY.to_string(), DialogValue::Number(transparency as f64)),
        (format!("{TRANSPARENCY}:enabled"), DialogValue::Enabled(fill)),
    ]);
    for id in [FOCUS, MAP, ZONES, PLAN, PLACE] {
        values.insert(format!("{id}:enabled"), DialogValue::Enabled(any));
    }
    values
}

/// What can be laid under the active parcel, and what is known of it.
fn offer_values(state: &State) -> HashMap<String, DialogValue> {
    let (options, note, detail): (Vec<String>, String, String) = match active(state) {
        None => (Vec::new(), String::new(), String::new()),
        Some(parcel) => {
            let known = state.offers.get(&parcel.kaek);
            let old = known.map(|offers| offers.old).unwrap_or(background::Covered::Unknown);
            let list = known.map(Offers::list).unwrap_or_else(|| background::offers(&[]));
            let lines = list
                .iter()
                .enumerate()
                .map(|(i, offer)| background::line(i + 1, offer, &parcel.rings, old, &state.placed))
                .collect();
            let detail = list
                .get(state.offer.min(list.len().saturating_sub(1)))
                .map(|offer| background::detail(offer, &parcel.rings, old, &state.placed))
                .unwrap_or_default();
            (lines, background::summary(&parcel.kaek, known), detail)
        }
    };
    let selected_index = state.offer.min(options.len().saturating_sub(1));
    HashMap::from([
        (OFFER_LIST.to_string(), DialogValue::ChoiceOptions { options, selected_index }),
        (OFFER_NOTE.to_string(), DialogValue::Text(note)),
        (OFFER_DETAIL.to_string(), DialogValue::Text(detail)),
    ])
}

/// Ask the services what can be laid under the active parcel, if the tab
/// that shows it is in view and they have not been asked yet.
fn load_offers(host: &Host) {
    let wanted = with_state(|state| {
        if state.tab != TAB_BACKGROUNDS {
            return None;
        }
        let parcel = active(state)?;
        if state.offers.contains_key(&parcel.kaek) {
            return None;
        }
        // What a planning lookup already found for this parcel need not be
        // asked for again.
        let known = state.plans.get(&parcel.kaek).map(|plan| plan.backgrounds.clone());
        Some((parcel.clone(), known))
    });
    let Some((parcel, known)) = wanted else {
        return;
    };
    let Some(at) = geom::label_point(&parcel.rings) else {
        return;
    };
    let found = background::look_up(at, known);
    let values = with_state(|state| {
        state.offers.insert(parcel.kaek.clone(), found);
        offer_values(state)
    });
    host.update_panel(PANEL_ID, values);
}

/// The particulars of the picked parcel.
fn fact_values(state: &State) -> HashMap<String, DialogValue> {
    let parcel = active(state);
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
                    let name = match ktima_engine::zones::forest_change(&share.code) {
                        Some(change) => format!("{} · {change}", share.code),
                        None => share.code.clone(),
                    };
                    vec![name, draw::area_text(share.area), draw::percent(share.area, whole)]
                })
                .collect();
            [
                draw::area_text(area(p)),
                if p.perimeter > 0.0 { format!("{:.2} μ.", p.perimeter) } else { NONE.to_string() },
                municipality,
                unit,
                community,
                if p.fetched.is_empty() { NONE.to_string() } else { p.fetched.clone() },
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

/// Make the parcel with this code — or, failing that, the one at this
/// place in the list — the active one. A pick that matches nothing leaves
/// the panel where it was. Returns whether there is such a parcel.
fn pick(code: &str, index: usize) -> bool {
    with_state(|state| {
        // By what the entry says; by where it stands if the list on screen
        // is a moment behind the drawing.
        let chosen = state
            .parcels
            .iter()
            .find(|p| p.kaek == code)
            .or_else(|| state.parcels.get(index))
            .map(|p| p.kaek.clone());
        match chosen {
            Some(code) => {
                if state.picked.as_ref() != Some(&code) {
                    (state.offer, state.document) = (0, 0);
                }
                state.picked = Some(code);
                true
            }
            None => false,
        }
    })
}

/// Select a parcel in the drawing: the one that is active is the one that
/// is lit. The list takes its own doing for seen, so that the selection
/// coming back as news does not move it.
fn select(host: &Host, parcel: &Drawn) -> bool {
    with_state(|state| state.seen = parcel.handles.clone());
    host.select(parcel.handles.clone())
}

/// Select the active parcel in the drawing and bring it to the middle of
/// the screen.
fn focus(host: &Host, parcel: &Drawn) {
    if select(host, parcel) {
        host.command("ZOOM OBJECT");
    }
}

/// The parcel picked in the list is shown in the drawing too.
fn picked_in_the_list(host: &Host) -> Option<Drawn> {
    let parcel = with_state(|state| active(state).cloned())?;
    select(host, &parcel);
    picked_changed(host);
    Some(parcel)
}

fn act(host: &Host, control: &str, action: &str, value: Option<DialogValue>) {
    // What is picked, turned, ticked or dragged.
    match (control, &value) {
        (PICK, Some(DialogValue::Choice { index, text })) => {
            if pick(text, *index) {
                picked_in_the_list(host);
            }
            return;
        }
        // A row of the table of all parcels: a press makes its parcel the
        // active one, a second press brings it to the screen as well.
        (TABLE, Some(DialogValue::Choice { index, text })) => {
            if pick(text, *index) {
                if let Some(parcel) = picked_in_the_list(host) {
                    if action == "activate" {
                        focus(host, &parcel);
                    }
                }
            }
            return;
        }
        (TABS, Some(DialogValue::Choice { index, .. })) => {
            with_state(|state| state.tab = *index);
            load_offers(host);
            return;
        }
        (PLAN_PICK, Some(DialogValue::Choice { index, .. })) => {
            with_state(|state| state.document = *index);
            return;
        }
        (OFFER_LIST, Some(DialogValue::Choice { index, .. })) => {
            let values = with_state(|state| {
                state.offer = *index;
                offer_values(state)
            });
            // What the row had no room for shows under the list.
            host.update_panel(
                PANEL_ID,
                HashMap::from([(OFFER_DETAIL.to_string(), values[OFFER_DETAIL].clone())]),
            );
            if action == "double_click" {
                place_offer(host);
            }
            return;
        }
        (FILL, Some(DialogValue::Bool(on))) => {
            crate::state::settings().forest_fill = *on;
            keep_settings(host);
            host.update_panel(
                PANEL_ID,
                HashMap::from([(format!("{TRANSPARENCY}:enabled"), DialogValue::Enabled(*on))]),
            );
            crate::overlay::recolour(host);
            return;
        }
        (TRANSPARENCY, Some(DialogValue::Number(percent))) => {
            if percent.is_finite() {
                crate::state::settings().fill_transparency = percent.round().clamp(0.0, 90.0) as u8;
                schedule_recolour();
            }
            return;
        }
        _ => {}
    }
    if action != "click" {
        return;
    }
    if control == PLAN_OPEN {
        let document =
            with_state(|state| active_plan(state).and_then(|plan| plan.documents.get(state.document).cloned()));
        match document {
            None => host.info("My Ktima: δεν υπάρχει έγγραφο να ανοίξει. Πατήστε πρώτα «Αναζήτηση πολεοδομικών»."),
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
        host.info("My Ktima: η λίστα διαβάστηκε ξανά από το σχέδιο.");
        return;
    }
    let Some(parcel) = with_state(|state| active(state).cloned()) else {
        host.info("My Ktima: δεν υπάρχει γεωτεμάχιο στο σχέδιο. Φέρτε ένα με ΚΑΕΚ, σημείο ή παράθυρο.");
        return;
    };
    match control {
        ZONES => crate::overlay::run(host, Some(vec![parcel.kaek]), &crate::http::get),
        PLAN => crate::plan::run(host, Some(parcel.kaek), &crate::http::get),
        PLACE => place_offer(host),
        FOCUS => focus(host, &parcel),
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

/// Lay the picked line of the backgrounds list under the active parcel.
fn place_offer(host: &Host) {
    let chosen = with_state(|state| {
        let parcel = active(state)?;
        let list = state
            .offers
            .get(&parcel.kaek)
            .map(Offers::list)
            .unwrap_or_else(|| background::offers(&[]));
        Some((parcel.clone(), list.get(state.offer).cloned()?))
    });
    match chosen {
        Some((parcel, offer)) => background::lay(host, &offer, &parcel.kaek, &parcel.rings),
        None => host.info("My Ktima: διαλέξτε πρώτα ένα υπόβαθρο από τον κατάλογο."),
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
        None => active(state).or(state.parcels.first()).cloned().ok_or_else(|| {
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
    with_state(|state| state.plans.get(kaek).map(|plan| plan.backgrounds.clone()))
}

/// Write the planning rules just looked up into the panel and bring the
/// panel into view on them.
pub fn show_plan(host: &Host, found: Found) {
    let values = with_state(|state| {
        // The table is about this parcel; the rest of the panel follows it.
        if state.parcels.iter().any(|p| p.kaek == found.kaek) {
            if state.picked.as_ref() != Some(&found.kaek) {
                state.offer = 0;
            }
            state.picked = Some(found.kaek.clone());
        }
        // The lookup found the parcel's diagrams too: the backgrounds tab
        // takes them from here the next time it asks.
        state.offers.remove(&found.kaek);
        state.plans.insert(found.kaek.clone(), found);
        state.document = 0;
        all_values(state)
    });
    host.update_panel(PANEL_ID, values);
    reveal(host, TAB_PLAN);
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
                DialogControl::Button { label, .. } | DialogControl::StyledButton { label, .. } => {
                    out.push(label.clone())
                }
                DialogControl::Row { controls, .. }
                | DialogControl::Column { controls, .. }
                | DialogControl::Fields { controls, .. } => walk(controls, out),
                DialogControl::Tabs { pages, .. } => walk(pages, out),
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

    /// The id of every control of the panel, wherever it sits.
    fn ids() -> Vec<String> {
        fn walk(controls: &[DialogControl], out: &mut Vec<String>) {
            for control in controls {
                if let Some(id) = control.id() {
                    out.push(id.to_string());
                }
                match control {
                    DialogControl::Row { controls, .. }
                    | DialogControl::Column { controls, .. }
                    | DialogControl::Fields { controls, .. } => walk(controls, out),
                    DialogControl::Tabs { pages, .. } => walk(pages, out),
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        walk(&layout().controls, &mut out);
        out
    }

    #[test]
    fn every_control_has_one_id_and_every_button_says_what_it_is_for() {
        let ids = ids();
        let mut once = ids.clone();
        once.sort();
        once.dedup();
        assert_eq!(once.len(), ids.len(), "two controls share an id");

        let panel = layout();
        // A tip is about a control that exists.
        for (id, tip) in TIPS {
            assert!(ids.iter().any(|i| i == id), "a tip for {id}, which is not in the panel");
            assert!(tip.ends_with('.'), "the tip of {id} is not a sentence");
        }
        // And no button is left to be guessed at.
        fn buttons(controls: &[DialogControl], out: &mut Vec<String>) {
            for control in controls {
                match control {
                    DialogControl::Button { id, .. } | DialogControl::StyledButton { id, .. } => out.push(id.clone()),
                    DialogControl::Row { controls, .. }
                    | DialogControl::Column { controls, .. }
                    | DialogControl::Fields { controls, .. } => buttons(controls, out),
                    DialogControl::Tabs { pages, .. } => buttons(pages, out),
                    _ => {}
                }
            }
        }
        let mut pressed = Vec::new();
        buttons(&panel.controls, &mut pressed);
        for id in pressed.iter().filter(|id| id.as_str() != "ktm_help") {
            assert!(panel.tooltips.contains_key(id), "the button {id} has no tip");
        }
        // The particulars are for reading, not for typing in.
        for (id, _) in FACTS {
            assert!(panel.disabled.iter().any(|d| d == id), "{id} can be typed in");
        }
    }

    #[test]
    fn a_drawing_with_no_parcel_shows_how_to_bring_one_in_and_nothing_that_needs_one() {
        let empty = mode_values(&State::default());
        assert_eq!(empty[&format!("{START}:visible")], DialogValue::Visible(true));
        assert_eq!(empty[&format!("{ONE}:visible")], DialogValue::Visible(false));
        assert_eq!(empty[&format!("{TABS}:visible")], DialogValue::Visible(false));
        for id in [FOCUS, MAP, ZONES, PLAN, PLACE] {
            assert_eq!(empty[&format!("{id}:enabled")], DialogValue::Enabled(false), "{id}");
        }

        let state = State {
            parcels: vec![parcel("060690203004", 100, 618.7)],
            picked: Some("060690203004".into()),
            ..State::default()
        };
        let one = mode_values(&state);
        assert_eq!(one[&format!("{START}:visible")], DialogValue::Visible(false));
        assert_eq!(one[&format!("{ONE}:visible")], DialogValue::Visible(true));
        assert_eq!(one[&format!("{TABS}:visible")], DialogValue::Visible(true));
        assert_eq!(one[&format!("{ZONES}:enabled")], DialogValue::Enabled(true));
        // Nothing was asked yet: no table of rules, no documents, no shares.
        assert_eq!(one[&format!("{PLAN_TABLE}:visible")], DialogValue::Visible(false));
        assert_eq!(one[&format!("{DOCUMENTS}:visible")], DialogValue::Visible(false));
        assert_eq!(one[&format!("{FOREST_TABLE}:visible")], DialogValue::Visible(false));
        assert_eq!(one[&format!("{PLAN_OPEN}:enabled")], DialogValue::Enabled(false));
    }

    #[test]
    fn the_status_line_is_the_message_as_a_short_sentence_of_its_own() {
        assert_eq!(status_text("My Ktima: αναζήτηση στο Κτηματολόγιο…", false), "Αναζήτηση στο Κτηματολόγιο…");
        assert_eq!(status_text("My Ktima: έλεγχος ζωνών…", true), "Πρόβλημα: Έλεγχος ζωνών…");
        // Where a file ended up stays on the command line.
        assert_eq!(
            status_text("My Ktima: η αεροφωτογραφία τοποθετήθηκε (89 × 99 μ.). Αρχείο: /home/x/a.jpg", false),
            "Η αεροφωτογραφία τοποθετήθηκε (89 × 99 μ.)."
        );
        let long = format!("My Ktima: {}", "α".repeat(400));
        assert_eq!(status_text(&long, false).chars().count(), STATUS_LENGTH + 1);
        assert_eq!(status_text("", false), "");
    }

    #[test]
    fn the_backgrounds_tab_lists_what_can_be_laid_under_the_active_parcel() {
        let none = offer_values(&State::default());
        assert_eq!(none[OFFER_LIST], DialogValue::ChoiceOptions { options: Vec::new(), selected_index: 0 });
        assert_eq!(text(&none, OFFER_NOTE), "");

        let mut state = State {
            parcels: vec![parcel("060690203004", 100, 618.7)],
            picked: Some("060690203004".into()),
            ..State::default()
        };
        // Before the services answer: the photographs, and a word that the
        // rest is being asked for.
        let before = offer_values(&state);
        let DialogValue::ChoiceOptions { options, .. } = &before[OFFER_LIST] else { panic!("not a list") };
        assert_eq!(options.len(), 2);
        assert!(text(&before, OFFER_NOTE).starts_with("Αναζήτηση υποβάθρων"));

        state.offers.insert(
            "060690203004".into(),
            Offers {
                old: background::Covered::No,
                diagrams: Ok(vec![Background { title: "63Α/1940 · 1:2000".into(), url: "https://example.test/a.tif".into() }]),
            },
        );
        state.placed = vec!["https://example.test/a.tif".into()];
        state.offer = 2;
        let after = offer_values(&state);
        assert_eq!(
            after[OFFER_LIST],
            DialogValue::ChoiceOptions {
                options: vec![
                    "1. Αεροφωτογραφία πρόσφατης λήψης".into(),
                    "2. Αεροφωτογραφία 1945–1960 · δεν υπάρχει εδώ".into(),
                    "3. ΦΕΚ 63Α/1940 · 1:2000 ✓".into(),
                ],
                selected_index: 2,
            }
        );
        assert!(text(&after, OFFER_NOTE).contains("1 διάγραμμα απόφασης"));
        assert_eq!(text(&after, OFFER_DETAIL), "Διάγραμμα απόφασης 63Α/1940 · 1:2000. Είναι ήδη στο σχέδιο.");
    }

    #[test]
    fn the_legend_is_a_picture_of_every_shade_with_its_categories() {
        let svg = legend();
        assert!(svg.starts_with("<svg") && svg.ends_with("</svg>"));
        assert_eq!(svg.matches("<rect").count(), 8);
        for label in ["ΔΔ ΠΔ", "ΔΑ", "ΑΔ", "ΧΧ ΠΧ", "ΑΧ"] {
            assert!(svg.contains(&format!(">{label}<")), "{label}");
        }
    }

    #[test]
    fn an_empty_drawing_says_so_and_offers_nothing_to_pick() {
        let values = list_values(&[], None);
        assert_eq!(text(&values, SUMMARY), "Το σχέδιο δεν έχει ακόμη γεωτεμάχια.");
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
        assert_eq!(text(&values, SUMMARY), "2 γεωτεμάχια στο σχέδιο · 1.000 τ.μ.");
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
                "ΔΑ · δασική → άλλη".to_string(),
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
        // A selection already taken note of does not undo a pick made in
        // the list since: it is the same news twice.
        assert!(pick("060690203004", 0));
        assert_eq!(follow(&one(201)), (vec!["150320612133".to_string()], false));
        assert_eq!(picked().as_deref(), Some("060690203004"));
        assert!(pick("150320612133", 0));
        assert_eq!(follow(&one(999)), (Vec::new(), false));
        assert_eq!(follow(&[]), (Vec::new(), false));
        assert_eq!(picked().as_deref(), Some("150320612133"));
        // Of several, the one selected last.
        assert!(follow(&many).1);
        assert_eq!(picked().as_deref(), Some("060690203004"));

        // A row of the table of all parcels picks by its code, and by its
        // place when the code is not one of the drawing's.
        assert!(pick("150320612133", 0));
        assert_eq!(picked().as_deref(), Some("150320612133"));
        assert!(pick("—", 0));
        assert_eq!(picked().as_deref(), Some("060690203004"));
        assert!(!pick("—", 7));
        assert_eq!(picked().as_deref(), Some("060690203004"));

        // What was looked up for one parcel shows while that parcel is the
        // active one, and comes back when it is again.
        let found = Found {
            kaek: "060690203004".into(),
            summary: "1 ρύθμιση".into(),
            rows: vec![vec!["Χρήση".into(), "Κατοικία".into()]],
            documents: Vec::new(),
            backgrounds: Vec::new(),
        };
        with_state(|state| {
            state.plans.insert(found.kaek.clone(), found.clone());
            assert_eq!(text(&all_values(state), PLAN_TITLE), "060690203004 · 1 ρύθμιση");
            assert_eq!(mode_values(state)[&format!("{PLAN_TABLE}:visible")], DialogValue::Visible(true));
        });
        assert!(pick("150320612133", 0));
        with_state(|state| {
            assert_eq!(text(&all_values(state), PLAN_TITLE), NO_PLAN);
            assert_eq!(mode_values(state)[&format!("{PLAN_TABLE}:visible")], DialogValue::Visible(false));
        });
        assert_eq!(known_backgrounds("060690203004"), Some(Vec::new()));
        assert_eq!(known_backgrounds("150320612133"), None);
        with_state(|state| *state = State::default());
    }
}
