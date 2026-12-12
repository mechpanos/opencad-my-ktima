//! A window that asks the user something, and what happens with the answer.
//!
//! The host's `show_dialog` opens a window and returns at once; whatever the
//! user answers never reaches the command that opened it. An answer is
//! delivered only to an interactive command — one the host keeps alive while
//! the window is up. So a question is asked by starting such a command, and
//! what to do with the answer is handed to it in advance.

use std::collections::HashMap;

use ocs_plugin_api::dialog::{DialogDef, DialogResponse, DialogValue};
use ocs_plugin_api::host::{CommandStep, HostApi, InteractiveCommand, PluginRequestSender};

use crate::host::Host;

/// What the user filled in, by control.
pub type Answer = HashMap<String, DialogValue>;

type Then = Box<dyn FnOnce(Answer, &Host) + Send>;

struct Ask {
    dialog: DialogDef,
    /// What to do with the answer, and the channel to do it over. Both are
    /// used once.
    then: Option<(Then, Box<dyn PluginRequestSender>)>,
}

/// Show `dialog`. If the user submits it, `then` runs with the answer on a
/// thread of its own; if the user backs out, nothing happens.
pub fn ask(host: &mut dyn HostApi, dialog: DialogDef, then: impl FnOnce(Answer, &Host) + Send + 'static) {
    match host.plugin_request_sender() {
        Some(sender) => host.start_interactive(Box::new(Ask {
            dialog,
            then: Some((Box::new(then), sender)),
        })),
        None => host.push_error(
            "My Ktima: αυτή η έκδοση του προγράμματος δεν δίνει στο πρόσθετο δίαυλο για εργασία στο παρασκήνιο.",
        ),
    }
}

impl InteractiveCommand for Ask {
    fn prompt(&self) -> String {
        self.dialog.title.clone()
    }

    // The window is all there is to this command: a click or an Enter in
    // the drawing while it is up changes nothing.
    fn on_point(&mut self, _pt: [f64; 3]) -> CommandStep {
        CommandStep::NeedPoint
    }

    fn on_enter(&mut self) -> CommandStep {
        CommandStep::NeedPoint
    }

    fn modal_dialog(&self) -> Option<DialogDef> {
        // Asked once: an answered question is not put again.
        self.then.is_some().then(|| self.dialog.clone())
    }

    fn on_dialog_response(&mut self, response: DialogResponse) -> CommandStep {
        if let (DialogResponse::Submitted(answer), Some((then, sender))) = (response, self.then.take()) {
            std::thread::spawn(move || then(answer, &Host::new(sender)));
        }
        self.then = None;
        CommandStep::Done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ocs_plugin_api::ipc::protocol::{PluginRequest, PluginResponse};
    use std::sync::mpsc;

    struct Silent;
    impl PluginRequestSender for Silent {
        fn request(
            &self,
            _req: PluginRequest,
        ) -> Result<PluginResponse, ocs_plugin_api::host::PluginRequestError> {
            Ok(PluginResponse::Ok)
        }
    }

    fn question(then: impl FnOnce(Answer, &Host) + Send + 'static) -> Ask {
        Ask {
            dialog: DialogDef::new("Ερώτηση"),
            then: Some((Box::new(then), Box::new(Silent))),
        }
    }

    #[test]
    fn a_submitted_answer_reaches_what_was_to_be_done_with_it_and_ends_the_command() {
        let (tx, rx) = mpsc::channel();
        let mut ask = question(move |answer, _| tx.send(answer).unwrap());
        assert!(ask.modal_dialog().is_some());
        // Clicks in the drawing do not end it.
        assert!(matches!(ask.on_point([0.0; 3]), CommandStep::NeedPoint));
        assert!(matches!(ask.on_enter(), CommandStep::NeedPoint));

        let answer = Answer::from([("x".to_string(), DialogValue::Text("y".to_string()))]);
        assert!(matches!(
            ask.on_dialog_response(DialogResponse::Submitted(answer.clone())),
            CommandStep::Done
        ));
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap(), answer);
        assert!(ask.modal_dialog().is_none(), "the question is not put twice");
    }

    #[test]
    fn backing_out_does_nothing_and_ends_the_command() {
        let (tx, rx) = mpsc::channel::<Answer>();
        let mut ask = question(move |answer, _| tx.send(answer).unwrap());
        assert!(matches!(ask.on_dialog_response(DialogResponse::Cancelled), CommandStep::Done));
        assert!(rx.recv_timeout(std::time::Duration::from_millis(200)).is_err());
    }
}
