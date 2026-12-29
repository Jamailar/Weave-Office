//! Keep changed fields, not entire unsaved models, while the viewer is open.
//! Filters cover every change. Only visible rows need interactive previews.
use super::*;
use crate::app::tab_search::{Snapshot, describe_location};
use std::collections::HashMap;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use weave_cli::content::{
    Hit,
    comparison::{Change, Field, Fields, Model},
};
use weave_workspace::{DiskVersion, FileStamp};

mod table;
#[cfg(test)]
mod tests;

const FAILED: &str = "无法完整读取两份文档。请检查文件和复制权限。";
const LARGE: &str = "每份文档最多对比 4 MiB 文字和 10 万个字段。";

/// A read-only disk column has no live editor to reveal. In a save
/// conflict neither column can navigate away from the pending question.
#[derive(Clone, Copy)]
pub(super) enum Sources<'a> {
    Tabs(&'a [Side; 2]),
    Disk(&'a SaveConflict),
}

struct Column<'a> {
    label: &'a str,
    path: &'a str,
    target: Option<TabId>,
}

enum Other {
    Tab(Snapshot),
    Disk(DiskVersion),
}

impl From<[Snapshot; 2]> for Pair {
    fn from([left, right]: [Snapshot; 2]) -> Self {
        Self(left, Other::Tab(right))
    }
}

struct Pair(Snapshot, Other);

pub(super) struct Viewer {
    kind: DocumentKind,
    formulas: bool,
    state: State,
}

enum State {
    Pending,
    Reading(Worker),
    Ready(Results),
    Failed(&'static str),
}

struct Worker {
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<Result<Results, &'static str>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

struct Results {
    rows: Vec<Change>,
    cache: HashMap<usize, Entry>,
    permanent: usize,
    counts: [usize; 4],
    filter: usize,
    visible: Vec<usize>,
    current: usize,
    column: usize,
    scroll: bool,
}

struct Entry {
    cells: [Option<Cell>; 2],
    kind: usize,
}

struct Cell {
    sample: Row,
    hit: Hit,
}

fn kind(row: &Change) -> usize {
    if row.before.is_none() {
        1
    } else if row.after.is_none() {
        3
    } else {
        2
    }
}

// Large paragraphs can take several frames to scan. Prepare them on the
// worker and keep them cached. The total input is capped at 4 MiB per side.
fn large(row: &Change) -> bool {
    row.before
        .iter()
        .chain(&row.after)
        .any(|f| f.text.len() > 4096)
}

impl Entry {
    fn new(row: &Change, i: usize) -> Self {
        let before = row
            .before
            .as_ref()
            .map(|f| Cell::new(f, row.after.as_ref(), i + 1));
        let after = row
            .after
            .as_ref()
            .map(|f| Cell::new(f, row.before.as_ref(), i + 1));
        Self {
            kind: kind(row),
            cells: [before, after],
        }
    }
}

impl Results {
    fn entry(&mut self, i: usize) -> &Entry {
        if self.cache.len() > self.permanent + 128 {
            self.cache.retain(|&i, _| large(&self.rows[i]));
        }
        self.cache
            .entry(i)
            .or_insert_with(|| Entry::new(&self.rows[i], i))
    }
}

impl Cell {
    fn new(field: &Field, other: Option<&Field>, number: usize) -> Self {
        let other = other.map_or("", |f| f.text.as_str());
        let (mut label, changed, _) = excerpt_near_change(&field.text, other, 24);
        if label.is_empty() {
            label = "∅".into();
        }
        Self {
            sample: Row {
                number,
                label,
                changed,
            },
            hit: field.target(),
        }
    }
}

fn collect(
    snapshot: Snapshot,
    formulas: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<Fields, &'static str> {
    let model = match &snapshot {
        Snapshot::Word(a) => Model::Word(a),
        Snapshot::Sheet(a) => Model::Sheet(a),
        Snapshot::Slides(a) => Model::Slides(a),
        Snapshot::Pdf(a) => Model::Pdf(a),
        Snapshot::Text(_) => return Err(FAILED),
    };
    Fields::read(model, formulas, cancelled)
        .map_err(|e| if e.code == "too_large" { LARGE } else { FAILED })
}

// Some engines load a document by path. Validate the entire read and
// decoding interval before exposing any text from the second file.
fn disk_fields(
    expected: &DiskVersion,
    formulas: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<Fields, &'static str> {
    let path = expected.path();
    let verify = || {
        if cancelled() || !path.canonicalize().is_ok_and(|p| p == path) {
            return Err(CHANGED);
        }
        let stamp = FileStamp::read(path).map_err(|_| CHANGED)?;
        if !DiskVersion::read(path).is_ok_and(|v| &v == expected) {
            return Err(CHANGED);
        }
        Ok(stamp)
    };
    let before = verify()?;
    let doc = weave_cli::engines::Doc::open(path, None).map_err(|_| FAILED)?;
    let data = Fields::from_document(&doc, formulas, cancelled)
        .map_err(|e| if e.code == "too_large" { LARGE } else { FAILED })?;
    if verify()? != before {
        return Err(CHANGED);
    }
    Ok(data)
}

fn compare_models(
    inputs: impl Into<Pair>,
    formulas: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<Results, &'static str> {
    let Pair(a, b) = inputs.into();
    let a = collect(a, formulas, cancelled)?;
    let b = match b {
        Other::Tab(b) => collect(b, formulas, cancelled)?,
        Other::Disk(version) => disk_fields(&version, formulas, cancelled)?,
    };
    let rows = a.compare(b, usize::MAX).changes;
    let mut counts = [rows.len(), 0, 0, 0];
    let mut cache = HashMap::new();
    for (i, row) in rows.iter().enumerate() {
        if cancelled() {
            return Err(FAILED);
        }
        counts[kind(row)] += 1;
        if large(row) {
            cache.insert(i, Entry::new(row, i));
        }
    }
    let column = usize::from(rows.first().is_some_and(|r| r.before.is_none()));
    Ok(Results {
        visible: (0..rows.len()).collect(),
        rows,
        permanent: cache.len(),
        cache,
        counts,
        filter: 0,
        current: 0,
        column,
        scroll: true,
    })
}

impl Worker {
    fn start(
        ctx: &egui::Context,
        host: &Host,
        sources: Sources<'_>,
        formulas: bool,
    ) -> Result<Self, &'static str> {
        let read = |id| {
            host.documents
                .get(&id)
                .and_then(|d| Snapshot::read(&d.editor))
                .ok_or(FAILED)
        };
        let snapshots = match sources {
            Sources::Tabs([a, b]) => Pair::from([read(a.id)?, read(b.id)?]),
            Sources::Disk(conflict) => {
                let DiskChange::Modified(version) = &conflict.change else {
                    return Err(CHANGED);
                };
                if version.path() != conflict.path
                    || host.path(conflict.tab) != Some(version.path())
                {
                    return Err(CHANGED);
                }
                Pair(read(conflict.tab)?, Other::Disk(version.clone()))
            }
        };
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        std::thread::Builder::new()
            .name("compare-documents".into())
            .spawn(move || {
                let result = compare_models(snapshots, formulas, &|| stop.load(Ordering::Relaxed));
                if tx.send(result).is_ok() {
                    ctx.request_repaint();
                }
            })
            .map_err(|_| FAILED)?;
        Ok(Self { cancel, rx })
    }
}

impl Viewer {
    pub(super) fn new(kind: DocumentKind) -> Self {
        Self {
            kind,
            formulas: false,
            state: State::Pending,
        }
    }

