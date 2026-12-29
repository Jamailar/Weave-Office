//! Shared appearance, history and language controls.
use super::*;

impl WeaveApp {
    pub(super) fn show_preferences(&mut self, ctx: &egui::Context) {
        let mut open = self.preferences;
        let mut language = self.settings.language;
        let bounds = ctx.content_rect();
        let width = (bounds.width() - 64.0).clamp(230.0, 420.0);
        egui::Window::new(tr("设置"))
            .frame(crate::theme::surface_frame(ctx))
            .id(egui::Id::unique("weave-settings"))
            .open(&mut open)
            .collapsible(false)
            .auto_sized()
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_style(crate::theme::style(ctx));
                ui.set_width(width);
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut self.preferences_pane,
                        SettingsPane::General,
                        tr("常规"),
                    );
                    ui.selectable_value(
                        &mut self.preferences_pane,
                        SettingsPane::Language,
                        tr("语言"),
                    );
                });
                ui.separator();
                let pane = self.preferences_pane;
                egui::ScrollArea::vertical()
                    .id_salt(if pane == SettingsPane::Language {
                        "language"
                    } else {
                        "general"
                    })
                    .min_scrolled_height((bounds.height() - 128.0).clamp(75.0, 235.0))
                    .max_height((bounds.height() - 128.0).max(75.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 8.0;
                        match pane {
                            SettingsPane::General => {
                                self.appearance_controls(ui);
                                ui.separator();
                                self.history_preferences(ui);
                            }
                            SettingsPane::Language => self.language_controls(ui, &mut language),
                        }
                    });
            });
        self.preferences = open;
        if language != self.settings.language {
            self.apply_interface_language(ctx, language);
        }
    }

    fn appearance_controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("外观"));
            for (value, label, request) in [
                ("light", "浅色", ThemeRequest::Light),
                ("dark", "深色", ThemeRequest::Dark),
                ("system", "跟随系统", ThemeRequest::System),
            ] {
                if ui
                    .selectable_label(self.settings.theme == value, tr(label))
                    .clicked()
                {
                    self.apply_theme(ui.ctx(), request);
                }
            }
        });
        ui.label(tr("界面缩放"));
        let mut percent = self.settings.scale * 100.0;
        ui.horizontal_wrapped(|ui| {
            let changed = ui
                .scope(|ui| {
                    let rail = crate::theme::scale_rail(ui.visuals().dark_mode);
                    ui.visuals_mut().widgets.inactive.bg_fill = rail;
                    ui.spacing_mut().slider_width =
                        (ui.available_width() - 182.0).clamp(85.0, 235.0);
                    ui.add(
                        egui::Slider::new(&mut percent, 75.0..=200.0)
                            .clamping(egui::SliderClamping::Edits)
                            .step_by(1.0)
                            .show_value(false)
                            .trailing_fill(true),
                    )
                    .on_hover_text(tr("界面缩放"))
                    .changed()
                })
                .inner;
            let input = ui.add(
                egui::DragValue::new(&mut percent)
                    .range(75.0..=200.0)
                    .update_while_editing(false)
                    .fixed_decimals(0)
                    .suffix("%"),
            );
            let reset = ui.add_enabled(
                self.settings.scale != 1.0,
                egui::Button::new(tr("还原默认缩放")),
            );
            if reset.clicked() {
                percent = 100.0;
            }
            if changed || input.changed() || reset.clicked() {
                self.settings.scale = percent / 100.0;
                ui.ctx().set_zoom_factor(self.settings.scale);
            }
        });
    }

    fn language_controls(&self, ui: &mut egui::Ui, language: &mut UiLanguage) {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("界面语言"));
            egui::ComboBox::from_id_salt("weave-interface-language")
                .selected_text(language.name())
                .show_ui(ui, |ui| {
                    for value in UiLanguage::ALL {
                        ui.selectable_value(language, value, value.name());
                    }
                });
        });
        ui.label(
            RichText::new(tr("应用于所有文档窗口，不改变文档校对语言。"))
                .small()
                .weak(),
        );
        if let Some(status) = self
            .host
            .active()
            .and_then(|doc| doc.editor.proofing_status())
        {
            ui.add_space(8.0);
            ui.label(tr("校对语言"));
            ui.label(RichText::new(status).small().weak());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::test_app;

    #[test]
    fn merely_showing_preferences_does_not_round_custom_scale() {
        let mut app = test_app(Host::default());
        let ctx = egui::Context::default();
        app.preferences = true;
        for value in [1.27, 0.81, 1.925, 2.0] {
            app.settings.scale = value;
            for _ in 0..3 {
                let input = egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400.0, 275.0),
                    )),
                    ..Default::default()
                };
                ctx.run_ui(input, |ui| app.show_preferences(ui.ctx()))
                    .textures_delta
                    .clear();
                assert_eq!(app.settings.scale, value);
            }
        }
    }
}
