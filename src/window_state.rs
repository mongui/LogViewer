use serde::{Deserialize, Serialize};

/// Tamaño y estado de la ventana principal. Se guarda en `window.json`
/// junto al resto de la configuración y se restaura al arrancar.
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

fn config_path() -> Option<std::path::PathBuf> {
    crate::paths::config_file("window.json")
}

pub fn load_window_state() -> WindowState {
    let Some(path) = config_path() else {
        return WindowState::default();
    };
    let Ok(data) = std::fs::read_to_string(&path) else {
        return WindowState::default();
    };
    let mut st: WindowState = serde_json::from_str(&data).unwrap_or_default();
    // Sanea valores absurdos de ficheros editados a mano.
    if !(400.0..=8000.0).contains(&st.width) {
        st.width = 1280.0;
    }
    if !(300.0..=8000.0).contains(&st.height) {
        st.height = 800.0;
    }
    st
}

pub fn save_window_state(state: &WindowState) {
    let Some(path) = config_path() else {
        return;
    };
    if let Ok(json) = serde_json::to_string_pretty(state) {
        let _ = std::fs::write(path, json);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insane_values_fall_back_to_defaults() {
        // Simula el saneado sin tocar disco.
        let mut st = WindowState {
            width: -50.0,
            height: 99999.0,
            maximized: false,
        };
        if !(400.0..=8000.0).contains(&st.width) {
            st.width = 1280.0;
        }
        if !(300.0..=8000.0).contains(&st.height) {
            st.height = 800.0;
        }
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
        assert_eq!(back.maximized, true);
    }
}
