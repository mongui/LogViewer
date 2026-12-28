//! Themes, metrics, fonts and the global egui style.
//!
//! Call [`init`] once, when the app is created: fonts plus the light theme. To use another
//! theme, or to let the user choose, call [`apply`] with it.

use egui::{Color32, CursorIcon, Margin, Stroke};

use crate::compat;

// ---------------------------------------------------------------- Palette

/// Accent colour of the built-in themes. Inside a widget prefer [`current`]`(ctx).accent`,
/// which follows the theme in use.
pub const ACCENT: Color32 = Color32::from_rgb(0x3B, 0x82, 0xF6);
/// Informational colour of the built-in themes; see [`Theme::info`].
pub const INFO: Color32 = Color32::from_rgb(0x0E, 0xA5, 0xE9);
/// Success colour of the built-in themes; see [`Theme::success`].
pub const SUCCESS: Color32 = Color32::from_rgb(0x16, 0xA3, 0x4A);
/// Warning colour of the built-in themes; see [`Theme::warning`].
pub const WARNING: Color32 = Color32::from_rgb(0xD9, 0x77, 0x06);
/// Error colour of the built-in themes; see [`Theme::danger`].
pub const DANGER: Color32 = Color32::from_rgb(0xDC, 0x26, 0x26);

/// Colours of the controls (buttons, checkboxes, menus…) in one interaction state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlColors {
    /// Background of buttons, menu entries and other framed controls.
    pub fill: Color32,
    /// Background of the small parts: checkbox and radio boxes, slider rail, switch off.
    pub box_fill: Color32,
    /// Outline. In the [`Theme::idle`] state, transparent means no outline.
    pub border: Color32,
    /// Text and icons.
    pub text: Color32,
}

/// Colours of selected items: list entries, table rows and text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionColors {
    /// Background. It may be translucent.
    pub fill: Color32,
    /// Text and icons of selected list entries.
    pub text: Color32,
}

/// Colours of the bars that frame the app: title bar, menu bar and side navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarColors {
    /// Background. It must be opaque.
    pub fill: Color32,
    /// Text and icons.
    pub text: Color32,
    /// Overlay on the item under the pointer.
    pub hovered: Color32,
    /// Overlay on the selected item, the pressed one and the open menu.
    pub selected: Color32,
    /// Separators.
    pub divider: Color32,
}

/// Every colour of the user interface. Spacing, fonts and rounding are common to all themes.
///
/// [`Theme::LIGHT`] (the default), [`Theme::DARK`] and [`Theme::CORPORATE`] are built in. To add one, define another
/// constant, in the app or here, and pass it to [`apply`]:
///
/// ```
/// use rust_ui::{Theme, egui::Color32};
///
/// const FOREST: Theme = Theme {
///     accent: Color32::from_rgb(0x2E, 0x7D, 0x32),
///     background: Color32::from_rgb(0xF3, 0xF7, 0xF2),
///     ..Theme::LIGHT // whatever is not listed comes from this one
/// };
/// # let _ = FOREST;
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    /// Whether it is a dark theme: sets the native title bar and egui's shadows and text
    /// rendering.
    pub dark: bool,

    /// Background of the window, panels, dialogs and menus.
    pub background: Color32,
    /// Background of text fields and the selected tab.
    pub field: Color32,
    /// Overlay on alternate table rows, unselected tabs and dialog title bars. The built-in
    /// themes use an additive colour, which only lightens what is below.
    pub stripe: Color32,
    /// Background of inline code.
    pub code: Color32,
    /// Separators and outlines of cards, fields, tables and windows.
    pub border: Color32,
    /// Body text. Weak text is derived from it.
    pub text: Color32,

    /// Controls at rest.
    pub idle: ControlColors,
    /// Controls under the pointer. Its text colour also outlines checkboxes.
    pub hovered: ControlColors,
    /// Controls being pressed. Its text colour is also that of headings and strong text.
    pub pressed: ControlColors,
    /// Controls with their menu or list open.
    pub open: ControlColors,

    /// Primary buttons, links and progress; also selection and focus unless set below.
    pub accent: Color32,
    /// Text and icons on top of the accent and the status colours. It must be readable on all
    /// of them.
    pub on_color: Color32,
    /// Informational messages.
    pub info: Color32,
    /// Success messages.
    pub success: Color32,
    /// Warnings.
    pub warning: Color32,
    /// Errors and destructive actions.
    pub danger: Color32,

    /// Background of dialogs and menus; `None` uses [`Theme::background`].
    pub surface: Option<Color32>,
    /// Selected items; `None` uses the accent with [`Theme::on_color`].
    pub selection: Option<SelectionColors>,
    /// Border of the focused field; `None` uses the accent.
    pub focus: Option<Color32>,
    /// Border at rest of fields, checkboxes and radio buttons; `None` uses
    /// [`Theme::border`] for fields and a softened text colour for the rest.
    pub control_border: Option<Color32>,
    /// Secondary text; `None` derives it from [`Theme::text`]. Before egui 0.32 it is always
    /// derived.
    pub weak_text: Option<Color32>,
    /// Bars with their own background; `None` leaves them like the rest of the window. It
    /// reaches the native title bar (Windows 11 only) and the panels that use [`bar_frame`]
    /// and [`bar_style`], and the title and outline of [`Dialog`](crate::Dialog).
    pub bar: Option<BarColors>,
}

