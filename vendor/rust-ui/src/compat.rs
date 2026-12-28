//! Small adapters over the egui API differences between 0.25 and 0.38.
//!
//! `build.rs` sets an `egui_ge_0_NN` cfg flag for every minor version at or below the one in
//! use; the rest of the crate calls these helpers instead of the changed egui items.

use egui::{Color32, Margin, Painter, Rect, Stroke, Ui};

/// Corner radius type: `Rounding` (f32) before 0.31, `CornerRadius` (u8) since.
#[cfg(egui_ge_0_31)]
pub type Radius = egui::CornerRadius;
/// Corner radius type: `Rounding` (f32) before 0.31, `CornerRadius` (u8) since.
#[cfg(not(egui_ge_0_31))]
pub type Radius = egui::Rounding;

/// Radius from its four corners (north-west, north-east, south-west, south-east).
pub fn radius4(nw: f32, ne: f32, sw: f32, se: f32) -> Radius {
    #[cfg(egui_ge_0_31)]
    let r = {
        let c = |v: f32| v.round().clamp(0.0, 255.0) as u8;
        Radius {
            nw: c(nw),
            ne: c(ne),
            sw: c(sw),
            se: c(se),
        }
    };
    #[cfg(not(egui_ge_0_31))]
    let r = Radius { nw, ne, sw, se };
    r
}

/// Same radius on every corner.
pub fn radius(r: f32) -> Radius {
    radius4(r, r, r, r)
}

/// North-west and north-east radius of `r`, as `f32`.
pub fn top_radius(r: Radius) -> (f32, f32) {
    #[cfg(egui_ge_0_31)]
    let r = (f32::from(r.nw), f32::from(r.ne));
    #[cfg(not(egui_ge_0_31))]
    let r = (r.nw, r.ne);
    r
}

/// Margin from its four sides. `const`, so it can build constants. Since 0.31 the sides are
/// whole `i8` pixels.
pub const fn margin(left: f32, right: f32, top: f32, bottom: f32) -> Margin {
    #[cfg(egui_ge_0_31)]
    let m = Margin {
        left: left as i8,
        right: right as i8,
        top: top as i8,
        bottom: bottom as i8,
    };
    #[cfg(not(egui_ge_0_31))]
    let m = Margin {
        left,
        right,
        top,
        bottom,
    };
    m
}

/// Same margin on every side.
pub const fn margin_same(m: f32) -> Margin {
    margin(m, m, m, m)
}

/// Horizontal margin `x` on the left and right, vertical margin `y` on the top and bottom.
pub const fn margin_xy(x: f32, y: f32) -> Margin {
    margin(x, x, y, y)
}

/// Rounding of a widget style.
pub fn widget_radius(w: &egui::style::WidgetVisuals) -> Radius {
    #[cfg(egui_ge_0_31)]
    let r = w.corner_radius;
    #[cfg(not(egui_ge_0_31))]
    let r = w.rounding;
    r
}

/// Sets the rounding of a widget style.
pub fn set_widget_radius(w: &mut egui::style::WidgetVisuals, r: Radius) {
    #[cfg(egui_ge_0_31)]
    {
        w.corner_radius = r;
    }
    #[cfg(not(egui_ge_0_31))]
    {
        w.rounding = r;
    }
}

/// Rounding of windows.
pub fn window_radius(v: &egui::Visuals) -> Radius {
    #[cfg(egui_ge_0_31)]
    let r = v.window_corner_radius;
    #[cfg(not(egui_ge_0_31))]
    let r = v.window_rounding;
    r
}

/// Sets the rounding of windows and of menus/popups.
pub fn set_window_and_menu_radius(v: &mut egui::Visuals, window: Radius, menu: Radius) {
    #[cfg(egui_ge_0_31)]
    {
        v.window_corner_radius = window;
        v.menu_corner_radius = menu;
    }
    #[cfg(not(egui_ge_0_31))]
    {
        v.window_rounding = window;
        v.menu_rounding = menu;
    }
}

