//! Themed UI building blocks and option lists.

use super::*;

pub(super) const RESOLUTIONS: &[(&str, &str)] = &[
    ("best", "Best available"),
    ("2160", "2160p · 4K"),
    ("1440", "1440p · QHD"),
    ("1080", "1080p · Full HD"),
    ("720", "720p · HD"),
    ("480", "480p"),
    ("360", "360p"),
];

pub(super) const CONTAINERS: &[(&str, &str)] = &[
    ("default", "Automatic"),
    ("mp4", "MP4"),
    ("mkv", "MKV"),
    ("webm", "WebM"),
];

pub(super) const AUDIO_FORMATS: &[(&str, &str)] = &[
    ("mp3", "MP3"),
    ("m4a", "M4A"),
    ("opus", "Opus"),
    ("flac", "FLAC"),
    ("wav", "WAV"),
    ("aac", "AAC"),
    ("vorbis", "Vorbis"),
    ("alac", "ALAC"),
    ("best", "Keep best audio format"),
];

pub(super) const AUDIO_QUALITIES: &[(&str, &str)] = &[
    ("default", "Default"),
    ("0", "Best variable bitrate"),
    ("320K", "320 kbps"),
    ("192K", "192 kbps"),
    ("128K", "128 kbps"),
];

pub(super) const COOKIE_BROWSERS: &[(&str, &str)] = &[
    ("none", "No browser cookies"),
    ("chrome", "Google Chrome"),
    ("edge", "Microsoft Edge"),
    ("firefox", "Mozilla Firefox"),
    ("brave", "Brave"),
];

pub(super) fn status_color(p: &ThemePalette, status: JobStatus) -> Color32 {
    match status {
        JobStatus::Finished => p.success,
        JobStatus::Postprocessing => p.blue,
        JobStatus::Error => p.danger,
        JobStatus::Cancelled | JobStatus::Cancelling => p.amber,
        _ => p.accent,
    }
}

pub(super) fn truncate_middle(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars || max_chars < 10 {
        return s.to_string();
    }
    let left = (max_chars - 3) / 2;
    let right = max_chars - 3 - left;
    let head: String = chars[..left].iter().collect();
    let tail: String = chars[chars.len() - right..].iter().collect();
    format!("{head}...{tail}")
}

pub(super) fn wrapped_checkbox(ui: &mut egui::Ui, value: &mut bool, text: &str) -> bool {
    let mut changed = false;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if ui.checkbox(value, "").changed() {
            changed = true;
        }
        let lbl = ui
            .add(egui::Label::new(text).wrap().selectable(false))
            .interact(Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if lbl.clicked() {
            *value = !*value;
            changed = true;
        }
    });
    changed
}

/// Checkboxes for what SponsorBlock removes. The last one cannot be turned off.
pub(super) fn sponsor_category_picker(ui: &mut egui::Ui, categories: &mut String) -> bool {
    let mut chosen: Vec<&str> = categories.split(',').filter(|c| !c.is_empty()).collect();
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        for (id, label) in SPONSOR_CATEGORIES {
            let mut on = chosen.contains(id);
            let is_last = on && chosen.len() == 1;
            if ui.add_enabled(!is_last, egui::Checkbox::new(&mut on, *label)).changed() {
                if on {
                    chosen.push(id);
                } else {
                    chosen.retain(|c| c != id);
                }
                changed = true;
            }
        }
    });
    if changed {
        *categories = chosen.join(",");
    }
    changed
}

pub(super) fn number_stepper(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    value: &mut usize,
    range: std::ops::RangeInclusive<usize>,
) -> bool {
    let min = *range.start();
    let max = *range.end();
    let mut changed = false;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.add_enabled_ui(*value > min, |ui| {
            let btn = egui::Button::new(RichText::new("-").size(13.0).strong().color(p.text))
                .fill(p.secondary_bg)
                .stroke(Stroke::new(1.0_f32, p.secondary_border))
                .corner_radius(CornerRadius::same(6))
                .min_size(Vec2::new(26.0, 26.0));
            if ui.add(btn).clicked() {
                *value = value.saturating_sub(1).max(min);
                changed = true;
            }
        });

        let dv = egui::DragValue::new(value)
            .range(min..=max)
            .speed(0.15)
            .min_decimals(0)
            .max_decimals(0);
        if ui.add_sized(Vec2::new(42.0, 26.0), dv).changed() {
            *value = (*value).clamp(min, max);
            changed = true;
        }

        ui.add_enabled_ui(*value < max, |ui| {
            let btn = egui::Button::new(RichText::new("+").size(13.0).strong().color(p.text))
                .fill(p.secondary_bg)
                .stroke(Stroke::new(1.0_f32, p.secondary_border))
                .corner_radius(CornerRadius::same(6))
                .min_size(Vec2::new(26.0, 26.0));
            if ui.add(btn).clicked() {
                *value = (*value + 1).min(max);
                changed = true;
            }
        });
    });

    changed
}

