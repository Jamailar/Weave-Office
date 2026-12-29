//! Merge into a new, unsaved tab. The source tab stays editable and
//! retains its history. The disk revision is checked both before showing
//! the choices and before creating the copy.
use super::*;
use std::sync::mpsc;
use weave_text_editor::file::{
    Format, decode,
    diff::MAX_BYTES,
    merge::{Kind, Plan, Side},
};

mod pages;

const RETRY: &str = "磁盘版本已变化或无法读取。请重新检查文件。";
const TOO_LARGE: &str = "合并时每份文本最多 4 MiB、10 万行。";
const INVALID: &str = "无法读取文本，请另存副本后对比。";
const INTRO: &str = "按上次打开或保存的内容合并。新标签沿用编辑稿的编码，不会改动原稿或磁盘文件。";

pub(super) struct Review {
    request: SaveConflict,
    format: Format,
    state: State,
}

enum State {
    Reading(mpsc::Receiver<Result<Plan, &'static str>>),
    Ready(Box<View>),
    Failed(&'static str),
}

pub(super) enum Decision {
    Stay,
    Cancel,
    Create,
}

impl Review {
    pub(super) fn start(
        ctx: &egui::Context,
        host: &Host,
        request: SaveConflict,
    ) -> Result<Self, String> {
        let DiskChange::Modified(version) = &request.change else {
            return Err(tr(RETRY).into());
        };
        let (base, local, format) = host
            .documents
            .get(&request.tab)
            .and_then(|doc| doc.editor.merge_source())
            .ok_or_else(|| tr(INVALID))?;
        if version.path() != request.path || host.path(request.tab) != Some(version.path()) {
            return Err(tr(RETRY).into());
        }
        if base.len().max(local.len()) > MAX_BYTES {
            return Err(tr(TOO_LARGE).into());
        }
        let base = base.to_owned();
        let local = local.to_owned();
        let version = version.clone();
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("weave-merge".into())
            .spawn(move || {
                let load = || {
                    let bytes = version.snapshot(MAX_BYTES).map_err(|e| {
                        if e.kind() == std::io::ErrorKind::FileTooLarge {
                            TOO_LARGE
                        } else {
                            RETRY
                        }
                    })?;
                    let (disk, _) = decode(&bytes).map_err(|_| INVALID)?;
                    if disk.contains('\0') {
                        return Err(INVALID);
                    }
                    Plan::new(base, local, disk).ok_or(TOO_LARGE)
                };
                if tx.send(load()).is_ok() {
                    ctx.request_repaint();
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            request,
            format,
            state: State::Reading(rx),
        })
    }

    fn poll(&mut self) {
        if let State::Reading(rx) = &self.state {
            self.state = match rx.try_recv() {
                Ok(Ok(plan)) => State::Ready(Box::new(View::new(plan))),
                Ok(Err(message)) => State::Failed(message),
                Err(mpsc::TryRecvError::Disconnected) => State::Failed(INVALID),
                Err(mpsc::TryRecvError::Empty) => return,
            };
        }
    }

    pub(super) fn create(
        &self,
        host: &mut Host,
        pending_save: Option<&SaveConflict>,
    ) -> Result<TabId, String> {
        let State::Ready(view) = &self.state else {
            return Err(tr(RETRY).into());
        };
        host.merge_copy(&self.request, &view.plan, self.format, pending_save)
    }

    pub(super) fn show(&mut self, ctx: &egui::Context, saving: bool) -> Decision {
        self.poll();
        let mut cancel = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
        let mut create = match &mut self.state {
            State::Ready(view) if !cancel => ctx.input_mut(|input| view.keys(input)),
            _ => false,
        };
        let height = ctx.content_rect().height();
        let compact = height < 550.0;
        let id = egui::Id::unique("weave-merge").with(self.request.tab);
        egui::Modal::new(id)
            .frame(dialog::frame(ctx))
            .show(ctx, |ui| {
                dialog::prepare(ui);
                if compact {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                    ui.spacing_mut().interact_size.y = 27.0;
                }
                ui.set_width((ctx.content_rect().width() - 82.0).clamp(260.0, 884.0));
                egui::ScrollArea::vertical()
                    .max_height((height - 136.0).max(88.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            dialog::header(ui, "合并副本");
                            let path = &self.request.path;
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            ui.add(egui::Label::new(name).truncate())
                                .on_hover_text(tabs::display_path(path));
                        });
                        dialog::body(ui, tr(INTRO));
                        if saving {
                            dialog::body(
                                ui,
                                tr("创建副本将停止本次保存或关闭操作。已保存的文件会保留。"),
                            );
                        }
                        match &mut self.state {
                            State::Reading(_) => {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(tr("正在准备合并…"));
                                });
                            }
                            State::Failed(message) => dialog::body(ui, tr(message)),
                            State::Ready(view) => view.show(ui, compact),
                        }
                    });
                let ready = matches!(&self.state, State::Ready(view)
                if !view.plan.regions().is_empty() && view.plan.unresolved() == 0);
                dialog::footer(ui, |ui| {
                    let save = ui
                        .add_enabled_ui(ready, |ui| {
                            dialog::button(ui, "创建合并副本", ButtonKind::Primary)
                        })
                        .inner;
                    let shortcut =
                        egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, Key::Enter);
                    create = ready
                        && (create || save.on_hover_text(ctx.format_shortcut(&shortcut)).clicked());
                    cancel |= dialog::button(ui, "取消", ButtonKind::Secondary).clicked();
                });
            });
        if cancel {
            Decision::Cancel
        } else if create {
            Decision::Create
        } else {
            Decision::Stay
        }
    }
}

