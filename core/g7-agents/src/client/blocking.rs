// SPDX-License-Identifier: MPL-2.0
//! The client for code without a tokio runtime.

use std::collections::VecDeque;
use std::io::{self, BufReader as StdBufReader, Write as _};
use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::host_process::is_not_running;
use super::paths::{check_private_dir, find_host_binary, socket_path, spawn_host};
use super::{
    Call, ClientError, EVENT_BUFFER, REQUEST_TIMEOUT, SPAWN_RETRY, SPAWN_WAIT, calls, encode_request,
    hello_params, into_result, no_hello,
};
use crate::api::*;
use crate::lines::{self, LineRead};

// ---- Blocking client ----

/// A connection to the host for code without a tokio runtime. Events that
/// arrive while waiting for a reply are kept for [`BlockingClient::next_event`].
pub struct BlockingClient {
    pub(super) reader: StdBufReader<StdUnixStream>,
    pub(super) writer: StdUnixStream,
    partial: Vec<u8>,
    pub(super) next_id: u64,
    events: VecDeque<Event>,
    pub(super) hello: HelloResult,
    pub(super) timeout: Duration,
}

impl std::fmt::Debug for BlockingClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BlockingClient").field("hello", &self.hello).finish_non_exhaustive()
    }
}

enum Incoming {
    Line(ServerLine),
    TimedOut,
}

impl BlockingClient {
    /// Connects to the socket at `path` and says `hello`.
    pub fn connect(path: &Path, hello: HelloParams) -> Result<BlockingClient, ClientError> {
        if let Some(dir) = path.parent()
            && !check_private_dir(dir)?
        {
            return Err(io::Error::from(io::ErrorKind::NotFound).into());
        }
        let stream = StdUnixStream::connect(path)?;
        let writer = stream.try_clone()?;
        let mut client = BlockingClient {
            reader: StdBufReader::new(stream),
            writer,
            partial: Vec::new(),
            next_id: 1,
            events: VecDeque::new(),
            hello: no_hello(),
            timeout: REQUEST_TIMEOUT,
        };
        let value = client.call_value(method::HELLO, serde_json::to_value(&hello).unwrap_or_default())?;
        client.hello = serde_json::from_value(value).map_err(|e| ClientError::Protocol(e.to_string()))?;
        Ok(client)
    }

    /// Connects to the host, starting it first if it isn't running (§1.3).
    pub fn connect_or_spawn(client: ClientKind) -> Result<BlockingClient, ClientError> {
        let path = socket_path();
        match BlockingClient::connect(&path, hello_params(client)) {
            Err(ClientError::Io(e)) if is_not_running(&e) => {}
            other => return other,
        }
        let bin = find_host_binary().ok_or(ClientError::NotInstalled)?;
        spawn_host(&bin)?;
        let deadline = Instant::now() + SPAWN_WAIT;
        loop {
            std::thread::sleep(SPAWN_RETRY);
            match BlockingClient::connect(&path, hello_params(client)) {
                Err(ClientError::Io(e)) if is_not_running(&e) && Instant::now() < deadline => continue,
                Err(ClientError::Io(e)) if is_not_running(&e) => return Err(ClientError::NotStarted),
                other => return other,
            }
        }
    }

    pub fn host(&self) -> &HelloResult {
        &self.hello
    }

    /// How long a call waits for its reply (default [`REQUEST_TIMEOUT`]).
    pub fn set_timeout(&mut self, timeout: Duration) {
        self.timeout = timeout;
    }

    fn read_incoming(&mut self, timeout: Option<Duration>) -> Result<Incoming, ClientError> {
        self.reader.get_ref().set_read_timeout(timeout)?;
        loop {
            match lines::read_line_blocking(&mut self.reader, &mut self.partial, MAX_REPLY_LINE) {
                Ok(LineRead::Line) => {}
                Ok(LineRead::Eof) => return Err(ClientError::Closed),
                Ok(LineRead::TooLong) => {
                    let _ = self.writer.shutdown(std::net::Shutdown::Both);
                    return Err(ClientError::Protocol("line too long".into()));
                }
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    return Ok(Incoming::TimedOut);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.into()),
            }
            let parsed =
                std::str::from_utf8(&self.partial).ok().and_then(|text| ServerLine::parse(text).ok());
            self.partial.clear();
            if let Some(line) = parsed {
                return Ok(Incoming::Line(line));
            }
        }
    }

    fn keep_event(&mut self, line: &EventLine) {
        if let Some(event) = Event::from_line(line) {
            if self.events.len() >= EVENT_BUFFER {
                self.events.pop_front();
            }
            self.events.push_back(event);
        }
    }

    /// Sends a request and waits for its result.
    pub fn call_value(&mut self, method: &str, params: Value) -> Result<Value, ClientError> {
        self.call_within(method, params, self.timeout)
    }

    fn call_within(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value, ClientError> {
        let id = self.next_id;
        self.next_id += 1;
        let line = encode_request(id, method, params)?;
        self.writer.write_all(line.as_bytes())?;
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(ClientError::Timeout);
            }
            match self.read_incoming(Some(left))? {
                Incoming::TimedOut => return Err(ClientError::Timeout),
                Incoming::Line(ServerLine::Event(event)) => self.keep_event(&event),
                Incoming::Line(ServerLine::Response(response)) if response.id == id => {
                    return into_result(response);
                }
                Incoming::Line(ServerLine::Response(_)) => {}
            }
        }
    }

    /// Runs a typed call, waiting the longer of [`BlockingClient::set_timeout`]'s
    /// time and its [`Call::timeout`].
    pub fn run<T>(&mut self, call: Call<T>) -> Result<T, ClientError> {
        let value = self.call_within(call.method, call.params.clone(), self.timeout.max(call.timeout))?;
        call.parse(value)
    }

    /// The next event, waiting at most `timeout` (none: forever). `Ok(None)`
    /// when the wait ran out.
    pub fn next_event(&mut self, timeout: Option<Duration>) -> Result<Option<Event>, ClientError> {
        if let Some(event) = self.events.pop_front() {
            return Ok(Some(event));
        }
        let deadline = timeout.map(|t| Instant::now() + t);
        loop {
            let left = match deadline {
                Some(deadline) => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return Ok(None);
                    }
                    Some(left)
                }
                None => None,
            };
            match self.read_incoming(left)? {
                Incoming::TimedOut => return Ok(None),
                Incoming::Line(ServerLine::Event(line)) => {
                    if let Some(event) = Event::from_line(&line) {
                        return Ok(Some(event));
                    }
                }
                Incoming::Line(ServerLine::Response(_)) => {}
            }
        }
    }

    with_calls!(blocking_methods);
}