pub(super) fn card_frame(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    border: Color32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(13))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
}

pub(super) fn step_badge(ui: &mut egui::Ui, p: &ThemePalette, num: &str) {
    Frame::new()
        .fill(p.accent_bg)
        .stroke(Stroke::new(1.0_f32, p.border_accent))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(7, 4))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(num)
                        .font(FontId::monospace(10.5))
                        .strong()
                        .color(p.accent),
                )
                .selectable(false),
            );
        });
}

pub(super) fn pill_badge(ui: &mut egui::Ui, p: &ThemePalette, text: &str, accent: bool) {
    let (bg, border, fg) = if accent {
        (
            p.accent_bg,
            Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 80),
            p.accent,
        )
    } else {
        (p.surface_raised, p.border, p.muted)
    };
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(RichText::new(text).size(10.0).strong().color(fg))
                    .selectable(false),
            );
        });
}

pub(super) fn live_preview_badge(ui: &mut egui::Ui, p: &ThemePalette) {
    Frame::new()
        .fill(p.accent_bg)
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 80),
        ))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                icons::status_dot(ui, 3.0, p.accent, true);
                ui.add(
                    egui::Label::new(
                        RichText::new("LIVE PREVIEW")
                            .size(9.5)
                            .strong()
                            .color(p.accent),
                    )
                    .selectable(false),
                );
            });
        });
}

pub(super) fn colored_badge(ui: &mut egui::Ui, p: &ThemePalette, text: &str, color: Color32) {
    Frame::new()
        .fill(p.surface_raised)
        .stroke(Stroke::new(1.0_f32, color.linear_multiply(0.6)))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(RichText::new(text).size(10.0).strong().color(color))
                    .selectable(false),
            );
        });
}

pub(super) fn section_heading(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    step: Option<&str>,
    title: &str,
    badge: Option<(&str, bool)>,
) {
    ui.horizontal(|ui| {
        if let Some(s) = step {
            step_badge(ui, p, s);
        }
        ui.label(RichText::new(title).size(15.0).strong().color(p.text));
        if let Some((txt, accent)) = badge {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                pill_badge(ui, p, txt, accent);
            });
        }
    });
    ui.add_space(9.0);
}

