//! # rust-ui
//!
//! A shared look for desktop apps built with [`egui`]/`eframe` 0.25 to 0.38: a theme (palette,
//! spacing, system font), 4 300 Material Symbols icons, and widgets that egui lacks or that
//! need a more standard look (bordered text fields with a context menu, combo boxes, tabs,
//! tables with row selection, dialogs, native windows, toasts…).
//!
//! ## Quick start
//!
//! ```
//! use rust_ui::{egui, icons, with_icon};
//!
//! // When the app is created (in eframe's `Box::new(|cc| …)`, with `cc.egui_ctx`):
//! fn setup(ctx: &egui::Context) {
//!     rust_ui::init(ctx); // system font, icons and the light theme
//! }
//!
//! // Every frame, inside the app's central panel:
//! fn update(ui: &mut egui::Ui) {
//!     rust_ui::fit_to_screen(ui.ctx());
//!     if rust_ui::primary_button(ui, with_icon(icons::SAVE, "Save")).clicked() {
//!         // …
//!     }
//! }
//! # let _ = (setup, update);
//! ```
//!
//! ## egui version
//!
//! rust-ui works with egui 0.25 to 0.38. Enable the feature that matches the egui of your
//! app, without the default one (0.38):
//!
//! ```toml
//! rust-ui = { path = "../rust-ui", default-features = false, features = ["egui-0_31"] }
//! ```
//!
//! A few things degrade on old versions (see `docs/README.md`); the API is the same.
//!
//! See `docs/README.md` in the crate folder for a full guide.
//!
//! ## Contents
//!
//! | Area | Items |
//! |---|---|
//! | Theme | [`init`], [`apply`], [`Theme`], [`load_fonts`], metrics in [`theme`] |
//! | Icons | [`icons`], [`with_icon`] |
//! | Buttons | [`primary_button`], [`color_button`] |
//! | Text | [`text_field`] ([`FieldKind`]), [`read_only_field`] |
//! | Choice | [`checkbox`], [`radio`], [`toggle`], [`combo`] + [`combo_option`], [`tabs`] |
//! | Values | [`slider`], [`progress_bar`], [`spinner`] |
//! | Layout | [`form_row`], [`grid`], [`table`], [`nav_list`], [`dialog_footer`], [`menu_bar_style`], [`menu_style`] |
//! | Feedback | [`message`], [`chip`], [`Toasts`] |
//! | Windows | [`Dialog`], [`NativeWindow`], [`fit_to_screen`] |
//! | Language | [`Strings`], [`set_strings`] |
//!
//! [`egui`] and [`egui_extras`] are re-exported so the app uses exactly the same versions.
//!
//! ## Performance
//!
//! egui only repaints on input or when asked to. rust-ui widgets never ask to repaint every
//! frame: [`spinner`] repaints at 30 fps while visible, [`progress_bar`] only while it
//! animates, and [`Toasts`] only when a toast expires. Avoid `ui.spinner()` and calling
//! `ctx.request_repaint()` every frame: either keeps a CPU core busy.

#![warn(missing_docs)]

// The egui crate selected by the `egui-0_NN` feature, under the plain names `egui` and
// `egui_extras`.
#[cfg(rust_ui_egui = "25")]
pub extern crate egui_0_25 as egui;
#[cfg(rust_ui_egui = "26")]
pub extern crate egui_0_26 as egui;
#[cfg(rust_ui_egui = "27")]
pub extern crate egui_0_27 as egui;
#[cfg(rust_ui_egui = "28")]
pub extern crate egui_0_28 as egui;
#[cfg(rust_ui_egui = "29")]
pub extern crate egui_0_29 as egui;
#[cfg(rust_ui_egui = "30")]
pub extern crate egui_0_30 as egui;
#[cfg(rust_ui_egui = "31")]
pub extern crate egui_0_31 as egui;
#[cfg(rust_ui_egui = "32")]
pub extern crate egui_0_32 as egui;
#[cfg(rust_ui_egui = "33")]
pub extern crate egui_0_33 as egui;
#[cfg(rust_ui_egui = "34")]
pub extern crate egui_0_34 as egui;
#[cfg(rust_ui_egui = "35")]
pub extern crate egui_0_35 as egui;
#[cfg(rust_ui_egui = "36")]
pub extern crate egui_0_36 as egui;
#[cfg(rust_ui_egui = "37")]
pub extern crate egui_0_37 as egui;
#[cfg(rust_ui_egui = "38")]
pub extern crate egui_0_38 as egui;
#[cfg(rust_ui_egui = "25")]
pub extern crate egui_extras_0_25 as egui_extras;
#[cfg(rust_ui_egui = "26")]
pub extern crate egui_extras_0_26 as egui_extras;
#[cfg(rust_ui_egui = "27")]
pub extern crate egui_extras_0_27 as egui_extras;
#[cfg(rust_ui_egui = "28")]
pub extern crate egui_extras_0_28 as egui_extras;
#[cfg(rust_ui_egui = "29")]
pub extern crate egui_extras_0_29 as egui_extras;
#[cfg(rust_ui_egui = "30")]
pub extern crate egui_extras_0_30 as egui_extras;
#[cfg(rust_ui_egui = "31")]
pub extern crate egui_extras_0_31 as egui_extras;
#[cfg(rust_ui_egui = "32")]
pub extern crate egui_extras_0_32 as egui_extras;
#[cfg(rust_ui_egui = "33")]
pub extern crate egui_extras_0_33 as egui_extras;
#[cfg(rust_ui_egui = "34")]
pub extern crate egui_extras_0_34 as egui_extras;
#[cfg(rust_ui_egui = "35")]
pub extern crate egui_extras_0_35 as egui_extras;
#[cfg(rust_ui_egui = "36")]
pub extern crate egui_extras_0_36 as egui_extras;
#[cfg(rust_ui_egui = "37")]
pub extern crate egui_extras_0_37 as egui_extras;
#[cfg(rust_ui_egui = "38")]
pub extern crate egui_extras_0_38 as egui_extras;
#[cfg(not(rust_ui_egui_selected))]
compile_error!(
    "rust-ui: enable the feature that matches your egui version, e.g. `features = [\"egui-0_31\"]`"
);

mod compat;
pub mod icons;
mod layout;
mod strings;
mod text;
pub mod theme;
mod title_bar;
mod toasts;
mod values;
mod widgets;
mod windows;

pub use layout::{
    LABEL_WIDTH, TableColumn, dialog_footer, form_row, grid, menu_bar_style, menu_style, nav_list,
    table,
};
pub use strings::{Strings, set_strings, strings};
pub use text::{FieldKind, read_only_field, text_field};
pub use theme::{
    BarColors, ControlColors, SelectionColors, Theme, apply, bar_frame, bar_style, init, load_fonts,
};
pub use toasts::{ToastKind, Toasts};
pub use values::{progress_bar, slider};
pub use widgets::{
    checkbox, chip, color_button, combo, combo_option, message, primary_button, radio, spinner,
    tabs, toggle, with_icon,
};
pub use windows::{Dialog, NativeWindow, fit_to_screen};

/// Runs `add_contents` in a central panel of a headless context, with the rust-ui theme.
#[cfg(test)]
pub(crate) fn test_ui(add_contents: impl FnOnce(&mut egui::Ui)) {
    let ctx = egui::Context::default();
    theme::apply(&ctx, Theme::DARK);
    compat::run_in_panel(&ctx, add_contents);
}