struct View {
    plan: Plan,
    current: usize,
    conflicts: Vec<usize>,
    pages: [pages::Pages; 3],
}

impl View {
    fn new(plan: Plan) -> Self {
        let conflicts: Vec<_> = plan
            .regions()
            .iter()
            .enumerate()
            .filter(|(_, r)| r.kind == Kind::Conflict)
            .map(|(i, _)| i)
            .collect();
        let mut view = Self {
            plan,
            current: 0,
            conflicts,
            pages: Default::default(),
        };
        view.select(view.conflicts.first().copied().unwrap_or(0));
        view
    }

    fn select(&mut self, index: usize) {
        if let Some(parts) = self.plan.parts(index) {
            self.current = index;
            self.pages = pages::for_region(parts);
        }
    }

    fn conflict(&self, current: usize, backwards: bool) -> Option<usize> {
        let at = self
            .conflicts
            .partition_point(|&i| i < current || (!backwards && i == current));
        let mut candidates = self.conflicts[at..]
            .iter()
            .chain(&self.conflicts[..at])
            .copied();
        let wanted =
            |&i: &usize| self.plan.unresolved() == 0 || self.plan.regions()[i].choice().is_none();
        if backwards {
            candidates.rfind(wanted)
        } else {
            candidates.find(wanted)
        }
    }

    /// Keep input order. A fast "2, F3, 1" can arrive in a single frame.
    /// Only lay out the final location. A held number must never choose a
    /// side for a second conflict, and confirmation never writes to disk.
    fn keys(&mut self, input: &mut egui::InputState) -> bool {
        let Some(last) = self.plan.regions().len().checked_sub(1) else {
            return false;
        };
        let mut next = self.current;
        let mut create = false;
        input.events.retain(|event| {
            let egui::Event::Key {
                key,
                modifiers,
                pressed: true,
                repeat,
                ..
            } = event
            else {
                return true;
            };
            if create {
                return true;
            }
            match key {
                Key::Enter if modifiers.matches_exact(egui::Modifiers::COMMAND) => {
                    create = !repeat && self.plan.unresolved() == 0;
                }
                Key::F3 if modifiers.is_none() || *modifiers == egui::Modifiers::SHIFT => {
                    if let Some(i) = self.conflict(next, modifiers.shift) {
                        next = i;
                    }
                }
                _ if !modifiers.is_none() => return true,
                Key::Home => next = 0,
                Key::End => next = last,
                Key::ArrowLeft => next = next.saturating_sub(1),
                Key::ArrowRight => next = (next + 1).min(last),
                Key::Num1 | Key::Num2 if !repeat => {
                    let side = if *key == Key::Num1 {
                        Side::Local
                    } else {
                        Side::Disk
                    };
                    self.plan.choose(next, side);
                }
                _ => return true,
            }
            false
        });
        if next != self.current {
            self.select(next);
        }
        create
    }

