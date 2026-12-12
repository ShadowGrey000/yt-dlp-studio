use eframe::egui::{self, Color32, CornerRadius, FontId, Stroke, TextStyle, Vec2};

use crate::config::AppSettings;

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub id: &'static str,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub is_light: bool,
    pub bg: Color32,
    pub surface: Color32,
    pub surface_raised: Color32,
    pub input_bg: Color32,
    pub code_bg: Color32,
    pub code_text: Color32,
    pub border: Color32,
    pub border_accent: Color32,
    pub border_hover: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_bg: Color32,
    pub accent_text: Color32,
    pub success: Color32,
    pub success_bg: Color32,
    pub blue: Color32,
    pub danger: Color32,
    pub danger_bg: Color32,
    pub danger_border: Color32,
    pub amber: Color32,
    pub secondary_bg: Color32,
    pub secondary_border: Color32,
    pub secondary_text: Color32,
    pub download_btn_bg: Color32,
    pub download_btn_border: Color32,
    pub download_btn_text: Color32,
    pub progress_track: Color32,
    pub toast_bg: Color32,
    pub toast_border: Color32,
    pub toast_text: Color32,
}

pub const ALL_THEMES: &[ThemePalette] = &[
    // 1. Emerald Dark (Signature yt-dlp Studio theme)
    ThemePalette {
        id: "emerald",
        name: "Emerald Dark",
        subtitle: "Signature dark slate with mint accent",
        is_light: false,
        bg: Color32::from_rgb(12, 16, 23),
        surface: Color32::from_rgb(18, 25, 35),
        surface_raised: Color32::from_rgb(24, 33, 46),
        input_bg: Color32::from_rgb(13, 20, 30),
        code_bg: Color32::from_rgb(9, 15, 23),
        code_text: Color32::from_rgb(188, 222, 207),
        border: Color32::from_rgb(38, 49, 65),
        border_accent: Color32::from_rgb(52, 74, 72),
        border_hover: Color32::from_rgb(86, 103, 126),
        text: Color32::from_rgb(237, 242, 248),
        muted: Color32::from_rgb(160, 174, 192),
        accent: Color32::from_rgb(120, 225, 189),
        accent_bg: Color32::from_rgb(20, 44, 37),
        accent_text: Color32::from_rgb(12, 37, 29),
        success: Color32::from_rgb(52, 211, 153),
        success_bg: Color32::from_rgb(16, 52, 38),
        blue: Color32::from_rgb(163, 197, 255),
        danger: Color32::from_rgb(255, 181, 181),
        danger_bg: Color32::from_rgb(66, 38, 43),
        danger_border: Color32::from_rgb(135, 88, 94),
        amber: Color32::from_rgb(214, 185, 124),
        secondary_bg: Color32::from_rgb(27, 37, 51),
        secondary_border: Color32::from_rgb(53, 65, 84),
        secondary_text: Color32::from_rgb(209, 219, 232),
        download_btn_bg: Color32::from_rgb(33, 61, 53),
        download_btn_border: Color32::from_rgb(65, 106, 91),
        download_btn_text: Color32::from_rgb(161, 233, 206),
        progress_track: Color32::from_rgb(40, 52, 68),
        toast_bg: Color32::from_rgb(37, 66, 54),
        toast_border: Color32::from_rgb(97, 153, 127),
        toast_text: Color32::from_rgb(216, 245, 233),
    },
    // 2. Midnight Blue
    ThemePalette {
        id: "midnight",
        name: "Midnight Blue",
        subtitle: "Deep ocean navy with electric sky highlights",
        is_light: false,
        bg: Color32::from_rgb(10, 14, 26),
        surface: Color32::from_rgb(16, 23, 41),
        surface_raised: Color32::from_rgb(23, 33, 58),
        input_bg: Color32::from_rgb(11, 17, 31),
        code_bg: Color32::from_rgb(8, 12, 23),
        code_text: Color32::from_rgb(186, 218, 255),
        border: Color32::from_rgb(36, 51, 84),
        border_accent: Color32::from_rgb(49, 78, 128),
        border_hover: Color32::from_rgb(82, 113, 168),
        text: Color32::from_rgb(236, 242, 252),
        muted: Color32::from_rgb(154, 171, 202),
        accent: Color32::from_rgb(96, 165, 250),
        accent_bg: Color32::from_rgb(22, 42, 74),
        accent_text: Color32::from_rgb(10, 22, 46),
        success: Color32::from_rgb(52, 211, 153),
        success_bg: Color32::from_rgb(16, 52, 38),
        blue: Color32::from_rgb(147, 197, 253),
        danger: Color32::from_rgb(252, 165, 165),
        danger_bg: Color32::from_rgb(68, 32, 42),
        danger_border: Color32::from_rgb(140, 74, 88),
        amber: Color32::from_rgb(251, 191, 36),
        secondary_bg: Color32::from_rgb(25, 36, 62),
        secondary_border: Color32::from_rgb(51, 70, 108),
        secondary_text: Color32::from_rgb(208, 222, 245),
        download_btn_bg: Color32::from_rgb(26, 51, 89),
        download_btn_border: Color32::from_rgb(63, 109, 173),
        download_btn_text: Color32::from_rgb(186, 220, 255),
        progress_track: Color32::from_rgb(35, 49, 80),
        toast_bg: Color32::from_rgb(28, 52, 86),
        toast_border: Color32::from_rgb(76, 130, 201),
        toast_text: Color32::from_rgb(219, 236, 255),
    },
    // 3. Obsidian Purple
    ThemePalette {
        id: "obsidian",
        name: "Obsidian Violet",
        subtitle: "Velvet charcoal with soft lavender accents",
        is_light: false,
        bg: Color32::from_rgb(16, 14, 24),
        surface: Color32::from_rgb(24, 20, 35),
        surface_raised: Color32::from_rgb(34, 28, 49),
        input_bg: Color32::from_rgb(18, 15, 28),
        code_bg: Color32::from_rgb(13, 11, 20),
        code_text: Color32::from_rgb(225, 202, 252),
        border: Color32::from_rgb(52, 44, 74),
        border_accent: Color32::from_rgb(84, 62, 122),
        border_hover: Color32::from_rgb(112, 92, 150),
        text: Color32::from_rgb(243, 239, 250),
        muted: Color32::from_rgb(172, 162, 196),
        accent: Color32::from_rgb(192, 132, 252),
        accent_bg: Color32::from_rgb(47, 32, 72),
        accent_text: Color32::from_rgb(27, 14, 46),
        success: Color32::from_rgb(52, 211, 153),
        success_bg: Color32::from_rgb(16, 52, 38),
        blue: Color32::from_rgb(165, 180, 252),
        danger: Color32::from_rgb(253, 164, 175),
        danger_bg: Color32::from_rgb(71, 31, 45),
        danger_border: Color32::from_rgb(142, 73, 94),
        amber: Color32::from_rgb(252, 211, 77),
        secondary_bg: Color32::from_rgb(36, 30, 52),
        secondary_border: Color32::from_rgb(68, 58, 96),
        secondary_text: Color32::from_rgb(224, 216, 242),
        download_btn_bg: Color32::from_rgb(54, 36, 82),
        download_btn_border: Color32::from_rgb(108, 76, 156),
        download_btn_text: Color32::from_rgb(233, 208, 255),
        progress_track: Color32::from_rgb(50, 42, 72),
        toast_bg: Color32::from_rgb(54, 36, 82),
        toast_border: Color32::from_rgb(138, 98, 196),
        toast_text: Color32::from_rgb(240, 224, 255),
    },
    // 4. Amber Terminal
    ThemePalette {
        id: "amber",
        name: "Amber Studio",
        subtitle: "Warm dark graphite with golden amber glow",
        is_light: false,
        bg: Color32::from_rgb(17, 15, 13),
        surface: Color32::from_rgb(25, 22, 19),
        surface_raised: Color32::from_rgb(36, 31, 26),
        input_bg: Color32::from_rgb(19, 17, 14),
        code_bg: Color32::from_rgb(14, 12, 10),
        code_text: Color32::from_rgb(248, 219, 155),
        border: Color32::from_rgb(58, 50, 42),
        border_accent: Color32::from_rgb(98, 78, 46),
        border_hover: Color32::from_rgb(122, 104, 84),
        text: Color32::from_rgb(247, 242, 234),
        muted: Color32::from_rgb(184, 170, 152),
        accent: Color32::from_rgb(245, 184, 65),
        accent_bg: Color32::from_rgb(58, 44, 20),
        accent_text: Color32::from_rgb(33, 23, 6),
        success: Color32::from_rgb(52, 211, 153),
        success_bg: Color32::from_rgb(16, 52, 38),
        blue: Color32::from_rgb(147, 197, 253),
        danger: Color32::from_rgb(252, 165, 165),
        danger_bg: Color32::from_rgb(68, 33, 30),
        danger_border: Color32::from_rgb(140, 76, 70),
        amber: Color32::from_rgb(251, 191, 36),
        secondary_bg: Color32::from_rgb(38, 33, 28),
        secondary_border: Color32::from_rgb(76, 65, 54),
        secondary_text: Color32::from_rgb(232, 221, 207),
        download_btn_bg: Color32::from_rgb(66, 50, 22),
        download_btn_border: Color32::from_rgb(138, 104, 44),
        download_btn_text: Color32::from_rgb(252, 223, 152),
        progress_track: Color32::from_rgb(54, 47, 39),
        toast_bg: Color32::from_rgb(66, 50, 22),
        toast_border: Color32::from_rgb(176, 132, 52),
        toast_text: Color32::from_rgb(255, 236, 190),
    },
    // 5. Clean Light
    ThemePalette {
        id: "light",
        name: "Clean Light",
        subtitle: "Crisp daylight studio with deep emerald accents",
        is_light: true,
        bg: Color32::from_rgb(242, 245, 249),
        surface: Color32::from_rgb(255, 255, 255),
        surface_raised: Color32::from_rgb(238, 242, 247),
        input_bg: Color32::from_rgb(248, 250, 252),
        code_bg: Color32::from_rgb(239, 244, 248),
        code_text: Color32::from_rgb(15, 76, 62),
        border: Color32::from_rgb(209, 217, 228),
        border_accent: Color32::from_rgb(122, 189, 169),
        border_hover: Color32::from_rgb(148, 163, 184),
        text: Color32::from_rgb(19, 27, 40),
        muted: Color32::from_rgb(92, 107, 128),
        accent: Color32::from_rgb(15, 138, 108),
        accent_bg: Color32::from_rgb(225, 246, 239),
        accent_text: Color32::from_rgb(255, 255, 255),
        success: Color32::from_rgb(22, 163, 74),
        success_bg: Color32::from_rgb(220, 252, 231),
        blue: Color32::from_rgb(37, 99, 235),
        danger: Color32::from_rgb(200, 38, 52),
        danger_bg: Color32::from_rgb(254, 235, 237),
        danger_border: Color32::from_rgb(236, 152, 160),
        amber: Color32::from_rgb(180, 114, 14),
        secondary_bg: Color32::from_rgb(237, 241, 247),
        secondary_border: Color32::from_rgb(196, 207, 222),
        secondary_text: Color32::from_rgb(30, 41, 59),
        download_btn_bg: Color32::from_rgb(15, 138, 108),
        download_btn_border: Color32::from_rgb(12, 112, 88),
        download_btn_text: Color32::from_rgb(255, 255, 255),
        progress_track: Color32::from_rgb(218, 226, 236),
        toast_bg: Color32::from_rgb(19, 78, 64),
        toast_border: Color32::from_rgb(15, 138, 108),
        toast_text: Color32::from_rgb(240, 253, 249),
    },
];

