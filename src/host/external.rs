//! The advisory disk check has no authority to save, reopen or replace a tab.
//! A new observation starts on every open, reload and successful save, even
//! when the exact same bytes are saved back to the same path.

use super::{DiskChange, Document, Editor, Host, SaveConflict};
use crate::language::tr;
use eframe::egui;
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};
use weave_workspace::{DiskVersion, DocumentKind, FileStamp, TabId};

#[cfg(test)]
mod tests;

const RETRY: &str = "磁盘版本已变化或无法读取。请重新检查文件。";
const KEEP: &str = "当前文档有未保存的修改或操作尚未完成，已保留当前内容。";

#[derive(Default)]
pub(super) struct Observation {
    generation: Arc<()>,
    stamp: Option<FileStamp>,
    change: Option<DiskChange>,
    dismissed: bool,
}

pub(crate) struct DiskCheck {
    generation: Arc<()>,
    path: PathBuf,
    previous: Option<FileStamp>,
    unavailable: Option<DiskChange>,
}

pub(crate) struct DiskUpdate {
    generation: Arc<()>,
    stamp: Option<FileStamp>,
    current: DiskChange,
}

impl Document {
    pub(crate) fn disk_check(&self) -> Option<DiskCheck> {
        Some(DiskCheck {
            generation: self.observation.generation.clone(),
            path: self.disk.as_ref()?.path().to_owned(),
            previous: self.observation.stamp.clone(),
            unavailable: self
                .observation
                .change
                .as_ref()
                .filter(|c| matches!(c, DiskChange::Missing | DiskChange::Redirected))
                .cloned(),
        })
    }

    pub(crate) fn observe(&mut self, update: DiskUpdate) {
        let observation = &mut self.observation;
        if !Arc::ptr_eq(&update.generation, &observation.generation) {
            return;
        }
        let original =
            matches!(&update.current, DiskChange::Modified(v) if Some(v) == self.disk.as_ref());
        let change = (!original).then_some(update.current);
        if change != observation.change {
            observation.dismissed = false;
        }
        observation.change = change;
        observation.stamp = update.stamp;
    }

    pub(crate) fn external_change(&self) -> Option<&DiskChange> {
        self.observation
            .change
            .as_ref()
            .filter(|_| !self.observation.dismissed)
    }

    pub(crate) fn dismiss_change(&mut self) {
        self.observation.dismissed = true;
    }

    pub(crate) fn review(&self, tab: TabId) -> Option<SaveConflict> {
        let change = self.external_change()?;
        Some(SaveConflict {
            tab,
            path: self.disk.as_ref()?.path().to_owned(),
            change: change.clone(),
        })
    }
}

impl DiskCheck {
    pub(crate) fn watches(&self, doc: &Document) -> bool {
        Arc::ptr_eq(&self.generation, &doc.observation.generation)
    }

    /// Run only on a worker. A read error (including a transient sharing
    /// violation or a file changing mid-read) leaves the old state intact.
    pub(crate) fn read(&self) -> io::Result<Option<DiskUpdate>> {
        let path = &self.path;
        let update = |stamp, current| {
            if self.unavailable.as_ref() == Some(&current) {
                return None;
            }
            Some(DiskUpdate {
                generation: self.generation.clone(),
                stamp,
                current,
            })
        };
        let stamp = match FileStamp::read(path) {
            Ok(stamp) => stamp,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(update(None, DiskChange::Missing));
            }
            Err(_) if path.symlink_metadata().is_ok_and(|meta| !meta.is_file()) => {
                return Ok(update(None, DiskChange::Redirected));
            }
            Err(error) => return Err(error),
        };
        if path.canonicalize()? != *path {
            return Ok(update(None, DiskChange::Redirected));
        }
        if self.previous.as_ref() == Some(&stamp) {
            return Ok(None);
        }
        let current = DiskVersion::read(path)?;
        if current.path() != path || FileStamp::read(path)? != stamp {
            return Err(io::Error::other("file changed during the disk check"));
        }
        Ok(update(Some(stamp), DiskChange::Modified(current)))
    }
}

impl Host {
    /// Office readers can reopen a file after its digest has been computed.
    /// Reject a replacement during decoding instead of pairing unrelated
    /// contents with a save baseline or a cached modification time.
    pub(super) fn read_document(
        &self,
        kind: DocumentKind,
        path: &Path,
    ) -> Result<Document, String> {
        let stamp = FileStamp::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (mut editor, disk) = Editor::open_versioned(kind, path, &self.clipboard)?;
        if disk.path() != path
            || !path.canonicalize().is_ok_and(|p| p == path)
            || !FileStamp::read(path).is_ok_and(|current| current == stamp)
        {
            return Err(tr(RETRY).into());
        }
        let file_services = self.install_services(&mut editor);
        Ok(Document {
            editor,
            file_services,
            memory: Default::default(),
            fonts: None,
            origin: None,
            recovered: false,
            disk: Some(disk),
            observation: Observation {
                stamp: Some(stamp),
                ..Default::default()
            },
        })
    }