/// Fully clickable single-surface navigation tab (never selects text on click).
pub(super) fn nav_tab(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    icon: TabIcon,
    label: &str,
    badge_count: Option<usize>,
    active: bool,
) -> egui::Response {
    let font = FontId::proportional(13.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), p.text);
    let badge_galley = badge_count.map(|n| {
        ui.painter()
            .layout_no_wrap(format!("{n}"), FontId::proportional(10.0), p.accent_text)
    });

    let pad_x = 12.0;
    let icon_w = 15.0;
    let gap = 7.0;
    let badge_w = badge_galley
        .as_ref()
        .map(|g| g.size().x + 14.0 + 6.0)
        .unwrap_or(0.0);
    let total_w = pad_x * 2.0 + icon_w + gap + galley.size().x + badge_w;
    let total_h = 34.0;

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(total_w, total_h), Sense::click());
    describe_button(&resp, ui, label, Some(active));
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    let fg = if active {
        p.accent
    } else if resp.hovered() {
        p.text
    } else {
        p.muted
    };

    if resp.hovered() && !active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(7), p.surface_raised);
    } else if active {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(7),
            Color32::from_rgba_unmultiplied(
                p.accent.r(),
                p.accent.g(),
                p.accent.b(),
                if p.is_light { 24 } else { 16 },
            ),
        );
    }

    let cy = rect.center().y;
    let icon_cx = rect.left() + pad_x + icon_w * 0.5;
    icons::paint_tab_icon(ui.painter(), egui::pos2(icon_cx, cy), 14.0, fg, icon);

    let text_x = rect.left() + pad_x + icon_w + gap;
    ui.painter().text(
        egui::pos2(text_x, cy),
        egui::Align2::LEFT_CENTER,
        label,
        font,
        fg,
    );

    if let Some(bg_galley) = badge_galley {
        let bx = text_x + galley.size().x + 7.0;
        let bw = bg_galley.size().x + 12.0;
        let bh = 17.0;
        let brect = egui::Rect::from_min_size(egui::pos2(bx, cy - bh * 0.5), Vec2::new(bw, bh));
        ui.painter().rect_filled(
            brect,
            CornerRadius::same(9),
            if active { p.accent } else { p.accent_bg },
        );
        ui.painter().text(
            brect.center(),
            egui::Align2::CENTER_CENTER,
            format!("{}", badge_count.unwrap()),
            FontId::proportional(10.0),
            if active { p.accent_text } else { p.accent },
        );
    }

    if active {
        ui.painter().line_segment(
            [
                egui::pos2(rect.left() + 6.0, rect.bottom() - 1.0),
                egui::pos2(rect.right() - 6.0, rect.bottom() - 1.0),
            ],
            Stroke::new(2.0_f32, p.accent),
        );
    }

    resp
}

pub(super) fn primary_button(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    label: &str,
    width: Option<f32>,
) -> egui::Response {
    let mut btn =
        egui::Button::new(RichText::new(label).size(12.5).strong().color(p.accent_text))
            .fill(p.accent)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(8));
    if let Some(w) = width {
        btn = btn.min_size(Vec2::new(w, 35.0));
    } else {
        btn = btn.min_size(Vec2::new(0.0, 34.0));
    }
    ui.add(btn)
}

pub(super) fn secondary_button(ui: &mut egui::Ui, p: &ThemePalette, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(12.0).strong().color(p.secondary_text))
            .fill(p.secondary_bg)
            .stroke(Stroke::new(1.0_f32, p.secondary_border))
            .corner_radius(CornerRadius::same(8))
            .min_size(Vec2::new(0.0, 34.0)),
    )
}

pub(super) fn secondary_button_with_arrow(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    label: &str,
    show_arrow: bool,
) -> egui::Response {
    let desired_w = if show_arrow { 108.0 } else { 98.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(desired_w, 32.0), Sense::click());
    describe_button(&resp, ui, label, None);
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let bg = if resp.hovered() {
        p.surface_raised
    } else {
        p.secondary_bg
    };
    let border = if resp.hovered() {
        p.border_hover
    } else {
        p.secondary_border
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(8),
        bg,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );

    let text_x = if show_arrow {
        rect.center().x - 8.0
    } else {
        rect.center().x
    };
    ui.painter().text(
        egui::pos2(text_x, rect.center().y),
        egui::Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.0),
        p.secondary_text,
    );
    if show_arrow {
        icons::paint_external_arrow(
            ui.painter(),
            egui::pos2(rect.right() - 16.0, rect.center().y),
            12.0,
            p.accent,
        );
    }
    resp
}

/// Names a custom-drawn button for screen readers.
fn describe_button(resp: &egui::Response, ui: &egui::Ui, label: &str, selected: Option<bool>) {
    resp.widget_info(|| match selected {
        Some(on) => egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), on, label),
        None => egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label),
    });
}

