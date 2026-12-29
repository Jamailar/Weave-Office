//! A short-lived search of the in-memory documents. File history never
//! supplies data here. Snapshot a batch at a time and keep rendering while a
//! large source, workbook or PDF is being scanned.
use super::{Entry, Host, TabId, Target, egui, tabs, tr};
use crate::editor::Editor;
use std::{
    collections::VecDeque,
    ops::ControlFlow,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use weave_cli::content::{Hit, Location, PdfText, Scanner};

mod navigation;
#[cfg(test)]
mod tests;
pub(in crate::app) use navigation::reveal;

const LIMIT: usize = 200;
const DEBOUNCE: Duration = Duration::from_millis(160);

#[derive(Default)]
pub(super) struct Contents {
    pub(super) match_case: bool,
    pub(super) whole_word: bool,
    pub(super) rows: Vec<Row>,
    due: Option<Instant>,
    pending: VecDeque<TabId>,
    worker: Option<Worker>,
    skipped: usize,
    truncated: bool,
    enter_pending: bool,
}

pub(super) struct Row {
    pub(super) entry: Entry,
    pub(super) tab: TabId,
    pub(super) hit: Hit,
}

struct Worker {
    cancelled: Arc<AtomicBool>,
    receiver: mpsc::Receiver<Batch>,
    count: usize,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Batch {
    rows: Vec<(TabId, Hit)>,
    skipped: usize,
    truncated: bool,
}

pub(in crate::app) enum Snapshot {
    Text(String),
    Word(wordcraft_doc::Blocks),
    Sheet(Arc<gridcraft_engine::model::Workbook>),
    Slides(Arc<deckcraft_engine::model::Presentation>),
    Pdf(PdfText),
}

impl Snapshot {
    pub(in crate::app) fn read(editor: &Editor) -> Option<Self> {
        Some(match editor {
            Editor::TextFile(app) => Self::Text(app.text().to_owned()),
            Editor::Rich(app) => Self::Text(app.text().to_owned()),
            Editor::Word(app) => Self::Word(app.session.doc.body.clone()),
            Editor::Sheet(app) => Self::Sheet(app.session.active()?.wb.clone()),
            Editor::Slides(app) => Self::Slides(app.session.active()?.doc.clone()),
            Editor::Pdf(app) => {
                let (_, id) = app.active_ids()?;
                let doc = app.session.get(id)?;
                Self::Pdf(PdfText::new(doc).ok()?)
            }
        })
    }

    fn scan(&self, scanner: &mut Scanner<'_>) -> Result<ControlFlow<()>, ()> {
        Ok(match self {
            Self::Text(text) => scanner.source(text),
            Self::Word(blocks) => scanner.word(blocks),
            Self::Sheet(book) => scanner.sheet(book, false),
            Self::Slides(deck) => scanner.slides(deck),
            Self::Pdf(file) => file.scan(scanner).map_err(|_| ())?,
        })
    }
}

impl Contents {
    pub(super) fn reset(&mut self, search: bool) {
        // Drop the receiver as well as cancelling the task. A stale worker
        // can never publish to a subsequent search, including the same query.
        self.worker = None;
        self.pending.clear();
        self.due = search.then(|| Instant::now() + DEBOUNCE);
        self.rows.clear();
        self.skipped = 0;
        self.truncated = false;
        self.enter_pending = false;
    }

    /// Enter right after typing should run this exact query immediately.
    /// A changed query or scope cancels the request via reset().
    pub(super) fn submit(&mut self) {
        self.enter_pending = true;
        if self.due.is_some() {
            self.due = Some(Instant::now());
        }
    }

    pub(super) fn take_submit(&mut self) -> bool {
        if !self.rows.is_empty() || !self.busy() {
            return std::mem::take(&mut self.enter_pending) && !self.rows.is_empty();
        }
        false
    }

    pub(super) fn tick(&mut self, ctx: &egui::Context, host: &Host, query: &str) {
        if let Some(due) = self.due {
            if let Some(wait) = due.checked_duration_since(Instant::now()) {
                ctx.request_repaint_after(wait);
                return;
            }
            self.due = None;
            let active = host.workspace.active();
            self.pending.extend(active);
            self.pending.extend(
                host.workspace
                    .tabs()
                    .iter()
                    .map(|t| t.id)
                    .filter(|id| Some(*id) != active),
            );
        }

        if let Some(worker) = &self.worker {
            match worker.receiver.try_recv() {
                Ok(batch) => self.append(host, batch),
                Err(mpsc::TryRecvError::Disconnected) => self.skipped += worker.count,
                Err(mpsc::TryRecvError::Empty) => return,
            }
            self.worker = None;
        }
        if self.truncated || self.pending.is_empty() {
            return;
        }

        // Bound the memory held by transient source copies. Office models
        // use shared storage. Do not clone a second large source this frame.
        let mut jobs = Vec::new();
        let mut bytes = 0;
        let start = Instant::now();
        while let Some(id) = self.pending.pop_front() {
            if let Some(snapshot) = host
                .documents
                .get(&id)
                .and_then(|d| Snapshot::read(&d.editor))
            {
                if let Snapshot::Text(text) = &snapshot {
                    bytes += text.len();
                }
                jobs.push((id, snapshot));
            } else {
                self.skipped += 1;
            }
            if bytes >= 1024 * 1024
                || jobs.len() >= 16
                || start.elapsed() >= Duration::from_millis(3)
            {
                break;
            }
        }
        let count = jobs.len();
        if count == 0 {
            if !self.pending.is_empty() {
                ctx.request_repaint();
            }
            return;
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        let (sender, receiver) = mpsc::channel();
        let query = query.to_owned();
        let (case, whole) = (self.match_case, self.whole_word);
        let limit = LIMIT.saturating_sub(self.rows.len());
        let repaint = ctx.clone();
        let worker = std::thread::Builder::new()
            .name("weave-search".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let mut batch = Batch::default();
                let abort = || stop.load(Ordering::Relaxed);
                for (id, snapshot) in jobs {
                    if abort() {
                        return;
                    }
                    let mut scanner = Scanner::new(&query, case, whole, limit - batch.rows.len())
                        .with_cancel(&abort);
                    match snapshot.scan(&mut scanner) {
                        Ok(flow) => batch.truncated = flow.is_break(),
                        Err(()) => batch.skipped += 1,
                    }
                    batch
                        .rows
                        .extend(scanner.into_matches().into_iter().map(|hit| (id, hit)));
                    if batch.truncated {
                        break;
                    }
                }
                if !abort() && sender.send(batch).is_ok() {
                    repaint.request_repaint();
                }
            });
        if worker.is_ok() {
            self.worker = Some(Worker {
                receiver,
                cancelled,
                count,
            });
        } else {
            self.skipped += count + self.pending.len();
            self.pending.clear();
        }
    }

    fn append(&mut self, host: &Host, batch: Batch) {
        self.skipped += batch.skipped;
        self.truncated = batch.truncated;
        if batch.truncated {
            self.pending.clear();
        }
        let mut last = None;
        let mut file = String::new();
        for (tab, hit) in batch.rows {
            let Some(t) = host.workspace.tab(tab) else {
                continue;
            };
            if last != Some(tab) {
                file = tabs::caption(&host.workspace, t).into_owned();
                last = Some(tab);
            }
            let title = format!(
                "{file}  ·  {}",
                describe_location(&hit.location, hit.line, hit.column)
            );
            let location = hit.preview.replace(['\r', '\n', '\t'], " ");
            let entry = Entry {
                target: Target::Hit(self.rows.len(), hit.preview_match.clone()),
                kind: t.kind,
                dirty: t.is_dirty(),
                pinned: false,
                title,
                location,
                name_folded: String::new(),
                path_folded: String::new(),
            };
            self.rows.push(Row { entry, tab, hit });
        }
    }

    pub(super) fn busy(&self) -> bool {
        self.due.is_some() || self.worker.is_some() || !self.pending.is_empty()
    }

    pub(super) fn status(&self, ui: &mut egui::Ui) {
        if self.busy() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(if self.enter_pending {
                    tr("找到后将定位到首处匹配，按 Esc 取消。")
                } else {
                    tr("正在搜索打开的文档…")
                });
            });
        } else if self.truncated {
            ui.weak(tr("只显示前 200 处匹配，请缩小搜索范围。"));
        }
        if self.skipped > 0 {
            let message = if self.skipped == 1 {
                tr("有 1 份文档未能完整搜索。").to_owned()
            } else {
                tr("有 {} 份文档未能完整搜索。").replace("{}", &self.skipped.to_string())
            };
            ui.weak(message);
        }
    }
}

