//! Collect a point or two in the drawing, then start the lookup.
//!
//! An interactive command is handed nothing but the picked point — no host —
//! so the lookup is started from here on its own thread, over the request
//! channel taken when the command began.

use ocs_plugin_api::host::{CommandStep, InteractiveCommand, PluginRequestSender, PreviewWire};

use crate::work::{self, Job};

pub enum Kind {
    /// One point: the parcel under it.
    Point,
    /// Two corners: every parcel touching the box.
    Window,
}

pub struct Picker {
    kind: Kind,
    first: Option<[f64; 3]>,
    sender: Option<Box<dyn PluginRequestSender>>,
}

impl Picker {
    pub fn new(kind: Kind, sender: Box<dyn PluginRequestSender>) -> Self {
        Picker {
            kind,
            first: None,
            sender: Some(sender),
        }
    }

    fn start(&mut self, job: Job) -> CommandStep {
        if let Some(sender) = self.sender.take() {
            work::spawn(sender, job, work::From::Pick);
        }
        CommandStep::Done
    }
}

impl InteractiveCommand for Picker {
    fn prompt(&self) -> String {
        match (&self.kind, self.first) {
            (Kind::Point, _) => "Σημείο μέσα στο γεωτεμάχιο:".to_string(),
            (Kind::Window, None) => "Πρώτη γωνία παραθύρου:".to_string(),
            (Kind::Window, Some(_)) => "Απέναντι γωνία:".to_string(),
        }
    }

    fn on_point(&mut self, pt: [f64; 3]) -> CommandStep {
        match (&self.kind, self.first) {
            (Kind::Point, _) => self.start(Job::Point([pt[0], pt[1]])),
            (Kind::Window, None) => {
                self.first = Some(pt);
                CommandStep::NeedPoint
            }
            (Kind::Window, Some(a)) => self.start(Job::Window([a[0], a[1]], [pt[0], pt[1]])),
        }
    }

    /// Keep waiting: the host presses Enter after replaying a typed command
    /// line, before the user has had the chance to click.
    fn on_enter(&mut self) -> CommandStep {
        CommandStep::NeedPoint
    }

    fn on_cursor_move(&mut self, pt: [f64; 3]) -> Vec<PreviewWire> {
        match (&self.kind, self.first) {
            (Kind::Window, Some(a)) => vec![vec![
                a,
                [pt[0], a[1], a[2]],
                [pt[0], pt[1], a[2]],
                [a[0], pt[1], a[2]],
                a,
            ]
            .into()],
            _ => Vec::new(),
        }
    }
}
