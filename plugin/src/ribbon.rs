//! The ribbon tab.
//!
//! The groups stand in the order the work is done in: bring parcels in,
//! then ask about the one in hand, then the settings and the help. Each
//! button wears a drawing of what it does, in the colours the host gives
//! its own icons, so that it follows the theme.

use ocs_plugin_api::ribbon::{CadModule, IconKind, ModuleEvent, RibbonGroup, RibbonItem, ToolDef};

pub struct KtimaModule;

fn tool(id: &'static str, label: &'static str, icon: &'static [u8]) -> RibbonItem {
    RibbonItem::LargeTool(ToolDef {
        id,
        label,
        icon: IconKind::Svg(icon),
        event: ModuleEvent::Command(id.to_string()),
    })
}

/// The buttons that are about a parcel already in the drawing. With no
/// parcel there they are greyed out, which leaves the ones that bring a
/// parcel in as the only way forward.
pub const NEED_A_PARCEL: [&str; 3] = ["KTM_ZONES", "KTM_PLAN", "KTM_BG"];

impl CadModule for KtimaModule {
    fn id(&self) -> &'static str {
        crate::MANIFEST.id
    }

    fn title(&self) -> &'static str {
        "My Ktima"
    }

    fn ribbon_groups(&self) -> &[RibbonGroup] {
        static GROUPS: std::sync::OnceLock<Vec<RibbonGroup>> = std::sync::OnceLock::new();
        GROUPS.get_or_init(|| {
            vec![
                RibbonGroup {
                    title: "Λήψη γεωτεμαχίων",
                    tools: vec![
                        tool("KTM_KAEK", "Με ΚΑΕΚ", include_bytes!("../icons/kaek.svg")),
                        tool("KTM_POINT", "Με σημείο", include_bytes!("../icons/point.svg")),
                        tool("KTM_WINDOW", "Με παράθυρο", include_bytes!("../icons/window.svg")),
                    ],
                },
                RibbonGroup {
                    title: "Το γεωτεμάχιο",
                    tools: vec![
                        tool("KTM_PANEL", "Λίστα", include_bytes!("../icons/panel.svg")),
                        tool("KTM_ZONES", "Έλεγχος ζωνών", include_bytes!("../icons/zones.svg")),
                        tool("KTM_PLAN", "Πολεοδομικά", include_bytes!("../icons/plan.svg")),
                        tool("KTM_BG", "Υπόβαθρο", include_bytes!("../icons/background.svg")),
                    ],
                },
                RibbonGroup {
                    title: "My Ktima",
                    tools: vec![
                        tool("KTM_SET", "Ρυθμίσεις", include_bytes!("../icons/settings.svg")),
                        tool("KTM_HELP", "Βοήθεια", include_bytes!("../icons/help.svg")),
                    ],
                },
            ]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buttons_that_need_a_parcel_are_buttons_of_the_ribbon() {
        let ids: Vec<&str> = KtimaModule
            .ribbon_groups()
            .iter()
            .flat_map(|group| &group.tools)
            .filter_map(|item| match item {
                RibbonItem::LargeTool(tool) => Some(tool.id),
                _ => None,
            })
            .collect();
        for id in NEED_A_PARCEL {
            assert!(ids.contains(&id), "{id} is not on the ribbon");
        }
        // The ones that bring a parcel in are never among them.
        assert!(!NEED_A_PARCEL.contains(&"KTM_KAEK"));
    }
}
