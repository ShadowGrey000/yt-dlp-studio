//! Finished tab.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FinishedSort {
    Newest,
    Oldest,
    Title,
}

impl FinishedSort {
    const ALL: [Self; 3] = [Self::Newest, Self::Oldest, Self::Title];

    fn label(self) -> &'static str {
        match self {
            Self::Newest => "Newest first",
            Self::Oldest => "Oldest first",
            Self::Title => "Title A to Z",
        }
    }

    /// The service already lists the newest first.
    fn apply(self, jobs: &mut [JobSnapshot]) {
        match self {
            Self::Newest => {}
            Self::Oldest => jobs.reverse(),
            Self::Title => jobs.sort_by_cached_key(|j| j.title.to_lowercase()),
        }
    }
}

/// Whether every word of the lowercase `query` appears somewhere in the job's details.
fn job_matches(job: &JobSnapshot, query: &str) -> bool {
    let text = format!(
        "{} {} {} {}",
        job.title,
        job.playlist_title.as_deref().unwrap_or(""),
        job.urls.join(" "),
        job.directory
    )
    .to_lowercase();
    query.split_whitespace().all(|word| text.contains(word))
}

impl StudioApp {
    pub(super) fn delete_single_job_files(&mut self, job_id: &str) {
        match self.state.delete_job_files(job_id) {
            Ok(0) => self.toast("Removed entry (no downloaded or partial files found on disk)."),
            Ok(n) => self.toast(format!("Moved {n} file(s) to the Recycle Bin.")),
            Err(e) => self.toast(e),
        }
    }

    pub(super) fn render_finished_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = self.palette;
        let all_finished: Vec<JobSnapshot> = self
            .state
            .list_jobs()
            .into_iter()
            .filter(|j| j.status.is_terminal())
            .collect();