/// Grey that egui changed in 0.37 (`now`), so the dark theme looks native in every version.
const fn gray_037(now: u8, before: u8) -> Color32 {
    Color32::from_gray(if cfg!(egui_ge_0_37) { now } else { before })
}

impl Theme {
    /// Light theme. It is the default.
    pub const LIGHT: Self = Self {
        dark: false,
        background: Color32::from_gray(248),
        field: Color32::WHITE,
        stripe: Color32::from_rgba_premultiplied(5, 5, 5, 0),
        code: Color32::from_gray(230),
        border: Color32::from_gray(190),
        text: Color32::from_gray(80),
        idle: ControlColors {
            fill: Color32::from_gray(230),
            box_fill: Color32::from_gray(230),
            border: Color32::TRANSPARENT,
            text: Color32::from_gray(60),
        },
        hovered: ControlColors {
            fill: Color32::from_gray(220),
            box_fill: Color32::from_gray(220),
            border: Color32::from_gray(105),
            text: Color32::BLACK,
        },
        pressed: ControlColors {
            fill: Color32::from_gray(165),
            box_fill: Color32::from_gray(165),
            border: Color32::BLACK,
            text: Color32::BLACK,
        },
        open: ControlColors {
            fill: Color32::from_gray(220),
            box_fill: Color32::from_gray(220),
            border: Color32::from_gray(160),
            text: Color32::BLACK,
        },
        accent: ACCENT,
        on_color: Color32::WHITE,
        info: INFO,
        success: SUCCESS,
        warning: WARNING,
        danger: DANGER,
        surface: None,
        selection: None,
        focus: None,
        control_border: None,
        weak_text: None,
        bar: None,
    };

    /// Dark theme.
    pub const DARK: Self = Self {
        dark: true,
        background: Color32::from_gray(27),
        field: Color32::from_gray(10),
        stripe: Color32::from_rgba_premultiplied(5, 5, 5, 0),
        code: Color32::from_gray(if cfg!(egui_ge_0_38) { 48 } else { 64 }),
        border: Color32::from_gray(60),
        text: Color32::from_gray(140),
        idle: ControlColors {
            fill: gray_037(50, 60),
            box_fill: Color32::from_gray(60),
            border: Color32::TRANSPARENT,
            text: gray_037(215, 180),
        },
        hovered: ControlColors {
            fill: gray_037(64, 70),
            box_fill: Color32::from_gray(70),
            border: Color32::from_gray(150),
            text: gray_037(245, 240),
        },
        pressed: ControlColors {
            fill: gray_037(40, 55),
            box_fill: Color32::from_gray(55),
            border: Color32::WHITE,
            text: Color32::WHITE,
        },
        open: ControlColors {
            fill: Color32::from_gray(45),
            box_fill: Color32::from_gray(27),
            border: Color32::from_gray(60),
            text: Color32::from_gray(210),
        },
        accent: ACCENT,
        on_color: Color32::WHITE,
        info: INFO,
        success: SUCCESS,
        warning: WARNING,
        danger: DANGER,
        surface: None,
        selection: None,
        focus: None,
        control_border: None,
        weak_text: None,
        bar: None,
    };

