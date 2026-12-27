// SPDX-License-Identifier: GPL-3.0-or-later
//! One channel over one Unix socket: a 4-byte big-endian length, then JSON.

use std::{
    future::Future,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use serde_json::{Value, json};
use smol::{
    Timer,
    channel::{Receiver, Sender, bounded, unbounded},
    future::or,
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::unix::UnixStream,
};

use crate::{Error, ErrorCode, Result};

pub const MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_QUEUED_BYTES: usize = 16 * 1024 * 1024;
const MAX_QUEUED_MESSAGES: usize = 256;
const MAX_OPENING_BYTES: usize = 4096;
pub const OPEN_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub enum Event {
    Message(Value),
    /// Always the last event. Without an error, one of the two sides closed it normally.
    Closed(Option<Error>),
}

struct Outgoing {
    frame: Vec<u8>,
    written: Sender<()>,
}

#[derive(Default)]
struct Queue {
    messages: AtomicUsize,
    bytes: AtomicUsize,
    closed: AtomicBool,
}

/// Closes a transport from elsewhere.
#[derive(Clone)]
pub struct Closer(Sender<Option<Error>>);

impl Closer {
    pub fn close(&self, error: Option<Error>) {
        self.0.try_send(error).ok();
    }

    pub fn is_closed(&self) -> bool {
        self.0.is_closed()
    }
}

pub struct Transport {
    path: PathBuf,
    max_message_bytes: usize,
    outgoing: Sender<Outgoing>,
    queue: Arc<Queue>,
    closer: Closer,
}

/// Fails with `Timeout` when `work` takes longer. Zero waits forever.
pub async fn within<T>(timeout: Duration, work: impl Future<Output = Result<T>>) -> Result<T> {
    if timeout.is_zero() {
        return work.await;
    }
    or(work, async {
        Timer::after(timeout).await;
        Err(Error::new(ErrorCode::Timeout, "Operation timed out."))
    })
    .await
}

fn protocol_error(message: &str) -> Error {
    Error::new(ErrorCode::ProtocolError, message)
}

fn frame(body: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(body.len() + 4);
    frame.extend((body.len() as u32).to_be_bytes());
    frame.extend(body);
    frame
}

/// The next message, or None when the other side closed the connection between two of them.
async fn read(stream: &mut UnixStream, limit: usize) -> Result<Option<Value>> {
    let lost = |error: std::io::Error| match error.kind() {
        std::io::ErrorKind::UnexpectedEof => {
            protocol_error("Connection ended in the middle of a frame.")
        }
        _ => Error::new(ErrorCode::Disconnected, error.to_string()),
    };
    let mut header = [0; 4];
    if stream.read(&mut header[..1]).await.map_err(lost)? == 0 {
        return Ok(None);
    }
    stream.read_exact(&mut header[1..]).await.map_err(lost)?;
    let size = u32::from_be_bytes(header) as usize;
    if size == 0 || size > limit {
        return Err(protocol_error("Invalid channel frame length."));
    }
    let mut body = vec![0; size];
    stream.read_exact(&mut body).await.map_err(lost)?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|_| protocol_error("Expected a UTF-8 JSON message."))
}

/// Luau has only one kind of number, so whole numbers may arrive as `1.0`.
pub fn integer(value: &Value, minimum: u64) -> Option<u64> {
    const MAX_SAFE: u64 = (1 << 53) - 1;
    value
        .as_u64()
        .or_else(|| {
            let float = value.as_f64()?;
            (float.fract() == 0. && float >= 0.).then_some(float as u64)
        })
        .filter(|number| (minimum..=MAX_SAFE).contains(number))
}

/// Checks the answer to the opening and gives the message limit.
fn handshake(answer: &Value) -> Result<usize> {
    match answer["ok"].as_bool() {
        Some(true) => {}
        Some(false) => {
            return Err(match answer["error"].as_str() {
                Some(reason) => Error::new(ErrorCode::ChannelRejected, reason),
                None => protocol_error("Invalid channel rejection."),
            });
        }
        None => {
            return Err(protocol_error("Expected a channel handshake response."));
        }
    }
    let limit = integer(&answer["max_message_bytes"], 1).filter(|limit| *limit <= 0xffff_ffff);
    match limit {
        Some(limit) if integer(&answer["version"], 1) == Some(1) => {
            Ok((limit as usize).min(MAX_MESSAGE_BYTES))
        }
        _ => Err(protocol_error(
            "Unsupported channel version or invalid message limit.",
        )),
    }
}