pub(super) fn download_action_button(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    label: &str,
    width: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 40.0), Sense::click());
    describe_button(&resp, ui, label, None);
    let enabled = ui.is_enabled();
    let resp = if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    };
    let alpha = if enabled { 1.0 } else { 0.45 };
    let bg = p.download_btn_bg.linear_multiply(alpha);
    let border = if resp.hovered() && enabled {
        p.accent
    } else {
        p.download_btn_border.linear_multiply(alpha)
    };
    let fg = p.download_btn_text.linear_multiply(alpha);

    ui.painter().rect(
        rect,
        CornerRadius::same(9),
        bg,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    ui.painter().text(
        egui::pos2(rect.center().x - 10.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        label,
        FontId::proportional(13.0),
        fg,
    );
    icons::paint_download_arrow(
        ui.painter(),
        egui::pos2(rect.right() - 20.0, rect.center().y),
        14.0,
        fg,
    );
    resp
}

pub(super) fn queue_action_button(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    label: &str,
    width: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 40.0), Sense::click());
    describe_button(&resp, ui, label, None);
    let enabled = ui.is_enabled();
    let resp = if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    };
    let alpha = if enabled { 1.0 } else { 0.45 };
    let bg = if resp.hovered() && enabled {
        p.surface_raised
    } else {
        p.secondary_bg
    }
    .linear_multiply(alpha);
    let border = if resp.hovered() && enabled {
        p.accent
    } else {
        p.secondary_border
    }
    .linear_multiply(alpha);
    let fg = p.secondary_text.linear_multiply(alpha);

    ui.painter().rect(
        rect,
        CornerRadius::same(9),
        bg,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    icons::paint_plus(
        ui.painter(),
        egui::pos2(rect.left() + 18.0, rect.center().y),
        13.0,
        p.accent.linear_multiply(alpha),
    );
    ui.painter().text(
        egui::pos2(rect.center().x + 8.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.5),
        fg,
    );
    resp
}

pub(super) fn compact_secondary_button(ui: &mut egui::Ui, p: &ThemePalette, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(11.0).strong().color(p.secondary_text))
            .fill(p.secondary_bg)
            .stroke(Stroke::new(1.0_f32, p.secondary_border))
            .corner_radius(CornerRadius::same(6))
            .min_size(Vec2::new(0.0, 26.0)),
    )
}

pub(super) fn compact_accent_outline_button(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    label: &str,
) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(11.0).strong().color(p.accent))
            .fill(p.accent_bg)
            .stroke(Stroke::new(1.0_f32, p.border_accent))
            .corner_radius(CornerRadius::same(6))
            .min_size(Vec2::new(0.0, 26.0)),
    )
}

pub(super) fn compact_danger_button(ui: &mut egui::Ui, p: &ThemePalette, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(11.0).strong().color(p.danger))
            .fill(p.danger_bg)
            .stroke(Stroke::new(1.0_f32, p.danger_border))
            .corner_radius(CornerRadius::same(6))
            .min_size(Vec2::new(0.0, 26.0)),
    )
}

pub(super) fn quiet_button(ui: &mut egui::Ui, p: &ThemePalette, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(11.5).color(p.muted))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(6)),
    )
}

pub(super) fn chevron_toggle_button(ui: &mut egui::Ui, p: &ThemePalette, open: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), p.surface_raised);
    }
    let color = if hovered { p.accent } else { p.muted };
    icons::paint_chevron(ui.painter(), rect.center(), 4.5, color, open);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

pub(super) fn link_button(ui: &mut egui::Ui, p: &ThemePalette, label: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(label).size(11.0).color(p.blue)).frame(false))
}

pub(super) fn preset_button(ui: &mut egui::Ui, p: &ThemePalette, label: &str, active: bool) -> egui::Response {
    let (bg, border, fg) = if active {
        (p.accent_bg, p.accent, p.accent)
    } else {
        (p.surface_raised, p.border, p.muted)
    };
    ui.add(
        egui::Button::new(RichText::new(label).size(11.0).color(fg))
            .fill(bg)
            .stroke(Stroke::new(1.0_f32, border))
            .corner_radius(CornerRadius::same(6)),
    )
}

