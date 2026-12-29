//! Only visible tabs need text layout, drawing, accessibility nodes and hit tests.
//! The scroll extent and the position of a hidden tab follow from the fixed pitch.

use super::*;
use std::borrow::Cow;
use weave_workspace::{Tab, Workspace};

const WIDTH: f32 = 198.0;
const GAP: f32 = 2.0;
const STEP: f32 = WIDTH + GAP;
const BUTTONS: f32 = 42.0 + 28.0 + 56.0 + 3.0 * 4.0; // New, Search, Split and gaps

pub(super) fn caption<'a>(workspace: &Workspace, tab: &'a Tab) -> Cow<'a, str> {
    match workspace.name_hint(tab.id) {
        Some(hint) => Cow::Owned(format!("{} · {hint}", tab.title)),
        None => Cow::Borrowed(&tab.title),
    }
}

/// Keep the distinguishing folder visible even in a narrow pane menu.
pub(super) fn pane_caption(workspace: &Workspace, tab: &Tab) -> String {
    match workspace.name_hint(tab.id) {
        Some(hint) => format!("{hint} · {}", tab.title),
        None => tab.title.clone(),
    }
}

impl WeaveApp {
    pub(super) fn file_tabs(&mut self, ui: &mut egui::Ui) {
        let workspace = &self.host.workspace;
        let tabs = workspace.tabs();
        if tabs.is_empty() {
            ui.label(RichText::new("Weave Office").size(13.0));
            ui.add_space(12.0);
            self.tab_scroll = 0.0;
            self.tab_view_width = 0.0;
            self.reveal_tab = None;
            return;
        }
        let extent = tabs.len() as f32 * STEP - GAP;
        let width = (ui.available_width() - BUTTONS).max(1.0);
        let previous_width = std::mem::replace(&mut self.tab_view_width, width);
        if let Some(index) = self
            .reveal_tab
            .take()
            .and_then(|id| tabs.iter().position(|t| t.id == id))
        {
            let left = index as f32 * STEP;
            if left < self.tab_scroll || left + WIDTH > self.tab_scroll + width {
                self.tab_scroll = left + (WIDTH - width).min(0.0) * 0.5;
            }
        } else if width < previous_width
            && let Some(active) = workspace.active()
            && let Some(index) = tabs.iter().position(|t| t.id == active)
        {
            // Keep the current file visible when narrowing the window, but
            // don't snap back from a part of the strip the user scrolled to.
            let left = index as f32 * STEP;
            let right = left + WIDTH;
            if left >= self.tab_scroll - 1.0 && right <= self.tab_scroll + previous_width + 1.0 {
                self.tab_scroll = self.tab_scroll.max((right - width).min(left));
            }
        }
        self.tab_scroll = self.tab_scroll.clamp(0.0, (extent - width).max(0.0));
        // Also support a conventional vertical mouse wheel, only over this strip.
        let wheel = std::mem::replace(&mut ui.style_mut().always_scroll_the_only_direction, true);
        let area = egui::ScrollArea::horizontal()
            .id_salt("file-tabs")
            .max_width(width)
            .min_scrolled_width(1.0)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .animated(false)
            .horizontal_scroll_offset(self.tab_scroll)
            .show_viewport(ui, |ui, viewport| {
                let (strip, _) =
                    ui.allocate_exact_size(egui::vec2(extent, 28.0), egui::Sense::hover());
                let first = (viewport.left() / STEP).floor() as usize;
                let end = ((viewport.right() / STEP).ceil() as usize).min(tabs.len());
                for (index, tab) in tabs.iter().enumerate().take(end).skip(first) {
                    let rect = egui::Rect::from_min_size(
                        strip.min + egui::vec2(index as f32 * STEP, 0.0),
                        egui::vec2(WIDTH, 28.0),
                    );
                    tab_button(
                        ui,
                        rect,
                        tab,
                        workspace,
                        self.closed_tabs.available(),
                        &mut self.actions,
                    );
                }
            });
        ui.style_mut().always_scroll_the_only_direction = wheel;
        self.tab_scroll = area.state.clamped_offset().x;
        // The scroll bar is hidden. Holding a dragged tab near either end
        // should reveal targets beyond the visible part of the strip.
        if extent > width
            && ui.is_enabled()
            && egui::DragAndDrop::payload::<TabId>(ui.ctx()).is_some()
            && let Some(pos) = ui.input(|input| {
                input
                    .pointer
                    .interact_pos()
                    .filter(|_| input.pointer.primary_down())
            })
        {
            let speed = edge_speed(area.inner_rect, pos);
            let elapsed = ui.input(|input| input.stable_dt.min(0.05));
            let next = (self.tab_scroll + elapsed * speed).clamp(0.0, (extent - width).max(0.0));
            if next != self.tab_scroll {
                self.tab_scroll = next;
                ui.ctx().request_repaint();
            }
        }
    }
}

