//! The user's own presets, below the built-in quick picks.

use super::*;

impl StudioApp {
    /// Returns whether the download settings changed.
    pub(super) fn render_user_presets(&mut self, ui: &mut egui::Ui) -> bool {
        let p = self.palette;
        let mut apply: Option<UserPreset> = None;
        let mut delete: Option<String> = None;

        ui.label(RichText::new("Your presets").size(10.5).color(p.muted));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for preset in &self.user_presets {
                let button = preset_button(ui, &p, &preset.name, false)
                    .on_hover_text("Click to use it. Right-click to delete it.");
                if button.clicked() {
                    apply = Some(preset.clone());
                }
                button.context_menu(|ui| {
                    if ui.button(format!("Delete \"{}\"", preset.name)).clicked() {
                        delete = Some(preset.name.clone());
                        ui.close_menu();
                    }
                });
            }
        });
        ui.horizontal(|ui| {
            ui.allocate_ui(Vec2::new(200.0, 30.0), |ui| {
                styled_text_input(ui, &p, &mut self.new_preset_name, "Name for a new preset", false);
            });
            let named = !self.new_preset_name.trim().is_empty();
            ui.add_enabled_ui(named, |ui| {
                if compact_secondary_button(ui, &p, "Save current settings").clicked() {
                    let name = self.new_preset_name.trim().to_string();
                    let body = serde_json::json!({"name": name, "settings": self.settings.to_json_map()});
                    if self.change_presets("/presets/save", body) {
                        self.new_preset_name.clear();
                        self.toast(format!("Saved \"{name}\"."));
                    }
                }
            });
        });

        if let Some(name) = delete {
            if self.change_presets("/presets/delete", serde_json::json!({"name": name})) {
                self.toast(format!("Deleted \"{name}\"."));
            }
        }
        let Some(preset) = apply else {
            return false;
        };
        // These belong to the current link rather than to the preset.
        let mut settings = DownloadSettings::from_json_map(&preset.settings);
        settings.clip_start = std::mem::take(&mut self.settings.clip_start);
        settings.clip_end = std::mem::take(&mut self.settings.clip_end);
        settings.playlist_items = std::mem::take(&mut self.settings.playlist_items);
        self.settings = settings;
        self.active_preset = None;
        self.toast(format!("Applied \"{}\".", preset.name));
        true
    }

    fn change_presets(&mut self, path: &str, body: serde_json::Value) -> bool {
        match self.state.command(path, body) {
            Ok(()) => {
                self.user_presets = presets::load(&self.state.data_dir);
                true
            }
            Err(e) => {
                self.toast(e);
                false
            }
        }
    }
}
