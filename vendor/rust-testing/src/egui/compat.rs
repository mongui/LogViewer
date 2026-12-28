//! Differences between the supported eframe/egui versions (0.29 – 0.38).
//!
//! Everything version-specific lives here, behind the `egui_ge_NN` cfgs
//! emitted by `build.rs` (`egui_ge_33` = egui 0.33 or newer).

use std::sync::{Arc, mpsc};

use crate::eframe::egui::{self, Context, Event, LayerId, Rect, Sense, ViewportId, WidgetInfo, output::OutputEvent};

const NAME: &str = "rust_testing";

/// Runs `f` at the start of every pass (of every viewport).
pub fn on_begin_pass(ctx: &Context, f: impl Fn(&Context) + Send + Sync + 'static) {
    #[cfg(not(egui_ge_34))]
    ctx.on_begin_pass(NAME, Arc::new(move |ctx: &Context| f(ctx)));
    #[cfg(egui_ge_34)]
    ctx.on_begin_pass(NAME, Arc::new(move |ui: &mut egui::Ui| f(ui.ctx())));
}

/// Runs `f` at the end of every pass (of every viewport), before egui paints
/// its debug overlays.
pub fn on_end_pass(ctx: &Context, f: impl Fn(&Context) + Send + Sync + 'static) {
    #[cfg(not(egui_ge_34))]
    ctx.on_end_pass(NAME, Arc::new(move |ctx: &Context| f(ctx)));
    #[cfg(egui_ge_34)]
    ctx.on_end_pass(NAME, Arc::new(move |ui: &mut egui::Ui| f(ui.ctx())));
}

/// Switches egui's `show_interactive_widgets` debug option, which makes it
/// keep every widget's `WidgetInfo`.
pub fn debug_widget_info(ctx: &Context, on: bool) {
    #[cfg(egui_ge_34)]
    ctx.global_style_mut(|s| s.debug.show_interactive_widgets = on);
    #[cfg(not(egui_ge_34))]
    ctx.style_mut(|s| s.debug.show_interactive_widgets = on);
}

/// Hook on the raw input of every viewport. Returns `false` when this egui
/// version has no such hook: then only the root viewport's input can be
/// hooked, through `eframe::App::raw_input_hook`.
#[cfg_attr(not(egui_ge_33), allow(unused_variables))]
pub fn install_input_hook(ctx: &Context, f: impl Fn(&mut egui::RawInput) + Send + Sync + 'static) -> bool {
    #[cfg(egui_ge_33)]
    {
        struct InputHook<F>(F);
        impl<F: Fn(&mut egui::RawInput) + Send + Sync + 'static> egui::Plugin for InputHook<F> {
            fn debug_name(&self) -> &'static str {
                NAME
            }
            #[cfg(not(egui_ge_35))]
            fn input_hook(&mut self, input: &mut egui::RawInput) {
                (self.0)(input)
            }
            #[cfg(egui_ge_35)]
            fn input_hook(&mut self, _ctx: &Context, input: &mut egui::RawInput) {
                (self.0)(input)
            }
        }
        ctx.add_plugin(InputHook(f));
        true
    }
    #[cfg(not(egui_ge_33))]
    false
}

/// Area of the current viewport available to the UI.
pub fn screen_rect(ctx: &Context) -> Rect {
    #[cfg(egui_ge_33)]
    return ctx.content_rect();
    #[cfg(not(egui_ge_33))]
    ctx.screen_rect()
}

/// Converts a rectangle in layer coordinates to window coordinates.
pub fn to_global(ctx: &Context, layer: LayerId, rect: Rect) -> Rect {
    #[cfg(egui_ge_30)]
    let t = ctx.layer_transform_to_global(layer);
    #[cfg(not(egui_ge_30))]
    let t = ctx.memory(|m| m.layer_transforms.get(&layer).copied());
    match t {
        Some(t) => t * rect,
        None => rect,
    }
}

/// (click, drag, focusable)
pub fn sense(s: &Sense) -> (bool, bool, bool) {
    #[cfg(egui_ge_31)]
    return (s.senses_click(), s.senses_drag(), s.is_focusable());
    #[cfg(not(egui_ge_31))]
    (s.click, s.drag, s.focusable)
}

/// Output of the current pass: widget events, characters copied to the
/// clipboard and the URL to open, if any.
pub fn output(ctx: &Context) -> (Vec<OutputEvent>, Option<usize>, Option<String>) {
    ctx.output(|o| {
        #[cfg(egui_ge_31)]
        {
            let mut copied = None;
            let mut url = None;
            for c in &o.commands {
                match c {
                    egui::OutputCommand::CopyText(t) => copied = Some(t.chars().count()),
                    egui::OutputCommand::OpenUrl(u) => url = Some(u.url.clone()),
                    _ => {}
                }
            }
            (o.events.clone(), copied, url)
        }
        #[cfg(not(egui_ge_31))]
        {
            let copied = (!o.copied_text.is_empty()).then(|| o.copied_text.chars().count());
            (o.events.clone(), copied, o.open_url.as_ref().map(|u| u.url.clone()))
        }
    })
}

