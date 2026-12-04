//! Moving files between devices.
//!
//! The receiver pulls. It opens one stream per file and says where to start, so it
//! decides how many files run at once and can pick up a half-finished file after
//! the connection dropped. The sender only serves.
//!
//! Integrity is one BLAKE3 hash over the whole file, compared at the end. On a
//! resume both sides re-read the part they already have locally to keep the hash
//! honest, which costs a disk read and no network.

use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use quinn::{RecvStream, SendStream};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info};

use crate::engine::{Inner, rand_u64};
use crate::ids::now_ms;
use crate::journal::{ItemState, Key, PARTIAL_DIR, RecordItem, Run, Stage, TransferRecord, partial_name};
use crate::error::{Error, Result};
use crate::events::{Event, TransferDone, TransferProgress};
use crate::ids::{DeviceId, Platform};
use crate::proto::{
    self, FileAck, FileRequest, FileResponse, FileTrailer, MAX_SMALL_FRAME, Msg, STREAM_FILE, ShareItem,
    ShareOffer, ShareOrigin, ShareReply, ShareResume, ShareResumed,
};
use crate::session::Session;

const CHUNK: usize = 256 * 1024;
const PROGRESS_EVERY: Duration = Duration::from_millis(100);
const CONCURRENT_FILES: usize = 3;
const MAX_ATTEMPTS: u32 = 8;

#[derive(Clone, Debug)]
pub struct OutgoingFile {
    /// What the platform can open: a path on desktop, a content URI on Android.
    pub source: String,
    pub name: String,
    /// Zero means "look it up".
    pub size: u64,
    pub mime: String,
}

#[derive(Clone, Debug)]
pub struct SendReport {
    pub offer: u64,
    pub sent_to: Vec<DeviceId>,
    /// Not connected now: every target that did not get it, queued or not.
    pub offline: Vec<DeviceId>,
    /// Of `offline`, the ones it waits in the queue for (P3): the offer goes when they come back.
    pub queued: Vec<DeviceId>,
    /// The offer holds folders and these devices did not say they take them (P4): they got nothing, and the app sends them the
    /// folders as zips. A device that is away and was not seen since the start is among them, since what it takes is not known.
    pub no_folders: Vec<DeviceId>,
}

/// Whether an offer of this origin waits for a device that is away (P3). What belonged to a moment does not: a copied picture, a photo
/// the other device asked for, a drop on the edge of the screen. Nobody wants those days later.
pub fn queues(origin: ShareOrigin) -> bool {
    !matches!(origin, ShareOrigin::Clipboard | ShareOrigin::Capture(_) | ShareOrigin::Drag)
}

/// On mobile data, files above this are not taken without asking, also from a device that may send without asking (a large file from a
/// computer would otherwise cost the data of the phone without anyone seeing it). The same as the most a copy may be: what is copied
/// still comes by itself, anything larger is asked about.
pub const METERED_ASK_BYTES: u64 = 50 * 1024 * 1024;

/// A device that answers `ShareResume` (P2). An older one is not asked: the receiver pulls the rest straight away, and the sender
/// answers that pull with `NO_LONGER_AVAILABLE` when it lost the offer.
pub const RESUME_CAP: &str = "share.resume";
/// How long a receiver waits for `ShareResumed` before it pulls anyway, as from an older sender.
const RESUME_WAIT: Duration = Duration::from_secs(15);

/// The fixed codes in `TransferDone::error` and in the journal, which the apps translate (R-V13, see docs/TRANSFERS.md). Nothing else
/// ever goes there: what went wrong in detail goes to the log.
/// Stopped by a person, on either side.
pub const REASON_CANCELLED: &str = "cancelled";
/// The receiver said no (R-B14).
pub const REASON_DECLINED: &str = "declined";
/// Nobody said yes in time, it waited too long in the queue (P3), or it stopped halfway too long ago.
pub const REASON_EXPIRED: &str = "expired";
/// The sender no longer has the file or the offer.
pub const REASON_GONE: &str = "gone";
/// The file changed at the sender since it was offered, so what would come is not what was sent.
pub const REASON_CHANGED: &str = "changed";
/// The receiver has less free space than the files take (P5).
pub const REASON_NO_SPACE: &str = "no space";
/// The connection dropped and did not come back in time, or kept dropping.
pub const REASON_CONNECTION_LOST: &str = "connection lost";
/// What came in did not match what was sent, also after trying again.
pub const REASON_CHECKSUM: &str = "checksum failed";
/// The receiver could not write or store the file.
pub const REASON_NOT_SAVED: &str = "not saved";
/// Anything else, such as a refusal of a sender in words this version does not know.
pub const REASON_FAILED: &str = "failed";
/// Every code, so an app or a test can tell a code from an older sentence.
pub const REASONS: &[&str] = &[
    REASON_CANCELLED,
    REASON_DECLINED,
    REASON_EXPIRED,
    REASON_GONE,
    REASON_CHANGED,
    REASON_NO_SPACE,
    REASON_CONNECTION_LOST,
    REASON_CHECKSUM,
    REASON_NOT_SAVED,
    REASON_FAILED,
];

/// What a sender answers a pull it will not serve. Older receivers show these as they are, so on the wire they stay sentences; a new
/// receiver turns them into codes (`reason_from_sender`).
/// An offer it does not have for that receiver.
const NO_LONGER_AVAILABLE: &str = "that offer is no longer available";
/// The file cannot be opened any more; the error of the platform follows after a colon.
const CANNOT_OPEN: &str = "could not open the file";
/// A queued file that changed before its offer went out (P3).
const CHANGED_SINCE_SENT: &str = "the file changed since it was sent";
/// A resume asked for more than the file has: it got shorter.
const PAST_THE_END: &str = "resume point is past the end";

/// The code for the words a sender refused a pull with. A newer sender may send a code itself.
fn reason_from_sender(words: &str) -> &'static str {
    if words == NO_LONGER_AVAILABLE || words.starts_with(CANNOT_OPEN) {
        REASON_GONE
    } else if words == CHANGED_SINCE_SENT || words == PAST_THE_END {
        REASON_CHANGED
    } else {
        REASONS.iter().copied().find(|code| *code == words).unwrap_or(REASON_FAILED)
    }
}

/// The words a sender refuses a pull of a file with that ended for that receiver with `reason` (P3: changed or gone before it went
/// out), so a new receiver gets the same code and an older one a sentence.
fn refusal_for(reason: Option<&str>) -> String {
    match reason {
        Some(REASON_CHANGED) => CHANGED_SINCE_SENT.to_string(),
        Some(REASON_GONE) => format!("{CANNOT_OPEN}: it is no longer there"),
        _ => NO_LONGER_AVAILABLE.to_string(),
    }
}