    pub(crate) fn can_reload(&self, id: TabId) -> bool {
        self.workspace.active() == Some(id)
            && self.documents.get(&id).is_some_and(|doc| {
                !doc.dirty()
                    && !doc.editor.blocks_host_navigation()
                    && matches!(doc.external_change(), Some(DiskChange::Modified(_)))
            })
            && self.pending_background(&[id]).is_none()
    }

    /// Only the document's own saved path can supply the third version.
    /// An existing Save As destination has no common ancestor with the draft.
    pub(crate) fn can_merge(&self, review: &SaveConflict) -> bool {
        let id = review.tab;
        let DiskChange::Modified(version) = &review.change else {
            return false;
        };
        review.path == version.path()
            && self.path(id) == Some(version.path())
            && self.documents.get(&id).is_some_and(|doc| {
                doc.disk
                    .as_ref()
                    .is_some_and(|v| v.path() == version.path())
                    && doc.dirty()
                    && !doc.editor.blocks_host_navigation()
                    && doc.editor.merge_source().is_some()
            })
    }

    /// Materialize an explicitly reviewed result in a separate untitled
    /// tab. A copy has no save destination even when the source has one.
    pub(crate) fn merge_copy(
        &mut self,
        review: &SaveConflict,
        plan: &weave_text_editor::file::merge::Plan,
        format: weave_text_editor::Format,
        pending_save: Option<&SaveConflict>,
    ) -> Result<TabId, String> {
        let retry = || tr(RETRY).to_owned();
        let id = review.tab;
        let tab = self.workspace.tab(id).ok_or_else(retry)?;
        let doc = self.documents.get(&id).ok_or_else(retry)?;
        let DiskChange::Modified(version) = &review.change else {
            return Err(retry());
        };
        // Save All can encounter a conflict in an inactive tab, even
        // before the active-tab monitor has inspected this disk revision.
        let authorized = match pending_save {
            Some(conflict) => conflict == review,
            None => {
                self.workspace.active() == Some(id) && doc.external_change() == Some(&review.change)
            }
        };
        if !authorized
            || !self.can_merge(review)
            || !doc
                .editor
                .merge_source()
                .is_some_and(|(_, _, f)| f == format)
            || plan.unresolved() != 0
            || version
                .snapshot(weave_text_editor::file::diff::MAX_BYTES)
                .is_err()
        {
            return Err(retry());
        }
        let editor = doc
            .editor
            .merged_copy(plan, &self.clipboard)
            .ok_or_else(retry)?;
        let path = version.path();
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let mut title = tr("{stem} - 合并").replace("{stem}", &stem);
        if let Some(ext) = path
            .extension()
            .and_then(|ext| ext.to_str())
            .filter(|ext| !ext.is_empty())
        {
            title.push('.');
            title.push_str(ext);
        }
        self.add_unsaved(tab.kind, &title, editor, Some(path), false)
    }

    /// Only a clean active document and the *reviewed* disk revision can be
    /// swapped. Keep its id, pane, registry entry and neighbors throughout.
    pub(crate) fn reload(
        &mut self,
        ctx: &egui::Context,
        review: &SaveConflict,
    ) -> Result<(), String> {
        let id = review.tab;
        let DiskChange::Modified(version) = &review.change else {
            return Err(tr(RETRY).into());
        };
        if !self.can_reload(id) {
            return Err(tr(KEEP).into());
        }
        let path = version.path();
        if self.path(id) != Some(path)
            || review.path != path
            || self.documents[&id].external_change() != Some(&review.change)
            || !path.canonicalize().is_ok_and(|current| current == path)
        {
            return Err(tr(RETRY).into());
        }
        let kind = self.workspace.tab(id).ok_or_else(|| tr(RETRY))?.kind;
        let next = self.read_document(kind, path)?;
        if next.disk.as_ref() != Some(version)
            || !DiskVersion::read(path).is_ok_and(|v| &v == version)
        {
            return Err(tr(RETRY).into());
        }

        // A just-completed file picker or an input method can still commit
        // an edit during flush. Never discard it, even after confirmation.
        let editor = &mut self.documents.get_mut(&id).unwrap().editor;
        editor.flush()?;
        editor.prepare_close();
        editor.deactivate(ctx)?;
        self.sync_dirty();
        if !self.can_reload(id) {
            return Err(tr(KEEP).into());
        }
        self.documents[&id].file_services.cancel_all();
        self.documents.insert(id, next);
        self.sync_dirty();
        Ok(())
    }
}
