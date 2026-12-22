//! Cross-platform framing helpers for the watcher's two wire formats:
//!   - stdout: single-line JSON (`WatcherEvent` per line)
//!   - widget socket: 4-byte big-endian `u32` length prefix + UTF-8 JSON bytes
//!
//! Matches `widget-panel/src/SocketServer.swift` (`maxFrameBytes = 1_048_576`).

use quill_everywhere_common::protocol::WatcherEvent;

/// Maximum payload bytes allowed in a single socket frame (1 MiB).
pub const MAX_FRAME_BYTES: usize = 1_048_576;

/// Errors returned when encoding or decoding a framed payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameError {
    Empty,
    TooLarge(usize),
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FrameError::Empty => write!(f, "frame payload is empty"),
            FrameError::TooLarge(n) => {
                write!(f, "frame payload too large: {n} bytes (max {MAX_FRAME_BYTES})")
            }
        }
    }
}

impl std::error::Error for FrameError {}

/// Serialize a `WatcherEvent` as a single JSON line (no trailing newline).
pub fn encode_event_line(event: &WatcherEvent) -> Result<String, serde_json::Error> {
    serde_json::to_string(event)
}

/// Deserialize a `WatcherEvent` from a JSON line (optional trailing `\r`/`\n`).
pub fn decode_event_line(line: &str) -> Result<WatcherEvent, serde_json::Error> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    serde_json::from_str(trimmed)
}

/// Wrap raw payload bytes in a 4-byte big-endian length prefix.
pub fn encode_frame(payload: &[u8]) -> Result<Vec<u8>, FrameError> {
    if payload.is_empty() {
        return Err(FrameError::Empty);
    }
    if payload.len() > MAX_FRAME_BYTES {
        return Err(FrameError::TooLarge(payload.len()));
    }
    let mut out = Vec::with_capacity(4 + payload.len());
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

/// Attempt to decode one length-prefixed frame from the front of `buf`.
///
/// - Returns `Ok(None)` when more bytes are needed (leaving `buf` untouched).
/// - Returns `Ok(Some(payload))` and drains the consumed bytes when complete.
/// - Returns `Err(FrameError)` on zero-length or oversized headers.
pub fn try_decode_frame(buf: &mut Vec<u8>) -> Result<Option<Vec<u8>>, FrameError> {
    if buf.len() < 4 {
        return Ok(None);
    }
    let len_bytes: [u8; 4] = [buf[0], buf[1], buf[2], buf[3]];
    let frame_len = u32::from_be_bytes(len_bytes) as usize;
    if frame_len == 0 {
        return Err(FrameError::Empty);
    }
    if frame_len > MAX_FRAME_BYTES {
        return Err(FrameError::TooLarge(frame_len));
    }
    let total = 4 + frame_len;
    if buf.len() < total {
        return Ok(None);
    }
    let payload = buf[4..total].to_vec();
    buf.drain(0..total);
    Ok(Some(payload))
}