impl Transport {
    /// `on_event` runs for every message, in order. The next one is read once it returns.
    /// An error from it closes the channel.
    pub async fn open(
        path: &Path,
        name: &str,
        timeout: Duration,
        on_event: impl FnMut(Event) -> Result<()> + Send + 'static,
    ) -> Result<Self> {
        let length = path.as_os_str().len();
        if !path.is_absolute() || length >= 108 || path.as_os_str().as_encoded_bytes().contains(&0)
        {
            return Err(Error::invalid(
                "Expected an absolute Unix socket path shorter than 108 bytes.",
            ));
        }
        if !(1..=255).contains(&name.len()) || name.bytes().any(|byte| byte < 0x20 || byte == 0x7f)
        {
            return Err(Error::invalid(
                "Channel names must contain 1–255 UTF-8 bytes without control characters.",
            ));
        }
        let (stream, max_message_bytes) = within(timeout, async {
            let failed =
                |error: std::io::Error| Error::new(ErrorCode::ConnectionFailed, error.to_string());
            let mut stream = UnixStream::connect(path).await.map_err(failed)?;
            let opening = json!({ "version": 1, "channel": name }).to_string();
            stream
                .write_all(&frame(opening.as_bytes()))
                .await
                .map_err(failed)?;
            let answer = read(&mut stream, MAX_OPENING_BYTES)
                .await?
                .ok_or_else(|| Error::new(ErrorCode::Disconnected, "Channel closed."))?;
            Ok((stream, handshake(&answer)?))
        })
        .await?;

        let (outgoing, to_write) = unbounded();
        let (close, closing) = bounded(1);
        let queue = Arc::new(Queue::default());
        smol::spawn(run(
            stream,
            max_message_bytes,
            to_write,
            closing,
            queue.clone(),
            on_event,
        ))
        .detach();
        Ok(Self {
            path: path.to_owned(),
            max_message_bytes,
            outgoing,
            queue,
            closer: Closer(close),
        })
    }

    pub fn socket_path(&self) -> &Path {
        &self.path
    }

    pub fn connected(&self) -> bool {
        !self.queue.closed.load(Ordering::Acquire)
    }

    pub fn max_message_bytes(&self) -> usize {
        self.max_message_bytes
    }

    pub fn closer(&self) -> Closer {
        self.closer.clone()
    }

    /// Queues the message right away. The future ends once it's written, which doesn't mean
    /// that the other side has read it.
    pub fn send(&self, message: &Value) -> impl Future<Output = Result<()>> + Send + use<> {
        let queued = self.queue(message);
        async move {
            queued?
                .recv()
                .await
                .map_err(|_| Error::new(ErrorCode::Disconnected, "Channel closed."))
        }
    }

    fn queue(&self, message: &Value) -> Result<Receiver<()>> {
        let closed = || Error::new(ErrorCode::Disconnected, "Channel is closed.");
        if !self.connected() {
            return Err(closed());
        }
        let body = message.to_string();
        if body.len() > self.max_message_bytes {
            return Err(Error::new(
                ErrorCode::MessageTooLarge,
                format!("Message exceeds {} bytes.", self.max_message_bytes),
            ));
        }
        let frame = frame(body.as_bytes());
        let size = frame.len();
        let messages = self.queue.messages.fetch_add(1, Ordering::AcqRel);
        let bytes = self.queue.bytes.fetch_add(size, Ordering::AcqRel);
        let (written, done) = bounded(1);
        let result = if messages >= MAX_QUEUED_MESSAGES || bytes + size > MAX_QUEUED_BYTES {
            Err(Error::new(
                ErrorCode::Backpressure,
                "Channel send queue is full.",
            ))
        } else {
            self.outgoing
                .try_send(Outgoing { frame, written })
                .map_err(|_| closed())
        };
        if let Err(error) = result {
            self.queue.messages.fetch_sub(1, Ordering::AcqRel);
            self.queue.bytes.fetch_sub(size, Ordering::AcqRel);
            return Err(error);
        }
        Ok(done)
    }
}

impl Drop for Transport {
    fn drop(&mut self) {
        self.closer.close(None);
    }
}

async fn run(
    stream: UnixStream,
    limit: usize,
    to_write: Receiver<Outgoing>,
    closing: Receiver<Option<Error>>,
    queue: Arc<Queue>,
    mut on_event: impl FnMut(Event) -> Result<()> + Send + 'static,
) {
    let (mut reader, mut writer) = (stream.clone(), stream);
    let result = {
        let reading = async {
            loop {
                match read(&mut reader, limit).await {
                    Ok(Some(message)) => {
                        if let Err(error) = on_event(Event::Message(message)) {
                            return Some(error);
                        }
                    }
                    Ok(None) => return None,
                    Err(error) => return Some(error),
                }
            }
        };
        let writing = async {
            while let Ok(next) = to_write.recv().await {
                if let Err(error) = writer.write_all(&next.frame).await {
                    return Some(Error::new(ErrorCode::Disconnected, error.to_string()));
                }
                queue.messages.fetch_sub(1, Ordering::AcqRel);
                queue.bytes.fetch_sub(next.frame.len(), Ordering::AcqRel);
                next.written.try_send(()).ok();
            }
            // Every sender is gone, and dropping the transport closes it.
            smol::future::pending().await
        };
        let closed = async { closing.recv().await.ok().flatten() };
        // Closing goes first: nothing is delivered after it.
        or(closed, or(reading, writing)).await
    };
    queue.closed.store(true, Ordering::Release);
    // What still waits for its turn fails now, before anyone hears of the end.
    to_write.close();
    while to_write.try_recv().is_ok() {}
    drop(closing);
    on_event(Event::Closed(result)).ok();
}
