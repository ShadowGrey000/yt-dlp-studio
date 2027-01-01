//! Playlist picker and resume-conflict dialogs.

use super::*;

impl StudioApp {
    pub(super) fn render_playlist_picker_modal(&mut self, ctx: &egui::Context) {
        if !self.playlist_modal_open || self.playlist_entries.is_empty() {
            return;
        }
        let p = self.palette;
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("playlist_picker_backdrop"))
            .fixed_pos(screen.min)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let (_, _) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(
                    screen,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(4, 10, 19, 185),
                );
            });

        let total_entries = self.playlist_entries.len();
        let selected_count = self.playlist_selected.len();
        let is_audio = self.settings.download_mode == "audio-only";
        let media_plural = if is_audio {
            if total_entries == 1 { "audio" } else { "audios" }
        } else if total_entries == 1 {
            "video"
        } else {
            "videos"
        };
        let media_tag = if is_audio { "AUDIO" } else { "VIDEO" };

        let mut close_modal = false;
        let mut do_start = false;
        let mut do_queue = false;

        egui::Window::new("Select Playlist Items")
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(640.0)
            .max_width(680.0)
            .order(egui::Order::Foreground)
            .frame(
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.5_f32, p.border_accent))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(18)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    colored_badge(ui, &p, "PLAYLIST", p.accent);
                    ui.label(
                        RichText::new(truncate_middle(&self.playlist_title, 46))
                            .size(16.0)
                            .strong()
                            .color(p.text),
                    )
                    .on_hover_text(&self.playlist_title);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if quiet_button(ui, &p, "Close").clicked() {
                            close_modal = true;
                        }
                    });
                });

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    pill_badge(ui, &p, &format!("{total_entries} {media_plural}"), true);
                    pill_badge(
                        ui,
                        &p,
                        &format!("{selected_count}/{total_entries} selected"),
                        false,
                    );
                    if let Some(ref uploader) = self.playlist_uploader {
                        ui.label(
                            RichText::new(format!("by {uploader}"))
                                .size(11.0)
                                .color(p.muted),
                        );
                    }
                });

                ui.add_space(6.0);
                ui.label(
                    RichText::new("Uncheck any files you want to exclude. All selected items will download together under one playlist group using your parallel Download & Processing limits.")
                        .size(11.5)
                        .color(p.muted),
                );

                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    if link_button(ui, &p, "Select all").clicked() {
                        self.playlist_selected = (0..total_entries).collect();
                    }
                    if link_button(ui, &p, "Deselect all").clicked() {
                        self.playlist_selected.clear();
                    }
                    if link_button(ui, &p, "Invert selection").clicked() {
                        let next: HashSet<usize> = (0..total_entries)
                            .filter(|i| !self.playlist_selected.contains(i))
                            .collect();
                        self.playlist_selected = next;
                    }
                });

                if total_entries > 6 {
                    ui.add_space(6.0);
                    styled_text_input(
                        ui,
                        &p,
                        &mut self.playlist_filter,
                        "Filter playlist items by title…",
                        false,
                    );
                }

                ui.add_space(8.0);
                let filter_lc = self.playlist_filter.trim().to_ascii_lowercase();
                let entries_snapshot = self.playlist_entries.clone();
                let mut toggle_indices: Vec<(usize, bool)> = Vec::new();

                ScrollArea::vertical()
                    .id_salt("playlist_modal_scroll")
                    .max_height(320.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let mut shown = 0usize;
                        for (idx, entry) in entries_snapshot.iter().enumerate() {
                            if !filter_lc.is_empty()
                                && !entry.title.to_ascii_lowercase().contains(&filter_lc)
                                && !entry
                                    .uploader
                                    .as_deref()
                                    .unwrap_or("")
                                    .to_ascii_lowercase()
                                    .contains(&filter_lc)
                            {
                                continue;
                            }
                            shown += 1;
                            let mut checked = self.playlist_selected.contains(&idx);
                            let row_bg = if checked {
                                Color32::from_rgba_unmultiplied(
                                    p.accent.r(),
                                    p.accent.g(),
                                    p.accent.b(),
                                    if p.is_light { 16 } else { 10 },
                                )
                            } else {
                                p.input_bg
                            };
                            Frame::new()
                                .fill(row_bg)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        if ui.checkbox(&mut checked, "").changed() {
                                            toggle_indices.push((idx, checked));
                                        }
                                        ui.label(
                                            RichText::new(format!("#{}", entry.index))
                                                .font(FontId::monospace(10.5))
                                                .color(p.muted),
                                        );
                                        let title_resp = ui
                                            .add(
                                                egui::Label::new(
                                                    RichText::new(truncate_middle(
                                                        &entry.title,
                                                        54,
                                                    ))
                                                    .size(11.5)
                                                    .color(if checked { p.text } else { p.muted }),
                                                )
                                                .sense(Sense::click()),
                                            )
                                            .on_hover_text(&entry.title);
                                        if title_resp.clicked() {
                                            toggle_indices.push((idx, !checked));
                                        }
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                ui.label(
                                                    RichText::new(&entry.duration_label)
                                                        .font(FontId::monospace(10.5))
                                                        .color(p.muted),
                                                );
                                                colored_badge(
                                                    ui,
                                                    &p,
                                                    media_tag,
                                                    if is_audio { p.blue } else { p.accent },
                                                );
                                            },
                                        );
                                    });
                                });
                            ui.add_space(3.0);
                        }
                        if shown == 0 {
                            ui.label(
                                RichText::new("No playlist items match your filter.")
                                    .size(11.0)
                                    .color(p.muted),
                            );
                        }
                    });

                for (idx, now_checked) in toggle_indices {
                    if now_checked {
                        self.playlist_selected.insert(idx);
                    } else {
                        self.playlist_selected.remove(&idx);
                    }
                }

                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!(
                        "Pipeline: DL max {} · Processing max {} — next file downloads while the previous one processes.",
                        self.app_settings.max_concurrent,
                        self.app_settings.max_concurrent_processing
                    ))
                    .size(10.5)
                    .color(p.muted),
                );

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let sel = self.playlist_selected.len();
                    ui.add_enabled_ui(sel > 0, |ui| {
                        if primary_button(
                            ui,
                            &p,
                            &format!("Start playlist ({sel})"),
                            None,
                        )
                        .clicked()
                        {
                            do_start = true;
                        }
                        if secondary_button(ui, &p, &format!("Add {sel} to Queue")).clicked() {
                            do_queue = true;
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if quiet_button(ui, &p, "Cancel").clicked() {
                            close_modal = true;
                        }
                    });
                });
            });

        if do_start {
            self.playlist_modal_open = false;
            let preview = build_preview(&self.settings, &self.urls_text);
            let selected = self.selected_playlist_entries();
            self.start_playlist_entries(&preview, &selected);
        } else if do_queue {
            self.playlist_modal_open = false;
            let preview = build_preview(&self.settings, &self.urls_text);
            let selected = self.selected_playlist_entries();
            self.queue_playlist_entries(&preview, &selected);
        } else if close_modal {
            self.playlist_modal_open = false;
        }
    }

    pub(super) fn request_resume_or_retry(&mut self, job: &JobSnapshot) {
        let is_resume = job.status == JobStatus::Cancelled;
        match self.state.retry_job(&job.job_id) {
            Ok(new_id) => {
                self.expanded_logs.insert(new_id);
                self.toast(if is_resume {
                    "Resuming download…"
                } else {
                    "Redownloading…"
                });
                if self.app_settings.auto_switch_to_active {
                    self.tab = ActiveTab::Active;
                }
            }
            Err((409, _)) => {
                self.pending_resume_conflict =
                    Some((job.job_id.clone(), job.title.clone(), is_resume));
            }
            Err((_, e)) => self.toast(e),
        }
    }

    pub(super) fn render_resume_conflict_modal(&mut self, ctx: &egui::Context) {
        let Some((job_id, job_title, is_resume)) = self.pending_resume_conflict.clone() else {
            return;
        };
        let p = self.palette;
        let active_title = self
            .state
            .primary_process()
            .map(|j| j.title)
            .unwrap_or_else(|| "an active download".to_string());

        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("resume_conflict_backdrop"))
            .fixed_pos(screen.min)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let (_, _) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(
                    screen,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(4, 10, 19, 175),
                );
            });

        let mut close_modal = false;
        egui::Window::new("Download Slot Is Busy")
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(480.0)
            .max_width(500.0)
            .order(egui::Order::Foreground)
            .frame(
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.5_f32, p.border_accent))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(22)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    icons::status_dot(ui, 5.0, p.amber, true);
                    ui.label(
                        RichText::new("An active download is already running")
                            .size(16.0)
                            .strong()
                            .color(p.text),
                    );
                });
                ui.add_space(10.0);

                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "Currently downloading: {}",
                            truncate_middle(&active_title, 54)
                        ))
                        .size(12.0)
                        .color(p.muted),
                    )
                    .wrap(),
                );
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "{}: {}",
                            if is_resume { "Selected to resume" } else { "Selected to redownload" },
                            truncate_middle(&job_title, 54)
                        ))
                        .size(12.0)
                        .strong()
                        .color(p.text),
                    )
                    .wrap(),
                );
                ui.add_space(10.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Would you like to add this download to the Queue, or download it now and move the currently active download to the front of the Queue?",
                        )
                        .size(11.5)
                        .color(p.muted),
                    )
                    .wrap(),
                );

                ui.add_space(16.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if primary_button(ui, &p, "Download Now (Move Active to Queue)", None).clicked()
                    {
                        match self.state.swap_active_to_queue_and_start(&job_id) {
                            Ok(new_id) => {
                                self.expanded_logs.insert(new_id);
                                self.toast("Moved active download to Queue and started selected download.");
                                if self.app_settings.auto_switch_to_active {
                                    self.tab = ActiveTab::Active;
                                }
                            }
                            Err((_, e)) => self.toast(e),
                        }
                        close_modal = true;
                    }
                    if secondary_button(ui, &p, "Move to Queue").clicked() {
                        match self.state.move_job_to_queue(&job_id) {
                            Ok(()) => self.toast("Moved download to Queue."),
                            Err(e) => self.toast(e),
                        }
                        close_modal = true;
                    }
                    if quiet_button(ui, &p, "Cancel").clicked() {
                        close_modal = true;
                    }
                });
            });

        if close_modal || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.pending_resume_conflict = None;
        }
    }
}
