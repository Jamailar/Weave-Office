//! Path validation for the Linux built-in panel. Never create, truncate or
//! write a file here. The host still owns the save and conflict checks.
use super::{FileDialogMode, FileDialogOptions};
use crate::file_dialog::accepts_all_files;
use crate::language::tr;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use weave_workspace::FileStamp;

/// Bound the replacement prompt to the file shown. The host still checks
/// the full disk version when publishing the document.
#[derive(Debug, PartialEq)]
pub(super) struct Replacement {
    pub(super) path: PathBuf,
    stamp: FileStamp,
}

impl Replacement {
    pub(super) fn still_current(&self) -> bool {
        FileStamp::read(&self.path).is_ok_and(|current| current == self.stamp)
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum Choice {
    Browse(PathBuf),
    Replace(Replacement),
    Use(Vec<PathBuf>),
}

pub(super) fn extensions(options: &FileDialogOptions) -> Vec<String> {
    if accepts_all_files(&options.filters) {
        return Vec::new();
    }
    options
        .filters
        .iter()
        .flat_map(|(_, extensions)| extensions)
        .map(|extension| extension.trim_start_matches("*.").trim_start_matches('.'))
        .filter(|extension| !extension.is_empty() && !extension.contains('/'))
        .map(str::to_ascii_lowercase)
        .collect()
}

pub(super) fn supported(path: &Path, extensions: &[String]) -> bool {
    extensions.is_empty()
        || path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|extension| {
                extensions
                    .iter()
                    .any(|item| extension.eq_ignore_ascii_case(item))
            })
}

pub(super) fn resolve(directory: &Path, input: &str) -> PathBuf {
    let path = Path::new(input);
    if let Ok(rest) = path.strip_prefix("~")
        && let Some(home) = std::env::home_dir()
    {
        return home.join(rest);
    }
    directory.join(path)
}

pub(super) fn choose(
    mode: FileDialogMode,
    directory: &Path,
    input: &str,
    selected: &[PathBuf],
    extensions: &[String],
) -> Result<Choice, String> {
    if !selected.is_empty() && matches!(mode, FileDialogMode::Open { multiple: true }) {
        for path in selected {
            if !path.is_file() {
                return Err(format!("{}  {}", tr("文件不存在或不可读"), path.display()));
            }
        }
        return Ok(Choice::Use(selected.to_vec()));
    }
    if input.is_empty() && mode != FileDialogMode::Folder {
        return Err(tr("请输入文件名或路径").into());
    }
    let mut path = resolve(directory, input);
    if path.is_dir() {
        return Ok(if mode == FileDialogMode::Folder {
            Choice::Use(vec![path])
        } else {
            Choice::Browse(path)
        });
    }
    if mode == FileDialogMode::Folder {
        return Err(tr("找不到这个文件夹").into());
    }
    if mode != FileDialogMode::Save {
        return if path.is_file() {
            Ok(Choice::Use(vec![path]))
        } else {
            Err(tr("文件不存在或不可读").into())
        };
    }
    if input.ends_with('/')
        || path.file_name().is_none()
        || !path.parent().is_some_and(Path::is_dir)
    {
        return Err(tr("请选择已有的文件夹并输入文件名").into());
    }
    if path.extension().is_none()
        && let [ext] = extensions
    {
        path.set_extension(ext);
    }
    if !supported(&path, extensions) {
        return Err(format!(
            "{}  {}",
            tr("请使用以下扩展名"),
            extensions.join(", ")
        ));
    }
    match FileStamp::read(&path) {
        Ok(stamp) => Ok(Choice::Replace(Replacement { path, stamp })),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Choice::Use(vec![path])),
        Err(_) if path.symlink_metadata().is_ok_and(|m| !m.is_file()) => {
            Err(tr("保存目标必须是普通文件").into())
        }
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn save_suggests_the_single_extension_before_checking_for_overwrite() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let target = dir.join("测试 042.docx");
        let save = |name: &str| choose(FileDialogMode::Save, dir, name, &[], &["docx".into()]);
        assert_eq!(save("测试 042"), Ok(Choice::Use(vec![target.clone()])));
        assert!(!target.exists());
        fs::write(&target, "original").unwrap();
        let prompt = save("测试 042").unwrap();
        assert_eq!(prompt, save("测试 042.docx").unwrap());
        let Choice::Replace(prompt) = prompt else {
            panic!("missing confirmation")
        };
        assert_eq!(prompt.path, target);
        assert!(prompt.still_current());
        assert_eq!(fs::read(&target).unwrap(), b"original");
        assert!(save("wrong.xlsx").is_err());
        assert!(save("missing/one.docx").is_err());
        assert!(save("none/").is_err());
        assert!(save("").is_err());
        assert!(save("NAME.DOCX").is_ok());
        std::os::unix::fs::symlink(&target, dir.join("link.docx")).unwrap();
        assert!(save("link").is_err());
        assert_eq!(fs::read(&target).unwrap(), b"original");
        // A sync client can swap an equal-length file during confirmation.
        let changed = dir.join("new");
        fs::write(&changed, "modified").unwrap();
        fs::rename(&changed, &target).unwrap();
        assert!(!prompt.still_current());
        assert_eq!(fs::read(&target).unwrap(), b"modified");
    }

    #[test]
    fn open_checks_the_whole_selection_and_folder_mode_never_returns_a_file() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let selected = [dir.join("one.txt"), dir.join("two.txt")];
        let mode = FileDialogMode::Open { multiple: true };
        fs::write(&selected[0], "1").unwrap();
        assert!(choose(mode, dir, "", &selected, &[]).is_err());
        fs::write(&selected[1], "2").unwrap();
        assert_eq!(
            choose(mode, dir, "", &selected, &[]),
            Ok(Choice::Use(selected.to_vec()))
        );
        assert_eq!(
            choose(mode, dir, "one.txt", &[], &[]),
            Ok(Choice::Use(vec![selected[0].clone()]))
        );
        assert_eq!(
            choose(mode, dir, dir.to_str().unwrap(), &[], &[]),
            Ok(Choice::Browse(dir.to_owned()))
        );
        assert!(choose(FileDialogMode::Folder, dir, "one.txt", &[], &[]).is_err());
        assert_eq!(
            choose(FileDialogMode::Folder, dir, "", &[], &[]),
            Ok(Choice::Use(vec![dir.to_owned()]))
        );
    }

    #[test]
    fn picker_respects_wildcards_and_case_insensitive_extensions() {
        let mut options = FileDialogOptions {
            filters: vec![("Images".into(), vec!["*.PNG".into(), ".jpg".into()])],
            ..Default::default()
        };
        assert_eq!(extensions(&options), ["png", "jpg"]);
        assert!(supported(Path::new("物品.JPG"), &extensions(&options)));
        assert!(!supported(Path::new("photo.jpeg"), &extensions(&options)));
        options.filters.push(("All".into(), vec!["*.*".into()]));
        assert!(extensions(&options).is_empty());
    }
}
