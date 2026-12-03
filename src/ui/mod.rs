pub mod app;
pub mod batch_tab;
pub mod explorer_tab;
pub mod pack_tab;

use eframe::egui;

pub const XBOX_GREEN: egui::Color32 = egui::Color32::from_rgb(16, 124, 16);
pub const XBOX_GREEN_BRIGHT: egui::Color32 = egui::Color32::from_rgb(46, 160, 67);
pub const XBOX_BG: egui::Color32 = egui::Color32::from_rgb(18, 20, 24);
pub const XBOX_PANEL: egui::Color32 = egui::Color32::from_rgb(26, 29, 35);
pub const XBOX_CARD: egui::Color32 = egui::Color32::from_rgb(33, 37, 45);
pub const XBOX_BORDER: egui::Color32 = egui::Color32::from_rgb(52, 58, 70);
pub const TEXT_MUTED: egui::Color32 = egui::Color32::from_rgb(156, 163, 175);
pub const COLOR_SUCCESS: egui::Color32 = egui::Color32::from_rgb(74, 222, 128);
pub const COLOR_WARNING: egui::Color32 = egui::Color32::from_rgb(250, 204, 21);
pub const COLOR_ERROR: egui::Color32 = egui::Color32::from_rgb(248, 113, 113);

pub fn configure_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = XBOX_BG;
    visuals.panel_fill = XBOX_BG;
    visuals.extreme_bg_color = egui::Color32::from_rgb(14, 16, 20);
    visuals.faint_bg_color = XBOX_PANEL;
    visuals.selection.bg_fill = XBOX_GREEN;
    visuals.selection.stroke = egui::Stroke::new(1.0, XBOX_GREEN_BRIGHT);

    visuals.widgets.noninteractive.bg_fill = XBOX_PANEL;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, XBOX_BORDER);
    visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(6);

    visuals.widgets.inactive.bg_fill = XBOX_CARD;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, XBOX_BORDER);
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(6);

    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(44, 50, 62);
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, XBOX_GREEN_BRIGHT);
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(6);

    visuals.widgets.active.bg_fill = XBOX_GREEN;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, XBOX_GREEN_BRIGHT);
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(6);

    ctx.set_theme(egui::Theme::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, visuals);
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.spacing.item_spacing = egui::vec2(8.0, 7.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.interact_size.y = 28.0;
    });
}

pub fn accent_button(label: &str) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(label).strong().color(egui::Color32::WHITE))
        .fill(XBOX_GREEN)
        .stroke(egui::Stroke::new(1.0, XBOX_GREEN_BRIGHT))
}

pub fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(XBOX_PANEL)
        .stroke(egui::Stroke::new(1.0, XBOX_BORDER))
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::same(12))
}

pub fn run() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1020.0, 740.0])
            .with_min_inner_size([820.0, 580.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };

    eframe::run_native(
        "XISO Xbox — Extrator e Criador XDVDFS",
        options,
        Box::new(|cc| {
            configure_style(&cc.egui_ctx);
            Ok(Box::new(app::XisoApp::new()))
        }),
    )
}
