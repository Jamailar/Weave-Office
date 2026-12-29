//! The Markdown and plain-text editor Weave Office hosts beside its office editors.
//!
//! One [`TextApp`] edits one file. In [`Kind::Markdown`] it shows Obsidian-style live preview
//! (formatting applied in place, syntax shown only on the lines being edited), a source view
//! and a reading view. In [`Kind::PlainText`] it is a code editor with syntax colors, line
//! numbers and the usual line commands. The file's bytes are written back in the encoding,
//! byte-order mark and line endings they were read with.

pub mod edit;
pub mod file;
mod history;
mod i18n;
mod index;
pub mod layout;
pub mod markdown;
mod matches;
pub mod palette;
mod paragraphs;
use weave_text_format::search;
pub mod sidebar;
pub mod syntax;
mod tables;
pub mod tools;
mod ui;

use edit::{Edit, Selection};
use egui::text::{CCursor, CCursorRange};
use serde_json::{Value, json};
use std::ops::Range;
use std::path::{Path, PathBuf};

pub use file::Format;
pub use syntax::Language;
pub use ui::{ensure_fonts, prepare_fonts};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Markdown,
    PlainText,
}

/// The Markdown views.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// Formatting shown in place; syntax appears on the lines being edited.
    Live,
    /// All syntax visible.
    Source,
    /// Read-only, no syntax.
    Reading,
}

struct Searched {
    generation: u64,
    query: String,
    match_case: bool,
    whole_word: bool,
    bounds: Range<usize>,
}

#[derive(Default)]
struct Find {
    open: bool,
    replace: bool,
    query: String,
    replacement: String,
    match_case: bool,
    whole_word: bool,
    in_selection: bool,
    /// Matches in the current text (byte ranges), and which one is selected.
    matches: matches::Matches,
    current: Option<usize>,
    /// The text and options the matches were computed for.
    searched: Option<Searched>,
    focus: bool,
    goto: Option<String>,
}

#[derive(Default)]
struct Saved {
    text: String,
    format: Format,
    /// Legacy encoding can map several byte sequences to one character.
    verbatim: Option<Vec<u8>>,
    mixed: Option<file::MixedLines>,
    /// A deliberate conversion also matters when the selected separator
    /// matches the majority of a mixed file.
    normalize_lines: bool,
    text_changed: bool,
    restored: bool,
}

pub struct TextApp {
    pub kind: Kind,
    text: String,
    saved: Saved,
    format: Format,
    path: Option<PathBuf>,
    language: &'static Language,
    indent: String,
    zh: bool,
    view: View,
    wrap: bool,
    line_numbers: bool,
    sidebar: sidebar::Sidebar,
    palette: Option<palette::Palette>,
    /// Hide everything but the text, as in Obsidian's and iA Writer's focus modes.
    focus_mode: bool,
    /// Keep the caret's line in the middle of the window.
    typewriter: bool,
    /// Where typewriter scrolling last centred: `(caret, generation)`.
    typewriter_at: Option<(usize, u64)>,
    font_size: f32,
    ribbon_tab: Option<String>,
    find: Find,
    id: egui::Id,
    ctx: Option<egui::Context>,
    host_commands: Vec<(String, Value)>,
    /// A message for the status bar (a failed command).
    notice: Option<String>,
    /// Where the next frame should scroll to (byte offset), and focus the text.
    scroll_to: Option<usize>,
    focus_text: bool,
    /// Bumped on every change, to key caches.
    generation: u64,
    /// A command can position the caret before the first UI pass.
    pending_selection: Option<Selection>,
    /// Undo history of the text. The editor keeps its own (rather than the text widget's) so
    /// the host's undo works without a window, and every edit path shares one history.
    history: history::History,
    cache: ui::Cache,
}

