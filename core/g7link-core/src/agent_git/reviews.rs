// SPDX-License-Identifier: MPL-2.0
//! The reviews a phone reads before it may commit: kept per phone, used once.

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

use g7link_protocol::{
    DeviceId, Envelope, ErrorCode,
    messages::{AgentGitReview, AgentGitReviewFile, git, is_review_token},
};

use super::{
    AgentGitReviewed, AgentGitReviewedFile,
    serve::{Answer, malformed, plain},
};
use crate::node::Shared;

/// How long the PC keeps a phone's review.
const REVIEW_LIFE: Duration = Duration::from_millis(git::REVIEW_LIFE_MS);

/// A fresh id: 16 lowercase hex digits.
pub(super) fn fresh_id() -> String {
    format!("{:016x}", rand::random::<u64>())
}

/// One file of a phone's review.
pub(super) struct ReviewFile {
    pub(super) path: String,
    readable: bool,
    /// The last part of its patch was written to the phone.
    served: bool,
}

/// A review a phone made: the token it was given, the host's id, its files.
pub(super) struct Review {
    token: String,
    thread: String,
    pub(super) host: String,
    pub(super) files: Vec<ReviewFile>,
    made: Instant,
}

impl Review {
    fn fresh(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.made) < REVIEW_LIFE
    }
}

/// PC: the reviews phones made, at most [`git::MAX_REVIEWS`] each, for
/// [`git::REVIEW_LIFE_MS`]. Kept across a reconnect; gone when the phone is
/// unpaired or its `agents` toggle goes off.
#[derive(Default)]
pub(crate) struct Reviews {
    by_phone: Mutex<HashMap<DeviceId, Vec<Review>>>,
}

/// Never prints a path.
impl std::fmt::Debug for Reviews {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reviews").field("phones", &self.lock().len()).finish()
    }
}

fn no_review() -> Envelope {
    Envelope::error(ErrorCode::NotFound, "no such review: read the files again")
}

fn not_all_read() -> Envelope {
    Envelope::error(ErrorCode::Denied, "every file of the review must be read whole on this phone first")
}

impl Reviews {
    fn lock(&self) -> MutexGuard<'_, HashMap<DeviceId, Vec<Review>>> {
        self.by_phone.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Keeps `review` for `peer`, its oldest going past the cap.
    fn keep(&self, peer: DeviceId, review: Review) {
        let now = Instant::now();
        let mut all = self.lock();
        let reviews = all.entry(peer).or_default();
        reviews.retain(|r| r.fresh(now));
        if reviews.len() >= git::MAX_REVIEWS {
            reviews.remove(0);
        }
        reviews.push(review);
    }

    /// Whether `peer` may read `path` for its review `token` of `thread`.
    pub(super) fn check_patch(
        &self,
        peer: &DeviceId,
        token: &str,
        thread: &str,
        path: &str,
    ) -> Option<Envelope> {
        let now = Instant::now();
        let all = self.lock();
        let Some(review) = all
            .get(peer)
            .and_then(|r| r.iter().find(|r| r.token == token && r.thread == thread && r.fresh(now)))
        else {
            return Some(no_review());
        };
        (!review.files.iter().any(|f| f.path == path))
            .then(|| Envelope::error(ErrorCode::BadMessage, "that file isn't in the review"))
    }

    /// `path` of `peer`'s review `token` was written to it whole.
    pub(super) fn served(&self, peer: &DeviceId, token: &str, path: &str) {
        let mut all = self.lock();
        if let Some(file) = all
            .get_mut(peer)
            .and_then(|r| r.iter_mut().find(|r| r.token == token))
            .and_then(|r| r.files.iter_mut().find(|f| f.path == path))
        {
            file.served = true;
        }
    }

    /// Takes `peer`'s review `token` of `thread` for a commit: only when
    /// every file of it can be read and was given to the phone whole.
    pub(super) fn take(
        &self,
        peer: &DeviceId,
        token: &str,
        thread: &str,
    ) -> std::result::Result<Review, Envelope> {
        let now = Instant::now();
        let mut all = self.lock();
        let reviews = all.get_mut(peer).ok_or_else(no_review)?;
        reviews.retain(|r| r.fresh(now));
        let at = reviews.iter().position(|r| r.token == token && r.thread == thread).ok_or_else(no_review)?;
        if !reviews[at].files.iter().all(|f| f.readable && f.served) {
            return Err(not_all_read());
        }
        Ok(reviews.remove(at))
    }

    /// A review whose commit the host refused before it ran: it may be used again.
    pub(super) fn put_back(&self, peer: DeviceId, review: Review) {
        if review.fresh(Instant::now()) {
            self.keep(peer, review);
        }
    }

    /// Forgets `peer`'s reviews.
    pub(crate) fn forget(&self, peer: &DeviceId) {
        self.lock().remove(peer);
    }

    /// Test hook: makes every review `by` older.
    pub(super) fn age(&self, by: Duration) {
        for review in self.lock().values_mut().flatten() {
            review.made = review.made.checked_sub(by).unwrap_or(review.made);
        }
    }
}

/// Whether a reviewed file can be read whole on a phone, and why not. An
/// untracked folder never can: a phone sees only the names inside it, never
/// their bytes, so it's committed on the PC.
fn readable(file: &AgentGitReviewedFile) -> Option<&'static str> {
    if file.folder {
        Some(git::unreadable::FOLDER)
    } else if file.bytes > git::MAX_PATCH_BYTES as u64 {
        Some(git::unreadable::LARGE)
    } else {
        None
    }
}

/// PC: the review the host pinned, kept for `peer` under a token of the
/// core's own, as the phone takes it.
pub(super) fn review_for(
    shared: &Shared,
    peer: DeviceId,
    thread: String,
    asked: &[String],
    host: AgentGitReviewed,
) -> Answer {
    if !is_review_token(&host.review) {
        return malformed();
    }
    let mut files: Vec<ReviewFile> = Vec::with_capacity(host.files.len());
    for file in &host.files {
        if !asked.contains(&file.path) || files.iter().any(|f| f.path == file.path) {
            continue;
        }
        files.push(ReviewFile { path: file.path.clone(), readable: readable(file).is_none(), served: false });
    }
    if files.is_empty() {
        return plain(Envelope::error(ErrorCode::BadMessage, git::reason::NOTHING));
    }
    let token = fresh_id();
    let wire = AgentGitReview {
        review: token.clone(),
        files: host
            .files
            .iter()
            .filter(|f| files.iter().any(|kept| kept.path == f.path))
            .map(|f| {
                let why = readable(f);
                AgentGitReviewFile {
                    path: f.path.clone(),
                    readable: why.is_none(),
                    why: why.map(str::to_owned),
                }
            })
            .collect(),
    };
    shared.agents.git.keep(peer, Review { token, thread, host: host.review, files, made: Instant::now() });
    Answer::Review(wire)
}

#[cfg(test)]
mod tests;
