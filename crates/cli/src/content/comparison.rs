//! Text at stable positional addresses shared by the CLI and open-tab viewer.
//! Keep only changed fields once both input models have been traversed.
use super::{Blocks, Hit, Location, PdfAnchor, PdfText, Presentation, Visit, Workbook, preview};
use crate::error::CliError;
use crate::{
    engines::{Doc, Kind},
    view,
};
use std::{collections::HashMap, ops::ControlFlow};
use weave_text_format::diff::{MAX_BYTES, MAX_LINES};

pub enum Model<'a> {
    Word(&'a Blocks),
    Sheet(&'a Workbook),
    Slides(&'a Presentation),
    Pdf(&'a PdfText),
}

pub struct Field {
    pub location: Location,
    pub text: String,
    page: Option<Box<PdfAnchor>>,
}

impl Field {
    fn grid_key(&self) -> Option<(usize, super::CellRef, bool)> {
        match &self.location {
            Location::Cell {
                sheet,
                cell,
                formula,
                ..
            } => Some((*sheet, *cell, *formula)),
            _ => None,
        }
    }

    /// Navigating from a comparison must never replace the inspected
    /// paragraph on the next keystroke. Validate the complete field but leave
    /// only a caret where free text is editable.
    pub fn target(&self) -> Hit {
        let range = 0..self.text.len();
        let (preview, preview_match, omitted) = preview(&self.text, range.clone());
        Hit {
            location: self.location.clone(),
            range,
            line: 1,
            column: 1,
            preview,
            preview_match,
            omitted,
            pdf_anchor: self.page.clone(),
            focus_only: true,
        }
    }
}

pub struct Change {
    pub before: Option<Field>,
    pub after: Option<Field>,
}

impl Change {
    pub fn location(&self) -> &Location {
        &self
            .before
            .as_ref()
            .or(self.after.as_ref())
            .expect("a change has a side")
            .location
    }
}

pub struct Report {
    pub total: usize,
    pub changes: Vec<Change>,
}

pub struct Fields(Vec<Field>);

struct Capture<'a> {
    fields: Vec<Field>,
    bytes: usize,
    cancel: &'a dyn Fn() -> bool,
}

impl Visit for Capture<'_> {
    fn field(&mut self, text: &str, location: impl Fn() -> Location) -> ControlFlow<()> {
        if (self.cancel)() || self.fields.len() >= MAX_LINES || text.len() > MAX_BYTES - self.bytes
        {
            return ControlFlow::Break(());
        }
        self.bytes += text.len();
        self.fields.push(Field {
            location: location(),
            text: text.to_owned(),
            page: None,
        });
        ControlFlow::Continue(())
    }
}

fn stopped(cancel: &dyn Fn() -> bool) -> CliError {
    if cancel() {
        CliError::new("cancelled", "comparison cancelled")
    } else {
        CliError::new(
            "too_large",
            "diff accepts at most 4 MiB of text and 100000 lines or fields per side",
        )
    }
}

impl Fields {
    /// Extract the same fields from a headless file as from an editor
    /// snapshot. A PDF must pass the copy-permission check on both paths.
    pub fn from_document(
        doc: &Doc,
        formulas: bool,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Self, CliError> {
        let pdf;
        let model = match doc.kind() {
            Kind::Word => Model::Word(view::word::blocks(doc)?),
            Kind::Sheet => Model::Sheet(view::sheet::workbook(doc)?),
            Kind::Slides => Model::Slides(view::slides::deck(doc)?),
            Kind::Pdf => {
                pdf = PdfText::new(doc.pdf_document()?)
                    .map_err(|e| CliError::new("permission_denied", e))?;
                Model::Pdf(&pdf)
            }
        };
        Self::read(model, formulas, cancel)
    }

    pub fn read(
        model: Model<'_>,
        formulas: bool,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Self, CliError> {
        let mut data = Capture {
            fields: Vec::new(),
            bytes: 0,
            cancel,
        };
        if cancel() {
            return Err(stopped(cancel));
        }
        let flow = match model {
            Model::Word(blocks) => data.visit_word(blocks),
            Model::Sheet(book) => data.visit_sheet(book, formulas),
            Model::Slides(deck) => data.visit_slides(deck),
            Model::Pdf(file) => {
                file.for_each_page(|page, text| {
                    if data.field(text, || Location::Page { page }).is_break() {
                        return Err(stopped(cancel));
                    }
                    if let Some(row) = data.fields.last_mut() {
                        row.page = Some(Box::new(file.page_anchor()));
                    }
                    Ok(())
                })?;
                ControlFlow::Continue(())
            }
        };
        if flow.is_break() {
            return Err(stopped(cancel));
        }
        Ok(Self(data.fields))
    }

    /// Left document order, followed by additions in right document order.
    /// A moved shape ID or block index is not part of a public path.
    pub fn compare(self, other: Self, limit: usize) -> Report {
        let grid = self.0.first().and_then(Field::grid_key).is_some()
            && other.0.first().and_then(Field::grid_key).is_some();
        let mut right: Vec<_> = other.0.into_iter().map(Some).collect();
        let mut report = Report {
            total: 0,
            changes: Vec::new(),
        };
        let mut record = |before: Option<Field>, after: Option<Field>| {
            if before.as_ref().map(|x| &x.text) == after.as_ref().map(|x| &x.text) {
                return;
            }
            report.total += 1;
            if report.changes.len() < limit {
                report.changes.push(Change { before, after });
            }
        };
        if grid {
            // Both workbooks visit populated cells in (sheet, row, column)
            // order, including spill results. Leave skipped additions for the
            // final pass. Never allocate a path or a hash entry per cell.
            let mut cursor = 0;
            for item in self.0 {
                let key = item.grid_key();
                let mut after = None;
                while let Some(Some(next)) = right.get(cursor) {
                    let next_key = next.grid_key();
                    if next_key > key {
                        break;
                    }
                    cursor += 1;
                    if next_key == key {
                        after = right[cursor - 1].take();
                        break;
                    }
                }
                record(Some(item), after);
            }
        } else if right.is_empty() {
            for item in self.0 {
                record(Some(item), None);
            }
        } else if !self.0.is_empty() {
            let mut pending: HashMap<_, _> = right
                .iter()
                .enumerate()
                .filter_map(|(i, item)| Some((item.as_ref()?.location.address(), i)))
                .collect();
            for item in self.0 {
                let after = pending
                    .remove(&item.location.address())
                    .and_then(|i| right[i].take());
                record(Some(item), after);
            }
        }
        for item in right.into_iter().flatten() {
            record(None, Some(item));
        }
        report
    }
}
