//! Persistent bottom bar showing the current download.

use super::*;

impl StudioApp {
    pub(super) fn render_bottom_process_bar(
        &mut self,
        ctx: &egui::Context,
        active_count: usize,
        finished_count: usize,
        queue_count: usize,
        dt: f32,
    ) {
        let p = self.palette;
        let primary = self.state.primary_process();
        let dl_cnt = self.state.downloading_count();
        let pp_cnt = self.state.processing_count();

        egui::TopBottomPanel::bottom("process_bar")
            .frame(
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .inner_margin(Margin::symmetric(20, 10)),
            )
            .show(ctx, |ui| {
                if let Some(job) = primary {
                    let running = !job.status.is_terminal();
                    let bar_color = status_color(&p, job.status);
                    let known = job.percent.is_some() && job.progress_known;
                    let (smooth_frac, _) = self.smooth_progress(&job, dt);
                    let indeterminate = matches!(
                        job.status,
                        JobStatus::Extracting | JobStatus::Postprocessing | JobStatus::Cancelling
                    ) || (job.status == JobStatus::Downloading && !known);

                    let pct_label = match job.status {
                        JobStatus::Finished => "100%".to_string(),
                        JobStatus::Error => "Failed".to_string(),
                        JobStatus::Cancelled => "Stopped".to_string(),
                        JobStatus::Downloading if known => {
                            format!("{:.1}%", (smooth_frac * 100.0).clamp(0.0, 100.0))
                        }
                        JobStatus::Postprocessing => "Processing…".to_string(),
                        JobStatus::Cancelling => "Stopping…".to_string(),
                        _ => "Working…".to_string(),
                    };

                    ui.horizontal(|ui| {
                        icons::status_dot(ui, 4.5, bar_color, true);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.horizontal(|ui| {
                                let title_str = truncate_middle(&job.title, 42);
                                ui.label(RichText::new(title_str).size(12.0).strong().color(p.text));
                                if active_count > 1 {
                                    pill_badge(
                                        ui,
                                        &p,
                                        &format!("DL {dl_cnt} · FFmpeg {pp_cnt}"),
                                        true,
                                    );
                                }
                            });
                            ui.label(
                                RichText::new(format!(
                                    "{} · {} · {} · ETA {}",
                                    job.phase_label, job.speed, job.size, job.eta
                                ))
                                .size(10.5)
                                .color(if job.status == JobStatus::Finished {
                                    p.success
                                } else {
                                    p.muted
                                }),
                            );
                        });

                        ui.add_space(12.0);

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if running {
                                if compact_danger_button(ui, &p, "Stop").clicked() {
                                    let _ = self.state.cancel_job(&job.job_id);
                                    self.toast("Stopping download…");
                                }
                            }
                            if compact_secondary_button(ui, &p, "Active").clicked() {
                                self.tab = ActiveTab::Active;
                            }
                            if queue_count > 0 {
                                if compact_accent_outline_button(
                                    ui,
                                    &p,
                                    &format!("Queue: {queue_count}"),
                                )
                                .clicked()
                                {
                                    self.tab = ActiveTab::Queue;
                                }
                            }
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(&pct_label)
                                    .font(FontId::monospace(12.5))
                                    .strong()
                                    .color(bar_color),
                            );
                            ui.add_space(8.0);
                            let bar_w = ui.available_width().clamp(90.0, 260.0);
                            draw_progress_bar(
                                ui,
                                &p,
                                bar_w,
                                8.0,
                                smooth_frac,
                                indeterminate,
                                running,
                                job.status == JobStatus::Finished,
                                bar_color,
                            );
                        });
                    });
                } else {
                    ui.horizontal(|ui| {
                        icons::status_dot(ui, 4.0, p.success, true);
                        ui.label(
                            RichText::new("No active downloads")
                                .size(11.5)
                                .strong()
                                .color(p.text),
                        );
                        ui.label(RichText::new("·").size(11.5).color(p.muted));
                        ui.label(
                            RichText::new(format!("Local API 127.0.0.1:{}", self.state.port))
                                .size(11.0)
                                .color(p.muted),
                        );
                        let ext_clients = self.state.active_extension_clients();
                        if ext_clients > 0 {
                            ui.label(RichText::new("·").size(11.0).color(p.accent));
                            ui.label(
                                RichText::new(format!("{ext_clients} extension connected"))
                                    .size(11.0)
                                    .color(p.accent),
                            );
                        }

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} · DL max {} · Processing max {}",
                                    p.name,
                                    self.app_settings.max_concurrent,
                                    self.app_settings.max_concurrent_processing
                                ))
                                .size(10.5)
                                .color(p.muted),
                            );
                            if queue_count > 0 {
                                ui.add_space(8.0);
                                if compact_accent_outline_button(
                                    ui,
                                    &p,
                                    &format!("Queue: {queue_count}"),
                                )
                                .clicked()
                                {
                                    self.tab = ActiveTab::Queue;
                                }
                            }
                            if finished_count > 0 {
                                ui.add_space(6.0);
                                if compact_secondary_button(
                                    ui,
                                    &p,
                                    &format!("Finished: {finished_count}"),
                                )
                                .clicked()
                                {
                                    self.tab = ActiveTab::Finished;
                                }
                            }
                        });
                    });
                }
            });
    }
}
