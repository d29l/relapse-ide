// SPDX-License-Identifier: GPL-3.0-or-later
//! Relapse's SDK in Rust, ported from the official `relapsesdk` 0.2.1. See README.md.

pub mod channel;
pub mod client;
pub mod configuration;
pub mod discovery;
mod error;
pub mod launcher;
pub mod link;
pub mod main_channel;
pub mod manage;
pub mod profiles;
pub mod transport;

pub use channel::Channel;
pub use client::{Client, ClientInfo};
pub use configuration::Folders;
pub use discovery::list_clients;
pub use error::{Error, ErrorCode, Result};
pub use main_channel::MainChannel;
