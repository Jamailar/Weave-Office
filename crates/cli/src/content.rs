//! Read-only search over live document models, shared by the desktop and CLI.
//! The caller owns the input snapshot and chooses how to display each result.
//! Nothing is written to the file, the active editor, or a persistent index.

use std::ops::{ControlFlow, Range};

use deckcraft_engine::model::{Presentation, Shape, ShapeId, ShapeKind};
use gridcraft_engine::{core::CellRef, display, model::Workbook};
use weave_text_format::search::Matcher;
use wordcraft_doc::{Block, Blocks, Paragraph};

pub mod comparison;
mod pdf;
pub use pdf::{PdfAnchor, PdfText};

/// Model indices are zero-based. Keep the real block index as well as its
/// ordinal among paragraphs or tables, so paths and desktop selections agree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    Source,
    Paragraph {
        block: usize,
        ordinal: usize,
    },
    Table {
        block: usize,
        ordinal: usize,
        row: usize,
        cell: usize,
        inner: usize,
        paragraph: usize,
    },
    Cell {
        sheet: usize,
        name: std::sync::Arc<str>,
        cell: CellRef,
        formula: bool,
    },
    Shape {
        slide: usize,
        shape: usize,
        field: ShapeField,
    },
    Notes {
        slide: usize,
    },
    Page {
        page: usize,
    },
}

impl Location {
    /// Stable one-based get path and field, independent of model IDs.
    pub fn address(&self) -> (String, std::borrow::Cow<'static, str>) {
        match self {
            Location::Source => ("/".into(), "source".into()),
            Location::Paragraph { ordinal, .. } => {
                (format!("/body/p[{}]", ordinal + 1), "text".into())
            }
            Location::Table {
                ordinal,
                row,
                cell,
                paragraph,
                ..
            } => (
                format!(
                    "/body/table[{}]/row[{}]/cell[{}]/p[{}]",
                    ordinal + 1,
                    row + 1,
                    cell + 1,
                    paragraph + 1
                ),
                "text".into(),
            ),
            Location::Cell {
                sheet,
                cell,
                formula,
                ..
            } => (
                format!("/sheet[{}]/{cell}", sheet + 1),
                (if *formula { "formula" } else { "text" }).into(),
            ),
            Location::Shape {
                slide,
                shape,
                field,
            } => (
                format!("/slide[{}]/shape[{}]", slide + 1, shape + 1),
                field.to_string().into(),
            ),
            Location::Notes { slide } => (format!("/slide[{}]", slide + 1), "notes".into()),
            Location::Page { page } => (format!("/page[{}]", page + 1), "text".into()),
        }
    }
}

/// Nested groups and slide tables are selected by their top-level shape.
/// Keep the leaf ID and typed coordinates to recheck the text at activation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapeField {
    id: ShapeId,
    pub children: Vec<usize>,
    pub cell: Option<(usize, usize)>,
}

impl ShapeField {
    pub fn text(&self, mut item: &Shape) -> Option<String> {
        for &i in &self.children {
            let ShapeKind::Group { children, .. } = &item.kind else {
                return None;
            };
            item = children.get(i)?;
        }
        if item.id != self.id {
            return None;
        }
        if let Some((row, col)) = self.cell {
            let ShapeKind::Table(t) = &item.kind else {
                return None;
            };
            Some(t.rows.get(row)?.cells.get(col)?.text.text())
        } else {
            Some(item.text.as_ref()?.text())
        }
    }
}

impl std::fmt::Display for ShapeField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for i in &self.children {
            write!(f, "children[{}].", i + 1)?;
        }
        if let Some((row, col)) = self.cell {
            write!(f, "table.cells[{}][{}]", row + 1, col + 1)
        } else {
            f.write_str("text")
        }
    }
}

/// A bounded excerpt with the exact coordinates in the original field.
/// Lines and Unicode character columns start at 1, UTF-8 bytes at 0.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub location: Location,
    pub range: Range<usize>,
    pub line: usize,
    pub column: usize,
    pub preview: String,
    /// UTF-8 range in the snippet, including the ellipsis of a long match.
    pub preview_match: Range<usize>,
    // Guard the omitted text too. A late draft edit can replace a long
    // match with one that looks identical in the bounded preview.
    omitted: Option<u64>,
    /// PDF glyph coordinates for precise desktop selection.
    pub pdf_anchor: Option<Box<PdfAnchor>>,
    /// A comparison navigates to a field without selecting its entire text.
    pub focus_only: bool,
}

