//! Some Linux desktops have neither a file chooser portal nor Zenity. rfd
//! returns None both in this case and on Cancel. Probe only after a failed
//! native request, keeping a real cancellation terminal.
use super::{FileDialogMode, FileDialogOptions, FileDialogResult};
use eframe::egui;
use std::os::unix::fs::PermissionsExt;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

mod browser;
mod selection;

pub(super) enum Panel {
    Checking(Receiver<bool>),
    Browser(Box<browser::Browser>),
}

impl Panel {
    pub(super) fn builtin(
        ctx: &egui::Context,
        mode: FileDialogMode,
        options: &FileDialogOptions,
    ) -> Self {
        Self::Browser(Box::new(browser::Browser::new(ctx, mode, options)))
    }

    pub(super) fn after_empty_result(ctx: &egui::Context) -> Option<Self> {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("check-file-chooser".into())
            .spawn(move || {
                let available = has_zenity() || has_portal().unwrap_or(false);
                let _ = tx.send(available);
                ctx.request_repaint();
            })
            .ok()?;
        Some(Self::Checking(rx))
    }

    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        mode: FileDialogMode,
        options: &FileDialogOptions,
    ) -> Option<FileDialogResult> {
        if let Self::Checking(rx) = self {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => return None,
                Ok(false) => *self = Self::builtin(ctx, mode, options),
                _ => return Some(FileDialogResult::Cancelled),
            }
        }
        match self {
            Self::Browser(browser) => browser.show(ctx, options),
            Self::Checking(_) => None,
        }
    }
}

fn has_zenity() -> bool {
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|directory| {
            directory
                .join("zenity")
                .metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
    })
}

fn has_portal() -> zbus::Result<bool> {
    // The desktop service may be running without a FileChooser backend.
    // Ask the actual interface instead of looking for .service files.
    let bus = zbus::blocking::connection::Builder::session()?
        .method_timeout(Duration::from_millis(1000))
        .build()?;
    let chooser = zbus::blocking::Proxy::new(
        &bus,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.FileChooser",
    )?;
    chooser.get_property::<u32>("version").map(|v| v > 0)
}
