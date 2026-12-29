//! Reveal only after the host has restored the target tab's widget memory.
//! Never apply another tab's result if draft validation prevented activation.

use crate::{editor::Editor, language::tr};
use serde_json::json;
use std::ops::Range;
use weave_cli::content::{Hit, Location};
use wordcraft_doc::{Paragraph, Path, Pos, StoryRef, para::OBJ};

fn stale() -> String {
    tr("文档内容已变化，请重新搜索。").into()
}

pub(in crate::app) fn reveal(editor: &mut Editor, hit: &Hit) -> Result<(), String> {
    editor.flush()?;
    match (editor, &hit.location) {
        (Editor::TextFile(app), Location::Source) if hit.has_context(app.text()) => {
            app.reveal_match(hit.range.clone());
        }
        (Editor::Rich(app), Location::Source) if hit.has_context(app.text()) => {
            app.reveal_source_match(hit.range.clone());
        }
        (Editor::Word(app), location) => {
            let indices = match location {
                Location::Paragraph { block, .. } => Path::top(*block),
                Location::Table {
                    block,
                    row,
                    cell,
                    inner,
                    ..
                } => Path(vec![
                    *block as u32,
                    *row as u32,
                    *cell as u32,
                    *inner as u32,
                ]),
                _ => return Err(stale()),
            };
            let p = app
                .session
                .doc
                .para(StoryRef::Body, &indices)
                .ok_or_else(stale)?;
            let range = if hit.focus_only {
                if !hit.has_context(&p.plain_text()) {
                    return Err(stale());
                }
                0..0
            } else {
                paragraph_range(p, hit).ok_or_else(stale)?
            };
            let anchor = Pos::new(StoryRef::Body, indices.clone(), range.start);
            let focus = Pos::new(StoryRef::Body, indices, range.end);
            app.hosted_command("select.range", json!({ "anchor": anchor, "focus": focus }))?;
        }
        (
            Editor::Sheet(app),
            Location::Cell {
                sheet,
                name,
                cell,
                formula,
            },
        ) => {
            let wb = &app.session.active().ok_or_else(stale)?.wb;
            let model = wb.sheets.get(*sheet).ok_or_else(stale)?;
            if model.visibility != gridcraft_engine::model::Visibility::Visible
                || model.name != name.as_ref()
            {
                return Err(stale());
            }
            let text = if *formula {
                if gridcraft_engine::display::formula_hidden(wb, model, *cell) {
                    return Err(stale());
                }
                let source = model
                    .cell(*cell)
                    .and_then(|c| c.formula.as_ref())
                    .ok_or_else(stale)?;
                format!("={}", source.text)
            } else {
                gridcraft_engine::display::cell_text(wb, model, *cell)
            };
            if !hit.has_context(&text) {
                return Err(stale());
            }
            app.hosted_command("selection.set", json!({"sheet": sheet, "cell": cell.a1()}))?;
            // Synchronize the viewport too, including when we switched worksheets.
            app.grid.ensure_visible = true;
        }
        (
            Editor::Slides(app),
            Location::Shape {
                slide,
                shape,
                field,
            },
        ) => {
            let deck = &app.session.active().ok_or_else(stale)?.doc;
            let item = deck
                .slides
                .get(*slide)
                .and_then(|s| s.shapes.get(*shape))
                .ok_or_else(stale)?;
            if !field.text(item).is_some_and(|s| hit.has_context(&s)) {
                return Err(stale());
            }
            let id = item.id;
            app.hosted_command("view.normal", json!({}))?;
            app.hosted_command("slide.go", json!({"index":slide}))?;
            app.hosted_command("edit.select", json!({"ids":[id]}))?;
        }
        (Editor::Slides(app), Location::Notes { slide }) => {
            let deck = &app.session.active().ok_or_else(stale)?.doc;
            let page = deck.slides.get(*slide).ok_or_else(stale)?;
            if !hit.has_context(&page.notes_text()) {
                return Err(stale());
            }
            app.hosted_command("view.normal", json!({}))?;
            app.hosted_command("slide.go", json!({"index":slide}))?;
            app.ui.notes = true;
        }
        (Editor::Pdf(app), Location::Page { page }) => {
            let (index, id) = app.active_ids().ok_or_else(stale)?;
            let doc = app.session.get(id).ok_or_else(stale)?;
            if !doc.allows_copying() || *page >= doc.info.pages.len() {
                return Err(stale());
            }
            let view = app
                .views
                .get_mut(index)
                .filter(|v| v.id == id)
                .ok_or_else(stale)?;
            if hit.focus_only {
                if !hit
                    .pdf_anchor
                    .as_ref()
                    .is_some_and(|a| a.current_page_only(doc))
                {
                    return Err(stale());
                }
                view.organize = false;
                view.go_to_page(*page);
            } else if let Some(anchor) = &hit.pdf_anchor {
                let height = view.viewport_rect().height();
                let scale = view.zoom.max(0.08) * pdfcraft_ui_egui::canvas::PT;
                let above = if height > 0.0 { height * 0.47 } else { 180.0 };
                let padding = [48.0 / scale, above / scale];
                let (range, dest) = anchor
                    .position(doc, *page, view.rotation, padding)
                    .ok_or_else(stale)?;
                view.organize = false;
                view.go_to_dest(*page, dest, &doc.info);
                view.select_text(*page, range.start, range.end - 1);
            } else {
                view.organize = false;
                view.go_to_page(*page);
            }
        }
        _ => return Err(stale()),
    }
    Ok(())
}

