//! Comparing open buffers does not read either path. The menu captures the
//! identifiers of both tabs so an intervening activation cannot swap a side.
use super::*;
use weave_workspace::{Tab, Workspace};

pub(in crate::app) struct OpenComparison {
    sides: [Side; 2],
    preview: Preview,
}

pub(super) struct Side {
    pub id: TabId,
    pub label: String,
    pub path: String,
}

fn text_tab(tab: &Tab) -> bool {
    matches!(
        tab.kind,
        DocumentKind::PlainText | DocumentKind::Markdown | DocumentKind::RichText
    )
}

pub(in crate::app) fn pair_for(workspace: &Workspace, target: TabId) -> Option<[TabId; 2]> {
    let active = workspace.active()?;
    if !text_tab(workspace.tab(active)?) || !text_tab(workspace.tab(target)?) {
        return None;
    }
    if active != target {
        return Some([active, target]);
    }
    let mut others = workspace
        .tabs()
        .iter()
        .filter(|t| t.id != active && text_tab(t));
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
        if left == right || host.workspace.active() != Some(left) {
            return None;
        }
        let a = source(&host.documents.get(&left)?.editor)?;
        let b = source(&host.documents.get(&right)?.editor)?;
        Some(Self {
            sides: [side(left)?, side(right)?],
            preview: Preview(Comparison::between(a, b)),
        })
    }
}

impl WeaveApp {
    pub(in crate::app) fn show_comparison(&mut self, ctx: &egui::Context) -> bool {
        let Some(view) = self.open_comparison.as_mut() else {
            return false;
        };
        let (back, jump) = view.preview.modal(ctx, None, Some(&view.sides));
        if !back && let Some((tab, line)) = jump {
            self.actions.push_front(Action::RevealLine(tab, line));
            self.actions.push_front(Action::Activate(tab));
        }
        if back || jump.is_some() {
            self.open_comparison = None;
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
