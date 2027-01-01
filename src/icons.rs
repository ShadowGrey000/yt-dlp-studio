use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

/// Filled or ring status indicator dot (replaces missing Unicode ● / ○).
pub fn status_dot(ui: &mut egui::Ui, radius: f32, color: Color32, filled: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(radius * 2.0 + 4.0), Sense::hover());
    if filled {
        ui.painter().circle_filled(rect.center(), radius, color);
    } else {
        ui.painter()
            .circle_stroke(rect.center(), radius, Stroke::new(1.5_f32, color));
    }
}

/// Crisp vector checkmark inside a circle or standalone (replaces missing ✓).
pub fn paint_check(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let s = size * 0.45;
    let p1 = Pos2::new(center.x - s * 0.9, center.y + s * 0.05);
    let p2 = Pos2::new(center.x - s * 0.2, center.y + s * 0.75);
    let p3 = Pos2::new(center.x + s * 0.95, center.y - s * 0.65);
    let stroke = Stroke::new(1.8_f32, color);
    painter.line_segment([p1, p2], stroke);
    painter.line_segment([p2, p3], stroke);
}

/// Crisp vector chevron pointing down (open=true) or right (open=false).
pub fn chevron_icon(ui: &mut egui::Ui, size: f32, color: Color32, open: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_chevron(ui.painter(), rect.center(), size * 0.35, color, open);
}

pub fn paint_chevron(painter: &egui::Painter, c: Pos2, r: f32, color: Color32, open: bool) {
    let stroke = Stroke::new(1.6_f32, color);
    if open {
        painter.line_segment([Pos2::new(c.x - r, c.y - r * 0.4), Pos2::new(c.x, c.y + r * 0.6)], stroke);
        painter.line_segment([Pos2::new(c.x, c.y + r * 0.6), Pos2::new(c.x + r, c.y - r * 0.4)], stroke);
    } else {
        painter.line_segment([Pos2::new(c.x - r * 0.4, c.y - r), Pos2::new(c.x + r * 0.6, c.y)], stroke);
        painter.line_segment([Pos2::new(c.x + r * 0.6, c.y), Pos2::new(c.x - r * 0.4, c.y + r)], stroke);
    }
}

/// Video + Audio icon: rounded monitor frame with inner play triangle (replaces ▣).
pub fn paint_video_audio(painter: &egui::Painter, top_left: Pos2, size: f32, color: Color32) {
    let rect = Rect::from_min_size(top_left, Vec2::new(size, size * 0.8));
    painter.rect_stroke(
        rect,
        CornerRadius::same(3),
        Stroke::new(1.6_f32, color),
        StrokeKind::Inside,
    );
    let c = rect.center();
    let r = size * 0.19;
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(c.x - r * 0.6, c.y - r),
            Pos2::new(c.x + r, c.y),
            Pos2::new(c.x - r * 0.6, c.y + r),
        ],
        color,
        Stroke::NONE,
    ));
}

/// Audio-only icon: crisp equalizer bars (replaces ♫).
pub fn paint_audio_only(painter: &egui::Painter, top_left: Pos2, size: f32, color: Color32) {
    let heights = [0.42, 0.88, 0.62, 0.95, 0.50];
    let bar_w = (size / 7.5).max(2.0);
    let gap = (size - bar_w * heights.len() as f32) / (heights.len() as f32 - 1.0);
    let base_y = top_left.y + size * 0.88;
    for (i, h) in heights.iter().enumerate() {
        let bh = size * 0.82 * h;
        let x = top_left.x + i as f32 * (bar_w + gap);
        let rect = Rect::from_min_max(Pos2::new(x, base_y - bh), Pos2::new(x + bar_w, base_y));
        painter.rect_filled(rect, CornerRadius::same(1), color);
    }
}

