use super::selection::{self, Choice};
use super::{FileDialogMode, FileDialogOptions, FileDialogResult};
use crate::dialog::{self, ButtonKind};
use crate::icons::{self, Icon};
use crate::language::tr;
use eframe::egui::{
    self,
    text::{CCursor, CCursorRange},
};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

const MAX_ITEMS: usize = 16_384;

struct Item {
    name: String,
    directory: bool,
}

#[derive(Default)]
struct Listing {
    items: Vec<Item>,
    incomplete: bool,
}

impl Listing {
    fn read(
        dir: &Path,
        hidden: bool,
        folders_only: bool,
        extensions: &[String],
    ) -> std::io::Result<Self> {
        let mut listing = Self::default();
        for (i, entry) in dir.read_dir()?.enumerate() {
            if i == MAX_ITEMS {
                listing.incomplete = true;
                break;
            }
            let Ok(entry) = entry else {
                listing.incomplete = true;
                continue;
            };
            let Ok(name) = entry.file_name().into_string() else {
                listing.incomplete = true;
                continue;
            };
            if !hidden && name.starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                listing.incomplete = true;
                continue;
            };
            let directory = kind.is_dir() || kind.is_symlink() && entry.path().is_dir();
            if directory
                || !folders_only
                    && (kind.is_file() || kind.is_symlink())
                    && selection::supported(Path::new(&name), extensions)
            {
                listing.items.push(Item { name, directory });
            }
        }
        listing
            .items
            .sort_by_cached_key(|item| (!item.directory, item.name.to_lowercase()));
        Ok(listing)
    }
}

pub(in crate::file_dialog) struct Browser {
    mode: FileDialogMode,
    extensions: Vec<String>,
    dir: PathBuf,
    pending: Option<Receiver<std::io::Result<Listing>>>,
    listing: Listing,
    hidden: bool,
    all_types: bool,
    selected: Vec<PathBuf>,
    input: String,
    focus: bool,
    error: Option<String>,
    replace: Option<selection::Replacement>,
}

impl Browser {
    pub(super) fn new(
        ctx: &egui::Context,
        mode: FileDialogMode,
        options: &FileDialogOptions,
    ) -> Self {
        let dir = options
            .directory
            .clone()
            .filter(|p| p.is_dir())
            .or_else(std::env::home_dir)
            .unwrap_or_else(|| PathBuf::from("/"));
        let mut panel = Self {
            mode,
            dir,
            extensions: selection::extensions(options),
            pending: None,
            listing: Listing::default(),
            hidden: false,
            all_types: false,
            selected: Vec::new(),
            input: if mode == FileDialogMode::Save {
                options.file_name.clone()
            } else {
                String::new()
            },
            focus: true,
            error: None,
            replace: None,
        };
        panel.refresh(ctx);
        panel
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        self.error = None;
        self.listing = Listing::default();
        self.selected.clear();
        let dir = self.dir.clone();
        let hidden = self.hidden;
        let folders_only = self.mode == FileDialogMode::Folder;
        let extensions = if self.all_types {
            Vec::new()
        } else {
            self.extensions.clone()
        };
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        // Replacing the receiver discards stale results after navigation.
        self.pending = Some(rx);
        if let Err(error) = std::thread::Builder::new()
            .name("file-list".into())
            .spawn(move || {
                let _ = tx.send(Listing::read(&dir, hidden, folders_only, &extensions));
                ctx.request_repaint();
            })
        {
            self.pending = None;
            self.error = Some(error.to_string());
        }
    }

