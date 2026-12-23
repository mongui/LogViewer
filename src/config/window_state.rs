//! Size and state of the main window. Saved in `window.json` next to the
//! rest of the configuration and restored on startup.

use serde::{Deserialize, Serialize};

use super::paths;

const FILE: &str = "window.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowState {
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            width: 1280.0,
            height: 800.0,
            maximized: false,
        }
    }
}

impl WindowState {
    /// Replaces absurd values from hand-edited files with the defaults.
    fn sanitized(mut self) -> Self {
        let default = Self::default();
        if !(400.0..=8000.0).contains(&self.width) {
            self.width = default.width;
        }
        if !(300.0..=8000.0).contains(&self.height) {
            self.height = default.height;
        }
        self
    }
}

pub fn load_window_state() -> WindowState {
    paths::load_json::<WindowState>(FILE)
        .unwrap_or_default()
        .sanitized()
}

pub fn save_window_state(state: &WindowState) {
    paths::save_json(FILE, state);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insane_values_fall_back_to_defaults() {
        let st = WindowState {
            width: -50.0,
            height: 99999.0,
            maximized: false,
        }
        .sanitized();
        assert_eq!(st.width, 1280.0);
        assert_eq!(st.height, 800.0);
    }

    #[test]
    fn roundtrip_json() {
        let st = WindowState {
            width: 1600.0,
            height: 900.0,
            maximized: true,
        };
        let json = serde_json::to_string(&st).unwrap();
        let back: WindowState = serde_json::from_str(&json).unwrap();
        assert_eq!(back.width, 1600.0);
        assert!(back.maximized);
    }
}
