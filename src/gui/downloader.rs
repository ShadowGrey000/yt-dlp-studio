//! Downloader tab.

use super::*;

impl StudioApp {
    pub(super) fn render_downloader_tab(&mut self, ui: &mut egui::Ui, preview: &CommandPreview) {
        let p = self.palette;

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(
                    RichText::new("LESS TYPING. MORE CONTROL.")
                        .size(10.0)
                        .strong()
                        .color(p.accent),
                );
                ui.label(
                    RichText::new("Your next download, dialed in.")
                        .size(25.0)
                        .strong()
                        .color(p.text),
                );
                ui.label(
                    RichText::new("Configure format & destination on the left. Start, queue, or copy commands on the right.")
                        .size(12.0)
                        .color(p.muted),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if quiet_button(ui, &p, "Reset settings").clicked() {
                    self.settings = DownloadSettings::default();
                    self.active_preset = None;
                    self.mark_dirty();
                    self.toast("Download settings reset.");
                }
            });
        });

        ui.add_space(14.0);

        let avail = ui.available_width();
        if avail >= 860.0 {
            let gap = 18.0;
            let left_w = ((avail - gap) * 0.55).floor();
            let right_w = (avail - gap - left_w).max(320.0);

            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.allocate_ui_with_layout(
                    Vec2::new(left_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(left_w);
                        self.render_card_01_links(ui, preview);
                        ui.add_space(14.0);
                        self.render_card_02_format(ui);
                        ui.add_space(14.0);
                        self.render_card_03_location(ui, preview);
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(right_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(right_w);
                        self.render_card_actions_and_command(ui, preview);
                        ui.add_space(14.0);
                        self.render_card_04_finishing_touches(ui, preview);
                    },
                );
            });
        } else {
            self.render_card_01_links(ui, preview);
            ui.add_space(14.0);
            self.render_card_02_format(ui);
            ui.add_space(14.0);
            self.render_card_03_location(ui, preview);
            ui.add_space(14.0);
            self.render_card_04_finishing_touches(ui, preview);
            ui.add_space(14.0);
            self.render_card_actions_and_command(ui, preview);
        }
    }

    pub(super) fn render_card_01_links(&mut self, ui: &mut egui::Ui, preview: &CommandPreview) {
        let p = self.palette;
        let mut changed = false;

        card_frame(ui, &p, p.border, |ui| {
            let link_count = preview.urls.len();
            let badge = format!(
                "{link_count} link{}",
                if link_count == 1 { "" } else { "s" }
            );
            section_heading(ui, &p, Some("01"), "Start with a link", Some((&badge, true)));

            let url_err = preview.invalid_fields.contains("urls");
            Frame::new()
                .fill(p.input_bg)
                .stroke(Stroke::new(1.0_f32, if url_err { p.danger } else { p.border }))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    let te = egui::TextEdit::multiline(&mut self.urls_text)
                        .hint_text("Paste a video or playlist URL here…\nAdd multiple links on separate lines.")
                        .font(FontId::monospace((self.app_settings.font_size - 0.5).max(10.0)))
                        .frame(false)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY);
                    if ui.add(te).changed() {
                        changed = true;
                    }
                });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("YouTube and other sites supported by yt-dlp.")
                        .size(10.5)
                        .color(p.muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if link_button(ui, &p, "Clear").clicked() {
                        self.urls_text.clear();
                        changed = true;
                    }
                    if link_button(ui, &p, "Try a sample").clicked() {
                        self.urls_text = "https://www.youtube.com/watch?v=aqz-KE-bpKQ".to_string();
                        changed = true;
                        self.toast("Sample link added. No download has started.");
                    }
                    ui.add_enabled_ui(!preview.urls.is_empty() && !url_err, |ui| {
                        if link_button(ui, &p, "Copy URL").clicked() {
                            let joined = preview.urls.join("\n");
                            let msg = if preview.urls.len() == 1 {
                                "URL copied."
                            } else {
                                "URLs copied."
                            };
                            self.copy_to_clipboard(&joined, msg);
                        }
                    });
                    if link_button(ui, &p, "Paste link").clicked() {
                        self.paste_links_from_clipboard();
                    }
                });
            });

            ui.add_space(6.0);
            Frame::new()
                .fill(Color32::from_rgba_unmultiplied(
                    p.accent.r(),
                    p.accent.g(),
                    p.accent.b(),
                    if p.is_light { 24 } else { 14 },
                ))
                .stroke(Stroke::new(
                    1.0_f32,
                    Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 55),
                ))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::symmetric(11, 7))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(recognize_source_label(&self.urls_text))
                            .size(11.5)
                            .color(p.accent),
                    );
                });

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);

            let col_w = (ui.available_width() - 14.0) * 0.5;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.label(RichText::new("Playlist behavior").size(12.0).strong());
                    egui::ComboBox::from_id_salt("playlist_mode")
                        .width(col_w)
                        .selected_text(match self.settings.playlist_mode.as_str() {
                            "yes-playlist" => "Entire playlist",
                            "default" => "Let yt-dlp decide",
                            _ => "Single video only",
                        })
                        .show_ui(ui, |ui| {
                            for (val, label) in [
                                ("no-playlist", "Single video only"),
                                ("yes-playlist", "Entire playlist"),
                                ("default", "Let yt-dlp decide"),
                            ] {
                                if ui
                                    .selectable_value(
                                        &mut self.settings.playlist_mode,
                                        val.to_string(),
                                        label,
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                            }
                        });
                });

                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Playlist items").size(12.0).strong());
                        ui.label(RichText::new("optional").size(10.0).color(p.muted));
                    });
                    let playlist_on = self.settings.playlist_mode != "no-playlist";
                    ui.add_enabled_ui(playlist_on, |ui| {
                        if styled_text_input(
                            ui,
                            &p,
                            &mut self.settings.playlist_items,
                            "e.g. 1-5, 8, 12",
                            preview.invalid_fields.contains("playlistItems"),
                        ) {
                            changed = true;
                        }
                    });
                    ui.label(
                        RichText::new("Available when playlists are enabled.")
                            .size(10.5)
                            .color(p.muted),
                    );
                });
            });

            changed |= self.render_media_preview(ui, preview);

            // Playlist fetch bar & interactive fetched items list
            ui.add_space(8.0);
            let can_fetch_playlist = preview.urls.len() == 1 && !url_err && !self.playlist_fetching;
            let single_is_playlist =
                preview.urls.len() == 1 && is_likely_playlist_url(&preview.urls[0]);

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add_enabled_ui(can_fetch_playlist, |ui| {
                    let btn_label = if self.playlist_fetching {
                        "Fetching playlist…"
                    } else if self.has_active_playlist_for_preview(preview) {
                        "Refresh playlist"
                    } else {
                        "Fetch playlist items"
                    };
                    if compact_accent_outline_button(ui, &p, btn_label).clicked() {
                        if let Some(url) = preview.urls.first().cloned() {
                            self.fetch_playlist_async(url, false);
                        }
                    }
                });
                if self.playlist_fetching {
                    ui.spinner();
                    ui.label(
                        RichText::new("Reading playlist entries from yt-dlp…")
                            .size(11.0)
                            .color(p.accent),
                    );
                } else if single_is_playlist && self.playlist_entries.is_empty() {
                    ui.label(
                        RichText::new("Playlist detected — fetch to view all items and download/process in parallel.")
                            .size(10.5)
                            .color(p.muted),
                    );
                } else {
                    ui.label(
                        RichText::new("Lists every video or audio so files download & process in parallel.")
                            .size(10.5)
                            .color(p.muted),
                    );
                }
            });

            if let Some(ref pl_err) = self.playlist_error {
                ui.add_space(6.0);
                Frame::new()
                    .fill(p.danger_bg)
                    .stroke(Stroke::new(1.0_f32, p.danger_border))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(pl_err).size(11.0).color(p.danger));
                    });
            }

            if self.has_active_playlist_for_preview(preview) {
                ui.add_space(8.0);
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

                Frame::new()
                    .fill(p.surface_raised)
                    .stroke(Stroke::new(1.0_f32, p.border_accent))
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());

                        // Playlist header
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(truncate_middle(&self.playlist_title, 44))
                                    .size(12.5)
                                    .strong()
                                    .color(p.text),
                            )
                            .on_hover_text(&self.playlist_title);
                            pill_badge(
                                ui,
                                &p,
                                &format!("{total_entries} {media_plural}"),
                                true,
                            );
                            pill_badge(
                                ui,
                                &p,
                                &format!("{selected_count}/{total_entries} selected"),
                                false,
                            );
                        });

                        if let Some(ref uploader) = self.playlist_uploader {
                            ui.label(
                                RichText::new(format!("Channel / uploader: {uploader}"))
                                    .size(10.5)
                                    .color(p.muted),
                            );
                        }

                        ui.add_space(5.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            if link_button(ui, &p, "Select all").clicked() {
                                self.playlist_selected = (0..total_entries).collect();
                            }
                            if link_button(ui, &p, "Deselect all").clicked() {
                                self.playlist_selected.clear();
                            }
                            if link_button(ui, &p, "Clear list").clicked() {
                                self.clear_playlist_state();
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

                        ui.add_space(6.0);
                        let filter_lc = self.playlist_filter.trim().to_ascii_lowercase();
                        let entries_snapshot = self.playlist_entries.clone();
                        let mut toggle_indices: Vec<(usize, bool)> = Vec::new();

                        ScrollArea::vertical()
                            .id_salt("playlist_items_scroll")
                            .max_height(235.0)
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
                                                                46,
                                                            ))
                                                            .size(11.5)
                                                            .color(p.text),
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

                        ui.add_space(5.0);
                        ui.label(
                            RichText::new(format!(
                                "Pipeline: DL max {} · Processing max {} — next file starts downloading while previous processes.",
                                self.app_settings.max_concurrent,
                                self.app_settings.max_concurrent_processing
                            ))
                            .size(10.0)
                            .color(p.muted),
                        );

                        ui.add_space(6.0);
                        let sel_now = self.playlist_selected.len();
                        let mut start_inline = false;
                        let mut queue_inline = false;
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.add_enabled_ui(sel_now > 0 && !self.playlist_fetching, |ui| {
                                if primary_button(
                                    ui,
                                    &p,
                                    &format!("Start playlist ({sel_now})"),
                                    None,
                                )
                                .clicked()
                                {
                                    start_inline = true;
                                }
                                if secondary_button(ui, &p, &format!("Add {sel_now} to Queue"))
                                    .clicked()
                                {
                                    queue_inline = true;
                                }
                            });
                            if quiet_button(ui, &p, "Pop-out picker").clicked() {
                                self.playlist_modal_open = true;
                            }
                        });
                        if start_inline {
                            let selected = self.selected_playlist_entries();
                            self.start_playlist_entries(preview, &selected);
                        } else if queue_inline {
                            let selected = self.selected_playlist_entries();
                            self.queue_playlist_entries(preview, &selected);
                        }
                    });
            }
        });

        if changed {
            self.mark_dirty();
        }
    }

    pub(super) fn render_card_02_format(&mut self, ui: &mut egui::Ui) {
        let p = self.palette;
        let mut changed = false;

        card_frame(ui, &p, p.border, |ui| {
            let save_lbl = self.save_state_label.clone();
            section_heading(ui, &p, Some("02"), "Make it yours", Some((&save_lbl, false)));

            let card_w = ((ui.available_width() - 16.0) / 3.0).max(105.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (val, kind, title, sub) in [
                    ("video-audio", 0u8, "Video + audio", "The complete picture"),
                    ("audio-only", 1u8, "Audio only", "Just the sound"),
                    ("video-only", 2u8, "Video only", "Without an audio track"),
                ] {
                    let selected = self.settings.download_mode == val;
                    let resp = mode_card(ui, &p, card_w, selected, kind, title, sub);
                    if resp.clicked() && !selected {
                        self.settings.download_mode = val.to_string();
                        self.active_preset = None;
                        changed = true;
                    }
                }
            });

            ui.add_space(10.0);
            ui.label(RichText::new("Quick picks").size(10.5).color(p.muted));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (preset, label) in [
                    (Preset::Mp4Compatible, "MP4 compatible"),
                    (Preset::Video4K, "4K video"),
                    (Preset::Mp3Cover, "MP3 + cover"),
                    (Preset::FullHdSubtitles, "1080p + subtitles"),
                ] {
                    let is_active = self.active_preset == Some(preset);
                    if preset_button(ui, &p, label, is_active).clicked() {
                        self.settings.apply_preset(preset);
                        self.active_preset = Some(preset);
                        changed = true;
                        self.toast(format!("Applied {label} settings."));
                    }
                }
            });
            ui.add_space(6.0);
            changed |= self.render_user_presets(ui);

            ui.add_space(10.0);

            let col_w = (ui.available_width() - 14.0) * 0.5;
            if self.settings.download_mode == "audio-only" {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    ui.vertical(|ui| {
                        ui.set_width(col_w);
                        ui.label(RichText::new("Audio format").size(12.0).strong());
                        egui::ComboBox::from_id_salt("audio_format")
                            .width(col_w)
                            .selected_text(audio_format_label(&self.settings.audio_format))
                            .show_ui(ui, |ui| {
                                for (val, lbl) in AUDIO_FORMATS {
                                    if ui
                                        .selectable_value(
                                            &mut self.settings.audio_format,
                                            (*val).to_string(),
                                            *lbl,
                                        )
                                        .changed()
                                    {
                                        self.active_preset = None;
                                        changed = true;
                                    }
                                }
                            });
                    });

                    ui.vertical(|ui| {
                        ui.set_width(col_w);
                        ui.label(RichText::new("Audio quality").size(12.0).strong());
                        let lossless = self.settings.is_lossless_audio();
                        ui.add_enabled_ui(!lossless, |ui| {
                            egui::ComboBox::from_id_salt("audio_quality")
                                .width(col_w)
                                .selected_text(audio_quality_label(&self.settings.audio_quality))
                                .show_ui(ui, |ui| {
                                    for (val, lbl) in AUDIO_QUALITIES {
                                        if ui
                                            .selectable_value(
                                                &mut self.settings.audio_quality,
                                                (*val).to_string(),
                                                *lbl,
                                            )
                                            .changed()
                                        {
                                            self.active_preset = None;
                                            changed = true;
                                        }
                                    }
                                });
                        });
                        ui.label(
                            RichText::new("Lossless formats ignore bitrate settings.")
                                .size(10.5)
                                .color(p.muted),
                        );
                    });
                });
            } else {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    ui.vertical(|ui| {
                        ui.set_width(col_w);
                        ui.label(RichText::new("Preferred resolution").size(12.0).strong());
                        egui::ComboBox::from_id_salt("resolution")
                            .width(col_w)
                            .selected_text(resolution_label(&self.settings.resolution))
                            .show_ui(ui, |ui| {
                                for (val, lbl) in RESOLUTIONS {
                                    if ui
                                        .selectable_value(
                                            &mut self.settings.resolution,
                                            (*val).to_string(),
                                            *lbl,
                                        )
                                        .changed()
                                    {
                                        self.active_preset = None;
                                        changed = true;
                                    }
                                }
                            });
                        ui.label(
                            RichText::new("Prefers this size or lower; availability varies.")
                                .size(10.5)
                                .color(p.muted),
                        );
                    });

                    ui.vertical(|ui| {
                        ui.set_width(col_w);
                        ui.label(RichText::new("Video container").size(12.0).strong());
                        egui::ComboBox::from_id_salt("video_container")
                            .width(col_w)
                            .selected_text(container_label(&self.settings.video_container))
                            .show_ui(ui, |ui| {
                                for (val, lbl) in CONTAINERS {
                                    if ui
                                        .selectable_value(
                                            &mut self.settings.video_container,
                                            (*val).to_string(),
                                            *lbl,
                                        )
                                        .changed()
                                    {
                                        self.active_preset = None;
                                        changed = true;
                                    }
                                }
                            });
                        ui.label(
                            RichText::new("Remuxes when needed. Requires FFmpeg.")
                                .size(10.5)
                                .color(p.muted),
                        );
                    });
                });

                ui.add_space(6.0);
                let is_mp4 = self.settings.video_container == "mp4";
                ui.add_enabled_ui(is_mp4, |ui| {
                    if ui
                        .checkbox(
                            &mut self.settings.compatible,
                            "Prefer H.264 + AAC for compatible MP4",
                        )
                        .changed()
                    {
                        self.active_preset = None;
                        changed = true;
                    }
                });
            }
        });

        if changed {
            self.mark_dirty();
        }
    }

    pub(super) fn render_card_03_location(&mut self, ui: &mut egui::Ui, preview: &CommandPreview) {
        let p = self.palette;
        let mut changed = false;

        card_frame(ui, &p, p.border, |ui| {
            section_heading(ui, &p, Some("03"), "Give it a home", Some(("Auto-saved", false)));

            ui.label(RichText::new("Download folder").size(12.0).strong());
            ui.horizontal(|ui| {
                let input_w = (ui.available_width() - 155.0).max(140.0);
                ui.allocate_ui(Vec2::new(input_w, 30.0), |ui| {
                    if styled_text_input(
                        ui,
                        &p,
                        &mut self.settings.directory,
                        "Leave empty for your current folder",
                        preview.invalid_fields.contains("directory"),
                    ) {
                        changed = true;
                    }
                });
                if secondary_button(ui, &p, "Browse…").clicked() {
                    self.pick_folder_async();
                }
                let can_open = !preview.normalized_directory.is_empty()
                    && std::path::Path::new(&preview.normalized_directory).is_dir();
                ui.add_enabled_ui(can_open, |ui| {
                    if quiet_button(ui, &p, "Open").clicked() {
                        let _ = open::that(&preview.normalized_directory);
                    }
                });
            });
            ui.label(
                RichText::new("Enter a full path, such as C:\\Videos, or use Browse… for the native picker.")
                    .size(10.5)
                    .color(p.muted),
            );

            if !self.recent_folders.is_empty() {
                ui.add_space(4.0);
                let recents = self.recent_folders.clone();
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for dir in recents {
                        let chip = egui::Button::new(RichText::new(&dir).size(10.5).color(p.blue))
                            .fill(p.input_bg)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(CornerRadius::same(5));
                        if ui.add(chip).clicked() {
                            self.settings.directory = dir;
                            changed = true;
                        }
                    }
                });
            }

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Filename template").size(12.0).strong());
                ui.label(RichText::new("optional").size(10.0).color(p.muted));
            });
            if styled_text_input(
                ui,
                &p,
                &mut self.settings.output_template,
                "%(title)s [%(id)s].%(ext)s",
                preview.invalid_fields.contains("outputTemplate"),
            ) {
                changed = true;
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                for (lbl, tpl) in [
                    ("Default", ""),
                    ("Title only", "%(title)s.%(ext)s"),
                    ("Channel + title", "%(uploader)s - %(title)s.%(ext)s"),
                ] {
                    if link_button(ui, &p, lbl).clicked() {
                        self.settings.output_template = tpl.to_string();
                        changed = true;
                    }
                }
            });
        });

        if changed {
            self.mark_dirty();
        }
    }

    pub(super) fn render_card_04_finishing_touches(&mut self, ui: &mut egui::Ui, preview: &CommandPreview) {
        let p = self.palette;
        let mut changed = false;

        card_frame(ui, &p, p.border, |ui| {
            let header_resp = ui
                .horizontal(|ui| {
                    step_badge(ui, &p, "04");
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.add(
                            egui::Label::new(
                                RichText::new("The finishing touches")
                                    .size(14.5)
                                    .strong()
                                    .color(p.text),
                            )
                            .selectable(false),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new("Metadata, subtitles, clips & browser cookies")
                                    .size(10.5)
                                    .color(p.muted),
                            )
                            .selectable(false),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        icons::chevron_icon(ui, 16.0, p.muted, self.advanced_open);
                    });
                })
                .response
                .interact(Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if header_resp.clicked() {
                self.advanced_open = !self.advanced_open;
                changed = true;
            }

            if self.advanced_open {
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(8.0);

                let audio = self.settings.download_mode == "audio-only";
                egui::Grid::new("advanced_checks")
                    .num_columns(2)
                    .spacing([18.0, 8.0])
                    .show(ui, |ui| {
                        if ui
                            .checkbox(&mut self.settings.thumbnail, "Embed thumbnail")
                            .changed()
                        {
                            self.active_preset = None;
                            changed = true;
                        }
                        if ui
                            .checkbox(&mut self.settings.metadata, "Embed metadata")
                            .changed()
                        {
                            self.active_preset = None;
                            changed = true;
                        }
                        ui.end_row();
                        if ui
                            .checkbox(&mut self.settings.chapters, "Embed chapters")
                            .changed()
                        {
                            self.active_preset = None;
                            changed = true;
                        }
                        ui.add_enabled_ui(!audio, |ui| {
                            if ui
                                .checkbox(&mut self.settings.subtitles, "Embed subtitles")
                                .changed()
                            {
                                self.active_preset = None;
                                changed = true;
                            }
                        });
                        ui.end_row();
                    });

                ui.add_space(4.0);
                if wrapped_checkbox(
                    ui,
                    &mut self.settings.sponsorblock,
                    "Remove sponsored segments (SponsorBlock)",
                ) {
                    self.active_preset = None;
                    changed = true;
                }
                if self.settings.sponsorblock {
                    changed |= sponsor_category_picker(ui, &mut self.settings.sponsor_categories);
                }
                changed |= wrapped_checkbox(
                    ui,
                    &mut self.settings.split_chapters,
                    "Also save every chapter as its own file",
                );
                changed |= wrapped_checkbox(
                    ui,
                    &mut self.settings.skip_downloaded,
                    "Skip what I already downloaded",
                );
                ui.label(
                    RichText::new("Useful for playlists: run one again to get only its new videos.")
                        .size(10.5)
                        .color(p.muted),
                );

                ui.add_space(8.0);
                ui.label(RichText::new("Subtitle languages").size(12.0).strong());
                ui.add_enabled_ui(self.settings.subtitles && !audio, |ui| {
                    if styled_text_input(
                        ui,
                        &p,
                        &mut self.settings.subtitle_lang,
                        "e.g. en.*,en",
                        preview.invalid_fields.contains("subtitleLang"),
                    ) {
                        changed = true;
                    }
                });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Clip range").size(12.0).strong());
                    ui.label(
                        RichText::new("optional · requires FFmpeg")
                            .size(10.0)
                            .color(p.muted),
                    );
                });
                let half = ((ui.available_width() - 28.0) * 0.5).max(90.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(half);
                        ui.label(RichText::new("Start").size(10.5).color(p.muted));
                        if styled_text_input(
                            ui,
                            &p,
                            &mut self.settings.clip_start,
                            "00:01:30",
                            preview.invalid_fields.contains("clipStart"),
                        ) {
                            changed = true;
                        }
                    });
                    ui.label(RichText::new("-").size(14.0).color(p.muted));
                    ui.vertical(|ui| {
                        ui.set_width(half);
                        ui.label(RichText::new("End").size(10.5).color(p.muted));
                        if styled_text_input(
                            ui,
                            &p,
                            &mut self.settings.clip_end,
                            "00:05:00",
                            preview.invalid_fields.contains("clipEnd"),
                        ) {
                            changed = true;
                        }
                    });
                });

                ui.add_space(8.0);
                ui.label(RichText::new("Read cookies from").size(12.0).strong());
                egui::ComboBox::from_id_salt("cookies_browser")
                    .width(ui.available_width())
                    .selected_text(cookies_label(&self.settings.cookies_browser))
                    .show_ui(ui, |ui| {
                        for (val, lbl) in COOKIE_BROWSERS {
                            if ui
                                .selectable_value(
                                    &mut self.settings.cookies_browser,
                                    (*val).to_string(),
                                    *lbl,
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });

                ui.add_space(6.0);
                if wrapped_checkbox(
                    ui,
                    &mut self.settings.youtube_support,
                    "YouTube compatibility (--remote-components ejs:github)",
                ) {
                    changed = true;
                }

                ui.add_space(8.0);
                ui.label(RichText::new("Extra options").size(12.0).strong());
                let invalid = preview.invalid_fields.contains("extraArgs");
                changed |= styled_text_input(
                    ui,
                    &p,
                    &mut self.settings.extra_args,
                    "e.g. --proxy socks5://127.0.0.1:1080 -N 4",
                    invalid,
                );
                ui.label(
                    RichText::new("Additional yt-dlp options. Options that run programs or touch other files are blocked.")
                        .size(10.5)
                        .color(p.muted),
                );
            }
        });

        if changed {
            self.mark_dirty();
        }
    }

    pub(super) fn render_card_actions_and_command(&mut self, ui: &mut egui::Ui, preview: &CommandPreview) {
        let p = self.palette;
        let mut changed = false;

        card_frame(ui, &p, p.border_accent, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(">_")
                        .font(FontId::monospace(14.5))
                        .strong()
                        .color(p.accent),
                );
                ui.label(RichText::new("Run & Command").size(15.0).strong().color(p.text));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    live_preview_badge(ui, &p);
                });
            });

            ui.add_space(10.0);

            let active_playlist = self.has_active_playlist_for_preview(preview);
            let playlist_sel = self.playlist_selected.len();
            let can_run = preview.errors.is_empty()
                && !preview.urls.is_empty()
                && !self.playlist_fetching
                && (!active_playlist || playlist_sel > 0);
            let gap = 8.0;
            let total_w = ui.available_width();
            let start_w = ((total_w - gap) * 0.56).max(130.0);
            let queue_w = (total_w - gap - start_w).max(115.0);

            let start_label = if self.playlist_fetching {
                "Fetching playlist…".to_string()
            } else if active_playlist {
                format!("Start playlist ({playlist_sel})")
            } else {
                "Start download".to_string()
            };

            let queue_label = if active_playlist {
                format!("Add {playlist_sel} to Queue")
            } else if preview.urls.len() > 1 {
                format!("Add {} to Queue", preview.urls.len())
            } else {
                "Add to Queue".to_string()
            };

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.add_enabled_ui(can_run, |ui| {
                    if download_action_button(ui, &p, &start_label, start_w).clicked() {
                        self.start_download(preview);
                    }
                    if queue_action_button(ui, &p, &queue_label, queue_w).clicked() {
                        self.add_to_queue(preview);
                    }
                });
            });
            ui.add_space(6.0);
            self.render_schedule_row(ui, preview, can_run);

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(8.0);

            Frame::new()
                .fill(p.input_bg)
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Terminal").size(11.0).color(p.muted));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            egui::ComboBox::from_id_salt("exec_mode")
                                .width(126.0)
                                .selected_text(if self.settings.exec_mode == "python" {
                                    "python -m yt_dlp"
                                } else {
                                    "yt-dlp"
                                })
                                .show_ui(ui, |ui| {
                                    for (val, lbl) in
                                        [("yt-dlp", "yt-dlp"), ("python", "python -m yt_dlp")]
                                    {
                                        if ui
                                            .selectable_value(
                                                &mut self.settings.exec_mode,
                                                val.to_string(),
                                                lbl,
                                            )
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                    }
                                });
                            egui::ComboBox::from_id_salt("shell_mode")
                                .width(114.0)
                                .selected_text(if self.settings.shell == "cmd" {
                                    "Windows CMD"
                                } else {
                                    "PowerShell"
                                })
                                .show_ui(ui, |ui| {
                                    for (val, lbl) in [
                                        ("powershell", "PowerShell"),
                                        ("cmd", "Windows CMD"),
                                    ] {
                                        if ui
                                            .selectable_value(
                                                &mut self.settings.shell,
                                                val.to_string(),
                                                lbl,
                                            )
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                    }
                                });
                        });
                    });
                });

            ui.add_space(8.0);
            Frame::new()
                .fill(p.code_bg)
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ScrollArea::vertical()
                        .id_salt("cmd_preview_scroll")
                        .max_height(130.0)
                        .show(ui, |ui| {
                            let mut cmd_display = preview.command_text.clone();
                            ui.add(
                                egui::TextEdit::multiline(&mut cmd_display)
                                    .font(FontId::monospace(
                                        (self.app_settings.font_size - 1.5).max(9.5),
                                    ))
                                    .text_color(p.code_text)
                                    .frame(false)
                                    .interactive(true)
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(3),
                            );
                        });
                });

            let note = if self.settings.shell == "cmd" {
                "Quoted for Windows CMD. Choose PowerShell for % or ! in arguments."
            } else {
                "Quoted for PowerShell. Paste into the selected terminal."
            };
            ui.label(RichText::new(note).size(10.5).color(p.muted));

            let mut all_errors = preview.errors.clone();
            if let Some(ref w) = preview.shell_warning {
                all_errors.push(w.clone());
            }
            if !all_errors.is_empty() {
                ui.add_space(4.0);
                Frame::new()
                    .fill(p.danger_bg)
                    .stroke(Stroke::new(1.0_f32, p.danger_border))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(all_errors.join("\n")).size(11.0).color(p.danger));
                    });
            }

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let can_copy = all_errors.is_empty() && !preview.urls.is_empty();
                ui.add_enabled_ui(can_copy, |ui| {
                    let btn_w = (ui.available_width() - 96.0).max(130.0);
                    if primary_button(ui, &p, "Copy command", Some(btn_w)).clicked() {
                        let msg = if self.settings.shell == "cmd" {
                            "Command copied for Windows CMD."
                        } else {
                            "Command copied for PowerShell."
                        };
                        self.copy_to_clipboard(&preview.command_text, msg);
                    }
                });
                ui.add_enabled_ui(preview.bat_disabled_reason.is_none(), |ui| {
                    if secondary_button(ui, &p, "Save .bat").clicked() {
                        self.save_bat_async(preview);
                    }
                });
            });

            ui.add_space(6.0);
            ui.separator();
            let flag_toggle = ui
                .horizontal(|ui| {
                    icons::chevron_icon(ui, 14.0, p.muted, self.flags_open);
                    ui.add(
                        egui::Label::new(
                            RichText::new("What's in this command")
                                .size(11.5)
                                .color(p.muted),
                        )
                        .selectable(false),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let count_str = format!("{} options", preview.breakdown.len());
                        pill_badge(ui, &p, &count_str, false);
                    });
                })
                .response
                .interact(Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if flag_toggle.clicked() {
                self.flags_open = !self.flags_open;
            }
            if self.flags_open {
                ui.add_space(4.0);
                ScrollArea::vertical()
                    .id_salt("flag_breakdown_scroll")
                    .max_height(180.0)
                    .show(ui, |ui| {
                        for item in &preview.breakdown {
                            let flag_line = match &item.value {
                                Some(v) => format!("{} {}", item.flag, v),
                                None => item.flag.clone(),
                            };
                            ui.label(
                                RichText::new(flag_line)
                                    .font(FontId::monospace(10.5))
                                    .color(p.blue),
                            );
                            ui.label(RichText::new(&item.desc).size(10.5).color(p.muted));
                            ui.add_space(4.0);
                        }
                    });
            }
        });

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            icons::info_corner_icon(ui, 16.0, p.accent);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new("FFmpeg handles merging, conversion, and clipping.")
                        .size(11.0)
                        .color(p.muted),
                );
                if link_button(ui, &p, "yt-dlp documentation").clicked() {
                    let _ = open::that("https://github.com/yt-dlp/yt-dlp#installation");
                }
            });
        });

        if changed {
            self.mark_dirty();
        }
    }
}
