//! The host, as seen from a worker thread.
//!
//! A lookup waits on the network for seconds. Done inside `dispatch` it would
//! hold the editor still for that long, so every command hands its work to a
//! thread and returns. The thread reaches the drawing through the request
//! channel the host gives each plugin; the host answers those requests from
//! its own timer, against the real document.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use ocs_plugin_api::dialog::DialogValue;
use ocs_plugin_api::host::acadrust::types::Color;
use ocs_plugin_api::host::{DrawOrderPlacement, EntityType, Handle, HostApi, LayerConfig, PluginRequestSender};
use ocs_plugin_api::ipc::protocol::{PluginRequest, PluginResponse};

pub struct Host {
    sender: Arc<dyn PluginRequestSender>,
}

/// The channel of the drawing a command last ran on.
///
/// What the panel does on its own — answering a click on one of its rows,
/// following a change of the drawing — starts from a notification, and a
/// notification comes with no way back to the host. It uses the channel of
/// the last command instead.
static CHANNEL: Mutex<Option<Arc<dyn PluginRequestSender>>> = Mutex::new(None);

/// Keep the channel of the drawing `host` stands for.
pub fn remember(host: &dyn HostApi) {
    if let Some(sender) = host.plugin_request_sender() {
        *CHANNEL.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::from(sender));
    }
}

/// The host, through the channel last remembered.
pub fn remembered() -> Option<Host> {
    let sender = CHANNEL.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
    Some(Host { sender })
}

impl Host {
    pub fn new(sender: Box<dyn PluginRequestSender>) -> Self {
        Host {
            sender: Arc::from(sender),
        }
    }

    fn send(&self, request: PluginRequest) -> Option<PluginResponse> {
        self.sender.request(request).ok()
    }

    /// Tell the user something: on the command line, and on the status
    /// line of the list, which is where they are looking when they have
    /// just pressed one of its buttons.
    pub fn info(&self, message: &str) {
        self.send(PluginRequest::PushInfo(message.to_string()));
        crate::panel::status(self, message, false);
    }

    /// Tell the user something went wrong, in the same two places.
    pub fn error(&self, message: &str) {
        self.send(PluginRequest::PushError(message.to_string()));
        crate::panel::status(self, message, true);
    }

    /// Grey a button of the ribbon out, or bring it back.
    pub fn ribbon_enabled(&self, tool: &str, enabled: bool) {
        self.send(PluginRequest::SetRibbonEnabled {
            tool_id: tool.to_string(),
            enabled,
        });
    }

    /// Make sure a layer exists. An existing layer is left exactly as it is.
    pub fn ensure_layer(&self, name: &str) {
        self.send(PluginRequest::AddLayer(LayerConfig {
            name: name.to_string(),
            ..LayerConfig::default()
        }));
    }

    /// Make sure a layer exists, giving it a colour when it is created here.
    /// An existing layer is left exactly as it is.
    pub fn ensure_layer_coloured(&self, name: &str, colour: u8) {
        self.send(PluginRequest::AddLayer(LayerConfig {
            name: name.to_string(),
            color: Some(Color::Index(colour)),
            ..LayerConfig::default()
        }));
    }

    /// Every entity carrying XDATA of `app`, at the start of a piece of work.
    ///
    /// A worker is started from a command, and the command may only just
    /// have come back from a window or a pick. Until it has fully returned,
    /// the host answers this plugin with a stand-in that has no drawing
    /// behind it: the first reading can fail for that reason alone. It is
    /// tried again for a second or so before the drawing is given up on.
    pub fn drawing(&self, app: &str) -> Option<Vec<EntityType>> {
        for wait in [0u64, 150, 250, 250, 250, 250] {
            std::thread::sleep(std::time::Duration::from_millis(wait));
            if let Some(entities) = self.tagged_entities(app) {
                return Some(entities);
            }
        }
        None
    }