pub(super) fn mode_card(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    width: f32,
    selected: bool,
    kind: u8,
    title: &str,
    subtitle: &str,
) -> egui::Response {
    let (bg, border, icon_col) = if selected {
        (p.accent_bg, p.accent, p.accent)
    } else {
        (p.input_bg, p.border, p.muted)
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 86.0), Sense::click());
    describe_button(&resp, ui, title, Some(selected));
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let stroke = if resp.hovered() && !selected {
        Stroke::new(1.0_f32, p.border_hover)
    } else {
        Stroke::new(1.0_f32, border)
    };
    ui.painter()
        .rect(rect, CornerRadius::same(9), bg, stroke, StrokeKind::Inside);

    let pad = rect.shrink2(Vec2::new(11.0, 10.0));
    match kind {
        0 => icons::paint_video_audio(ui.painter(), pad.left_top(), 20.0, icon_col),
        1 => icons::paint_audio_only(ui.painter(), pad.left_top(), 20.0, icon_col),
        _ => icons::paint_video_only(ui.painter(), pad.left_top(), 20.0, icon_col),
    }
    ui.painter().text(
        egui::pos2(pad.left(), pad.top() + 28.0),
        egui::Align2::LEFT_TOP,
        title,
        FontId::proportional(12.5),
        p.text,
    );
    ui.painter().text(
        egui::pos2(pad.left(), pad.top() + 47.0),
        egui::Align2::LEFT_TOP,
        subtitle,
        FontId::proportional(10.0),
        p.muted,
    );
    resp
}

pub(super) fn theme_swatch_card(
    ui: &mut egui::Ui,
    current: &ThemePalette,
    swatch: &ThemePalette,
    width: f32,
    selected: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 92.0), Sense::click());
    describe_button(&resp, ui, swatch.name, Some(selected));
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let border = if selected {
        Stroke::new(2.0_f32, current.accent)
    } else if resp.hovered() {
        Stroke::new(1.0_f32, current.border_hover)
    } else {
        Stroke::new(1.0_f32, current.border)
    };
    ui.painter()
        .rect(rect, CornerRadius::same(10), swatch.surface, border, StrokeKind::Inside);

    let pad = rect.shrink(10.0);
    for (i, col) in [swatch.bg, swatch.surface_raised, swatch.accent, swatch.blue]
        .iter()
        .enumerate()
    {
        let c = egui::pos2(pad.left() + 8.0 + i as f32 * 18.0, pad.top() + 8.0);
        ui.painter()
            .circle(c, 6.5, *col, Stroke::new(1.0_f32, swatch.border));
    }
    if selected {
        icons::paint_check(
            ui.painter(),
            egui::pos2(pad.right() - 8.0, pad.top() + 8.0),
            12.0,
            swatch.accent,
        );
    }
    ui.painter().text(
        egui::pos2(pad.left(), pad.top() + 28.0),
        egui::Align2::LEFT_TOP,
        swatch.name,
        FontId::proportional(13.0),
        swatch.text,
    );
    ui.painter().text(
        egui::pos2(pad.left(), pad.top() + 48.0),
        egui::Align2::LEFT_TOP,
        truncate_middle(swatch.subtitle, 28),
        FontId::proportional(10.0),
        swatch.muted,
    );
    resp
}

pub(super) fn styled_text_input(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    value: &mut String,
    hint: &str,
    invalid: bool,
) -> bool {
    let mut changed = false;
    Frame::new()
        .fill(p.input_bg)
        .stroke(Stroke::new(1.0_f32, if invalid { p.danger } else { p.border }))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(9, 6))
        .show(ui, |ui| {
            let te = egui::TextEdit::singleline(value)
                .hint_text(hint)
                .frame(false)
                .desired_width(f32::INFINITY);
            if ui.add(te).changed() {
                changed = true;
            }
        });
    changed
}

