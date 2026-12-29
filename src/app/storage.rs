//! Per-user preferences and local crash copies. Through v0.1.5 all platforms
//! used the macOS location under HOME (or the temporary directory on Windows).

use super::Settings;
use crate::recovery::Recovery;
use std::{
    env, io,
    path::{Path, PathBuf},
};

pub(super) struct Storage {
    pub settings: PathBuf,
    recovery: PathBuf,
    legacy: PathBuf,
}

fn absolute(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

pub(super) fn current() -> Storage {
    // HOME isn't normally set in Windows Explorer. Use the same fallback as
    // the previous version for discovery only, so existing drafts still open.
    let home = env::home_dir().filter(|p| p.is_absolute());
    let old_base = absolute("HOME")
        .or_else(|| if cfg!(windows) { None } else { home.clone() })
        .unwrap_or_else(env::temp_dir);
    let legacy = old_base.join("Library/Application Support/Weave Office");
    if cfg!(windows) {
        let local = absolute("LOCALAPPDATA")
            .or_else(|| home.map(|p| p.join("AppData/Local")))
            .or_else(|| absolute("APPDATA"));
        Storage::windows(local, legacy)
    } else if cfg!(target_os = "linux") {
        Storage::linux(
            home.as_deref(),
            absolute("XDG_CONFIG_HOME"),
            absolute("XDG_STATE_HOME"),
            legacy,
        )
    } else {
        Storage::together(legacy.clone(), legacy)
    }
}

impl Storage {
    fn together(folder: PathBuf, legacy: PathBuf) -> Self {
        Self {
            settings: folder.join("settings.json"),
            recovery: folder.join("Recovery"),
            legacy,
        }
    }
    fn windows(local: Option<PathBuf>, legacy: PathBuf) -> Self {
        let folder = local
            .map(|root| root.join("Weave Office"))
            .unwrap_or_else(|| legacy.clone());
        Self::together(folder, legacy)
    }
    fn linux(
        home: Option<&Path>,
        config: Option<PathBuf>,
        state: Option<PathBuf>,
        legacy: PathBuf,
    ) -> Self {
        let config = config.or_else(|| home.map(|h| h.join(".config")));
        let state = state.or_else(|| home.map(|h| h.join(".local/state")));
        let settings = config
            .map(|p| p.join("weave-office"))
            .unwrap_or_else(|| legacy.clone())
            .join("settings.json");
        let recovery = state
            .map(|p| p.join("weave-office"))
            .unwrap_or_else(|| legacy.clone())
            .join("Recovery");
        Self {
            settings,
            recovery,
            legacy,
        }
    }
    pub fn load(&self) -> Settings {
        let bytes = match std::fs::read(&self.settings) {
            Err(e)
                if e.kind() == io::ErrorKind::NotFound
                    && self.settings.parent() != Some(&self.legacy) =>
            {
                std::fs::read(self.legacy.join("settings.json"))
            }
            other => other,
        };
        let mut settings: Settings = bytes
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        settings.normalize_history();
        settings
    }

    pub fn open_recovery(&self, override_dir: Option<PathBuf>) -> io::Result<Recovery> {
        if let Some(root) = override_dir {
            return Recovery::open(&root);
        }
        Recovery::open_with_previous(&self.recovery, Some(&self.legacy.join("Recovery")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{
        recent::{Change, Profile},
        tests::test_app,
    };
    use crate::host::Host;

    fn profile(root: &Path) -> (Profile, Settings) {
        Profile::open(Storage::together(root.to_owned(), root.to_owned()))
    }

    #[test]
    fn a_later_exit_cannot_restore_cleared_history_or_reset_changed_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(
            &path,
            br#"{"recent":["private.txt","keep.md"],"theme":"dark"}"#,
        )
        .unwrap();
        let (mut first, mut updated) = profile(dir.path());
        let (second, old) = profile(dir.path());
        let mut app = test_app(Host::default());
        app.profile = Some(second);
        app.settings = old;
        app.remember("private.txt".into());
        app.remember("opened-before-clear.txt".into());
        first
            .update(&mut updated, Some(&Change::Pin("keep.md".into())))
            .unwrap();
        first.update(&mut updated, Some(&Change::Clear)).unwrap();
        let cleared = std::fs::read_to_string(&path).unwrap();
        assert!(!cleared.contains("private.txt"));
        assert!(cleared.contains("keep.md"));
        updated.theme = "light".into();
        first.update(&mut updated, None).unwrap();
        app.settings.scale = 1.25;
        assert!(
            app.profile
                .as_mut()
                .unwrap()
                .update(&mut app.settings, None)
                .unwrap()
        );
        let (_, final_settings) = profile(dir.path());
        assert!(final_settings.recent.is_empty());
        assert_eq!(final_settings.pinned, [PathBuf::from("keep.md")]);
        assert_eq!(final_settings.theme, "light");
        assert_eq!(final_settings.scale, 1.25);
    }

    #[test]
    fn concurrent_exits_merge_distinct_opens_instead_of_replacing_the_list() {
        let dir = tempfile::tempdir().unwrap();
        let sessions: Vec<_> = (0..6)
            .map(|i| {
                let (profile, settings) = profile(dir.path());
                (i, profile, settings)
            })
            .collect();
        let barrier = std::sync::Barrier::new(sessions.len());
        std::thread::scope(|scope| {
            let barrier = &barrier;
            for (i, profile, settings) in sessions {
                scope.spawn(move || {
                    let mut app = test_app(Host::default());
                    app.profile = Some(profile);
                    app.settings = settings;
                    app.remember(format!("file{i}.txt").into());
                    barrier.wait();
                    app.profile
                        .as_mut()
                        .unwrap()
                        .update(&mut app.settings, None)
                        .unwrap();
                });
            }
        });
        let (_, settings) = profile(dir.path());
        assert_eq!(settings.recent.len(), 6);
        for i in 0..6 {
            assert!(
                settings
                    .recent
                    .contains(&PathBuf::from(format!("file{i}.txt")))
            );
        }
    }

    #[test]
    fn disabling_history_is_immediate_and_keeps_explicit_pins_and_real_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("正文.txt");
        std::fs::write(&path, b"original").unwrap();
        let path = path.canonicalize().unwrap();
        let (session, settings) = profile(dir.path());
        let mut app = test_app(Host::default());
        app.profile = Some(session);
        app.settings = settings;
        app.change_history(Change::Pin("pinned.md".into()));
        let id = app.open_path(&path).unwrap();
        assert!(app.close_approved_tab(id, false, false));
        assert!(app.closed_tabs.available());
        app.change_history(Change::Remember(false));
        assert!(!app.closed_tabs.available());
        let id = app.open_path(&path).unwrap();
        assert!(app.close_approved_tab(id, false, false));
        assert!(!app.closed_tabs.available());
        assert!(app.file_directory().is_none());
        let (_, settings) = profile(dir.path());
        assert!(!settings.remember_recent);
        assert!(settings.recent.is_empty());
        assert_eq!(settings.pinned, [PathBuf::from("pinned.md")]);
        app.change_history(Change::Remember(true));
        assert!(app.settings.recent.is_empty());
        let id = app.open_path(&path).unwrap();
        assert!(app.close_approved_tab(id, false, false));
        app.change_history(Change::Remove(path.clone()));
        assert!(!app.closed_tabs.available());
        assert!(profile(dir.path()).1.recent.is_empty());
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
    }

    #[test]
    fn a_failed_history_change_reports_the_error_and_preserves_the_ui() {
        let dir = tempfile::tempdir().unwrap();
        let blocked = dir.path().join("not-a-directory");
        std::fs::write(&blocked, b"keep").unwrap();
        let (profile, settings) = profile(&blocked);
        let mut app = test_app(Host::default());
        app.profile = Some(profile);
        app.settings = settings;
        app.remember("keep.md".into());
        app.change_history(Change::Clear);
        assert!(app.error.is_some());
        assert_eq!(app.settings.recent, [PathBuf::from("keep.md")]);
        assert_eq!(std::fs::read(&blocked).unwrap(), b"keep");
    }

    #[test]
    fn windows_locations_do_not_depend_on_home_and_migrate_settings_once() {
        let root = tempfile::tempdir().unwrap();
        let local = root.path().join("AppData/Local");
        let legacy = root
            .path()
            .join("Temp/Library/Application Support/Weave Office");
        let old = legacy.join("settings.json");
        Settings {
            theme: "dark".into(),
            recent: vec![PathBuf::from("示例.md")],
            ..Default::default()
        }
        .save(&old)
        .unwrap();
        let paths = Storage::windows(Some(local.clone()), legacy);
        assert_eq!(paths.settings, local.join("Weave Office/settings.json"));
        assert_eq!(paths.recovery, local.join("Weave Office/Recovery"));
        let mut loaded = paths.load();
        assert_eq!(loaded.theme, "dark");
        assert_eq!(loaded.recent, [PathBuf::from("示例.md")]);
        loaded.theme = "light".into();
        loaded.save(&paths.settings).unwrap();
        assert_eq!(paths.load().theme, "light");
        assert!(old.is_file());
    }

    #[test]
    fn linux_uses_separate_configuration_and_state_roots_and_honors_explicit_recovery() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        let legacy = home.join("Library/Application Support/Weave Office");
        let paths = Storage::linux(Some(home), None, None, legacy.clone());
        assert_eq!(
            paths.settings,
            home.join(".config/weave-office/settings.json")
        );
        assert_eq!(
            paths.recovery,
            home.join(".local/state/weave-office/Recovery")
        );
        let custom = Storage::linux(
            Some(home),
            Some(home.join("config")),
            Some(home.join("state")),
            legacy,
        );
        assert_eq!(
            custom.settings,
            home.join("config/weave-office/settings.json")
        );
        assert_eq!(custom.recovery, home.join("state/weave-office/Recovery"));
        let override_root = home.join("explicit");
        let recovery = custom.open_recovery(Some(override_root.clone())).unwrap();
        assert_eq!(recovery.dir().parent(), Some(override_root.as_path()));
        assert!(!custom.recovery.exists());
    }
}
