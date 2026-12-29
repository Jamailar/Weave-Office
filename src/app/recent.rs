//! Local file history. Pins are explicit user choices. Neither opening this
//! list nor searching it probes the filesystem (paths may be on remote drives).
use super::*;
use std::{collections::HashSet, fs, io};

const LIMIT: usize = 16;

#[derive(Debug, PartialEq)]
pub(super) enum Change {
    Pin(PathBuf),
    Unpin(PathBuf),
    Remove(PathBuf),
    Clear,
    Remember(bool),
}

fn promote(list: &mut Vec<PathBuf>, path: PathBuf) {
    list.retain(|p| p != &path);
    list.insert(0, path);
    list.truncate(LIMIT);
}

impl Settings {
    pub(super) fn normalize_history(&mut self) {
        if !self.remember_recent {
            self.recent.clear();
        }
        for list in [&mut self.pinned, &mut self.recent] {
            let mut seen = HashSet::new();
            list.retain(|p| !p.as_os_str().is_empty() && seen.insert(p.clone()));
            list.truncate(LIMIT);
        }
    }

    pub(super) fn history(&self) -> impl Iterator<Item = (&Path, bool)> {
        self.pinned.iter().map(|p| (p.as_path(), true)).chain(
            self.recent
                .iter()
                .filter(|p| !self.pinned.contains(p))
                .map(|p| (p.as_path(), false)),
        )
    }

    fn edit_history(&mut self, change: &Change) -> io::Result<()> {
        match change {
            Change::Pin(path) => {
                if self.pinned.contains(path) {
                    return Ok(());
                }
                if self.pinned.len() >= LIMIT {
                    return Err(io::Error::other(tr("已固定 16 个文件，请先取消固定一个。")));
                }
                self.pinned.insert(0, path.clone());
            }
            Change::Unpin(path) => {
                self.pinned.retain(|p| p != path);
            }
            Change::Remove(path) => {
                self.pinned.retain(|p| p != path);
                self.recent.retain(|p| p != path);
                self.history_revision = self.history_revision.wrapping_add(1);
            }
            Change::Clear | Change::Remember(_) => {
                if let Change::Remember(remember) = change {
                    if self.remember_recent == *remember {
                        return Ok(());
                    }
                    self.remember_recent = *remember;
                }
                self.recent.clear();
                self.history_revision = self.history_revision.wrapping_add(1);
            }
        }
        Ok(())
    }
}

/// Merge each process's own opens with the latest preferences. Replaying
/// the entire list from startup would resurrect items cleared by another
/// window. Explicit changes are persisted immediately, even before exit.
pub(super) struct Profile {
    paths: storage::Storage,
    language: UiLanguage,
    scale: f32,
    theme: String,
    opened: Vec<PathBuf>,
}

impl Profile {
    pub(super) fn open(paths: storage::Storage) -> (Self, Settings) {
        let settings = paths.load();
        (
            Self {
                paths,
                language: settings.language,
                scale: settings.scale,
                theme: settings.theme.clone(),
                opened: Vec::new(),
            },
            settings,
        )
    }

    pub(super) fn update(
        &mut self,
        settings: &mut Settings,
        change: Option<&Change>,
    ) -> io::Result<bool> {
        let path = &self.paths.settings;
        let folder = path
            .parent()
            .ok_or_else(|| io::Error::other("missing settings folder"))?;
        fs::create_dir_all(folder)?;
        // The settings file itself is atomically replaced. Keep the lock on
        // a stable neighbour across the whole read/merge/replace operation.
        let lock = fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(folder.join("settings.lock"))?;
        lock.lock()?;
        let mut latest = self.paths.load();
        let stale = settings.history_revision != latest.history_revision;
        if latest.remember_recent && settings.remember_recent && !stale {
            for path in self.opened.iter().rev() {
                promote(&mut latest.recent, path.clone());
            }
        }
        if let Some(change) = change {
            latest.edit_history(change)?;
        } else {
            if settings.language != self.language {
                latest.language = settings.language;
            }
            if settings.scale != self.scale {
                latest.scale = settings.scale;
            }
            if settings.theme != self.theme {
                latest.theme.clone_from(&settings.theme);
            }
        }
        latest.save(path)?;
        self.opened.clear();
        settings.pinned = latest.pinned;
        settings.recent = latest.recent;
        settings.remember_recent = latest.remember_recent;
        settings.history_revision = latest.history_revision;
        Ok(stale)
    }
}

