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

use ocs_plugin_api::host::{BuiltinPlugin, HostApi, HostNotification};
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
}

ocs_plugin_api::export_plugin!(MyKtima);
