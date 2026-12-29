//! Keep one check on a background timer. An unchanged document must not
//! wake the renderer. Switching tabs replaces the target even when an old
//! read is stuck on a network volume. Closing never waits for that read.
use crate::host::{DiskCheck, DiskUpdate, Host};
use eframe::egui;
use std::{
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError},
    },
    time::Duration,
};
use weave_workspace::TabId;

const PERIOD: Duration = Duration::from_secs(3);

struct Target {
    tab: TabId,
    check: DiskCheck,
}

#[derive(Default)]
struct Slot {
    target: Option<Arc<Target>>,
    ready: Option<DiskUpdate>,
}

impl Slot {
    fn deliver(&mut self, target: &Arc<Target>, update: DiskUpdate) -> bool {
        if !self.target.as_ref().is_some_and(|t| Arc::ptr_eq(t, target)) {
            return false;
        }
        self.ready = Some(update);
        true
    }
}

struct Worker {
    slot: Arc<Mutex<Slot>>,
    wake: SyncSender<()>,
}

impl Worker {
    fn start(ctx: egui::Context, period: Duration) -> Option<Self> {
        let slot = Arc::<Mutex<Slot>>::default();
        let thread_slot = slot.clone();
        // A signal means "read the latest target". A burst of tab switches
        // needs no more than one queued signal.
        let (wake, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("weave-disk-check".into())
            .spawn(move || check_loop(ctx, thread_slot, rx, period))
            .ok()?;
        Some(Self { slot, wake })
    }
}

fn check_loop(ctx: egui::Context, slot: Arc<Mutex<Slot>>, wake: Receiver<()>, period: Duration) {
    let mut retry = false;
    loop {
        if retry {
            if let Err(RecvTimeoutError::Disconnected) = wake.recv_timeout(period) {
                return;
            }
        } else if wake.recv().is_err() {
            return;
        }
        retry = false;
        let target = {
            let state = slot.lock().unwrap();
            if state.ready.is_some() {
                continue;
            }
            state.target.clone()
        };
        let Some(target) = target else { continue };
        // No mutex held across file I/O or the repaint callback. A read
        // error is transient. Try again on the same schedule as a cache hit.
        let Ok(Some(update)) = target.check.read() else {
            retry = true;
            continue;
        };
        let delivered = slot.lock().unwrap().deliver(&target, update);
        if delivered {
            ctx.request_repaint();
        }
    }
}

#[derive(Default)]
pub(super) struct Monitor {
    worker: Option<Worker>,
}

impl Monitor {
    pub(super) fn pause(&mut self) {
        if let Some(worker) = &self.worker {
            *worker.slot.lock().unwrap() = Slot::default();
        }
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
        let Some(doc) = host.active_mut() else {
            self.pause();
            return;
        };
        if self.worker.is_none() {
            self.worker = Worker::start(ctx.clone(), PERIOD);
        }
        let Some(worker) = &self.worker else { return };
        {
            let mut slot = worker.slot.lock().unwrap();
            if slot
                .target
                .as_ref()
                .is_some_and(|t| t.tab == tab && t.check.watches(doc))
            {
                let Some(update) = slot.ready.take() else {
                    return;
                };
                doc.observe(update);
            }
            slot.ready = None;
            let Some(check) = doc.disk_check() else {
                slot.target = None;
                return;
            };
            slot.target = Some(Arc::new(Target { tab, check }));
        }
        if let Err(TrySendError::Disconnected(_)) = worker.wake.try_send(()) {
            self.worker = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::DiskChange;
    use std::fs;

    #[test]
    fn unchanged_or_still_missing_needs_no_render_and_a_change_wakes_an_idle_window() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("idle.txt");
        fs::write(&path, "original").unwrap();
        let mut host = Host::default();
        host.open(&path).unwrap();
        let ctx = egui::Context::default();
        let (send, repaint) = mpsc::channel();
        ctx.set_repaint_observer(move |request| {
            let _ = send.send(request.delay);
        });
        let mut monitor = Monitor {
            worker: Worker::start(ctx.clone(), Duration::from_millis(5)),
        };
        let quiet = || {
            assert_eq!(
                repaint.recv_timeout(Duration::from_millis(60)),
                Err(RecvTimeoutError::Timeout)
            );
        };
        let wake = || {
            assert_eq!(
                repaint.recv_timeout(Duration::from_secs(5)),
                Ok(Duration::ZERO)
            );
        };
        monitor.poll(&ctx, &mut host);
        quiet();
        fs::remove_file(&path).unwrap();
        wake();
        monitor.poll(&ctx, &mut host);
        assert_eq!(
            host.active().unwrap().external_change(),
            Some(&DiskChange::Missing)
        );
        quiet();
        monitor.pause();
        fs::write(&path, "restored").unwrap();
        quiet();
        monitor.poll(&ctx, &mut host);
        wake();
        monitor.poll(&ctx, &mut host);
        assert!(matches!(
            host.active().unwrap().external_change(),
            Some(DiskChange::Modified(_))
        ));
        quiet();
    }

    #[test]
    fn paused_or_replaced_target_discards_an_in_flight_result_even_for_the_same_tab() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("switch.txt");
        fs::write(&path, "first").unwrap();
        let mut host = Host::default();
        let tab = host.open(&path).unwrap();
        let target = || {
            Arc::new(Target {
                tab,
                check: host.active().unwrap().disk_check().unwrap(),
            })
        };
        let first = target();
        let resumed = target();
        fs::write(&path, "later").unwrap();
        let update = || first.check.read().unwrap().unwrap();
        let mut slot = Slot::default();
        assert!(!slot.deliver(&first, update()));
        slot.target = Some(resumed.clone());
        assert!(!slot.deliver(&first, update()));
        assert!(slot.ready.is_none());
        assert!(slot.deliver(&resumed, resumed.check.read().unwrap().unwrap()));
        assert!(slot.ready.is_some());
    }
}
