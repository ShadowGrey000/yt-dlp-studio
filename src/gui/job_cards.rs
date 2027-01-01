//! Job cards and rows shared by the Active and Finished tabs.

use super::*;

impl StudioApp {
    pub(super) fn render_job_grid_card(&mut self, ui: &mut egui::Ui, job: &JobSnapshot, dt: f32) {
        let p = self.palette;
        let running = !job.status.is_terminal();
        let finished = job.status == JobStatus::Finished;
        let badge_color = status_color(&p, job.status);
        let known = job.percent.is_some() && job.progress_known;
        let (smooth_frac, _) = self.smooth_progress(job, dt);
        let indeterminate = matches!(
            job.status,
            JobStatus::Extracting | JobStatus::Postprocessing | JobStatus::Cancelling
        ) || (job.status == JobStatus::Downloading && !known);

        let border = if finished {
            p.success.linear_multiply(0.7)
        } else if running {
            p.border_accent
        } else {
            p.border
        };

        card_frame(ui, &p, border, |ui| {
            ui.horizontal(|ui| {
                icons::status_dot(ui, 4.0, badge_color, true);
                ui.label(
                    RichText::new(truncate_middle(&job.title, 34))
                        .size(13.0)
                        .strong()
                        .color(p.text),
                )
                .on_hover_text(&job.title);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    colored_badge(ui, &p, job.status.as_str().to_uppercase().as_str(), badge_color);
                });
            });
            ui.label(
                RichText::new(&job.format_summary)
                    .size(10.5)
                    .color(p.muted),
            );
            ui.add_space(6.0);
            draw_progress_bar(
                ui,
                &p,
                ui.available_width(),
                7.0,
                smooth_frac,
                indeterminate,
                running,
                finished,
                badge_color,
            );
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(if finished {
                        format!("100% · {}", job.size)
                    } else if running && known {
                        format!("{:.1}% · {}", smooth_frac * 100.0, job.speed)
                    } else {
                        job.phase_label.clone()
                    })
                    .size(10.5)
                    .color(if finished { p.success } else { p.muted }),
                );
            });
            if let Some(hint) = &job.error_hint {
                ui.add(egui::Label::new(RichText::new(hint).size(11.0).color(p.muted)).wrap());
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if running {
                    if compact_danger_button(ui, &p, "Stop").clicked() {
                        let _ = self.state.cancel_job(&job.job_id);
                    }
                } else {
                    if let Some(ref fpath) = job.output_path {
                        if finished && std::path::Path::new(fpath).is_file() {
                            if compact_accent_outline_button(ui, &p, "Open File").clicked() {
                                let _ = open::that(fpath);
                            }
                        }
                    }
                    if !job.directory.is_empty() && std::path::Path::new(&job.directory).is_dir() {
                        if compact_secondary_button(ui, &p, "Folder").clicked() {
                            let _ = open::that(&job.directory);
                        }
                    }
                    if let Some(lbl) = job.retry_label() {
                        if compact_secondary_button(ui, &p, lbl).clicked() {
                            self.request_resume_or_retry(job);
                        }
                    }
                    if compact_danger_button(ui, &p, "Delete File").clicked() {
                        self.delete_single_job_files(&job.job_id);
                    }
                    if quiet_button(ui, &p, "Dismiss").clicked() {
                        self.state.dismiss_job(&job.job_id);
                    }
                }
            });
        });
    }

    pub(super) fn render_job_list_row(&mut self, ui: &mut egui::Ui, job: &JobSnapshot, dt: f32) {
        let p = self.palette;
        let running = !job.status.is_terminal();
        let finished = job.status == JobStatus::Finished;
        let badge_color = status_color(&p, job.status);
        let known = job.percent.is_some() && job.progress_known;
        let (smooth_frac, _) = self.smooth_progress(job, dt);
        let indeterminate = matches!(
            job.status,
            JobStatus::Extracting | JobStatus::Postprocessing | JobStatus::Cancelling
        ) || (job.status == JobStatus::Downloading && !known);

        let border = if finished {
            p.success.linear_multiply(0.55)
        } else if running {
            p.border_accent
        } else {
            p.border
        };

        Frame::new()
            .fill(p.surface)
            .stroke(Stroke::new(1.0_f32, border))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    icons::status_dot(ui, 4.5, badge_color, true);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(
                            RichText::new(truncate_middle(&job.title, 54))
                                .size(12.5)
                                .strong()
                                .color(p.text),
                        )
                        .on_hover_text(&job.title);
                        ui.label(
                            RichText::new(format!(
                                "{} · {} · {}",
                                job.format_summary, job.size, job.speed
                            ))
                            .size(10.5)
                            .color(p.muted),
                        );
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if running {
                            if compact_danger_button(ui, &p, "Stop").clicked() {
                                let _ = self.state.cancel_job(&job.job_id);
                            }
                        } else {
                            if quiet_button(ui, &p, "Dismiss").clicked() {
                                self.state.dismiss_job(&job.job_id);
                            }
                            if compact_danger_button(ui, &p, "Delete File").clicked() {
                                self.delete_single_job_files(&job.job_id);
                            }
                            if let Some(lbl) = job.retry_label() {
                                if compact_secondary_button(ui, &p, lbl).clicked() {
                                    self.request_resume_or_retry(job);
                                }
                            }
                            if !job.directory.is_empty()
                                && std::path::Path::new(&job.directory).is_dir()
                            {
                                if compact_secondary_button(ui, &p, "Folder").clicked() {
                                    let _ = open::that(&job.directory);
                                }
                            }
                            if let Some(ref fpath) = job.output_path {
                                if finished && std::path::Path::new(fpath).is_file() {
                                    if compact_accent_outline_button(ui, &p, "Open").clicked() {
                                        let _ = open::that(fpath);
                                    }
                                }
                            }
                        }
                        ui.add_space(6.0);
                        let pct_txt = if finished {
                            "100%".to_string()
                        } else if running && known {
                            format!("{:.0}%", smooth_frac * 100.0)
                        } else {
                            job.status.as_str().to_uppercase()
                        };
                        ui.label(
                            RichText::new(pct_txt)
                                .font(FontId::monospace(11.5))
                                .strong()
                                .color(badge_color),
                        )
                        .on_hover_text(match &job.error_hint {
                            Some(hint) => format!("{}\n{hint}", job.phase_label),
                            None => job.phase_label.clone(),
                        });
                        ui.add_space(6.0);
                        draw_progress_bar(
                            ui,
                            &p,
                            130.0,
                            7.0,
                            smooth_frac,
                            indeterminate,
                            running,
                            finished,
                            badge_color,
                        );
                    });
                });
            });
    }

    pub(super) fn render_job_compact_row(&mut self, ui: &mut egui::Ui, job: &JobSnapshot, dt: f32) {
        let p = self.palette;
        let running = !job.status.is_terminal();
        let finished = job.status == JobStatus::Finished;
        let badge_color = status_color(&p, job.status);
        let known = job.percent.is_some() && job.progress_known;
        let (smooth_frac, _) = self.smooth_progress(job, dt);

        ui.horizontal(|ui| {
            icons::status_dot(ui, 3.5, badge_color, true);
            colored_badge(ui, &p, job.status.as_str().to_uppercase().as_str(), badge_color);
            ui.label(
                RichText::new(truncate_middle(&job.title, 48))
                    .size(11.5)
                    .color(p.text),
            )
            .on_hover_text(&job.title);
            ui.label(RichText::new(&job.format_summary).size(10.5).color(p.muted));

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if running {
                    if compact_danger_button(ui, &p, "Stop").clicked() {
                        let _ = self.state.cancel_job(&job.job_id);
                    }
                } else {
                    if quiet_button(ui, &p, "x").clicked() {
                        self.state.dismiss_job(&job.job_id);
                    }
                    if compact_danger_button(ui, &p, "Del").clicked() {
                        self.delete_single_job_files(&job.job_id);
                    }
                    if let Some(lbl) = job.retry_label() {
                        if compact_secondary_button(ui, &p, lbl).clicked() {
                            self.request_resume_or_retry(job);
                        }
                    }
                    if let Some(ref fpath) = job.output_path {
                        if finished && std::path::Path::new(fpath).is_file() {
                            if compact_accent_outline_button(ui, &p, "Open").clicked() {
                                let _ = open::that(fpath);
                            }
                        }
                    }
                }
                ui.add_space(8.0);
                let stat = if finished {
                    format!("100% · {}", job.size)
                } else if running && known {
                    format!("{:.1}% · {}", smooth_frac * 100.0, job.speed)
                } else {
                    job.phase_label.clone()
                };
                ui.label(
                    RichText::new(stat)
                        .font(FontId::monospace(10.5))
                        .color(badge_color),
                )
                .on_hover_text(job.error_hint.as_deref().unwrap_or(&job.phase_label));
            });
        });
    }

    pub(super) fn render_job_card(&mut self, ui: &mut egui::Ui, job: &JobSnapshot, dt: f32) {
        let p = self.palette;
        let running = !job.status.is_terminal();
        let finished = job.status == JobStatus::Finished;
        let badge_color = status_color(&p, job.status);
        let badge_txt = match job.status {
            JobStatus::Extracting => "PREPARING",
            JobStatus::Downloading => "DOWNLOADING",
            JobStatus::Postprocessing => "PROCESSING",
            JobStatus::Cancelling => "STOPPING",
            JobStatus::Finished => "FINISHED",
            JobStatus::Error => "ERROR",
            JobStatus::Cancelled => "STOPPED",
        };

        let known = job.percent.is_some() && job.progress_known;
        let (smooth_frac, _) = self.smooth_progress(job, dt);
        let indeterminate = matches!(
            job.status,
            JobStatus::Extracting | JobStatus::Postprocessing | JobStatus::Cancelling
        ) || (job.status == JobStatus::Downloading && !known);

        let pct_str = match job.status {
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

        let stage = match job.status {
            JobStatus::Finished => 4,
            JobStatus::Postprocessing => 2,
            JobStatus::Downloading => 1,
            _ => 0,
        };

        let card_border = if finished {
            p.success.linear_multiply(0.7)
        } else if running {
            p.border_accent
        } else {
            p.border
        };

        card_frame(ui, &p, card_border, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.horizontal(|ui| {
                        icons::status_dot(ui, 4.5, badge_color, true);
                        ui.label(
                            RichText::new(truncate_middle(&job.title, 72))
                                .size(14.0)
                                .strong()
                                .color(p.text),
                        )
                        .on_hover_text(&job.title);
                    });
                    let dir_str = if job.directory.is_empty() {
                        "Current folder"
                    } else {
                        job.directory.as_str()
                    };
                    ui.label(
                        RichText::new(format!("{} · {}", job.format_summary, dir_str))
                            .size(11.0)
                            .color(p.muted),
                    );
                });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    colored_badge(ui, &p, badge_txt, badge_color);
                    if running {
                        if compact_danger_button(ui, &p, "Stop").clicked() {
                            let _ = self.state.cancel_job(&job.job_id);
                        }
                    } else {
                        if quiet_button(ui, &p, "Dismiss").clicked() {
                            self.state.dismiss_job(&job.job_id);
                        }
                        if compact_danger_button(ui, &p, "Delete File").clicked() {
                            self.delete_single_job_files(&job.job_id);
                        }
                        if let Some(lbl) = job.retry_label() {
                            if compact_secondary_button(ui, &p, lbl).clicked() {
                                self.request_resume_or_retry(job);
                            }
                        }
                    }
                    if !job.directory.is_empty() && std::path::Path::new(&job.directory).is_dir() {
                        if compact_secondary_button(ui, &p, "Open Folder").clicked() {
                            let _ = open::that(&job.directory);
                        }
                    }
                    if let Some(ref fpath) = job.output_path {
                        if finished && std::path::Path::new(fpath).is_file() {
                            if compact_accent_outline_button(ui, &p, "Open File").clicked() {
                                let _ = open::that(fpath);
                            }
                        }
                    }
                });
            });

            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(&job.phase_label)
                        .size(12.5)
                        .color(if finished { p.success } else { p.text }),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(&pct_str)
                            .font(FontId::monospace(14.5))
                            .strong()
                            .color(badge_color),
                    );
                });
            });

            if let Some(hint) = &job.error_hint {
                ui.add(egui::Label::new(RichText::new(hint).size(11.0).color(p.muted)).wrap());
            }
            ui.add_space(6.0);

            // 4-step Vector Stage Tracker
            ui.columns(4, |cols| {
                for (i, name) in ["Prepare", "Download", "Process", "Done"].iter().enumerate() {
                    cols[i].horizontal(|ui| {
                        let complete = i < stage;
                        let current = i == stage && running;
                        let failed = i == stage && job.status == JobStatus::Error;
                        let done_col = if finished { p.success } else { p.accent };

                        let (circle_bg, circle_border, text_col) = if complete {
                            (done_col, done_col, done_col)
                        } else if failed {
                            (p.danger_bg, p.danger, p.danger)
                        } else if current {
                            (p.accent_bg, p.accent, p.accent)
                        } else {
                            (Color32::TRANSPARENT, p.border, p.muted)
                        };

                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                        ui.painter().circle(
                            rect.center(),
                            8.5,
                            circle_bg,
                            Stroke::new(1.0_f32, circle_border),
                        );
                        if complete {
                            icons::paint_check(ui.painter(), rect.center(), 10.0, p.accent_text);
                        } else {
                            ui.painter().text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                format!("{}", i + 1),
                                FontId::monospace(9.5),
                                text_col,
                            );
                        }
                        ui.label(RichText::new(*name).size(10.5).color(text_col));
                    });
                }
            });

            ui.add_space(6.0);
            draw_progress_bar(
                ui,
                &p,
                ui.available_width(),
                9.0,
                smooth_frac,
                indeterminate,
                running,
                finished,
                badge_color,
            );

            ui.add_space(8.0);
            ui.columns(4, |cols| {
                metric_cell(&mut cols[0], &p, "Speed", &job.speed);
                metric_cell(&mut cols[1], &p, "Transferred", &job.size);
                metric_cell(&mut cols[2], &p, "Time left", &job.eta);
                let stream_txt = if job.progress_kind.as_deref() == Some("clip") {
                    format!(
                        "{}{}",
                        job.clip_elapsed.as_deref().unwrap_or("0:00"),
                        job.clip_duration
                            .as_deref()
                            .filter(|d| !d.is_empty())
                            .map(|d| format!(" / {d}"))
                            .unwrap_or_default()
                    )
                } else if job.stream_number > 0 {
                    format!("Stream #{}", job.stream_number)
                } else {
                    "—".to_string()
                };
                metric_cell(&mut cols[3], &p, "Stream / Clip", &stream_txt);
            });

            ui.add_space(8.0);
            ui.separator();

            let is_open = self.expanded_logs.contains(&job.job_id);
            ui.horizontal(|ui| {
                let row_resp = ui
                    .horizontal(|ui| {
                        icons::chevron_icon(ui, 14.0, p.muted, is_open);
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("Activity log ({} lines)", job.logs.len()))
                                    .size(11.5)
                                    .color(p.muted),
                            )
                            .selectable(false),
                        );
                    })
                    .response
                    .interact(Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                if row_resp.clicked() {
                    if is_open {
                        self.expanded_logs.remove(&job.job_id);
                    } else {
                        self.expanded_logs.insert(job.job_id.clone());
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if link_button(ui, &p, "Clear").clicked() {
                        self.state.clear_job_logs(&job.job_id);
                    }
                    if link_button(ui, &p, "Copy log").clicked() {
                        let text = job.logs.join("\n");
                        self.copy_to_clipboard(&text, "Activity log copied.");
                    }
                });
            });

            if is_open {
                Frame::new()
                    .fill(p.input_bg)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ScrollArea::vertical()
                            .id_salt(format!("log_{}", job.job_id))
                            .max_height(180.0)
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                let body = if job.logs.is_empty() {
                                    "No log output yet.".to_string()
                                } else {
                                    job.logs.join("\n")
                                };
                                ui.label(
                                    RichText::new(body)
                                        .font(FontId::monospace(10.5))
                                        .color(p.muted),
                                );
                            });
                    });
            }
        });
    }
}
