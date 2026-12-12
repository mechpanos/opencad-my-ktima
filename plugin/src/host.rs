//! The host, as seen from a worker thread.
//!
//! A lookup waits on the network for seconds. Done inside `dispatch` it would
//! hold the editor still for that long, so every command hands its work to a
//! thread and returns. The thread reaches the drawing through the request
//! channel the host gives each plugin; the host answers those requests from
//! its own timer, against the real document.

use ocs_plugin_api::host::{EntityType, LayerConfig, PluginRequestSender};
use ocs_plugin_api::ipc::protocol::{PluginRequest, PluginResponse};

pub struct Host {
    sender: Box<dyn PluginRequestSender>,
}

impl Host {
    pub fn new(sender: Box<dyn PluginRequestSender>) -> Self {
        Host { sender }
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
}