        let ok_cnt = all_finished
            .iter()
            .filter(|j| j.status == JobStatus::Finished)
            .count();
        let err_cnt = all_finished
            .iter()
            .filter(|j| j.status == JobStatus::Error)
            .count();
        let stop_cnt = all_finished
            .iter()
            .filter(|j| j.status == JobStatus::Cancelled)
            .count();

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(RichText::new("HISTORY").size(10.0).strong().color(p.success));
                ui.label(RichText::new("Finished Downloads").size(25.0).strong().color(p.text));
                ui.label(
                    RichText::new(format!(
                        "{ok_cnt} completed · {err_cnt} failed · {stop_cnt} stopped"
                    ))
                    .size(12.0)
                    .color(p.muted),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(!all_finished.is_empty(), |ui| {
                    if secondary_button(ui, &p, "Clear List").clicked() {
                        self.state.clear_completed_jobs();
                        self.toast("Cleared finished list (files on disk kept).");
                    }
                });
                ui.add_space(8.0);
                self.render_view_switcher(ui, ctx);
            });
        });

        ui.add_space(10.0);

        // Filter bar + Bulk Actions (Resume Stopped, Redownload Failed, Delete Files)
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (flt, lbl) in [
                (FinishedFilter::All, format!("All ({})", all_finished.len())),
                (FinishedFilter::Completed, format!("Completed ({ok_cnt})")),
                (FinishedFilter::Failed, format!("Failed ({err_cnt})")),
                (FinishedFilter::Stopped, format!("Stopped ({stop_cnt})")),
            ] {
                let active = self.finished_filter == flt;
                if preset_button(ui, &p, &lbl, active).clicked() {
                    self.finished_filter = flt;
                }
            }

            // These act on the whole list, which would be surprising while a search hides part of it.
            if !self.finished_search.trim().is_empty() {
                return;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let status_target = match self.finished_filter {
                    FinishedFilter::All => None,
                    FinishedFilter::Completed => Some(JobStatus::Finished),
                    FinishedFilter::Failed => Some(JobStatus::Error),
                    FinishedFilter::Stopped => Some(JobStatus::Cancelled),
                };
                let del_label = match self.finished_filter {
                    FinishedFilter::All => "Delete All Files",
                    FinishedFilter::Completed => "Delete Completed Files",
                    FinishedFilter::Failed => "Delete Failed Files",
                    FinishedFilter::Stopped => "Delete Stopped Files",
                };
                let has_target_items = match self.finished_filter {
                    FinishedFilter::All => !all_finished.is_empty(),
                    FinishedFilter::Completed => ok_cnt > 0,
                    FinishedFilter::Failed => err_cnt > 0,
                    FinishedFilter::Stopped => stop_cnt > 0,
                };
                ui.add_enabled_ui(has_target_items, |ui| {
                    if compact_danger_button(ui, &p, del_label).clicked() {
                        let (jobs_rm, files_rm) = self.state.delete_files_by_status(status_target);
                        self.toast(format!(
                            "Removed {jobs_rm} item(s) and moved {files_rm} file(s) to the Recycle Bin."
                        ));
                    }
                });
                if err_cnt > 0 {
                    if compact_secondary_button(
                        ui,
                        &p,
                        &format!("Redownload Failed ({err_cnt})"),
                    )
                    .clicked()
                    {
                        match self.state.rerun_by_status(JobStatus::Error) {
                            Ok(n) => {
                                self.toast(format!("Redownloading {n} failed download(s)."));
                                if self.app_settings.auto_switch_to_active {
                                    self.tab = ActiveTab::Active;
                                }
                            }
                            Err(e) => self.toast(e),
                        }
                    }
                }
                if stop_cnt > 0 {
                    if compact_accent_outline_button(
                        ui,
                        &p,
                        &format!("Resume Stopped ({stop_cnt})"),
                    )
                    .clicked()
                    {
                        match self.state.rerun_by_status(JobStatus::Cancelled) {
                            Ok(n) => {
                                self.toast(format!("Resuming {n} stopped download(s)."));
                                if self.app_settings.auto_switch_to_active {
                                    self.tab = ActiveTab::Active;
                                }
                            }
                            Err(e) => self.toast(e),
                        }
                    }
                }
            });
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.allocate_ui(Vec2::new((ui.available_width() - 180.0).max(160.0), 30.0), |ui| {
                styled_text_input(
                    ui,
                    &p,
                    &mut self.finished_search,
                    "Search by title, playlist, link or folder…",
                    false,
                );
            });
            egui::ComboBox::from_id_salt("finished_sort")
                .width(150.0)
                .selected_text(self.finished_sort.label())
                .show_ui(ui, |ui| {
                    for sort in FinishedSort::ALL {
                        ui.selectable_value(&mut self.finished_sort, sort, sort.label());
                    }
                });
        });

        ui.add_space(12.0);

        let query = self.finished_search.trim().to_lowercase();
        let sort = self.finished_sort;
        let mut filtered: Vec<JobSnapshot> = all_finished
            .into_iter()
            .filter(|j| match self.finished_filter {
                FinishedFilter::All => true,
                FinishedFilter::Completed => j.status == JobStatus::Finished,
                FinishedFilter::Failed => j.status == JobStatus::Error,
                FinishedFilter::Stopped => j.status == JobStatus::Cancelled,
            })
            .filter(|j| job_matches(j, &query))
            .collect();
        sort.apply(&mut filtered);

        if filtered.is_empty() {
            card_frame(ui, &p, p.border, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0);
                    ui.label(
                        RichText::new("No finished downloads in this view")
                            .size(16.0)
                            .strong()
                            .color(p.text),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Completed, failed, and stopped downloads will appear here automatically.")
                            .size(12.0)
                            .color(p.muted),
                    );
                    ui.add_space(28.0);
                });
            });
            return;
        }

        // Group finished/failed/stopped playlist jobs under one collapsible Playlist card each
        let mut pl_order: Vec<String> = Vec::new();
        let mut pl_map: HashMap<String, Vec<JobSnapshot>> = HashMap::new();
        let mut standalone_finished: Vec<JobSnapshot> = Vec::new();

        for job in filtered {
            if let Some(ref pid) = job.playlist_id {
                if !pl_map.contains_key(pid) {
                    pl_order.push(pid.clone());
                }
                pl_map.entry(pid.clone()).or_default().push(job);
            } else {
                standalone_finished.push(job);
            }
        }

        for pid in pl_order {
            if let Some(mut items) = pl_map.remove(&pid) {
                items.sort_by_key(|j| j.playlist_index.unwrap_or(usize::MAX));
                self.render_finished_playlist_group(ui, &pid, &items);
                ui.add_space(12.0);
            }
        }

        if !standalone_finished.is_empty() {
            self.render_jobs_in_current_view(ui, &standalone_finished, 0.016);
        }
    }

    pub(super) fn render_finished_playlist_group(
        &mut self,
        ui: &mut egui::Ui,
        playlist_id: &str,
        items: &[JobSnapshot],
    ) {
        let p = self.palette;
        let pl_title = items
            .first()
            .and_then(|j| j.playlist_title.clone())
            .unwrap_or_else(|| "Playlist".to_string());
        let pl_dir = items
            .first()
            .map(|j| j.directory.clone())
            .unwrap_or_default();
        let ok_cnt = items
            .iter()
            .filter(|j| j.status == JobStatus::Finished)
            .count();
        let err_cnt = items
            .iter()
            .filter(|j| j.status == JobStatus::Error)
            .count();
        let stop_cnt = items
            .iter()
            .filter(|j| j.status == JobStatus::Cancelled)
            .count();

        let collapse_key = format!("finished:{playlist_id}");
        let is_collapsed = self.collapsed_playlists.contains(&collapse_key);
        let border = if err_cnt == 0 && stop_cnt == 0 {
            p.success.linear_multiply(0.75)
        } else {
            p.border_accent
        };

        card_frame(ui, &p, border, |ui| {
            ui.horizontal(|ui| {
                if chevron_toggle_button(ui, &p, !is_collapsed).clicked() {
                    if is_collapsed {
                        self.collapsed_playlists.remove(&collapse_key);
                    } else {
                        self.collapsed_playlists.insert(collapse_key.clone());
                    }
                }
                colored_badge(ui, &p, "PLAYLIST", p.success);
                ui.label(
                    RichText::new(truncate_middle(&pl_title, 48))
                        .size(14.5)
                        .strong()
                        .color(p.text),
                )
                .on_hover_text(&pl_title);

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if compact_secondary_button(ui, &p, "Clear").clicked() {
                        let n = self.state.dismiss_playlist_jobs(playlist_id);
                        self.toast(format!("Cleared {n} finished playlist item(s)."));
                    }
                    if compact_danger_button(ui, &p, "Delete Files").clicked() {
                        let (j, f) = self.state.delete_playlist_files(playlist_id);
                        self.toast(format!(
                            "Removed {j} playlist item(s) and moved {f} file(s) to the Recycle Bin."
                        ));
                    }
                    if err_cnt > 0 && compact_secondary_button(ui, &p, "Retry Failed").clicked() {
                        match self.state.rerun_playlist(playlist_id, Some(JobStatus::Error)) {
                            Ok(n) => self.toast(format!("Retrying {n} failed playlist item(s).")),
                            Err(e) => self.toast(e),
                        }
                    }
                    if stop_cnt > 0
                        && compact_accent_outline_button(ui, &p, "Resume Stopped").clicked()
                    {
                        match self
                            .state
                            .rerun_playlist(playlist_id, Some(JobStatus::Cancelled))
                        {
                            Ok(n) => self.toast(format!("Resuming {n} stopped playlist item(s).")),
                            Err(e) => self.toast(e),
                        }
                    }
                    if !pl_dir.is_empty() && std::path::Path::new(&pl_dir).is_dir() {
                        if compact_secondary_button(ui, &p, "Open Folder").clicked() {
                            let _ = open::that(&pl_dir);
                        }
                    }
                });
            });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                pill_badge(ui, &p, &format!("{} items", items.len()), false);
                if ok_cnt > 0 {
                    colored_badge(ui, &p, &format!("{ok_cnt} completed"), p.success);
                }
                if err_cnt > 0 {
                    colored_badge(ui, &p, &format!("{err_cnt} failed"), p.danger);
                }
                if stop_cnt > 0 {
                    colored_badge(ui, &p, &format!("{stop_cnt} stopped"), p.amber);
                }
                if !pl_dir.is_empty() {
                    ui.label(
                        RichText::new(truncate_middle(&pl_dir, 46))
                            .size(10.5)
                            .color(p.muted),
                    );
                }
            });

            if is_collapsed {
                return;
            }

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(5.0);

            for job in items {
                let sc = status_color(&p, job.status);
                let st_lbl = match job.status {
                    JobStatus::Finished => "COMPLETED",
                    JobStatus::Error => "FAILED",
                    JobStatus::Cancelled => "STOPPED",
                    _ => "DONE",
                };
                Frame::new()
                    .fill(p.input_bg)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(8, 5))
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
                                RichText::new(truncate_middle(&job.title, 54))
                                    .size(11.5)
                                    .color(p.text),
                            )
                            .on_hover_text(&job.title);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if quiet_button(ui, &p, "Dismiss").clicked() {
                                    self.state.dismiss_job(&job.job_id);
                                }
                                if compact_danger_button(ui, &p, "Delete").clicked() {
                                    match self.state.delete_job_files(&job.job_id) {
                                        Ok(n) => self.toast(format!("Moved {n} file(s) to the Recycle Bin.")),
                                        Err(e) => self.toast(e),
                                    }
                                }
                                if job.status == JobStatus::Finished {
                                    if let Some(ref fpath) = job.output_path {
                                        if std::path::Path::new(fpath).is_file()
                                            && compact_accent_outline_button(ui, &p, "Open File")
                                                .clicked()
                                        {
                                            let _ = open::that(fpath);
                                        }
                                    }
                                }
                                if let Some(label) = job.retry_label() {
                                    if compact_secondary_button(ui, &p, label).clicked() {
                                        self.request_resume_or_retry(job);
                                    }
                                }
                                colored_badge(ui, &p, st_lbl, sc);
                                if job.size != "—" {
                                    ui.label(
                                        RichText::new(&job.size)
                                            .font(FontId::monospace(10.0))
                                            .color(p.muted),
                                    );
                                }
                            });
                        });
                    });
                ui.add_space(3.0);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(title: &str) -> JobSnapshot {
        serde_json::from_value(serde_json::json!({
            "job_id": title, "title": title, "urls": ["https://example.com/v"], "format_summary": "",
            "directory": "D:/Music", "output_path": null, "status": "finished", "phase_label": "",
            "percent": null, "progress_known": false, "stream_number": 0, "speed": "", "size": "",
            "eta": "", "cursor": 0, "logs": []
        }))
        .unwrap()
    }

    #[test]
    fn search_needs_every_word_in_any_order() {
        let song = job("Café del Mar – Live.mp3");
        assert!(job_matches(&song, ""));
        assert!(job_matches(&song, "live café"));
        assert!(job_matches(&song, "music example.com"));
        assert!(!job_matches(&song, "café studio"));
    }

    #[test]
    fn sorts_by_title_without_case() {
        let mut jobs = [job("b"), job("A"), job("c")];
        FinishedSort::Title.apply(&mut jobs);
        assert_eq!(jobs.map(|j| j.title), ["A", "b", "c"]);
    }
}
