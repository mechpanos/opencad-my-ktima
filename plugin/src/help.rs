//! The help window: how the add-on is used, in the editor itself.
//!
//! Everything the add-on can do is described here, and nowhere else in the
//! program: a command that is added gets its paragraph in this file. A test
//! holds that to account — every button of the ribbon must be named below.

use ocs_plugin_api::dialog::{DialogControl, DialogDef, TextStyle};
use ocs_plugin_api::host::HostApi;

/// One piece of the help text.
enum Part {
    /// The title of a section.
    Heading(&'static str),
    /// A paragraph.
    Text(&'static str),
    /// A command, a button or a row of the list, and what it does.
    Item(&'static str, &'static str),
    /// Small print.
    Note(&'static str),
}

use Part::{Heading, Item, Note, Text};

const HELP: &[Part] = &[
    Text(
        "Το My Ktima φέρνει τα γεωτεμάχια του Κτηματολογίου μέσα στο σχέδιο, σε ΕΓΣΑ87. \
         Κάθε γεωτεμάχιο σχεδιάζεται ως κλειστή πολυγραμμή με τον ΚΑΕΚ γραμμένο μέσα της.",
    ),
    Heading("Γρήγορη εκκίνηση"),
    Text(
        "1. Ανοίξτε ή ξεκινήστε ένα σχέδιο σε ΕΓΣΑ87.\n\
         2. Πατήστε «Με ΚΑΕΚ» στην καρτέλα My Ktima και γράψτε έναν ΚΑΕΚ, π.χ. 060690203004.\n\
         3. Το γεωτεμάχιο σχεδιάζεται στο επίπεδο «ΚΤΗΜΑΤΟΛΟΓΙΟ». Κάντε ZOOM EXTENTS αν δεν το βλέπετε.\n\
         4. Πατήστε «Λίστα» για να δείτε όλα τα γεωτεμάχια του σχεδίου σε πλαϊνό παράθυρο.",
    ),
    Heading("Λήψη γεωτεμαχίων"),
    Item(
        "Με ΚΑΕΚ — KTM_KAEK",
        "Σχεδιάζει τα γεωτεμάχια με τους ΚΑΕΚ που δίνετε. Περισσότεροι από ένας χωρίζονται με κόμμα. \
         Από τη γραμμή εντολών: KTM_KAEK 060690203004.",
    ),
    Item(
        "Με σημείο — KTM_POINT",
        "Κάντε κλικ μέσα σε ένα γεωτεμάχιο και σχεδιάζεται αυτό που βρίσκεται κάτω από το σημείο. \
         Το σημείο γράφεται και με συντεταγμένες: KTM_POINT 287100,4216460.",
    ),
    Item(
        "Με παράθυρο — KTM_WINDOW",
        "Ορίστε δύο απέναντι γωνίες και σχεδιάζονται όλα τα γεωτεμάχια που αγγίζουν το παράθυρο, \
         μέχρι το όριο πλήθους των ρυθμίσεων.",
    ),
    Note(
        "Ένα γεωτεμάχιο που υπάρχει ήδη στο σχέδιο δεν σχεδιάζεται δεύτερη φορά. \
         Κάθε εντολή αναιρείται με ένα βήμα (UNDO).",
    ),
    Heading("Πώς γράφεται ο ΚΑΕΚ"),
    Text(
        "Όπως βολεύει: 060690203004 ή 06 069 02 03 004. Από τον κωδικό μιας οριζόντιας ιδιοκτησίας \
         κρατούνται τα 12 πρώτα ψηφία, δηλαδή το γεωτεμάχιο. Η ειδική μορφή 06069ΕΚ00012 γίνεται \
         δεκτή και με λατινικά EK.",
    ),
    Heading("Η λίστα γεωτεμαχίων"),
    Item(
        "Λίστα — KTM_PANEL",
        "Ανοίγει πλαϊνό παράθυρο με τα γεωτεμάχια του σχεδίου. Πάνω πάνω γράφει το πλήθος και το \
         συνολικό εμβαδόν· στο κάτω μέρος, ο πίνακας «Όλα τα γεωτεμάχια» τα δείχνει όλα με το εμβαδόν τους.",
    ),
    Item(
        "Προσθήκη γεωτεμαχίων: ΚΑΕΚ…, Σημείο, Παράθυρο",
        "Τα τρία κουμπιά ξεκινούν τις εντολές λήψης, όπως και τα κουμπιά της κορδέλας.",
    ),
    Item(
        "Γεωτεμάχιο",
        "Διαλέξτε έναν ΚΑΕΚ από τον κατάλογο και από κάτω εμφανίζονται το εμβαδόν, η περίμετρος και η \
         ημερομηνία λήψης του, καθώς και ο δήμος, η δημοτική ενότητα και η κοινότητα όπου ανήκει \
         (ΕΛΣΤΑΤ 2021). Τα τρία τελευταία ζητούνται από το διαδίκτυο τη στιγμή που διαλέγετε το \
         γεωτεμάχιο· μέχρι να έρθουν, τα πεδία γράφουν «…».",
    ),
    Item("Εστίαση", "Φέρνει το γεωτεμάχιο του καταλόγου στο κέντρο της οθόνης και το επιλέγει."),
    Item("Επιλογή", "Επιλέγει στο σχέδιο τις πολυγραμμές και την ετικέτα του γεωτεμαχίου."),
    Item(
        "Χάρτης",
        "Ανοίγει τον browser σε δορυφορικό χάρτη, στη θέση του γεωτεμαχίου. Η διεύθυνση του χάρτη \
         γράφεται και στη γραμμή εντολών, για αντιγραφή αν ο browser δεν ανοίξει.",
    ),
    Item("Ανανέωση", "Διαβάζει ξανά το σχέδιο και ξαναγράφει τη λίστα."),
    Note(
        "Η λίστα διαβάζεται από το σχέδιο: ό,τι σβηστεί, αναιρεθεί ή επικολληθεί φαίνεται μόνο του. \
         Με πολλά ανοιχτά σχέδια δείχνει εκείνο όπου έτρεξε τελευταία εντολή του My Ktima.",
    ),
    Heading("Ζώνες: δασικά, Natura, αρχαιολογικά"),
    Item(
        "Έλεγχος ζωνών — KTM_ZONES",
        "Ελέγχει τα γεωτεμάχια του σχεδίου απέναντι στον κυρωμένο δασικό χάρτη, στις περιοχές \
         Natura 2000 (SCI και SPA) και στις ζώνες προστασίας, τους αρχαιολογικούς χώρους και τους \
         ιστορικούς τόπους της αρχαιολογικής υπηρεσίας. Για κάθε γεωτεμάχιο γράφει στη γραμμή \
         εντολών τι βρέθηκε και σχεδιάζει τα πολύγωνα που το τέμνουν, στα επίπεδα «ΔΑΣΙΚΟΣ ΧΑΡΤΗΣ», \
         «NATURA 2000» και «ΑΡΧΑΙΟΛΟΓΙΚΕΣ ΖΩΝΕΣ». Για συγκεκριμένα γεωτεμάχια: KTM_ZONES 060690203004. \
         Από τη λίστα, το κουμπί «Έλεγχος ζωνών» ελέγχει το γεωτεμάχιο του καταλόγου.",
    ),
    Item(
        "Κατηγορίες δασικού χάρτη",
        "Δύο γράμματα: τι ήταν η έκταση στις παλαιές αεροφωτογραφίες και τι είναι στις πρόσφατες. \
         Δ = δασική, Χ = χορτολιβαδική, Α = άλλης μορφής. Π στην πρώτη θέση = πράξη της διοίκησης. \
         Η κατηγορία γράφεται μέσα σε κάθε πολύγωνο του δασικού χάρτη.",
    ),
    Item(
        "Στη λίστα",
        "Τα πεδία «Δασικός χάρτης», «Natura 2000» και «Αρχαιολογικά» δείχνουν τι τέμνει το γεωτεμάχιο \
         του καταλόγου. «δεν ελέγχθηκε» σημαίνει ότι δεν έχει γίνει έλεγχος· «καμία ζώνη» ότι έγινε \
         και δεν βρέθηκε τίποτα.",
    ),
    Note(
        "Ο έλεγχος λέει αν ένα γεωτεμάχιο τέμνει μια ζώνη, όχι πόσο μέρος του καλύπτει. Τα όρια \
         προέρχονται από τις δημόσιες υπηρεσίες θέασης και είναι ενδεικτικά· για πράξη χρειάζεται \
         το επίσημο έγγραφο της αρμόδιας υπηρεσίας.",
    ),
    Heading("Πολεοδομικά στοιχεία"),
    Item(
        "Πολεοδομικά — KTM_PLAN",
        "Ρωτά την υπηρεσία χαρτών του ΤΕΕ τι ισχύει στο γεωτεμάχιο και γράφει την απάντηση στη λίστα, \
         στον πίνακα «Πολεοδομικά στοιχεία»: χρήσεις γης, συντελεστή δόμησης, κάλυψη, αρτιότητα, ύψος \
         και ορόφους, οικοδομικό τετράγωνο, όριο οικισμού, ρυθμίσεις εξωαστικού χώρου — ό,τι έχει \
         ψηφιοποιηθεί για την περιοχή. Κάθε ρύθμιση είναι μια γραμμή με το ΦΕΚ που την όρισε, και \
         από κάτω της οι τιμές της. Πάνω από τον πίνακα γράφεται ο ΚΑΕΚ που αφορά. Με ένα γεωτεμάχιο \
         στο σχέδιο αρκεί KTM_PLAN· με περισσότερα, KTM_PLAN 060690203004 ή το κουμπί «Πολεοδομικά» \
         της λίστας.",
    ),
    Item(
        "Άνοιγμα εγγράφου",
        "Κάτω από τον πίνακα, ο κατάλογος «Έγγραφο» έχει τα ΦΕΚ των αποφάσεων και τα διαγράμματά \
         τους. Διαλέξτε ένα και πατήστε «Άνοιγμα εγγράφου»: ανοίγει στον browser, και η διεύθυνσή \
         του γράφεται στη γραμμή εντολών.",
    ),
    Note(
        "Η αναζήτηση γίνεται σε ένα σημείο μέσα στο γεωτεμάχιο. Γεωτεμάχιο που το τέμνει όριο ζώνης \
         μπορεί να υπάγεται και σε άλλες ρυθμίσεις. Τα στοιχεία είναι ενδεικτικά· ισχύει το κείμενο \
         του ΦΕΚ και η βεβαίωση της Υπηρεσίας Δόμησης.",
    ),
    Heading("Ρυθμίσεις"),
    Item(
        "Ρυθμίσεις — KTM_SET",
        "Επίπεδο σχεδίασης, γραφή ή όχι του ΚΑΕΚ, ύψος κειμένου (0 = ανάλογα με το μέγεθος του \
         γεωτεμαχίου), μέγιστο πλήθος ανά παράθυρο και διεύθυνση της υπηρεσίας. \
         Από τη γραμμή εντολών: KTM_SET LAYER όνομα, KTM_SET TEXT 2.5 ή AUTO, KTM_SET LABEL ON ή OFF, \
         KTM_SET MAX 500, KTM_SET URL DEFAULT.",
    ),
    Item(
        "Πληροφορίες — KTM_INFO",
        "Γράφει στη γραμμή εντολών τις εντολές και τις τρέχουσες ρυθμίσεις.",
    ),
    Item("Βοήθεια — KTM_HELP", "Ανοίγει αυτό το παράθυρο."),
    Heading("Τι να έχετε υπόψη"),
    Text(
        "Το σχέδιο πρέπει να είναι σε ΕΓΣΑ87· σημείο εκτός του εθνικού κανάβου δεν αναζητείται. \
         Χρειάζεται σύνδεση στο διαδίκτυο.",
    ),
    Text(
        "Τα περιγράμματα και τα εμβαδά προέρχονται από τη δημόσια υπηρεσία θέασης του Κτηματολογίου. \
         Είναι ενδεικτικά και δεν υποκαθιστούν τοπογραφική αποτύπωση ή επίσημο απόσπασμα.",
    ),
    Heading("Προέλευση"),
    Text(
        "Βασισμένο στο My Ktima του Χρήστου Γεωργακόπουλου, προσφορά στα μέλη του ΤΕΕ Ηλείας: \
         cgeorgako.github.io/my_ktima",
    ),
];

/// The help window.
fn dialog() -> DialogDef {
    let mut dialog = DialogDef::new("Βοήθεια My Ktima").width(620.0);
    for part in HELP {
        let styled = |text: &str, style| DialogControl::StyledText {
            text: text.to_string(),
            style,
            align_h: None,
        };
        dialog = match part {
            Heading(title) => dialog.with_control(styled(title, TextStyle::Heading)),
            Text(text) => dialog.with_control(styled(text, TextStyle::Normal)),
            Item(name, what) => dialog
                .with_control(styled(name, TextStyle::Strong))
                .with_control(styled(what, TextStyle::Normal)),
            Note(text) => dialog.with_control(styled(text, TextStyle::Muted)),
        };
    }
    // One button: there is nothing here to cancel.
    dialog.submit_label("Κλείσιμο").cancel_label("")
}

/// Open the help window.
pub fn show(host: &mut dyn HostApi) {
    host.show_dialog(dialog());
}

/// Every word of the help, for looking things up in it.
#[cfg(test)]
pub fn text() -> String {
    HELP.iter()
        .map(|part| match part {
            Heading(s) | Text(s) | Note(s) => s.to_string(),
            Item(name, what) => format!("{name} {what}"),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ocs_plugin_api::ribbon::{CadModule, RibbonItem};

    #[test]
    fn every_button_of_the_ribbon_is_explained() {
        let help = text();
        for group in crate::ribbon::KtimaModule.ribbon_groups() {
            for item in &group.tools {
                let (RibbonItem::Tool(tool) | RibbonItem::LabeledTool(tool) | RibbonItem::LargeTool(tool)) = item
                else {
                    panic!("a kind of ribbon item the help does not know how to check")
                };
                assert!(help.contains(tool.id), "the help says nothing about {}", tool.id);
                assert!(help.contains(tool.label), "the help does not name the button «{}»", tool.label);
            }
        }
    }

    #[test]
    fn every_button_of_the_list_is_explained() {
        let help = text();
        for label in crate::panel::button_labels() {
            assert!(help.contains(&label), "the help says nothing about the button «{label}»");
        }
    }

    #[test]
    fn the_window_has_one_button_and_says_whose_work_it_builds_on() {
        let dialog = dialog();
        assert_eq!(dialog.submit_label, "Κλείσιμο");
        assert!(dialog.cancel_label.is_empty());
        assert!(text().contains("Χρήστου Γεωργακόπουλου"));
    }
}