pub type Image = Arc<egui::ColorImage>;

/// Asks for a screenshot of `vp`. Newer versions deliver it to a callback
/// (sent on `tx`); older ones as an input event: then the sender is returned
/// to be matched with [`screenshot_event`].
pub fn request_screenshot(ctx: &Context, vp: ViewportId, tx: mpsc::Sender<Image>) -> Option<mpsc::Sender<Image>> {
    #[cfg(egui_ge_37)]
    {
        let c = ctx.clone();
        let cb = egui::ScreenshotCallback::new(move |img| {
            let _ = tx.send(img);
            c.request_repaint_of(vp);
        });
        ctx.send_viewport_cmd_to(vp, egui::ViewportCommand::Screenshot(cb));
        None
    }
    #[cfg(all(egui_ge_30, not(egui_ge_37)))]
    {
        ctx.send_viewport_cmd_to(vp, egui::ViewportCommand::Screenshot(Default::default()));
        Some(tx)
    }
    #[cfg(not(egui_ge_30))]
    {
        ctx.send_viewport_cmd_to(vp, egui::ViewportCommand::Screenshot);
        Some(tx)
    }
}

/// The screenshot carried by an input event (versions without callbacks).
#[cfg_attr(egui_ge_37, allow(unused_variables))]
pub fn screenshot_event(ev: &Event) -> Option<(ViewportId, Image)> {
    #[cfg(not(egui_ge_37))]
    if let Event::Screenshot { viewport_id, image, .. } = ev {
        return Some((*viewport_id, image.clone()));
    }
    None
}

/// Mouse wheel event (`delta` in points; positive y scrolls up).
pub fn wheel(delta: egui::Vec2) -> Event {
    Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta,
        modifiers: egui::Modifiers::NONE,
        #[cfg(egui_ge_34)]
        phase: egui::TouchPhase::Move,
        #[cfg(egui_ge_37)]
        source: egui::MouseWheelSource::Wheel,
    }
}

/// Descriptions of the files dropped on the window.
pub fn dropped_files(raw: &egui::RawInput) -> Vec<String> {
    raw.dropped_files
        .iter()
        .map(|f| {
            #[cfg(egui_ge_36)]
            return f.path().display().to_string();
            #[cfg(not(egui_ge_36))]
            format!("{:?} {}", f.path, f.name)
        })
        .collect()
}

/// Size and RGBA bytes of a screenshot.
pub fn rgba(img: &egui::ColorImage) -> ([usize; 2], Vec<u8>) {
    #[cfg(egui_ge_38)]
    let (size, pixels) = (img.resolution(), img.pixels());
    #[cfg(not(egui_ge_38))]
    let (size, pixels) = (img.size, &img.pixels);
    (size, pixels.iter().flat_map(|c| c.to_array()).collect())
}

/// Widget type name. From egui 0.37 widgets carry an accessibility role
/// instead of a `WidgetType`: it is mapped to the same names as before so
/// that `type=` works the same on every version.
pub fn kind(info: &WidgetInfo) -> String {
    #[cfg(not(egui_ge_37))]
    return format!("{:?}", info.typ);
    #[cfg(egui_ge_37)]
    {
        let role = format!("{:?}", info.role);
        let name = match role.as_str() {
            "Button" if info.selected.is_some() => "SelectableLabel",
            "CheckBox" => "Checkbox",
            "TextInput" | "MultilineTextInput" | "PasswordInput" | "SearchInput" => "TextEdit",
            "SpinButton" => "DragValue",
            "ColorWell" => "ColorButton",
            "DisclosureTriangle" => "CollapsingHeader",
            "Splitter" => "ResizeHandle",
            "Link" => "Link",
            other => other,
        };
        name.to_string()
    }
}

/// Texts painted in a layer, with their rectangles (layer coordinates).
pub fn painted_texts(ctx: &Context, layer: LayerId) -> Vec<(Rect, String)> {
    fn walk(shape: &egui::Shape, out: &mut Vec<(Rect, String)>) {
        match shape {
            egui::Shape::Text(t) => {
                let text = t.galley.text().trim().to_string();
                if !text.is_empty() {
                    out.push((t.galley.rect.translate(t.pos.to_vec2()), text));
                }
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    ctx.graphics(|g| {
        let mut out = Vec::new();
        if let Some(list) = g.get(layer) {
            for c in list.all_entries() {
                walk(&c.shape, &mut out);
            }
        }
        out
    })
}
