// SPDX-License-Identifier: MPL-2.0
//! One client's connection: the hello, then its requests.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use serde_json::{Value, json};
use tokio::io::BufReader;
use tokio::net::UnixStream;
use tokio::sync::Semaphore;

use super::hub::{Caps, ClientSlot, Outbox, Subscription, write_loop};
use super::requests::{parse, to_value};
use super::{Host, MAX_IN_FLIGHT, caller, sessions};
use crate::api::*;
use crate::client;
use crate::lines::{self, LineRead};

/// What a connection is after `hello`.
#[derive(Debug, Clone)]
pub(super) enum Role {
    /// A client, and what it understands.
    Client(ClientKind, Caps),
    Bridge {
        thread_id: String,
        generation: u64,
    },
}

impl Role {
    /// It may say who is at this PC (`ui.presence`): G7 Link only.
    pub(super) fn sets_presence(&self) -> bool {
        matches!(self, Role::Client(ClientKind::Link, _))
    }
}

impl Host {
    fn reply(outbox: &Outbox, id: u64, result: Result<Value, RpcError>) {
        let response = match result {
            Ok(value) => Response::ok(id, value),
            Err(error) => Response::err(id, error),
        };
        outbox.push(serde_json::to_string(&response).unwrap_or_default(), false);
    }

    pub(super) async fn connection(self: Arc<Self>, stream: UnixStream) {
        let pid = match stream.peer_cred() {
            Ok(cred) if cred.uid() == client::euid() => cred.pid(),
            _ => return,
        };
        let (read, write) = stream.into_split();
        let outbox = Arc::new(Outbox::new());
        let writer = tokio::spawn(write_loop(outbox.clone(), write));
        if self.clients.fetch_add(1, Ordering::SeqCst) >= MAX_CLIENTS {
            self.clients.fetch_sub(1, Ordering::SeqCst);
            Self::reply(&outbox, 0, Err(RpcError::new(ErrorCode::Busy, "Too many clients")));
            outbox.close();
            let _ = writer.await;
            return;
        }
        self.touch();
        let client_id = self.next_client.fetch_add(1, Ordering::SeqCst);
        let mut reader = BufReader::new(read);
        let mut buf = Vec::new();
        let in_flight = Arc::new(Semaphore::new(MAX_IN_FLIGHT));
        let mut role: Option<Role> = None;
        let mut closing = outbox.closing.subscribe();
        loop {
            let read = tokio::select! {
                read = lines::read_line(&mut reader, &mut buf, MAX_LINE) => read,
                _ = closing.wait_for(|closed| *closed) => break,
            };
            match read {
                Ok(LineRead::Line) => {}
                Ok(LineRead::Eof | LineRead::TooLong) | Err(_) => break,
            }
            let request = match serde_json::from_slice::<Request>(&buf) {
                Ok(request) => request,
                Err(_) => {
                    let id = serde_json::from_slice::<Value>(&buf)
                        .ok()
                        .and_then(|v| v.get("id")?.as_u64())
                        .unwrap_or(0);
                    Self::reply(&outbox, id, Err(RpcError::new(ErrorCode::BadRequest, "not a request")));
                    if role.is_none() {
                        break;
                    }
                    continue;
                }
            };
            let Some(current) = role.clone() else {
                match self.hello(client_id, pid, &outbox, request) {
                    Some(r) => {
                        // A person's client: sessions on this PC are looked for, at most hourly.
                        if matches!(r, Role::Client(ClientKind::Launcher | ClientKind::Link, _)) {
                            sessions::scan::hourly(&self);
                        }
                        role = Some(r);
                        continue;
                    }
                    None => break,
                }
            };
            // Connection state changes run in order; everything else may overlap.
            match (&current, request.method.as_str()) {
                (Role::Client(..), method::SUBSCRIBE) => {
                    let result = parse::<SubscribeParams>(request.params).and_then(|p| {
                        if let ThreadSelection::Ids(ids) = &p.threads
                            && (ids.len() > MAX_SUBSCRIBE_THREADS || ids.iter().any(|id| !is_valid_id(id)))
                        {
                            return Err(RpcError::new(ErrorCode::BadRequest, "bad thread list"));
                        }
                        let sessions = p.sessions && self.config.sessions;
                        self.hub.set(client_id, |slot| {
                            slot.subscription =
                                Some(Subscription { threads: p.threads, deltas: p.deltas, sessions });
                        });
                        if sessions {
                            self.sessions_wake();
                        }
                        Ok(json!({}))
                    });
                    Self::reply(&outbox, request.id, result);
                }
                (Role::Client(..), method::SESSION_WATCH) => {
                    let result = match parse::<SessionWatchParams>(request.params) {
                        Ok(p) => self.session_watch(client_id, p.session_id).await.map(|()| json!({})),
                        Err(e) => Err(e),
                    };
                    Self::reply(&outbox, request.id, result);
                }
                (Role::Client(..), method::UNSUBSCRIBE) => {
                    self.hub.set(client_id, |slot| slot.subscription = None);
                    Self::reply(&outbox, request.id, Ok(json!({})));
                }
                (Role::Client(..), method::UI_VIEWING) => {
                    let result = parse::<UiViewingParams>(request.params).map(|p| {
                        let shown = p.thread_id.clone();
                        let seq = self.hub.next_seq();
                        self.hub.set(client_id, |slot| {
                            let session = p.session_id.filter(|id| is_valid_session_id(id));
                            if slot.viewing != p.thread_id {
                                slot.viewing_since = seq;
                            }
                            if slot.viewing_session != session {
                                slot.session_since = seq;
                            }
                            slot.viewing = p.thread_id;
                            slot.viewing_session = session;
                        });
                        if let Some(thread_id) = shown.filter(|_| self.hub.viewed_by(client_id)) {
                            self.thread_viewed(&thread_id);
                        }
                        json!({})
                    });
                    Self::reply(&outbox, request.id, result);
                    self.presence_changed();
                }
                (_, method::UI_PRESENCE) => {
                    let result = self.ui_presence(current.sets_presence(), client_id, request.params);
                    Self::reply(&outbox, request.id, result);
                }
                _ => {
                    let Ok(permit) = in_flight.clone().acquire_owned().await else { break };
                    let host = self.clone();
                    let outbox = outbox.clone();
                    tokio::spawn(async move {
                        let result =
                            host.dispatch(&current, client_id, request.method.as_str(), request.params).await;
                        Self::reply(&outbox, request.id, result);
                        drop(permit);
                    });
                }
            }
        }
        outbox.close();
        self.hub.lock().remove(&client_id);
        self.photo_closed(client_id);
        self.phone_link_closed(client_id);
        // What it said of presence goes with it, and what it viewed.
        self.hub.lock_presence().closed(client_id);
        self.presence_changed();
        self.lock_uploads().remove(&client_id);
        self.rewinds.lock().unwrap_or_else(|e| e.into_inner()).forget_client(client_id);
        if let Some(search) = self.searches.lock().unwrap_or_else(|e| e.into_inner()).remove(&client_id) {
            search.stop();
        }
        if let Some(Role::Bridge { thread_id, generation }) = role {
            self.bridge_closed(&thread_id, generation);
            self.phone_close(&thread_id, Some(generation));
        }
        let _ = writer.await;
        self.clients.fetch_sub(1, Ordering::SeqCst);
        self.touch();
    }