/// Outline of `rect`, centred on its edge (the pre-0.31 behaviour).
pub fn rect_stroke(painter: &Painter, rect: Rect, r: Radius, stroke: Stroke) {
    #[cfg(egui_ge_0_31)]
    painter.rect_stroke(rect, r, stroke, egui::StrokeKind::Middle);
    #[cfg(not(egui_ge_0_31))]
    painter.rect_stroke(rect, r, stroke);
}

/// Filled rectangle with an outline centred on its edge.
pub fn rect(painter: &Painter, rect: Rect, r: Radius, fill: Color32, stroke: Stroke) {
    #[cfg(egui_ge_0_31)]
    painter.rect(rect, r, fill, stroke, egui::StrokeKind::Middle);
    #[cfg(not(egui_ge_0_31))]
    painter.rect(rect, r, fill, stroke);
}

/// Frame with no fill, stroke or margin.
pub fn frame() -> egui::Frame {
    #[cfg(egui_ge_0_31)]
    let f = egui::Frame::new();
    #[cfg(not(egui_ge_0_31))]
    let f = egui::Frame::none();
    f
}

/// Sets the rounding of a frame.
pub fn frame_radius(f: egui::Frame, r: Radius) -> egui::Frame {
    #[cfg(egui_ge_0_31)]
    let f = f.corner_radius(r);
    #[cfg(not(egui_ge_0_31))]
    let f = f.rounding(r);
    f
}

/// Closes the menu (or popup) that contains `ui`.
pub fn close_menu(ui: &mut Ui) {
    #[cfg(egui_ge_0_32)]
    ui.close();
    #[cfg(not(egui_ge_0_32))]
    ui.close_menu();
}

/// Sets the rounding of a progress bar.
pub fn progress_radius(bar: egui::ProgressBar, r: Radius) -> egui::ProgressBar {
    #[cfg(egui_ge_0_31)]
    let bar = bar.corner_radius(r);
    #[cfg(not(egui_ge_0_31))]
    let bar = bar.rounding(r);
    bar
}

/// Hashable value usable as an id or id salt (egui 0.35+ also needs `Debug`).
pub trait IdSource: std::hash::Hash + std::fmt::Debug {}
impl<T: std::hash::Hash + std::fmt::Debug> IdSource for T {}

/// Globally unique id from `source`.
pub fn id(source: impl IdSource) -> egui::Id {
    #[cfg(egui_ge_0_37)]
    let id = egui::Id::unique(source);
    #[cfg(not(egui_ge_0_37))]
    let id = egui::Id::new(source);
    id
}

/// Global style of the context.
pub fn style(ctx: &egui::Context) -> std::sync::Arc<egui::Style> {
    #[cfg(egui_ge_0_34)]
    let s = ctx.global_style();
    #[cfg(not(egui_ge_0_34))]
    let s = ctx.style();
    s
}

/// Area of the window available to the app.
pub fn screen_rect(ctx: &egui::Context) -> Rect {
    #[cfg(egui_ge_0_33)]
    let r = ctx.content_rect();
    #[cfg(not(egui_ge_0_33))]
    let r = ctx.screen_rect();
    r
}

/// Number of passes run so far (frames before 0.29).
pub fn pass_nr(ctx: &egui::Context) -> u64 {
    #[cfg(egui_ge_0_29)]
    let n = ctx.cumulative_pass_nr();
    #[cfg(not(egui_ge_0_29))]
    let n = ctx.frame_nr();
    n
}

/// Accessibility role (`WidgetType` before 0.37).
#[cfg(egui_ge_0_37)]
pub type Role = egui::Role;
/// Accessibility role (`WidgetType` before 0.37).
#[cfg(not(egui_ge_0_37))]
pub type Role = egui::WidgetType;

