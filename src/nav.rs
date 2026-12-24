//! The sidebar: Home and Activity at the top; Setup, Settings and Collapse at the bottom.
//! Usage and Remote control have no entry (their pages go in the next stage).
use crate::pages::{side_icon, Level, Page, SideIcon};
use crate::style::{self, pal::*};
use egui::{Align2, Pos2, Sense, Stroke, Ui, Vec2};

pub const TOP: [Page; 2] = [Page::Home, Page::Activity];
pub const BOTTOM: [Page; 2] = [Page::Setup, Page::Settings];

pub enum SideAct {
    Go(Page),
    ToggleCollapse,
}

/// Collapsed to icons: by choice, or automatically when the window is narrow.
pub fn collapsed_for(width: f32, chosen: bool) -> bool {
    chosen || width < style::NARROW
}

fn item(ui: &mut Ui, label: &str, ic: SideIcon, chosen: bool, collapsed: bool) -> egui::Response {
    let h = style::ICON_CIRCLE + style::S1;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let p = ui.painter();
    if chosen || resp.hovered() {
        p.rect_filled(rect, h / style::T_BODY * style::S4, if chosen { RAISED() } else { HOVER() });
    }
    let c = Pos2::new(rect.left() + style::ICON_CIRCLE / 2.0 + style::S1 / 2.0, rect.center().y);
    p.circle_filled(c, style::ICON_CIRCLE / 2.0 - style::S1, if chosen { PRIMARY() } else { RAISED() });
    side_icon(p, ic, c, style::S2, if chosen { ON_PRIMARY() } else { TEXT() });
    if resp.has_focus() {
        p.rect_stroke(rect, h / 2.0, Stroke::new(style::S1 / 2.0, ACCENT()), egui::StrokeKind::Inside);
    }
    if !collapsed {
        let font = if chosen { style::semi(ui, style::T_BODY) } else { style::regular(style::T_BODY) };
        ui.painter().text(Pos2::new(rect.left() + style::ICON_CIRCLE + style::S3, rect.center().y), Align2::LEFT_CENTER, label, font, if chosen { TEXT() } else { MUTED() });
    }
    if collapsed {
        resp.clone().on_hover_text(label);
    }
    resp
}

pub fn sidebar(ui: &mut Ui, current: Page, collapsed: bool, footer: &(String, Level)) -> Option<SideAct> {
    let mut act = None;
    let mut resps = Vec::new();
    ui.spacing_mut().item_spacing.y = style::S1;
    ui.horizontal(|ui| {
        ui.add_space((style::ICON_CIRCLE - style::S6 - style::S3) / 2.0 + style::S1 / 2.0);
        style::badge(ui, style::S6 + style::S3);
        if !collapsed {
            style::heading(ui, "Brian", style::T_SECTION);
        }
    });
    ui.add_space(style::S4);
    for p in TOP {
        let r = item(ui, p.label(), p.icon(), current == p, collapsed);
        if r.clicked() {
            act = Some(SideAct::Go(p));
        }
        resps.push(r);
    }
    let h = style::ICON_CIRCLE + style::S1 + style::S1;
    // room for the two pages, Collapse and the Gemini line
    let bottom = 3.0 * h + if collapsed || footer.0.is_empty() { style::ZERO } else { style::S6 * 2.0 };
    ui.add_space((ui.available_height() - bottom).max(style::S2));
    if !collapsed && !footer.0.is_empty() {
        let col = match footer.1 {
            Level::Normal => MUTED(),
            Level::Amber => WARNING(),
            Level::Red => ERROR(),
        };
        ui.add(egui::Label::new(egui::RichText::new(&footer.0).size(style::T_MUTED - style::S1 / 4.0).color(col)).wrap());
        ui.add_space(style::S2);
    }
    for p in BOTTOM {
        let r = item(ui, p.label(), p.icon(), current == p, collapsed);
        if r.clicked() {
            act = Some(SideAct::Go(p));
        }
        resps.push(r);
    }
    let label = if collapsed { "Expand the sidebar" } else { "Collapse" };
    let r = item(ui, label, if collapsed { SideIcon::Expand } else { SideIcon::Collapse }, false, collapsed);
    if r.clicked() {
        act = Some(SideAct::ToggleCollapse);
    }
    resps.push(r);
    // arrow keys move through the items
    if let Some(i) = resps.iter().position(|r| r.has_focus()) {
        let (down, up) = ui.input(|inp| (inp.key_pressed(egui::Key::ArrowDown), inp.key_pressed(egui::Key::ArrowUp)));
        if down && i + 1 < resps.len() {
            ui.memory_mut(|m| m.request_focus(resps[i + 1].id));
        } else if up && i > 0 {
            ui.memory_mut(|m| m.request_focus(resps[i - 1].id));
        }
    }
    act
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sidebar_has_four_pages_and_neither_usage_nor_remote() {
        let all: Vec<_> = TOP.iter().chain(BOTTOM.iter()).map(|p| p.label()).collect();
        assert_eq!(all, ["Home", "Activity", "Setup", "Settings"]);
    }

    #[test]
    fn the_sidebar_collapses_by_choice_and_when_narrow() {
        assert!(collapsed_for(500.0, false), "narrow windows collapse on their own");
        assert!(!collapsed_for(900.0, false));
        assert!(collapsed_for(900.0, true), "the choice holds");
    }
}
