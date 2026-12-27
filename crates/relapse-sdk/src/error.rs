// SPDX-License-Identifier: GPL-3.0-or-later

use std::{fmt, io};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorCode {
    ConnectionFailed,
    Disconnected,
    ProtocolError,
    ChannelRejected,
    MessageTooLarge,
    Backpressure,
    NotReady,
    ExecutionFailed,
    SessionChanged,
    Timeout,
    /// A wrong argument or a broken config file: a `TypeError` in the original.
    Invalid,
    /// A file or folder could not be used.
    Io(io::ErrorKind),
}

#[derive(Clone, Debug)]
pub struct Error {
    pub code: ErrorCode,
    pub message: String,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub(crate) fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Invalid, message)
    }

    pub(crate) fn file(path: &std::path::Path, error: io::Error) -> Self {
        Self::new(
            ErrorCode::Io(error.kind()),
            format!("{}: {error}", path.display()),
        )
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}