/// The roles rust-ui declares.
pub mod role {
    use super::Role;
    /// Push button.
    pub const BUTTON: Role = Role::Button;
    /// Static text.
    pub const LABEL: Role = Role::Label;
    /// On/off control.
    #[cfg(egui_ge_0_37)]
    pub const CHECKBOX: Role = Role::CheckBox;
    /// On/off control.
    #[cfg(not(egui_ge_0_37))]
    pub const CHECKBOX: Role = Role::Checkbox;
    /// One tab of a tab strip: a selectable button, as egui's own selectable labels (so
    /// rust-testing reports `SelectableLabel` in every version).
    #[cfg(egui_ge_0_37)]
    pub const TAB: Role = Role::Button;
    /// One tab of a tab strip.
    #[cfg(not(egui_ge_0_37))]
    pub const TAB: Role = Role::SelectableLabel;
    /// Busy or progress indicator (no such type before 0.27).
    #[cfg(egui_ge_0_27)]
    pub const PROGRESS: Role = Role::ProgressIndicator;
    /// Busy or progress indicator (no such type before 0.27).
    #[cfg(not(egui_ge_0_27))]
    pub const PROGRESS: Role = Role::Other;
}

/// Widget description with a text.
pub fn labeled(role: Role, enabled: bool, label: impl ToString) -> egui::WidgetInfo {
    #[cfg(egui_ge_0_28)]
    let info = egui::WidgetInfo::labeled(role, enabled, label);
    #[cfg(not(egui_ge_0_28))]
    let info = {
        let _ = enabled;
        egui::WidgetInfo::labeled(role, label)
    };
    info
}

/// Widget description with a text and a selected state.
pub fn selected(
    role: Role,
    enabled: bool,
    selected: bool,
    label: impl ToString,
) -> egui::WidgetInfo {
    #[cfg(egui_ge_0_28)]
    let info = egui::WidgetInfo::selected(role, enabled, selected, label);
    #[cfg(not(egui_ge_0_28))]
    let info = {
        let _ = enabled;
        egui::WidgetInfo::selected(role, selected, label)
    };
    info
}

/// Animation of a boolean that reacts at once when it turns on.
pub fn animate_bool(ctx: &egui::Context, id: egui::Id, value: bool) -> f32 {
    #[cfg(egui_ge_0_28)]
    let t = ctx.animate_bool_responsive(id, value);
    #[cfg(not(egui_ge_0_28))]
    let t = ctx.animate_bool(id, value);
    t
}

/// Combo box identified by `id_salt`.
#[cfg(egui_ge_0_37)]
pub fn combo_box(id_salt: impl IdSource) -> egui::ComboBox<'static> {
    egui::ComboBox::from_id_salt(id_salt)
}
/// Combo box identified by `id_salt`.
#[cfg(not(egui_ge_0_37))]
pub fn combo_box(id_salt: impl IdSource) -> egui::ComboBox {
    #[cfg(egui_ge_0_29)]
    let c = egui::ComboBox::from_id_salt(id_salt);
    #[cfg(not(egui_ge_0_29))]
    let c = egui::ComboBox::from_id_source(id_salt);
    c
}

/// Limits the values of a drag value.
pub fn drag_range<'a>(
    d: egui::DragValue<'a>,
    range: std::ops::RangeInclusive<f32>,
) -> egui::DragValue<'a> {
    #[cfg(egui_ge_0_28)]
    let d = d.range(range);
    #[cfg(not(egui_ge_0_28))]
    let d = d.clamp_range(range);
    d
}

/// Runs `add_contents` in a child `Ui` placed in `rect` with `layout`. With `allocate` the
/// parent also reserves `rect` (it must be reserved already otherwise).
pub fn child_ui<R>(
    ui: &mut Ui,
    rect: Rect,
    layout: egui::Layout,
    allocate: bool,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    #[cfg(egui_ge_0_29)]
    let r = {
        let builder = egui::UiBuilder::new().max_rect(rect).layout(layout);
        if allocate {
            ui.scope_builder(builder, add_contents).inner
        } else {
            add_contents(&mut ui.new_child(builder))
        }
    };
    #[cfg(not(egui_ge_0_29))]
    let r = {
        #[cfg(egui_ge_0_28)]
        let mut child = ui.child_ui(rect, layout, None);
        #[cfg(not(egui_ge_0_28))]
        let mut child = ui.child_ui(rect, layout);
        let r = add_contents(&mut child);
        if allocate {
            ui.allocate_rect(rect, egui::Sense::hover());
        }
        r
    };
    r
}