/// Why a pull of one file did not work: the code it ends with, and what happened, for the log.
enum PullError {
    /// Worth trying again, probably from where it stopped.
    Retry(&'static str, String),
    Fatal(&'static str, String),
}

impl Inner {
    pub(crate) async fn send_files(
        self: &Arc<Self>,
        targets: &[DeviceId],
        files: Vec<OutgoingFile>,
        origin: ShareOrigin,
    ) -> Result<SendReport> {
        self.send_files_as(targets, files, origin, rand_u64(), None).await
    }

    /// `send_files` with the number of the offer given, and the device on whose request it is made (P9: A asks this device to send).
    pub(crate) async fn send_files_as(
        self: &Arc<Self>,
        targets: &[DeviceId],
        files: Vec<OutgoingFile>,
        origin: ShareOrigin,
        offer_id: u64,
        requested_by: Option<DeviceId>,
    ) -> Result<SendReport> {
        if files.is_empty() {
            return Err(Error::invalid("nothing to send"));
        }
        let (mut files, folders) = if self.folders_on() {
            crate::folders::open_up(files)?
        } else {
            (files.into_iter().map(|file| (file, String::new())).collect(), Vec::new())
        };
        if files.is_empty() && folders.is_empty() {
            return Err(Error::invalid("nothing to send"));
        }
        let has_folders = !folders.is_empty() || files.iter().any(|(_, path)| !path.is_empty());
        let (targets, no_folders): (Vec<DeviceId>, Vec<DeviceId>) = if has_folders {
            targets.iter().copied().partition(|id| self.peer_has_cap(id, crate::folders::FOLDERS_CAP))
        } else {
            (targets.to_vec(), Vec::new())
        };
        let mut changed = vec![None; files.len()];
        for ((file, _), changed) in files.iter_mut().zip(changed.iter_mut()) {
            // When it last changed, also when the app knows the size: a resume (P2) and the queue (P3) compare it to see a file that was
            // edited without changing size.
            if let Ok(meta) = self.files.open_read(&file.source).and_then(|opened| opened.metadata()) {
                if file.size == 0 {
                    file.size = meta.len();
                }
                *changed = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            }
        }

        // An inactive device gets nothing and nothing waits for it: setting it active again brings no backlog (see `inactive`).
        let (inactive, targets): (Vec<DeviceId>, Vec<DeviceId>) = targets.into_iter().partition(|id| self.link_inactive(id));
        let (online, mut offline): (Vec<DeviceId>, Vec<DeviceId>) =
            targets.iter().copied().partition(|id| self.session_of(id).is_some());
        let queue = queues(origin) && self.queue_offline.load(std::sync::atomic::Ordering::Relaxed);
        let queued: Vec<DeviceId> = if queue { offline.clone() } else { Vec::new() };
        offline.extend(inactive);
        let items: Vec<RecordItem> = files
            .into_iter()
            .zip(changed)
            .map(|((f, path), changed)| RecordItem {
                name: f.name,
                size: f.size,
                mime: f.mime,
                modified: None,
                source: f.source,
                source_modified_ms: changed.map(|d| d.as_millis() as u64),
                path,
            })
            .collect();
        let mut record = TransferRecord::outgoing(offer_id, origin, items, &online, &queued);
        record.folders = folders;
        record.requested_by = requested_by;
        let offer = record.share_offer();
        let key = Key::Out(offer_id);
        // In the journal before it goes out: a receiver that takes it without asking pulls at once.
        if !record.peers.is_empty() {
            self.journal.insert(record);
        }

        let (mut sent_to, mut offline, mut queued) = (Vec::new(), offline, queued);
        for id in online {
            if self.send_to(&id, Msg::ShareOffer(offer.clone())).await.is_ok() {
                sent_to.push(id);
                continue;
            }
            // It never got there: it waits like for a device that was away, or nothing waits for it.
            self.journal.change(key, |record| {
                if queue && let Some(receiver) = record.peer_mut(&id) {
                    receiver.stage = Stage::Queued;
                    receiver.offered_ms = 0;
                } else {
                    record.peers.retain(|p| p.device != id);
                }
            });
            offline.push(id);
            if queue {
                queued.push(id);
            }
        }
        if sent_to.is_empty() && queued.is_empty() {
            self.journal.remove(key);
        }
        // A device that came back while this was being sent saw nothing in the queue yet.
        for id in &queued {
            if self.session_of(id).is_some() {
                let this = Arc::clone(self);
                let id = *id;
                tokio::spawn(async move { this.send_queued(id).await });
            }
        }
        Ok(SendReport { offer: offer_id, sent_to, offline, queued, no_folders })
    }

    /// Sends what waited in the queue for `peer`, which is connected now (P3). Each source is looked at first: a file that is gone or
    /// changed since it was sent ends for that device with `gone` or `changed` and is not served; the rest goes. An offer of which
    /// nothing is left is not sent at all.
    pub(crate) async fn send_queued(self: Arc<Self>, peer: DeviceId) {
        if self.link_inactive(&peer) {
            return;
        }
        for key in self.journal.queued_for(&peer) {
            let Key::Out(offer_id) = key else { continue };
            let Some(items) = self.journal.read(key, |record| record.items.clone()) else { continue };
            let this = self.clone();
            let which: Vec<u32> = (0..items.len() as u32).collect();
            let Ok((changed, gone)) = tokio::task::spawn_blocking(move || this.changed_or_gone(&items, &which)).await else {
                continue;
            };
            // Claimed in one change, so two connects in a row send it once.
            let claimed = self
                .journal
                .change(key, |record| {
                    let receiver = record.peer_mut(&peer).filter(|p| p.stage == Stage::Queued)?;
                    let mut ended = Vec::new();
                    for (list, reason) in [(&changed, REASON_CHANGED), (&gone, REASON_GONE)] {
                        for &index in list {
                            if let Some(progress) = receiver.items.get_mut(index as usize)
                                && !progress.state.is_final()
                            {
                                progress.state = ItemState::Failed;
                                progress.error = Some(reason.to_string());
                                ended.push((index, reason));
                            }
                        }
                    }
                    let send = receiver.unfinished();
                    if send {
                        receiver.stage = Stage::Offered;
                        receiver.offered_ms = now_ms();
                    } else {
                        receiver.stage = Stage::Closed;
                    }
                    let ended: Vec<(u32, RecordItem, &str)> =
                        ended.into_iter().map(|(index, reason)| (index, record.items[index as usize].clone(), reason)).collect();
                    Some((record.share_offer(), send, ended))
                })
                .flatten();
            let Some((offer, send, ended)) = claimed else { continue };
            self.emit(Event::TransfersChanged);
            for (index, item, reason) in ended {
                self.emit(Event::Finished(TransferDone {
                    offer: offer_id,
                    index,
                    peer,
                    incoming: false,
                    name: item.name,
                    size: item.size,
                    location: None,
                    error: Some(reason.to_string()),
                }));
            }
            if !send {
                if let Some(run) = self.journal.run(key) {
                    run.stop_peer(&peer);
                }
                info!(%peer, offer = offer_id, "a queued offer had nothing left to send");
                continue;
            }
            info!(%peer, offer = offer_id, "a queued offer goes out");
            if self.send_to(&peer, Msg::ShareOffer(offer)).await.is_err() {
                // Gone again before it got there: back in the queue for the next time.
                self.journal.change(key, |record| {
                    if let Some(receiver) = record.peer_mut(&peer)
                        && receiver.stage == Stage::Offered
                    {
                        receiver.stage = Stage::Queued;
                        receiver.offered_ms = 0;
                    }
                });
                self.emit(Event::TransfersChanged);
            }
        }
    }

    /// The connection with `peer` went. An offer is handed to the connection before it is written, so one it pulled nothing of may never
    /// have got there: it goes back in the queue and goes out again when `peer` is back (a receiver that had it already leaves the second
    /// one out, as the same offer twice). Without this it would wait for a yes that cannot come and lapse after hours instead of days.
    pub(crate) fn requeue_unpulled(&self, peer: DeviceId) {
        if !self.queue_offline.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let mut moved = false;
        for key in self.journal.unpulled_by(&peer) {
            moved |= self
                .journal
                .change(key, |record| {
                    let origin = record.origin;
                    let receiver = record.peer_mut(&peer).filter(|p| p.stage == Stage::Offered)?;
                    let untouched = receiver.items.iter().all(|item| item.state == ItemState::Waiting && item.done == 0);
                    if !queues(origin) || !untouched {
                        return None;
                    }
                    receiver.stage = Stage::Queued;
                    receiver.offered_ms = 0;
                    Some(())
                })
                .flatten()
                .is_some();
        }
        if moved {
            info!(%peer, "offers it pulled nothing of are back in the queue");
            self.emit(Event::TransfersChanged);
        }
    }

    /// Sends the queue to every device it waits for that is connected now. The connect itself does this; this catches an offer whose
    /// send failed because the connection went at that moment.
    pub(crate) fn send_queued_to_connected(self: &Arc<Self>) {
        for peer in self.journal.queued_peers() {
            if self.session_of(&peer).is_some() {
                let this = self.clone();
                tokio::spawn(async move { this.send_queued(peer).await });
            }
        }
    }

    /// Which of `which` can no longer be opened (gone) or changed since they were offered (another size, or another time of change
    /// where that was known). For a resume (P2) and the queue (P3).
    fn changed_or_gone(&self, items: &[RecordItem], which: &[u32]) -> (Vec<u32>, Vec<u32>) {
        let (mut changed, mut gone) = (Vec::new(), Vec::new());
        for &index in which {
            let Some(item) = items.get(index as usize) else {
                gone.push(index);
                continue;
            };
            let Ok(meta) = self.files.open_read(&item.source).and_then(|file| file.metadata()) else {
                gone.push(index);
                continue;
            };
            let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64);
            let other_size = item.size > 0 && meta.len() != item.size;
            let other_time = item.source_modified_ms.is_some_and(|then| modified.is_some_and(|now| now != then));
            if other_size || other_time {
                changed.push(index);
            }
        }
        (changed, gone)
    }

    pub(crate) fn on_share_offer(self: Arc<Self>, from: DeviceId, mut offer: ShareOffer) {
        // A drop comes with the shared mouse and the app lands it without asking. A device that may not control this one gets the
        // same as any other offer (P6).
        if offer.origin == ShareOrigin::Drag && !self.allowed(&from, crate::trust::Permission::Control) {
            offer.origin = ShareOrigin::Files;
        }
        let key = Key::In(from, offer.id);
        // This device did not say it takes folders, so it builds none: the files come in loose, as before (P4).
        if !self.folders_on() {
            offer.folders.clear();
            offer.items.iter_mut().for_each(|item| item.path.clear());
        }
        // Numbers are random, so this is the same offer said twice; the one that is here already counts.
        if self.journal.read(key, |_| ()).is_some() {
            debug!(%from, offer = offer.id, "an offer that is here already, left out");
            return;
        }
        let size: u64 = offer.items.iter().map(|item| item.size).sum();
        let held = self.metered.load(std::sync::atomic::Ordering::Relaxed) && size > METERED_ASK_BYTES;
        let auto = {
            let settings = self.settings.read().unwrap();
            // Sent because a third device asked (P9): taken without asking only if this device would also take it from that one. One
            // that is not in the circle never is.
            let asker_too = offer.requested_by.is_none_or(|asker| {
                settings.for_device(&asker).auto_accept && self.circle.read().unwrap().members().iter().any(|member| member.id == asker)
            });
            settings.for_device(&from).auto_accept && asker_too && !held
        };
        let run = self.journal.insert(TransferRecord::incoming(from, &offer, held));
        // Nobody is asked about what cannot fit (P5); the files end at once, here and at the sender.
        if self.too_big_here(key) {
            run.started.store(true, std::sync::atomic::Ordering::SeqCst);
            self.refuse_for_space(from, key);
            return;
        }
        // After the insert: an app that accepts straight from the event must find the offer.
        self.emit(Event::ShareOffered { from, offer });
        if auto {
            self.begin_receive(from, key, run);
        }
    }

    /// Whether the offer `offer` of `from` waits for the person because this device is on mobile data (see `TransferRecord::held`).
    pub(crate) fn offer_held(&self, from: DeviceId, offer: u64) -> bool {
        self.journal.read(Key::In(from, offer), |record| record.held).unwrap_or(false)
    }

    /// Stops a transfer, from either side, and tells the other device so it stops too. The files already done stay.
    pub(crate) async fn cancel_transfer(self: &Arc<Self>, peer: DeviceId, offer: u64, incoming: bool) {
        // Sent by another device at this one's request (P9): that device stops it.
        if !incoming && self.journal.read(Key::Out(offer), |_| ()).is_none() && self.cancel_relay(peer, offer).await {
            return;
        }
        if incoming {
            self.stop_incoming(peer, offer);
        } else {
            let (ended, queued) = self.stop_outgoing(peer, offer, ItemState::Cancelled, None);
            // Nothing of it ran or went out, so nothing else says it ended; the other device never heard of it either (P3).
            if queued {
                for (index, item) in ended {
                    self.emit(Event::Finished(TransferDone {
                        offer,
                        index,
                        peer,
                        incoming: false,
                        name: item.name,
                        size: item.size,
                        location: None,
                        error: Some(REASON_CANCELLED.to_string()),
                    }));
                }
                return;
            }
        }
        let _ = self.send_to(&peer, Msg::ShareCancel { id: offer }).await;
    }

    /// The other device stopped a transfer.
    pub(crate) fn on_share_cancel(self: &Arc<Self>, peer: DeviceId, offer: u64) {
        self.stop_incoming(peer, offer);
        self.stop_outgoing(peer, offer, ItemState::Cancelled, None);
    }

    /// Stops an incoming offer. Files being pulled stop and take their partial file with them. An offer that is not being pulled
    /// (it waited for a yes, or stopped halfway before a restart) has nothing that would end it, so it ends here.
    fn stop_incoming(self: &Arc<Self>, peer: DeviceId, offer: u64) {
        let key = Key::In(peer, offer);
        let Some(run) = self.journal.run(key) else { return };
        run.cancel.cancel();
        let idle = !run.started.load(std::sync::atomic::Ordering::SeqCst);
        let (count, ended) = self
            .journal
            .change(key, |record| {
                let mut ended = Vec::new();
                if let Some(sender) = record.peer_mut(&peer) {
                    if idle {
                        ended = sender.close(ItemState::Cancelled, None);
                    } else {
                        sender.stage = Stage::Closed;
                    }
                }
                let ended: Vec<(u32, RecordItem)> =
                    ended.into_iter().map(|index| (index, record.items[index as usize].clone())).collect();
                (record.items.len(), ended)
            })
            .unwrap_or_default();
        if idle {
            for index in 0..count {
                let _ = std::fs::remove_file(self.partial_path(peer, offer, index as u32));
            }
        }
        // Files being pulled say so themselves when they stop; these were not, so the app hears it here and lets the question go.
        for (index, item) in ended {
            self.emit(Event::Finished(TransferDone {
                offer,
                index,
                peer,
                incoming: true,
                name: item.name,
                size: item.size,
                location: None,
                error: ItemState::Cancelled.reason().map(str::to_string),
            }));
        }
        if idle {
            self.hand_over_folders_later(peer, offer);
        }
    }

    /// Stops serving an outgoing offer to one receiver, and leaves the others running (R-B8). Returns the files that ended now, and
    /// whether it still waited in the queue for that receiver: read in the same change as the stop, so the queue cannot send it in
    /// between (P3).
    fn stop_outgoing(&self, peer: DeviceId, offer: u64, state: ItemState, error: Option<String>) -> (Vec<(u32, RecordItem)>, bool) {
        let key = Key::Out(offer);
        let Some(run) = self.journal.run(key) else { return (Vec::new(), false) };
        run.stop_peer(&peer);
        self.journal
            .change(key, |record| {
                let receiver = record.peer_mut(&peer).filter(|p| p.pending());
                let queued = receiver.as_ref().is_some_and(|p| p.stage == Stage::Queued);
                let ended = receiver.map(|p| p.close(state, error)).unwrap_or_default();
                if record.peers.iter().all(|p| !p.pending()) {
                    run.cancel.cancel();
                }
                (ended.into_iter().map(|index| (index, record.items[index as usize].clone())).collect(), queued)
            })
            .unwrap_or_default()
    }

    /// The answer of a receiver to an offer. Only a no is sent: it was declined, or it expired there before anyone said yes. The
    /// sender hears it as one finished file each, so nothing waits there for an answer that came (R-B14).
    pub(crate) fn on_share_reply(&self, peer: DeviceId, reply: ShareReply) {
        debug!(%peer, offer = reply.id, accepted = reply.accepted, "share reply");
        if reply.accepted {
            return;
        }
        // Only codes reach the apps; a reason in words this version does not know is a no all the same.
        let reason = reply.reason.filter(|r| REASONS.contains(&r.as_str())).unwrap_or_else(|| REASON_DECLINED.to_string());
        let state = match reason.as_str() {
            REASON_EXPIRED => ItemState::Expired,
            REASON_NO_SPACE => ItemState::Failed,
            _ => ItemState::Declined,
        };
        for (index, item) in self.stop_outgoing(peer, reply.id, state, Some(reason.clone())).0 {
            self.emit(Event::Finished(TransferDone {
                offer: reply.id,
                index,
                peer,
                incoming: false,
                name: item.name,
                size: item.size,
                location: None,
                error: Some(reason.clone()),
            }));
        }
    }

    /// Starts receiving an offer that was waiting for a yes.
    pub(crate) fn accept_offer(self: &Arc<Self>, from: DeviceId, offer_id: u64) -> Result<()> {
        let key = Key::In(from, offer_id);
        let gone = || Error::invalid("that offer is gone");
        let run = self.journal.run(key).ok_or_else(gone)?;
        let stage = self.journal.read(key, |record| record.peer(&from).map(|p| p.stage)).flatten().ok_or_else(gone)?;
        // Stopped halfway before a restart: that is picked up on purpose (P2), never by a yes that was meant for the offer.
        if stage == Stage::Accepted && !run.started.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(Error::invalid("that transfer stopped halfway"));
        }
        self.begin_receive(from, key, run);
        Ok(())
    }