/// Video-only icon: filmstrip frame (replaces ▷).
pub fn paint_video_only(painter: &egui::Painter, top_left: Pos2, size: f32, color: Color32) {
    let rect = Rect::from_min_size(top_left, Vec2::new(size, size * 0.8));
    let stroke = Stroke::new(1.6_f32, color);
    painter.rect_stroke(rect, CornerRadius::same(3), stroke, StrokeKind::Inside);
    let x1 = rect.left() + size * 0.24;
    let x2 = rect.right() - size * 0.24;
    painter.line_segment([Pos2::new(x1, rect.top()), Pos2::new(x1, rect.bottom())], stroke);
    painter.line_segment([Pos2::new(x2, rect.top()), Pos2::new(x2, rect.bottom())], stroke);
    // Horizontal film sprocket ticks
    for frac in [0.33, 0.66] {
        let y = rect.top() + rect.height() * frac;
        painter.line_segment([Pos2::new(rect.left(), y), Pos2::new(x1, y)], Stroke::new(1.2_f32, color));
        painter.line_segment([Pos2::new(x2, y), Pos2::new(rect.right(), y)], Stroke::new(1.2_f32, color));
    }
}

/// Download arrow icon (replaces ↓).
pub fn paint_download_arrow(painter: &egui::Painter, c: Pos2, size: f32, color: Color32) {
    let s = size * 0.42;
    let stroke = Stroke::new(1.7_f32, color);
    painter.line_segment([Pos2::new(c.x, c.y - s), Pos2::new(c.x, c.y + s * 0.55)], stroke);
    painter.line_segment(
        [Pos2::new(c.x - s * 0.65, c.y + s * 0.05), Pos2::new(c.x, c.y + s * 0.7)],
        stroke,
    );
    painter.line_segment(
        [Pos2::new(c.x + s * 0.65, c.y + s * 0.05), Pos2::new(c.x, c.y + s * 0.7)],
        stroke,
    );
    painter.line_segment(
        [Pos2::new(c.x - s * 0.75, c.y + s), Pos2::new(c.x + s * 0.75, c.y + s)],
        stroke,
    );
}

/// External link / popout arrow icon (replaces ↗).
pub fn paint_external_arrow(painter: &egui::Painter, c: Pos2, size: f32, color: Color32) {
    let s = size * 0.36;
    let stroke = Stroke::new(1.5_f32, color);
    painter.line_segment([Pos2::new(c.x - s, c.y + s), Pos2::new(c.x + s, c.y - s)], stroke);
    painter.line_segment([Pos2::new(c.x - s * 0.15, c.y - s), Pos2::new(c.x + s, c.y - s)], stroke);
    painter.line_segment([Pos2::new(c.x + s, c.y - s), Pos2::new(c.x + s, c.y + s * 0.15)], stroke);
}

/// Corner L-arrow icon (replaces ↳).
pub fn info_corner_icon(ui: &mut egui::Ui, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let c = rect.center();
    let s = size * 0.35;
    let stroke = Stroke::new(1.6_f32, color);
    ui.painter()
        .line_segment([Pos2::new(c.x - s, c.y - s), Pos2::new(c.x - s, c.y + s * 0.4)], stroke);
    ui.painter()
        .line_segment([Pos2::new(c.x - s, c.y + s * 0.4), Pos2::new(c.x + s, c.y + s * 0.4)], stroke);
    ui.painter()
        .line_segment([Pos2::new(c.x + s * 0.45, c.y - s * 0.1), Pos2::new(c.x + s, c.y + s * 0.4)], stroke);
    ui.painter()
        .line_segment([Pos2::new(c.x + s * 0.45, c.y + s * 0.9), Pos2::new(c.x + s, c.y + s * 0.4)], stroke);
}

/// Play triangle icon.
pub fn paint_play(painter: &egui::Painter, c: Pos2, size: f32, color: Color32) {
    let r = size * 0.38;
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(c.x - r * 0.65, c.y - r),
            Pos2::new(c.x + r, c.y),
            Pos2::new(c.x - r * 0.65, c.y + r),
        ],
        color,
        Stroke::NONE,
    ));
}

/// Pause two-bars icon.
pub fn paint_pause(painter: &egui::Painter, c: Pos2, size: f32, color: Color32) {
    let h = size * 0.72;
    let w = (size * 0.22).max(2.0);
    let gap = size * 0.16;
    painter.rect_filled(
        Rect::from_center_size(Pos2::new(c.x - gap - w * 0.5, c.y), Vec2::new(w, h)),
        CornerRadius::same(1),
        color,
    );
    painter.rect_filled(
        Rect::from_center_size(Pos2::new(c.x + gap + w * 0.5, c.y), Vec2::new(w, h)),
        CornerRadius::same(1),
        color,
    );
}