fn edge_speed(rect: egui::Rect, point: egui::Pos2) -> f32 {
    if !rect.expand(4.0).contains(point) || rect.width() < 4.0 {
        return 0.0;
    }
    let zone = 46.0_f32.min(rect.width() * 0.3);
    let left = (1.0 - (point.x - rect.left()) / zone).clamp(0.0, 1.0);
    let right = (1.0 - (rect.right() - point.x) / zone).clamp(0.0, 1.0);
    (right - left) * 850.0
}

#[test]
fn tab_edge_scroll_stays_in_the_strip_and_speeds_up_gradually() {
    for width in [15.0, 100.0, 800.0] {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 28.0));
        let speed = |x| edge_speed(rect, egui::pos2(x, 14.0));
        assert_eq!(speed(width * 0.5), 0.0);
        assert!(speed(0.0) < speed(3.0) && speed(3.0) < 0.0);
        assert!(speed(width) > speed(width - 3.0) && speed(width - 3.0) > 0.0);
        assert_eq!(speed(width + 8.0), 0.0);
        assert_eq!(edge_speed(rect, egui::pos2(0.0, 40.0)), 0.0);
    }
}

fn tab_button(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    tab: &Tab,
    workspace: &Workspace,
    can_reopen: bool,
    actions: &mut VecDeque<Action>,
) {
    let (id, kind, title, dirty) = (tab.id, tab.kind, tab.title.as_str(), tab.is_dirty());
    let label = caption(workspace, tab);
    let selected = workspace.active() == Some(id);
    let body = egui::Rect::from_min_max(rect.min, rect.max - egui::vec2(28.0, 0.0));
    let response = ui.interact(
        body,
        ui.scope_id().with(("file-tab", id)),
        egui::Sense::click_and_drag(),
    );
    response.widget_info(|| {
        let caption = if dirty {
            format!("{label} •")
        } else {
            label.to_string()
        };
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, caption)
    });
    let fill = if selected {
        ui.visuals().window_fill()
    } else if response.hovered() {
        ui.visuals().widgets.hovered.weak_bg_fill
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(
        rect,
        egui::CornerRadius {
            nw: 5,
            ne: 5,
            sw: 0,
            se: 0,
        },
        fill,
    );
    if !selected {
        ui.painter().vline(
            rect.right(),
            rect.y_range().shrink(6.0),
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
    }
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 17.0, rect.center().y),
        egui::vec2(20.0, 20.0),
    );
    crate::icons::document(ui.painter(), icon_rect, kind);
    let icon_response = ui.interact(
        icon_rect,
        ui.scope_id().with(("file-icon", id)),
        egui::Sense::hover(),
    );
    icon_response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Image,
            true,
            tr("{kind}图标").replace("{kind}", kind_name(kind)),
        )
    });
    // Ellipsize only once. Leave a separate spot for the dirty marker
    // so even the longest filename cannot hide an unsaved edit.
    if dirty {
        ui.painter().circle_filled(
            egui::pos2(body.right() - 7.0, body.center().y),
            3.0,
            ui.visuals().hyperlink_color,
        );
    }
    let mut width = body.width() - if dirty { 48.0 } else { 38.0 };
    if let Some(hint) = workspace.name_hint(id) {
        let color = ui.visuals().weak_text_color();
        let mut job = egui::text::LayoutJob::simple(
            format!("· {hint}"),
            egui::FontId::proportional(11.5),
            color,
            width * 0.48,
        );
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = ui.painter().layout_job(job);
        width -= galley.size().x;
        ui.painter().galley(
            egui::pos2(
                rect.left() + 32.0 + width,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            color,
        );
        width = (width - 5.0).max(1.0);
    }
    let mut job = egui::text::LayoutJob::simple(
        title.to_owned(),
        egui::FontId::proportional(13.0),
        ui.visuals().text_color(),
        width,
    );
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(
        egui::pos2(rect.left() + 32.0, rect.center().y - galley.size().y / 2.0),
        galley,
        ui.visuals().text_color(),
    );
    if response.clicked() {
        actions.push_back(Action::Activate(id));
    }
    response.dnd_set_drag_payload(id);
    // Opening the tab menu can clear focus before the comparison starts.
    // Capture the originating text widget while it is still focused.
    let focus_key = response.id.with("before-menu");
    if response.hovered() && ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Secondary))
    {
        let focus = ui.memory(|m| m.focused());
        ui.data_mut(|data| data.insert_temp(focus_key, focus));
    }
    response.context_menu(|ui| {
        let tabs = workspace.tabs();
        let Some(index) = tabs.iter().position(|item| item.id == id) else {
            return;
        };
        if ui.button(tr("关闭")).clicked() {
            actions.push_back(Action::Close(vec![id], false));
            ui.close();
        }
        if ui
            .add_enabled(tabs.len() > 1, egui::Button::new(tr("关闭其他标签")))
            .clicked()
        {
            let ids = tabs.iter().filter(|t| t.id != id).map(|t| t.id).collect();
            actions.push_back(Action::Close(ids, false));
            ui.close();
        }
        for (label, slice) in [
            (tr("关闭左侧标签"), &tabs[..index]),
            (tr("关闭右侧标签"), &tabs[index + 1..]),
        ] {
            if ui
                .add_enabled(!slice.is_empty(), egui::Button::new(label))
                .clicked()
            {
                actions.push_back(Action::Close(slice.iter().map(|t| t.id).collect(), false));
                ui.close();
            }
        }
        if ui
            .add_enabled(can_reopen, egui::Button::new(tr("重新打开关闭的标签")))
            .clicked()
        {
            actions.push_back(Action::ReopenClosed);
            ui.close();
        }
        ui.separator();
        if let Some(path) = tab.path.as_deref().filter(|p| p.to_str().is_some())
            && ui.button(tr("复制文件路径")).clicked()
        {
            ui.ctx().copy_text(display_path(path));
            ui.close();
        }
        if let Some(pair) = compare::pair_for(workspace, id) {
            let label = if selected {
                "与另一标签对比"
            } else {
                "与当前标签对比"
            };
            if ui.button(tr(label)).clicked() {
                let focus = ui
                    .data(|data| data.get_temp::<Option<egui::Id>>(focus_key))
                    .flatten();
                actions.push_back(Action::CompareTabs(pair, focus));
                ui.close();
            }
        }
        if ui.button(tr("在右侧打开")).clicked() {
            actions.push_back(Action::Split(
                crate::panes::SplitAxis::LeftRight,
                Some(id),
                None,
            ));
            ui.close();
        }
        if ui.button(tr("在下方打开")).clicked() {
            actions.push_back(Action::Split(
                crate::panes::SplitAxis::TopBottom,
                Some(id),
                None,
            ));
            ui.close();
        }
    });
    let response = response.on_hover_ui(|ui| {
        if let Some(path) = tab.path.as_deref() {
            ui.label(display_path(path));
        } else {
            ui.label(title);
        }
    });
    let close_rect =
        egui::Rect::from_min_max(egui::pos2(rect.right() - 28.0, rect.top()), rect.max);
    let close = ui.interact(
        close_rect,
        ui.scope_id().with(("file-close", id)),
        egui::Sense::click(),
    );
    close.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            ui.is_enabled(),
            tr("关闭 {title}").replace("{title}", &label),
        )
    });
    if close.hovered() {
        ui.painter().rect_filled(
            close_rect.shrink(4.0),
            3,
            ui.visuals().widgets.hovered.weak_bg_fill,
        );
    }
    crate::icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(close_rect.center(), egui::vec2(13.0, 13.0)),
        crate::icons::Icon::Close,
        ui.visuals().weak_text_color(),
    );
    let slot = response.union(close.clone());
    if slot.middle_clicked() || close.on_hover_text(tr("关闭标签")).clicked() {
        actions.push_back(Action::Close(vec![id], false));
    }
    // Include the close area when dropping, without enlarging the region
    // where a drag can start. The marker previews the exact insertion edge.
    if slot.enabled()
        && let Some(source) = slot.dnd_hover_payload::<TabId>()
        && *source != id
        && let Some(pos) = ui.input(|input| input.pointer.interact_pos())
    {
        let after = pos.x > body.center().x;
        let x = if after {
            rect.right() - 1.5
        } else {
            rect.left() + 1.5
        };
        ui.painter().vline(
            x,
            rect.y_range().shrink(2.0),
            egui::Stroke::new(2.5, ui.visuals().hyperlink_color),
        );
        if let Some(from) = slot.dnd_release_payload::<TabId>() {
            actions.push_back(Action::Reorder {
                from: *from,
                target: id,
                after,
            });
        }
    }
}

