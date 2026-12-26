use super::{section_header, CrosshairApp, MUTED_TEXT};
use crate::model::{normalize_exe_name, GameProfile};
use eframe::egui::{self, Align, Color32, CornerRadius, Layout, RichText};
use std::time::Instant;

const MAX_RECENT_EXES: usize = 8;

impl CrosshairApp {
    pub(super) fn on_focus_changed(&mut self, exe: String, is_self: bool) {
        let was_hidden = self.hidden_by_focus();
        if is_self {
            self.focused_exe = None;
        } else {
            self.recent_exes.retain(|e| !e.eq_ignore_ascii_case(&exe));
            self.recent_exes.insert(0, exe.clone());
            self.recent_exes.truncate(MAX_RECENT_EXES);
            self.focused_exe = Some(exe);
        }

        let profile_applied = match self.focused_exe.as_deref() {
            Some(exe) => self.config.apply_profile_for(exe),
            None => false,
        };
        if profile_applied {
            self.sync_inputs_from_style();
        }
        if profile_applied || was_hidden != self.hidden_by_focus() {
            self.sync_overlay(profile_applied);
        }
    }

    fn add_game(&mut self, name: &str) {
        let Some(exe) = normalize_exe_name(name) else {
            return;
        };
        if self.config.profile_for(&exe).is_some() {
            self.set_status(format!("{exe} is already listed"));
            return;
        }
        self.set_status(format!("Added {exe}"));
        self.config.game_profiles.push(GameProfile {
            exe,
            preset: self.config.active_preset.clone(),
            monitor: None,
        });
        self.new_game_exe.clear();
        self.dirty_since = Some(Instant::now());
    }

    pub(super) fn ui_games_tab(&mut self, ui: &mut egui::Ui) {
        section_header(ui, "Add a Game");
        ui.label(
            RichText::new("When a listed game gets focus, its preset and monitor load by themselves.")
                .small()
                .color(MUTED_TEXT),
        );
        ui.add_space(6.0);
        self.ui_add_game(ui);

        ui.add_space(14.0);
        section_header(ui, "My Games");
        if self.config.game_profiles.is_empty() {
            ui.label(RichText::new("No games yet. The crosshair shows everywhere.").color(MUTED_TEXT));
            return;
        }
        if ui
            .checkbox(
                &mut self.config.only_in_games,
                "Hide the crosshair when none of these games has focus",
            )
            .changed()
        {
            self.sync_overlay(false);
        }
        ui.add_space(6.0);
        self.ui_game_list(ui);
    }

    fn ui_add_game(&mut self, ui: &mut egui::Ui) {
        let mut to_add = None;
        ui.horizontal(|ui| {
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.new_game_exe)
                    .hint_text("e.g. cs2.exe")
                    .desired_width(180.0),
            );
            let submitted = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let has_name = normalize_exe_name(&self.new_game_exe).is_some();
            let add = ui.add_enabled(has_name, egui::Button::new("Add"));
            if submitted || add.clicked() {
                to_add = Some(self.new_game_exe.clone());
            }

            if ui.button("Browse...").clicked() {
                to_add = rfd::FileDialog::new()
                    .add_filter("Programs", &["exe"])
                    .pick_file()
                    .map(|path| path.to_string_lossy().into_owned());
            }

            ui.add_enabled_ui(!self.recent_exes.is_empty(), |ui| {
                ui.menu_button("Recently Focused", |ui| {
                    for exe in &self.recent_exes {
                        if ui.button(exe).clicked() {
                            to_add = Some(exe.clone());
                            ui.close_menu();
                        }
                    }
                })
                .response
                .on_hover_text("Open the game once, come back here, and pick it");
            });
        });
        if let Some(name) = to_add {
            self.add_game(&name);
        }
    }

    fn ui_game_list(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        let mut remove = None;
        for (idx, profile) in self.config.game_profiles.iter_mut().enumerate() {
            egui::Frame::new()
                .fill(Color32::from_rgb(33, 38, 49))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&profile.exe).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Remove").clicked() {
                                remove = Some(idx);
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label("Preset");
                        let presets = self
                            .config
                            .custom_presets
                            .iter()
                            .map(|p| (p.name.clone(), p.name.clone()));
                        changed |= optional_combo(ui, ("preset", idx), &mut profile.preset, presets);

                        ui.label("Monitor");
                        let monitors = self
                            .monitors
                            .iter()
                            .map(|m| (m.device_name.clone(), format!("Monitor {}", m.index)));
                        changed |=
                            optional_combo(ui, ("monitor", idx), &mut profile.monitor, monitors);
                    });
                });
            ui.add_space(4.0);
        }

        if let Some(idx) = remove {
            self.config.game_profiles.remove(idx);
            changed = true;
        }
        if changed {
            self.dirty_since = Some(Instant::now());
        }
    }
}

/// Dropdown over `(value, label)` pairs with a leading "Keep current" entry for `None`.
fn optional_combo(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    selected: &mut Option<String>,
    choices: impl Iterator<Item = (String, String)>,
) -> bool {
    let choices: Vec<_> = choices.collect();
    let text = match selected.as_ref() {
        None => "Keep current",
        Some(value) => choices
            .iter()
            .find(|(v, _)| v == value)
            .map_or("Not found", |(_, label)| label),
    };
    let mut changed = false;
    egui::ComboBox::from_id_salt(id)
        .selected_text(text)
        .width(130.0)
        .show_ui(ui, |ui| {
            changed |= ui.selectable_value(selected, None, "Keep current").changed();
            for (value, label) in &choices {
                changed |= ui
                    .selectable_value(selected, Some(value.clone()), label)
                    .changed();
            }
        });
    changed
}