impl WeaveApp {
    pub(super) fn history_preferences(&mut self, ui: &mut egui::Ui) {
        let mut remember = self.settings.remember_recent;
        if ui
            .checkbox(&mut remember, tr("记录最近文件和已关闭的标签"))
            .changed()
        {
            self.change_history(Change::Remember(remember));
        }
        ui.weak(tr("关闭记录或清除记录会保留固定项，不会删除文件。"));
        let has_history = !self.settings.recent.is_empty() || self.closed_tabs.available();
        if ui
            .add_enabled(has_history, egui::Button::new(tr("清除记录")))
            .clicked()
        {
            self.change_history(Change::Clear);
        }
    }

    pub(super) fn remember(&mut self, path: PathBuf) {
        self.closed_tabs.forget(&path);
        // serde_json rejects non-Unicode paths. Keep the editor and session
        // reopen usable without blocking persistence of every other setting.
        if !self.settings.remember_recent || path.to_str().is_none() {
            return;
        }
        if let Some(profile) = &mut self.profile {
            promote(&mut profile.opened, path.clone());
        }
        promote(&mut self.settings.recent, path);
    }

    pub(super) fn change_history(&mut self, change: Change) {
        let result = if let Some(profile) = &mut self.profile {
            profile.update(&mut self.settings, Some(&change))
        } else {
            self.settings.edit_history(&change).map(|_| false)
        };
        match result {
            Err(error) => {
                self.error = Some(format!("{}\n{error}", tr("未能更新最近文件设置。")));
            }
            Ok(stale) if stale || matches!(change, Change::Clear | Change::Remember(_)) => {
                self.closed_tabs = Default::default();
            }
            Ok(_) => {
                if let Change::Remove(path) = change {
                    self.closed_tabs.forget(&path);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::test_app;

    #[test]
    fn pins_survive_mru_eviction_and_legacy_lists_are_normalized() {
        let mut settings: Settings = serde_json::from_value(json!({
            "recent":["first.md","first.md","","other.txt"],
            "pinned":["other.txt","other.txt"]
        }))
        .unwrap();
        settings.normalize_history();
        assert!(settings.remember_recent);
        assert_eq!(
            settings.history().collect::<Vec<_>>(),
            [
                (Path::new("other.txt"), true),
                (Path::new("first.md"), false)
            ]
        );
        for i in 0..40 {
            promote(&mut settings.recent, format!("file-{i}.txt").into());
        }
        assert_eq!(settings.recent.len(), LIMIT);
        assert_eq!(
            settings.history().next(),
            Some((Path::new("other.txt"), true))
        );
        for i in 1..LIMIT {
            settings
                .edit_history(&Change::Pin(format!("file-{i}.txt").into()))
                .unwrap();
        }
        assert!(
            settings
                .edit_history(&Change::Pin("overflow.txt".into()))
                .is_err()
        );
        assert_eq!(settings.pinned.len(), LIMIT);
        assert!(settings.pinned.contains(&"other.txt".into()));
        settings
            .edit_history(&Change::Unpin("other.txt".into()))
            .unwrap();
        assert!(!settings.history().any(|(p, _)| p == Path::new("other.txt")));
    }

    #[cfg(unix)]
    #[test]
    fn a_non_unicode_name_can_reopen_without_breaking_settings_json() {
        use std::{ffi::OsString, os::unix::ffi::OsStringExt};
        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .join(OsString::from_vec(b"weave-\xff.txt".to_vec()));
        fs::write(&path, b"document").unwrap();
        let mut app = test_app(Host::default());
        app.settings.theme = "dark".into();
        app.remember("normal.txt".into());
        let id = app.open_path(&path).unwrap();
        assert!(app.close_approved_tab(id, false, false));
        app.reopen_closed_tab().unwrap();
        assert_eq!(
            app.host.path(app.host.workspace.active().unwrap()),
            Some(path.canonicalize().unwrap().as_path())
        );
        let json = serde_json::to_value(&app.settings).unwrap();
        assert_eq!(json["recent"], json!(["normal.txt"]));
        assert_eq!(json["theme"], "dark");
    }
}