    /// Every entity carrying XDATA of `app`, or `None` when the drawing could
    /// not be read.
    pub fn tagged_entities(&self, app: &str) -> Option<Vec<EntityType>> {
        let mut out = Vec::new();
        let mut offset = 0u64;
        loop {
            let query = format!(r#"{{"xdata_app":"{app}","offset":{offset},"limit":5000}}"#);
            match self.send(PluginRequest::QueryEntities { query })? {
                PluginResponse::EntityPage(Ok(page)) => {
                    out.extend(page.entities);
                    match page.next_offset {
                        Some(next) if next > offset => offset = next,
                        _ => return Some(out),
                    }
                }
                _ => return None,
            }
        }
    }

    /// Add entities as one undo step. Returns how many the host took.
    pub fn add(&self, label: &str, entities: Vec<EntityType>) -> usize {
        if entities.is_empty() {
            return 0;
        }
        // A group, not a plain undo mark: these requests reach the host one
        // by one from a worker thread, and only a group holds a step open
        // across messages.
        self.send(PluginRequest::BeginUndoGroup {
            label: label.to_string(),
        });
        let added = match self.send(PluginRequest::AddEntities(entities)) {
            // The host answers with a handle for each entity, and a null
            // one for each it refused.
            Some(PluginResponse::Handles(handles)) => handles.iter().filter(|h| !h.is_null()).count(),
            _ => 0,
        };
        self.send(PluginRequest::EndUndoGroup);
        self.send(PluginRequest::SetDirty);
        self.send(PluginRequest::BumpGeometry);
        added
    }

    /// Change where entities draw among the others of the drawing.
    pub fn draw_order(&self, handles: Vec<Handle>, placement: DrawOrderPlacement) -> bool {
        matches!(
            self.send(PluginRequest::SetDrawOrder { handles, placement }),
            Some(PluginResponse::SetDrawOrderResult(Ok(())))
        )
    }

    /// Add entities that belong under everything else — an image laid
    /// under the drawing — as one undo step. Returns how many the host
    /// took.
    pub fn add_at_the_back(&self, label: &str, entities: Vec<EntityType>) -> usize {
        if entities.is_empty() {
            return 0;
        }
        self.send(PluginRequest::BeginUndoGroup {
            label: label.to_string(),
        });
        let handles: Vec<Handle> = match self.send(PluginRequest::AddEntities(entities)) {
            Some(PluginResponse::Handles(handles)) => handles.into_iter().filter(|h| !h.is_null()).collect(),
            _ => Vec::new(),
        };
        if !handles.is_empty() {
            self.draw_order(handles.clone(), DrawOrderPlacement::Back);
        }
        self.send(PluginRequest::EndUndoGroup);
        self.send(PluginRequest::SetDirty);
        self.send(PluginRequest::BumpGeometry);
        handles.len()
    }

    /// Write entities that are already in the drawing back with what was
    /// changed in them, as one undo step. Returns how many the host took.
    pub fn update(&self, label: &str, entities: Vec<EntityType>) -> usize {
        if entities.is_empty() {
            return 0;
        }
        self.send(PluginRequest::BeginUndoGroup {
            label: label.to_string(),
        });
        let done = match self.send(PluginRequest::UpdateEntities(entities)) {
            Some(PluginResponse::Bools(taken)) => taken.iter().filter(|t| **t).count(),
            _ => 0,
        };
        self.send(PluginRequest::EndUndoGroup);
        self.send(PluginRequest::SetDirty);
        self.send(PluginRequest::BumpGeometry);
        done
    }

    /// Take entities out of the drawing, as one undo step. Returns how many
    /// went.
    pub fn remove(&self, label: &str, handles: Vec<Handle>) -> usize {
        if handles.is_empty() {
            return 0;
        }
        self.send(PluginRequest::BeginUndoGroup {
            label: label.to_string(),
        });
        let done = match self.send(PluginRequest::RemoveEntities { handles }) {
            Some(PluginResponse::Bools(gone)) => gone.iter().filter(|g| **g).count(),
            _ => 0,
        };
        self.send(PluginRequest::EndUndoGroup);
        self.send(PluginRequest::SetDirty);
        self.send(PluginRequest::BumpGeometry);
        done
    }

    /// The entities selected in the drawing, in the order they were
    /// selected. `None` when the host could not be asked.
    pub fn selection(&self) -> Option<Vec<Handle>> {
        match self.send(PluginRequest::GetSelection) {
            Some(PluginResponse::Selection(handles)) => Some(handles),
            _ => None,
        }
    }

    /// Make these entities the selection.
    pub fn select(&self, handles: Vec<Handle>) -> bool {
        matches!(
            self.send(PluginRequest::SetSelection { handles }),
            Some(PluginResponse::SelectionResult(Ok(())))
        )
    }

    /// Run one of the host's own commands on the drawing's command line. A
    /// command of this plugin is not known to the host here and is refused.
    pub fn command(&self, line: &str) {
        self.send(PluginRequest::ExecuteCommand(line.to_string()));
    }

    /// The folder the drawing is saved in. `None` for a drawing not saved
    /// yet.
    pub fn document_folder(&self) -> Option<std::path::PathBuf> {
        let Some(PluginResponse::TabId(tab_id)) = self.send(PluginRequest::GetTabId) else {
            return None;
        };
        match self.send(PluginRequest::DocumentPath { tab_id })? {
            PluginResponse::DocumentPath(Some(path)) => {
                crate::background::folder_of(std::path::Path::new(&path))
            }
            _ => None,
        }
    }

    /// Bring a panel into view.
    pub fn show_panel(&self, panel: &str) {
        self.send(PluginRequest::TogglePanel {
            panel_id: panel.to_string(),
            show: Some(true),
        });
    }

    /// Write values into the controls of a panel.
    pub fn update_panel(&self, panel: &str, values: HashMap<String, DialogValue>) -> bool {
        matches!(
            self.send(PluginRequest::UpdatePanel {
                panel_id: panel.to_string(),
                values,
            }),
            Some(PluginResponse::PanelUpdated(true))
        )
    }
}
