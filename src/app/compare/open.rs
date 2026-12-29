//! Comparing open buffers does not read either path. The menu captures the
//! identifiers of both tabs so an intervening activation cannot swap a side.
use super::*;
use weave_workspace::{Tab, Workspace};

pub(in crate::app) struct OpenComparison {
    sides: [Side; 2],
    view: View,
}

enum View {
    Source(Preview),
    Fields(office::Viewer),
}

pub(super) struct Side {
    pub id: TabId,
    pub label: String,
    pub path: String,
}

fn family(tab: &Tab) -> DocumentKind {
    match tab.kind {
        DocumentKind::Markdown | DocumentKind::RichText => DocumentKind::PlainText,
        other => other,
    }
}

pub(in crate::app) fn pair_for(workspace: &Workspace, target: TabId) -> Option<[TabId; 2]> {
    let active = workspace.active()?;
    let kind = family(workspace.tab(active)?);
    if family(workspace.tab(target)?) != kind {
        return None;
    }
    if active != target {
        return Some([active, target]);
    }
    let mut others = workspace
        .tabs()
        .iter()
        .filter(|t| t.id != active && family(t) == kind);
    let other = others.next()?;
    others.next().is_none().then_some([active, other.id])
}

impl OpenComparison {
    pub(in crate::app) fn load(host: &Host, ids: [TabId; 2]) -> Option<Self> {
        let side = |id| {
            let tab = host.workspace.tab(id)?;
            let name = tabs::pane_caption(&host.workspace, tab);
            let label = if host.dirty(id) {
                format!("• {name}")
            } else {
                name.clone()
            };
            let path = host.path(id).map(tabs::display_path).unwrap_or(name);
            Some(Side { id, label, path })
        };
        let [left, right] = ids;
        if left == right || pair_for(&host.workspace, right)? != ids {
            return None;
        }
        let kind = family(host.workspace.tab(left)?);
        let view = if kind == DocumentKind::PlainText {
            let a = source(&host.documents.get(&left)?.editor)?;
            let b = source(&host.documents.get(&right)?.editor)?;
            View::Source(Preview(Comparison::between(a, b)))
        } else {
            View::Fields(office::Viewer::new(kind))
        };
        Some(Self {
            sides: [side(left)?, side(right)?],
            view,
        })
    }
}

impl WeaveApp {
    pub(in crate::app) fn start_comparison(
        &mut self,
        ids: [TabId; 2],
        focus: Option<egui::Id>,
    ) -> Result<(), String> {
        if self.host_dialog_open()
            || self.editor_blocks_host_navigation()
            || pair_for(&self.host.workspace, ids[1]) != Some(ids)
        {
            return Ok(());
        }
        // A pending in-cell edit may not be in the workbook model yet.
        // If validation fails, leave the editor and its draft in place.
        if let Some(doc) = self.host.documents.get_mut(&ids[0]) {
            doc.editor.flush()?;
        }
        self.open_comparison = OpenComparison::load(&self.host, ids);
        if self.open_comparison.is_some()
            && let Some(widget) = focus
        {
            self.dialog_focus = Some((ids[0], Some(widget)));
        }
        Ok(())
    }

    pub(in crate::app) fn show_comparison(&mut self, ctx: &egui::Context) -> bool {
        let Some(view) = self.open_comparison.as_mut() else {
            return false;
        };
        let (back, jump) = match &mut view.view {
            View::Source(preview) => match preview.modal(ctx, None, Some(&view.sides)) {
                Choice::Stay => (false, None),
                Choice::Back => (true, None),
                Choice::Jump(id, n) => (false, Some((id, Action::RevealLine(id, n)))),
                Choice::Apply => {
                    let ids = [view.sides[0].id, view.sides[1].id];
                    let applied = preview
                        .0
                        .as_ref()
                        .ok()
                        .filter(|v| v.confirming && self.mounted == Some(ids[0]))
                        .and_then(|v| v.apply_right(&mut self.host, ids));
                    if let Some(n) = applied {
                        (false, Some((ids[0], Action::RevealLine(ids[0], n))))
                    } else {
                        self.error = Some(tr("标签或内容已经变化。请重新对比。").into());
                        (true, None)
                    }
                }
            },
            View::Fields(viewer) => {
                let (close, hit) = viewer.show(ctx, &self.host, office::Sources::Tabs(&view.sides));
                (
                    close,
                    hit.map(|(id, h)| (id, Action::RevealMatch(id, Box::new(h)))),
                )
            }
        };
        if back || jump.is_some() {
            self.open_comparison = None;
        }
        if !back && let Some((tab, reveal)) = jump {
            self.actions.push_front(reveal);
            self.actions.push_front(Action::Activate(tab));
        }
        true
    }
}

/// Place a caret at the start of the changed line. A subsequent keystroke
/// must not implicitly replace the excerpt the user just inspected.
pub(in crate::app) fn reveal_line(editor: &mut Editor, line: usize) {
    let Some((text, _)) = source(editor) else {
        return;
    };
    let pos = match line {
        0 => return,
        1 => 0,
        n => {
            let Some((at, _)) = text.match_indices('\n').nth(n - 2) else {
                return;
            };
            at + 1
        }
    };
    match editor {
        Editor::TextFile(text) => text.reveal_match(pos..pos),
        Editor::Rich(rich) => rich.reveal_source_match(pos..pos),
        _ => {}
    }
}
