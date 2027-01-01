//! Subscriptions tab.

use super::*;
use crate::subscriptions::Subscription;

const INTERVALS: &[(usize, &str)] = &[
    (1, "Every hour"),
    (6, "Every 6 hours"),
    (12, "Every 12 hours"),
    (24, "Every day"),
    (168, "Every week"),
];

fn interval_label(hours: usize) -> String {
    INTERVALS
        .iter()
        .find(|(h, _)| *h == hours)
        .map_or_else(|| format!("Every {hours} hours"), |(_, label)| label.to_string())
}

/// Shows the choices and returns the new one.
fn interval_picker(ui: &mut egui::Ui, id: &str, hours: usize) -> Option<usize> {
    let mut chosen = None;
    egui::ComboBox::from_id_salt(id)
        .width(130.0)
        .selected_text(interval_label(hours))
        .show_ui(ui, |ui| {
            for (value, label) in INTERVALS {
                if ui.selectable_label(*value == hours, *label).clicked() {
                    chosen = Some(*value);
                }
            }
        });
    chosen
}

impl StudioApp {
    pub(super) fn render_subscriptions_tab(&mut self, ui: &mut egui::Ui) {
        let p = self.palette;
        let snapshot = self.state.snapshot();

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(RichText::new("NEVER MISS A VIDEO").size(10.0).strong().color(p.accent));
                ui.label(RichText::new("Subscriptions").size(25.0).strong().color(p.text));
                ui.label(
                    RichText::new("New videos from these channels and playlists are downloaded automatically.")
                        .size(12.0)
                        .color(p.muted),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let can_check = !snapshot.subscriptions.is_empty() && !snapshot.subscriptions_checking;
                ui.add_enabled_ui(can_check, |ui| {
                    if secondary_button(ui, &p, "Check all now").clicked() {
                        self.run_subscription_command("/subscriptions/check", serde_json::json!({}));
                    }
                });
                if snapshot.subscriptions_checking {
                    ui.spinner();
                }
            });
        });
        ui.add_space(14.0);

        card_frame(ui, &p, p.border, |ui| {
            section_heading(ui, &p, None, "Add a channel or playlist", None);
            ui.horizontal(|ui| {
                ui.allocate_ui(Vec2::new((ui.available_width() - 290.0).max(200.0), 30.0), |ui| {
                    styled_text_input(
                        ui,
                        &p,
                        &mut self.subscription_url,
                        "https://www.youtube.com/@channel/videos",
                        false,
                    );
                });
                if let Some(hours) = interval_picker(ui, "new_subscription_interval", self.subscription_hours) {
                    self.subscription_hours = hours;
                }
                ui.add_enabled_ui(!self.subscription_url.trim().is_empty(), |ui| {
                    if primary_button(ui, &p, "Subscribe", Some(110.0)).clicked() {
                        self.add_subscription();
                    }
                });
            });
            ui.label(
                RichText::new("Uses the current Downloader settings and folder. Videos that are already there are not downloaded.")
                    .size(11.0)
                    .color(p.muted),
            );
            if !self.autostart {
                ui.label(
                    RichText::new("Checks stop when you restart Windows, until you open the app. To avoid that, turn on \"Start with Windows\" in App Settings.")
                        .size(11.0)
                        .color(p.amber),
                );
            }
        });
        ui.add_space(14.0);

        for subscription in &snapshot.subscriptions {
            self.render_subscription(ui, subscription, snapshot.subscriptions_checking);
            ui.add_space(10.0);
        }
    }

    fn render_subscription(&mut self, ui: &mut egui::Ui, subscription: &Subscription, checking: bool) {
        let p = self.palette;
        let id = &subscription.id;
        card_frame(ui, &p, p.border, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.horizontal(|ui| {
                        let color = if subscription.enabled { p.success } else { p.muted };
                        icons::status_dot(ui, 4.0, color, subscription.enabled);
                        ui.label(RichText::new(truncate_middle(&subscription.title, 48)).size(14.0).strong().color(p.text))
                            .on_hover_text(&subscription.url);
                    });
                    let next = if subscription.enabled {
                        format!("Next check {}", schedule::describe_wait(subscription.next_check, unix_now()))
                    } else {
                        "Paused".to_string()
                    };
                    let text = format!("{} · {next}", subscription.status);
                    ui.add(egui::Label::new(RichText::new(text).size(11.0).color(p.muted)).truncate())
                        .on_hover_text(&subscription.status);
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if compact_danger_button(ui, &p, "Unsubscribe").clicked() {
                        self.run_subscription_command("/subscriptions/remove", serde_json::json!({"id": id}));
                    }
                    let pause = if subscription.enabled { "Pause" } else { "Resume" };
                    if compact_secondary_button(ui, &p, pause).clicked() {
                        let body = serde_json::json!({"id": id, "enabled": !subscription.enabled});
                        self.run_subscription_command("/subscriptions/update", body);
                    }
                    ui.add_enabled_ui(!checking, |ui| {
                        if compact_secondary_button(ui, &p, "Check now").clicked() {
                            self.run_subscription_command("/subscriptions/check", serde_json::json!({"id": id}));
                        }
                    });
                    let hours = subscription.interval_hours as usize;
                    if let Some(hours) = interval_picker(ui, id, hours) {
                        let body = serde_json::json!({"id": id, "intervalHours": hours});
                        self.run_subscription_command("/subscriptions/update", body);
                    }
                });
            });
        });
    }

    fn add_subscription(&mut self) {
        let directory = match normalize_directory(&self.settings.directory) {
            Ok(directory) => directory,
            Err(e) => return self.toast(e),
        };
        let mut settings = self.settings.clone();
        settings.directory = directory;
        let body = serde_json::json!({
            "url": self.subscription_url.trim(),
            "intervalHours": self.subscription_hours,
            "settings": settings.to_json_map(),
        });
        if self.run_subscription_command("/subscriptions/add", body) {
            self.subscription_url.clear();
            self.toast("Subscribed. New videos will be downloaded from now on.");
        }
    }

    fn run_subscription_command(&mut self, path: &str, body: serde_json::Value) -> bool {
        match self.state.command(path, body) {
            Ok(()) => true,
            Err(e) => {
                self.toast(e);
                false
            }
        }
    }
}
