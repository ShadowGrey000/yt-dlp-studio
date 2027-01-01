//! Shows the picture, title and qualities of a link before it is downloaded.

use super::*;

#[derive(Default)]
pub(super) struct PreviewState {
    /// Link the other fields belong to.
    url: String,
    loading: bool,
    result: Option<Result<MediaPreview, String>>,
    texture: Option<TextureHandle>,
}

impl PreviewState {
    pub(super) fn is_loading(&self) -> bool {
        self.loading
    }

    /// Stores an answer, unless the user has moved on to another link.
    pub(super) fn finish(&mut self, url: &str, result: Result<MediaPreview, String>) {
        if self.url == url {
            self.loading = false;
            self.texture = None;
            self.result = Some(result);
        }
    }
}

pub(super) fn format_bytes(bytes: u64) -> String {
    const MB: f64 = 1_048_576.0;
    const GB: f64 = MB * 1024.0;
    let bytes = bytes as f64;
    if bytes >= GB {
        format!("{:.1} GB", bytes / GB)
    } else if bytes >= 10.0 * MB {
        format!("{:.0} MB", bytes / MB)
    } else {
        format!("{:.1} MB", bytes / MB)
    }
}

impl StudioApp {
    /// Returns whether the download settings changed.
    pub(super) fn render_media_preview(&mut self, ui: &mut egui::Ui, preview: &CommandPreview) -> bool {
        let p = self.palette;
        let url = match preview.urls.as_slice() {
            [url] if !preview.invalid_fields.contains("urls") => Some(url.clone()),
            _ => None,
        };
        if url.as_deref() != Some(self.media_preview.url.as_str()) {
            self.media_preview = PreviewState { url: url.clone().unwrap_or_default(), ..Default::default() };
        }

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.add_enabled_ui(url.is_some() && !self.media_preview.loading, |ui| {
                if compact_accent_outline_button(ui, &p, "Preview").clicked() {
                    if let Some(url) = &url {
                        self.load_media_preview(url.clone());
                    }
                }
            });
            if self.media_preview.loading {
                ui.spinner();
            }
            let text = if self.media_preview.loading {
                "Reading the video's details…"
            } else {
                "See the picture, qualities and sizes before downloading. Works with one link."
            };
            ui.label(RichText::new(text).size(10.5).color(p.muted));
        });

        let media = match &self.media_preview.result {
            None => return false,
            Some(Err(message)) => {
                ui.add(egui::Label::new(RichText::new(message).size(11.0).color(p.danger)).wrap());
                return false;
            }
            Some(Ok(media)) => media.clone(),
        };
        if self.media_preview.texture.is_none() {
            self.media_preview.texture = media
                .thumbnail_bytes()
                .and_then(|bytes| image::load_from_memory(&bytes).ok())
                .map(|picture| {
                    let rgba = picture.to_rgba8();
                    let size = [rgba.width() as usize, rgba.height() as usize];
                    let pixels = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                    ui.ctx().load_texture("media_preview", pixels, egui::TextureOptions::LINEAR)
                });
        }

        let mut chosen: Option<String> = None;
        ui.add_space(6.0);
        Frame::new()
            .fill(p.surface_raised)
            .stroke(Stroke::new(1.0_f32, p.border))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    if let Some(texture) = &self.media_preview.texture {
                        ui.add(
                            egui::Image::new(texture)
                                .max_size(Vec2::new(176.0, 130.0))
                                .corner_radius(CornerRadius::same(6)),
                        );
                    }
                    ui.vertical(|ui| {
                        ui.add(egui::Label::new(RichText::new(&media.title).size(13.0).strong().color(p.text)).wrap());
                        let length = if media.live {
                            "Live now".to_string()
                        } else {
                            crate::runner::format_duration_label(media.duration)
                        };
                        let details: Vec<&str> = [media.uploader.as_deref().unwrap_or(""), &length]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect();
                        ui.label(RichText::new(details.join(" · ")).size(11.0).color(p.muted));
                        ui.add_space(4.0);

                        if self.settings.download_mode == "audio-only" {
                            if let Some(bytes) = media.audio_bytes {
                                let text = format!("Best audio: about {}", format_bytes(bytes));
                                ui.label(RichText::new(text).size(11.0).color(p.muted));
                            }
                            return;
                        }
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::splat(5.0);
                            for quality in &media.qualities {
                                let label = match quality.bytes {
                                    Some(bytes) => format!("{}p · {}", quality.resolution, format_bytes(bytes)),
                                    None => format!("{}p", quality.resolution),
                                };
                                let selected = self.settings.resolution == quality.resolution;
                                if preset_button(ui, &p, &label, selected).clicked() {
                                    chosen = Some(quality.resolution.clone());
                                }
                            }
                        });
                    });
                });
            });

        let Some(resolution) = chosen else {
            return false;
        };
        self.toast(format!("Resolution set to {resolution}p."));
        self.settings.resolution = resolution;
        self.active_preset = None;
        true
    }

    fn load_media_preview(&mut self, url: String) {
        self.media_preview = PreviewState { url: url.clone(), loading: true, ..Default::default() };
        let mut payload = self.settings.to_json_map();
        payload.insert("url".to_string(), serde_json::Value::String(url.clone()));
        let client = self.state.clone();
        let events = self.bg_tx.clone();
        thread::spawn(move || {
            let result = client.preview_media(&payload);
            let _ = events.send(BgEvent::MediaPreviewed(url, result));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::format_bytes;

    #[test]
    fn sizes_are_short() {
        assert_eq!(format_bytes(1_500_000), "1.4 MB");
        assert_eq!(format_bytes(326_069_088), "311 MB");
        assert_eq!(format_bytes(1_468_852_876), "1.4 GB");
    }
}
