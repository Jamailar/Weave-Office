//! Search open tabs (including unsaved documents) and local file history.
//! Filter in memory. Only opening an explicit recent result can read a file.

mod content;
pub(super) use content::{Snapshot, describe_location, reveal};

use super::recent::Change;
use super::*;
use crate::icons::{self, Icon};
use egui::{Align2, FontId, Modifiers, Sense, vec2};

const ROW: f32 = 45.0;

pub(super) struct Search {
    scope: Scope,
    history_off: bool,
    entries: Vec<Entry>,
    rows: Vec<usize>,
    query: String,
    highlighted: usize,
    reveal: bool,
    composing: bool,
    previous_focus: Option<egui::Id>,
    contents: content::Contents,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    Tabs,
    Recent,
    Contents,
}

#[derive(Debug, Hash)]
enum Target {
    Tab(TabId),
    File(PathBuf),
    Hit(usize, std::ops::Range<usize>),
}

struct Entry {
    target: Target,
    kind: DocumentKind,
    dirty: bool,
    pinned: bool,
    title: String,
    location: String,
    name_folded: String,
    path_folded: String,
}

impl WeaveApp {
    pub(super) fn start_tab_search(&mut self, ctx: &egui::Context) {
        if self.host.workspace.tabs().is_empty() {
            self.start_recent_search(ctx);
        } else {
            self.search_files(ctx, Scope::Tabs);
        }
    }

    pub(super) fn start_recent_search(&mut self, ctx: &egui::Context) {
        self.search_files(ctx, Scope::Recent);
    }

    fn search_files(&mut self, ctx: &egui::Context, scope: Scope) {
        if !self.blocking_dialog_open() && !self.editor_blocks_host_navigation() {
            self.new_picker = false;
            let mut search = Search::new(&self.host, ctx.memory(|m| m.focused()));
            search.load_recent(&self.settings);
            search.switch(scope);
            self.tab_search = Some(search);
            ctx.request_repaint();
        }
    }

    pub(super) fn home_history(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new(tr("最近文件")).size(16.0).strong());
        ui.add_space(10.0);
        let mut choice = Choice::Pending;
        if self.settings.history().next().is_none() {
            ui.weak(if self.settings.remember_recent {
                tr("打开或新建文件，开始办公")
            } else {
                tr("未记录最近文件")
            });
        }
        for (path, pinned) in self.settings.history() {
            let row = Entry::file(path, pinned);
            let picked = row.button(ui, false);
            if picked != Choice::Pending {
                choice = picked;
            }
        }
        match choice {
            Choice::File(path) => self.actions.push_back(Action::Open(path)),
            Choice::Edit(change) => self.change_history(change),
            _ => {}
        }
    }

    pub(super) fn tab_search_button(&mut self, ui: &mut egui::Ui) {
        let label = if ui.ctx().os().is_mac() {
            tr("搜索标签 (⇧⌘O)")
        } else {
            tr("搜索标签 (Ctrl+Shift+O)")
        };
        if icons::icon_button(ui, Icon::Search, label, 28.0).clicked() {
            self.start_tab_search(ui.ctx());
        }
    }

    pub(super) fn show_tab_search(&mut self, ctx: &egui::Context) -> bool {
        let Some(mut search) = self.tab_search.take() else {
            return false;
        };
        // Close/quit and file errors have priority. Navigation always uses
        // the host action, including split panes and draft validation.
        if self.blocking_dialog_open() || self.editor_blocks_host_navigation() {
            search.restore_focus(ctx);
            return false;
        }
        match search.show(ctx, &self.host) {
            Choice::Open(id) if self.host.workspace.tab(id).is_some() => {
                self.actions.push_front(Action::Activate(id));
            }
            Choice::File(path) => self.actions.push_front(Action::Open(path)),
            Choice::Hit(index) => {
                if let Some(row) = search.contents.rows.get(index)
                    && self.host.workspace.tab(row.tab).is_some()
                {
                    self.actions
                        .push_front(Action::RevealMatch(row.tab, Box::new(row.hit.clone())));
                    self.actions.push_front(Action::Activate(row.tab));
                }
            }
            Choice::Edit(change) => {
                self.change_history(change);
                if self.error.is_none() {
                    search.load_recent(&self.settings);
                    self.tab_search = Some(search);
                    ctx.request_repaint();
                    return true;
                }
            }
            Choice::Pending => {
                self.tab_search = Some(search);
                return true;
            }
            _ => {}
        }
        search.restore_focus(ctx);
        // The modal layer still owns this pass. Restore the original focus
        // once more after the editor can accept it (also covers Escape).
        self.dialog_focus = self.mounted.map(|tab| (tab, search.previous_focus));
        ctx.request_repaint();
        true
    }
}