static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl TextApp {
    /// An empty document.
    pub fn new(kind: Kind) -> Self {
        let language = match kind {
            Kind::Markdown => Language::by_name("markdown").unwrap_or(&syntax::PLAIN),
            Kind::PlainText => &syntax::PLAIN,
        };
        Self {
            kind,
            text: String::new(),
            saved: Saved::default(),
            format: Format::default(),
            path: None,
            language,
            indent: "    ".into(),
            zh: true,
            view: View::Live,
            wrap: kind == Kind::Markdown,
            line_numbers: kind == Kind::PlainText,
            sidebar: Default::default(),
            palette: None,
            focus_mode: false,
            typewriter: false,
            typewriter_at: None,
            font_size: if kind == Kind::Markdown { 15.0 } else { 13.0 },
            ribbon_tab: Some("home".into()),
            find: Find::default(),
            id: egui::Id::unique((
                "weave-text-editor",
                NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            )),
            ctx: None,
            host_commands: Vec::new(),
            notice: None,
            scroll_to: None,
            focus_text: true,
            generation: 0,
            pending_selection: None,
            history: Default::default(),
            cache: ui::Cache::default(),
        }
    }

    /// A document read from `bytes`; `name` (a file name) picks the language.
    pub fn from_bytes(kind: Kind, name: &str, bytes: &[u8]) -> Result<Self, String> {
        Self::from_bounded_bytes(kind, name, bytes, file::MAX_BYTES)
    }

    fn from_bounded_bytes(
        kind: Kind,
        name: &str,
        bytes: &[u8],
        limit: usize,
    ) -> Result<Self, String> {
        let (text, format, mixed) = file::decode_source_with_limit(bytes, limit)?;
        let mut app = Self::new(kind);
        if kind == Kind::PlainText {
            app.language = Language::for_path(name);
            // Long lines in data files read better unwrapped; prose files wrap.
            app.wrap = app.language.is_plain();
        }
        app.indent = edit::detect_indent(&text);
        app.history.track(mixed.clone(), format.line_ending);
        app.history.mark_saved();
        app.saved = Saved {
            text: text.clone(),
            format,
            verbatim: matches!(format.encoding, file::TextEncoding::Legacy(_))
                .then(|| bytes.to_vec()),
            mixed,
            ..Default::default()
        };
        app.text = text;
        app.format = format;
        if app.text.len() > ui::HIGHLIGHT_LIMIT {
            app.notice = Some("文件较大,已关闭语法高亮".into());
        }
        Ok(app)
    }

    pub fn open(kind: Kind, path: &Path) -> Result<Self, String> {
        Self::open_with_bytes(kind, path).map(|(editor, _)| editor)
    }

    /// Return the exact input alongside the editor so a host can record the
    /// disk version without a second, potentially inconsistent read.
    pub fn open_with_bytes(kind: Kind, path: &Path) -> Result<(Self, Vec<u8>), String> {
        Self::read_document(kind, path, file::MAX_BYTES)
    }

    /// Only the recovery host supplies the larger budget used to write
    /// snapshots. Ordinary opens retain the editor's input limit.
    pub fn open_recovery(kind: Kind, path: &Path, limit: usize) -> Result<Self, String> {
        Self::read_document(kind, path, limit).map(|(editor, _)| editor)
    }

    fn read_document(kind: Kind, path: &Path, limit: usize) -> Result<(Self, Vec<u8>), String> {
        let bytes = file::read_bounded(path, limit)
            .map_err(|error| format!("无法打开 {}:{error}", path.display()))?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut app = Self::from_bounded_bytes(kind, &name, &bytes, limit)?;
        app.path = Some(path.to_path_buf());
        Ok((app, bytes))
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The last successfully opened or saved source, before any live edits.
    pub fn saved_text(&self) -> &str {
        &self.saved.text
    }

    /// A new unsaved editor, with no file path, shared UI state or undo
    /// history. The original buffer and its save point remain independent.
    pub fn merged_copy(&self, plan: &file::merge::Plan) -> Option<Self> {
        if !plan.matches(&self.saved.text, &self.text) {
            return None;
        }
        let format = self.format();
        let (text, mixed) = plan.resolve(self.mixed_lines(), format.line_ending)?;
        let mut copy = Self::new(self.kind);
        copy.language = self.language;
        copy.wrap = self.wrap;
        copy.indent = self.indent.clone();
        copy.view = self.view;
        copy.zh = self.zh;
        copy.format = format;
        copy.history.track(mixed.clone(), format.line_ending);
        copy.history.mark_saved();
        copy.saved = Saved {
            text: text.clone(),
            format,
            mixed,
            restored: true,
            ..Default::default()
        };
        copy.text = text;
        Some(copy)
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// The file this document belongs to; also picks the language of a restored copy.
    pub fn set_path(&mut self, path: Option<PathBuf>) {
        if self.path != path {
            self.sidebar.reset_folder();
        }
        if self.kind == Kind::PlainText
            && let Some(name) = path.as_deref().and_then(Path::file_name)
        {
            self.language = Language::for_path(&name.to_string_lossy());
        }
        self.path = path;
    }

    /// Highlight plain text as the language a file called `name` would have.
    pub fn set_language_for(&mut self, name: &str) {
        if self.kind == Kind::PlainText {
            self.language = Language::for_path(name);
        }
    }

    /// The name of the language the text is highlighted as.
    pub fn language_name(&self) -> &'static str {
        self.language.name
    }

    /// Put the caret at the start of zero-based `line` and scroll it into view.
    pub fn jump_to_line(&mut self, line: usize) {
        self.jump_to_position(line, 0);
    }

    /// Both offsets are zero-based. Columns count Unicode scalars just like
    /// the status bar, and an oversized column stops at the end of this line.
    fn jump_to_position(&mut self, line: usize, column: usize) {
        let at = self.lines().line_start(&self.text, line);
        let offset = if column == 0 {
            0
        } else {
            let end = edit::line_end(&self.text, at);
            byte_of_char(&self.text[at..end], column)
        };
        self.select(Selection::caret(at + offset));
        self.focus_text = true;
    }

    /// Which sidebar pane is showing, if any.
    pub fn sidebar_pane(&self) -> Option<sidebar::Pane> {
        self.sidebar.pane
    }

    /// Mark the document as changed since it was saved (a restored copy).
    pub fn mark_unsaved(&mut self) {
        self.saved.restored = true;
    }

    pub fn language(&self) -> &'static Language {
        self.language
    }

    pub fn set_language_code(&mut self, code: &str) {
        self.zh = !code.eq_ignore_ascii_case("en") && !code.to_ascii_lowercase().starts_with("en-");
    }

    /// Whether the interface is in Chinese.
    pub fn interface_zh(&self) -> bool {
        self.zh
    }

    pub fn format(&self) -> Format {
        let mut format = self.format;
        if !self.saved.normalize_lines
            && let Some(style) = self.history.uniform()
        {
            format.line_ending = style;
        }
        format
    }

    /// The bytes [`Self::save`] would write.
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        if let Some(bytes) = self.original_bytes() {
            return Ok(bytes.to_vec());
        }
        let format = self.format();
        let bytes = file::encode_with_lines(&self.text, format, self.mixed_lines())
            .map_err(|e| self.tr(&e).to_owned())?;
        // UTF-8 itself can represent all these characters. The unmarked
        // file reader could consume a leading U+FEFF or reject it as binary.
        if format.encoding == file::TextEncoding::Utf8
            && !format.bom
            && (bytes.starts_with(b"\xef\xbb\xbf") || !file::looks_like_text(&bytes))
        {
            return Err(self
                .tr("为避免重新打开时丢失字符，请选择 UTF-8 BOM 或 UTF-16 保存。")
                .into());
        }
        // A deliberate conversion to another encoding uses the requested
        // encoder. For edits in the original legacy format also check the
        // automatic reader, whose guess may change after a deletion.
        if matches!(format.encoding, file::TextEncoding::Legacy(_))
            && format.encoding == self.saved.format.encoding
            && !file::decode(&bytes).is_ok_and(|(text, _)| text == self.text)
        {
            return Err(self
                .tr("重新打开时会误判文件编码，请选择 UTF-8 或 UTF-8 BOM 保存。")
                .into());
        }
        Ok(bytes)
    }

    fn mixed_lines(&self) -> Option<&file::MixedLines> {
        self.history
            .lines()
            .filter(|_| !self.saved.normalize_lines && self.history.uniform().is_none())
    }

    fn contents_changed(&self) -> bool {
        self.saved.text_changed || self.format != self.saved.format || self.saved.normalize_lines
    }

    fn original_bytes(&self) -> Option<&[u8]> {
        if self.contents_changed() {
            return None;
        }
        self.saved.verbatim.as_deref()
    }

    /// Capture an immutable revision now and encode it on the recovery worker.
    /// A draft can contain characters that cannot yet be saved to its original
    /// encoding. Protect them using UTF-8 only for the recovery copy.
    pub fn recovery_snapshot(&self) -> Box<dyn FnOnce() -> Result<Vec<u8>, String> + Send> {
        if let Some(bytes) = self.original_bytes() {
            let bytes = bytes.to_vec();
            return Box::new(move || Ok(bytes));
        }
        let text = self.text.clone();
        let format = self.format();
        let mixed = self.mixed_lines().cloned();
        Box::new(move || file::encode_draft(text, format, mixed.as_ref()))
    }

    pub fn save(&mut self, path: &Path) -> Result<(), String> {
        self.save_with(path, file::write_atomically)
    }

    /// A hosted publisher can check the destination after encoding. Only
    /// change the saved revision and typing boundary after it succeeds.
    pub fn save_with(
        &mut self,
        path: &Path,
        write: impl FnOnce(&Path, &[u8]) -> Result<(), String>,
    ) -> Result<(), String> {
        let bytes = self.bytes()?;
        write(path, &bytes)?;
        if self.contents_changed() {
            self.format = self.format();
            // Only an explicit conversion retires the original separator history.
            self.saved.mixed = if self.saved.normalize_lines {
                None
            } else {
                self.history.lines().cloned()
            };
            self.history
                .track(self.saved.mixed.clone(), self.format.line_ending);
            self.saved.normalize_lines = false;
            self.saved.text.clone_from(&self.text);
            self.saved.format = self.format;
            self.saved.verbatim = None;
            self.saved.text_changed = false;
        }
        self.saved.restored = false;
        self.history.mark_saved();
        self.set_path(Some(path.to_path_buf()));
        Ok(())
    }

    pub fn dirty(&self) -> bool {
        self.saved.restored || self.contents_changed()
    }

    /// A revision of the text, for the HTML design view's parse and layout caches.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn take_host_commands(&mut self) -> Vec<(String, Value)> {
        std::mem::take(&mut self.host_commands)
    }

    fn text_id(&self) -> egui::Id {
        self.id.with("text")
    }

    fn tr<'a>(&self, text: &'a str) -> &'a str {
        i18n::tr(self.zh, text)
    }

    /// The current selection, as byte offsets.
    pub fn selection(&self) -> Selection {
        if let Some(selection) = self.pending_selection {
            return selection;
        }
        let Some(ctx) = &self.ctx else {
            return Selection::caret(0);
        };
        let range =
            egui::TextEdit::load_state(ctx, self.text_id()).and_then(|s| s.cursor.char_range());
        match range {
            Some(range) => Selection::new(
                self.lines().byte_at(&self.text, range.secondary.index.0),
                self.lines().byte_at(&self.text, range.primary.index.0),
            ),
            None => Selection::caret(0),
        }
    }

    fn lines(&self) -> &index::LineIndex {
        self.history.index(&self.text)
    }

    fn char_range(&self, selection: Selection) -> CCursorRange {
        CCursorRange {
            primary: CCursor::new(self.lines().char_at(&self.text, selection.head)),
            secondary: CCursor::new(self.lines().char_at(&self.text, selection.anchor)),
            h_pos: None,
        }
    }

    /// Select `selection` and scroll it into view.
    pub fn select(&mut self, selection: Selection) {
        self.set_cursor(selection);
    }

    /// Pick a result from a host search. Local Find must not reselect its
    /// previous result over the host's choice when this tab is restored.
    pub fn reveal_match(&mut self, range: Range<usize>) {
        self.find.open = false;
        self.clear_find_scope();
        self.focus_text = true;
        self.select(Selection::new(range.start, range.end));
    }

    fn set_cursor(&mut self, selection: Selection) {
        let selection = Selection::new(
            self.text.floor_char_boundary(selection.anchor),
            self.text.floor_char_boundary(selection.head),
        );
        if let Some(ctx) = self.ctx.clone() {
            let mut state = egui::TextEdit::load_state(&ctx, self.text_id()).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(self.char_range(selection)));
            state.store(&ctx, self.text_id());
        } else {
            self.pending_selection = Some(selection);
        }
        self.scroll_to = Some(selection.head);
    }

    /// Apply `edit` if there is one; a command with nothing to change does nothing.
    fn apply_some(&mut self, edit: Option<Edit>) {
        if let Some(edit) = edit {
            self.apply(edit);
        }
    }

    /// Apply an edit as one undo step.
    pub fn apply(&mut self, edit: Edit) {
        self.apply_edit(edit, None);
        self.focus_text = true;
    }

    /// A burst of typing is one undo step, including in the HTML design view.
    pub fn apply_typing(&mut self, edit: Edit, time: f64) {
        self.apply_edit(edit, Some(time));
    }

    fn apply_edit(&mut self, edit: Edit, time: Option<f64>) {
        if self
            .history
            .replace(&mut self.text, edit.range, edit.text, time)
        {
            self.changed();
        }
        self.set_cursor(edit.selection);
    }

    fn changed(&mut self) {
        self.sidebar.text_changed();
        self.generation = self.generation.wrapping_add(1);
        // Undoing to a known save point does not require comparing every byte.
        // Otherwise still recognize manually retyping the original contents.
        self.saved.text_changed = (!self.history.at_saved_step() && self.text != self.saved.text)
            || self.history.lines() != self.saved.mixed.as_ref();
    }

    fn undo(&mut self, redo: bool) -> bool {
        let Some(caret) = self.history.restore(&mut self.text, redo) else {
            return false;
        };
        self.changed();
        self.set_cursor(Selection::caret(caret));
        true
    }

    fn undo_redo_available(&self) -> (bool, bool) {
        self.history.available()
    }

    fn markdown(&self) -> bool {
        self.kind == Kind::Markdown
    }

    /// Run a command by id: the host's quick controls, the ribbon and shortcuts all use these.
    pub fn command(&mut self, id: &str, params: Value) -> Result<Value, String> {
        self.notice = None;
        let selection = self.selection();
        let text = self.text.as_str();
        let markdown = self.markdown();
        let wrap = |app: &mut Self, before: &str, after: &str| {
            app.apply(edit::toggle_wrap(&app.text, selection, before, after));
        };
        match id {
            "edit.undo" => {
                self.undo(false);
            }
            "edit.redo" => {
                self.undo(true);
            }
            "edit.selectAll" => self.select(Selection::new(0, self.text.len())),
            "edit.find" => {
                let range = selection.range();
                let current = self.find.current.and_then(|i| self.find.matches.get(i));
                // Switching between Find and Replace must not narrow the
                // original scope to the match selected by the search bar.
                let keep = self.find.open
                    && self.find.goto.is_none()
                    && (self.find.in_selection || current.as_ref() == Some(&range));
                if !keep {
                    self.find.in_selection = false;
                    let selected = &self.text[range.clone()];
                    self.history
                        .set_bookmark((!range.is_empty()).then_some(range));
                    // Avoid putting a whole file in a single-line field.
                    if !selected.is_empty() && selected.len() <= 4096 && !selected.contains('\n') {
                        self.find.query = selected.to_owned();
                    }
                }
                self.find.open = true;
                self.find.replace = false;
                self.find.goto = None;
                self.find.focus = true;
            }
            "edit.replace" => {
                self.command("edit.find", json!({}))?;
                self.find.replace = true;
            }
            "edit.findNext" | "edit.findPrevious" => self.find_step(id == "edit.findNext"),
            "edit.goToLine" => {
                if let Some(line) = params.get("line").and_then(Value::as_u64) {
                    let index =
                        |value: u64| usize::try_from(value.saturating_sub(1)).unwrap_or(usize::MAX);
                    let column = params.get("column").and_then(Value::as_u64).unwrap_or(1);
                    self.jump_to_position(index(line), index(column));
                } else {
                    self.clear_find_scope();
                    self.find.open = true;
                    self.find.goto = Some(String::new());
                    self.find.focus = true;
                }
            }
            "edit.indent" => self.apply(edit::indent(text, selection, &self.indent)),
            "edit.outdent" => self.apply(edit::outdent(text, selection, &self.indent)),
            "edit.toggleComment" => {
                let marker = if markdown {
                    Some("<!--")
                } else {
                    self.language.comment
                };
                match marker {
                    Some("<!--") => wrap(self, "<!-- ", " -->"),
                    Some(marker) => self.apply(edit::toggle_comment(text, selection, marker)),
                    None => return Err(self.tr("此语言没有行注释").into()),
                }
            }
            "edit.moveLineUp" | "edit.moveLineDown" => {
                if let Some(edit) = edit::move_lines(
                    text,
                    selection,
                    if id == "edit.moveLineUp" { -1 } else { 1 },
                ) {
                    self.apply(edit);
                }
            }
            "edit.duplicateLine" => self.apply(edit::duplicate_lines(text, selection)),
            "edit.deleteLine" => self.apply(edit::delete_lines(text, selection)),
            "format.bold" => wrap(self, "**", "**"),
            "format.italic" => wrap(self, "*", "*"),
            "format.strike" => wrap(self, "~~", "~~"),
            "format.highlight" => wrap(self, "==", "=="),
            "format.code" => wrap(self, "`", "`"),
            "format.link" => self.apply(edit::insert_link(text, selection)),
            "format.wikilink" => wrap(self, "[[", "]]"),
            "format.heading" => {
                let level = params
                    .get("level")
                    .and_then(Value::as_u64)
                    .unwrap_or(1)
                    .clamp(0, 6) as u8;
                let block = if level == 0 {
                    edit::Block::Paragraph
                } else {
                    edit::Block::Heading(level)
                };
                self.apply(edit::set_block(text, selection, block));
            }
            "format.paragraph" => {
                self.apply(edit::set_block(text, selection, edit::Block::Paragraph))
            }
            "format.bullet" => self.apply(edit::set_block(text, selection, edit::Block::Bullet)),
            "format.numbered" => {
                self.apply(edit::set_block(text, selection, edit::Block::Numbered))
            }
            "format.task" => self.apply(edit::set_block(text, selection, edit::Block::Task)),
            "format.quote" => self.apply(edit::set_block(text, selection, edit::Block::Quote)),
            "insert.codeBlock" => {
                let range = selection.range();
                let inner = &text[range.clone()];
                let lead = if edit::line_start(text, range.start) == range.start {
                    ""
                } else {
                    "\n"
                };
                let block = format!(
                    "{lead}```\n{inner}{}```\n",
                    if inner.is_empty() || inner.ends_with('\n') {
                        ""
                    } else {
                        "\n"
                    }
                );
                let caret = range.start + lead.len() + 3;
                self.apply(Edit {
                    range,
                    text: block,
                    selection: Selection::caret(caret),
                });
            }
            "insert.table" => {
                let range = selection.range();
                let lead = if edit::line_start(text, range.start) == range.start {
                    ""
                } else {
                    "\n"
                };
                let table =
                    format!("{lead}| 列 1 | 列 2 | 列 3 |\n| --- | --- | --- |\n|  |  |  |\n");
                let caret = range.start + lead.len() + 2;
                self.apply(Edit {
                    range,
                    text: table,
                    selection: Selection::new(caret, caret + "列 1".len()),
                });
            }
            "insert.rule" => {
                let range = selection.range();
                let lead = if edit::line_start(text, range.start) == range.start {
                    ""
                } else {
                    "\n"
                };
                let rule = format!("{lead}\n---\n\n");
                let caret = range.start + rule.len();
                self.apply(Edit {
                    range,
                    text: rule,
                    selection: Selection::caret(caret),
                });
            }
            "format.json" | "format.jsonMinify" => {
                let indent = (id == "format.json")
                    .then_some(self.indent.as_str())
                    .map(str::to_owned);
                let formatted = edit::format_json(text, indent.as_deref())?;
                self.apply(Edit {
                    range: 0..text.len(),
                    text: formatted,
                    selection: Selection::caret(0),
                });
            }
            "view.mode" => {
                self.view = match params.get("value").and_then(Value::as_str) {
                    Some("source") => View::Source,
                    Some("reading") => View::Reading,
                    _ => View::Live,
                };
            }
            "view.wrap" => {
                self.wrap = params
                    .get("value")
                    .and_then(Value::as_bool)
                    .unwrap_or(!self.wrap)
            }
            "view.lineNumbers" => {
                self.line_numbers = params
                    .get("value")
                    .and_then(Value::as_bool)
                    .unwrap_or(!self.line_numbers)
            }
            "view.outline" => {
                let show = params
                    .get("value")
                    .and_then(Value::as_bool)
                    .unwrap_or(self.sidebar.pane != Some(sidebar::Pane::Outline));
                let pane = if show {
                    Some(sidebar::Pane::Outline)
                } else {
                    self.sidebar.pane.filter(|p| *p != sidebar::Pane::Outline)
                };
                sidebar::set_pane(self, pane);
            }
            "view.sidebar" => {
                // `{"pane": "files"}` shows a pane, `{"pane": null}` closes the sidebar, and no
                // pane toggles the last one.
                let pane = match params.get("pane") {
                    Some(Value::String(name)) => {
                        Some(sidebar::Pane::from_name(name).ok_or(self.tr("未知侧栏"))?)
                    }
                    Some(Value::Null) => None,
                    _ => match self.sidebar.pane {
                        Some(_) => None,
                        None => Some(sidebar::Pane::Files),
                    },
                };
                if params.get("toggle").and_then(Value::as_bool) == Some(true)
                    && pane.is_some()
                    && pane == self.sidebar.pane
                {
                    sidebar::set_pane(self, None);
                } else {
                    sidebar::set_pane(self, pane);
                }
            }
            "edit.sortLines" => {
                let descending = params.get("descending").and_then(Value::as_bool) == Some(true);
                self.apply_some(tools::sort_lines(text, selection, descending));
            }
            "edit.uniqueLines" => self.apply_some(tools::unique_lines(text, selection)),
            "edit.reverseLines" => self.apply_some(tools::reverse_lines(text, selection)),
            "edit.joinLines" => self.apply_some(tools::join_lines(text, selection)),
            "edit.upperCase" => {
                self.apply_some(tools::change_case(text, selection, tools::Case::Upper))
            }
            "edit.lowerCase" => {
                self.apply_some(tools::change_case(text, selection, tools::Case::Lower))
            }
            "edit.titleCase" => {
                self.apply_some(tools::change_case(text, selection, tools::Case::Title))
            }
            "edit.trimTrailing" => self.apply_some(tools::trim_trailing(text, selection, markdown)),
            "edit.indentToSpaces" | "edit.indentToTabs" => {
                let width = if self.indent == "\t" {
                    4
                } else {
                    self.indent.len().max(1)
                };
                let to_tabs = id == "edit.indentToTabs";
                self.apply_some(tools::convert_indent(text, selection, to_tabs, width));
                self.indent = if to_tabs {
                    "\t".into()
                } else {
                    " ".repeat(width)
                };
            }
            "insert.footnote" => self.apply(tools::insert_footnote(text, selection)),
            "insert.callout" => {
                let kind = params.get("kind").and_then(Value::as_str).unwrap_or("note");
                let title = params.get("title").and_then(Value::as_str).unwrap_or("");
                self.apply(tools::insert_callout(text, selection, kind, title));
            }
            "insert.math" => self.apply(edit::toggle_wrap(text, selection, "$", "$")),
            "insert.mathBlock" => self.apply(tools::insert_math_block(text, selection)),
            "insert.image" => {
                let placeholder = self.tr("图片路径");
                self.apply(tools::insert_image(text, selection, placeholder));
            }
            "insert.date" | "insert.time" | "insert.dateTime" => {
                let now = chrono::Local::now();
                let format = match id {
                    "insert.date" => "%Y-%m-%d",
                    "insert.time" => "%H:%M",
                    _ => "%Y-%m-%d %H:%M",
                };
                let stamp = now.format(format).to_string();
                let range = selection.range();
                let caret = range.start + stamp.len();
                self.apply(Edit {
                    range,
                    text: stamp,
                    selection: Selection::caret(caret),
                });
            }
            "insert.properties" => {
                let title = self
                    .path
                    .as_deref()
                    .and_then(Path::file_stem)
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let date = chrono::Local::now().format("%Y-%m-%d").to_string();
                let edit = tools::properties(text, &title, &date);
                if edit.text.is_empty() {
                    self.select(edit.selection);
                } else {
                    self.apply(edit);
                }
            }
            "view.focus" => {
                self.focus_mode = params
                    .get("value")
                    .and_then(Value::as_bool)
                    .unwrap_or(!self.focus_mode)
            }
            "view.typewriter" => {
                self.typewriter = params
                    .get("value")
                    .and_then(Value::as_bool)
                    .unwrap_or(!self.typewriter)
            }
            "palette.commands" => palette::open(self, palette::Mode::Commands),
            "palette.files" => palette::open(self, palette::Mode::Files),
            "edit.searchFolder" => {
                if let Some(query) = params.get("query").and_then(Value::as_str) {
                    sidebar::set_query(self, query.to_owned());
                } else if !selection.is_empty()
                    && let Some(selected) = text
                        .get(selection.range())
                        .filter(|t| t.len() <= 4096 && !t.contains('\n'))
                {
                    sidebar::set_query(self, selected.to_owned());
                }
                sidebar::set_pane(self, Some(sidebar::Pane::Search));
            }
            "view.zoomIn" => self.font_size = (self.font_size + 1.0).min(32.0),
            "view.zoomOut" => self.font_size = (self.font_size - 1.0).max(9.0),
            "view.zoomReset" => self.font_size = if markdown { 15.0 } else { 13.0 },
            "file.lineEnding" => {
                let value = params.get("value").and_then(Value::as_str);
                self.format.line_ending = match value {
                    Some("mixed") if self.history.lines().is_some() => {
                        self.saved.format.line_ending
                    }
                    Some("cr") => file::LineEnding::Cr,
                    Some("crlf") => file::LineEnding::CrLf,
                    Some("lf") => file::LineEnding::Lf,
                    _ => return Err(self.tr("不支持此换行符").into()),
                };
                self.saved.normalize_lines = self.history.lines().is_some()
                    && value != Some("mixed")
                    && self.history.uniform() != Some(self.format.line_ending);
                if !self.saved.normalize_lines && self.history.lines().is_some() {
                    self.format.line_ending = self.saved.format.line_ending;
                }
            }
            "file.encoding" => {
                let previous = self.format;
                let label = params
                    .get("value")
                    .and_then(Value::as_str)
                    .unwrap_or("utf-8");
                self.format.encoding =
                    file::TextEncoding::from_label(label).ok_or(self.tr("不支持此编码"))?;
                self.format.bom = matches!(
                    self.format.encoding,
                    file::TextEncoding::Utf16Le | file::TextEncoding::Utf16Be
                ) || (self.format.encoding == file::TextEncoding::Utf8
                    && params.get("bom").and_then(Value::as_bool).unwrap_or(false));
                if matches!(self.format.encoding, file::TextEncoding::Legacy(_))
                    && let Err(error) = file::encode(&self.text, self.format)
                {
                    self.format = previous;
                    return Err(self.tr(&error).to_owned());
                }
            }
            "language.set" => {
                let name = params.get("value").and_then(Value::as_str).unwrap_or("");
                self.language = Language::by_name(name).ok_or(self.tr("不支持此语言"))?;
            }
            "file.open" | "file.new" | "file.save" | "file.saveAs" | "file.print"
            | "file.exportPdf" => {
                self.host_commands.push((id.to_owned(), params));
            }
            _ => return Err(format!("{}:{id}", self.tr("未知命令"))),
        }
        Ok(Value::Null)
    }

    fn find_step(&mut self, forward: bool) {
        self.refresh_matches();
        if self.find.matches.is_empty() {
            return;
        }
        let selection = self.selection().range();
        // The matches are ordered and non-overlapping. A fresh caret on a
        // match selects it, while a selected match advances to the next one.
        let matches = &self.find.matches;
        let index = if forward {
            matches.starting_at_or_after(selection.end) % matches.len()
        } else {
            matches
                .ended_by(selection.start)
                .checked_sub(1)
                .unwrap_or(matches.len() - 1)
        };
        self.find.current = Some(index);
        let m = matches.get(index).expect("wrapped within the match count");
        self.select(Selection::new(m.start, m.end));
    }

    fn clear_find_scope(&mut self) {
        self.history.set_bookmark(None);
        self.find.in_selection = false;
        self.find.matches = Default::default();
        self.find.current = None;
        self.find.searched = None;
    }

    fn search_bounds(&self) -> Range<usize> {
        if self.find.in_selection {
            // A collapsed or missing range must never turn Replace All into
            // a whole-document edit.
            self.history.bookmark().unwrap_or_default()
        } else {
            0..self.text.len()
        }
    }

    fn refresh_matches(&mut self) {
        let bounds = self.search_bounds();
        let find = &mut self.find;
        if find.searched.as_ref().is_some_and(|last| {
            last.generation == self.generation
                && last.query == find.query
                && last.match_case == find.match_case
                && last.whole_word == find.whole_word
                && last.bounds == bounds
        }) {
            return;
        }
        // Release the previous index before building another large one.
        find.matches = Default::default();
        find.matches = matches::Matches::search(
            &self.text,
            bounds.clone(),
            &find.query,
            find.match_case,
            find.whole_word,
        );
        find.current = None;
        find.searched = Some(Searched {
            generation: self.generation,
            query: find.query.clone(),
            match_case: find.match_case,
            whole_word: find.whole_word,
            bounds,
        });
    }

    fn replace_current(&mut self) {
        self.refresh_matches();
        let selection = self.selection().range();
        let matches = &self.find.matches;
        if matches
            .get(matches.starting_at_or_after(selection.start))
            .as_ref()
            == Some(&selection)
        {
            let replacement = self.find.replacement.clone();
            let end = selection.start + replacement.len();
            self.apply(Edit {
                range: selection,
                text: replacement,
                selection: Selection::caret(end),
            });
        }
        self.find_step(true);
    }

    fn replace_all(&mut self) -> Result<usize, String> {
        self.refresh_matches();
        let Some(bounds) = self.find.matches.span() else {
            return Ok(0);
        };
        let limit = file::MAX_BYTES.max(self.text.len()) - (self.text.len() - bounds.len());
        let count = self.find.matches.len();
        let replacements = self.find.replacement.len().saturating_mul(count);
        if replacements > limit {
            return Err(self.tr("替换结果过大，未修改文档").into());
        }
        let mut out = String::with_capacity(bounds.len().max(replacements));
        let mut at = bounds.start;
        let mut remaining = limit - replacements;
        for m in self.find.matches.iter_from(0) {
            let unchanged = &self.text[at..m.start];
            if unchanged.len() > remaining {
                return Err(self.tr("替换结果过大，未修改文档").into());
            }
            remaining -= unchanged.len();
            out.push_str(unchanged);
            out.push_str(&self.find.replacement);
            at = m.end;
        }
        debug_assert_eq!(at, bounds.end);
        self.apply(Edit {
            selection: Selection::caret(bounds.start),
            range: bounds,
            text: out,
        });
        Ok(count)
    }

    // ---- The host's editor contract -------------------------------------------------------

    fn bind_context(&mut self, ctx: &egui::Context) {
        self.ctx = Some(ctx.clone());
        if let Some(selection) = self.pending_selection.take() {
            self.set_cursor(selection);
        }
    }

    pub fn hosted_logic(&mut self, ctx: &egui::Context) {
        self.bind_context(ctx);
        ui::ensure_fonts(ctx);
    }

    pub fn hosted_ui(&mut self, ui: &mut egui::Ui) {
        self.bind_context(ui.ctx());
        ui::show(self, ui);
    }

    pub fn hosted_command(&mut self, id: &str, params: Value) -> Result<Value, String> {
        self.command(id, params)
    }

    pub fn hosted_flush(&mut self) -> Result<(), String> {
        Ok(())
    }

    pub fn hosted_dirty(&self) -> bool {
        self.dirty()
    }

    pub fn hosted_save(&mut self, path: &Path) -> Result<(), String> {
        self.save(path)
    }

    pub fn hosted_deactivate(&mut self, ctx: &egui::Context) -> Result<(), String> {
        self.cache.release_layout();
        self.sidebar.reset_folder();
        ctx.memory_mut(|memory| {
            if memory.has_focus(self.text_id()) {
                memory.surrender_focus(self.text_id());
            }
        });
        self.focus_text = true;
        Ok(())
    }

    pub fn hosted_blocks_host_navigation(&self) -> bool {
        // The palette owns the keyboard while it is open.
        self.palette.is_some()
    }
}