pub(in crate::app) fn describe_location(location: &Location, line: usize, column: usize) -> String {
    let zh = crate::language::current() == crate::language::UiLanguage::ZhHans;
    match location {
        Location::Source if zh => format!("行 {line}，列 {column}"),
        Location::Source => format!("Line {line}, column {column}"),
        Location::Paragraph { ordinal, .. } if zh => format!("第 {} 段", ordinal + 1),
        Location::Paragraph { ordinal, .. } => format!("Paragraph {}", ordinal + 1),
        Location::Table {
            ordinal,
            row,
            cell,
            paragraph,
            ..
        } => {
            if zh {
                format!(
                    "表 {}，行 {}，单元格 {}，第 {} 段",
                    ordinal + 1,
                    row + 1,
                    cell + 1,
                    paragraph + 1
                )
            } else {
                format!(
                    "Table {}, row {}, cell {}, paragraph {}",
                    ordinal + 1,
                    row + 1,
                    cell + 1,
                    paragraph + 1
                )
            }
        }
        Location::Cell { name, cell, .. } => format!("{cell} · {name}"),
        Location::Shape {
            slide,
            shape,
            field,
        } => {
            use std::fmt::Write;
            let mut label = if zh {
                format!("幻灯片 {} · 对象 {}", slide + 1, shape + 1)
            } else {
                format!("Slide {} · Shape {}", slide + 1, shape + 1)
            };
            for n in &field.children {
                let _ = write!(label, ".{}", n + 1);
            }
            if let Some((row, col)) = field.cell {
                let _ = write!(label, " · R{}C{}", row + 1, col + 1);
            }
            label
        }
        Location::Notes { slide } if zh => format!("幻灯片 {} · 备注", slide + 1),
        Location::Notes { slide } => format!("Slide {} · Notes", slide + 1),
        Location::Page { page } if zh => format!("第 {} 页", page + 1),
        Location::Page { page } => format!("Page {}", page + 1),
    }
}