#[derive(Debug, PartialEq)]
enum Choice {
    Open(TabId),
    File(PathBuf),
    Hit(usize),
    Edit(Change),
    Pending,
    Cancel,
}

impl Search {
    fn new(host: &Host, previous_focus: Option<egui::Id>) -> Self {
        let workspace = &host.workspace;
        let entries: Vec<_> = workspace
            .tabs()
            .iter()
            .map(|t| {
                let location = t
                    .path
                    .as_deref()
                    .or_else(|| host.origin(t.id))
                    .and_then(Path::parent)
                    .map(tabs::display_path)
                    .unwrap_or_else(|| kind_name(t.kind).to_owned());
                Entry {
                    target: Target::Tab(t.id),
                    kind: t.kind,
                    dirty: t.is_dirty(),
                    pinned: false,
                    title: t.title.clone(),
                    name_folded: t.title.to_lowercase(),
                    path_folded: location.to_lowercase(),
                    location,
                }
            })
            .collect();
        let highlighted = entries
            .iter()
            .position(|e| matches!(e.target,Target::Tab(id) if Some(id)==workspace.active()))
            .unwrap_or(0);
        Self {
            scope: Scope::Tabs,
            history_off: false,
            rows: (0..entries.len()).collect(),
            entries,
            query: String::new(),
            highlighted,
            reveal: true,
            composing: false,
            previous_focus,
            contents: content::Contents::default(),
        }
    }

    fn load_recent(&mut self, settings: &Settings) {
        self.entries
            .retain(|entry| matches!(entry.target, Target::Tab(_)));
        self.entries.extend(
            settings
                .history()
                .map(|(path, pinned)| Entry::file(path, pinned)),
        );
        self.history_off = !settings.remember_recent;
        if self.scope == Scope::Recent {
            let old = self.highlighted;
            self.filter();
            self.highlighted = old.min(self.rows.len().saturating_sub(1));
        }
    }

    fn switch(&mut self, scope: Scope) {
        if self.scope != scope {
            self.scope = scope;
            self.filter();
        }
    }

    fn restore_focus(&self, ctx: &egui::Context) {
        ctx.memory_mut(|m| {
            if let Some(id) = self.previous_focus {
                m.request_focus(id);
            } else {
                m.stop_text_input();
            }
        });
    }

    fn filter(&mut self) {
        self.contents
            .reset(self.scope == Scope::Contents && !self.query.is_empty());
        self.rows.clear();
        self.highlighted = 0;
        self.reveal = true;
        if self.scope == Scope::Contents {
            return;
        }
        let folded = self.query.to_lowercase();
        let words: Vec<_> = folded.split_whitespace().collect();
        for (i, entry) in self.entries.iter().enumerate() {
            if self.scope != entry.scope() {
                continue;
            }
            if words
                .iter()
                .all(|word| entry.name_folded.contains(word) || entry.path_folded.contains(word))
            {
                self.rows.push(i);
            }
        }
        // A term matching the filename is more useful than the same term
        // in a shared parent folder. Ties stay in tab order.
        self.rows.sort_by_key(|&i| {
            words
                .iter()
                .filter(|word| !self.entries[i].name_folded.contains(**word))
                .count()
        });
    }

    fn entry(&self, index: usize) -> &Entry {
        if self.scope == Scope::Contents {
            &self.contents.rows[index].entry
        } else {
            &self.entries[self.rows[index]]
        }
    }

