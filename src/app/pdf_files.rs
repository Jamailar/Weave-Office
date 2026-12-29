//! File picker completions run on the PDF's own tab. A callback can return
//! successfully after a cancellation or a failed read, without editing anything.
use super::{TabId, WeaveApp, egui, tr};
use crate::editor::Editor;
use pdfcraft_ui_egui::PdfCraftApp;
use std::path::PathBuf;

const IMAGE_NOTICE: &str = "原图仍可能从 PDF 中提取。请勿用替换图片隐藏敏感信息。";

impl WeaveApp {
    pub(super) fn complete_pdf_file(
        &mut self,
        tab: TabId,
        request: u64,
        paths: Option<Vec<PathBuf>>,
    ) -> Result<(), String> {
        let Some(Editor::Pdf(app)) = self.host.documents.get_mut(&tab).map(|doc| &mut doc.editor)
        else {
            return Err("文件已关闭，选择结果未应用".into());
        };
        if complete(app, request, paths)? {
            self.pdf_image_notices.insert(tab);
        }
        Ok(())
    }

    // Native pickers can block for longer than a toast's entire lifetime.
    // Show a dismissible notice in the source tab without taking focus.
    pub(super) fn show_pdf_image_notice(&mut self, ui: &mut egui::Ui) {
        let Some(tab) = self
            .host
            .workspace
            .active()
            .filter(|id| self.pdf_image_notices.contains(id))
        else {
            return;
        };
        let enabled = !self.host_dialog_open() && !self.editor_blocks_host_navigation();
        let style = crate::theme::style(ui.ctx());
        let message = tr(IMAGE_NOTICE);
        let layout = ui.painter().layout(
            message.to_owned(),
            egui::FontId::proportional(13.0),
            style.visuals.text_color(),
            (ui.available_width() - 112.0).max(80.0),
        );
        egui::Panel::bottom("pdf-image-notice")
            .exact_size(layout.size().y.max(24.0) + 8.0)
            .frame(
                egui::Frame::NONE
                    .fill(style.visuals.faint_bg_color)
                    .inner_margin(egui::Margin::symmetric(10, 4)),
            )
            .show(ui, |ui| {
                ui.set_style(style);
                ui.horizontal_centered(|ui| {
                    if ui
                        .add_enabled(enabled, egui::Button::new(tr("知道了")))
                        .clicked()
                    {
                        self.pdf_image_notices.remove(&tab);
                    }
                    ui.label(layout);
                });
            });
    }
}

fn complete(
    app: &mut PdfCraftApp,
    request: u64,
    paths: Option<Vec<PathBuf>>,
) -> Result<bool, String> {
    let before = app
        .active_ids()
        .and_then(|(_, id)| app.session.get(id).map(|doc| (id, doc.edit_generation())));
    app.hosted_file_result(request, paths)?;
    // Both page images and manually inserted images use this stable engine
    // undo label. Never infer success from a translated picker title.
    if let Some((id, generation)) = before
        && let Some(doc) = app.session.get(id)
        && generation != doc.edit_generation()
        && doc
            .undo_label()
            .is_some_and(|label| label.wording == "Replace image")
    {
        return Ok(true);
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(app: &mut PdfCraftApp) -> u64 {
        let pending = app.take_host_file_requests();
        assert_eq!(pending.len(), 1);
        pending[0].id
    }

    #[test]
    fn warning_belongs_to_the_pdf_tab_until_dismissed_or_closed() {
        use crate::{app::tests::test_app, host::Host};
        use weave_workspace::DocumentKind;

        let mut host = Host::default();
        let pdf = host.new_document(DocumentKind::Pdf).unwrap();
        let text = host.new_document(DocumentKind::PlainText).unwrap();
        let mut app = test_app(host);
        app.pdf_image_notices.insert(pdf);
        let ctx = egui::Context::default();
        let height = |app: &mut WeaveApp, time: f64| {
            let mut remaining = 0.0;
            ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400.0, 275.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    app.show_pdf_image_notice(ui);
                    remaining = ui.available_height();
                },
            )
            .drop_without_applying_deltas();
            remaining
        };
        let baseline = height(&mut app, 1.0);
        app.host.workspace.activate(pdf);
        let visible = height(&mut app, 2.0);
        assert!(visible < baseline && visible > 180.0);
        assert_eq!(height(&mut app, 92.0), visible);
        assert!(!app.host_dialog_open());
        app.host.workspace.activate(text);
        assert_eq!(height(&mut app, 93.0), baseline);
        app.host.workspace.activate(pdf);
        assert_eq!(height(&mut app, 94.0), visible);
        assert!(app.close_approved_tab(pdf, false, true));
        assert!(app.pdf_image_notices.is_empty());
    }

    #[test]
    fn only_completed_image_replacements_show_the_privacy_notice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.png");
        let image = include_bytes!("../../assets/app-icon/weave-office-256.png");
        std::fs::write(&path, image).unwrap();
        let mut app = PdfCraftApp::new();
        app.enable_hosted();
        let bytes = app.session.create_blank(300.0, 400.0, 1).unwrap();
        app.hosted_open_bytes("sample.pdf", (*bytes).clone())
            .unwrap();

        app.add_image_dialog();
        let add = request(&mut app);
        assert!(!complete(&mut app, add, Some(vec![path.clone()])).unwrap());

        app.replace_image_dialog(0, 0);
        let replace = request(&mut app);
        assert!(complete(&mut app, replace, Some(vec![path])).unwrap());

        // The last undo label is still "Replace image". A cancellation
        // and a failed read must leave the user's actual feedback intact.
        app.replace_image_dialog(0, 0);
        let cancel = request(&mut app);
        assert!(!complete(&mut app, cancel, None).unwrap());

        app.replace_image_dialog(0, 0);
        let missing = request(&mut app);
        assert!(
            !complete(
                &mut app,
                missing,
                Some(vec![dir.path().join("missing.png")]),
            )
            .unwrap()
        );
        assert!(app.toast.unwrap().0.contains("missing.png"));
    }
}
