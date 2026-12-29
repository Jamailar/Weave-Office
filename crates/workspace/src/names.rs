//! Distinguish same-named tabs without walking directories or doing work on
//! every frame. Only an open, close or successful path change resets the cache.
use super::{Tab, TabId};
use std::{collections::HashMap, ffi::OsStr, path::Path};

pub(super) type Hints = HashMap<TabId, String>;

pub(super) fn hints(tabs: &[Tab]) -> Hints {
    let mut by_title = HashMap::<&str, Vec<&Tab>>::new();
    for tab in tabs {
        by_title.entry(&tab.title).or_default().push(tab);
    }
    let mut output = Hints::new();
    for group in by_title.values().filter(|tabs| tabs.len() > 1) {
        // Sort by parent first, then grandparent, etc. Only immediate
        // neighbours can have the longest common suffix with a given path.
        let mut folders: Vec<_> = group
            .iter()
            .map(|tab| {
                let parts: Vec<&OsStr> = tab
                    .path
                    .as_deref()
                    .and_then(Path::parent)
                    .into_iter()
                    .flat_map(Path::components)
                    .rev()
                    .map(|c| c.as_os_str())
                    .collect();
                (parts, tab.id)
            })
            .collect();
        folders.sort_unstable();
        for (index, (parts, id)) in folders.iter().enumerate() {
            let common = |(other, _): &(Vec<&OsStr>, TabId)| {
                parts.iter().zip(other).take_while(|(a, b)| a == b).count()
            };
            let prev = index
                .checked_sub(1)
                .map(|i| common(&folders[i]))
                .unwrap_or(0);
            let next = folders.get(index + 1).map(common).unwrap_or(0);
            let shared = prev.max(next);
            let label = if let Some(suffix) = parts.get(..=shared) {
                let path: std::path::PathBuf = suffix.iter().rev().collect();
                path.to_string_lossy().into_owned()
            } else {
                // Untitled documents and recovered copies have no save path.
                // A stable ID also distinguishes identical display paths.
                format!("#{}", id.get())
            };
            output.insert(*id, label);
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CloseResult, DocumentKind, Workspace};
    use std::path::PathBuf;

    fn add(workspace: &mut Workspace, path: Option<&str>) -> TabId {
        workspace
            .add(DocumentKind::Text, "报告.docx", path.map(PathBuf::from))
            .unwrap()
    }

    #[test]
    fn shortest_distinguishing_parent_updates_on_open_save_as_and_close() {
        let mut workspace = Workspace::default();
        let a = add(&mut workspace, Some("公共/甲组/本月/报告.docx"));
        assert_eq!(workspace.name_hint(a), None);
        let b = add(&mut workspace, Some("公共/乙组/本月/报告.docx"));
        let c = add(&mut workspace, Some("公共/乙组/去年/报告.docx"));
        let hint = |path: &str| Path::new(path).join("本月").to_string_lossy().into_owned();
        assert_eq!(workspace.name_hint(a), Some(hint("甲组").as_str()));
        assert_eq!(workspace.name_hint(b), Some(hint("乙组").as_str()));
        assert_eq!(workspace.name_hint(c), Some("去年"));
        workspace.reorder(c, a);
        workspace.sync_dirty(a, true);
        assert_eq!(workspace.name_hint(c), Some("去年"));
        assert_eq!(workspace.tab(a).unwrap().title, "报告.docx");
        assert!(workspace.set_path(b, "公共/乙组/今年.docx".into()));
        assert_eq!(workspace.name_hint(b), None);
        assert_eq!(workspace.name_hint(a), Some("本月"));
        assert_eq!(workspace.close(c, false), CloseResult::Closed);
        assert_eq!(workspace.name_hint(a), None);
        assert_eq!(workspace.name_hint(c), None);
    }

    #[test]
    fn untitled_and_recovered_tabs_keep_stable_distinct_labels() {
        let mut workspace = Workspace::default();
        let a = add(&mut workspace, None);
        let b = add(&mut workspace, None);
        let file = add(&mut workspace, Some("合同/报告.docx"));
        let label = workspace.name_hint(b).unwrap().to_owned();
        assert_ne!(workspace.name_hint(a), workspace.name_hint(b));
        assert_eq!(workspace.name_hint(file), Some("合同"));
        workspace.reorder(b, a);
        assert_eq!(workspace.name_hint(b), Some(label.as_str()));
        assert_eq!(workspace.tab(a).unwrap().path, None);
    }
}