impl weave_ribbon::HostedRibbon for TextApp {
    fn ribbon_tabs(&self, _ctx: &egui::Context) -> weave_ribbon::Tabs {
        let mut tabs = vec![weave_ribbon::Tab::new("home", self.tr("开始"))];
        if self.markdown() {
            tabs.push(weave_ribbon::Tab::new("insert", self.tr("插入")));
        }
        tabs.push(weave_ribbon::Tab::new("view", self.tr("视图")));
        weave_ribbon::Tabs {
            tabs,
            active: self.ribbon_tab.clone(),
        }
    }

    fn ribbon_event(&mut self, event: weave_ribbon::Event) {
        match event {
            weave_ribbon::Event::Clicked(id) => {
                self.ribbon_tab = Some(id);
            }
            weave_ribbon::Event::DoubleClicked(id) => {
                self.ribbon_tab = if self.ribbon_tab.as_deref() == Some(&id) {
                    None
                } else {
                    Some(id)
                };
            }
        }
    }

    fn undo_redo(&self) -> (bool, bool) {
        self.undo_redo_available()
    }
}

/// Byte offset of the `index`-th character (clamped to the end).
pub fn byte_of_char(text: &str, index: usize) -> usize {
    text.char_indices()
        .nth(index)
        .map_or(text.len(), |(i, _)| i)
}