/// Label whose text can be selected and copied (plain label before 0.26).
pub fn selectable_label(label: egui::Label) -> egui::Label {
    #[cfg(egui_ge_0_26)]
    let label = label.selectable(true);
    label
}

/// Label whose text cannot be selected, so dragging it moves the window.
pub fn unselectable_label(label: egui::Label) -> egui::Label {
    #[cfg(egui_ge_0_26)]
    let label = label.selectable(false);
    label
}

/// Selected character range of a text edit state.
pub fn char_range(state: &egui::text_edit::TextEditState) -> Option<egui::text::CCursorRange> {
    #[cfg(egui_ge_0_26)]
    let r = state.cursor.char_range();
    #[cfg(not(egui_ge_0_26))]
    let r = state.ccursor_range();
    r
}

/// Sets the selected character range of a text edit state.
pub fn set_char_range(
    state: &mut egui::text_edit::TextEditState,
    r: Option<egui::text::CCursorRange>,
) {
    #[cfg(egui_ge_0_26)]
    state.cursor.set_char_range(r);
    #[cfg(not(egui_ge_0_26))]
    state.set_ccursor_range(r);
}

/// Character index of a cursor.
pub fn cursor_index(c: egui::text::CCursor) -> usize {
    #[cfg(egui_ge_0_35)]
    let i = c.index.0;
    #[cfg(not(egui_ge_0_35))]
    let i = c.index;
    i
}

/// Font data in the form `FontDefinitions::font_data` stores it.
#[cfg(egui_ge_0_30)]
pub fn font_data(f: egui::FontData) -> std::sync::Arc<egui::FontData> {
    std::sync::Arc::new(f)
}
/// Font data in the form `FontDefinitions::font_data` stores it.
#[cfg(not(egui_ge_0_30))]
pub fn font_data(f: egui::FontData) -> egui::FontData {
    f
}

/// Sets the visuals of the given mode and applies `tweak` to the style. Before 0.29 egui has
/// a single style, which is replaced.
pub fn set_style(
    ctx: &egui::Context,
    dark: bool,
    visuals: egui::Visuals,
    tweak: impl Fn(&mut egui::Style),
) {
    #[cfg(egui_ge_0_29)]
    {
        let theme = if dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        };
        ctx.set_theme(theme);
        ctx.set_visuals_of(theme, visuals);
        ctx.all_styles_mut(tweak);
    }
    #[cfg(not(egui_ge_0_29))]
    {
        let _ = dark;
        ctx.set_visuals(visuals);
        ctx.style_mut(tweak);
    }
}

/// Draw order of a window (always the middle layer before 0.28).
pub fn window_order(w: egui::Window<'_>, order: egui::Order) -> egui::Window<'_> {
    #[cfg(egui_ge_0_28)]
    let w = w.order(order);
    #[cfg(not(egui_ge_0_28))]
    let _ = order;
    w
}

/// Gives a table an id, so several tables can share a `Ui` (no effect before 0.29).
pub fn table_id<'a>(
    t: egui_extras::TableBuilder<'a>,
    id_salt: impl IdSource,
) -> egui_extras::TableBuilder<'a> {
    #[cfg(egui_ge_0_29)]
    let t = t.id_salt(id_salt);
    #[cfg(not(egui_ge_0_29))]
    let _ = id_salt;
    t
}

/// Height of a text row in `font`.
pub fn row_height(ui: &Ui, font: &egui::FontId) -> f32 {
    #[cfg(egui_ge_0_33)]
    let h = ui.ctx().fonts_mut(|f| f.row_height(font));
    #[cfg(not(egui_ge_0_33))]
    let h = ui.fonts(|f| f.row_height(font));
    h
}