pub fn palette_for(theme_id: &str) -> ThemePalette {
    ALL_THEMES
        .iter()
        .find(|t| t.id == theme_id)
        .copied()
        .unwrap_or(ALL_THEMES[0])
}

pub fn apply_app_settings(ctx: &egui::Context, settings: &AppSettings) -> ThemePalette {
    let p = palette_for(&settings.theme);

    // Apply UI zoom factor cleanly without disturbing OS HiDPI
    ctx.set_zoom_factor(settings.ui_scale.clamp(0.85, 1.5));

    let mut visuals = if p.is_light {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };

    visuals.panel_fill = p.bg;
    visuals.window_fill = p.surface;
    visuals.extreme_bg_color = p.input_bg;
    visuals.faint_bg_color = p.surface_raised;
    visuals.code_bg_color = p.code_bg;
    visuals.override_text_color = Some(p.text);

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(
        p.accent.r(),
        p.accent.g(),
        p.accent.b(),
        if p.is_light { 45 } else { 55 },
    );
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent);

    visuals.widgets.noninteractive.bg_fill = p.surface;
    visuals.widgets.noninteractive.weak_bg_fill = p.surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = p.surface_raised;
    visuals.widgets.inactive.weak_bg_fill = p.surface_raised;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    let hover_bg = if p.is_light {
        Color32::from_rgb(226, 232, 240)
    } else {
        Color32::from_rgb(
            p.surface_raised.r().saturating_add(12),
            p.surface_raised.g().saturating_add(14),
            p.surface_raised.b().saturating_add(18),
        )
    };
    visuals.widgets.hovered.bg_fill = hover_bg;
    visuals.widgets.hovered.weak_bg_fill = hover_bg;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.border_hover);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = p.accent_bg;
    visuals.widgets.active.weak_bg_fill = p.accent_bg;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    visuals.widgets.open.bg_fill = p.surface_raised;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.open.corner_radius = CornerRadius::same(8);

    ctx.set_visuals(visuals);

    let base = settings.font_size.clamp(10.5, 18.0);
    let mut style = (*ctx.style()).clone();
    style.text_styles.insert(TextStyle::Body, FontId::proportional(base));
    style.text_styles.insert(TextStyle::Button, FontId::proportional(base - 0.5));
    style.text_styles.insert(TextStyle::Small, FontId::proportional((base - 2.0).max(9.0)));
    style.text_styles.insert(TextStyle::Monospace, FontId::monospace((base - 1.0).max(9.5)));
    style.text_styles.insert(TextStyle::Heading, FontId::proportional(base + 5.0));

    match settings.density.as_str() {
        "compact" => {
            style.spacing.item_spacing = Vec2::new(7.0, 7.0);
            style.spacing.button_padding = Vec2::new(10.0, 5.0);
            style.spacing.interact_size.y = 26.0;
        }
        "spacious" => {
            style.spacing.item_spacing = Vec2::new(13.0, 12.0);
            style.spacing.button_padding = Vec2::new(15.0, 9.0);
            style.spacing.interact_size.y = 34.0;
        }
        _ => {
            style.spacing.item_spacing = Vec2::new(10.0, 9.0);
            style.spacing.button_padding = Vec2::new(12.0, 7.0);
            style.spacing.interact_size.y = 30.0;
        }
    }

    ctx.set_style(style);
    p
}