    fn receive_listing(&mut self) {
        let Some(rx) = &self.pending else { return };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => self.error = Some(tr("无法列出文件").into()),
            Ok(Err(error)) => self.error = Some(error.to_string()),
            Ok(Ok(listing)) => self.listing = listing,
        }
        self.pending = None;
    }

    fn navigate(&mut self, ctx: &egui::Context, dir: PathBuf) {
        self.dir = dir;
        if self.mode != FileDialogMode::Save {
            self.input.clear();
        }
        self.focus = true;
        self.refresh(ctx);
    }

    fn navigation(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if icons::icon_button(ui, Icon::Home, tr("主目录"), 28.0).clicked()
                && let Some(home) = std::env::home_dir()
            {
                self.navigate(ui.ctx(), home);
            }
            if icons::icon_button(ui, Icon::ArrowBack, tr("上一级文件夹"), 28.0).clicked()
                && let Some(parent) = self.dir.parent()
            {
                self.navigate(ui.ctx(), parent.to_owned());
            }
            if ui.button(tr("刷新")).clicked() {
                self.refresh(ui.ctx());
            }
            let dir = self.dir.to_string_lossy();
            ui.add(egui::Label::new(dir.as_ref()).truncate())
                .on_hover_text(dir.as_ref());
        });
    }

    fn items(&mut self, ui: &mut egui::Ui) -> bool {
        let mut navigate = None;
        let mut submit = false;
        let multiple = matches!(self.mode, FileDialogMode::Open { multiple: true });
        let height = (ui.ctx().content_rect().height() - 365.0).clamp(56.0, 280.0);
        let count = self.listing.items.len();
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_height(height);
            ui.set_min_width(ui.available_width());
            if self.pending.is_some() {
                ui.spinner();
            } else if count == 0 {
                ui.weak(tr("没有可显示的项目"));
            }
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.spacing_mut().interact_size.y = 26.0;
            egui::ScrollArea::vertical()
                .id_salt(&self.dir)
                .max_height(height)
                .auto_shrink([false, true])
                .show_rows(ui, 26.0, count, |ui, rows| {
                    for row in rows {
                        let item = &self.listing.items[row];
                        let path = self.dir.join(&item.name);
                        let selected = self.selected.contains(&path);
                        ui.horizontal(|ui| {
                            if item.directory {
                                let (rect, _) = ui.allocate_exact_size(
                                    egui::Vec2::splat(18.0),
                                    egui::Sense::hover(),
                                );
                                icons::paint(
                                    ui.painter(),
                                    rect,
                                    Icon::OpenFolder,
                                    ui.visuals().text_color(),
                                );
                            } else if multiple {
                                let mut checked = selected;
                                if ui.checkbox(&mut checked, "").changed() {
                                    if checked {
                                        self.selected.push(path.clone());
                                    } else {
                                        self.selected.retain(|p| p != &path);
                                    }
                                    self.input.clear();
                                    self.error = None;
                                }
                            }
                            let label = egui::Button::selectable(
                                selected,
                                (item.name.as_str(), egui::Atom::grow()),
                            )
                            .truncate();
                            let response = ui
                                .add_sized([ui.available_width(), 26.0], label)
                                .on_hover_text(&item.name);
                            if response.clicked() {
                                if item.directory {
                                    navigate = Some(path);
                                } else {
                                    self.error = None;
                                    self.input.clone_from(&item.name);
                                    self.selected = vec![path];
                                    submit = response.double_clicked();
                                }
                            }
                        });
                    }
                });
        });
        if let Some(dir) = navigate {
            self.navigate(ui.ctx(), dir);
        }
        submit
    }

    fn entry(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            changed |= ui.checkbox(&mut self.hidden, tr("显示隐藏文件")).changed();
            if !self.extensions.is_empty() {
                changed |= ui
                    .checkbox(&mut self.all_types, tr("显示所有类型"))
                    .changed();
            }
            if !self.selected.is_empty()
                && matches!(self.mode, FileDialogMode::Open { multiple: true })
            {
                ui.label(
                    tr("已选 {count} 个文件").replace("{count}", &self.selected.len().to_string()),
                );
            }
        });
        if changed {
            self.refresh(ui.ctx());
        }
        let hint = if self.mode == FileDialogMode::Folder {
            tr("输入路径，留空选择当前文件夹")
        } else {
            tr("文件名或完整路径")
        };
        let field = egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(8, 6))
            .fill(ui.visuals().extreme_bg_color);
        let mut output = egui::TextEdit::singleline(&mut self.input)
            .frame(field)
            .desired_width(f32::INFINITY)
            .hint_text(hint)
            .show(ui);
        if self.focus {
            self.focus = false;
            output.response.request_focus();
            let end = CCursor::new(self.input.chars().count());
            output
                .state
                .cursor
                .set_char_range(Some(CCursorRange::two(CCursor::new(0), end)));
            output.state.store(ui.ctx(), output.response.id);
        }
        if output.response.changed() {
            self.error = None;
            self.selected.clear();
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        } else if self.listing.incomplete {
            ui.weak(tr("部分项目未列出，可输入完整路径"));
        }
        output.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
    }

    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        options: &FileDialogOptions,
    ) -> Option<FileDialogResult> {
        self.receive_listing();
        if let Some(replacement) = &self.replace {
            let mut accept = false;
            let mut back = false;
            let response = egui::Modal::new(egui::Id::unique("weave-confirm-replace"))
                .frame(dialog::frame(ctx))
                .show(ctx, |ui| {
                    dialog::prepare(ui);
                    dialog::header(ui, "替换已有文件？");
                    dialog::body(ui, &replacement.path.to_string_lossy());
                    dialog::split_footer(
                        ui,
                        |ui| {
                            accept = dialog::button(ui, "替换", ButtonKind::Destructive).clicked();
                        },
                        |ui| {
                            back = dialog::button(ui, "取消", ButtonKind::Primary).clicked();
                        },
                    );
                });
            if back || response.should_close() {
                self.replace = None;
                self.focus = true;
                ctx.request_repaint();
            } else if accept {
                if replacement.still_current() {
                    return Some(FileDialogResult::Selected(vec![replacement.path.clone()]));
                }
                self.replace = None;
                self.focus = true;
                self.error = Some(tr("目标文件已变化，请重新核对").into());
                ctx.request_repaint();
            }
            return None;
        }
        let mut submit = false;
        let mut cancel = false;
        let response = egui::Modal::new(egui::Id::unique("weave-file-picker"))
            .frame(dialog::frame(ctx))
            .show(ctx, |ui| {
                dialog::prepare(ui);
                ui.set_width((ctx.content_rect().width() - 80.0).clamp(260.0, 580.0));
                let label = match self.mode {
                    FileDialogMode::Open { .. } => "打开",
                    FileDialogMode::Save => "保存",
                    FileDialogMode::Folder => "选择文件夹",
                };
                dialog::header(
                    ui,
                    if options.title.is_empty() {
                        label
                    } else {
                        &options.title
                    },
                );
                self.navigation(ui);
                submit |= self.items(ui);
                submit |= self.entry(ui);
                dialog::footer(ui, |ui| {
                    submit |= dialog::button(ui, label, ButtonKind::Primary).clicked();
                    cancel = dialog::button(ui, "取消", ButtonKind::Secondary).clicked();
                });
            });
        if cancel || response.should_close() {
            return Some(FileDialogResult::Cancelled);
        }
        if submit {
            match selection::choose(
                self.mode,
                &self.dir,
                &self.input,
                &self.selected,
                &self.extensions,
            ) {
                Ok(Choice::Use(paths)) => return Some(FileDialogResult::Selected(paths)),
                Ok(Choice::Browse(dir)) => {
                    if self.mode == FileDialogMode::Save {
                        self.input.clone_from(&options.file_name);
                    }
                    self.navigate(ctx, dir);
                }
                Ok(Choice::Replace(replacement)) => self.replace = Some(replacement),
                Err(error) => {
                    self.error = Some(error);
                    self.focus = true;
                }
            }
            ctx.request_repaint();
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn rows_list_folders_first_and_keep_them_visible_with_filters() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        for name in ["b.TXT", "A.txt", "x.docx", ".settings"] {
            fs::write(dir.join(name), "").unwrap();
        }
        fs::create_dir(dir.join("z")).unwrap();
        let files = Listing::read(dir, false, false, &["txt".into()]).unwrap();
        assert_eq!(
            files
                .items
                .iter()
                .map(|e| e.name.as_str())
                .collect::<Vec<_>>(),
            ["z", "A.txt", "b.TXT"]
        );
        assert_eq!(Listing::read(dir, false, true, &[]).unwrap().items.len(), 1);
        assert_eq!(Listing::read(dir, true, false, &[]).unwrap().items.len(), 5);
    }
}