impl Hit {
    /// Background results can outlive a draft or a document reload. Check
    /// both UTF-8 boundaries and nearby text before selecting a source range.
    pub fn has_context(&self, text: &str) -> bool {
        (!self.focus_only || self.range.end == text.len())
            && text.get(self.range.clone()).is_some()
            && {
                let (snippet, span, omitted) = preview(text, self.range.clone());
                snippet == self.preview && span == self.preview_match && omitted == self.omitted
            }
    }
}

/// Stop at the first extra match. A caller can also cancel between fields.
/// Reuse a scanner across fields or pages, then consume it to obtain the hits.
pub struct Scanner<'a> {
    matcher: Matcher<'a>,
    limit: usize,
    cancel: &'a dyn Fn() -> bool,
    matches: Vec<Hit>,
}

impl<'a> Scanner<'a> {
    pub fn new(query: &'a str, match_case: bool, whole_word: bool, limit: usize) -> Self {
        Self {
            matcher: Matcher::new(query, match_case, whole_word),
            limit,
            cancel: &|| false,
            matches: Vec::new(),
        }
    }

    pub fn with_cancel(mut self, cancel: &'a dyn Fn() -> bool) -> Self {
        self.cancel = cancel;
        self
    }

    pub fn into_matches(self) -> Vec<Hit> {
        self.matches
    }

    fn field(&mut self, text: &str, location: impl Fn() -> Location) -> ControlFlow<()> {
        if (self.cancel)() {
            return ControlFlow::Break(());
        }
        let mut cursor = Cursor::default();
        let mut flow = ControlFlow::Continue(());
        self.matcher.visit(text, |range| {
            if self.matches.len() >= self.limit {
                flow = ControlFlow::Break(());
                return false;
            }
            let (line, column) = cursor.position(text, range.start);
            let (preview, preview_match, omitted) = preview(text, range.clone());
            self.matches.push(Hit {
                location: location(),
                line,
                column,
                preview,
                preview_match,
                omitted,
                pdf_anchor: None,
                focus_only: false,
                range,
            });
            true
        });
        flow
    }

    pub fn source(&mut self, text: &str) -> ControlFlow<()> {
        self.field(text, || Location::Source)
    }

    pub fn page(&mut self, page: usize, text: &str) -> ControlFlow<()> {
        self.field(text, || Location::Page { page })
    }

    pub fn word(&mut self, blocks: &Blocks) -> ControlFlow<()> {
        self.visit_word(blocks)
    }

    pub fn sheet(&mut self, wb: &Workbook, formulas: bool) -> ControlFlow<()> {
        self.visit_sheet(wb, formulas)
    }

    pub fn slides(&mut self, deck: &Presentation) -> ControlFlow<()> {
        self.visit_slides(deck)
    }
}

impl Visit for Scanner<'_> {
    fn field(&mut self, text: &str, location: impl Fn() -> Location) -> ControlFlow<()> {
        Scanner::field(self, text, location)
    }
}

/// Traverse the same fields in the same order for search and comparison.
/// Build a location only when it is needed. A visitor can stop the traversal.
pub(crate) trait Visit {
    fn field(&mut self, text: &str, location: impl Fn() -> Location) -> ControlFlow<()>;

    fn paragraph(&mut self, p: &Paragraph, location: impl Fn() -> Location) -> ControlFlow<()> {
        if p.text.contains(wordcraft_doc::para::OBJ) {
            self.field(&p.plain_text(), location)
        } else {
            self.field(&p.text, location)
        }
    }

    fn visit_word(&mut self, blocks: &Blocks) -> ControlFlow<()> {
        let (mut paragraph, mut table) = (0, 0);
        for (block, item) in blocks.iter().enumerate() {
            match item.as_ref() {
                Block::Para(p) => {
                    self.paragraph(p, || Location::Paragraph {
                        block,
                        ordinal: paragraph,
                    })?;
                    paragraph += 1;
                }
                Block::Table(t) => {
                    for (row, contents) in t.rows.iter().enumerate() {
                        for (cell, contents) in contents.cells.iter().enumerate() {
                            let mut paragraph = 0;
                            for (inner, item) in contents.blocks.iter().enumerate() {
                                if let Some(p) = item.as_para() {
                                    self.paragraph(p, || Location::Table {
                                        block,
                                        ordinal: table,
                                        row,
                                        cell,
                                        inner,
                                        paragraph,
                                    })?;
                                    paragraph += 1;
                                }
                            }
                        }
                    }
                    table += 1;
                }
            }
        }
        ControlFlow::Continue(())
    }

