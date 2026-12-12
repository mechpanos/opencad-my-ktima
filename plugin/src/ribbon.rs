//! The ribbon tab.

use ocs_plugin_api::ribbon::{CadModule, IconKind, ModuleEvent, RibbonGroup, RibbonItem, ToolDef};

pub struct KtimaModule;

fn tool(id: &'static str, label: &'static str, glyph: &'static str) -> ToolDef {
    ToolDef {
        id,
        label,
        icon: IconKind::Glyph(glyph),
        event: ModuleEvent::Command(id.to_string()),
    }
}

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
                    title: "Γεωτεμάχια",
                    tools: vec![
                        RibbonItem::LargeTool(tool("KTM_KAEK", "Με ΚΑΕΚ", "#")),
                        RibbonItem::LargeTool(tool("KTM_POINT", "Με σημείο", "+")),
                        RibbonItem::LargeTool(tool("KTM_WINDOW", "Με παράθυρο", "▭")),
                        RibbonItem::LargeTool(tool("KTM_PANEL", "Λίστα", "≡")),
                    ],
                },
                RibbonGroup {
                    title: "Έλεγχοι",
                    tools: vec![
                        RibbonItem::LargeTool(tool("KTM_ZONES", "Έλεγχος ζωνών", "◈")),
                        RibbonItem::LargeTool(tool("KTM_PLAN", "Πολεοδομικά", "§")),
                        RibbonItem::LargeTool(tool("KTM_BG", "Υπόβαθρο", "▦")),
                    ],
                },
                RibbonGroup {
                    title: "Ρυθμίσεις",
                    tools: vec![
                        RibbonItem::LargeTool(tool("KTM_SET", "Ρυθμίσεις", "=")),
                        RibbonItem::LargeTool(tool("KTM_INFO", "Πληροφορίες", "i")),
                        RibbonItem::LargeTool(tool("KTM_HELP", "Βοήθεια", "?")),
                    ],
                },
            ]
        })
    }
}