    /// Corporate theme: the light mode of the *ALTIA myApps* design system 0.8.0
    /// (<https://garage.altia.es/Laboratory/myDesignSystem>). The comments give the token each
    /// colour comes from.
    ///
    /// The status colours are the strong ones: they work both as text and as background of
    /// white text. The brand green is left out: the system reserves it for decoration.
    pub const CORPORATE: Self = Self {
        dark: false,
        background: Color32::from_rgb(0xF8, 0xF9, 0xFA), // background.page
        field: Color32::WHITE,                           // background.control
        stripe: Color32::WHITE,                          // background.surface
        code: Color32::from_rgb(0xEE, 0xEE, 0xEE),       // background.section
        border: Color32::from_rgb(0xDE, 0xE2, 0xE6),     // border.default
        text: Color32::from_rgb(0x37, 0x3A, 0x3C),       // text.default
        idle: ControlColors {
            fill: Color32::WHITE,                          // action.secondary.background
            box_fill: Color32::from_rgb(0xE9, 0xEC, 0xEF), // data.track
            border: Color32::from_rgb(0x18, 0x4B, 0xFF),   // action.secondary.border
            text: Color32::from_rgb(0x37, 0x3A, 0x3C),     // action.ghost.text
        },
        hovered: ControlColors {
            // action.ghost.background-hover over the page, opaque
            fill: Color32::from_rgb(0xEA, 0xEC, 0xEE),
            box_fill: Color32::from_rgb(0xDE, 0xE2, 0xE6), // border.default
            border: Color32::from_rgb(0x1D, 0x3E, 0xB6),   // action.primary.background-hover
            text: Color32::from_rgb(0x37, 0x3A, 0x3C),     // text.default
        },
        pressed: ControlColors {
            // action.ghost.background-pressed over the page, opaque
            fill: Color32::from_rgb(0xE1, 0xE4, 0xE6),
            box_fill: Color32::from_rgb(0xDE, 0xE2, 0xE6), // border.default
            border: Color32::from_rgb(0x13, 0x21, 0x53),   // border.focus
            text: Color32::from_rgb(0x37, 0x3A, 0x3C),     // text.default
        },
        open: ControlColors {
            fill: Color32::from_rgb(0xEA, 0xEC, 0xEE),
            box_fill: Color32::from_rgb(0xE9, 0xEC, 0xEF),
            border: Color32::from_rgb(0x18, 0x4B, 0xFF),
            text: Color32::from_rgb(0x37, 0x3A, 0x3C),
        },
        accent: Color32::from_rgb(0x18, 0x4B, 0xFF), // action.primary.background
        on_color: Color32::WHITE,                    // action.primary.text
        info: Color32::from_rgb(0x3D, 0x22, 0x4B),   // feedback.info.text
        success: Color32::from_rgb(0x19, 0x49, 0x0A), // feedback.success.text
        warning: Color32::from_rgb(0x66, 0x2F, 0x0A), // feedback.warning.text
        danger: Color32::from_rgb(0xC4, 0x00, 0x2C), // action.danger.background
        surface: Some(Color32::WHITE),               // background.surface
        selection: Some(SelectionColors {
            // background.selected: #184BFF at 12 %, premultiplied
            fill: Color32::from_rgba_premultiplied(3, 9, 31, 31),
            text: Color32::from_rgb(0x18, 0x4B, 0xFF), // text.selected
        }),
        focus: Some(Color32::from_rgb(0x13, 0x21, 0x53)), // border.focus
        // The one of the buttons (action.secondary.border) instead of border.control, so that
        // every control has the same.
        control_border: Some(Color32::from_rgb(0x18, 0x4B, 0xFF)),
        weak_text: Some(Color32::from_rgb(0x69, 0x6B, 0x6D)), // text.secondary
        bar: Some(BarColors {
            fill: Color32::from_rgb(0x18, 0x4B, 0xFF), // nav.background
            text: Color32::WHITE,                      // nav.text
            hovered: Color32::from_rgba_premultiplied(26, 26, 26, 26), // nav.item-hover
            selected: Color32::from_rgba_premultiplied(41, 41, 41, 41), // nav.item-selected
            divider: Color32::from_rgba_premultiplied(51, 51, 51, 51), // nav.divider
        }),
    };