/// Lays out a text job.
pub fn layout_job(ui: &Ui, job: egui::text::LayoutJob) -> std::sync::Arc<egui::Galley> {
    #[cfg(egui_ge_0_33)]
    let g = ui.ctx().fonts_mut(|f| f.layout_job(job));
    #[cfg(not(egui_ge_0_33))]
    let g = ui.fonts(|f| f.layout_job(job));
    g
}

/// The `Response` of a text edit.
#[cfg(egui_ge_0_34)]
pub fn text_edit_response(output: egui::text_edit::TextEditOutput) -> egui::Response {
    output.response.response
}
/// The `Response` of a text edit.
#[cfg(not(egui_ge_0_34))]
pub fn text_edit_response(output: egui::text_edit::TextEditOutput) -> egui::Response {
    output.response
}

/// Shows a central panel with `frame` in a native window (an immediate viewport) and
/// `content` inside it.
pub fn show_viewport(
    ctx: &egui::Context,
    viewport: egui::ViewportId,
    builder: egui::ViewportBuilder,
    frame: egui::Frame,
    mut content: impl FnMut(&mut Ui),
) {
    #[cfg(egui_ge_0_34)]
    ctx.show_viewport_immediate(viewport, builder, |root, _class| {
        central_panel(
            egui::CentralPanel::default().frame(frame),
            root,
            &mut content,
        );
    });
    #[cfg(not(egui_ge_0_34))]
    ctx.show_viewport_immediate(viewport, builder, |ctx, _class| {
        egui::CentralPanel::default()
            .frame(frame)
            .show(ctx, &mut content);
    });
}

/// Shows a central panel inside the root `Ui` of a viewport.
#[cfg(egui_ge_0_34)]
fn central_panel(panel: egui::CentralPanel, root: &mut Ui, content: impl FnOnce(&mut Ui)) {
    #[cfg(egui_ge_0_35)]
    panel.show(root, content);
    #[cfg(not(egui_ge_0_35))]
    panel.show_inside(root, content);
}

/// Runs `content` in a central panel of one pass of a headless context (tests).
#[cfg(test)]
pub fn run_in_panel(ctx: &egui::Context, content: impl FnOnce(&mut Ui)) {
    let mut content = Some(content);
    #[cfg(egui_ge_0_34)]
    finish(ctx.run_ui(Default::default(), |root| {
        if let Some(f) = content.take() {
            central_panel(egui::CentralPanel::default(), root, f);
        }
    }));
    #[cfg(not(egui_ge_0_34))]
    run(ctx, Default::default(), |ctx| {
        if let Some(f) = content.take() {
            egui::CentralPanel::default().show(ctx, f);
        }
    });
}

/// Makes labels ignore the mouse, so clicks on them reach what is below. Before egui 0.26 they
/// always do.
pub fn click_through_labels(ui: &mut Ui) {
    #[cfg(egui_ge_0_26)]
    {
        ui.style_mut().interaction.selectable_labels = false;
    }
    #[cfg(not(egui_ge_0_26))]
    let _ = ui;
}

/// Runs one pass of a headless context (tests).
#[cfg(test)]
#[allow(unused_mut)]
pub fn run(ctx: &egui::Context, input: egui::RawInput, mut f: impl FnMut(&egui::Context)) {
    #[cfg(egui_ge_0_37)]
    finish(ctx.run_pass(input, f));
    #[cfg(all(egui_ge_0_34, not(egui_ge_0_37)))]
    finish(ctx.run_ui(input, |ui| f(ui.ctx())));
    #[cfg(not(egui_ge_0_34))]
    finish(ctx.run(input, |ctx| f(ctx)));
}

/// Discards the output of a test pass (newer egui panics on unapplied texture changes).
#[cfg(test)]
fn finish(mut output: egui::FullOutput) {
    output.textures_delta.clear();
}