    fn keys(&mut self, input: &mut egui::InputState) -> (bool, bool, bool, bool) {
        let mut ime = self.composing;
        for e in &input.events {
            if let egui::Event::Ime(event) = e {
                self.composing =
                    matches!(event, egui::ImeEvent::Preedit{text,..} if !text.is_empty());
                ime |= self.composing || matches!(event, egui::ImeEvent::Commit(_));
            }
        }
        if ime {
            return (false, false, false, false);
        }
        let backwards = input.consume_key(Modifiers::SHIFT, Key::Tab);
        if backwards || input.consume_key(Modifiers::NONE, Key::Tab) {
            self.switch(match (self.scope, backwards) {
                (Scope::Tabs, false) | (Scope::Contents, true) => Scope::Recent,
                (Scope::Recent, false) | (Scope::Tabs, true) => Scope::Contents,
                (Scope::Contents, false) | (Scope::Recent, true) => Scope::Tabs,
            });
        }
        (
            input.consume_key(Modifiers::NONE, Key::ArrowUp),
            input.consume_key(Modifiers::NONE, Key::ArrowDown),
            input.consume_key(Modifiers::NONE, Key::Enter),
            input.consume_key(Modifiers::NONE, Key::Escape),
        )
    }

    fn field(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.add_space(5.0);
            let (icon, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            icons::paint(
                ui.painter(),
                icon,
                Icon::Search,
                ui.visuals().weak_text_color(),
            );
            let width = (ui.available_width() - 38.0).max(1.0);
            // This modal owns typing even after a scope click or a navigation
            // key. Establish focus before the field consumes this pass's text.
            let id = ui.scope_id().with("file-search-input");
            ui.memory_mut(|memory| memory.request_focus(id));
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .id(id)
                    .lock_focus(true)
                    .hint_text(match self.scope {
                        Scope::Tabs => tr("搜索已打开的文件名或目录…"),
                        Scope::Recent => tr("搜索最近的文件名或目录…"),
                        Scope::Contents => tr("搜索所有打开的文档内容…"),
                    })
                    .font(FontId::proportional(15.0))
                    .frame(egui::Frame::NONE)
                    .margin(vec2(2.0, 7.0))
                    .desired_width(width),
            );
            let clear = !self.query.is_empty()
                && icons::icon_button(ui, Icon::Close, tr("清除搜索"), 28.0).clicked();
            if clear {
                self.query.clear();
            }
            if !field.has_focus() || clear {
                field.request_focus();
            }
            if field.changed() || clear {
                self.filter();
            }
        });
        ui.separator();
    }

    fn show(&mut self, ctx: &egui::Context, host: &Host) -> Choice {
        let id = egui::Id::unique("weave-search-open-tabs");
        let (up, down, enter, cancel) = ctx.input_mut(|input| self.keys(input));
        if cancel {
            return Choice::Cancel;
        }
        let width = (ctx.content_rect().width() - 40.0).clamp(1.0, 560.0);
        let max_height = (ctx.content_rect().height() - 204.0).clamp(ROW, ROW * 8.0);
        let mut choice = Choice::Pending;
        let modal = egui::Modal::new(id)
            .area(
                egui::Modal::default_area(id)
                    .anchor(Align2::CENTER_TOP, vec2(0.0, 56.0))
                    .default_width(width),
            )
            .backdrop_color(Color32::from_black_alpha(45))
            .frame(
                egui::Frame::popup(&ctx.global_style())
                    .inner_margin(egui::Margin::same(8))
                    .corner_radius(9),
            )
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.horizontal_wrapped(|ui| {
                    for (scope, label) in [
                        (Scope::Tabs, tr("已打开的标签")),
                        (Scope::Recent, tr("最近文件")),
                        (Scope::Contents, tr("正文")),
                    ] {
                        if ui
                            .selectable_label(self.scope == scope, label)
                            .on_hover_text("Tab")
                            .clicked()
                        {
                            self.switch(scope);
                        }
                    }
                });
                self.field(ui);
                let content = self.scope == Scope::Contents;
                let count = if content {
                    ui.horizontal_wrapped(|ui| {
                        let case = ui.checkbox(&mut self.contents.match_case, tr("区分大小写"));
                        let word = ui.checkbox(&mut self.contents.whole_word, tr("全词匹配"));
                        if case.changed() || word.changed() {
                            self.filter();
                        }
                    });
                    if !self.composing {
                        if enter {
                            self.contents.submit();
                        }
                        self.contents.tick(ctx, host, &self.query);
                    }
                    self.contents.status(ui);
                    self.contents.rows.len()
                } else {
                    self.rows.len()
                };
                let enter = if content {
                    !self.composing && self.contents.take_submit()
                } else {
                    enter
                };
                if count == 0 {
                    if content && self.contents.busy() {
                        return;
                    }
                    ui.weak(match self.scope {
                        Scope::Tabs => tr("没有匹配的标签"),
                        Scope::Recent if self.history_off && self.query.is_empty() => {
                            tr("未记录最近文件")
                        }
                        Scope::Recent => tr("没有匹配的文件"),
                        Scope::Contents if self.query.is_empty() => {
                            tr("输入要查找的文字。只搜索打开的文档，包含未保存的修改。")
                        }
                        Scope::Contents => tr("没有匹配的内容"),
                    });
                    return;
                }
                if up || down {
                    self.highlighted = (self.highlighted + if up { count - 1 } else { 1 }) % count;
                    self.reveal = true;
                }
                if enter {
                    choice = self.entry(self.highlighted).open();
                }
                let max_height = if content {
                    (max_height - 76.0).max(ROW)
                } else {
                    max_height
                };
                let mut list = egui::ScrollArea::vertical()
                    .max_height(max_height)
                    .animated(false);
                if std::mem::take(&mut self.reveal) {
                    let center = (self.highlighted as f32 + 0.5) * ROW;
                    let bottom = (count as f32 * ROW - max_height).max(0.0);
                    list =
                        list.vertical_scroll_offset((center - max_height * 0.5).clamp(0.0, bottom));
                }
                ui.spacing_mut().item_spacing.y = 0.0;
                list.show_rows(ui, ROW, count, |ui, visible| {
                    for row in visible {
                        let entry = self.entry(row);
                        let picked = entry.button(ui, row == self.highlighted);
                        if picked != Choice::Pending {
                            choice = picked;
                        }
                    }
                });
                ui.add_space(5.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(match self.scope {
                            Scope::Tabs => tr("↑ ↓ 选择    Enter 切换    Esc 取消"),
                            Scope::Recent => tr("↑ ↓ 选择    Enter 打开    Esc 取消"),
                            Scope::Contents => tr("↑ ↓ 选择    Enter 定位    Esc 取消"),
                        })
                        .small()
                        .weak(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{} / {count}", self.highlighted + 1))
                                .small()
                                .weak(),
                        );
                    });
                });
            });
        if modal.backdrop_response.clicked() {
            Choice::Cancel
        } else {
            choice
        }
    }
}