/// Stop square icon.
pub fn paint_stop(painter: &egui::Painter, c: Pos2, size: f32, color: Color32) {
    let s = size * 0.62;
    painter.rect_filled(
        Rect::from_center_size(c, Vec2::splat(s)),
        CornerRadius::same(2),
        color,
    );
}

/// Plus icon (Add to Queue).
pub fn paint_plus(painter: &egui::Painter, c: Pos2, size: f32, color: Color32) {
    let r = size * 0.38;
    let stroke = Stroke::new(1.7_f32, color);
    painter.line_segment([Pos2::new(c.x - r, c.y), Pos2::new(c.x + r, c.y)], stroke);
    painter.line_segment([Pos2::new(c.x, c.y - r), Pos2::new(c.x, c.y + r)], stroke);
}

/// Tab icon enum rendered cleanly with custom vector shapes.
#[derive(Debug, Clone, Copy)]
pub enum TabIcon {
    Downloader,
    Active,
    Finished,
    Queue,
    Subscriptions,
    Settings,
    Extension,
}

pub fn paint_tab_icon(painter: &egui::Painter, c: Pos2, size: f32, color: Color32, kind: TabIcon) {
    let s = size * 0.38;
    let stroke = Stroke::new(1.5_f32, color);
    match kind {
        TabIcon::Downloader => paint_download_arrow(painter, c, size, color),
        TabIcon::Active => {
            // Pulse / lightning waveform
            let pts = [
                Pos2::new(c.x - s * 1.1, c.y + s * 0.1),
                Pos2::new(c.x - s * 0.45, c.y + s * 0.1),
                Pos2::new(c.x - s * 0.1, c.y - s * 0.85),
                Pos2::new(c.x + s * 0.25, c.y + s * 0.85),
                Pos2::new(c.x + s * 0.55, c.y + s * 0.1),
                Pos2::new(c.x + s * 1.1, c.y + s * 0.1),
            ];
            for pair in pts.windows(2) {
                painter.line_segment([pair[0], pair[1]], stroke);
            }
        }
        TabIcon::Finished => {
            // Circle with crisp checkmark inside
            painter.circle_stroke(c, s * 1.05, stroke);
            paint_check(painter, c, size * 0.58, color);
        }
        TabIcon::Queue => {
            // 3 stacked horizontal list lines
            for dy in [-s * 0.65, 0.0, s * 0.65] {
                painter.line_segment(
                    [Pos2::new(c.x - s, c.y + dy), Pos2::new(c.x + s, c.y + dy)],
                    stroke,
                );
            }
        }
        TabIcon::Subscriptions => {
            // Bell
            let bell = [
                Pos2::new(c.x - s, c.y + s * 0.5),
                Pos2::new(c.x - s * 0.7, c.y + s * 0.1),
                Pos2::new(c.x - s * 0.6, c.y - s * 0.55),
                Pos2::new(c.x, c.y - s * 1.05),
                Pos2::new(c.x + s * 0.6, c.y - s * 0.55),
                Pos2::new(c.x + s * 0.7, c.y + s * 0.1),
                Pos2::new(c.x + s, c.y + s * 0.5),
                Pos2::new(c.x - s, c.y + s * 0.5),
            ];
            for pair in bell.windows(2) {
                painter.line_segment([pair[0], pair[1]], stroke);
            }
            painter.circle_filled(Pos2::new(c.x, c.y + s * 0.95), 1.6, color);
        }
        TabIcon::Settings => {
            // Sliders icon (2 lines with knobs)
            painter.line_segment(
                [Pos2::new(c.x - s, c.y - s * 0.45), Pos2::new(c.x + s, c.y - s * 0.45)],
                stroke,
            );
            painter.circle_filled(Pos2::new(c.x - s * 0.3, c.y - s * 0.45), 2.3, color);
            painter.line_segment(
                [Pos2::new(c.x - s, c.y + s * 0.45), Pos2::new(c.x + s, c.y + s * 0.45)],
                stroke,
            );
            painter.circle_filled(Pos2::new(c.x + s * 0.35, c.y + s * 0.45), 2.3, color);
        }
        TabIcon::Extension => {
            // Plug / box with link corner
            let rect = Rect::from_center_size(c, Vec2::splat(size * 0.68));
            painter.rect_stroke(rect, CornerRadius::same(2), stroke, StrokeKind::Inside);
            painter.circle_filled(c, 2.0, color);
        }
    }
}