/// Visible frame of a text edit from its response rectangle. Depending on the egui version
/// the response covers only the text area (`inner_width` wide) or the whole frame; in the
/// first case the frame adds `margin`.
pub fn text_edit_frame(response_rect: Rect, inner_width: f32, margin: Margin) -> Rect {
    if response_rect.width() > inner_width + 0.5 {
        response_rect
    } else {
        Rect::from_min_max(
            response_rect.min - margin.left_top(),
            response_rect.max + margin.right_bottom(),
        )
    }
}

/// Label cut with an ellipsis when it does not fit.
pub fn truncate(label: egui::Label) -> egui::Label {
    #[cfg(egui_ge_0_28)]
    let label = label.truncate();
    #[cfg(not(egui_ge_0_28))]
    let label = label.truncate(true);
    label
}

/// Label that wraps onto several lines.
pub fn wrap(label: egui::Label) -> egui::Label {
    #[cfg(egui_ge_0_28)]
    let label = label.wrap();
    #[cfg(not(egui_ge_0_28))]
    let label = label.wrap(true);
    label
}

/// Context menu (right click) of a response.
pub fn context_menu(response: &egui::Response, add_contents: impl FnOnce(&mut Ui)) {
    #[cfg(egui_ge_0_26)]
    let _ = response.context_menu(add_contents);
    #[cfg(not(egui_ge_0_26))]
    let _ = response.clone().context_menu(add_contents);
}

/// Inner padding of a text edit (symmetric before 0.27, from the left and top sides).
pub fn text_edit_margin(edit: egui::TextEdit<'_>, margin: Margin) -> egui::TextEdit<'_> {
    #[cfg(egui_ge_0_27)]
    let edit = edit.margin(margin);
    #[cfg(not(egui_ge_0_27))]
    let edit = edit.margin(margin.left_top());
    edit
}

/// Maximum height of a combo box list (egui's default before 0.26).
#[cfg(egui_ge_0_37)]
pub fn combo_height(combo: egui::ComboBox<'static>, height: f32) -> egui::ComboBox<'static> {
    combo.height(height)
}
/// Maximum height of a combo box list (egui's default before 0.26).
#[cfg(not(egui_ge_0_37))]
pub fn combo_height(combo: egui::ComboBox, height: f32) -> egui::ComboBox {
    #[cfg(egui_ge_0_26)]
    let combo = combo.height(height);
    #[cfg(not(egui_ge_0_26))]
    let _ = height;
    combo
}

/// Thickness of the slider rail (fixed before 0.27).
pub fn set_slider_rail_height(spacing: &mut egui::style::Spacing, height: f32) {
    #[cfg(egui_ge_0_27)]
    {
        spacing.slider_rail_height = height;
    }
    #[cfg(not(egui_ge_0_27))]
    let _ = (spacing, height);
}

/// Wrapping argument of `WidgetText::into_galley` that keeps the text on one line.
#[cfg(egui_ge_0_28)]
pub fn no_wrap() -> egui::TextWrapMode {
    egui::TextWrapMode::Extend
}
/// Wrapping argument of `WidgetText::into_galley` that keeps the text on one line.
#[cfg(not(egui_ge_0_28))]
pub fn no_wrap() -> bool {
    false
}

/// Background of inline code.
pub fn set_code_color(v: &mut egui::Visuals, color: Color32) {
    #[cfg(egui_ge_0_38)]
    {
        v.code.bg_color = color;
    }
    #[cfg(not(egui_ge_0_38))]
    {
        v.code_bg_color = color;
    }
}

/// Copies the background of inline code (tests).
#[cfg(test)]
pub fn copy_code_color(to: &mut egui::Visuals, from: &egui::Visuals) {
    #[cfg(egui_ge_0_38)]
    let color = from.code.bg_color;
    #[cfg(not(egui_ge_0_38))]
    let color = from.code_bg_color;
    set_code_color(to, color);
}

/// Colour of weak text; `None` derives it from the normal one. No effect before egui 0.32.
pub fn set_weak_text(v: &mut egui::Visuals, color: Option<egui::Color32>) {
    #[cfg(egui_ge_0_32)]
    {
        v.weak_text_color = color;
    }
    #[cfg(not(egui_ge_0_32))]
    let _ = (v, color);
}