/// Character index of byte offset `at`.
pub fn char_of_byte(text: &str, at: usize) -> usize {
    text[..text.floor_char_boundary(at)].chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_and_saving_without_edits_keeps_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        let bytes = b"{\r\n  \"a\": 1\r\n}\r\n";
        std::fs::write(&path, bytes).unwrap();
        let mut app = TextApp::open(Kind::PlainText, &path).unwrap();
        assert_eq!(app.language().name, "JSON");
        assert_eq!(app.text(), "{\n  \"a\": 1\n}\n");
        assert!(!app.dirty());
        let out = dir.path().join("b.json");
        app.save(&out).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), bytes);
        assert_eq!(app.path(), Some(out.as_path()));
    }

    #[test]
    fn mixed_endings_survive_save_as_undo_and_encoding_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        for encoding in [
            file::TextEncoding::Utf8,
            file::TextEncoding::Utf16Be,
            file::TextEncoding::Utf16Le,
        ] {
            let bytes = file::encode(
                "首行\r\nmiddle\nend\r\n",
                Format {
                    encoding,
                    bom: true,
                    line_ending: file::LineEnding::Lf,
                },
            )
            .unwrap();
            let mut app = TextApp::from_bytes(Kind::PlainText, "a.txt", &bytes).unwrap();
            let out = dir.path().join("saved.txt");
            assert_eq!(app.text(), "首行\nmiddle\nend\n");
            app.save(&out).unwrap();
            assert_eq!(std::fs::read(&out).unwrap(), bytes);
            app.apply(Edit {
                range: 0..3,
                text: "头".into(),
                selection: Selection::caret(3),
            });
            assert!(app.dirty());
            assert!(app.undo(false));
            assert!(!app.dirty());
            assert_eq!(app.bytes().unwrap(), bytes);
            app.command("file.encoding", json!({"value": "utf8"}))
                .unwrap();
            assert!(app.dirty());
            let label = encoding.label().replace(' ', "");
            app.command("file.encoding", json!({"value": label, "bom": true}))
                .unwrap();
            assert!(!app.dirty());
            assert_eq!(app.bytes().unwrap(), bytes);
            app.command("file.lineEnding", json!({"value": "lf"}))
                .unwrap();
            assert!(app.dirty());
            app.save(&out).unwrap();
            assert!(!app.dirty());
            let saved = std::fs::read(&out).unwrap();
            assert_eq!(saved, file::encode(app.text(), app.format()).unwrap());
            assert_eq!(saved, app.bytes().unwrap());
        }
    }

    #[test]
    fn mixed_edits_and_recovery_keep_separators_until_explicit_conversion() {
        let original = "甲\r\nb\nc\rd\n";
        for encoding in [
            file::TextEncoding::Utf8,
            file::TextEncoding::Utf16Le,
            file::TextEncoding::Utf16Be,
        ] {
            let encode = |text| {
                file::encode(
                    text,
                    Format {
                        encoding,
                        bom: true,
                        line_ending: file::LineEnding::Lf,
                    },
                )
                .unwrap()
            };
            let mut app =
                TextApp::from_bytes(Kind::Markdown, "notes.md", &encode(original)).unwrap();
            assert_eq!(app.text(), "甲\nb\nc\nd\n");
            assert!(app.mixed_lines().is_some());
            app.apply(Edit {
                range: 0..3,
                text: "乙".into(),
                selection: Selection::caret(3),
            });
            let expected = encode("乙\r\nb\nc\rd\n");
            assert_eq!(app.bytes().unwrap(), expected);
            let draft = app.recovery_snapshot();
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("notes.md");
            app.save(&file).unwrap();
            assert_eq!(std::fs::read(&file).unwrap(), expected);
            assert_eq!(app.bytes().unwrap(), expected);
            assert!(!app.dirty());
            app.command("file.lineEnding", json!({"value":"lf"}))
                .unwrap();
            assert!(app.dirty());
            assert_eq!(app.bytes().unwrap(), encode("乙\nb\nc\nd\n"));
            assert!(app.save_with(&file, |_, _| Err("busy".into())).is_err());
            assert!(app.dirty());
            app.command("file.lineEnding", json!({"value":"mixed"}))
                .unwrap();
            assert!(!app.dirty());
            assert_eq!(app.bytes().unwrap(), expected);
            app.command("file.lineEnding", json!({"value":"cr"}))
                .unwrap();
            app.save(&file).unwrap();
            assert!(!app.dirty());
            assert!(app.mixed_lines().is_none());
            assert_eq!(std::fs::read(&file).unwrap(), encode("乙\rb\rc\rd\r"));
            assert_eq!(draft().unwrap(), expected);
            assert_eq!(
                TextApp::open(Kind::Markdown, &file).unwrap().text(),
                app.text()
            );
        }
    }

    #[test]
    fn inserting_and_removing_rows_keeps_the_suffix_in_saves_and_late_snapshots() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        let mut app =
            TextApp::from_bytes(Kind::PlainText, "a.txt", b"A\r\nB\nC\rD\r\nend").unwrap();
        app.apply(Edit {
            range: 2..4,
            text: String::new(),
            selection: Selection::caret(2),
        });
        let expected = b"A\r\nC\rD\r\nend";
        let draft = app.recovery_snapshot();
        assert!(app.save_with(&file, |_, _| Err("busy".into())).is_err());
        assert!(app.dirty());
        assert_eq!(app.bytes().unwrap(), expected);
        app.save(&file).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), expected);
        assert_eq!(app.bytes().unwrap(), expected);
        app.apply(Edit {
            range: 2..2,
            text: "new\n".into(),
            selection: Selection::caret(6),
        });
        let second = app.recovery_snapshot();
        app.save(&file).unwrap();
        assert_eq!(draft().unwrap(), expected);
        let updated = b"A\r\nnew\r\nC\rD\r\nend";
        assert_eq!(second().unwrap(), updated);
        assert_eq!(std::fs::read(&file).unwrap(), updated);
        assert_eq!(app.bytes().unwrap(), updated);
        assert_eq!(
            TextApp::open(Kind::PlainText, &file).unwrap().text(),
            app.text()
        );
    }

    #[test]
    fn deleting_repeated_lines_and_saving_each_revision_preserves_the_exact_endings() {
        let styles = ["\n", "\r", "\r\n"];
        let path = Path::new("a.txt");
        for a in styles {
            for b in styles {
                for c in styles {
                    let rows = [format!("a{a}"), format!("a{b}"), format!("a{c}")];
                    let original = rows.concat();
                    for start in 0..3 {
                        for end in start + 1..=3 {
                            let mut app =
                                TextApp::from_bytes(Kind::PlainText, "a.txt", original.as_bytes())
                                    .unwrap();
                            let expected = rows[..start].concat() + &rows[end..].concat();
                            app.apply(Edit {
                                range: start * 2..end * 2,
                                text: String::new(),
                                selection: Selection::caret(start * 2),
                            });
                            let draft = app.recovery_snapshot();
                            for (text, redo) in [
                                (&expected, None),
                                (&original, Some(false)),
                                (&expected, Some(true)),
                            ] {
                                if let Some(redo) = redo {
                                    assert!(app.undo(redo));
                                }
                                assert!(app.dirty());
                                app.save_with(path, |_, data| {
                                    assert_eq!(
                                        data,
                                        text.as_bytes(),
                                        "{original:?} rows {start}..{end} redo {redo:?}"
                                    );
                                    Ok(())
                                })
                                .unwrap();
                                assert_eq!(app.bytes().unwrap(), text.as_bytes());
                                assert!(!app.dirty());
                            }
                            assert_eq!(draft().unwrap(), expected.as_bytes());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn explicit_conversion_only_retires_separator_history_when_it_succeeds() {
        let mut app =
            TextApp::from_bytes(Kind::PlainText, "a.txt", b"A\r\nB\nC\rD\r\nend").unwrap();
        let path = Path::new("a.txt");
        app.apply(Edit {
            range: 2..6,
            text: String::new(),
            selection: Selection::caret(2),
        });
        app.save_with(path, |_, _| Ok(())).unwrap();
        assert_eq!(app.bytes().unwrap(), b"A\r\nD\r\nend");
        assert!(app.mixed_lines().is_none());
        assert_eq!(app.format().line_ending, file::LineEnding::CrLf);
        app.command("file.lineEnding", json!({"value":"crlf"}))
            .unwrap();
        assert!(!app.dirty());
        app.command("file.lineEnding", json!({"value":"lf"}))
            .unwrap();
        assert!(app.save_with(path, |_, _| Err("disk full".into())).is_err());
        app.command("file.lineEnding", json!({"value":"mixed"}))
            .unwrap();
        assert!(!app.dirty());
        assert!(app.undo(false));
        assert_eq!(app.bytes().unwrap(), b"A\r\nB\nC\rD\r\nend");
        assert!(app.mixed_lines().is_some());
        app.command("file.lineEnding", json!({"value":"cr"}))
            .unwrap();
        app.save_with(path, |_, _| Ok(())).unwrap();
        assert!(app.undo(true));
        assert_eq!(app.bytes().unwrap(), b"A\rD\rend");
        assert!(app.undo(false));
        assert_eq!(app.bytes().unwrap(), b"A\rB\rC\rD\rend");
        assert!(!app.dirty());
    }

    #[test]
    fn shortened_mixed_file_uses_the_last_surviving_separator_on_append() {
        let mut app = TextApp::from_bytes(Kind::PlainText, "a.txt", b"a\rb\nc\r\n").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        app.apply(Edit {
            range: 2..6,
            text: String::new(),
            selection: Selection::caret(2),
        });
        app.save(&file).unwrap();
        assert_eq!(app.bytes().unwrap(), b"a\r");
        assert!(app.mixed_lines().is_none());
        app.apply(Edit {
            range: 2..2,
            text: "extra\n".into(),
            selection: Selection::caret(8),
        });
        assert_eq!(app.bytes().unwrap(), b"a\rextra\r");
    }

    #[test]
    fn failed_save_keeps_original_file_and_history() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("original.txt");
        std::fs::write(&path, "original").unwrap();
        let permissions = path.metadata().unwrap().permissions();
        let mut readonly = permissions.clone();
        readonly.set_readonly(true);
        std::fs::set_permissions(&path, readonly).unwrap();
        let mut app = TextApp::open(Kind::PlainText, &path).unwrap();
        app.apply(Edit {
            range: 0..8,
            text: "changed".into(),
            selection: Selection::caret(7),
        });
        assert!(app.save(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        std::fs::set_permissions(&path, permissions).unwrap();
        assert!(app.dirty());
        assert_eq!(app.text(), "changed");
        assert!(app.undo(false));
        assert!(!app.dirty());
        assert_eq!(app.text(), "original");
    }

    #[test]
    fn dirty_state_tracks_save_points_without_missing_a_same_length_branch() {
        let mut app = TextApp::from_bytes(Kind::PlainText, "a.txt", b"cat\r\nand\ndog").unwrap();
        let replace = |word: &str| Edit {
            range: 0..3,
            text: word.into(),
            selection: Selection::caret(3),
        };
        app.apply(replace("fox"));
        app.save_with(Path::new("a.txt"), |_, bytes| {
            assert_eq!(bytes, b"fox\r\nand\ndog");
            Ok(())
        })
        .unwrap();
        assert!(!app.dirty());
        assert!(app.undo(false));
        assert!(app.dirty());
        assert!(app.undo(true));
        assert!(!app.dirty());
        assert!(app.undo(false));
        app.apply(replace("hen"));
        assert!(app.dirty());
        assert!(!app.undo(true));
        assert!(
            app.save_with(Path::new("a.txt"), |_, _| Err("busy".into()))
                .is_err()
        );
        assert!(app.dirty());
        app.apply(replace("fox"));
        assert!(!app.dirty());
        assert_eq!(app.bytes().unwrap(), b"fox\r\nand\ndog");
        app.command("file.encoding", json!({"value":"utf-8", "bom":true}))
            .unwrap();
        assert!(app.dirty());
        app.apply(replace("cat"));
        assert!(app.undo(false));
        assert!(
            app.dirty(),
            "a text undo should not clear an encoding change"
        );
    }

    #[test]
    fn save_and_recovery_are_explicit_typing_boundaries() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = TextApp::new(Kind::PlainText);
        app.mark_unsaved();
        let edit = |at| Edit {
            range: at..at,
            text: "a".into(),
            selection: Selection::caret(at + 1),
        };
        app.apply_typing(edit(0), 0.0);
        assert!(app.undo(false));
        assert!(app.dirty());
        app.apply_typing(edit(0), 0.2);
        app.save(&dir.path().join("a.txt")).unwrap();
        assert!(!app.dirty());
        app.apply_typing(edit(1), 0.3);
        assert!(app.undo(false));
        assert_eq!(app.text(), "a");
        assert!(!app.dirty());
    }

    #[test]
    fn commands_edit_and_mark_dirty() {
        let mut app = TextApp::from_bytes(Kind::Markdown, "a.md", b"word").unwrap();
        app.command("format.heading", json!({"level": 2})).unwrap();
        assert_eq!(app.text(), "## word");
        assert!(app.dirty());
        app.command("format.json", json!({})).unwrap_err();
        let mut app = TextApp::from_bytes(Kind::PlainText, "a.json", b"{\"a\":[1,2]}").unwrap();
        app.command("format.json", json!({})).unwrap();
        assert_eq!(
            app.text(),
            "{\n    \"a\": [\n        1,\n        2\n    ]\n}"
        );
        assert!(app.command("nope", json!({})).is_err());
        app.command("file.save", json!({})).unwrap();
        assert_eq!(app.take_host_commands().len(), 1);
    }

    #[test]
    fn undo_and_redo_without_a_window() {
        let mut app = TextApp::from_bytes(Kind::PlainText, "a.txt", b"one").unwrap();
        assert_eq!(app.undo_redo_available(), (false, false));
        app.apply(Edit {
            range: 3..3,
            text: " two".into(),
            selection: Selection::caret(7),
        });
        app.apply(Edit {
            range: 0..3,
            text: "1".into(),
            selection: Selection::caret(1),
        });
        assert_eq!(app.undo_redo_available(), (true, false));
        app.command("edit.undo", json!({})).unwrap();
        assert_eq!(app.text(), "one two");
        app.command("edit.undo", json!({})).unwrap();
        assert_eq!(app.text(), "one");
        assert!(!app.dirty());
        assert_eq!(app.undo_redo_available(), (false, true));
        app.command("edit.redo", json!({})).unwrap();
        assert_eq!(app.text(), "one two");
        // Typing groups into steps through the same history.
        app.apply_typing(
            Edit {
                range: 7..7,
                text: "!".into(),
                selection: Selection::caret(8),
            },
            100.0,
        );
        app.apply_typing(
            Edit {
                range: 8..8,
                text: "?".into(),
                selection: Selection::caret(9),
            },
            100.5,
        );
        app.command("edit.undo", json!({})).unwrap();
        assert_eq!(app.text(), "one two");
        assert!(app.undo(true));
        assert_eq!(app.text(), "one two!?");
    }

    #[test]
    fn scoped_replace_updates_only_the_selection_in_a_mixed_ending_document() {
        let input = "猫 before\r\n猫一\n猫二\r猫 after";
        let mut app = TextApp::from_bytes(Kind::PlainText, "scope.txt", input.as_bytes()).unwrap();
        let start = app.text().find("猫一").unwrap();
        let end = app.text().find("\n猫 after").unwrap();
        app.select(Selection::new(end, start));
        app.command("edit.replace", Value::Null).unwrap();
        app.find.in_selection = true;
        app.find.query = "猫".into();
        app.find.replacement = "海豚🐬".into();
        app.find_step(true);
        assert_eq!(app.find.matches.len(), 2);
        assert_eq!(app.selection().range(), start..start + 3);
        app.command("edit.find", Value::Null).unwrap();
        assert_eq!(app.search_bounds(), start..end);
        app.replace_current();
        assert_eq!(app.find.matches.len(), 1);
        assert_eq!(&app.text()[app.search_bounds()], "海豚🐬一\n猫二");
        assert_eq!(app.replace_all().unwrap(), 1);
        let expected = "猫 before\r\n海豚🐬一\n海豚🐬二\r猫 after";
        assert_eq!(app.bytes().unwrap(), expected.as_bytes());
        assert_eq!(app.replace_all().unwrap(), 0);
        for _ in 0..2 {
            assert!(app.undo(false));
        }
        assert!(!app.dirty());
        assert_eq!(app.search_bounds(), start..end);
        assert_eq!(app.bytes().unwrap(), input.as_bytes());
        for _ in 0..2 {
            assert!(app.undo(true));
        }
        assert_eq!(app.bytes().unwrap(), expected.as_bytes());
        assert_eq!(&app.text()[app.search_bounds()], "海豚🐬一\n海豚🐬二");
    }

    #[test]
    fn empty_scope_never_expands_to_the_whole_document() {
        let mut app = TextApp::from_bytes(Kind::Markdown, "doc.md", b"x xxx x").unwrap();
        app.select(Selection::new(2, 5));
        app.command("edit.replace", Value::Null).unwrap();
        app.find.in_selection = true;
        app.find.query = "x".into();
        assert_eq!(app.replace_all().unwrap(), 3);
        assert_eq!(app.text(), "x  x");
        assert_eq!(app.search_bounds(), 2..2);
        assert_eq!(app.replace_all().unwrap(), 0);
        app.history.set_bookmark(None);
        assert_eq!(app.replace_all().unwrap(), 0);
        app.clear_find_scope();
        app.refresh_matches();
        assert_eq!(app.find.matches.len(), 2);
    }

    #[test]
    fn replace_all_limits_history_to_the_changed_span_and_keeps_the_outer_lines() {
        let before = "head\r\n".repeat(10_000);
        let after = "tail\n".repeat(10_000);
        let source = format!("{before}a猫 left\r猫二\n{after}");
        let mut app = TextApp::from_bytes(Kind::PlainText, "a.txt", source.as_bytes()).unwrap();
        let start = app.text().find('猫').unwrap();
        app.find.query = "猫".into();
        app.find.replacement = "🐬".into();
        assert_eq!(app.replace_all().unwrap(), 2);
        assert_eq!(app.selection().range(), start..start);
        assert_eq!(app.bytes().unwrap(), source.replace('猫', "🐬").as_bytes());
        assert!(app.undo(false));
        assert_eq!(app.selection().head, start + "猫 left\n猫".len());
        assert_eq!(app.bytes().unwrap(), source.as_bytes());
        assert!(!app.dirty());
    }

    #[test]
    fn oversized_replacement_keeps_the_document_and_undo_stack_intact() {
        let source = "a".repeat(65_537);
        let mut app = TextApp::from_bytes(Kind::PlainText, "a.txt", source.as_bytes()).unwrap();
        app.find.query = "a".into();
        app.find.replacement = "b".repeat(1024);
        assert!(app.replace_all().is_err());
        assert_eq!(app.text(), source);
        assert!(!app.dirty());
        assert_eq!(app.undo_redo_available(), (false, false));
    }

    #[test]
    fn find_and_replace_all() {
        let mut app = TextApp::from_bytes(Kind::PlainText, "a.txt", b"cat Cat cat").unwrap();
        app.find.query = "cat".into();
        app.find.replacement = "dog".into();
        assert_eq!(app.replace_all().unwrap(), 3);
        assert_eq!(app.text(), "dog dog dog");
        app.find.match_case = true;
        app.find.query = "Dog".into();
        assert_eq!(app.replace_all().unwrap(), 0);
    }

    #[test]
    fn full_navigation_and_single_replace_with_over_a_hundred_thousand_hits() {
        let n = search::MATCH_LIMIT + 7;
        let text = "猫 ".repeat(n);
        let mut app = TextApp::from_bytes(Kind::PlainText, "a.txt", text.as_bytes()).unwrap();
        app.find.query = "猫".into();
        app.find.replacement = "dog".into();
        app.find_step(false);
        assert_eq!(app.find.matches.len(), n);
        assert_eq!(app.find.current, Some(n - 1));
        assert_eq!(app.selection().range(), text.len() - 4..text.len() - 1);
        app.find_step(true);
        assert_eq!(app.selection().range(), 0..3);
        app.select(Selection::caret(400_000));
        app.find_step(true);
        assert_eq!(app.find.current, Some(100_000));
        assert_eq!(app.selection().range(), 400_000..400_003);
        app.replace_current();
        assert_eq!(&app.text()[399_996..400_008], "猫 dog 猫 ");
        assert_eq!(app.find.matches.len(), n - 1);
        assert_eq!(app.selection().range(), 400_004..400_007);
        assert!(app.undo(false));
        app.refresh_matches();
        assert_eq!(app.find.matches.len(), n);
        assert_eq!(app.text(), text);
    }

    #[test]
    fn replace_all_handles_over_a_hundred_thousand_hits_as_one_undoable_edit() {
        let n = search::MATCH_LIMIT + 7;
        let text = "猫".repeat(n);
        let mut app = TextApp::from_bytes(Kind::PlainText, "a.txt", text.as_bytes()).unwrap();
        app.find.query = "猫".into();
        app.find.replacement = "dog".into();
        assert_eq!(app.replace_all().unwrap(), n);
        assert_eq!(app.text(), "dog".repeat(n));
        assert!(app.undo(false));
        assert_eq!(app.text(), text);
        assert!(!app.dirty());
    }

    #[test]
    fn unmarked_utf8_cannot_silently_drop_a_leading_character_or_become_binary() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("original.md");
        for insert in ["\u{feff}a", "a\0b", "\u{0007}\u{0001}"] {
            let original = b"notes\r\ntext\n";
            std::fs::write(&path, original).unwrap();
            let mut app = TextApp::from_bytes(Kind::Markdown, "original.md", original).unwrap();
            app.apply(Edit {
                range: 0..0,
                text: insert.into(),
                selection: Selection::caret(insert.len()),
            });
            let expected = format!("{insert}notes\ntext\n");
            let error = app.save(&path).unwrap_err();
            assert!(error.contains("UTF-8 BOM"), "{error}");
            assert!(app.dirty());
            assert_eq!(app.text(), expected);
            assert_eq!(std::fs::read(&path).unwrap(), original);
            assert_eq!(
                file::decode(&app.recovery_snapshot()().unwrap()).unwrap().0,
                expected
            );
            app.set_language_code("en");
            assert!(app.bytes().unwrap_err().contains("UTF-8 BOM"));
            app.command("file.encoding", json!({"value":"utf-8", "bom":true}))
                .unwrap();
            app.save(&path).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            assert_eq!(bytes, format!("\u{feff}{insert}notes\r\ntext\n").as_bytes());
            let reopened = TextApp::from_bytes(Kind::Markdown, "original.md", &bytes).unwrap();
            assert_eq!(reopened.text(), expected);
            assert!(!app.dirty());
        }
    }

    #[test]
    fn an_unencodable_merged_copy_stays_recoverable_without_touching_its_source() {
        let bytes = b"caf\xe9, fran\xe7ais, d\xe9j\xe0 vu\r\nend";
        let mut app = TextApp::from_bytes(Kind::PlainText, "price.txt", bytes).unwrap();
        app.apply(Edit {
            range: 0..0,
            text: "Local ".into(),
            selection: Selection::caret(6),
        });
        let original = app.bytes().unwrap();
        let plan = file::merge::Plan::new(
            app.saved_text().into(),
            app.text().into(),
            app.saved_text().replace("end", "采购🐦"),
        )
        .unwrap();
        let mut copy = app.merged_copy(&plan).unwrap();
        let expected = "Local café, français, déjà vu\n采购🐦";
        assert_eq!(copy.text(), expected);
        assert_eq!(copy.format(), app.format());
        assert!(copy.bytes().is_err());
        assert!(copy.dirty());
        let draft = copy.recovery_snapshot()().unwrap();
        assert_eq!(file::decode(&draft).unwrap().0, expected);
        copy.command("file.encoding", json!({"value":"utf-8","bom":true}))
            .unwrap();
        assert_eq!(
            copy.bytes().unwrap(),
            format!("\u{feff}{}", expected.replace('\n', "\r\n")).as_bytes()
        );
        assert_eq!(app.bytes().unwrap(), original);
        app.undo(false);
        assert_eq!(app.bytes().unwrap(), bytes);
    }

    #[test]
    fn an_edited_legacy_input_must_still_autodetect_as_the_same_text() {
        let original = b"caf\xe9, fran\xe7ais, d\xe9j\xe0 vu\r\n";
        let mut app = TextApp::from_bytes(Kind::PlainText, "original.txt", original).unwrap();
        assert_eq!(
            app.format().encoding,
            file::TextEncoding::Legacy(encoding_rs::WINDOWS_1252)
        );
        // These two Windows-1252 characters encode to one valid UTF-8 character.
        let text = "Ã©\n";
        app.apply(Edit {
            range: 0..app.text().len(),
            text: text.into(),
            selection: Selection::caret(0),
        });
        assert!(app.bytes().unwrap_err().contains("UTF-8"));
        assert!(app.dirty());
        assert_eq!(
            file::decode(&app.recovery_snapshot()().unwrap()).unwrap().0,
            text
        );
        app.command("file.encoding", json!({"value":"utf-8"}))
            .unwrap();
        assert_eq!(file::decode(&app.bytes().unwrap()).unwrap().0, text);
    }

    #[test]
    fn recovery_preserves_unencodable_edits_without_changing_the_save_format() {
        let mut app = TextApp::from_bytes(Kind::PlainText, "note.txt", b"abc\r\n").unwrap();
        app.command("file.encoding", json!({"value": "windows-1252"}))
            .unwrap();
        app.apply(Edit {
            range: 0..0,
            text: "中".into(),
            selection: Selection::caret(3),
        });
        let snapshot = app.recovery_snapshot();
        assert!(app.bytes().is_err());
        assert!(app.dirty());
        assert_eq!(
            app.format.encoding,
            file::TextEncoding::Legacy(encoding_rs::WINDOWS_1252)
        );
        app.undo(false);
        let bytes = snapshot().unwrap();
        let (text, format) = file::decode(&bytes).unwrap();
        assert_eq!(text, "中abc\n");
        assert_eq!(format.line_ending, file::LineEnding::CrLf);
        assert_eq!(format.encoding, file::TextEncoding::Utf8);
        assert_eq!(app.text(), "abc\n");
    }

    #[test]
    fn legacy_aliases_keep_the_dirty_document_and_a_readable_draft() {
        let mut app = TextApp::from_bytes(Kind::PlainText, "a.txt", b"100\n").unwrap();
        app.command("file.encoding", json!({"value": "shift_jis"}))
            .unwrap();
        app.apply(Edit {
            range: 0..0,
            text: "¥".into(),
            selection: Selection::caret(2),
        });
        let snapshot = app.recovery_snapshot();
        let err = app
            .save_with(Path::new("a.txt"), |_, _| panic!("unexpected write"))
            .unwrap_err();
        assert!(err.contains("UTF-8"));
        app.set_language_code("en");
        assert!(app.bytes().unwrap_err().contains("Switch to UTF-8"));
        assert!(app.dirty());
        assert_eq!(app.text(), "¥100\n");
        assert_eq!(file::decode(&snapshot().unwrap()).unwrap().0, app.text());
        app.command("file.encoding", json!({"value": "utf-8"}))
            .unwrap();
        assert_eq!(app.bytes().unwrap(), "¥100\n".as_bytes());
    }

    #[test]
    fn encoding_switch_refuses_lossy_targets() {
        let mut app = TextApp::from_bytes(Kind::PlainText, "a.txt", "中文".as_bytes()).unwrap();
        assert!(
            app.command("file.encoding", json!({"value": "windows-1252"}))
                .is_err()
        );
        assert_eq!(app.format().encoding, file::TextEncoding::Utf8);
        app.command("file.encoding", json!({"value": "gbk"}))
            .unwrap();
        assert!(app.dirty());
        assert_eq!(
            app.bytes().unwrap(),
            encoding_rs::GBK.encode("中文").0.as_ref()
        );
    }

    #[test]
    fn char_byte_conversions() {
        let text = "a中b";
        assert_eq!(byte_of_char(text, 2), 4);
        assert_eq!(byte_of_char(text, 9), 5);
        assert_eq!(char_of_byte(text, 4), 2);
        assert_eq!(char_of_byte(text, 2), 1);
    }
}
