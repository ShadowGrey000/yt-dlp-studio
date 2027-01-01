//! Scheduled starts: the controls for choosing a time and the list of waiting items.

use super::*;

impl StudioApp {
    pub(super) fn add_start_time(&self, payload: &mut serde_json::Map<String, serde_json::Value>) {
        if let Some(at) = self.schedule_at {
            payload.insert("startAt".to_string(), at.into());
        }
    }

    /// Field and button for starting the current links later.
    pub(super) fn render_schedule_row(&mut self, ui: &mut egui::Ui, preview: &CommandPreview, can_run: bool) {
        let p = self.palette;
        let target = schedule::parse_clock(&self.schedule_time);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Or start at").size(11.5).color(p.muted));
            ui.allocate_ui(Vec2::new(66.0, 28.0), |ui| {
                styled_text_input(ui, &p, &mut self.schedule_time, "02:00", target.is_none());
            });
            let Some(target) = target else {
                ui.label(RichText::new("Use a 24-hour time such as 02:00.").size(10.5).color(p.danger));
                return;
            };
            let now = unix_now();
            let start_at = now + schedule::seconds_until(target, schedule::local_seconds_of_day());
            ui.add_enabled_ui(can_run, |ui| {
                if compact_secondary_button(ui, &p, "Schedule").clicked() {
                    self.schedule_download(preview, start_at);
                }
            });
            ui.label(RichText::new(schedule::describe_wait(start_at, now)).size(10.5).color(p.muted));
        });
    }

    fn schedule_download(&mut self, preview: &CommandPreview, start_at: u64) {
        let before = self.state.queue_count();
        self.schedule_at = Some(start_at);
        self.add_to_queue(preview);
        self.schedule_at = None;
        if self.playlist_fetching {
            self.toast("Reading the playlist. Choose its items, then click Schedule again.");
        } else if self.state.queue_count() > before {
            let wait = schedule::describe_wait(start_at, unix_now());
            self.toast(format!("Scheduled. It starts {wait}, even if you close this window."));
        }
    }

    /// Queue items that start by themselves, and those that could not start.
    pub(super) fn render_waiting_items(&mut self, ui: &mut egui::Ui, queue: &[QueueItemSummary]) {
        let p = self.palette;
        let waiting: Vec<&QueueItemSummary> = queue
            .iter()
            .filter(|q| q.start_at.is_some() || q.note.is_some())
            .collect();
        if waiting.is_empty() {
            return;
        }
        let now = unix_now();
        card_frame(ui, &p, p.border_accent, |ui| {
            section_heading(ui, &p, None, "Scheduled and waiting", Some((&waiting.len().to_string(), true)));
            ScrollArea::vertical().id_salt("waiting_items").max_height(220.0).show(ui, |ui| {
                for item in waiting {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.label(RichText::new(truncate_middle(&item.title, 56)).size(12.0).color(p.text))
                                .on_hover_text(&item.title);
                            let wait = item
                                .start_at
                                .map(|at| format!("Starts {}.", schedule::describe_wait(at, now)));
                            let text = [item.note.clone(), wait].into_iter().flatten().collect::<Vec<_>>().join(" ");
                            ui.label(RichText::new(text).size(10.5).color(p.muted));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if item.start_at.is_some() && quiet_button(ui, &p, "Cancel time").clicked() {
                                let body = serde_json::json!({"id": item.id, "startAt": null});
                                match self.state.command("/queue/schedule", body) {
                                    Ok(()) => self.toast("It now waits in the queue until you start it."),
                                    Err(e) => self.toast(e),
                                }
                            }
                            if compact_accent_outline_button(ui, &p, "Start now").clicked() {
                                if let Err((_, e)) = self.state.start_queued_now(&item.id) {
                                    self.toast(e);
                                }
                            }
                        });
                    });
                    ui.add_space(4.0);
                }
            });
        });
        ui.add_space(12.0);
    }
}