impl Entry {
    fn file(path: &Path, pinned: bool) -> Self {
        let title = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        let location = path.parent().map(tabs::display_path).unwrap_or_default();
        Self {
            target: Target::File(path.to_owned()),
            kind: DocumentKind::from_path(path).unwrap_or(DocumentKind::PlainText),
            pinned,
            dirty: false,
            name_folded: title.to_lowercase(),
            path_folded: location.to_lowercase(),
            title,
            location,
        }
    }

    fn scope(&self) -> Scope {
        match self.target {
            Target::File(_) => Scope::Recent,
            Target::Tab(_) => Scope::Tabs,
            Target::Hit(..) => Scope::Contents,
        }
    }

    fn open(&self) -> Choice {
        match &self.target {
            Target::Tab(id) => Choice::Open(*id),
            Target::File(path) => Choice::File(path.clone()),
            Target::Hit(index, _) => Choice::Hit(*index),
        }
    }

    fn button(&self, ui: &mut egui::Ui, selected: bool) -> Choice {
        let (mut rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
        let id = ui.scope_id().with(&self.target);
        if let Target::File(path) = &self.target {
            let right = rect.right_center();
            rect.max.x = (rect.right() - 68.0).max(rect.left());
            let control = |offset, icon: Icon, text: &str, on: bool| {
                let bounds =
                    egui::Rect::from_center_size(right - vec2(offset, 0.0), vec2(30.0, 30.0));
                let response = ui.interact(bounds, id.with(icon as u8), Sense::click());
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Button,
                        ui.is_enabled(),
                        format!("{text}  {}", self.title),
                    )
                });
                let colors = ui.visuals();
                let hovered = response.hovered() || response.has_focus();
                let ink = if on {
                    ui.painter()
                        .rect_filled(bounds, 5, colors.selection.bg_fill);
                    colors.selection.stroke.color
                } else if hovered {
                    ui.painter()
                        .rect_filled(bounds, 5, colors.widgets.hovered.weak_bg_fill);
                    colors.widgets.hovered.fg_stroke.color
                } else {
                    colors.weak_text_color()
                };
                icons::paint(ui.painter(), bounds.shrink(6.0), icon, ink);
                response.on_hover_text(text).clicked()
            };
            let pin = if self.pinned {
                tr("取消固定")
            } else {
                tr("固定到列表顶部")
            };
            if control(50.0, Icon::Pin, pin, self.pinned) {
                return Choice::Edit(if self.pinned {
                    Change::Unpin(path.clone())
                } else {
                    Change::Pin(path.clone())
                });
            }
            if control(16.0, Icon::Close, tr("从列表移除"), false) {
                return Choice::Edit(Change::Remove(path.clone()));
            }
        }
        let response = ui.interact(rect, id, Sense::click());
        let label = if self.dirty {
            format!("• {}", self.title)
        } else {
            self.title.clone()
        };
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::Role::Button,
                true,
                selected,
                format!("{label}  {}", self.location),
            )
        });
        let visuals = ui.visuals();
        if selected || response.hovered() || response.has_focus() {
            let fill = if selected {
                visuals.selection.bg_fill
            } else {
                visuals.widgets.hovered.weak_bg_fill
            };
            ui.painter().rect_filled(rect.shrink(1.0), 5, fill);
        }
        let highlight = match &self.target {
            Target::Hit(_, span) => Some(span.clone()),
            _ => None,
        };
        let response = if tabs::document_caption(
            ui,
            rect,
            self.kind,
            &label,
            &self.location,
            selected,
            highlight,
        ) {
            response.on_hover_ui(|ui| {
                ui.label(&self.title);
                ui.weak(&self.location);
            })
        } else {
            response
        };
        if response.clicked() {
            self.open()
        } else {
            Choice::Pending
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Host {
        let mut host = Host::default();
        let w = &mut host.workspace;
        for (path, title) in [
            ("north/4", "收支.csv"),
            ("south/3", "收支.csv"),
            ("south", "North.txt"),
        ] {
            w.add(
                DocumentKind::PlainText,
                title,
                Some(Path::new(path).join(title)),
            )
            .unwrap();
        }
        w.add(DocumentKind::Markdown, "Draft", None).unwrap();
        host
    }

    #[test]
    fn recovered_copies_are_searchable_by_their_original_folder_without_setting_a_save_target() {
        let mut host = Host::default();
        let dir = tempfile::tempdir().unwrap();
        let draft = dir.path().join("1.txt");
        std::fs::write(&draft, b"unsaved").unwrap();
        let id = host
            .restore(
                DocumentKind::PlainText,
                "report.txt",
                &draft,
                Some(Path::new("customers/east/report.txt")),
            )
            .unwrap();
        let mut search = Search::new(&host, None);
        search.query = "east report".into();
        search.filter();
        assert_eq!(search.rows, vec![0]);
        assert!(search.entries[0].dirty);
        assert!(host.path(id).is_none());
    }

    #[test]
    fn match_file_and_parent_in_either_order_and_prefer_a_filename() {
        let host = names();
        let mut search = Search::new(&host, None);
        assert_eq!(search.highlighted, 3);
        for (q, expected) in [
            ("收支", vec![0, 1]),
            ("sOUTH  收支 ", vec![1]),
            ("收支 South", vec![1]),
            ("north", vec![2, 0]),
            ("DRAFT", vec![3]),
            ("draft not here", vec![]),
            ("  ", vec![0, 1, 2, 3]),
        ] {
            search.query = q.to_owned();
            search.filter();
            assert_eq!(search.rows, expected, "{q}");
        }
    }

    fn show(search: &mut Search, ctx: &egui::Context, events: Vec<egui::Event>) -> Choice {
        let input = egui::RawInput {
            events,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(1280.0, 800.0),
            )),
            focused: true,
            ..Default::default()
        };
        let mut result = Choice::Pending;
        ctx.run_ui(input, |ui| {
            let choice = search.show(ui.ctx(), &Host::default());
            if choice != Choice::Pending {
                result = choice;
            }
        })
        .textures_delta
        .clear();
        result
    }

    fn press(key: Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn keyboard_wrap_filter_empty_and_cancel() {
        let host = names();
        let ctx = egui::Context::default();
        let mut search = Search::new(&host, None);
        assert_eq!(show(&mut search, &ctx, vec![]), Choice::Pending);
        show(&mut search, &ctx, vec![press(Key::ArrowDown)]);
        assert_eq!(search.highlighted, 0);
        show(&mut search, &ctx, vec![press(Key::ArrowUp)]);
        assert_eq!(search.highlighted, 3);
        show(&mut search, &ctx, vec![egui::Event::Text("支".to_owned())]);
        assert_eq!(search.rows, vec![0, 1]);
        show(&mut search, &ctx, vec![press(Key::ArrowDown)]);
        let id = host.workspace.tabs()[1].id;
        assert_eq!(
            show(&mut search, &ctx, vec![press(Key::Enter)]),
            Choice::Open(id)
        );
        show(&mut search, &ctx, vec![egui::Event::Text("x".to_owned())]);
        assert!(search.rows.is_empty());
        assert_eq!(
            show(&mut search, &ctx, vec![press(Key::Enter)]),
            Choice::Pending
        );
        assert_eq!(
            show(&mut search, &ctx, vec![press(Key::Escape)]),
            Choice::Cancel
        );
    }

    #[test]
    fn committing_ime_text_never_opens_a_tab_in_the_same_frame() {
        let host = names();
        let ctx = egui::Context::default();
        let mut search = Search::new(&host, None);
        show(&mut search, &ctx, vec![]);
        let preedit = egui::Event::Ime(egui::ImeEvent::Preedit {
            text: "shou".into(),
            active_range_chars: None,
        });
        assert_eq!(show(&mut search, &ctx, vec![preedit]), Choice::Pending);
        let commit = egui::Event::Ime(egui::ImeEvent::Commit("收".into()));
        assert_eq!(
            show(&mut search, &ctx, vec![commit, press(Key::Enter)]),
            Choice::Pending
        );
        assert_eq!(search.rows, vec![0, 1]);
        assert_eq!(
            show(&mut search, &ctx, vec![press(Key::Enter)]),
            Choice::Open(host.workspace.tabs()[0].id)
        );
    }

    #[test]
    fn recent_search_preserves_the_query_and_opens_only_the_chosen_path() {
        let host = names();
        let ctx = egui::Context::default();
        let settings = Settings {
            recent: vec![
                "north/收支.csv".into(),
                "south/收支.csv".into(),
                "memo.md".into(),
            ],
            pinned: vec!["south/收支.csv".into()],
            ..Default::default()
        };
        let mut search = Search::new(&host, None);
        search.load_recent(&settings);
        show(&mut search, &ctx, vec![]);
        show(&mut search, &ctx, vec![egui::Event::Text("收支".into())]);
        assert_eq!(search.rows, [0, 1]);
        show(&mut search, &ctx, vec![press(Key::Tab)]);
        assert_eq!(search.scope, Scope::Recent);
        assert_eq!(search.query, "收支");
        assert_eq!(search.rows.len(), 2);
        assert!(search.entries[search.rows[0]].pinned);
        assert_eq!(
            show(&mut search, &ctx, vec![press(Key::Enter)]),
            Choice::File("south/收支.csv".into())
        );
        show(&mut search, &ctx, vec![egui::Event::Text(" north".into())]);
        assert_eq!(search.rows.len(), 1);
        assert_eq!(
            show(&mut search, &ctx, vec![press(Key::Enter)]),
            Choice::File("north/收支.csv".into())
        );
    }

    #[test]
    fn search_from_the_start_page_uses_recent_files_and_respects_modals() {
        let mut app = crate::app::tests::test_app(Host::default());
        let ctx = egui::Context::default();
        app.remember("one.txt".into());
        app.start_tab_search(&ctx);
        let search = app.tab_search.take().unwrap();
        assert_eq!(search.scope, Scope::Recent);
        assert_eq!(search.rows.len(), 1);
        assert!(app.host.documents.is_empty());
        app.preferences = true;
        app.start_recent_search(&ctx);
        assert!(app.tab_search.is_none());
        assert!(matches!(
            commands::classify("file.show_recent", &json!({"index":0})),
            HostRequest::Unsupported { .. }
        ));
    }
}