    fn tick(&mut self, ctx: &egui::Context, host: &Host, sources: Sources<'_>) {
        if matches!(self.state, State::Pending) {
            self.state = match Worker::start(ctx, host, sources, self.formulas) {
                Ok(worker) => State::Reading(worker),
                Err(e) => State::Failed(e),
            };
        }
        if let State::Reading(worker) = &self.state {
            self.state = match worker.rx.try_recv() {
                Ok(Ok(results)) => State::Ready(results),
                Ok(Err(e)) => State::Failed(e),
                Err(mpsc::TryRecvError::Disconnected) => State::Failed(FAILED),
                Err(mpsc::TryRecvError::Empty) => return,
            };
        }
    }

    fn scope(&self) -> &'static str {
        match self.kind {
            DocumentKind::Spreadsheet if self.formulas => {
                "按工作表序号和位置对比可见公式。隐藏公式和隐藏工作表不参与。"
            }
            DocumentKind::Spreadsheet => "按工作表序号和位置对比显示的文字。隐藏工作表不参与。",
            DocumentKind::Presentation => "按幻灯片和对象的位置对比文字，包括表格和演讲者备注。",
            DocumentKind::Pdf => "按页码对比可复制的文字。图片和扫描件中的文字不参与。",
            _ => "按段落和表格单元格的位置对比文字。排版和图片不参与。",
        }
    }

    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        host: &Host,
        sources: Sources<'_>,
    ) -> (bool, Option<(TabId, Hit)>) {
        let mut back = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
        let mut jump = None;
        let key = egui::Id::unique("weave-compare-fields");
        let path;
        let (id, columns) = match sources {
            Sources::Tabs(sides) => (
                key.with((sides[0].id, sides[1].id)),
                sides.each_ref().map(|s| Column {
                    label: &s.label,
                    path: &s.path,
                    target: Some(s.id),
                }),
            ),
            Sources::Disk(review) => {
                path = tabs::display_path(&review.path);
                (
                    key.with(review.tab),
                    ["编辑中的内容", "磁盘上的内容"].map(|s| Column {
                        label: tr(s),
                        path: &path,
                        target: None,
                    }),
                )
            }
        };
        egui::Modal::new(id)
            .frame(dialog::frame(ctx))
            .show(ctx, |ui| {
                dialog::prepare(ui);
                ui.set_width((ctx.content_rect().width() - 86.0).clamp(260.0, 924.0));
                egui::ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 138.0).max(85.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            dialog::header(ui, "对比文档内容");
                            if self.kind == DocumentKind::Spreadsheet
                                && ui.checkbox(&mut self.formulas, tr("仅对比公式")).changed()
                            {
                                self.state = State::Pending;
                            }
                        });
                        dialog::body(ui, tr(self.scope()));
                        self.tick(ctx, host, sources);
                        match &mut self.state {
                            State::Failed(message) => dialog::body(ui, tr(message)),
                            State::Ready(results) => {
                                jump = results.table(ui, &columns, self.formulas);
                            }
                            _ => {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(tr("正在对比文档，按 Esc 取消。"));
                                });
                            }
                        }
                    });
                dialog::footer(ui, |ui| {
                    back |= dialog::button(ui, "关闭", ButtonKind::Primary).clicked();
                });
            });
        (back, jump)
    }
}
