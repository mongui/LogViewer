//! User-visible texts of the library (context menus, tooltips).
//!
//! English by default. Pick another language once at start-up:
//!
//! ```
//! # use rust_ui::egui;
//! # let ctx = egui::Context::default();
//! rust_ui::set_strings(&ctx, rust_ui::Strings::SPANISH);
//! ```

/// Texts shown by rust-ui widgets. Build your own value to translate them to any language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strings {
    /// Context menu: undo the last edit.
    pub undo: &'static str,
    /// Context menu: cut the selection.
    pub cut: &'static str,
    /// Context menu: copy the selection.
    pub copy: &'static str,
    /// Context menu: paste from the clipboard.
    pub paste: &'static str,
    /// Context menu: delete the selection.
    pub delete: &'static str,
    /// Context menu: select all the text.
    pub select_all: &'static str,
    /// Shortcut hint shown next to [`Strings::delete`] (the name of the Delete key).
    pub delete_key: &'static str,
    /// Tooltip of the close button of [`crate::Dialog`].
    pub close: &'static str,
}

impl Strings {
    /// English texts (the default).
    pub const ENGLISH: Strings = Strings {
        undo: "Undo",
        cut: "Cut",
        copy: "Copy",
        paste: "Paste",
        delete: "Delete",
        select_all: "Select all",
        delete_key: "Del",
        close: "Close",
    };

    /// Spanish texts.
    pub const SPANISH: Strings = Strings {
        undo: "Deshacer",
        cut: "Cortar",
        copy: "Copiar",
        paste: "Pegar",
        delete: "Eliminar",
        select_all: "Seleccionar todo",
        delete_key: "Supr",
        close: "Cerrar",
    };
}

impl Default for Strings {
    fn default() -> Self {
        Self::ENGLISH
    }
}

fn key() -> egui::Id {
    crate::compat::id("rust_ui::strings")
}

/// Sets the texts used by rust-ui widgets in this context (all windows of the app).
pub fn set_strings(ctx: &egui::Context, strings: Strings) {
    ctx.data_mut(|d| d.insert_temp(key(), strings));
}

/// The texts currently in use: the ones given to [`set_strings`], or English.
pub fn strings(ctx: &egui::Context) -> Strings {
    ctx.data(|d| d.get_temp(key())).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_by_default_and_overridable() {
        let ctx = egui::Context::default();
        assert_eq!(strings(&ctx), Strings::ENGLISH);
        set_strings(&ctx, Strings::SPANISH);
        assert_eq!(strings(&ctx).paste, "Pegar");
    }
}
