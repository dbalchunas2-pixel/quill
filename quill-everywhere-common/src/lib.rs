//! Shared types for QUILL EVERYWHERE: the AX watcher, the floating panel,
//! and the engine all speak this protocol.

pub mod blocklist;
pub mod debounce;
pub mod protocol;

pub use blocklist::Blocklist;
pub use debounce::Debouncer;
pub use protocol::{FieldSnapshot, FieldRole, PanelSuggestion, WatcherEvent};
