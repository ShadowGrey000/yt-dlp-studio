//! App Settings tab.

use super::*;

impl StudioApp {
    pub(super) fn render_settings_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = self.palette;
        let mut settings_changed = false;

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(RichText::new("PERSONALIZE").size(10.0).strong().color(p.accent));
                ui.label(RichText::new("App Settings").size(25.0).strong().color(p.text));
                ui.label(
                    RichText::new("Customize themes, typography, UI scaling, spacing, and download/processing concurrency.")
                        .size(12.0)
                        .color(p.muted),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if secondary_button(ui, &p, "Reset to Defaults").clicked() {
                    self.app_settings = AppSettings::default();
                    settings_changed = true;
                    self.toast("App settings restored to defaults.");
                }
            });
        });

        ui.add_space(14.0);

        // SETTINGS SYNC MODE CARD (Synced vs Separate between Desktop .exe and Chrome/Edge Extension)
        card_frame(ui, &p, p.border_accent, |ui| {
            let sync_badge = if self.sync_settings {
                ("Synced", true)
            } else {
                ("Separate", false)
            };
            section_heading(
                ui,
                &p,
                Some("00"),
                "Desktop App & Extension Settings Sync",
                Some(sync_badge),
            );
            ui.label(
                RichText::new("Choose whether the desktop .exe app and the Chrome/Edge extension share the exact same settings or maintain two independent profiles. Both always save automatically on close.")
                    .size(11.5)
                    .color(p.muted),
            );
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if preset_button(
                    ui,
                    &p,
                    "Synced Settings (Same exact settings for App & Extension)",
                    self.sync_settings,
                )
                .clicked()
                    && !self.sync_settings
                {
                    self.sync_settings = true;
                    self.persist_now();
                    self.persist_app_settings_now();
                    if let Err(e) = self.state.set_sync_mode(true) {
                        self.toast(e);
                    } else {
                        self.seen_sync_mode_rev = self.state.snapshot().sync_mode_rev;
                        self.toast("Settings are now synced between Desktop App and Extension.");
                    }
                }
                if preset_button(
                    ui,
                    &p,
                    "Separate Settings (Independent App vs Extension profiles)",
                    !self.sync_settings,
                )
                .clicked()
                    && self.sync_settings
                {
                    self.sync_settings = false;
                    self.persist_now();
                    self.persist_app_settings_now();
                    if let Err(e) = self.state.set_sync_mode(false) {
                        self.toast(e);
                    } else {
                        self.seen_sync_mode_rev = self.state.snapshot().sync_mode_rev;
                        self.toast("Desktop App and Extension now use two separate settings profiles.");
                    }
                }
            });
        });

        ui.add_space(14.0);

        // THEME SELECTOR CARD
        card_frame(ui, &p, p.border, |ui| {
            section_heading(ui, &p, Some("01"), "Theme", Some((p.name, true)));
            ui.label(
                RichText::new("Choose a color palette. Changes apply instantly and are saved automatically.")
                    .size(11.5)
                    .color(p.muted),
            );
            ui.add_space(8.0);

            let avail = ui.available_width();
            let cols = if avail >= 900.0 {
                5
            } else if avail >= 600.0 {
                3
            } else {
                2
            };
            let card_w = ((avail - (cols - 1) as f32 * 10.0) / cols as f32).max(150.0);

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(10.0, 10.0);
                for th in ALL_THEMES {
                    let selected = self.app_settings.theme == th.id;
                    let resp = theme_swatch_card(ui, &p, th, card_w, selected);
                    if resp.clicked() && !selected {
                        self.app_settings.theme = th.id.to_string();
                        settings_changed = true;
                    }
                }
            });
        });

        ui.add_space(14.0);

        let avail = ui.available_width();
        let two_col = avail >= 820.0;
        let col_w = if two_col { (avail - 18.0) * 0.5 } else { avail };

        let render_display_card = |app: &mut Self, ui: &mut egui::Ui, changed: &mut bool| {
            let p = app.palette;
            card_frame(ui, &p, p.border, |ui| {
                section_heading(ui, &p, Some("02"), "Typography & UI Scale", None);

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Font size").size(12.5).strong().color(p.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        pill_badge(
                            ui,
                            &p,
                            &format!("{:.1} px", app.app_settings.font_size),
                            true,
                        );
                    });
                });
                if ui
                    .add(
                        egui::Slider::new(&mut app.app_settings.font_size, 10.5..=18.0)
                            .step_by(0.5)
                            .show_value(false),
                    )
                    .changed()
                {
                    *changed = true;
                }
                ui.horizontal_wrapped(|ui| {
                    for (lbl, sz) in [
                        ("Small", 11.5),
                        ("Default", 13.0),
                        ("Large", 15.0),
                        ("XL", 17.0),
                    ] {
                        let active = (app.app_settings.font_size - sz).abs() < 0.1;
                        if preset_button(ui, &p, lbl, active).clicked() {
                            app.app_settings.font_size = sz;
                            *changed = true;
                        }
                    }
                });

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("UI scale (zoom)")
                            .size(12.5)
                            .strong()
                            .color(p.text),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        pill_badge(
                            ui,
                            &p,
                            &format!("{}%", (app.app_settings.ui_scale * 100.0).round() as i32),
                            true,
                        );
                    });
                });
                if ui
                    .add(
                        egui::Slider::new(&mut app.app_settings.ui_scale, 0.85..=1.50)
                            .step_by(0.05)
                            .show_value(false),
                    )
                    .changed()
                {
                    *changed = true;
                }
                ui.horizontal_wrapped(|ui| {
                    for (lbl, sc) in [
                        ("90%", 0.90),
                        ("100%", 1.0),
                        ("115%", 1.15),
                        ("130%", 1.30),
                    ] {
                        let active = (app.app_settings.ui_scale - sc).abs() < 0.02;
                        if preset_button(ui, &p, lbl, active).clicked() {
                            app.app_settings.ui_scale = sc;
                            *changed = true;
                        }
                    }
                });

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);

                ui.label(
                    RichText::new("Layout spacing")
                        .size(12.5)
                        .strong()
                        .color(p.text),
                );
                ui.horizontal_wrapped(|ui| {
                    for (id, lbl) in [
                        ("compact", "Compact"),
                        ("comfortable", "Comfortable"),
                        ("spacious", "Spacious"),
                    ] {
                        let active = app.app_settings.density == id;
                        if preset_button(ui, &p, lbl, active).clicked() {
                            app.app_settings.density = id.to_string();
                            *changed = true;
                        }
                    }
                });
            });
        };

        let render_behavior_card = |app: &mut Self, ui: &mut egui::Ui, changed: &mut bool| {
            let p = app.palette;
            card_frame(ui, &p, p.border, |ui| {
                section_heading(ui, &p, Some("03"), "Downloads & Queue Behavior", None);

                // Custom Max Concurrent Downloads (1..=32)
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Max concurrent downloads")
                            .size(12.5)
                            .strong()
                            .color(p.text),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        pill_badge(
                            ui,
                            &p,
                            &format!("{} downloading", app.app_settings.max_concurrent),
                            true,
                        );
                    });
                });
                ui.horizontal_wrapped(|ui| {
                    for n in [1usize, 2, 3, 4, 8] {
                        let active = app.app_settings.max_concurrent == n;
                        if preset_button(ui, &p, &format!("{n}"), active).clicked() {
                            app.app_settings.max_concurrent = n;
                            *changed = true;
                        }
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new("Custom:").size(11.0).color(p.muted));
                    if number_stepper(ui, &p, &mut app.app_settings.max_concurrent, 1..=32) {
                        *changed = true;
                    }
                });
                ui.label(
                    RichText::new("Maximum active media transfers running at the same time (1–32).")
                        .size(10.5)
                        .color(p.muted),
                );

                ui.add_space(10.0);

                // Custom Max Concurrent Processing / FFmpeg (1..=16)
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Max concurrent processing (FFmpeg)")
                            .size(12.5)
                            .strong()
                            .color(p.text),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        pill_badge(
                            ui,
                            &p,
                            &format!("{} processing", app.app_settings.max_concurrent_processing),
                            true,
                        );
                    });
                });
                ui.horizontal_wrapped(|ui| {
                    for n in [1usize, 2, 3, 4] {
                        let active = app.app_settings.max_concurrent_processing == n;
                        if preset_button(ui, &p, &format!("{n}"), active).clicked() {
                            app.app_settings.max_concurrent_processing = n;
                            *changed = true;
                        }
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new("Custom:").size(11.0).color(p.muted));
                    if number_stepper(
                        ui,
                        &p,
                        &mut app.app_settings.max_concurrent_processing,
                        1..=16,
                    ) {
                        *changed = true;
                    }
                });
                ui.label(
                    RichText::new("Limits how many FFmpeg merge/convert jobs run at once before holding new queue launches (1–16).")
                        .size(10.5)
                        .color(p.muted),
                );

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);

                if wrapped_checkbox(
                    ui,
                    &mut app.app_settings.auto_switch_to_active,
                    "Switch to Active Downloads tab automatically when starting a download",
                ) {
                    *changed = true;
                }
                ui.add_space(4.0);
                if wrapped_checkbox(
                    ui,
                    &mut app.app_settings.keep_running_in_background,
                    "Finish active downloads invisibly in the background when closing the window",
                ) {
                    *changed = true;
                }
                *changed |= wrapped_checkbox(
                    ui,
                    &mut app.app_settings.notifications,
                    "Show a Windows notification when downloads finish",
                );
                if wrapped_checkbox(
                    ui,
                    &mut app.autostart,
                    "Start with Windows, so scheduled downloads and subscriptions keep working",
                ) {
                    if let Err(e) = autostart::set_enabled(app.autostart) {
                        app.toast(e);
                    }
                    app.autostart = autostart::is_enabled();
                }

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Speed limit per download").size(12.5).strong().color(p.text));
                    let limit = egui::DragValue::new(&mut app.app_settings.speed_limit_mb)
                        .range(0.0..=1000.0)
                        .speed(0.1)
                        .max_decimals(1)
                        .custom_formatter(|value, _| {
                            if value > 0.0 { format!("{value:.1} MB/s") } else { "No limit".to_string() }
                        });
                    *changed |= ui.add_sized(Vec2::new(90.0, 26.0), limit).changed();
                });
                ui.label(
                    RichText::new("Drag or click to type. Applies to downloads that start from now on.")
                        .size(10.5)
                        .color(p.muted),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Automatic retries").size(12.5).strong().color(p.text));
                    *changed |= number_stepper(ui, &p, &mut app.app_settings.auto_retries, 0..=5);
                });
                ui.label(
                    RichText::new("After connection problems and similar temporary errors, with growing pauses.")
                        .size(10.5)
                        .color(p.muted),
                );
                ui.add_space(8.0);
                if compact_secondary_button(ui, &p, "Forget what I downloaded")
                    .on_hover_text("\"Skip what I already downloaded\" starts over. Your files stay.")
                    .clicked()
                {
                    match app.state.command("/archive/clear", serde_json::json!({})) {
                        Ok(()) => app.toast("The list of downloaded items is empty again. Your files are still there."),
                        Err(e) => app.toast(e),
                    }
                }
            });
        };

        if two_col {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 18.0;
                ui.allocate_ui_with_layout(
                    Vec2::new(col_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(col_w);
                        render_display_card(self, ui, &mut settings_changed);
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(col_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(col_w);
                        render_behavior_card(self, ui, &mut settings_changed);
                    },
                );
            });
        } else {
            render_display_card(self, ui, &mut settings_changed);
            ui.add_space(14.0);
            render_behavior_card(self, ui, &mut settings_changed);
        }

        if settings_changed {
            self.mark_app_settings_dirty(ctx);
        }
    }
}
