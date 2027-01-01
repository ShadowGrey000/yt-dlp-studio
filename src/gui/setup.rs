//! Setup & Extension tab.

use super::*;

impl StudioApp {
    /// Installed yt-dlp version with a button to update it.
    fn render_ytdlp_version(&mut self, ui: &mut egui::Ui) {
        let p = self.palette;
        let status = self.state.snapshot().ytdlp;
        ui.horizontal(|ui| {
            let (text, color) = match &status.version {
                Some(version) if status.outdated => {
                    (format!("Version {version}. It is old, so some sites may fail."), p.amber)
                }
                Some(version) => (format!("Version {version}"), p.muted),
                None => ("Version unknown".to_string(), p.muted),
            };
            ui.label(RichText::new(text).size(11.0).color(color));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(!status.updating && self.tools.has_ytdlp(), |ui| {
                    if compact_accent_outline_button(ui, &p, "Update yt-dlp").clicked() {
                        if let Err(e) = self.state.command("/ytdlp/update", serde_json::json!({})) {
                            self.toast(e);
                        }
                    }
                });
                if status.updating {
                    ui.spinner();
                }
            });
        });
        if !status.message.is_empty() {
            ui.add(egui::Label::new(RichText::new(&status.message).size(11.0).color(p.text)).wrap());
        }
        ui.add_space(6.0);
    }

    pub(super) fn render_setup_tab(&mut self, ui: &mut egui::Ui) {
        let p = self.palette;

        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.label(
                RichText::new("ONCE YOU'RE CONNECTED, YOU'RE SET.")
                    .size(10.0)
                    .strong()
                    .color(p.accent),
            );
            ui.label(
                RichText::new("Native Rust Engine & Browser Extension")
                    .size(25.0)
                    .strong()
                    .color(p.text),
            );
            ui.label(
                RichText::new("Zero browser window needed for the desktop app. One-click setup for Chrome & Edge.")
                    .size(12.0)
                    .color(p.muted),
            );
        });

        ui.add_space(14.0);

        let avail = ui.available_width();
        let gap = 18.0;
        let two_col = avail >= 840.0;
        let col_w = if two_col { (avail - gap) * 0.5 } else { avail };

        let render_col1 = |app: &mut Self, ui: &mut egui::Ui| {
            let p = app.palette;
            card_frame(ui, &p, p.border, |ui| {
                section_heading(
                    ui,
                    &p,
                    Some("01"),
                    "Detected tools & local API",
                    Some(("NATIVE RUST", true)),
                );

                ui.label(
                    RichText::new(
                        "yt-dlp Studio runs directly as a native binary with an embedded authenticated HTTP helper for the browser extension.",
                    )
                    .size(11.5)
                    .color(p.muted),
                );
                ui.add_space(10.0);

                tool_row(
                    ui,
                    &p,
                    "yt-dlp",
                    app.tools.ytdlp.as_ref().map(|t| t.display_label.as_str()),
                );
                app.render_ytdlp_version(ui);
                tool_row(
                    ui,
                    &p,
                    "FFmpeg",
                    app.tools.ffmpeg.as_ref().and_then(|x| x.to_str()),
                );
                tool_row(
                    ui,
                    &p,
                    "ffprobe",
                    app.tools.ffprobe.as_ref().and_then(|x| x.to_str()),
                );
                tool_row(
                    ui,
                    &p,
                    "Deno",
                    app.tools.deno.as_ref().and_then(|x| x.to_str()),
                );

                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    if secondary_button(ui, &p, "Refresh tools").clicked() {
                        app.tools = detect_tools(&app.state.root);
                        app.ext_status =
                            extension_reg::check_status(&app.state.root, &app.state.data_dir);
                        app.toast("Tool status refreshed.");
                    }
                    let dl_script = app.state.root.join("tools").join("download-tools.cmd");
                    if dl_script.is_file() {
                        if primary_button(ui, &p, "Download / update tools", None).clicked() {
                            match std::process::Command::new("cmd")
                                .args(["/C", "start", "", &dl_script.to_string_lossy()])
                                .spawn()
                            {
                                Ok(_) => app.toast("Opened tools\\download-tools.cmd."),
                                Err(e) => app.toast(format!("Could not launch downloader: {e}")),
                            }
                        }
                    }
                });

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);

                ui.label(
                    RichText::new("Local API Connection Key (manual extension fallback)")
                        .size(12.0)
                        .strong()
                        .color(p.text),
                );
                ui.label(
                    RichText::new(format!(
                        "Listening on http://127.0.0.1:{} · {}",
                        app.state.port,
                        truncate_middle(
                            &config::connection_file(&app.state.data_dir).to_string_lossy(),
                            56
                        )
                    ))
                    .size(10.5)
                    .color(p.muted),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let display = if app.show_token {
                        app.state.token.clone()
                    } else {
                        "*".repeat(app.state.token.len().min(32))
                    };
                    Frame::new()
                        .fill(p.input_bg)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(10, 7))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(display)
                                    .font(FontId::monospace(11.0))
                                    .color(p.text),
                            );
                        });
                    if quiet_button(ui, &p, if app.show_token { "Hide" } else { "Show" }).clicked()
                    {
                        app.show_token = !app.show_token;
                    }
                    if secondary_button(ui, &p, "Copy key").clicked() {
                        let tok = app.state.token.clone();
                        app.copy_to_clipboard(
                            &tok,
                            "Connection key copied. Paste it into the extension if needed.",
                        );
                    }
                });
            });
        };

        let render_col2 = |app: &mut Self, ui: &mut egui::Ui| {
            let p = app.palette;
            card_frame(ui, &p, p.border, |ui| {
                let connected =
                    app.ext_status.chrome_registered || app.ext_status.edge_registered;
                section_heading(
                    ui,
                    &p,
                    Some("02"),
                    "Chrome & Edge extension",
                    Some((if connected { "CONNECTED" } else { "OPTIONAL" }, connected)),
                );

                ui.label(
                    RichText::new(
                        "Connect the browser extension via Chrome/Edge Native Messaging so clicking the extension starts background downloads automatically.",
                    )
                    .size(11.5)
                    .color(p.muted),
                );
                ui.add_space(10.0);

                ui.horizontal(|ui| {
                    icons::status_dot(
                        ui,
                        4.0,
                        if app.ext_status.chrome_registered {
                            p.success
                        } else {
                            p.amber
                        },
                        app.ext_status.chrome_registered,
                    );
                    ui.label(RichText::new("Chrome:").size(11.5).color(p.muted));
                    ui.label(
                        RichText::new(if app.ext_status.chrome_registered {
                            "Connected"
                        } else {
                            "Not connected"
                        })
                        .size(11.5)
                        .strong()
                        .color(if app.ext_status.chrome_registered {
                            p.success
                        } else {
                            p.amber
                        }),
                    );
                });
                ui.horizontal(|ui| {
                    icons::status_dot(
                        ui,
                        4.0,
                        if app.ext_status.edge_registered {
                            p.success
                        } else {
                            p.amber
                        },
                        app.ext_status.edge_registered,
                    );
                    ui.label(RichText::new("Edge:").size(11.5).color(p.muted));
                    ui.label(
                        RichText::new(if app.ext_status.edge_registered {
                            "Connected"
                        } else {
                            "Not connected"
                        })
                        .size(11.5)
                        .strong()
                        .color(if app.ext_status.edge_registered {
                            p.success
                        } else {
                            p.amber
                        }),
                    );
                });

                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("Extension ID: {}", app.ext_status.extension_id))
                        .font(FontId::monospace(10.5))
                        .color(p.muted),
                );
                let host_str = app.ext_status.host_exe_path.to_string_lossy();
                ui.label(
                    RichText::new(format!(
                        "Native host: {} ({})",
                        truncate_middle(&host_str, 46),
                        if app.ext_status.host_exe_exists {
                            "ready"
                        } else {
                            "missing"
                        }
                    ))
                    .font(FontId::monospace(10.0))
                    .color(if app.ext_status.host_exe_exists {
                        p.muted
                    } else {
                        p.danger
                    }),
                )
                .on_hover_text(host_str.as_ref());

                ui.add_space(10.0);
                // One-click Add to Chrome / Add to Edge buttons
                ui.label(
                    RichText::new("Add extension to your browser")
                        .size(12.0)
                        .strong()
                        .color(p.text),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if primary_button(ui, &p, "Add to Chrome", None).clicked() {
                        match extension_reg::add_extension_to_browser(
                            &app.state.root,
                            &app.state.data_dir,
                            BrowserKind::Chrome,
                        ) {
                            Ok((ext_dir, msg)) => {
                                app.ext_status = extension_reg::check_status(
                                    &app.state.root,
                                    &app.state.data_dir,
                                );
                                let _ = arboard::Clipboard::new()
                                    .and_then(|mut cb| cb.set_text(ext_dir.to_string_lossy().into_owned()));
                                app.toast(msg);
                            }
                            Err(err) => app.toast(err),
                        }
                    }
                    if primary_button(ui, &p, "Add to Edge", None).clicked() {
                        match extension_reg::add_extension_to_browser(
                            &app.state.root,
                            &app.state.data_dir,
                            BrowserKind::Edge,
                        ) {
                            Ok((ext_dir, msg)) => {
                                app.ext_status = extension_reg::check_status(
                                    &app.state.root,
                                    &app.state.data_dir,
                                );
                                let _ = arboard::Clipboard::new()
                                    .and_then(|mut cb| cb.set_text(ext_dir.to_string_lossy().into_owned()));
                                app.toast(msg);
                            }
                            Err(err) => app.toast(err),
                        }
                    }
                    if secondary_button(ui, &p, "Open Extension Folder").clicked() {
                        match extension_reg::extract_extension_bundle(
                            &app.state.root,
                            &app.state.data_dir,
                        ) {
                            Ok(dir) => {
                                let _ = open::that(&dir);
                                app.toast(format!("Opened {}", dir.display()));
                            }
                            Err(err) => app.toast(err),
                        }
                    }
                });

                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if secondary_button(ui, &p, "Connect Native Host").clicked() {
                        match extension_reg::connect_extension(&app.state.root, &app.state.data_dir)
                        {
                            Ok(msg) => {
                                app.ext_status = extension_reg::check_status(
                                    &app.state.root,
                                    &app.state.data_dir,
                                );
                                app.toast(msg);
                            }
                            Err(err) => app.toast(err),
                        }
                    }
                    if secondary_button(ui, &p, "Disconnect").clicked() {
                        match extension_reg::disconnect_extension(&app.state.data_dir) {
                            Ok(msg) => {
                                app.ext_status = extension_reg::check_status(
                                    &app.state.root,
                                    &app.state.data_dir,
                                );
                                app.toast(msg);
                            }
                            Err(err) => app.toast(err),
                        }
                    }
                    if secondary_button(ui, &p, "Export .zip").clicked() {
                        app.export_extension_async();
                    }
                });

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(RichText::new("Quick setup:").size(12.0).strong());
                for step in [
                    "1. Click Add to Chrome or Add to Edge above (auto-extracts, connects native host, and copies the folder path).",
                    "2. In the browser tab that opens, turn on Developer mode.",
                    "3. Click Load unpacked, paste the copied folder path (Ctrl+V), and select the folder.",
                ] {
                    ui.label(RichText::new(step).size(11.0).color(p.muted));
                }
            });
        };

        if two_col {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.allocate_ui_with_layout(
                    Vec2::new(col_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(col_w);
                        render_col1(self, ui);
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(col_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(col_w);
                        render_col2(self, ui);
                    },
                );
            });
        } else {
            render_col1(self, ui);
            ui.add_space(14.0);
            render_col2(self, ui);
        }
    }
}