    fn visit_sheet(&mut self, wb: &Workbook, formulas: bool) -> ControlFlow<()> {
        for (index, sheet) in wb.sheets.iter().enumerate() {
            // A result must not make the UI activate a hidden sheet or
            // present private model data in another document's picker.
            if sheet.visibility != gridcraft_engine::model::Visibility::Visible {
                continue;
            }
            let Some(bounds) = sheet.used_range() else {
                continue;
            };
            let name: std::sync::Arc<str> = sheet.name.as_str().into();
            for cell in crate::view::sheet::populated(sheet, bounds) {
                let location = || Location::Cell {
                    sheet: index,
                    name: name.clone(),
                    cell,
                    formula: formulas,
                };
                if formulas {
                    if let Some(formula) = sheet.cell(cell).and_then(|cell| cell.formula.as_ref())
                        && !display::formula_hidden(wb, sheet, cell)
                    {
                        self.field(&format!("={}", formula.text), location)?;
                    }
                } else {
                    self.field(&display::cell_text(wb, sheet, cell), location)?;
                }
            }
        }
        ControlFlow::Continue(())
    }

    fn visit_slides(&mut self, deck: &Presentation) -> ControlFlow<()> {
        for (index, slide) in deck.slides.iter().enumerate() {
            for (j, shape) in slide.shapes.iter().enumerate() {
                self.shape(shape, index, j, &mut Vec::new())?;
            }
            self.field(&slide.notes_text(), || Location::Notes { slide: index })?;
        }
        ControlFlow::Continue(())
    }

    fn shape(
        &mut self,
        item: &Shape,
        slide: usize,
        shape: usize,
        path: &mut Vec<usize>,
    ) -> ControlFlow<()> {
        let field = |cell| Location::Shape {
            slide,
            shape,
            field: ShapeField {
                id: item.id,
                children: path.clone(),
                cell,
            },
        };
        if let Some(text) = &item.text {
            self.field(&text.text(), || field(None))?;
        }
        match &item.kind {
            ShapeKind::Group { children, .. } => {
                for (j, child) in children.iter().enumerate() {
                    path.push(j);
                    self.shape(child, slide, shape, path)?;
                    path.pop();
                }
            }
            ShapeKind::Table(t) => {
                for (r, row) in t.rows.iter().enumerate() {
                    for (c, cell) in row.cells.iter().enumerate() {
                        self.field(&cell.text.text(), || field(Some((r, c))))?;
                    }
                }
            }
            _ => {}
        }
        ControlFlow::Continue(())
    }
}

/// Byte offsets arrive in ascending order. Never recount a field prefix for
/// each hit on long lines. A CRLF counts once, even across two calls.
#[derive(Default)]
struct Cursor {
    byte: usize,
    row: usize,
    col: usize,
    cr: bool,
}

impl Cursor {
    fn position(&mut self, text: &str, at: usize) -> (usize, usize) {
        for c in text[self.byte..at].chars() {
            match c {
                '\n' if self.cr => {}
                '\n' | '\r' => {
                    self.row += 1;
                    self.col = 0;
                }
                _ => self.col += 1,
            }
            self.cr = c == '\r';
        }
        self.byte = at;
        (self.row + 1, self.col + 1)
    }
}

