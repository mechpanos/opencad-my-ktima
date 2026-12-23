//! **My Ktima** — Greek cadastre parcels for Open CAD Studio.
//!
//! Type a ΚΑΕΚ, click a point or drag a window, and the parcels of the
//! Κτηματολόγιο are drawn into the drawing as closed polylines in ΕΓΣΑ87, each
//! with its code written inside it and kept on it as XDATA. A side panel lists
//! the parcels of the drawing.
//!
//! Two crates: `ktima-engine` knows codes, queries and geometry and never
//! touches the network or the CAD; this one fetches, and draws.

mod ask;
mod background;
mod cmd;
mod convert;
mod draw;
mod help;
mod host;
mod http;
mod overlay;
mod panel;
mod pick;
mod plan;
mod ribbon;
mod state;
mod work;

use ocs_plugin_api::host::{BuiltinPlugin, Handle, HostApi, HostNotification};
use ocs_plugin_api::manifest::{ApiVersion, PluginManifest};
use ocs_plugin_api::ribbon::CadModule;

/// Keep in sync with `plugin.toml`.
static MANIFEST: PluginManifest = PluginManifest {
    id: "opencad.myktima",
    name: "My Ktima",
    version: env!("CARGO_PKG_VERSION"),
    description: "Γεωτεμάχια του Κτηματολογίου στο σχέδιο: με ΚΑΕΚ, με σημείο ή με παράθυρο, σε ΕΓΣΑ87.",
    api_version: ApiVersion::CURRENT,
    ribbon_order: 45,
    xdata_apps: &[draw::XDATA_APP],
    command_prefixes: &["KTM_"],
};

struct MyKtima;

impl BuiltinPlugin for MyKtima {
    fn manifest(&self) -> &'static PluginManifest {
        &MANIFEST
    }

    fn ribbon(&self) -> Box<dyn CadModule> {
        Box::new(ribbon::KtimaModule)
    }

    fn dispatch(&self, host: &mut dyn HostApi, cmd: &str) -> bool {
        cmd::dispatch(host, cmd)
    }

    fn on_load(&mut self, host: &mut dyn HostApi) {
        *state::settings() = state::load();
        host::remember(host);
        panel::register(host);
        panel::schedule();
    }

    fn on_notification(&mut self, _command_id: Option<u64>, notification: HostNotification) {
        panel::on_notification(notification);
    }

    /// The same, with a way back to the drawing the notification is about.
    /// When another drawing comes in front, or something is selected in
    /// one, the list is about that drawing from then on.
    fn on_notification_with_host(
        &mut self,
        host: &mut dyn HostApi,
        _command_id: Option<u64>,
        notification: HostNotification,
    ) {
        // These are about the drawing in front, or name the one they are
        // about: a press in the list, a click in the drawing, a tab coming
        // forward. A change of some other drawing is not a reason to turn
        // the list to it.
        if matches!(
            notification,
            HostNotification::PanelAction { .. }
                | HostNotification::TabActivated { .. }
                | HostNotification::DocumentOpened { .. }
                | HostNotification::SelectionChanged { .. }
                | HostNotification::SelectionChangedV4 { .. }
                | HostNotification::SelectionChangedDigest { .. }
        ) {
            host::remember(host);
        }
        panel::on_notification(notification);
    }

    /// The entries this add-on puts in the right-click menu of a parcel.
    fn declarations(&self) -> Option<&'static str> {
        Some(cmd::DECLARATIONS)
    }

    /// One of those entries was picked: it runs the command it stands for,
    /// about the parcel that was clicked.
    fn on_context_menu(&mut self, host: &mut dyn HostApi, id: &str, handles: &[Handle]) -> bool {
        cmd::from_menu(host, id, handles)
    }

    /// A double-click on a parcel opens the list on it, where everything
    /// known about it is.
    fn on_double_click(&mut self, host: &mut dyn HostApi, handle: Handle, _point: [f64; 3]) -> bool {
        host::remember(host);
        panel::sync(host);
        if panel::follow(&[handle]).0.is_empty() {
            // A zone or a background of ours: the host's own editor is the
            // one to open.
            return false;
        }
        panel::show(host);
        true
    }
}

ocs_plugin_api::export_plugin!(MyKtima);
