//! Queue tab and its inline item editor.

use super::*;

impl StudioApp {
    pub(super) fn render_queue_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = self.palette;
        let queue = self.state.list_queue();
        let queue_running = self.state.is_queue_running();
        let dl_cnt = self.state.downloading_count();
        let pp_cnt = self.state.processing_count();
        let max_dl = self.app_settings.max_concurrent;
        let max_pp = self.app_settings.max_concurrent_processing;
        let mut concurrency_changed = false;

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(RichText::new("BATCH DOWNLOADER").size(10.0).strong().color(p.accent));
                ui.label(RichText::new("Downloads Queue").size(25.0).strong().color(p.text));
                ui.label(
                    RichText::new(format!(
                        "{} queued · Downloading {dl_cnt}/{max_dl} · Processing {pp_cnt}/{max_pp} · Queue is {}",
                        queue.len(),
                        if queue_running { "Running" } else { "Ready" }
                    ))
                    .size(12.0)
                    .color(p.muted),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(!queue.is_empty(), |ui| {
                    if secondary_button(ui, &p, "Clear Queue").clicked() {
                        self.state.clear_queue();
                        self.editing_queue_id = None;
                        self.toast("Download queue cleared.");
                    }
                    if secondary_button(ui, &p, "Apply Downloader Settings to All").clicked() {
                        let tpl = self.settings.to_json_map();
                        match self.state.apply_settings_to_all_queued(&tpl) {
                            Ok(n) => self.toast(format!("Updated settings for {n} queued item(s).")),
                            Err(e) => self.toast(e),
                        }
                    }
                });
                if queue_running {
                    if secondary_button(ui, &p, "Pause Queue").clicked() {
                        self.state.pause_queue();
                        self.toast("Queue paused. Active downloads will finish.");
                    }
                } else {
                    ui.add_enabled_ui(!queue.is_empty(), |ui| {
                        if primary_button(ui, &p, "Start Queue", None).clicked() {
                            self.state.start_queue();
                            self.toast("Queue started.");
                        }
                    });
                }
                ui.add_space(8.0);
                self.render_view_switcher(ui, ctx);
            });
        });

        ui.add_space(12.0);

        // Quick Concurrency Control Bar right inside the Queue tab
        card_frame(ui, &p, p.border, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Downloading at once:")
                            .size(12.0)
                            .strong()
                            .color(p.text),
                    );
                    if number_stepper(ui, &p, &mut self.app_settings.max_concurrent, 1..=32) {
                        concurrency_changed = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Processing (FFmpeg) at once:")
                            .size(12.0)
                            .strong()
                            .color(p.text),
                    );
                    if number_stepper(
                        ui,
                        &p,
                        &mut self.app_settings.max_concurrent_processing,
                        1..=16,
                    ) {
                        concurrency_changed = true;
                    }
                });
            });
        });

        if concurrency_changed {
            self.mark_app_settings_dirty(ctx);
        }

        ui.add_space(12.0);

        // Quick Add to Queue card (splits multiple URLs one-by-one!)
        card_frame(ui, &p, p.border, |ui| {
            ui.label(
                RichText::new("Quick add URL(s) to queue (multiple links are added one by one using current Downloader settings)")
                    .size(12.0)
                    .strong()
                    .color(p.text),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let input_w = (ui.available_width() - 125.0).max(200.0);
                ui.allocate_ui(Vec2::new(input_w, 30.0), |ui| {
                    styled_text_input(
                        ui,
                        &p,
                        &mut self.queue_quick_url,
                        "Paste one or more HTTP/HTTPS URLs…",
                        false,
                    );
                });
                if primary_button(ui, &p, "Add to Queue", Some(115.0)).clicked() {
                    let temp_preview = build_preview(&self.settings, &self.queue_quick_url);
                    if !temp_preview.errors.is_empty() {
                        self.toast(temp_preview.errors.join(" "));
                    } else if temp_preview.urls.is_empty() {
                        self.toast("Enter at least one valid URL to enqueue.");
                    } else {
                        let payload = self.build_current_payload(&temp_preview);
                        match self.state.enqueue_per_link(&payload) {
                            Ok(ids) => {
                                self.queue_quick_url.clear();
                                self.toast(format!("Added {} item(s) to queue.", ids.len()));
                            }
                            Err(e) => self.toast(e),
                        }
                    }
                }
            });
        });

        ui.add_space(14.0);

        self.render_waiting_items(ui, &queue);

        if queue.is_empty() {
            card_frame(ui, &p, p.border, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0);
                    ui.label(
                        RichText::new("Your download queue is empty")
                            .size(16.0)
                            .strong()
                            .color(p.text),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Use \"Add to Queue\" on the Downloader tab or Quick Add above. Multiple links are queued individually so you can edit each one.")
                            .size(12.0)
                            .color(p.muted),
                    );
                    ui.add_space(28.0);
                });
            });
            return;
        }

        // Group queued playlist items under one collapsible Playlist card each;
        // render standalone (non-playlist) queued items normally in the active view mode.
        let mut q_pl_order: Vec<String> = Vec::new();
        let mut q_pl_map: HashMap<String, Vec<(usize, QueueItemSummary)>> = HashMap::new();
        let mut standalone_queue: Vec<QueueItemSummary> = Vec::new();

        for (global_idx, item) in queue.iter().enumerate() {
            if let Some(ref pid) = item.playlist_id {
                if !q_pl_map.contains_key(pid) {
                    q_pl_order.push(pid.clone());
                }
                q_pl_map
                    .entry(pid.clone())
                    .or_default()
                    .push((global_idx, item.clone()));
            } else {
                standalone_queue.push(item.clone());
            }
        }

        let total_queue_len = queue.len();
        for pid in q_pl_order {
            if let Some(entries) = q_pl_map.remove(&pid) {
                self.render_queue_playlist_group(ui, &pid, &entries, total_queue_len);
                ui.add_space(12.0);
            }
        }

        if standalone_queue.is_empty() {
            return;
        }
        let queue = standalone_queue;
        let len = queue.len();
        let mode = self.app_settings.view_mode.clone();

        if mode == "grid" {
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
            for (row_idx, chunk) in queue.chunks(cols).enumerate() {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (c_idx, item) in chunk.iter().enumerate() {
                        let idx = row_idx * cols + c_idx;
                        let is_editing = self.editing_queue_id.as_deref() == Some(item.id.as_str());
                        ui.allocate_ui_with_layout(
                            Vec2::new(col_w, 0.0),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_width(col_w);
                                card_frame(
                                    ui,
                                    &p,
                                    if is_editing { p.border_accent } else { p.border },
                                    |ui| {
                                        ui.horizontal(|ui| {
                                            step_badge(ui, &p, &format!("#{}", idx + 1));
                                            ui.label(
                                                RichText::new(truncate_middle(&item.title, 34))
                                                    .size(12.5)
                                                    .strong()
                                                    .color(p.text),
                                            )
                                            .on_hover_text(&item.title);
                                        });
                                        let dir_str = if item.directory.is_empty() {
                                            "Current folder"
                                        } else {
                                            item.directory.as_str()
                                        };
                                        ui.label(
                                            RichText::new(format!(
                                                "{} · {}",
                                                item.format_summary,
                                                truncate_middle(dir_str, 26)
                                            ))
                                            .size(10.5)
                                            .color(p.muted),
                                        );
                                        ui.add_space(8.0);
                                        ui.horizontal_wrapped(|ui| {
                                            if compact_accent_outline_button(ui, &p, "Start")
                                                .clicked()
                                            {
                                                if is_editing {
                                                    self.editing_queue_id = None;
                                                }
                                                match self.state.start_queued_now(&item.id) {
                                                    Ok(_) => self.toast("Started queued download."),
                                                    Err((_, e)) => self.toast(e),
                                                }
                                            }
                                            if compact_secondary_button(
                                                ui,
                                                &p,
                                                if is_editing { "Close" } else { "Edit" },
                                            )
                                            .clicked()
                                            {
                                                self.begin_edit_queue_item(item);
                                            }
                                            if compact_danger_button(ui, &p, "Remove").clicked() {
                                                if is_editing {
                                                    self.editing_queue_id = None;
                                                }
                                                self.state.remove_from_queue(&item.id);
                                            }
                                        });
                                    },
                                );
                            },
                        );
                    }
                });
                ui.add_space(10.0);
            }
            if let Some(ref edit_id) = self.editing_queue_id.clone() {
                card_frame(ui, &p, p.border_accent, |ui| {
                    ui.label(
                        RichText::new("Editing queued download settings")
                            .size(13.5)
                            .strong()
                            .color(p.accent),
                    );
                    ui.add_space(6.0);
                    self.render_queue_item_editor(ui, edit_id);
                });
            }
            return;
        }

        if mode == "compact" {
            card_frame(ui, &p, p.border, |ui| {
                for (idx, item) in queue.iter().enumerate() {
                    if idx > 0 {
                        ui.separator();
                    }
                    let is_editing = self.editing_queue_id.as_deref() == Some(item.id.as_str());
                    ui.horizontal(|ui| {
                        step_badge(ui, &p, &format!("#{}", idx + 1));
                        ui.label(
                            RichText::new(truncate_middle(&item.title, 48))
                                .size(11.5)
                                .color(p.text),
                        )
                        .on_hover_text(&item.title);
                        ui.label(RichText::new(&item.format_summary).size(10.5).color(p.muted));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if quiet_button(ui, &p, "x").clicked() {
                                if is_editing {
                                    self.editing_queue_id = None;
                                }
                                self.state.remove_from_queue(&item.id);
                            }
                            if compact_secondary_button(
                                ui,
                                &p,
                                if is_editing { "Close" } else { "Edit" },
                            )
                            .clicked()
                            {
                                self.begin_edit_queue_item(item);
                            }
                            if compact_accent_outline_button(ui, &p, "Start").clicked() {
                                if is_editing {
                                    self.editing_queue_id = None;
                                }
                                if let Err((_, e)) = self.state.start_queued_now(&item.id) {
                                    self.toast(e);
                                }
                            }
                        });
                    });
                    if is_editing {
                        ui.add_space(6.0);
                        self.render_queue_item_editor(ui, &item.id);
                        ui.add_space(6.0);
                    }
                }
            });
            return;
        }

        for (idx, item) in queue.into_iter().enumerate() {
            let is_editing = self.editing_queue_id.as_deref() == Some(item.id.as_str());
            let inner_pad = if mode == "list" {
                Margin::symmetric(14, 9)
            } else {
                Margin::same(16)
            };
            Frame::new()
                .fill(p.surface)
                .stroke(Stroke::new(
                    1.0_f32,
                    if is_editing { p.border_accent } else { p.border },
                ))
                .corner_radius(CornerRadius::same(if mode == "list" { 9 } else { 13 }))
                .inner_margin(inner_pad)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        step_badge(ui, &p, &format!("#{}", idx + 1));
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(
                                RichText::new(truncate_middle(&item.title, 66))
                                    .size(13.0)
                                    .strong()
                                    .color(p.text),
                            )
                            .on_hover_text(&item.title);
                            let dir_str = if item.directory.is_empty() {
                                "Current folder"
                            } else {
                                item.directory.as_str()
                            };
                            ui.label(
                                RichText::new(format!("{} · {}", item.format_summary, dir_str))
                                    .size(11.0)
                                    .color(p.muted),
                            );
                        });

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if compact_danger_button(ui, &p, "Remove").clicked() {
                                if is_editing {
                                    self.editing_queue_id = None;
                                }
                                self.state.remove_from_queue(&item.id);
                            }
                            ui.add_enabled_ui(idx + 1 < len, |ui| {
                                if compact_secondary_button(ui, &p, "Down").clicked() {
                                    self.state.move_queue_item(&item.id, 1);
                                }
                            });
                            ui.add_enabled_ui(idx > 0, |ui| {
                                if compact_secondary_button(ui, &p, "Up").clicked() {
                                    self.state.move_queue_item(&item.id, -1);
                                }
                            });
                            if compact_secondary_button(
                                ui,
                                &p,
                                if is_editing { "Close Edit" } else { "Edit Settings" },
                            )
                            .clicked()
                            {
                                self.begin_edit_queue_item(&item);
                            }
                            if compact_accent_outline_button(ui, &p, "Start Now").clicked() {
                                if is_editing {
                                    self.editing_queue_id = None;
                                }
                                match self.state.start_queued_now(&item.id) {
                                    Ok(_) => self.toast("Started queued download immediately."),
                                    Err((_, e)) => self.toast(e),
                                }
                            }
                        });
                    });

                    if is_editing {
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(8.0);
                        self.render_queue_item_editor(ui, &item.id);
                    }
                });
            ui.add_space(if mode == "list" { 6.0 } else { 8.0 });
        }
    }

    pub(super) fn render_queue_playlist_group(
        &mut self,
        ui: &mut egui::Ui,
        playlist_id: &str,
        entries: &[(usize, QueueItemSummary)],
        total_queue_len: usize,
    ) {
        let p = self.palette;
        let pl_title = entries
            .first()
            .and_then(|(_, q)| q.playlist_title.clone())
            .unwrap_or_else(|| "Playlist".to_string());
        let pl_format = entries
            .first()
            .map(|(_, q)| q.format_summary.clone())
            .unwrap_or_default();
        let pl_dir = entries
            .first()
            .map(|(_, q)| q.directory.clone())
            .unwrap_or_default();

        let collapse_key = format!("queue:{playlist_id}");
        let is_collapsed = self.collapsed_playlists.contains(&collapse_key);

        card_frame(ui, &p, p.border_accent, |ui| {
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
                    RichText::new(truncate_middle(&pl_title, 48))
                        .size(14.5)
                        .strong()
                        .color(p.text),
                )
                .on_hover_text(&pl_title);
                pill_badge(ui, &p, &format!("{} queued", entries.len()), true);

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if compact_danger_button(ui, &p, "Remove Playlist").clicked() {
                        let removed = self.state.remove_playlist_from_queue(playlist_id);
                        self.toast(format!("Removed {removed} queued playlist item(s)."));
                    }
                    if compact_accent_outline_button(ui, &p, "Start Playlist").clicked() {
                        self.state.start_playlist_queue(playlist_id);
                        self.toast(format!("Started playlist: {pl_title}"));
                    }
                });
            });

            if !pl_format.is_empty() {
                ui.add_space(3.0);
                let dir_lbl = if pl_dir.is_empty() {
                    "Current folder"
                } else {
                    pl_dir.as_str()
                };
                ui.label(
                    RichText::new(format!("{pl_format} · {}", truncate_middle(dir_lbl, 56)))
                        .size(10.5)
                        .color(p.muted),
                );
            }

            if is_collapsed {
                return;
            }

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(5.0);

            for (global_idx, item) in entries {
                let is_editing = self.editing_queue_id.as_deref() == Some(item.id.as_str());
                let row_border = if is_editing { p.border_accent } else { p.border };
                Frame::new()
                    .fill(p.input_bg)
                    .stroke(Stroke::new(1.0_f32, row_border))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(9, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let badge_num = item.playlist_index.unwrap_or(*global_idx + 1);
                            step_badge(ui, &p, &format!("#{badge_num}"));
                            ui.label(
                                RichText::new(truncate_middle(&item.title, 54))
                                    .size(12.0)
                                    .strong()
                                    .color(p.text),
                            )
                            .on_hover_text(&item.title);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if compact_danger_button(ui, &p, "Remove").clicked() {
                                    if is_editing {
                                        self.editing_queue_id = None;
                                    }
                                    self.state.remove_from_queue(&item.id);
                                }
                                ui.add_enabled_ui(*global_idx + 1 < total_queue_len, |ui| {
                                    if quiet_button(ui, &p, "Down").clicked() {
                                        self.state.move_queue_item(&item.id, 1);
                                    }
                                });
                                ui.add_enabled_ui(*global_idx > 0, |ui| {
                                    if quiet_button(ui, &p, "Up").clicked() {
                                        self.state.move_queue_item(&item.id, -1);
                                    }
                                });
                                if compact_secondary_button(
                                    ui,
                                    &p,
                                    if is_editing { "Close" } else { "Edit" },
                                )
                                .clicked()
                                {
                                    self.begin_edit_queue_item(item);
                                }
                                if compact_accent_outline_button(ui, &p, "Start Now").clicked() {
                                    if is_editing {
                                        self.editing_queue_id = None;
                                    }
                                    match self.state.start_queued_now(&item.id) {
                                        Ok(_) => self.toast("Started queued item."),
                                        Err((_, e)) => self.toast(e),
                                    }
                                }
                            });
                        });

                        if is_editing {
                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(6.0);
                            self.render_queue_item_editor(ui, &item.id);
                        }
                    });
                ui.add_space(4.0);
            }
        });
    }

    pub(super) fn render_queue_item_editor(&mut self, ui: &mut egui::Ui, item_id: &str) {
        let p = self.palette;

        ui.label(RichText::new("Link URL").size(11.5).strong().color(p.text));
        styled_text_input(
            ui,
            &p,
            &mut self.queue_edit_urls,
            "https://…",
            false,
        );

        ui.add_space(8.0);
        let col_w = ((ui.available_width() - 24.0) / 3.0).max(150.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;

            // Download Mode
            ui.vertical(|ui| {
                ui.set_width(col_w);
                ui.label(RichText::new("Download mode").size(11.5).strong());
                egui::ComboBox::from_id_salt(format!("qe_mode_{item_id}"))
                    .width(col_w)
                    .selected_text(match self.queue_edit_settings.download_mode.as_str() {
                        "audio-only" => "Audio only",
                        "video-only" => "Video only",
                        _ => "Video + audio",
                    })
                    .show_ui(ui, |ui| {
                        for (val, lbl) in [
                            ("video-audio", "Video + audio"),
                            ("audio-only", "Audio only"),
                            ("video-only", "Video only"),
                        ] {
                            ui.selectable_value(
                                &mut self.queue_edit_settings.download_mode,
                                val.to_string(),
                                lbl,
                            );
                        }
                    });
            });

            if self.queue_edit_settings.download_mode == "audio-only" {
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.label(RichText::new("Audio format").size(11.5).strong());
                    egui::ComboBox::from_id_salt(format!("qe_afmt_{item_id}"))
                        .width(col_w)
                        .selected_text(audio_format_label(&self.queue_edit_settings.audio_format))
                        .show_ui(ui, |ui| {
                            for (val, lbl) in AUDIO_FORMATS {
                                ui.selectable_value(
                                    &mut self.queue_edit_settings.audio_format,
                                    (*val).to_string(),
                                    *lbl,
                                );
                            }
                        });
                });
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.label(RichText::new("Audio quality").size(11.5).strong());
                    let lossless = self.queue_edit_settings.is_lossless_audio();
                    ui.add_enabled_ui(!lossless, |ui| {
                        egui::ComboBox::from_id_salt(format!("qe_aq_{item_id}"))
                            .width(col_w)
                            .selected_text(audio_quality_label(
                                &self.queue_edit_settings.audio_quality,
                            ))
                            .show_ui(ui, |ui| {
                                for (val, lbl) in AUDIO_QUALITIES {
                                    ui.selectable_value(
                                        &mut self.queue_edit_settings.audio_quality,
                                        (*val).to_string(),
                                        *lbl,
                                    );
                                }
                            });
                    });
                });
            } else {
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.label(RichText::new("Resolution").size(11.5).strong());
                    egui::ComboBox::from_id_salt(format!("qe_res_{item_id}"))
                        .width(col_w)
                        .selected_text(resolution_label(&self.queue_edit_settings.resolution))
                        .show_ui(ui, |ui| {
                            for (val, lbl) in RESOLUTIONS {
                                ui.selectable_value(
                                    &mut self.queue_edit_settings.resolution,
                                    (*val).to_string(),
                                    *lbl,
                                );
                            }
                        });
                });
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.label(RichText::new("Container").size(11.5).strong());
                    egui::ComboBox::from_id_salt(format!("qe_cont_{item_id}"))
                        .width(col_w)
                        .selected_text(container_label(&self.queue_edit_settings.video_container))
                        .show_ui(ui, |ui| {
                            for (val, lbl) in CONTAINERS {
                                ui.selectable_value(
                                    &mut self.queue_edit_settings.video_container,
                                    (*val).to_string(),
                                    *lbl,
                                );
                            }
                        });
                });
            }
        });

        ui.add_space(8.0);
        // Folder + Template row
        let half_w = ((ui.available_width() - 14.0) * 0.5).max(160.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            ui.vertical(|ui| {
                ui.set_width(half_w);
                ui.label(RichText::new("Download folder").size(11.5).strong());
                ui.horizontal(|ui| {
                    let iw = (half_w - 86.0).max(100.0);
                    ui.allocate_ui(Vec2::new(iw, 28.0), |ui| {
                        styled_text_input(
                            ui,
                            &p,
                            &mut self.queue_edit_settings.directory,
                            "Current folder",
                            false,
                        );
                    });
                    if compact_secondary_button(ui, &p, "Browse…").clicked() {
                        self.pick_queue_folder_async(
                            item_id.to_string(),
                            &self.queue_edit_settings.directory,
                        );
                    }
                });
            });
            ui.vertical(|ui| {
                ui.set_width(half_w);
                ui.label(RichText::new("Filename template").size(11.5).strong());
                styled_text_input(
                    ui,
                    &p,
                    &mut self.queue_edit_settings.output_template,
                    "%(title)s [%(id)s].%(ext)s",
                    false,
                );
            });
        });

        ui.add_space(8.0);
        // Clip + Cookies + Playlist row
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.vertical(|ui| {
                ui.set_width(col_w);
                ui.label(RichText::new("Clip Start / End").size(11.5).strong());
                let cw = (col_w - 16.0) * 0.5;
                ui.horizontal(|ui| {
                    ui.allocate_ui(Vec2::new(cw, 28.0), |ui| {
                        styled_text_input(
                            ui,
                            &p,
                            &mut self.queue_edit_settings.clip_start,
                            "00:00",
                            false,
                        );
                    });
                    ui.label("-");
                    ui.allocate_ui(Vec2::new(cw, 28.0), |ui| {
                        styled_text_input(
                            ui,
                            &p,
                            &mut self.queue_edit_settings.clip_end,
                            "end",
                            false,
                        );
                    });
                });
            });
            ui.vertical(|ui| {
                ui.set_width(col_w);
                ui.label(RichText::new("Cookies browser").size(11.5).strong());
                egui::ComboBox::from_id_salt(format!("qe_cook_{item_id}"))
                    .width(col_w)
                    .selected_text(cookies_label(&self.queue_edit_settings.cookies_browser))
                    .show_ui(ui, |ui| {
                        for (val, lbl) in COOKIE_BROWSERS {
                            ui.selectable_value(
                                &mut self.queue_edit_settings.cookies_browser,
                                (*val).to_string(),
                                *lbl,
                            );
                        }
                    });
            });
            ui.vertical(|ui| {
                ui.set_width(col_w);
                ui.label(RichText::new("Playlist mode").size(11.5).strong());
                egui::ComboBox::from_id_salt(format!("qe_pl_{item_id}"))
                    .width(col_w)
                    .selected_text(match self.queue_edit_settings.playlist_mode.as_str() {
                        "yes-playlist" => "Entire playlist",
                        "default" => "Let yt-dlp decide",
                        _ => "Single video only",
                    })
                    .show_ui(ui, |ui| {
                        for (val, lbl) in [
                            ("no-playlist", "Single video only"),
                            ("yes-playlist", "Entire playlist"),
                            ("default", "Let yt-dlp decide"),
                        ] {
                            ui.selectable_value(
                                &mut self.queue_edit_settings.playlist_mode,
                                val.to_string(),
                                lbl,
                            );
                        }
                    });
            });
        });

        ui.add_space(8.0);
        // Checkboxes row
        let is_audio = self.queue_edit_settings.download_mode == "audio-only";
        let is_mp4 = !is_audio && self.queue_edit_settings.video_container == "mp4";
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            ui.checkbox(&mut self.queue_edit_settings.thumbnail, "Thumbnail");
            ui.checkbox(&mut self.queue_edit_settings.metadata, "Metadata");
            ui.checkbox(&mut self.queue_edit_settings.chapters, "Chapters");
            ui.add_enabled_ui(!is_audio, |ui| {
                ui.checkbox(&mut self.queue_edit_settings.subtitles, "Subtitles");
            });
            ui.checkbox(&mut self.queue_edit_settings.sponsorblock, "SponsorBlock");
            ui.add_enabled_ui(is_mp4, |ui| {
                ui.checkbox(&mut self.queue_edit_settings.compatible, "H.264+AAC MP4");
            });
            ui.checkbox(&mut self.queue_edit_settings.split_chapters, "Split chapters");
            ui.checkbox(&mut self.queue_edit_settings.skip_downloaded, "Skip if downloaded");
        });
        if self.queue_edit_settings.sponsorblock {
            sponsor_category_picker(ui, &mut self.queue_edit_settings.sponsor_categories);
        }
        ui.add_space(6.0);
        ui.label(RichText::new("Extra options").size(11.5).strong());
        styled_text_input(ui, &p, &mut self.queue_edit_settings.extra_args, "e.g. -N 4", false);

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if primary_button(ui, &p, "Save Changes", None).clicked() {
                self.save_edit_queue_item(item_id);
            }
            if secondary_button(ui, &p, "Cancel").clicked() {
                self.editing_queue_id = None;
            }
        });
    }
}