/// Bound both sides and the match itself by Unicode scalar count. Long
/// queries can still be located exactly using the returned byte range.
fn preview(text: &str, hit: Range<usize>) -> (String, Range<usize>, Option<u64>) {
    let start = text[..hit.start]
        .char_indices()
        .rev()
        .nth(23)
        .map_or(0, |(b, _)| b);
    let end = text[hit.end..]
        .char_indices()
        .nth(32)
        .map_or(text.len(), |(b, _)| hit.end + b);
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    out.push_str(&text[start..hit.start]);
    let highlight = out.len();
    let matched = &text[hit.clone()];
    let omitted = if let Some((cut, _)) = matched.char_indices().nth(80) {
        use std::hash::{DefaultHasher, Hasher};
        out.push_str(&matched[..cut]);
        out.push('…');
        let mut hash = DefaultHasher::new();
        hash.write(&matched.as_bytes()[cut..]);
        Some(hash.finish())
    } else {
        out.push_str(matched);
        None
    };
    let span = highlight..out.len();
    out.push_str(&text[hit.end..end]);
    if end < text.len() {
        out.push('…');
    }
    (out, span, omitted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engines::{Doc, Kind};
    use serde_json::json;

    #[test]
    fn byte_ranges_map_to_the_original_text_and_count_crlf_only_once() {
        let s = "🍇İa\r\n中i\u{307} i\u{307}\rİ\nİ";
        let mut search = Scanner::new("i\u{307}", false, false, 5);
        assert!(search.source(s).is_continue());
        let hits = search.into_matches();
        assert_eq!(
            hits.iter()
                .map(|hit| (hit.line, hit.column))
                .collect::<Vec<_>>(),
            [(1, 2), (2, 2), (2, 5), (3, 1), (4, 1)]
        );
        for hit in &hits {
            assert!(hit.has_context(s));
            assert_eq!(hit.preview[hit.preview_match.clone()], s[hit.range.clone()]);
            assert_eq!(s[hit.range.clone()].to_lowercase(), "i\u{307}");
            assert!(!hit.has_context("changed"));
        }
        let mut cursor = Cursor::default();
        let line_break = "a\r\nb";
        assert_eq!(cursor.position(line_break, 2), (2, 1));
        assert_eq!(cursor.position(line_break, 3), (2, 1));
        assert_eq!(cursor.position(line_break, 4), (2, 2));
    }

    #[test]
    fn huge_queries_and_long_lines_produce_bounded_previews() {
        let query = "😃猫".repeat(4000);
        let text = format!("{}{}{}", "字".repeat(100_000), query, "🧳".repeat(1200));
        let mut search = Scanner::new(&query, false, false, 1);
        assert!(search.source(&text).is_continue());
        let hits = search.into_matches();
        assert_eq!(hits.len(), 1);
        assert_eq!(&text[hits[0].range.clone()], query);
        assert!(hits[0].has_context(&text));
        let mut changed = text.clone();
        let end = hits[0].range.end;
        changed.replace_range(end - "猫".len()..end, "兔");
        assert!(!hits[0].has_context(&changed));
        assert_eq!(hits[0].preview.chars().count(), 24 + 80 + 32 + 3);
        assert!(hits[0].preview.starts_with("…字"));
        assert!(hits[0].preview.ends_with("🧳…"));
        assert_eq!(
            &hits[0].preview[hits[0].preview_match.clone()],
            format!("{}…", "😃猫".repeat(40))
        );
    }

    #[test]
    fn empty_budget_needs_an_actual_match_and_cancellation_never_adds_another_field() {
        let mut scanner = Scanner::new("needle", false, false, 0);
        assert!(scanner.page(0, "unrelated").is_continue());
        assert!(scanner.page(1, "needle").is_break());
        assert!(scanner.into_matches().is_empty());
        let cancelled = std::cell::Cell::new(false);
        let stop = || cancelled.get();
        let mut scanner = Scanner::new("A", false, true, 2).with_cancel(&stop);
        assert!(scanner.page(0, "A a-b").is_continue());
        cancelled.set(true);
        assert!(scanner.page(1, "A").is_break());
        let hits = scanner.into_matches();
        assert_eq!(hits.len(), 2);
        assert!(
            hits.iter()
                .all(|h| h.location == Location::Page { page: 0 })
        );
    }

    #[test]
    fn hidden_formulas_stay_out_of_both_search_modes_and_spilled_values_appear_once() {
        let mut doc = Doc::blank(Kind::Sheet, None).unwrap();
        for (cell, input) in [("A1", "=SEQUENCE(3)*7"), ("B1", "=1+1")] {
            doc.execute("cell.set", json!({"cell":cell,"input":input}))
                .unwrap();
        }
        doc.execute(
            "home.formatCells",
            json!({"range":"A1","style":{"protection":{"locked":true,"hidden":true}}}),
        )
        .unwrap();
        doc.execute("home.bold", json!({"range":"A2"})).unwrap();
        doc.execute("formulas.showFormulas", json!({"on":true}))
            .unwrap();
        let find = |doc: &Doc, q: &str, formulas: bool| {
            let mut scanner = Scanner::new(q, false, false, 10);
            assert!(
                scanner
                    .sheet(crate::view::sheet::workbook(doc).unwrap(), formulas)
                    .is_continue()
            );
            scanner.into_matches()
        };
        assert_eq!(find(&doc, "sequence", true).len(), 1);
        doc.execute("review.protectSheet", json!({})).unwrap();
        for formulas in [false, true] {
            assert!(find(&doc, "sequence", formulas).is_empty());
            assert_eq!(find(&doc, "1+1", formulas).len(), 1);
        }
        assert_eq!(find(&doc, "14", false).len(), 1);
    }
}