    /// The egui colours of the theme, with the rounding and options common to all of them.
    fn visuals(&self) -> egui::Visuals {
        let mut v = if self.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        v.panel_fill = self.background;
        v.window_fill = self.surface.unwrap_or(self.background);
        v.window_stroke.color = self.border;
        v.extreme_bg_color = self.field;
        v.faint_bg_color = self.stripe;
        compat::set_code_color(&mut v, self.code);
        let selection = self.selection.unwrap_or(SelectionColors {
            fill: self.accent,
            text: self.on_color,
        });
        v.selection.bg_fill = selection.fill;
        v.selection.stroke = Stroke::new(1.0_f32, selection.text);
        compat::set_weak_text(&mut v, self.weak_text);
        v.hyperlink_color = self.accent;

        let w = &mut v.widgets;
        w.noninteractive.weak_bg_fill = self.background;
        w.noninteractive.bg_fill = self.background;
        w.noninteractive.bg_stroke.color = self.border;
        w.noninteractive.fg_stroke.color = self.text;
        for (state, colors) in [
            (&mut w.inactive, self.idle),
            (&mut w.hovered, self.hovered),
            (&mut w.active, self.pressed),
            (&mut w.open, self.open),
        ] {
            state.weak_bg_fill = colors.fill;
            state.bg_fill = colors.box_fill;
            state.bg_stroke.color = colors.border;
            state.fg_stroke.color = colors.text;
        }
        // egui leaves the outline of idle controls without width.
        if self.idle.border != Color32::TRANSPARENT {
            w.inactive.bg_stroke.width = 1.0;
        }

        compat::set_window_and_menu_radius(&mut v, compat::radius(10.0), compat::radius(8.0));
        // Pointing hand over everything clickable (buttons, combos, checkboxes, links…).
        v.interact_cursor = Some(CursorIcon::PointingHand);
        v.slider_trailing_fill = true;
        v.handle_shape = egui::style::HandleShape::Circle;
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            // Small radius: checkboxes must still look square, not like radio buttons.
            compat::set_widget_radius(w, compat::radius(WIDGET_ROUNDING));
        }
        v
    }
}

/// The light theme.
impl Default for Theme {
    fn default() -> Self {
        Self::LIGHT
    }
}

/// `true` is [`Theme::DARK`] and `false` is [`Theme::LIGHT`], for apps with a simple switch.
impl From<bool> for Theme {
    fn from(dark: bool) -> Self {
        if dark { Self::DARK } else { Self::LIGHT }
    }
}

impl From<&Theme> for Theme {
    fn from(theme: &Theme) -> Self {
        *theme
    }
}

/// Where the theme in use is stored in the context.
fn theme_id() -> egui::Id {
    compat::id("rust_ui::theme")
}

/// The theme in use: the last one passed to [`apply`], or the light one.
///
/// Use it to paint your own widgets, or for the status colours:
/// `theme::current(ui.ctx()).success`.
pub fn current(ctx: &egui::Context) -> Theme {
    ctx.data(|d| d.get_temp(theme_id())).unwrap_or_default()
}

// ---------------------------------------------------------------- Metrics

/// Inner padding of text fields and read-only fields.
pub const FIELD_MARGIN: Margin = compat::margin_xy(10.0, 7.0);
/// Line height of multi-line text fields (body text is 14 px).
pub const LINE_HEIGHT: f32 = 21.0;
/// Corner radius of buttons, fields, checkboxes…
pub const WIDGET_ROUNDING: f32 = 4.0;

// ---------------------------------------------------------------- Fonts

/// System UI fonts, in order of preference. The first one found becomes the main font.
const TEXT_FONTS: &[&str] = &[
    "C:/Windows/Fonts/segoeui.ttf",                  // Windows: Segoe UI
    "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf", // Ubuntu
    "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf", // Debian / Ubuntu
    "/usr/share/fonts/google-noto/NotoSans-Regular.ttf", // Fedora
    "/usr/share/fonts/noto/NotoSans-Regular.ttf",    // Arch
    "/usr/share/fonts/cantarell/Cantarell-VF.otf",   // GNOME
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", // generic
    "/usr/share/fonts/dejavu/DejaVuSans.ttf",
];
/// System monospace fonts, in order of preference.
const MONO_FONTS: &[&str] = &[
    "C:/Windows/Fonts/consola.ttf", // Windows: Consolas
    "/usr/share/fonts/truetype/ubuntu/UbuntuMono-R.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
    "/usr/share/fonts/dejavu/DejaVuSansMono.ttf",
];