/// Show normal drive and UNC names, retaining verbatim paths for all I/O.
pub(super) fn display_path(path: &Path) -> String {
    let name = path.to_string_lossy();
    if cfg!(windows) {
        if let Some(tail) = name.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{tail}");
        }
        if let Some(tail) = name.strip_prefix(r"\\?\")
            && tail.as_bytes().get(1) == Some(&b':')
        {
            return tail.to_owned();
        }
    }
    name.into_owned()
}

/// Draw the two-line label shared by the tab finder and recovery picker.
/// Returns whether the text was clipped and needs a full-path tooltip.
pub(super) fn document_caption(
    ui: &egui::Ui,
    rect: egui::Rect,
    kind: DocumentKind,
    label: &str,
    location: &str,
    selected: bool,
    highlight: Option<std::ops::Range<usize>>,
) -> bool {
    use crate::icons;
    use egui::{FontId, Rect, vec2};
    let visuals = ui.visuals();
    icons::document(
        ui.painter(),
        Rect::from_center_size(rect.left_center() + vec2(20.0, 0.0), vec2(22.0, 22.0)),
        kind,
    );
    let color = if selected {
        visuals.selection.stroke.color
    } else {
        visuals.text_color()
    };
    let detail = if selected {
        color
    } else {
        visuals.weak_text_color()
    };
    let clip = ui.painter().with_clip_rect(rect.shrink2(vec2(8.0, 0.0)));
    let left = rect.left() + 38.0;
    let mut title = egui::text::LayoutJob::simple(
        label.to_owned(),
        FontId::proportional(14.0),
        color,
        (rect.right() - 8.0 - left).max(1.0),
    );
    title.wrap.max_rows = 1;
    title.wrap.break_anywhere = true;
    let title = clip.layout_job(title);
    let elided = title.elided;
    let top = rect.center().y - 8.5 - title.size().y * 0.5;
    clip.galley(egui::pos2(left, top), title, color);
    let font = FontId::proportional(12.0);
    let path_rect = Rect::from_min_max(
        egui::pos2(left, rect.top()),
        rect.right_bottom() - vec2(8.0, 0.0),
    );
    // In a narrow picker, keep the match in view. For file paths, show
    // the end of the path so the immediate parent remains visible.
    let (galley, x) = if let Some(span) = highlight {
        use egui::{
            Color32, TextFormat,
            text::{CCursor, LayoutJob},
        };
        let normal = TextFormat::simple(font, detail);
        let mark = TextFormat {
            background: Color32::from_rgb(255, 222, 122),
            color: Color32::from_rgb(42, 34, 8),
            ..normal.clone()
        };
        let prefix = &location[..span.start];
        let matched = &location[span.clone()];
        let mut job = LayoutJob::default();
        job.append(prefix, 0.0, normal.clone());
        job.append(matched, 0.0, mark);
        job.append(&location[span.end..], 0.0, normal);
        let galley = clip.layout_job(job);
        let at = |i| galley.pos_from_cursor(CCursor::new(i)).left();
        let start = prefix.chars().count();
        let width = path_rect.width().max(1.0);
        let mid = (at(start) + at(start + matched.chars().count())) * 0.5;
        let offset = (mid - width * 0.5)
            .min(at(start))
            .clamp(0.0, (galley.size().x - width).max(0.0));
        (galley, left - offset)
    } else {
        let galley = clip.layout_no_wrap(location.to_owned(), font, detail);
        let x = left.min(path_rect.right() - galley.size().x);
        (galley, x)
    };
    let clipped = galley.size().x > path_rect.width();
    let y = rect.center().y + 9.0 - galley.size().y * 0.5;
    clip.with_clip_rect(path_rect)
        .galley(egui::pos2(x, y), galley, detail);
    clipped || elided
}
