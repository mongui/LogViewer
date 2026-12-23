//! Persistent configuration: preferences and session, frequent logs, window
//! state, and where all of it is stored.

pub mod favorites;
pub mod paths;
pub mod settings;
pub mod window_state;

/// `#[serde(default = ...)]` helper for flags that default to on.
pub fn default_true() -> bool {
    true
}
