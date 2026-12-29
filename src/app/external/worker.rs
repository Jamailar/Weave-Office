//! One worker for the window. A slow network volume cannot build up a
//! queue of scans, block the editor, or hold up quit.
use crate::host::{DiskCheck, DiskUpdate, Host};
use eframe::egui;
use std::{
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError},
    time::{Duration, Instant},
};
use weave_workspace::TabId;

const PERIOD: Duration = Duration::from_secs(3);

struct Worker {
    send: SyncSender<(DiskCheck, egui::Context)>,
    receive: Receiver<Option<DiskUpdate>>,
    busy: Option<TabId>,
}

impl Worker {
    fn start() -> Option<Self> {
        let (send, work) = mpsc::sync_channel::<(DiskCheck, egui::Context)>(1);
        let (result, receive) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("weave-disk-check".into())
            .spawn(move || {
                while let Ok((check, ctx)) = work.recv() {
                    let update = check.read().ok().flatten();
                    let changed = update.is_some();
                    if result.send(update).is_err() {
                        return;
                    }
                    // An unchanged file needs no extra pass. Its next scheduled
                    // visit will clear the busy flag before sending new work.
                    if changed {
                        ctx.request_repaint();
                    }
                }
            })
            .ok()?;
        Some(Self {
            send,
            receive,
            busy: None,
        })
    }
}

#[derive(Default)]
pub(super) struct Monitor {
    worker: Option<Worker>,
    next: Option<(TabId, Instant)>,
}

impl Monitor {
    pub(super) fn pause(&mut self) {
        self.next = None;
    }

    pub(super) fn poll(&mut self, ctx: &egui::Context, host: &mut Host) {
        let Some(tab) = host
            .workspace
            .active()
            .filter(|&id| host.path(id).is_some())
        else {
            self.pause();
            return;
        };
        if let Some(worker) = &mut self.worker
            && let Some(id) = worker.busy
        {
            match worker.receive.try_recv() {
                Ok(update) => {
                    worker.busy = None;
                    if let Some(update) = update
                        && let Some(doc) = host.documents.get_mut(&id)
                    {
                        doc.observe(update);
                    }
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(PERIOD);
                    return;
                }
                Err(TryRecvError::Disconnected) => self.worker = None,
            }
        }
        let now = Instant::now();
        if let Some((last, next)) = self.next
            && tab == last
            && next > now
        {
            ctx.request_repaint_after(next - now);
            return;
        }
        let Some(check) = host.active().and_then(|doc| doc.disk_check()) else {
            return;
        };
        self.next = Some((tab, now + PERIOD));
        ctx.request_repaint_after(PERIOD);
        if self.worker.is_none() {
            self.worker = Worker::start();
        }
        if let Some(worker) = &mut self.worker {
            if worker.send.try_send((check, ctx.clone())).is_ok() {
                worker.busy = Some(tab);
            } else {
                self.worker = None;
            }
        }
    }
}
