// SPDX-License-Identifier: MPL-2.0
//! Holds what arrives while the user types.

use std::sync::{Arc, Mutex, MutexGuard};

use g7_agents_render as render;

use super::{signed_ms, unix_ms};

// ---- The typing guard ----

/// Holds the requests that arrive while you type, so a keystroke never
/// answers one (`TYPING_IDLE_MS`, 1.5 s). One per thread screen. A held
/// request shows "Arrived while you were typing" with its buttons off, and
/// its mark is `Held`.
#[derive(uniffi::Object)]
pub struct AgentTypingGuard {
    guard: Mutex<render::TypingGuard>,
}

impl std::fmt::Debug for AgentTypingGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("AgentTypingGuard").field(&*self.lock()).finish()
    }
}

impl AgentTypingGuard {
    pub(super) fn lock(&self) -> MutexGuard<'_, render::TypingGuard> {
        self.guard.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn on(&self, event: render::GuardEvent<'_>) {
        self.lock().on(event);
    }
}

#[uniffi::export]
impl AgentTypingGuard {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self { guard: Mutex::new(render::TypingGuard::new()) })
    }

    /// The tokens of the thread's waiting requests, whenever that set changes.
    pub fn requests(&self, ids: Vec<String>, now_ms: i64) {
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        self.on(render::GuardEvent::Requests { ids: &ids, now_ms: unix_ms(now_ms) });
    }

    /// The composer's text changed by the user's typing (not when it's set).
    pub fn typed(&self, now_ms: i64) {
        self.on(render::GuardEvent::Typed { now_ms: unix_ms(now_ms) });
    }

    pub fn focus(&self) {
        self.on(render::GuardEvent::Focus);
    }

    pub fn blur(&self) {
        self.on(render::GuardEvent::Blur);
    }

    /// The user sent a message, or denied with one.
    pub fn sent(&self) {
        self.on(render::GuardEvent::Sent);
    }

    /// Call at `idle_at_ms()`: the typing paused, so held requests go free.
    pub fn idle(&self) {
        self.on(render::GuardEvent::Idle);
    }

    /// Whether the request with this token is held.
    pub fn held(&self, id: String) -> bool {
        self.lock().held(&id)
    }

    /// When to call `idle()` while anything is held; null when nothing is.
    /// Ask again after every `typed`.
    pub fn idle_at_ms(&self) -> Option<i64> {
        self.lock().idle_at().map(signed_ms)
    }
}