/// A Word field or equation occupies one object marker in storage. Its
/// displayed result can contain any number of bytes. Select regular text
/// precisely, but only place the caret when a hit touches an object.
fn paragraph_range(p: &Paragraph, hit: &Hit) -> Option<Range<usize>> {
    if !p.text.contains(OBJ) {
        return hit.has_context(&p.text).then(|| hit.range.clone());
    }
    if !hit.has_context(&p.plain_text()) {
        return None;
    }
    let mut visible = 0;
    let mut objects = p.objects.iter();
    let mut start = None;
    for (raw, ch) in p.text.char_indices() {
        let len = if ch == OBJ {
            objects.next().map_or(0, |o| o.plain_text().len())
        } else {
            ch.len_utf8()
        };
        if ch == OBJ && visible < hit.range.end && visible + len > hit.range.start {
            return Some(raw..raw);
        }
        if visible == hit.range.start {
            start = Some(raw);
        }
        visible += len;
        if visible == hit.range.end {
            return Some(start?..raw + ch.len_utf8());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use weave_cli::content::Scanner;
    use wordcraft_doc::{CharProps, InlineObject};

    #[test]
    fn field_results_do_not_shift_the_selection_or_get_deleted_by_accident() {
        let mut p = Paragraph::with_text("α seal", CharProps::default());
        let field = InlineObject::Field {
            instr: "PAGE".into(),
            result: "12345".into(),
            locked: false,
            dirty: false,
            code: false,
            form: String::new(),
        };
        p.insert_object(2, field, &CharProps::default()).unwrap();
        let visible = p.plain_text();
        let hit = |query: &str| {
            let mut scanner = Scanner::new(query, true, false, 1);
            assert!(scanner.source(&visible).is_continue());
            scanner.into_matches().pop().unwrap()
        };
        let raw = paragraph_range(&p, &hit("seal")).unwrap();
        assert_eq!(&p.text[raw], "seal");
        assert_eq!(paragraph_range(&p, &hit("345")), Some(2..2));
        assert_eq!(paragraph_range(&p, &hit("45 seal")), Some(2..2));
        assert_eq!(paragraph_range(&p, &hit("α")), Some(0..2));
        assert_eq!(
            paragraph_range(
                &Paragraph::with_text("different", CharProps::default()),
                &hit("seal")
            ),
            None
        );
    }
}
