//! The minimal build (`--features minimal`): search and the overview only. The widgets, floating
//! widget capsules and updates are left out; these stand-ins keep the rest of the code as it is.

use crate::{config::Config, Shared};

/// The settings the minimal build doesn't offer, set to what it does.
pub fn trim(mut c: Config) -> Config {
    c.hover_preview = false;
    c.orientation = "horizontal".into();
    c.free_layout = false;
    c.widgets.clear();
    c.widgets_first = false;
    c.desktops_per_row = c.desktops_per_row.clamp(1, 5);
    if c.panel_x >= 0.0 {
        c.panel_x = 0.5; // always centred left to right; only the height is yours
    }
    c
}


pub mod free {
    /// (never made: there are no widget capsules)
    pub struct Capsule {
        pub window: crate::Overview,
    }
    pub fn show(_: &crate::Shared) {}
    pub fn hide(_: &crate::Shared) {}
    pub fn set_edit(_: &crate::Shared, _: bool) {}
    pub fn hwnds(_: &crate::App) -> Vec<isize> {
        Vec::new()
    }
    pub fn save_positions(_: &mut crate::App) {}
    pub fn reset_positions(_: &mut crate::App) {}
    pub fn apply_look(_: &crate::App) {}
}

pub mod widget_ui {
    use super::Shared;
    use slint::ComponentHandle;

    #[derive(Default)]
    pub struct TimerState;

    /// Windows' own icon font (Segoe Fluent Icons on 11, Segoe MDL2 Assets on 10)
    pub fn icon_font() -> &'static str {
        let fonts = std::env::var("WINDIR").map(|w| std::path::PathBuf::from(w).join("Fonts")).unwrap_or_default();
        if fonts.join("SegoeIcons.ttf").exists() { "Segoe Fluent Icons" } else { "Segoe MDL2 Assets" }
    }
    pub fn wire(app: &Shared) {
        app.borrow().ui.global::<crate::WidgetState>().set_icon_font(icon_font().into());
    }
    pub fn settings_changed(_: &Shared) {}
    pub fn panel_opened(_: &Shared) {}
    pub fn panel_closed(_: &Shared) {}
    pub fn add_note(_: &Shared, _: &str) {}
    pub fn start_timer(_: &Shared, _: u64) {}
}

pub mod update {
    use super::Shared;
    pub const VERSION: &str = env!("CARGO_PKG_VERSION");
    pub struct Release {
        pub page: String,
    }
    pub fn release_page() -> String {
        "https://github.com/".into()
    }
    pub fn cleanup() {}
    pub fn check(_: &Shared) {}
    pub fn install(_: &Shared) {}
}

pub mod widgets {
    pub struct Music;
    pub struct Track;
}
