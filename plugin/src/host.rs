//! The host, as seen from a worker thread.
//!
//! A lookup waits on the network for seconds. Done inside `dispatch` it would
//! hold the editor still for that long, so every command hands its work to a
//! thread and returns. The thread reaches the drawing through the request
//! channel the host gives each plugin; the host answers those requests from
//! its own timer, against the real document.

use std::sync::{Arc, Mutex};

use ocs_plugin_api::host::{EntityType, Handle, HostApi, LayerConfig, PluginRequestSender};
use ocs_plugin_api::ipc::protocol::{PluginRequest, PluginResponse};
use ocs_plugin_api::scene::PanelSurface;
use ocs_plugin_api::widget::{WidgetPage, WidgetSurface};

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

    pub fn info(&self, message: &str) {
        self.send(PluginRequest::PushInfo(message.to_string()));
    }

    pub fn error(&self, message: &str) {
        self.send(PluginRequest::PushError(message.to_string()));
    }

    /// Make sure a layer exists. An existing layer is left exactly as it is.
    pub fn ensure_layer(&self, name: &str) {
        self.send(PluginRequest::AddLayer(LayerConfig {
            name: name.to_string(),
            ..LayerConfig::default()
        }));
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
            Some(PluginResponse::Handles(handles)) => handles.len(),
            _ => 0,
        };
        self.send(PluginRequest::EndUndoGroup);
        self.send(PluginRequest::SetDirty);
        self.send(PluginRequest::BumpGeometry);
        added
    }

    /// Make these entities the selection.
    pub fn select(&self, handles: Vec<Handle>) -> bool {
        matches!(
            self.send(PluginRequest::SetSelection { handles }),
            Some(PluginResponse::SelectionResult(Ok(())))
        )
    }

    /// Run a line on the drawing's command line.
    pub fn command(&self, line: &str) {
        self.send(PluginRequest::ExecuteCommand(line.to_string()));
    }

    /// Replace the rows of a panel. `Ok` is the revision the host now holds;
    /// `Err` carries the revision it holds instead, when it said.
    pub fn publish_rows(&self, panel: &str, surface: WidgetSurface) -> Result<u64, Option<u64>> {
        match self.send(PluginRequest::PanelSurfacePublish {
            panel_id: panel.to_string(),
            surface: PanelSurface::Widgets(surface),
        }) {
            Some(PluginResponse::PanelWidgetPublished(Ok(revision))) => Ok(revision.0),
            Some(PluginResponse::PanelWidgetPublished(Err(reject))) => {
                Err(reject.current_revision.map(|r| r.0))
            }
            _ => Err(None),
        }
    }

    /// Add rows under one that was published as not yet loaded.
    pub fn add_rows(&self, panel: &str, page: WidgetPage) -> Option<u64> {
        match self.send(PluginRequest::PanelSurfacePage {
            panel_id: panel.to_string(),
            page,
        }) {
            Some(PluginResponse::PanelSurfacePageResult(Ok(revision))) => Some(revision.0),
            _ => None,
        }
    }
}