/// Smooth 60 FPS animated progress bar with sine-eased indeterminate pulse,
/// glossy shimmer sweep while downloading, and vibrant green glow when finished.
pub(super) fn draw_progress_bar(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    width: f32,
    height: f32,
    fraction: f32,
    indeterminate: bool,
    running: bool,
    finished: bool,
    color: Color32,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width.max(40.0), height), Sense::hover());
    let radius = CornerRadius::same((height * 0.5).round() as u8);
    let painter = ui.painter();

    painter.rect_filled(rect, radius, p.progress_track);

    let time = ui.ctx().input(|i| i.time);

    if finished {
        // Vibrant green complete bar with soft highlight
        painter.rect_filled(rect, radius, p.success);
        let top_highlight = egui::Rect::from_min_max(
            rect.left_top(),
            egui::pos2(rect.right(), rect.top() + (height * 0.42).max(1.5)),
        );
        painter.rect_filled(
            top_highlight,
            radius,
            Color32::from_rgba_unmultiplied(255, 255, 255, 45),
        );
        return;
    }

    if indeterminate {
        // Smooth cosine-eased back-and-forth sliding bar (never jumps harshly)
        let phase = (time * 2.2).sin() * 0.5 + 0.5; // smooth 0..1..0
        let bar_w = rect.width() * 0.30;
        let max_travel = (rect.width() - bar_w).max(0.0);
        let x0 = rect.left() + max_travel * (phase as f32);
        let fill = egui::Rect::from_min_max(
            egui::pos2(x0, rect.top()),
            egui::pos2((x0 + bar_w).min(rect.right()), rect.bottom()),
        );
        painter.rect_filled(fill, radius, color);

        // Soft inner glow center
        let core = fill.shrink2(Vec2::new(bar_w * 0.25, 0.0));
        if core.width() > 2.0 {
            painter.rect_filled(
                core,
                radius,
                Color32::from_rgba_unmultiplied(255, 255, 255, 55),
            );
        }
    } else if fraction > 0.0 {
        let clamped = fraction.clamp(0.0, 1.0);
        let fill_w = rect.width() * clamped;
        let fill = egui::Rect::from_min_max(
            rect.left_top(),
            egui::pos2(rect.left() + fill_w, rect.bottom()),
        );
        painter.rect_filled(fill, radius, color);

        // Animated glossy shimmer sweep across the filled portion while running
        if running && fill_w > 18.0 {
            let sweep_t = ((time * 0.85) % 1.0) as f32;
            let shimmer_w = (fill_w * 0.35).clamp(24.0, 90.0);
            let sx = rect.left() - shimmer_w + (fill_w + shimmer_w) * sweep_t;
            let srect = egui::Rect::from_min_max(
                egui::pos2(sx.max(fill.left()), fill.top()),
                egui::pos2((sx + shimmer_w).min(fill.right()), fill.bottom()),
            );
            if srect.width() > 2.0 {
                painter.rect_filled(
                    srect,
                    radius,
                    Color32::from_rgba_unmultiplied(255, 255, 255, 52),
                );
            }
        }
    }
}

pub(super) fn metric_cell(ui: &mut egui::Ui, p: &ThemePalette, label: &str, value: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(RichText::new(label).size(10.0).color(p.muted));
        ui.label(
            RichText::new(value)
                .font(FontId::monospace(11.5))
                .color(p.text),
        );
    });
}

pub(super) fn tool_row(ui: &mut egui::Ui, p: &ThemePalette, name: &str, path: Option<&str>) {
    Frame::new()
        .fill(p.input_bg)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let found = path.is_some();
                icons::status_dot(ui, 4.0, if found { p.success } else { p.amber }, found);
                ui.label(RichText::new(name).size(12.0).strong().color(p.text));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let full = path.unwrap_or("Not found");
                    let short = truncate_middle(full, 42);
                    ui.label(
                        RichText::new(short)
                            .font(FontId::monospace(10.0))
                            .color(if found { p.muted } else { p.amber }),
                    )
                    .on_hover_text(full);
                });
            });
        });
    ui.add_space(4.0);
}

pub(super) fn resolution_label(val: &str) -> &'static str {
    RESOLUTIONS
        .iter()
        .find(|(k, _)| *k == val)
        .map(|(_, v)| *v)
        .unwrap_or("Best available")
}

pub(super) fn container_label(val: &str) -> &'static str {
    CONTAINERS
        .iter()
        .find(|(k, _)| *k == val)
        .map(|(_, v)| *v)
        .unwrap_or("Automatic")
}

pub(super) fn audio_format_label(val: &str) -> &'static str {
    AUDIO_FORMATS
        .iter()
        .find(|(k, _)| *k == val)
        .map(|(_, v)| *v)
        .unwrap_or("MP3")
}

pub(super) fn audio_quality_label(val: &str) -> &'static str {
    AUDIO_QUALITIES
        .iter()
        .find(|(k, _)| *k == val)
        .map(|(_, v)| *v)
        .unwrap_or("Default")
}

pub(super) fn cookies_label(val: &str) -> &'static str {
    if val == "extension" {
        return "Current browser (Extension)";
    }
    COOKIE_BROWSERS
        .iter()
        .find(|(k, _)| *k == val)
        .map(|(_, v)| *v)
        .unwrap_or("No browser cookies")
}