/// Material Symbols Outlined (variable font, Apache-2.0), embedded in the binary.
const ICON_FONT: &[u8] = include_bytes!("../assets/fonts/MaterialSymbolsOutlined.ttf");

fn read_first(paths: &[&str]) -> Option<Vec<u8>> {
    paths.iter().find_map(|p| std::fs::read(p).ok())
}

/// Installs the fonts: the operating system's UI font (Segoe UI and Consolas on Windows;
/// Ubuntu, Noto, Cantarell or DejaVu on Linux) plus Material Symbols as a fallback, so
/// [`crate::icons`] can be mixed with text in any label or button.
///
/// If no system font is found egui's built-in fonts are kept. Call it once, when the app
/// is created (it rebuilds the font atlas).
pub fn load_fonts(ctx: &egui::Context) {
    use egui::{FontData, FontFamily};
    let mut fonts = egui::FontDefinitions::default();

    for (name, paths, family) in [
        ("system", TEXT_FONTS, FontFamily::Proportional),
        ("system-mono", MONO_FONTS, FontFamily::Monospace),
    ] {
        if let Some(bytes) = read_first(paths) {
            fonts
                .font_data
                .insert(name.into(), compat::font_data(FontData::from_owned(bytes)));
            fonts
                .families
                .entry(family)
                .or_default()
                .insert(0, name.into());
        }
    }

    // Scaled and lowered a little so icons line up with the text baseline.
    let icons = FontData::from_static(ICON_FONT).tweak(egui::FontTweak {
        scale: 1.15,
        y_offset_factor: 0.12,
        ..Default::default()
    });
    fonts
        .font_data
        .insert("material-symbols".into(), compat::font_data(icons));
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        // Right after the main font and before egui's emoji fonts.
        let list = fonts.families.entry(family).or_default();
        list.insert(1.min(list.len()), "material-symbols".into());
    }
    ctx.set_fonts(fonts);
}

// ---------------------------------------------------------------- Style

/// Prepares the context with the defaults: [`load_fonts`] and the light theme. Call it once,
/// when the app is created. An app with a single look needs nothing else.
pub fn init(ctx: &egui::Context) {
    load_fonts(ctx);
    apply(ctx, Theme::default());
}

/// Applies a theme: [`Theme::LIGHT`], [`Theme::DARK`] or your own. It also accepts a `bool`
/// (`true` = dark).
///
/// It fixes egui's theme (otherwise egui follows the OS theme and falls back to its own
/// style), sets the colours, spacing and text sizes, and switches the native title bar of the
/// current window to light or dark. Call it at start-up (or call [`init`]) and every time the
/// theme changes, not in every frame.
pub fn apply(ctx: &egui::Context, theme: impl Into<Theme>) {
    let theme = theme.into();
    ctx.data_mut(|d| d.insert_temp(theme_id(), theme));
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(system_theme(theme.dark)));
    crate::title_bar::set_colors(theme.bar);
    compat::set_style(ctx, theme.dark, theme.visuals(), |s| {
        let sp = &mut s.spacing;
        sp.item_spacing = egui::vec2(8.0, 8.0);
        sp.button_padding = egui::vec2(16.0, 8.0);
        sp.interact_size = egui::vec2(48.0, 34.0);
        sp.combo_width = 200.0;
        sp.icon_spacing = 8.0; // gap between a checkbox/radio and its text
        sp.icon_width = 18.0;
        sp.icon_width_inner = 10.0;
        sp.slider_width = 320.0;
        compat::set_slider_rail_height(sp, 6.0);
        sp.menu_margin = compat::margin_same(8.0);

        use egui::{FontId, TextStyle};
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(14.0));
        s.text_styles
            .insert(TextStyle::Button, FontId::proportional(14.0));
        s.text_styles
            .insert(TextStyle::Heading, FontId::proportional(19.0));
        s.text_styles
            .insert(TextStyle::Monospace, FontId::monospace(13.0));
        s.text_styles
            .insert(TextStyle::Small, FontId::proportional(11.0));
    });
}