    /// The first request, from process `pid`. `None` closes the connection.
    fn hello(
        &self,
        client_id: u64,
        pid: Option<i32>,
        outbox: &Arc<Outbox>,
        request: Request,
    ) -> Option<Role> {
        if request.method != method::HELLO {
            Self::reply(outbox, request.id, Err(RpcError::new(ErrorCode::BadRequest, "say hello first")));
            return None;
        }
        let params = match parse::<HelloParams>(request.params) {
            Ok(p) => p,
            Err(e) => {
                Self::reply(outbox, request.id, Err(e));
                return None;
            }
        };
        if !params.caps_valid() {
            Self::reply(outbox, request.id, Err(RpcError::new(ErrorCode::BadRequest, "too many caps")));
            return None;
        }
        if params.version != API_VERSION {
            Self::reply(
                outbox,
                request.id,
                Err(RpcError::new(ErrorCode::UnsupportedVersion, "this host speaks version 1")),
            );
            return None;
        }
        let role = match (&params.bridge_token, params.client) {
            (Some(token), _) => match self.bridge_lookup(token) {
                Some((thread_id, generation)) => Role::Bridge { thread_id, generation },
                None => {
                    Self::reply(
                        outbox,
                        request.id,
                        Err(RpcError::new(ErrorCode::Denied, "unknown bridge token")),
                    );
                    return None;
                }
            },
            (None, ClientKind::Bridge) => {
                Self::reply(
                    outbox,
                    request.id,
                    Err(RpcError::new(ErrorCode::Denied, "a bridge needs its token")),
                );
                return None;
            }
            (None, kind) if caller::is_an_agents(pid) => {
                tracing::warn!(?kind, ?pid, "refused a program an agent started");
                Self::reply(
                    outbox,
                    request.id,
                    Err(RpcError::new(ErrorCode::Denied, "a program an agent started can't connect")),
                );
                return None;
            }
            (None, kind) => Role::Client(kind, Caps::of(&params)),
        };
        let (kind, caps) = match &role {
            Role::Client(kind, caps) => (*kind, *caps),
            Role::Bridge { .. } => (ClientKind::Bridge, Caps::default()),
        };
        let mut slot = ClientSlot::new(kind, caps, outbox.clone());
        slot.presence = matches!(role, Role::Client(..)) && params.has(cap::PRESENCE);
        slot.handoff = kind == ClientKind::Link && params.has(cap::HANDOFF);
        slot.photo = kind == ClientKind::Link && params.has(cap::PHOTO);
        slot.phone_use = kind == ClientKind::Link && params.has(cap::PHONE_USE);
        slot.beside = kind == ClientKind::Link && params.has(cap::BESIDE);
        slot.scripts = params.has(cap::SCRIPTS);
        let presence = slot.presence && slot.shows_threads();
        let phone_use = slot.phone_use;
        self.hub.lock().insert(client_id, slot);
        if phone_use {
            self.phone_link_opened();
        }
        let result = HelloResult {
            version: API_VERSION,
            host_version: env!("CARGO_PKG_VERSION").into(),
            pid: std::process::id(),
            caps: cap::HOST.map(str::to_owned).to_vec(),
        };
        Self::reply(outbox, request.id, to_value(&result));
        // The state now, so it needn't wait for a change.
        if presence {
            let event = self.hub.presence_event(Instant::now());
            self.hub.send_presence(&event, Some(client_id));
        }
        Some(role)
    }
}