    pub(crate) async fn decline_offer(&self, from: DeviceId, offer_id: u64) {
        let key = Key::In(from, offer_id);
        if let Some(run) = self.journal.run(key) {
            run.cancel.cancel();
        }
        // The person said no here, so there is nothing of it to show later either.
        self.journal.remove(key);
        let reply = ShareReply { id: offer_id, accepted: false, reason: None };
        let _ = self.send_to(&from, Msg::ShareReply(reply)).await;
    }

    fn begin_receive(self: &Arc<Self>, from: DeviceId, key: Key, run: Arc<Run>) {
        if run.started.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        // The free space can have gone since the offer came in.
        if self.too_big_here(key) {
            self.refuse_for_space(from, key);
            return;
        }
        self.journal.change(key, |record| {
            if let Some(sender) = record.peer_mut(&from)
                && sender.stage == Stage::Offered {
                    sender.stage = Stage::Accepted;
                }
        });
        let this = self.clone();
        tokio::spawn(async move { this.receive_all(from, key, run).await });
    }

    /// Yes to a transfer that stopped halfway before this start (P2). See `Engine::resume_transfer`.
    pub(crate) fn resume_transfer(self: &Arc<Self>, from: DeviceId, offer: u64) -> Result<()> {
        let key = Key::In(from, offer);
        if !self.journal.resumable().iter().any(|record| record.key() == key) {
            return Err(Error::invalid("that transfer does not wait to go on"));
        }
        // Waiting ten minutes for the sender inside a yes would leave the person looking at nothing; the app greys Go on instead.
        if self.session_of(&from).is_none() {
            return Err(Error::invalid("the sender is not connected"));
        }
        let run = self.journal.run(key).ok_or_else(|| Error::invalid("that transfer is gone"))?;
        if run.started.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return Ok(());
        }
        let this = self.clone();
        tokio::spawn(async move { this.resume_all(from, key, run).await });
        Ok(())
    }

    async fn resume_all(self: Arc<Self>, from: DeviceId, key: Key, run: Arc<Run>) {
        let Key::In(_, offer) = key else { return };
        let wanted: Vec<u32> = self
            .journal
            .read(key, |record| unfinished(record).into_iter().map(|(index, _)| index).collect())
            .unwrap_or_default();
        if self.peer_has_cap(&from, RESUME_CAP)
            && let Some(answer) = self.ask_resume(from, offer, wanted).await
        {
            if !answer.ok {
                self.end_incoming(from, offer, None, REASON_GONE, true);
                return;
            }
            self.end_incoming(from, offer, Some(&answer.changed), REASON_CHANGED, false);
            self.end_incoming(from, offer, Some(&answer.gone), REASON_GONE, false);
        }
        if run.cancel.is_cancelled() {
            return;
        }
        if self.too_big_here(key) {
            self.refuse_for_space(from, key);
            return;
        }
        self.receive_all(from, key, run).await;
    }

    async fn ask_resume(&self, from: DeviceId, offer: u64, items: Vec<u32>) -> Option<ShareResumed> {
        let (tell, answer) = tokio::sync::oneshot::channel();
        self.resume_waits.lock().unwrap().insert((from, offer), tell);
        let sent = self.send_to(&from, Msg::ShareResume(ShareResume { id: offer, items })).await;
        let answer = match sent {
            Ok(_) => tokio::time::timeout(RESUME_WAIT, answer).await.ok().and_then(|answer| answer.ok()),
            Err(_) => None,
        };
        self.resume_waits.lock().unwrap().remove(&(from, offer));
        answer
    }

    pub(crate) fn on_share_resumed(&self, from: DeviceId, answer: ShareResumed) {
        if let Some(waiting) = self.resume_waits.lock().unwrap().remove(&(from, answer.id)) {
            let _ = waiting.send(answer);
        }
    }

    /// A receiver picks up a transfer that stopped halfway (P2): says whether this device still has it for that receiver, and which
    /// files changed or can no longer be opened. Those end here too.
    pub(crate) fn on_share_resume(self: Arc<Self>, from: DeviceId, ask: ShareResume) {
        tokio::spawn(async move {
            let this = self.clone();
            let answer = tokio::task::spawn_blocking(move || this.check_resume(from, &ask)).await;
            if let Ok(answer) = answer {
                let _ = self.send_to(&from, Msg::ShareResumed(answer)).await;
            }
        });
    }

    fn check_resume(&self, from: DeviceId, ask: &ShareResume) -> ShareResumed {
        let key = Key::Out(ask.id);
        let found = self.journal.read(key, |record| record.peer(&from).filter(|p| p.open()).map(|_| record.items.clone())).flatten();
        let Some(items) = found else {
            return ShareResumed { id: ask.id, ok: false, changed: Vec::new(), gone: Vec::new() };
        };
        let (changed, gone) = self.changed_or_gone(&items, &ask.items);
        let ended = self
            .journal
            .change(key, |record| {
                let mut ended = Vec::new();
                for (list, reason) in [(&changed, REASON_CHANGED), (&gone, REASON_GONE)] {
                    for &index in list {
                        if let Some(progress) = record.item_mut(&from, index)
                            && !progress.state.is_final()
                        {
                            progress.state = ItemState::Failed;
                            progress.error = Some(reason.to_string());
                            if let Some(item) = record.items.get(index as usize) {
                                ended.push((index, item.clone(), reason));
                            }
                        }
                    }
                }
                ended
            })
            .unwrap_or_default();
        for (index, item, reason) in ended {
            self.emit(Event::Finished(TransferDone {
                offer: ask.id,
                index,
                peer: from,
                incoming: false,
                name: item.name,
                size: item.size,
                location: None,
                error: Some(reason.to_string()),
            }));
        }
        ShareResumed { id: ask.id, ok: true, changed, gone }
    }

    /// No to a transfer that stopped halfway before this start (P2). See `Engine::discard_transfer`.
    pub(crate) async fn discard_transfer(self: &Arc<Self>, from: DeviceId, offer: u64) -> Result<()> {
        let key = Key::In(from, offer);
        if !self.journal.resumable().iter().any(|record| record.key() == key) {
            return Err(Error::invalid("that transfer does not wait to go on"));
        }
        // Throws the partial files away, ends each file as cancelled, and tells the sender. A sender that is away now does not hear it:
        // it lets its side go after `journal::UNFINISHED_KEPT`, and nothing pulls from it before then.
        self.cancel_transfer(from, offer, true).await;
        Ok(())
    }

    /// Ends files of an incoming offer that will not come: `which` of them, or every one that has not ended. Their partial files go, and
    /// each gets one `Finished` with `reason`. `close`: nothing more is pulled from that sender for this offer.
    fn end_incoming(self: &Arc<Self>, from: DeviceId, offer: u64, which: Option<&[u32]>, reason: &str, close: bool) {
        let key = Key::In(from, offer);
        let ended = self
            .journal
            .change(key, |record| {
                let mut ended = Vec::new();
                for (index, item) in unfinished(record) {
                    if which.is_some_and(|which| !which.contains(&index)) {
                        continue;
                    }
                    if let Some(progress) = record.item_mut(&from, index) {
                        progress.state = ItemState::Failed;
                        progress.error = Some(reason.to_string());
                    }
                    ended.push((index, item));
                }
                if close && let Some(sender) = record.peer_mut(&from) {
                    sender.stage = Stage::Closed;
                }
                ended
            })
            .unwrap_or_default();
        for (index, item) in ended {
            let _ = std::fs::remove_file(self.partial_path(from, offer, index));
            self.emit(Event::Finished(TransferDone {
                offer,
                index,
                peer: from,
                incoming: true,
                name: item.name,
                size: item.size,
                location: None,
                error: Some(reason.to_string()),
            }));
        }
        self.hand_over_folders_later(from, offer);
    }

    /// The bytes still to come for an incoming offer are more than the free space this device last reported in its status (P5). A
    /// file that is half here counts for what is missing.
    fn too_big_here(&self, key: Key) -> bool {
        let Some(free) = self.my_status.lock().unwrap().free_storage else { return false };
        let needed = self
            .journal
            .read(key, |record| {
                let Some(sender) = record.peers.first() else { return 0 };
                sender
                    .items
                    .iter()
                    .zip(&record.items)
                    .filter(|(progress, _)| !progress.state.is_final())
                    .map(|(progress, item)| item.size.saturating_sub(progress.done))
                    .sum::<u64>()
            })
            .unwrap_or(0);
        needed > free
    }

    /// Refuses an incoming offer that does not fit (P5): its files end here with `no space`, and the sender hears the same reason.
    fn refuse_for_space(self: &Arc<Self>, from: DeviceId, key: Key) {
        let Key::In(_, offer) = key else { return };
        info!(%from, offer, "an offer is larger than the free space here, refused");
        self.end_incoming(from, offer, None, REASON_NO_SPACE, true);
        let this = self.clone();
        tokio::spawn(async move {
            let reply = ShareReply { id: offer, accepted: false, reason: Some(REASON_NO_SPACE.to_string()) };
            let _ = this.send_to(&from, Msg::ShareReply(reply)).await;
        });
    }

    /// See `Engine::short_of_space`.
    pub(crate) fn short_of_space(&self, targets: &[DeviceId], files: &[OutgoingFile]) -> Vec<DeviceId> {
        // A folder counts for the files in it (P4).
        let opened: Vec<OutgoingFile> = match self.folders_on().then(|| crate::folders::open_up(files.to_vec())) {
            Some(Ok((opened, _))) => opened.into_iter().map(|(file, _)| file).collect(),
            _ => files.to_vec(),
        };
        let total: u64 = opened
            .iter()
            .map(|file| {
                if file.size > 0 {
                    file.size
                } else {
                    self.files.open_read(&file.source).and_then(|f| f.metadata()).map(|m| m.len()).unwrap_or(0)
                }
            })
            .sum();
        self.devices()
            .into_iter()
            .filter(|device| targets.contains(&device.id) && device.status.free_storage.is_some_and(|free| total > free))
            .map(|device| device.id)
            .collect()
    }

    pub(crate) fn peer_has_cap(&self, id: &DeviceId, cap: &str) -> bool {
        self.peers.lock().unwrap().get(id).and_then(|peer| peer.hello.as_ref()).is_some_and(|hello| hello.caps.iter().any(|c| c == cap))
    }

    async fn receive_all(self: Arc<Self>, peer: DeviceId, key: Key, run: Arc<Run>) {
        let Some((offer, done)) = self.journal.read(key, |record| {
            // Already here, or ended without coming (a resume that found it changed at the sender): not again.
            let done: Vec<bool> = record.peers[0].items.iter().map(|item| item.state.is_final()).collect();
            (record.share_offer(), done)
        }) else {
            return;
        };
        let clipboard_on = self.settings.read().unwrap().for_device(&peer).clipboard;
        let for_clipboard = kept_for_clipboard(&offer, clipboard_on);
        let has_folders = !offer.folders.is_empty() || offer.items.iter().any(|item| !item.path.is_empty());
        // Where each top folder waits, worked out once for the offer and not again for each of its files.
        let tops = if has_folders {
            let this = self.clone();
            tokio::task::spawn_blocking(move || this.begin_folders(peer, offer.id)).await.unwrap_or_default()
        } else {
            Default::default()
        };
        let tops = Arc::new(tops);
        let for_drag = self.kept_for_drag(&offer);
        let slots = Arc::new(Semaphore::new(CONCURRENT_FILES));
        let mut tasks = tokio::task::JoinSet::new();
        for (index, item) in offer.items.iter().enumerate() {
            if done.get(index).copied().unwrap_or(false) {
                continue;
            }
            let Ok(permit) = slots.clone().acquire_owned().await else { break };
            let this = self.clone();
            let item = item.clone();
            let offer_id = offer.id;
            let cancel = run.cancel.clone();
            let tops = tops.clone();
            tasks.spawn(async move {
                let _permit = permit;
                this.receive_item(peer, offer_id, index as u32, item, for_clipboard, for_drag, cancel, tops).await;
            });
        }
        while tasks.join_next().await.is_some() {}
        if has_folders {
            let this = self.clone();
            let _ = tokio::task::spawn_blocking(move || this.hand_over_folders(peer, offer.id)).await;
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn receive_item(
        self: Arc<Self>,
        peer: DeviceId,
        offer: u64,
        index: u32,
        item: ShareItem,
        for_clipboard: bool,
        for_drag: bool,
        cancel: CancellationToken,
        tops: Arc<std::collections::BTreeMap<String, String>>,
    ) {
        let key = Key::In(peer, offer);
        let temp = self.partial_path(peer, offer, index);
        self.journal.touch(key, |record| {
            if let Some(progress) = record.item_mut(&peer, index)
                && !progress.state.is_final() {
                    progress.state = ItemState::Running;
                }
        });
        let attempt = async {
        let mut attempts = 0u32;
        let outcome: std::result::Result<(), &'static str> = loop {
            let Some(session) = self.wait_for_session(peer, Duration::from_secs(600)).await else {
                info!(%peer, offer, index, "the other device did not come back");
                break Err(REASON_CONNECTION_LOST);
            };
            match self.pull_item(&session, offer, index, &item, &temp).await {
                Ok(()) => break Ok(()),
                Err(PullError::Fatal(reason, detail)) => {
                    info!(%peer, offer, index, reason, "transfer failed: {detail}");
                    break Err(reason);
                }
                Err(PullError::Retry(reason, detail)) => {
                    attempts += 1;
                    debug!(%peer, offer, index, attempts, "transfer interrupted: {detail}");
                    if attempts >= MAX_ATTEMPTS {
                        info!(%peer, offer, index, reason, "transfer failed after {attempts} tries: {detail}");
                        break Err(reason);
                    }
                    tokio::time::sleep(Duration::from_millis(400 * attempts as u64)).await;
                }
            }
        };
        outcome
        };
        // Stopped by the person: the file in the making goes with it. The engine stops: it stays, for a resume after the start (P2).
        let outcome = tokio::select! {
            biased;
            _ = self.cancel.cancelled() => None,
            _ = cancel.cancelled() => Some(Err(REASON_CANCELLED)),
            outcome = attempt => Some(outcome),
        };
        let Some(outcome) = outcome.filter(|outcome| outcome.is_ok() || !self.cancel.is_cancelled()) else {
            let done = std::fs::metadata(&temp).map(|m| m.len()).unwrap_or(0);
            self.journal.change(key, |record| {
                if let Some(progress) = record.item_mut(&peer, index)
                    && !progress.state.is_final() {
                        progress.state = ItemState::Interrupted;
                        progress.done = done;
                    }
            });
            info!(%peer, offer, name = %item.name, done, "incoming file stopped halfway: the engine stops");
            return;
        };

        let done = match outcome {
            // A file of a folder waits with the rest of its folder; its `Finished` comes when the folder goes to its place (P4).
            Ok(()) if !item.path.is_empty() => {
                let this = self.clone();
                let (path, name, from) = (item.path.clone(), item.name.clone(), temp.clone());
                let staged = tokio::task::spawn_blocking(move || this.stage_folder_file(peer, offer, &tops, &path, &name, &from)).await;
                match staged {
                    Ok(Ok(location)) => {
                        self.journal.file_ended(key, |record| {
                            if let Some(progress) = record.item_mut(&peer, index) {
                                progress.state = ItemState::Done;
                                progress.done = item.size;
                                progress.error = None;
                                progress.location = Some(location);
                            }
                        });
                        info!(%peer, offer, name = %item.name, "incoming file of a folder finished");
                        return;
                    }
                    other => {
                        info!(%peer, offer, index, "could not keep a file of a folder: {other:?}");
                        let _ = std::fs::remove_file(&temp);
                        failed(peer, offer, index, &item, REASON_NOT_SAVED)
                    }
                }
            }
            Ok(()) => {
                let files = self.files.clone();
                let name = item.name.clone();
                let mime = item.mime.clone();
                let path = temp.clone();
                let clipboard_dir = self.clipboard_dir(peer, offer);
                let drag_root = self.store.dir().join(DRAG_DIR);
                let drag_dir = drag_root.join(format!("{peer}-{offer:016x}"));
                let stored = tokio::task::spawn_blocking(move || {
                    if for_clipboard {
                        keep_for_clipboard(&path, &clipboard_dir, &name)
                    } else if for_drag {
                        sweep_dir(&drag_root, DRAG_KEPT);
                        keep_for_drag(&path, &drag_dir, &name)
                    } else {
                        files.store_download(&path, &name, &mime)
                    }
                })
                .await;
                match stored {
                    Ok(Ok(location)) => TransferDone {
                        offer,
                        index,
                        peer,
                        incoming: true,
                        name: item.name.clone(),
                        size: item.size,
                        location: Some(location),
                        error: None,
                    },
                    Ok(Err(e)) => {
                        info!(%peer, offer, index, "could not save the file: {e}");
                        failed(peer, offer, index, &item, REASON_NOT_SAVED)
                    }
                    Err(e) => {
                        info!(%peer, offer, index, "could not save the file: {e}");
                        failed(peer, offer, index, &item, REASON_NOT_SAVED)
                    }
                }
            }
            Err(reason) => {
                let _ = std::fs::remove_file(&temp);
                failed(peer, offer, index, &item, reason)
            }
        };
        self.journal.file_ended(key, |record| {
            if let Some(progress) = record.item_mut(&peer, index) {
                progress.state = match done.error.as_deref() {
                    None => ItemState::Done,
                    Some(REASON_CANCELLED) => ItemState::Cancelled,
                    Some(_) => ItemState::Failed,
                };
                if progress.state == ItemState::Done {
                    progress.done = done.size;
                }
                progress.error = done.error.clone();
                progress.location = done.location.clone();
            }
        });
        info!(%peer, offer, name = %done.name, error = ?done.error, "incoming file finished");
        self.emit(Event::Finished(done));
    }

    /// Lets offers go that waited, stopped halfway or ended long enough ago (see `journal`), and says so for each file that ended
    /// now. A receiver that lets an offer go that waited for a yes tells the sender, so it ends there too (R-B14, R-B27).
    pub(crate) fn expire_transfers(self: &Arc<Self>) {
        self.expire_transfers_at(now_ms());
    }

    pub(crate) fn expire_transfers_at(self: &Arc<Self>, now: u64) {
        for lapse in self.journal.expire(now) {
            let (peer, offer) = match lapse.key {
                Key::In(sender, offer) => (sender, offer),
                Key::Out(offer) => (lapse.peer, offer),
            };
            for (index, item) in lapse.items {
                if lapse.incoming {
                    let _ = std::fs::remove_file(self.partial_path(peer, offer, index));
                }
                self.emit(Event::Finished(TransferDone {
                    offer,
                    index,
                    peer,
                    incoming: lapse.incoming,
                    name: item.name,
                    size: item.size,
                    location: None,
                    error: ItemState::Expired.reason().map(str::to_string),
                }));
            }
            if lapse.incoming {
                self.hand_over_folders_later(peer, offer);
            }
            if lapse.tell_sender {
                let this = self.clone();
                tokio::spawn(async move {
                    let reply = ShareReply { id: offer, accepted: false, reason: ItemState::Expired.reason().map(str::to_string) };
                    let _ = this.send_to(&peer, Msg::ShareReply(reply)).await;
                });
            }
        }
    }

    async fn wait_for_session(&self, peer: DeviceId, timeout: Duration) -> Option<Arc<Session>> {
        let deadline = Instant::now() + timeout;
        loop {
            let notified = self.sessions_changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if let Some(session) = self.session_of(&peer)
                && session.conn.close_reason().is_none() {
                    return Some(session);
                }
            self.circle.read().unwrap().member(&peer)?;
            let remaining = deadline.checked_duration_since(Instant::now())?;
            tokio::select! {
                _ = notified => {}
                _ = tokio::time::sleep(remaining.min(Duration::from_secs(5))) => {}
                _ = self.cancel.cancelled() => return None,
            }
        }
    }

    /// Where a picture that came for the clipboard waits until the app has put it there. Not Downloads: it is a copy, not a file that
    /// came in, and a folder of its own per offer keeps the name it had without two of them meeting.
    /// Files that were dragged over from the computer that shares its pointer are put down by the person at that moment, wherever they
    /// let go, so on a Mac they are not stored with the downloads: the drop copies them from here, and a copy would stay behind in
    /// Downloads for good (R-D9). Other systems land them from the downloads for now.
    fn kept_for_drag(&self, offer: &ShareOffer) -> bool {
        offer.origin == ShareOrigin::Drag && self.cfg.platform == Platform::MacOs
    }

    fn clipboard_dir(&self, peer: DeviceId, offer: u64) -> PathBuf {
        self.store.dir().join(CLIPBOARD_DIR).join(format!("{peer}-{offer:016x}"))
    }

    fn partial_path(&self, peer: DeviceId, offer: u64, index: u32) -> PathBuf {
        let dir = self.store.dir().join(PARTIAL_DIR);
        let _ = std::fs::create_dir_all(&dir);
        dir.join(partial_name(&peer, offer, index))
    }

    async fn pull_item(
        &self,
        session: &Session,
        offer: u64,
        index: u32,
        item: &ShareItem,
        temp: &Path,
    ) -> std::result::Result<(), PullError> {
        let retry = |e: &dyn std::fmt::Display| PullError::Retry(REASON_CONNECTION_LOST, e.to_string());
        let not_saved = |e: &dyn std::fmt::Display| PullError::Fatal(REASON_NOT_SAVED, e.to_string());

        let (mut send, mut recv) = session.conn.open_bi().await.map_err(|e| retry(&e))?;
        send.write_all(&[STREAM_FILE]).await.map_err(|e| retry(&e))?;

        let existing = std::fs::metadata(temp).map(|m| m.len()).unwrap_or(0);
        let mut offset = if item.size > 0 && existing > item.size { 0 } else { existing };
        proto::send(&mut send, &FileRequest { offer, index, offset }).await.map_err(|e| retry(&e))?;

        let response: FileResponse =
            proto::recv(&mut recv, MAX_SMALL_FRAME).await.map_err(|e| retry(&e))?;
        if !response.ok {
            let error = response.error.unwrap_or_else(|| "the other device refused".into());
            // A code the apps translate; the sentence stays on the wire for older receivers.
            return Err(PullError::Fatal(reason_from_sender(&error), error));
        }
        let size = response.size;
        if offset > size {
            offset = 0;
        }

        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(temp)
            .await
            .map_err(|e| not_saved(&format!("could not create the file: {e}")))?;
        if offset == 0 {
            file.set_len(0).await.map_err(|e| not_saved(&e))?;
        }

        let mut hasher = blake3::Hasher::new();
        let mut buf = vec![0u8; CHUNK];
        if offset > 0 {
            file.seek(SeekFrom::Start(0)).await.map_err(|e| not_saved(&e))?;
            let mut remaining = offset;
            while remaining > 0 {
                let want = remaining.min(buf.len() as u64) as usize;
                let n = file.read(&mut buf[..want]).await.map_err(|e| not_saved(&e))?;
                if n == 0 {
                    return Err(not_saved(&"the partial file is shorter than expected"));
                }
                hasher.update(&buf[..n]);
                remaining -= n as u64;
            }
        }
        file.seek(SeekFrom::Start(offset)).await.map_err(|e| not_saved(&e))?;

        let mut done = offset;
        let mut last_emit = Instant::now();
        self.progress(session.peer, offer, index, true, &item.name, done, size);
        while done < size {
            let want = (size - done).min(buf.len() as u64) as usize;
            let n = match recv.read(&mut buf[..want]).await.map_err(|e| retry(&e))? {
                Some(n) => n,
                None => return Err(retry(&"the stream ended early")),
            };
            file.write_all(&buf[..n]).await.map_err(|e| not_saved(&format!("could not write: {e}")))?;
            hasher.update(&buf[..n]);
            done += n as u64;
            if last_emit.elapsed() >= PROGRESS_EVERY {
                last_emit = Instant::now();
                self.progress(session.peer, offer, index, true, &item.name, done, size);
            }
        }

        let trailer: FileTrailer = proto::recv(&mut recv, MAX_SMALL_FRAME).await.map_err(|e| retry(&e))?;
        file.flush().await.map_err(|e| not_saved(&e))?;
        file.sync_all().await.map_err(|e| not_saved(&e))?;
        drop(file);

        let matches = *hasher.finalize().as_bytes() == trailer.blake3;
        let _ = proto::send(&mut send, &FileAck { ok: matches }).await;
        let _ = send.finish();
        if !matches {
            // Start over from nothing: a partial that fails its hash cannot be trusted.
            let _ = std::fs::remove_file(temp);
            return Err(PullError::Retry(REASON_CHECKSUM, "checksum did not match".into()));
        }
        self.progress(session.peer, offer, index, true, &item.name, size, size);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn progress(&self, peer: DeviceId, offer: u64, index: u32, incoming: bool, name: &str, done: u64, total: u64) {
        // In memory only, for whoever asks how far it is; a restart takes the length of the partial file instead.
        let key = if incoming { Key::In(peer, offer) } else { Key::Out(offer) };
        self.journal.touch(key, |record| {
            if let Some(progress) = record.item_mut(&peer, index) {
                progress.done = done;
            }
        });
        self.emit(Event::Progress(TransferProgress {
            offer,
            index,
            peer,
            incoming,
            name: name.to_string(),
            done,
            total,
        }));
    }

    pub(crate) async fn serve_file(
        self: Arc<Self>,
        peer: DeviceId,
        mut send: SendStream,
        mut recv: RecvStream,
    ) -> Result<()> {
        let request: FileRequest = proto::recv(&mut recv, MAX_SMALL_FRAME).await?;
        let key = Key::Out(request.offer);
        let found = self
            .journal
            .read(key, |record| {
                // A receiver in the queue that pulls had the offer after all (it went back in the queue when the connection dropped).
                let receiver = record.peer(&peer).filter(|p| p.pending())?;
                // Found gone or changed before it went out (P3) or on a resume (P2): it ended for this device, and serving what is
                // there now would hand over something that was never sent.
                let ended = receiver
                    .items
                    .get(request.index as usize)
                    .filter(|p| p.state == ItemState::Failed && matches!(p.error.as_deref(), Some(REASON_CHANGED | REASON_GONE)));
                if let Some(ended) = ended {
                    return Some(Err(refusal_for(ended.error.as_deref())));
                }
                record.items.get(request.index as usize).cloned().map(Ok)
            })
            .flatten();
        if let Some(Err(refusal)) = &found {
            info!(%peer, offer = request.offer, index = request.index, "a pull of a file that ended for that device, refused");
            proto::send(&mut send, &FileResponse { ok: false, error: Some(refusal.clone()), size: 0 }).await?;
            let _ = send.finish();
            return Ok(());
        }
        let Some(Ok(item)) = found else {
            let why = self.journal.read(key, |record| record.peer(&peer).map(|p| p.stage));
            info!(%peer, offer = request.offer, index = request.index, ?why, "a pull of an offer that is not open for that device, refused");
            let reply = FileResponse { ok: false, error: Some(NO_LONGER_AVAILABLE.into()), size: 0 };
            proto::send(&mut send, &reply).await?;
            let _ = send.finish();
            return Ok(());
        };
        let cancel = self.journal.run(key).map(|run| run.peer_token(&peer));

        let opened = match self.files.open_read(&item.source) {
            Ok(file) => file,
            Err(e) => {
                info!(%peer, offer = request.offer, index = request.index, "could not open the file: {e}");
                self.served(key, peer, request.index, ItemState::Failed, Some(REASON_GONE.to_string()));
                let reply = FileResponse { ok: false, error: Some(format!("{CANNOT_OPEN}: {e}")), size: 0 };
                proto::send(&mut send, &reply).await?;
                let _ = send.finish();
                return Ok(());
            }
        };
        let size = opened.metadata()?.len();
        if request.offset > size {
            let reply = FileResponse { ok: false, error: Some(PAST_THE_END.into()), size };
            proto::send(&mut send, &reply).await?;
            let _ = send.finish();
            return Ok(());
        }
        // The first pull of a receiver is its yes; that is a change worth writing. Serving itself is only in memory: a restart makes
        // it `Interrupted` anyway.
        let first = self
            .journal
            .touch(key, |record| {
                // Stopped since it was looked up: stays stopped, and the token below ends the serving at once.
                let receiver = record.peer_mut(&peer).filter(|p| p.pending())?;
                let first = matches!(receiver.stage, Stage::Offered | Stage::Queued);
                receiver.stage = Stage::Accepted;
                let progress = receiver.items.get_mut(request.index as usize)?;
                progress.state = ItemState::Running;
                progress.error = None;
                Some(first)
            })
            .flatten();
        if first == Some(true) {
            self.journal.change(key, |_| ());
        }

        let outcome = self.stream_file(peer, &request, &item.name, opened, size, cancel.clone(), &mut send, &mut recv).await;
        let (state, error) = match &outcome {
            Ok(None) => (ItemState::Done, None),
            Ok(Some(error)) => (ItemState::Failed, Some(error.clone())),
            Err(_) if cancel.as_ref().is_some_and(|c| c.is_cancelled()) => (ItemState::Cancelled, None),
            // The connection broke or the file changed: the receiver tries again, from where it got.
            Err(_) => (ItemState::Interrupted, None),
        };
        self.served(key, peer, request.index, state, error);
        outcome.map(|_| ())
    }

    /// Writes how serving one file to one receiver ended, unless that receiver was closed meanwhile (stopped, declined), which says
    /// more than how the last piece went.
    fn served(&self, key: Key, peer: DeviceId, index: u32, state: ItemState, error: Option<String>) {
        self.journal.file_ended(key, |record| {
            if let Some(progress) = record.item_mut(&peer, index)
                && !progress.state.is_final() {
                    progress.state = state;
                    progress.error = error.or_else(|| state.reason().map(str::to_string));
                }
        });
    }

    /// Sends one file, from where the receiver asked. Ok with the error when the receiver rejected the checksum.
    #[allow(clippy::too_many_arguments)]
    async fn stream_file(
        &self,
        peer: DeviceId,
        request: &FileRequest,
        name: &str,
        opened: std::fs::File,
        size: u64,
        cancel: Option<CancellationToken>,
        send: &mut SendStream,
        recv: &mut RecvStream,
    ) -> Result<Option<String>> {
        proto::send(send, &FileResponse { ok: true, error: None, size }).await?;

        // Read by position, never through the offset of the descriptor: Android hands out duplicates of one descriptor, which share
        // that offset, so two receivers of one file would move each other's reads (R-B6).
        let file = Arc::new(opened);
        let mut hasher = blake3::Hasher::new();
        let mut buf = vec![0u8; CHUNK];

        // Read the part the receiver already has, without sending it, so the final
        // hash still covers the whole file.
        let mut skipped = 0u64;
        while skipped < request.offset {
            let want = (request.offset - skipped).min(buf.len() as u64) as usize;
            let n;
            (buf, n) = read_chunk(&file, buf, skipped, want).await?;
            if n == 0 {
                return Err(Error::transfer("file is shorter than the resume point"));
            }
            hasher.update(&buf[..n]);
            skipped += n as u64;
        }

        let mut done = request.offset;
        let mut last_emit = Instant::now();
        self.progress(peer, request.offer, request.index, false, name, done, size);
        while done < size {
            let want = (size - done).min(buf.len() as u64) as usize;
            if cancel.as_ref().is_some_and(|c| c.is_cancelled()) {
                self.emit(Event::Finished(TransferDone {
                    offer: request.offer,
                    index: request.index,
                    peer,
                    incoming: false,
                    name: name.to_string(),
                    size,
                    location: None,
                    error: Some(REASON_CANCELLED.into()),
                }));
                return Err(Error::transfer("cancelled"));
            }
            let n;
            (buf, n) = read_chunk(&file, buf, done, want).await?;
            if n == 0 {
                return Err(Error::transfer("file changed while sending"));
            }
            hasher.update(&buf[..n]);
            send.write_all(&buf[..n]).await.map_err(Error::transfer)?;
            done += n as u64;
            if last_emit.elapsed() >= PROGRESS_EVERY {
                last_emit = Instant::now();
                self.progress(peer, request.offer, request.index, false, name, done, size);
            }
        }

        proto::send(&mut *send, &FileTrailer { blake3: *hasher.finalize().as_bytes() }).await?;
        // Every byte and the trailer are out. A receiver that closes the connection right after its last file can take the
        // acknowledgement down with it: that is not a failed send, and saying nothing left the file at 100% for good. A receiver that
        // really failed pulls again, and says so then.
        let ack: Option<FileAck> = proto::recv(&mut *recv, MAX_SMALL_FRAME).await.ok();
        let _ = send.finish();
        let rejected = ack.is_some_and(|a| !a.ok);
        let error = rejected.then(|| REASON_CHECKSUM.to_string());
        if !rejected {
            self.progress(peer, request.offer, request.index, false, name, size, size);
        }
        self.emit(Event::Finished(TransferDone {
            offer: request.offer,
            index: request.index,
            peer,
            incoming: false,
            name: name.to_string(),
            size,
            location: None,
            error: error.clone(),
        }));
        Ok(error)
    }

    /// Clears what nothing will come back for. Run at the start, before anything is received.
    pub(crate) fn clean_partials(&self) {
        // A partial file that no transfer in the journal points at can never be finished (it is from before the journal, or from a
        // crash between the two): it goes now instead of after days. The others go when their transfer does (R-B27).
        let in_use = self.journal.partials_in_use();
        if let Ok(entries) = std::fs::read_dir(self.store.dir().join(PARTIAL_DIR)) {
            for entry in entries.flatten() {
                if !in_use.contains(entry.file_name().to_string_lossy().as_ref()) {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
        // Pictures for the clipboard are removed by the app once they are on it; this catches what a crash or a quit left behind.
        sweep_dir(&self.store.dir().join(CLIPBOARD_DIR), CLIPBOARD_KEPT);
        sweep_dir(&self.store.dir().join(DRAG_DIR), DRAG_KEPT);
        let outgoing = self.store.dir().join("outgoing");
        if let Ok(entries) = std::fs::read_dir(outgoing) {
            let old = std::time::SystemTime::now() - Duration::from_secs(24 * 3600);
            let in_use = self.journal.sources_in_use();
            for entry in entries.flatten() {
                if in_use.contains(entry.path().to_string_lossy().as_ref()) {
                    continue;
                }
                if let Ok(modified) = entry.metadata().and_then(|m| m.modified())
                    && modified < old {
                        let _ = std::fs::remove_file(entry.path());
                    }
            }
        }
    }
}

/// Reads up to `want` bytes at `offset` on a blocking thread, handing the buffer back with the count. Zero means the end.
async fn read_chunk(file: &Arc<std::fs::File>, mut buf: Vec<u8>, offset: u64, want: usize) -> Result<(Vec<u8>, usize)> {
    let file = file.clone();
    tokio::task::spawn_blocking(move || loop {
        match read_at(&file, &mut buf[..want], offset) {
            Ok(n) => return Ok((buf, n)),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    })
    .await
    .map_err(|e| Error::transfer(e.to_string()))?
}

#[cfg(unix)]
fn read_at(file: &std::fs::File, buf: &mut [u8], offset: u64) -> std::io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buf, offset)
}

/// `seek_read` moves the offset of the handle as well, which is harmless here: every read says where it starts.
#[cfg(windows)]
fn read_at(file: &std::fs::File, buf: &mut [u8], offset: u64) -> std::io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(file, buf, offset)
}

/// The folder in the data folder for pictures on their way to the clipboard.
pub const CLIPBOARD_DIR: &str = "clipboard";
/// As large as a clipboard offer that the apps take without asking.
pub const CLIPBOARD_LIMIT: u64 = 50 * 1024 * 1024;
/// How long such a picture may stay at most. Android needs the file for as long as its clipboard points at it, and clears its
/// clipboard after an hour.
const CLIPBOARD_KEPT: Duration = Duration::from_secs(3600);

/// The folder in the data folder for files that were dragged over, until they are put down.
pub const DRAG_DIR: &str = "drag";
/// How long such a file may stay at most. A drop that is never made leaves it; a day is far more than a drag takes.
const DRAG_KEPT: Duration = Duration::from_secs(24 * 3600);

/// Removes what in `dir` was last touched longer than `kept` ago.
fn sweep_dir(dir: &Path, kept: Duration) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let old = std::time::SystemTime::now() - kept;
    for entry in entries.flatten() {
        if entry.metadata().and_then(|m| m.modified()).is_ok_and(|modified| modified < old) {
            let _ = std::fs::remove_dir_all(entry.path()).or_else(|_| std::fs::remove_file(entry.path()));
        }
    }
}

/// A picture that was copied (or a screenshot) on a device that shares the clipboard with this one. It goes to the clipboard here
/// and nowhere else, so it is not stored with the downloads, where it would pile up, and where the screenshot watcher of a phone
/// would take a screenshot that came in for a new one and send it back. Files that were copied do go to the downloads: pasted,
/// they have to be somewhere.
pub(crate) fn kept_for_clipboard(offer: &ShareOffer, clipboard_on: bool) -> bool {
    clipboard_on
        && offer.origin == ShareOrigin::Clipboard
        && offer.items.len() == 1
        && offer.items[0].path.is_empty()
        && offer.items[0].size <= CLIPBOARD_LIMIT
        && is_picture(&offer.items[0])
}

fn is_picture(item: &ShareItem) -> bool {
    if item.mime.starts_with("image/") {
        return true;
    }
    let ext = Path::new(&item.name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "heif" | "tif" | "tiff" | "bmp")
}

/// Moves the finished picture into its own folder under the clipboard folder, under the name it came with.
fn keep_for_clipboard(temp: &Path, dir: &Path, name: &str) -> std::io::Result<String> {
    std::fs::create_dir_all(dir)?;
    let target = dir.join(safe_name(name));
    std::fs::rename(temp, &target)?;
    Ok(target.to_string_lossy().into_owned())
}

/// Moves a finished file that was dragged over into the folder of its offer, under a name that is free there (two files of one drag
/// may have the same name).
fn keep_for_drag(temp: &Path, dir: &Path, name: &str) -> std::io::Result<String> {
    std::fs::create_dir_all(dir)?;
    let safe = safe_name(name);
    let path = Path::new(&safe);
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut target = dir.join(&safe);
    for n in 2..1000 {
        // The name is taken by creating it: files of one offer arrive side by side, and two with one name must not both find it free.
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&target) {
            Ok(_) => break,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
        target = dir.join(match path.extension() {
            Some(ext) => format!("{stem} {n}.{}", ext.to_string_lossy()),
            None => format!("{stem} {n}"),
        });
    }
    std::fs::rename(temp, &target)?;
    Ok(target.to_string_lossy().into_owned())
}

/// A name that stays inside its folder.
fn safe_name(name: &str) -> String {
    let cleaned: String =
        name.chars().map(|c| if matches!(c, '/' | '\\' | ':') || c.is_control() { '_' } else { c }).collect::<String>();
    let cleaned = cleaned.trim().trim_start_matches('.');
    if cleaned.is_empty() { "picture.png".to_string() } else { cleaned.chars().take(160).collect() }
}

/// The files of an incoming offer that have not ended, with where they are in the offer.
fn unfinished(record: &TransferRecord) -> Vec<(u32, RecordItem)> {
    let Some(sender) = record.peers.first() else { return Vec::new() };
    sender
        .items
        .iter()
        .zip(&record.items)
        .enumerate()
        .filter(|(_, (progress, _))| !progress.state.is_final())
        .map(|(index, (_, item))| (index as u32, item.clone()))
        .collect()
}

fn failed(peer: DeviceId, offer: u64, index: u32, item: &ShareItem, reason: &str) -> TransferDone {
    TransferDone {
        offer,
        index,
        peer,
        incoming: true,
        name: item.name.clone(),
        size: item.size,
        location: None,
        error: Some(reason.to_string()),
    }
}

#[cfg(test)]
mod clipboard_tests {
    use super::*;

    fn offer(origin: ShareOrigin, items: &[(&str, &str, u64)]) -> ShareOffer {
        ShareOffer {
            id: 1,
            origin,
            items: items
                .iter()
                .map(|(name, mime, size)| ShareItem { name: name.to_string(), size: *size, mime: mime.to_string(), ..ShareItem::default() })
                .collect(),
            folders: vec![],
            requested_by: None,
        }
    }

    #[test]
    fn only_one_copied_picture_skips_the_downloads() {
        assert!(kept_for_clipboard(&offer(ShareOrigin::Clipboard, &[("Screenshot.png", "image/png", 10)]), true));
        assert!(kept_for_clipboard(&offer(ShareOrigin::Clipboard, &[("Shot.JPG", "", 10)]), true));
        // The clipboard is off for that device: the app asks about it like other files, so it has to be where files go.
        assert!(!kept_for_clipboard(&offer(ShareOrigin::Clipboard, &[("Screenshot.png", "image/png", 10)]), false));
        assert!(!kept_for_clipboard(&offer(ShareOrigin::Screenshot, &[("Screenshot.png", "image/png", 10)]), true));
        assert!(!kept_for_clipboard(&offer(ShareOrigin::Clipboard, &[("notes.txt", "text/plain", 10)]), true));
        assert!(!kept_for_clipboard(&offer(ShareOrigin::Clipboard, &[("a.png", "image/png", 10), ("b.png", "image/png", 10)]), true));
        assert!(!kept_for_clipboard(&offer(ShareOrigin::Clipboard, &[("huge.png", "image/png", CLIPBOARD_LIMIT + 1)]), true));
    }

    #[test]
    fn a_name_cannot_leave_its_folder() {
        assert_eq!(safe_name("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(safe_name(".hidden.png"), "hidden.png");
        assert_eq!(safe_name("  "), "picture.png");
        assert_eq!(safe_name("Screenshot 10.00.png"), "Screenshot 10.00.png");
    }
}

#[cfg(test)]
mod reason_tests {
    use super::*;

    /// R-V13: what a sender refuses with on the wire becomes a code here, also the sentences of older senders.
    #[test]
    fn the_words_of_a_sender_become_a_code() {
        assert_eq!(reason_from_sender(NO_LONGER_AVAILABLE), REASON_GONE);
        assert_eq!(reason_from_sender("could not open the file: Permission denied (os error 13)"), REASON_GONE);
        assert_eq!(reason_from_sender(PAST_THE_END), REASON_CHANGED);
        assert_eq!(reason_from_sender(&refusal_for(Some(REASON_CHANGED))), REASON_CHANGED);
        assert_eq!(reason_from_sender(&refusal_for(Some(REASON_GONE))), REASON_GONE);
        assert_eq!(reason_from_sender(REASON_NO_SPACE), REASON_NO_SPACE);
        assert_eq!(reason_from_sender("something a future version says"), REASON_FAILED);
        assert_eq!(reason_from_sender("the other device refused"), REASON_FAILED);
    }
}