/// The [`egui::SystemTheme`] that matches the light/dark mode, for native title bars.
pub(crate) fn system_theme(dark: bool) -> egui::SystemTheme {
    if dark {
        egui::SystemTheme::Dark
    } else {
        egui::SystemTheme::Light
    }
}

/// Frame for a panel that belongs to the app's bars (menu bar, side navigation): the usual one
/// of egui with the background of [`Theme::bar`], if the theme has it. Pass it to the panel's
/// `.frame(…)` and call [`bar_style`] first inside the panel.
pub fn bar_frame(ctx: &egui::Context) -> egui::Frame {
    let frame = egui::Frame::side_top_panel(&compat::style(ctx));
    match current(ctx).bar {
        Some(bar) => frame.fill(bar.fill),
        None => frame,
    }
}

/// Adapts the text and items of `ui` to the background of [`bar_frame`]. Call it first inside
/// the panel. Does nothing if the theme has no [`Theme::bar`]. Menus opened from the bar keep
/// the normal colours.
pub fn bar_style(ui: &mut egui::Ui) {
    let Some(bar) = current(ui.ctx()).bar else {
        return;
    };
    let v = ui.visuals_mut();
    v.selection.bg_fill = bar.selected;
    v.selection.stroke.color = bar.text;
    v.hyperlink_color = bar.text;
    compat::set_weak_text(v, Some(bar.text));
    let w = &mut v.widgets;
    w.noninteractive.fg_stroke.color = bar.text;
    w.noninteractive.bg_stroke.color = bar.divider;
    for (state, fill) in [
        (&mut w.inactive, Color32::TRANSPARENT),
        (&mut w.hovered, bar.hovered),
        (&mut w.active, bar.selected),
        (&mut w.open, bar.selected),
    ] {
        state.weak_bg_fill = fill;
        state.bg_fill = fill;
        state.bg_stroke = Stroke::NONE;
        state.fg_stroke.color = bar.text;
    }
}

/// Runs `add` without the outline that some themes give to idle controls, for widgets that
/// paint their own border or need none.
pub(crate) fn without_idle_outline<R>(
    ui: &mut egui::Ui,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let outline = ui.visuals().widgets.inactive.bg_stroke;
    if outline.width == 0.0 {
        return add(ui);
    }
    ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
    let result = add(ui);
    ui.visuals_mut().widgets.inactive.bg_stroke = outline;
    result
}

