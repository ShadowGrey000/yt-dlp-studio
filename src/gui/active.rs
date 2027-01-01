//! Active Downloads tab.

use super::*;

impl StudioApp {
    pub(super) fn render_view_switcher(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = self.palette;
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (id, label) in [
                ("cards", "Cards"),
                ("grid", "Grid"),
                ("list", "List"),
                ("compact", "Compact"),
            ] {
                let active = self.app_settings.view_mode == id;
                if preset_button(ui, &p, label, active).clicked() && !active {
                    self.app_settings.view_mode = id.to_string();
                    changed = true;
                }
            }
        });
        if changed {
            self.mark_app_settings_dirty(ctx);
        }
    }

    pub(super) fn render_jobs_in_current_view(
        &mut self,
        ui: &mut egui::Ui,
        jobs: &[JobSnapshot],
        dt: f32,
    ) {
        let mode = self.app_settings.view_mode.clone();
        match mode.as_str() {
            "grid" => {
                let avail = ui.available_width();
                let cols = if avail >= 1120.0 {
                    3
                } else if avail >= 680.0 {
                    2
                } else {
                    1
                };
                let gap = 12.0;
                let col_w = ((avail - gap * (cols as f32 - 1.0)) / cols as f32).max(260.0);
                for chunk in jobs.chunks(cols) {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for job in chunk {
                            ui.allocate_ui_with_layout(
                                Vec2::new(col_w, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_width(col_w);
                                    self.render_job_grid_card(ui, job, dt);
                                },
                            );
                        }
                    });
                    ui.add_space(12.0);
                }
            }
            "list" => {
                for job in jobs {
                    self.render_job_list_row(ui, job, dt);
                    ui.add_space(6.0);
                }
            }
            "compact" => {
                let p = self.palette;
                card_frame(ui, &p, p.border, |ui| {
                    // Header row
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("STATUS").size(10.0).strong().color(p.muted));
                        ui.add_space(56.0);
                        ui.label(RichText::new("TITLE & FORMAT").size(10.0).strong().color(p.muted));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new("ACTIONS").size(10.0).strong().color(p.muted));
                            ui.add_space(76.0);
                            ui.label(RichText::new("PROGRESS").size(10.0).strong().color(p.muted));
                        });
                    });
                    ui.separator();
                    for (idx, job) in jobs.iter().enumerate() {
                        if idx > 0 {
                            ui.separator();
                        }
                        self.render_job_compact_row(ui, job, dt);
                    }
                });
            }
            _ => {
                for job in jobs {
                    self.render_job_card(ui, job, dt);
                    ui.add_space(12.0);
                }
            }
        }
    }

    pub(super) fn render_active_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, dt: f32) {
        let p = self.palette;
        let all_jobs = self.state.list_jobs();
        let all_queue = self.state.list_queue();
        let active_jobs: Vec<JobSnapshot> = all_jobs
            .iter()
            .filter(|j| !j.status.is_terminal())
            .cloned()
            .collect();
        let dl_count = self.state.downloading_count();
        let pp_count = self.state.processing_count();
        let finished_count = self.state.finished_count();

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(RichText::new("LIVE MONITOR").size(10.0).strong().color(p.accent));
                ui.label(RichText::new("Active Downloads").size(25.0).strong().color(p.text));
                ui.label(
                    RichText::new(format!(
                        "Downloading {dl_count}/{} · Processing {pp_count}/{}",
                        self.app_settings.max_concurrent,
                        self.app_settings.max_concurrent_processing
                    ))
                    .size(12.0)
                    .color(p.muted),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(!active_jobs.is_empty(), |ui| {
                    if compact_danger_button(ui, &p, "Stop All").clicked() {
                        self.state.cancel_all();
                        self.toast("Stopping all active downloads…");
                    }
                });
                ui.add_space(8.0);
                self.render_view_switcher(ui, ctx);
            });
        });

        ui.add_space(14.0);

        if active_jobs.is_empty() {
            card_frame(ui, &p, p.border, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0);
                    ui.label(
                        RichText::new("No downloads running right now")
                            .size(16.0)
                            .strong()
                            .color(p.text),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Start a download from the Downloader tab or Queue. Completed items move automatically to Finished.")
                            .size(12.0)
                            .color(p.muted),
                    );
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        let btn_group_w = if finished_count > 0 { 290.0 } else { 150.0 };
                        ui.add_space(((ui.available_width() - btn_group_w) * 0.5).max(0.0));
                        if primary_button(ui, &p, "Go to Downloader", None).clicked() {
                            self.tab = ActiveTab::Downloader;
                        }
                        if finished_count > 0 {
                            if secondary_button(
                                ui,
                                &p,
                                &format!("View Finished ({finished_count})"),
                            )
                            .clicked()
                            {
                                self.tab = ActiveTab::Finished;
                            }
                        }
                    });
                    ui.add_space(28.0);
                });
            });
            return;
        }

        // Group active playlist downloads under one unified Playlist card each;
        // render standalone (non-playlist) active jobs normally.
        let mut playlist_ids_order: Vec<String> = Vec::new();
        let mut seen_pids: HashSet<String> = HashSet::new();
        let mut standalone_active: Vec<JobSnapshot> = Vec::new();
        for job in &active_jobs {
            if let Some(ref pid) = job.playlist_id {
                if seen_pids.insert(pid.clone()) {
                    playlist_ids_order.push(pid.clone());
                }
            } else {
                standalone_active.push(job.clone());
            }
        }

        for pid in &playlist_ids_order {
            self.render_active_playlist_group(ui, pid, &all_jobs, &all_queue, dt);
            ui.add_space(12.0);
        }

        if !standalone_active.is_empty() {
            self.render_jobs_in_current_view(ui, &standalone_active, dt);
        }
    }

    pub(super) fn render_active_playlist_group(
        &mut self,
        ui: &mut egui::Ui,
        playlist_id: &str,
        all_jobs: &[JobSnapshot],
        all_queue: &[QueueItemSummary],
        dt: f32,
    ) {
        let p = self.palette;

        let mut pl_active: Vec<JobSnapshot> = all_jobs
            .iter()
            .filter(|j| j.playlist_id.as_deref() == Some(playlist_id) && !j.status.is_terminal())
            .cloned()
            .collect();
        pl_active.sort_by_key(|j| j.playlist_index.unwrap_or(usize::MAX));

        let mut pl_queued: Vec<QueueItemSummary> = all_queue
            .iter()
            .filter(|q| q.playlist_id.as_deref() == Some(playlist_id))
            .cloned()
            .collect();
        pl_queued.sort_by_key(|q| q.playlist_index.unwrap_or(usize::MAX));

        let mut pl_terminal: Vec<JobSnapshot> = all_jobs
            .iter()
            .filter(|j| j.playlist_id.as_deref() == Some(playlist_id) && j.status.is_terminal())
            .cloned()
            .collect();
        pl_terminal.sort_by_key(|j| j.playlist_index.unwrap_or(usize::MAX));

        let pl_title = pl_active
            .first()
            .and_then(|j| j.playlist_title.clone())
            .or_else(|| pl_queued.first().and_then(|q| q.playlist_title.clone()))
            .or_else(|| pl_terminal.first().and_then(|j| j.playlist_title.clone()))
            .unwrap_or_else(|| "Playlist".to_string());

        let pl_dir = pl_active
            .first()
            .map(|j| j.directory.clone())
            .or_else(|| pl_queued.first().map(|q| q.directory.clone()))
            .or_else(|| pl_terminal.first().map(|j| j.directory.clone()))
            .unwrap_or_default();

        let pl_format = pl_active
            .first()
            .map(|j| j.format_summary.clone())
            .or_else(|| pl_queued.first().map(|q| q.format_summary.clone()))
            .unwrap_or_default();

        let declared_total = pl_active
            .first()
            .and_then(|j| j.playlist_total)
            .or_else(|| pl_queued.first().and_then(|q| q.playlist_total))
            .or_else(|| pl_terminal.first().and_then(|j| j.playlist_total))
            .unwrap_or(0);

        let dl_cnt = pl_active
            .iter()
            .filter(|j| j.status.is_downloading_phase())
            .count();
        let pp_cnt = pl_active
            .iter()
            .filter(|j| j.status.is_processing_phase())
            .count();
        let done_cnt = pl_terminal
            .iter()
            .filter(|j| j.status == JobStatus::Finished)
            .count();
        let err_cnt = pl_terminal
            .iter()
            .filter(|j| j.status == JobStatus::Error)
            .count();
        let stop_cnt = pl_terminal
            .iter()
            .filter(|j| j.status == JobStatus::Cancelled)
            .count();
        let q_cnt = pl_queued.len();

        let known_count = pl_active.len() + pl_queued.len() + pl_terminal.len();
        let total = known_count.max(declared_total).max(1);

        let mut active_frac_sum = 0.0f32;
        for job in &pl_active {
            let (f, _) = self.smooth_progress(job, dt);
            if job.status.is_processing_phase() {
                active_frac_sum += 0.95;
            } else {
                active_frac_sum += f.clamp(0.0, 1.0);
            }
        }
        let overall_frac = ((done_cnt as f32 + active_frac_sum) / total as f32).clamp(0.0, 1.0);
        let collapse_key = format!("active:{playlist_id}");
        let is_collapsed = self.collapsed_playlists.contains(&collapse_key);

        card_frame(ui, &p, p.border_accent, |ui| {
            // Playlist group header
            ui.horizontal(|ui| {
                if chevron_toggle_button(ui, &p, !is_collapsed).clicked() {
                    if is_collapsed {
                        self.collapsed_playlists.remove(&collapse_key);
                    } else {
                        self.collapsed_playlists.insert(collapse_key.clone());
                    }
                }
                colored_badge(ui, &p, "PLAYLIST", p.accent);
                ui.label(
                    RichText::new(truncate_middle(&pl_title, 52))
                        .size(14.5)
                        .strong()
                        .color(p.text),
                )
                .on_hover_text(&pl_title);

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if compact_danger_button(ui, &p, "Stop Playlist").clicked() {
                        let (c, q) = self.state.cancel_playlist(playlist_id);
                        self.toast(format!(
                            "Stopping playlist ({c} active stopped, {q} queued removed)."
                        ));
                    }
                    if !pl_dir.is_empty() && std::path::Path::new(&pl_dir).is_dir() {
                        if compact_secondary_button(ui, &p, "Open Folder").clicked() {
                            let _ = open::that(&pl_dir);
                        }
                    }
                });
            });

            // Subtitle + live status pills
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                pill_badge(ui, &p, &format!("{done_cnt}/{total} done"), done_cnt == total);
                if dl_cnt > 0 {
                    colored_badge(ui, &p, &format!("{dl_cnt} downloading"), p.accent);
                }
                if pp_cnt > 0 {
                    colored_badge(ui, &p, &format!("{pp_cnt} processing"), p.blue);
                }
                if q_cnt > 0 {
                    pill_badge(ui, &p, &format!("{q_cnt} queued"), false);
                }
                if err_cnt > 0 {
                    colored_badge(ui, &p, &format!("{err_cnt} failed"), p.danger);
                }
                if stop_cnt > 0 {
                    colored_badge(ui, &p, &format!("{stop_cnt} stopped"), p.amber);
                }
                if !pl_format.is_empty() {
                    let dir_lbl = if pl_dir.is_empty() {
                        "Current folder"
                    } else {
                        pl_dir.as_str()
                    };
                    ui.label(
                        RichText::new(format!("{pl_format} · {}", truncate_middle(dir_lbl, 42)))
                            .size(10.5)
                            .color(p.muted),
                    );
                }
            });

            // Overall playlist progress bar
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "Overall playlist progress ({} of {} completed)",
                        done_cnt, total
                    ))
                    .size(11.0)
                    .color(p.muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{:.0}%", overall_frac * 100.0))
                            .font(FontId::monospace(11.5))
                            .strong()
                            .color(p.accent),
                    );
                });
            });
            ui.add_space(3.0);
            let bar_w = ui.available_width();
            draw_progress_bar(
                ui,
                &p,
                bar_w,
                8.0,
                overall_frac,
                false,
                true,
                done_cnt == total,
                p.accent,
            );

            if is_collapsed {
                return;
            }

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);

            // 1. Currently Active (Downloading / Processing / Preparing) items inside this playlist
            for job in &pl_active {
                let badge_color = status_color(&p, job.status);
                let known = job.percent.is_some() && job.progress_known;
                let (smooth_frac, _) = self.smooth_progress(job, dt);
                let indeterminate = matches!(
                    job.status,
                    JobStatus::Extracting | JobStatus::Postprocessing | JobStatus::Cancelling
                ) || (job.status == JobStatus::Downloading && !known);
                let badge_txt = match job.status {
                    JobStatus::Extracting => "PREPARING",
                    JobStatus::Downloading => "DOWNLOADING",
                    JobStatus::Postprocessing => "PROCESSING",
                    JobStatus::Cancelling => "STOPPING",
                    _ => "WORKING",
                };
                let pct_txt = match job.status {
                    JobStatus::Downloading if known => {
                        format!("{:.1}%", job.percent.unwrap_or(0.0))
                    }
                    JobStatus::Postprocessing => "FFmpeg…".to_string(),
                    _ => "Working…".to_string(),
                };
                let log_open = self.expanded_logs.contains(&job.job_id);

                Frame::new()
                    .fill(p.surface_raised)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            icons::status_dot(ui, 4.0, badge_color, true);
                            if let Some(pidx) = job.playlist_index {
                                ui.label(
                                    RichText::new(format!("#{pidx}"))
                                        .font(FontId::monospace(10.5))
                                        .color(p.muted),
                                );
                            }
                            ui.label(
                                RichText::new(truncate_middle(&job.title, 56))
                                    .size(12.0)
                                    .strong()
                                    .color(p.text),
                            )
                            .on_hover_text(&job.title);

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                colored_badge(ui, &p, badge_txt, badge_color);
                                if compact_danger_button(ui, &p, "Stop").clicked() {
                                    let _ = self.state.cancel_job(&job.job_id);
                                }
                                if quiet_button(
                                    ui,
                                    &p,
                                    if log_open { "Hide log" } else { "Log" },
                                )
                                .clicked()
                                {
                                    if log_open {
                                        self.expanded_logs.remove(&job.job_id);
                                    } else {
                                        self.expanded_logs.insert(job.job_id.clone());
                                    }
                                }
                            });
                        });

                        ui.add_space(4.0);
                        let sub_bar_w = ui.available_width();
                        draw_progress_bar(
                            ui,
                            &p,
                            sub_bar_w,
                            5.5,
                            smooth_frac,
                            indeterminate,
                            true,
                            false,
                            badge_color,
                        );
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} · {} · {} · ETA {}",
                                    job.phase_label, job.speed, job.size, job.eta
                                ))
                                .size(10.0)
                                .color(p.muted),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(pct_txt)
                                        .font(FontId::monospace(10.5))
                                        .color(badge_color),
                                );
                            });
                        });

                        if log_open && !job.logs.is_empty() {
                            ui.add_space(4.0);
                            Frame::new()
                                .fill(p.code_bg)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(CornerRadius::same(5))
                                .inner_margin(Margin::same(6))
                                .show(ui, |ui| {
                                    ScrollArea::vertical()
                                        .id_salt(format!("pl_act_log_{}", job.job_id))
                                        .max_height(110.0)
                                        .stick_to_bottom(true)
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            let tail: String = job
                                                .logs
                                                .iter()
                                                .rev()
                                                .take(30)
                                                .rev()
                                                .cloned()
                                                .collect::<Vec<_>>()
                                                .join("\n");
                                            ui.label(
                                                RichText::new(tail)
                                                    .font(FontId::monospace(10.0))
                                                    .color(p.code_text),
                                            );
                                        });
                                });
                        }
                    });
                ui.add_space(5.0);
            }

            // 2. Waiting / Queued items belonging to this playlist
            if !pl_queued.is_empty() {
                ui.add_space(2.0);
                ui.label(
                    RichText::new(format!("Waiting in queue ({})", pl_queued.len()))
                        .size(10.5)
                        .strong()
                        .color(p.muted),
                );
                ui.add_space(3.0);
                for qitem in &pl_queued {
                    Frame::new()
                        .fill(p.input_bg)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if let Some(pidx) = qitem.playlist_index {
                                    ui.label(
                                        RichText::new(format!("#{pidx}"))
                                            .font(FontId::monospace(10.0))
                                            .color(p.muted),
                                    );
                                }
                                ui.label(
                                    RichText::new(truncate_middle(&qitem.title, 60))
                                        .size(11.5)
                                        .color(p.text),
                                )
                                .on_hover_text(&qitem.title);
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if compact_danger_button(ui, &p, "Remove").clicked() {
                                        self.state.remove_from_queue(&qitem.id);
                                    }
                                    if compact_accent_outline_button(ui, &p, "Start Now").clicked()
                                    {
                                        match self.state.start_queued_now(&qitem.id) {
                                            Ok(_) => self.toast("Started item immediately."),
                                            Err((_, e)) => self.toast(e),
                                        }
                                    }
                                    pill_badge(ui, &p, "QUEUED", false);
                                });
                            });
                        });
                    ui.add_space(3.0);
                }
            }

            // 3. Already Finished / Failed / Stopped items in this playlist
            if !pl_terminal.is_empty() {
                ui.add_space(2.0);
                ui.label(
                    RichText::new(format!("Completed / Finished ({})", pl_terminal.len()))
                        .size(10.5)
                        .strong()
                        .color(p.muted),
                );
                ui.add_space(3.0);
                for job in &pl_terminal {
                    let sc = status_color(&p, job.status);
                    let st_lbl = match job.status {
                        JobStatus::Finished => "DONE",
                        JobStatus::Error => "FAILED",
                        JobStatus::Cancelled => "STOPPED",
                        _ => "DONE",
                    };
                    Frame::new()
                        .fill(p.input_bg)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                icons::status_dot(ui, 3.5, sc, true);
                                if let Some(pidx) = job.playlist_index {
                                    ui.label(
                                        RichText::new(format!("#{pidx}"))
                                            .font(FontId::monospace(10.0))
                                            .color(p.muted),
                                    );
                                }
                                ui.label(
                                    RichText::new(truncate_middle(&job.title, 60))
                                        .size(11.5)
                                        .color(p.muted),
                                )
                                .on_hover_text(&job.title);
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    colored_badge(ui, &p, st_lbl, sc);
                                    if job.status == JobStatus::Finished {
                                        if let Some(ref fpath) = job.output_path {
                                            if std::path::Path::new(fpath).is_file()
                                                && compact_accent_outline_button(
                                                    ui,
                                                    &p,
                                                    "Open File",
                                                )
                                                .clicked()
                                            {
                                                let _ = open::that(fpath);
                                            }
                                        }
                                    } else if compact_secondary_button(ui, &p, "Retry").clicked() {
                                        self.request_resume_or_retry(job);
                                    }
                                });
                            });
                        });
                    ui.add_space(3.0);
                }
            }
        });
    }
}