    fn show(&mut self, ui: &mut egui::Ui, compact: bool) {
        let count = self.plan.regions().len();
        if count == 0 {
            dialog::body(ui, tr("没有可合并的文本修改。"));
            return;
        }
        let mut next = self.current;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.current != 0, egui::Button::new(tr("上一处")))
                .on_hover_text("←  ·  Home")
                .clicked()
            {
                next = next.saturating_sub(1);
            }
            ui.label(format!("{} / {count}", self.current + 1));
            if ui
                .add_enabled(self.current + 1 < count, egui::Button::new(tr("下一处")))
                .on_hover_text("→  ·  End")
                .clicked()
            {
                next = (next + 1).min(count - 1);
            }
            if !self.conflicts.is_empty() {
                ui.separator();
                if ui
                    .button(tr("下一处冲突"))
                    .on_hover_text("F3  ·  Shift+F3")
                    .clicked()
                    && let Some(i) = self.conflict(self.current, false)
                {
                    next = i;
                }
                let remaining = self.plan.unresolved();
                ui.label(
                    tr("冲突已处理 {done} / {total}")
                        .replace("{done}", &(self.conflicts.len() - remaining).to_string())
                        .replace("{total}", &self.conflicts.len().to_string()),
                );
            }
        });
        if next != self.current {
            self.select(next);
        }
        let region = &self.plan.regions()[self.current];
        let [base, local, disk] = self.plan.parts(self.current).unwrap();
        let available = ui.ctx().content_rect().height();
        ui.push_id(self.current, |ui| {
            if compact {
                let height = (available - 354.0).clamp(34.0, 150.0);
                let labels = ["共同原稿", "编辑中的内容", "磁盘上的内容"];
                let text = [base, local, disk];
                let lines = [&region.base, &region.local, &region.disk];
                ui.columns(3, |columns| {
                    for (i, column) in columns.iter_mut().enumerate() {
                        self.pages[i].show(column, labels[i], text[i], lines[i], height);
                    }
                });
                return;
            }
            let height = ((available - 409.0) * 0.62).clamp(60.0, 210.0);
            self.pages[0].show(
                ui,
                "共同原稿",
                base,
                &region.base,
                (height * 0.56).max(46.0),
            );
            ui.columns(2, |columns| {
                self.pages[1].show(
                    &mut columns[0],
                    "编辑中的内容",
                    local,
                    &region.local,
                    height,
                );
                self.pages[2].show(&mut columns[1], "磁盘上的内容", disk, &region.disk, height);
            });
        });
        if region.kind == Kind::Conflict {
            let choice = region.choice();
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(choice == Some(Side::Local), tr("保留编辑稿"))
                    .on_hover_text("1")
                    .clicked()
                {
                    self.plan.choose(self.current, Side::Local);
                }
                if ui
                    .selectable_label(choice == Some(Side::Disk), tr("采用磁盘稿"))
                    .on_hover_text("2")
                    .clicked()
                {
                    self.plan.choose(self.current, Side::Disk);
                }
                if choice.is_none() {
                    ui.label(tr("1 选编辑稿，2 选磁盘稿，F3 下一处冲突"));
                }
            });
        } else {
            dialog::body(
                ui,
                tr(match region.kind {
                    Kind::Local => "仅编辑稿有修改，保留编辑稿。",
                    Kind::Disk => "仅磁盘稿有修改，采用磁盘稿。",
                    _ => "两边修改相同，保留一份。",
                }),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Modifiers;

    fn key(key: Key, modifiers: Modifiers, repeat: bool) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat,
            modifiers,
        }
    }

    fn keys(view: &mut View, events: Vec<egui::Event>) -> bool {
        let mut input = egui::InputState::default();
        input.events = events;
        view.keys(&mut input)
    }

    #[test]
    fn conflict_keys_wrap_skip_resolved_and_apply_in_input_order() {
        let mut view = View::new(
            Plan::new(
                "start\n--1\nA\n--2\nB\n--3\nC\n--4\nend".into(),
                "first\n--1\nL1\n--2\nL2\n--3\nL3\n--4\nend".into(),
                "start\n--1\nD1\n--2\nD2\n--3\nD3\n--4\nlast".into(),
            )
            .unwrap(),
        );
        let press = |k| key(k, Modifiers::NONE, false);
        let back = || key(Key::F3, Modifiers::SHIFT, false);
        assert_eq!(view.conflicts, [1, 2, 3]);
        assert_eq!(view.current, 1);
        assert!(!keys(&mut view, vec![back()]));
        assert_eq!(view.current, 3);
        assert!(!keys(&mut view, vec![press(Key::Home), press(Key::Num2)]));
        assert_eq!(view.current, 0);
        assert!(!keys(&mut view, vec![press(Key::End), press(Key::Num1)]));
        assert_eq!(view.current, 4);
        assert!(!keys(
            &mut view,
            vec![
                press(Key::F3),
                press(Key::Num2),
                press(Key::F3),
                press(Key::Num1),
                press(Key::F3),
                key(Key::Num1, Modifiers::NONE, true),
                key(Key::Num2, Modifiers::ALT, false),
                key(Key::Enter, Modifiers::COMMAND, false),
            ]
        ));
        assert_eq!(view.current, 3);
        assert_eq!(view.plan.unresolved(), 1);
        assert!(!keys(
            &mut view,
            vec![
                back(),
                press(Key::Num2),
                key(Key::Enter, Modifiers::COMMAND, true)
            ]
        ));
        assert_eq!(view.current, 3);
        assert_eq!(view.plan.unresolved(), 0);
        assert!(!keys(&mut view, vec![press(Key::F3)]));
        assert_eq!(view.current, 1);
        assert!(keys(
            &mut view,
            vec![key(Key::Enter, Modifiers::COMMAND, false)]
        ));
        let (text, _) = view
            .plan
            .resolve(None, weave_text_editor::file::LineEnding::Lf)
            .unwrap();
        assert_eq!(text, "first\n--1\nD1\n--2\nL2\n--3\nD3\n--4\nlast");
    }
}
