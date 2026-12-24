//! The page names, their icons and the sidebar's Gemini line.
use crate::view::Icon;
use egui::{Color32, Pos2, Stroke};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Home,
    Activity,
    #[cfg(feature = "remote")]
    Remote,
    Setup,
    Settings,
}

impl Page {
    #[cfg(feature = "remote")]
    pub const TOP: [Page; 3] = [Page::Home, Page::Activity, Page::Remote];
    #[cfg(not(feature = "remote"))]
    pub const TOP: [Page; 2] = [Page::Home, Page::Activity];
    pub fn label(&self) -> &'static str {
        match self {
            Page::Home => "Home",
            Page::Activity => "Activity",
            #[cfg(feature = "remote")]
            Page::Remote => "Remote control",
            Page::Setup => "Setup",
            Page::Settings => "Settings",
        }
    }
    pub fn icon(&self) -> SideIcon {
        match self {
            Page::Home => SideIcon::Home,
            Page::Activity => SideIcon::List,
            #[cfg(feature = "remote")]
            Page::Remote => SideIcon::Phone,
            Page::Setup => SideIcon::Steps,
            Page::Settings => SideIcon::Base(Icon::Gear),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum SideIcon {
    Home,
    List,
    #[cfg(feature = "remote")]
    Phone,
    Steps,
    Collapse,
    Expand,
    Base(Icon),
}

pub(crate) fn side_icon(p: &egui::Painter, ic: SideIcon, c: Pos2, r: f32, col: Color32) {
    let st = Stroke::new((r * 0.17).max(1.5), col);
    if ic == SideIcon::Steps {
        // a short checklist: two ticks and two lines
        for dy in [-0.45f32, 0.45] {
            let y = c.y + dy * r;
            p.add(egui::Shape::line(vec![Pos2::new(c.x - 0.9 * r, y), Pos2::new(c.x - 0.6 * r, y + 0.3 * r), Pos2::new(c.x - 0.15 * r, y - 0.3 * r)], st));
            p.line_segment([Pos2::new(c.x + 0.15 * r, y), Pos2::new(c.x + 0.9 * r, y)], st);
        }
        return;
    }
    let l = |a: (f32, f32), b: (f32, f32)| p.line_segment([Pos2::new(c.x + a.0 * r, c.y + a.1 * r), Pos2::new(c.x + b.0 * r, c.y + b.1 * r)], st);
    match ic {
        SideIcon::Base(i) => crate::view::icon(p, i, c, r, col),
        SideIcon::Steps => {}
        SideIcon::Collapse => {
            l((0.35, -0.6), (-0.3, 0.0));
            l((-0.3, 0.0), (0.35, 0.6));
        }
        SideIcon::Expand => {
            l((-0.35, -0.6), (0.3, 0.0));
            l((0.3, 0.0), (-0.35, 0.6));
        }
        #[cfg(feature = "remote")]
        SideIcon::Phone => {
            l((-0.45, -0.85), (0.45, -0.85));
            l((-0.45, 0.85), (0.45, 0.85));
            l((-0.45, -0.85), (-0.45, 0.85));
            l((0.45, -0.85), (0.45, 0.85));
            l((-0.12, 0.62), (0.12, 0.62));
        }
        SideIcon::Home => {
            l((-0.8, 0.1), (0.0, -0.7));
            l((0.0, -0.7), (0.8, 0.1));
            l((-0.55, 0.0), (-0.55, 0.75));
            l((0.55, 0.0), (0.55, 0.75));
            l((-0.55, 0.75), (0.55, 0.75));
        }
        SideIcon::List => {
            for y in [-0.5, 0.0, 0.5] {
                l((-0.7, y), (-0.45, y));
                l((-0.15, y), (0.75, y));
            }
        }
    }
}

/// The line at the bottom of the sidebar.
pub fn footer_line(engine: &str, used: u64, limit: u32) -> String {
    footer(engine, used, limit, false).0
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    Normal,
    Amber,
    Red,
}

/// The sidebar footer and its colour: amber from 80 % of the daily limit, red at 100 %.
pub fn footer(engine: &str, used: u64, limit: u32, backup: bool) -> (String, Level) {
    if engine == "local" {
        return ("Using local model".into(), Level::Normal);
    }
    if limit > 0 && used >= limit as u64 {
        return (if backup { "Gemini limit reached, using local model".into() } else { format!("Gemini limit reached: {used} / {limit}") }, Level::Red);
    }
    let lvl = if limit > 0 && used * 100 >= limit as u64 * 80 { Level::Amber } else { Level::Normal };
    (format!("Gemini today: {used} / {limit}"), lvl)
}

/// "1 request", "2 requests".
pub fn plural(n: u64, one: &str) -> String {
    if n == 1 { format!("{n} {one}") } else { format!("{n} {one}s") }
}

#[cfg(feature = "remote")]
#[path = "remote_page.rs"]
mod remote_view;
#[cfg(feature = "remote")]
pub use remote_view::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_footer_line() {
        assert_eq!(footer_line("gemini", 37, 500), "Gemini today: 37 / 500");
        assert_eq!(footer_line("local", 37, 500), "Using local model");
        assert_eq!(footer_line("gemini_then_local", 0, 500), "Gemini today: 0 / 500");
    }

    #[test]
    fn the_collapse_choice_is_saved() {
        let mut s = crate::settings::Settings::default();
        assert!(!s.sidebar_collapsed);
        s.sidebar_collapsed = true;
        let t = toml::to_string(&s).unwrap();
        assert!(crate::settings::Settings::from_toml(&t).unwrap().sidebar_collapsed);
        assert_eq!(crate::settings::Settings::default().appearance, "light", "light is the default");
    }

    #[test]
    fn every_open_settings_path_lands_on_the_settings_page() {
        assert_eq!(page_for_open_settings(), Page::Settings);
        assert_eq!(Page::TOP.iter().chain([Page::Setup, Page::Settings].iter()).count(), if cfg!(feature = "remote") { 5 } else { 4 });
        assert_eq!(Page::Settings.label(), "Settings");
    }
}

/// The page the gear button, the tray and every old "open Settings" path go to.
pub fn page_for_open_settings() -> Page {
    Page::Settings
}

#[cfg(test)]
mod more_tests {
    use super::*;
    #[test]
    fn plurals_and_footer_levels() {
        assert_eq!(plural(1, "request"), "1 request");
        assert_eq!(plural(0, "step"), "0 steps");
        assert_eq!(plural(2, "token"), "2 tokens");
        assert_eq!(footer("gemini", 399, 500, false).1, Level::Normal);
        assert_eq!(footer("gemini", 400, 500, false).1, Level::Amber);
        assert_eq!(footer("gemini", 500, 500, true), ("Gemini limit reached, using local model".to_string(), Level::Red));
        assert_eq!(footer("local", 900, 500, false).1, Level::Normal);
    }
}