/// Border of a text field in its current state. In themes with [`Theme::control_border`] it
/// changes on hover like the one of the buttons, and it is thicker when focused, as its colour
/// at rest may already be strong.
pub(crate) fn input_border(ui: &egui::Ui, response: &egui::Response) -> Stroke {
    let w = &ui.visuals().widgets;
    let theme = current(ui.ctx());
    let own = theme.control_border;
    if response.has_focus() {
        let width = if own.is_some() { 2.0_f32 } else { 1.0 };
        return Stroke::new(width, theme.focus.unwrap_or(theme.accent));
    }
    let color = match (own, response.hovered()) {
        (Some(_), true) => theme.hovered.border,
        (Some(color), false) => color,
        (None, true) => w.hovered.fg_stroke.color.gamma_multiply(0.5),
        (None, false) => w.noninteractive.bg_stroke.color,
    };
    Stroke::new(1.0_f32, color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_sets_theme_and_metrics() {
        let ctx = egui::Context::default();
        apply(&ctx, false);
        #[cfg(egui_ge_0_29)]
        assert_eq!(ctx.theme(), egui::Theme::Light);
        assert!(!compat::style(&ctx).visuals.dark_mode);
        assert_eq!(compat::style(&ctx).spacing.interact_size.y, 34.0);
        apply(&ctx, true);
        #[cfg(egui_ge_0_29)]
        assert_eq!(ctx.theme(), egui::Theme::Dark);
        assert!(compat::style(&ctx).visuals.dark_mode);
        assert_eq!(compat::style(&ctx).visuals.selection.bg_fill, ACCENT);
    }

    /// egui's own colours with the rust-ui changes, as they were before `Theme` existed.
    fn egui_visuals(dark: bool) -> egui::Visuals {
        let mut v = Theme::from(dark).visuals();
        let base = if dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        v.panel_fill = base.panel_fill;
        v.window_fill = base.window_fill;
        v.window_stroke = base.window_stroke;
        v.extreme_bg_color = base.extreme_bg_color;
        v.faint_bg_color = base.faint_bg_color;
        compat::copy_code_color(&mut v, &base);
        v.widgets = base.widgets;
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            compat::set_widget_radius(w, compat::radius(WIDGET_ROUNDING));
        }
        v
    }

    #[test]
    fn built_in_themes_match_egui_colors() {
        for dark in [false, true] {
            assert_eq!(Theme::from(dark).visuals(), egui_visuals(dark));
        }
    }

    /// WCAG contrast ratio of two opaque colours.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let luminance = |c: Color32| {
            let c = egui::Rgba::from(c);
            0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b()
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn corporate_theme_is_readable_and_selects_with_a_tint() {
        let t = Theme::CORPORATE;
        for fill in [t.accent, t.info, t.success, t.warning, t.danger] {
            assert!(contrast(t.on_color, fill) >= 4.5, "text on {fill:?}");
            assert!(contrast(fill, t.background) >= 4.5, "{fill:?} as text");
        }
        for text in [t.text, t.weak_text.unwrap()] {
            assert!(contrast(text, t.background) >= 4.5, "{text:?}");
        }
        assert!(contrast(t.control_border.unwrap(), t.background) >= 3.0);
        let v = t.visuals();
        assert_ne!(v.selection.bg_fill, t.accent);
        assert_eq!(v.selection.stroke.color, t.accent);
        assert_eq!(v.window_fill, Color32::WHITE);
        let bar = t.bar.unwrap();
        assert!(contrast(bar.text, bar.fill) >= 4.5);
    }

    #[test]
    fn bars_change_only_in_themes_that_define_them() {
        for (theme, fill) in [
            (Theme::LIGHT, Theme::LIGHT.background),
            (Theme::CORPORATE, Theme::CORPORATE.bar.unwrap().fill),
        ] {
            let ctx = egui::Context::default();
            apply(&ctx, theme);
            assert_eq!(bar_frame(&ctx).fill, fill);
            compat::run_in_panel(&ctx, |ui| {
                let before = ui.visuals().clone();
                bar_style(ui);
                assert_eq!(*ui.visuals() == before, theme.bar.is_none());
            });
        }
    }

    #[test]
    fn light_is_the_default() {
        let ctx = egui::Context::default();
        assert_eq!(current(&ctx), Theme::LIGHT, "before applying anything");
        init(&ctx);
        assert_eq!(current(&ctx), Theme::LIGHT);
        assert!(!compat::style(&ctx).visuals.dark_mode);
    }

    #[test]
    fn custom_theme_reaches_egui_and_the_widgets() {
        let red = Color32::from_rgb(200, 0, 0);
        let custom = Theme {
            accent: red,
            background: Color32::from_rgb(1, 2, 3),
            ..Theme::DARK
        };
        let ctx = egui::Context::default();
        apply(&ctx, custom);
        assert_eq!(current(&ctx), custom);
        let style = compat::style(&ctx);
        assert_eq!(style.visuals.selection.bg_fill, red);
        assert_eq!(style.visuals.panel_fill, custom.background);
        let by_ref: &Theme = &Theme::LIGHT;
        apply(&ctx, by_ref);
        assert_eq!(current(&ctx), Theme::LIGHT);
    }

    #[test]
    fn load_fonts_registers_icon_font() {
        let ctx = egui::Context::default();
        load_fonts(&ctx);
        // Fonts are applied at the start of the next pass.
        crate::compat::run(&ctx, Default::default(), |_| {});
        #[cfg(egui_ge_0_33)]
        let has = ctx.fonts_mut(|f| f.has_glyph(&egui::FontId::proportional(14.0), '\u{e161}'));
        #[cfg(not(egui_ge_0_33))]
        let has = ctx.fonts(|f| f.has_glyph(&egui::FontId::proportional(14.0), '\u{e161}'));
        assert!(has, "Material Symbols glyph SAVE should be available");
    }
}
