//! eframe/egui integration.
//!
//! [`wrap`] wraps the app: in debug builds it hooks the input, injects
//! synthetic events (clicks, keys, text, wheel) received over TCP, reads the
//! widgets of every frame (type, text, value, position) in every window
//! (viewport) and logs everything that happens in the UI. In release builds
//! it returns the app as it is, without any wrapper.
//!
//! Widgets are located through the information egui keeps in debug builds
//! (`WidgetInfo`), the same used for accessibility: the app's code does not
//! need changes or identifiers.

use crate::eframe;

/// App command with access to the app (`&mut A`), run on the UI thread.
pub type AppCommand<A> = Box<dyn FnMut(&mut A, &[String]) -> Result<serde_json::Value, String>>;

/// Registry of app commands, for [`wrap_with`].
pub struct Commands<A> {
    #[cfg_attr(not(debug_assertions), allow(dead_code))]
    list: Vec<(String, String, AppCommand<A>)>,
}

impl<A> Commands<A> {
    /// Adds a command callable over TCP as `<name> arg1 arg2...`.
    /// Replies `{"ok":true,"result":<value>}` or `{"ok":false,"error":…}`.
    #[allow(unused_variables)]
    pub fn command<F>(&mut self, name: &str, help: &str, f: F) -> &mut Self
    where
        F: FnMut(&mut A, &[String]) -> Result<serde_json::Value, String> + 'static,
    {
        #[cfg(debug_assertions)]
        self.list.push((name.to_lowercase(), help.to_string(), Box::new(f)));
        self
    }
}

/// Wraps an eframe app to control and log it.
/// In release builds it returns the app unchanged.
#[inline]
pub fn wrap<A: eframe::App + 'static>(cc: &eframe::CreationContext<'_>, app: A) -> Box<dyn eframe::App> {
    wrap_with(cc, app, |_| {})
}

/// Like [`wrap`], also registering app commands with access to the app:
///
/// ```ignore
/// rust_testing::egui::wrap_with(cc, App::default(), |c| {
///     c.command("counter", "Counter value", |app: &mut App, _| Ok(app.counter.into()));
/// })
/// ```
///
/// In release builds `configure` is never called and the commands are not compiled in.
#[cfg(not(debug_assertions))]
#[inline]
pub fn wrap_with<A: eframe::App + 'static>(
    _cc: &eframe::CreationContext<'_>,
    app: A,
    _configure: impl FnOnce(&mut Commands<A>),
) -> Box<dyn eframe::App> {
    Box::new(app)
}

#[cfg(debug_assertions)]
pub use imp::wrap_with;

#[cfg(debug_assertions)]
mod compat;

#[cfg(debug_assertions)]
mod imp {
    use std::collections::{HashMap, VecDeque};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::{Duration, Instant};

    use serde_json::{Map, Value, json};

    use super::compat;
    use crate::eframe;
    use crate::eframe::egui::{
        self, Event, Id, Key, LayerId, Modifiers, PointerButton, Pos2, Rect, ViewportId, WidgetInfo, output::OutputEvent,
        vec2,
    };
    use crate::server::{self, Request};

    const HELP: &str = "\
UI commands (egui). <sel> finds a widget by its text (exact match first,
then contains; case-insensitive) and accepts:
  type=Button|Checkbox|RadioButton|SelectableLabel|TextEdit|Slider|DragValue|ComboBox|Label|...
  n=2 (2nd match in reading order)  near=\"Name\" (the control right of / below that label)
  id=<hex>  exact=yes  viewport=<window title or id>
  widgets [filter] [all=yes]          Lists the visible widgets (all=yes: also hidden ones).
  viewports                           Lists the open windows.
  read <sel>                          Widget data (text, value, selected...).
  assert <sel> [text=] [value=] [selected=yes|no] [enabled=yes|no] [exists=no]
  click <sel> [pos=fx,fy]             Left click (pos relative 0..1 inside the widget).
  right_click <sel> / double_click <sel> / hover <sel>
  click_xy <x> <y> [viewport=]        Click at window coordinates.
  type <text>                         Types into the focused widget (\\n = Enter).
  fill <sel> text=<text>              Clicks the field, selects all and types.
  key <combo>...                      E.g.: key Enter / key ctrl+A / key Escape Tab
  scroll <px> [<sel>]                 Wheel: positive scrolls down, negative up.
  scroll_to <sel>                     Scrolls until the widget is visible.
  wait <sel> [ms=5000] [exists=no]    Waits for it to appear (or disappear).
  frames [n]                          Waits n frames.
  screenshot <file.png> [viewport=]   Screenshot of the window.
  state                               Frame, size, focus, pointer.
  close [viewport=]                   Closes the application (or that window).
Widgets scrolled out of view are scrolled into view before acting on them.";

    // ------------------------------------------------------------ Data

    #[derive(Clone)]
    struct W {
        id: Id,
        vp: ViewportId,
        layer: LayerId,
        /// Full rectangle, in window coordinates.
        rect: Rect,
        /// Part actually visible (clipped by scroll areas and the window); may be empty.
        clip: Rect,
        interactive: bool,
        drag: bool,
        enabled: bool,
        info: Option<WidgetInfo>,
        kind: String,
        /// Current text: the text field's value, or the text a combo box shows.
        current: Option<String>,
    }

    fn clean(s: &str) -> String {
        // Removes icon glyphs (Unicode private use area).
        s.chars().filter(|c| !('\u{E000}'..='\u{F8FF}').contains(c)).collect::<String>().trim().to_string()
    }

    fn vp_hex(vp: ViewportId) -> String {
        format!("{:x}", vp.0.value())
    }

    impl W {
        fn label(&self) -> String {
            self.info.as_ref().and_then(|i| i.label.as_deref()).map(clean).unwrap_or_default()
        }
        fn visible(&self) -> bool {
            self.clip.is_positive()
        }
        /// Visible enough to act on it.
        fn revealed(&self) -> bool {
            self.visible() && (self.clip.contains(self.rect.center()) || self.clip.area() >= 0.6 * self.rect.area())
        }
        fn json(&self) -> Value {
            let mut m = Map::new();
            m.insert("id".into(), format!("{:x}", self.id.value()).into());
            m.insert("type".into(), self.kind.clone().into());
            let l = self.label();
            if !l.is_empty() {
                m.insert("text".into(), l.into());
            }
            if let Some(v) = self.info.as_ref().and_then(|i| i.value) {
                m.insert("value".into(), json!(v));
            }
            if let Some(t) = &self.current {
                m.insert("current_text".into(), t.clone().into());
            }
            if let Some(s) = self.info.as_ref().and_then(|i| i.selected) {
                m.insert("selected".into(), s.into());
            }
            m.insert("enabled".into(), self.enabled.into());
            let r = self.rect;
            m.insert("rect".into(), json!([r.min.x.round(), r.min.y.round(), r.width().round(), r.height().round()]));
            if !self.visible() {
                m.insert("visible".into(), false.into());
            }
            m.insert("layer".into(), format!("{:?}", self.layer.order).into());
            if self.vp != ViewportId::ROOT {
                m.insert("viewport".into(), vp_hex(self.vp).into());
            }
            Value::Object(m)
        }
        fn describe(&self) -> String {
            let l = self.label();
            match (l.is_empty(), &self.current) {
                (false, _) => format!("{} «{}»", self.kind, l),
                (true, Some(t)) => format!("{} {:?}", self.kind, t),
                _ => self.kind.clone(),
            }
        }
    }

    fn info_json(i: &WidgetInfo) -> Value {
        let mut m = Map::new();
        m.insert("type".into(), compat::kind(i).into());
        if let Some(l) = &i.label {
            m.insert("text".into(), clean(l).into());
        }
        if let Some(v) = i.value {
            m.insert("value".into(), json!(v));
        }
        if let Some(t) = &i.current_text_value {
            m.insert("current_text".into(), t.clone().into());
        }
        if let Some(s) = i.selected {
            m.insert("selected".into(), s.into());
        }
        Value::Object(m)
    }

    fn describe_info(i: &WidgetInfo) -> String {
        let l = i.label.as_deref().map(clean).unwrap_or_default();
        let mut s = compat::kind(i);
        if !l.is_empty() {
            s += &format!(" «{l}»");
        }
        if let Some(t) = &i.current_text_value {
            s += &format!(" = {t:?}");
        } else if let Some(v) = i.value {
            s += &format!(" = {v}");
        }
        if let Some(sel) = i.selected {
            s += if sel { " [checked]" } else { " [unchecked]" };
        }
        s
    }

    struct View {
        vp: ViewportId,
        title: String,
        screen: Rect,
        focus: Option<Id>,
        pointer: Option<Pos2>,
        focused: bool,
        /// Root frame in which this window was last seen.
        seen: u64,
    }

    struct Wait {
        sel: Selector,
        exists: bool,
    }

    /// Scrolling a hidden widget into view before acting on it.
    struct Reveal {
        id: Id,
        tries: u32,
        last: Rect,
        still: u32,
        /// `scroll_to`: reply once visible instead of running the command again.
        only: bool,
    }

    struct Task {
        req: Request,
        vp: ViewportId,
        steps: VecDeque<Vec<Event>>,
        events: Vec<Value>,
        extra: Map<String, Value>,
        wait: Option<Wait>,
        reveal: Option<Reveal>,
        shot: Option<(PathBuf, mpsc::Receiver<compat::Image>, Instant)>,
        saving: Option<mpsc::Receiver<Result<String, String>>>,
        buffer: u32,
        deadline: Instant,
    }

    impl Task {
        fn new(req: Request) -> Self {
            Task {
                req,
                vp: ViewportId::ROOT,
                steps: VecDeque::new(),
                events: Vec::new(),
                extra: Map::new(),
                wait: None,
                reveal: None,
                shot: None,
                saving: None,
                buffer: 2,
                deadline: Instant::now() + Duration::from_secs(30),
            }
        }
        /// Still injecting events (the physical mouse must not interfere).
        fn acting(&self) -> bool {
            !self.steps.is_empty() || self.reveal.is_some()
        }
    }

    struct State {
        rx: mpsc::Receiver<Request>,
        widgets: Vec<W>,
        views: Vec<View>,
        frame: u64,
        task: Option<Task>,
        inject: Option<(ViewportId, Vec<Event>)>,
        app_names: Vec<String>,
        app_pending: Vec<Request>,
        /// App commands already run: replied after a repaint.
        app_done: VecDeque<(Request, Value)>,
        /// Screenshots requested on versions that deliver them as events.
        shot_waiters: Vec<(ViewportId, mpsc::Sender<compat::Image>)>,
        /// The input of every window can be hooked (egui >= 0.33), not only the root's.
        all_viewports: bool,
    }

    impl State {
        fn view(&self, vp: ViewportId) -> Option<&View> {
            self.views.iter().find(|v| v.vp == vp)
        }
        fn root_screen(&self) -> Rect {
            self.view(ViewportId::ROOT).map(|v| v.screen).unwrap_or(Rect::NOTHING)
        }
        /// Window that receives keyboard input: the focused one with a focused widget, else the root.
        fn keyboard_vp(&self) -> ViewportId {
            self.views.iter().find(|v| v.focused && v.focus.is_some()).map(|v| v.vp).unwrap_or(ViewportId::ROOT)
        }
    }

    fn repaint(ctx: &egui::Context, vp: ViewportId) {
        ctx.request_repaint_of(vp);
        if vp != ViewportId::ROOT {
            // Immediate viewports are drawn by their parent.
            ctx.request_repaint_of(ViewportId::ROOT);
        }
    }

    // ------------------------------------------------------------ Wrapper

    struct Wrapper<A> {
        app: A,
        state: Arc<Mutex<State>>,
        commands: HashMap<String, super::AppCommand<A>>,
    }

    /// Wraps an eframe app to control and log it (debug only).
    pub fn wrap_with<A: eframe::App + 'static>(
        cc: &eframe::CreationContext<'_>,
        app: A,
        configure: impl FnOnce(&mut super::Commands<A>),
    ) -> Box<dyn eframe::App> {
        crate::init();
        if !crate::active() {
            return Box::new(app);
        }
        let (tx, rx) = mpsc::channel::<Request>();
        let state = Arc::new(Mutex::new(State {
            rx,
            widgets: Vec::new(),
            views: Vec::new(),
            frame: 0,
            task: None,
            inject: None,
            app_names: Vec::new(),
            app_pending: Vec::new(),
            app_done: VecDeque::new(),
            shot_waiters: Vec::new(),
            all_viewports: false,
        }));

        let ctx = cc.egui_ctx.clone();
        server::register_handler(
            Arc::new(move |p| {
                let _ = tx.send(p);
                ctx.request_repaint();
            }),
            HELP,
        );

        // egui only keeps each widget's information (type, text, value) with
        // this debug option on; it is switched on during the pass and off
        // before egui paints its debug overlays.
        compat::on_begin_pass(&cc.egui_ctx, |ctx| compat::debug_widget_info(ctx, true));
        let s2 = state.clone();
        compat::on_end_pass(&cc.egui_ctx, move |ctx| {
            compat::debug_widget_info(ctx, false);
            end_pass(ctx, &s2);
        });
        let s3 = state.clone();
        let all = compat::install_input_hook(&cc.egui_ctx, move |raw| input_hook(&s3, raw));
        state.lock().unwrap().all_viewports = all;

        log::info!(
            target: "rust_testing",
            "UI control active on {}{}",
            crate::address().map(|d| d.to_string()).unwrap_or_default(),
            if all { "" } else { " (input of secondary windows not available with this egui version)" }
        );
        let mut registry = super::Commands { list: Vec::new() };
        configure(&mut registry);
        let mut commands = HashMap::new();
        {
            let mut e = state.lock().unwrap();
            for (name, help, f) in registry.list {
                server::register_help(&name, &help);
                e.app_names.push(name.clone());
                commands.insert(name, f);
            }
        }
        Box::new(Wrapper { app, state, commands })
    }

    impl<A> Wrapper<A> {
        fn run_app_commands(&mut self, ctx: &egui::Context) {
            let pending = std::mem::take(&mut self.state.lock().unwrap().app_pending);
            for p in pending {
                let cmd = p.args.first().map(|c| c.to_lowercase()).unwrap_or_default();
                let Some(f) = self.commands.get_mut(&cmd) else { continue };
                log::info!(target: "ctl.action", "app command: {}", p.args.join(" "));
                let app = &mut self.app;
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(app, &p.args[1..])));
                let v = match r {
                    Ok(Ok(v)) => json!({"ok": true, "result": v}),
                    Ok(Err(e)) => json!({"ok": false, "error": e}),
                    Err(_) => json!({"ok": false, "error": format!("command '{cmd}' panicked")}),
                };
                // Replied once the UI already shows the change.
                self.state.lock().unwrap().app_done.push_back((p, v));
                ctx.request_repaint();
            }
        }
    }

    impl<A: eframe::App> eframe::App for Wrapper<A> {
        #[cfg(not(egui_ge_34))]
        fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
            self.run_app_commands(ctx);
            self.app.update(ctx, frame);
        }

        #[cfg(egui_ge_34)]
        fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
            self.run_app_commands(ctx);
            self.app.logic(ctx, frame);
        }

        #[cfg(egui_ge_34)]
        fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
            self.app.ui(ui, frame);
        }

        fn save(&mut self, storage: &mut dyn eframe::Storage) {
            log::debug!(target: "app", "Saving persistent state");
            self.app.save(storage);
        }

        #[cfg(feature = "glow")]
        fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
            log::info!(target: "app", "Application closing");
            self.app.on_exit(gl);
            log::logger().flush();
        }

        #[cfg(not(feature = "glow"))]
        fn on_exit(&mut self) {
            log::info!(target: "app", "Application closing");
            self.app.on_exit();
            log::logger().flush();
        }

        fn auto_save_interval(&self) -> Duration {
            self.app.auto_save_interval()
        }

        fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
            self.app.clear_color(visuals)
        }

        fn persist_egui_memory(&self) -> bool {
            self.app.persist_egui_memory()
        }

        fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
            if !self.state.lock().unwrap().all_viewports {
                input_hook(&self.state, raw);
            }
            self.app.raw_input_hook(ctx, raw);
        }
    }

    /// Before each pass of a window: logs the real input, drops the physical
    /// mouse while a command is acting and injects the synthetic events.
    fn input_hook(state: &Mutex<State>, raw: &mut egui::RawInput) {
        let mut e = state.lock().unwrap();
        let vp = raw.viewport_id;
        log_input(&e, vp, raw);
        // A mouse movement between press and release would turn a click into a drag.
        let busy = e.task.as_ref().is_some_and(|t| t.vp == vp && t.acting()) || e.inject.as_ref().is_some_and(|(v, _)| *v == vp);
        if busy {
            let before = raw.events.len();
            raw.events.retain(|ev| {
                !matches!(ev, Event::PointerMoved(_) | Event::MouseMoved(_) | Event::PointerButton { .. } | Event::PointerGone)
            });
            if raw.events.len() != before {
                log::debug!(target: "ctl.inject", "Ignored {} physical mouse events during the command", before - raw.events.len());
            }
        }
        if e.inject.as_ref().is_some_and(|(v, _)| *v == vp) {
            let (_, events) = e.inject.take().unwrap();
            for ev in &events {
                log::debug!(target: "ctl.inject", "{}", describe_event(ev));
            }
            raw.events.extend(events);
        }
    }

    fn save_png(path: &std::path::Path, img: &egui::ColorImage) -> Result<String, String> {
        let ([w, h], bytes) = compat::rgba(img);
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        image::save_buffer_with_format(path, &bytes, w as u32, h as u32, image::ColorType::Rgba8, image::ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        Ok(std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()).display().to_string())
    }

    // ------------------------------------------------------------ Logging the real input

    fn mods(m: &Modifiers) -> String {
        let mut s = String::new();
        if m.ctrl {
            s += "Ctrl+";
        }
        if m.alt {
            s += "Alt+";
        }
        if m.shift {
            s += "Shift+";
        }
        if m.mac_cmd {
            s += "Cmd+";
        }
        s
    }

    fn widget_at(e: &State, vp: ViewportId, p: Pos2) -> Option<&W> {
        e.widgets
            .iter()
            .enumerate()
            .filter(|(_, w)| w.vp == vp && w.clip.contains(p))
            .max_by_key(|(i, w)| (w.layer.order, w.info.is_some(), w.interactive, *i))
            .map(|(_, w)| w)
    }

    fn describe_event(ev: &Event) -> String {
        match ev {
            Event::PointerMoved(p) => format!("mouse to ({:.0},{:.0})", p.x, p.y),
            Event::PointerButton { pos, button, pressed, modifiers } => format!(
                "mouse {:?} {} at ({:.0},{:.0}) {}",
                button,
                if *pressed { "pressed" } else { "released" },
                pos.x,
                pos.y,
                mods(modifiers)
            ),
            Event::Key { key, pressed, modifiers, .. } => {
                format!("key {}{} {}", mods(modifiers), key.name(), if *pressed { "pressed" } else { "released" })
            }
            Event::Text(t) => format!("text ({} characters)", t.chars().count()),
            Event::MouseWheel { delta, .. } => format!("wheel ({:.0},{:.0})", delta.x, delta.y),
            other => format!("{other:?}"),
        }
    }

    fn log_input(e: &State, vp: ViewportId, raw: &egui::RawInput) {
        const T: &str = "ui.input";
        let window = if vp == ViewportId::ROOT { String::new() } else { format!(" [window {}]", vp_hex(vp)) };
        if let (Some(r), Some(v)) = (raw.screen_rect, e.view(vp))
            && v.screen != Rect::NOTHING
            && (r.size() - v.screen.size()).length() > 0.5
        {
            log::info!(target: "ui.window", "Window resized to {:.0}x{:.0}{window}", r.width(), r.height());
        }
        for f in compat::dropped_files(raw) {
            log::info!(target: T, "File dropped: {f}{window}");
        }
        for ev in &raw.events {
            match ev {
                Event::PointerMoved(_) => log::trace!(target: T, "{}{window}", describe_event(ev)),
                Event::PointerButton { pos, pressed, .. } => {
                    let over = widget_at(e, vp, *pos).map(|w| format!(" over {}", w.describe())).unwrap_or_default();
                    if *pressed {
                        log::info!(target: T, "{}{over}{window}", describe_event(ev));
                    } else {
                        log::debug!(target: T, "{}{over}{window}", describe_event(ev));
                    }
                }
                Event::Key { pressed: true, repeat: false, .. } => log::info!(target: T, "{}{window}", describe_event(ev)),
                Event::Key { .. } => log::trace!(target: T, "{}{window}", describe_event(ev)),
                // The content is not logged here (it could be a password): the
                // field's resulting value shows up in `ui.action`, masked by egui.
                Event::Text(_) => log::info!(target: T, "{}{window}", describe_event(ev)),
                Event::MouseWheel { .. } | Event::Zoom(_) | Event::MouseMoved(_) => {
                    log::debug!(target: T, "{}{window}", describe_event(ev))
                }
                Event::WindowFocused(f) => {
                    log::info!(target: "ui.window", "{}{window}", if *f { "Window focused" } else { "Window lost focus" })
                }
                Event::Copy => log::info!(target: T, "Copy{window}"),
                Event::Cut => log::info!(target: T, "Cut{window}"),
                Event::Paste(s) => log::info!(target: T, "Paste ({} characters){window}", s.chars().count()),
                Event::PointerGone => log::debug!(target: T, "mouse left the window{window}"),
                ev if compat::screenshot_event(ev).is_some() => log::debug!(target: T, "screenshot received{window}"),
                other => log::debug!(target: T, "{other:?}{window}"),
            }
        }
    }

    // ------------------------------------------------------------ End of each pass

    fn end_pass(ctx: &egui::Context, state: &Mutex<State>) {
        let vp = ctx.viewport_id();
        type Raw = (Id, LayerId, Rect, Rect, egui::Sense, bool, Option<WidgetInfo>);
        let raw: Vec<Raw> = ctx.viewport(|v| {
            let w = &v.this_pass.widgets;
            let mut out = Vec::new();
            for (layer, rects) in w.layers() {
                for r in rects {
                    out.push((r.id, *layer, r.rect, r.interact_rect, r.sense, r.enabled, w.info(r.id).cloned()));
                }
            }
            out
        });
        let screen = compat::screen_rect(ctx);
        let mut texts: HashMap<LayerId, Vec<(Rect, String)>> = HashMap::new();
        let mut widgets = Vec::with_capacity(raw.len());
        for (id, layer, rect, interact, sense, enabled, info) in raw {
            let rect = compat::to_global(ctx, layer, rect);
            if !rect.is_positive() {
                continue;
            }
            let clip = compat::to_global(ctx, layer, interact).intersect(screen);
            let clip = if clip.is_positive() { clip } else { Rect::NOTHING };
            let (click, drag, focus) = compat::sense(&sense);
            let kind = info.as_ref().map(compat::kind).unwrap_or_else(|| "?".into());
            let mut current = info.as_ref().and_then(|i| i.current_text_value.clone());
            if kind == "ComboBox" && current.is_none() {
                // egui (before 0.38) does not expose the text a combo box
                // shows: it is read from what was painted inside it.
                let label = info.as_ref().and_then(|i| i.label.as_deref()).map(clean).unwrap_or_default();
                let found: Vec<String> = texts
                    .entry(layer)
                    .or_insert_with(|| {
                        compat::painted_texts(ctx, layer)
                            .into_iter()
                            .map(|(r, t)| (compat::to_global(ctx, layer, r), t))
                            .collect()
                    })
                    .iter()
                    .filter(|(r, t)| rect.contains(r.center()) && clean(t) != label)
                    .map(|(_, t)| clean(t))
                    .filter(|t| !t.is_empty())
                    .collect();
                if !found.is_empty() {
                    current = Some(found.join(" "));
                }
            }
            widgets.push(W { id, vp, layer, rect, clip, interactive: click || drag || focus, drag, enabled, info, kind, current });
        }
        let focus = ctx.memory(|m| m.focused());
        let pointer = ctx.input(|i| i.pointer.latest_pos());
        let (title, focused) = ctx.input(|i| (i.viewport().title.clone().unwrap_or_default(), i.viewport().focused.unwrap_or(false)));
        let shots: Vec<(ViewportId, compat::Image)> =
            ctx.input(|i| i.raw.events.iter().filter_map(compat::screenshot_event).collect());
        let (output, copied, url) = compat::output(ctx);

        let mut events = Vec::new();
        for ev in &output {
            let (name, i) = match ev {
                OutputEvent::Clicked(i) => ("click", i),
                OutputEvent::DoubleClicked(i) => ("double_click", i),
                OutputEvent::TripleClicked(i) => ("triple_click", i),
                OutputEvent::FocusGained(i) => ("focus", i),
                OutputEvent::ValueChanged(i) => ("change", i),
                OutputEvent::TextSelectionChanged(i) => {
                    log::trace!(target: "ui.action", "text selection in {}", describe_info(i));
                    continue;
                }
            };
            match name {
                "focus" => log::debug!(target: "ui.action", "{name}: {}", describe_info(i)),
                _ => log::info!(target: "ui.action", "{name}: {}", describe_info(i)),
            }
            events.push(json!({"event": name, "widget": info_json(i)}));
        }
        if let Some(n) = copied {
            log::info!(target: "ui.clipboard", "Copied to the clipboard ({n} characters)");
        }
        if let Some(u) = url {
            log::info!(target: "ui.url", "Open URL: {u}");
        }

        let mut e = state.lock().unwrap();
        for (svp, img) in shots {
            if let Some(i) = e.shot_waiters.iter().position(|(v, _)| *v == svp) {
                let (_, tx) = e.shot_waiters.remove(i);
                let _ = tx.send(img);
            }
        }
        let old_focus = e.view(vp).and_then(|v| v.focus);
        if focus != old_focus
            && let Some(w) = focus.and_then(|f| widgets.iter().find(|w| w.id == f))
        {
            log::debug!(target: "ui.action", "focus on {}", w.describe());
        }
        e.widgets.retain(|w| w.vp != vp);
        e.widgets.extend(widgets);
        let frame = e.frame;
        match e.views.iter_mut().find(|v| v.vp == vp) {
            Some(v) => {
                v.title = title;
                v.screen = screen;
                v.focus = focus;
                v.pointer = pointer;
                v.focused = focused;
                v.seen = frame;
            }
            None => {
                if vp != ViewportId::ROOT {
                    log::info!(target: "ui.window", "Window opened: «{title}» ({})", vp_hex(vp));
                }
                e.views.push(View { vp, title, screen, focus, pointer, focused, seen: frame });
            }
        }
        if vp == ViewportId::ROOT {
            e.frame += 1;
            // Windows not drawn for a while are gone.
            let now = e.frame;
            let gone: Vec<ViewportId> =
                e.views.iter().filter(|v| v.vp != ViewportId::ROOT && v.seen + 10 < now).map(|v| v.vp).collect();
            for g in gone {
                log::info!(target: "ui.window", "Window closed: {}", vp_hex(g));
                e.views.retain(|v| v.vp != g);
                e.widgets.retain(|w| w.vp != g);
            }
        }
        if let Some(t) = e.task.as_mut() {
            t.events.extend(events);
        }
        advance(ctx, &mut e, vp);
    }

    fn advance(ctx: &egui::Context, e: &mut State, vp: ViewportId) {
        loop {
            let Some(mut t) = e.task.take() else {
                if let Some((p, v)) = e.app_done.pop_front() {
                    let mut t = Task::new(p);
                    if let Value::Object(m) = v {
                        t.extra = m;
                    }
                    e.task = Some(t);
                    continue;
                }
                match e.rx.try_recv() {
                    Ok(p) => {
                        e.task = interpret(ctx, e, p, true);
                        continue;
                    }
                    Err(_) => return,
                }
            };
            if e.inject.is_some() {
                // Events not consumed yet (frame with several passes).
                e.task = Some(t);
                return;
            }
            if Instant::now() > t.deadline {
                let mut r = json!({"ok": false, "error": "timed out", "events": t.events});
                if let Some(w) = &t.wait {
                    r["error"] = format!("timed out waiting for {}", w.sel).into();
                }
                if t.reveal.is_some() {
                    r["error"] = "timed out scrolling the widget into view".into();
                }
                t.req.reply(r);
                continue;
            }
            if let Some(w) = &t.wait {
                match (find(e, &w.sel), w.exists) {
                    (Ok(f), true) => {
                        t.req.reply(json!({"ok": true, "widget": f.w.json()}));
                        continue;
                    }
                    (Err(_), false) => {
                        t.req.reply(json!({"ok": true}));
                        continue;
                    }
                    _ => {
                        e.task = Some(t);
                        ctx.request_repaint_after(Duration::from_millis(30));
                        return;
                    }
                }
            }
            // From here on the task only progresses with the passes of its own window.
            if vp != t.vp {
                e.task = Some(t);
                return;
            }
            if let Some((path, rx, limit)) = &t.shot {
                match rx.try_recv() {
                    Ok(img) => {
                        // Encoding a PNG in debug builds is slow and uses a lot of
                        // stack: it is done on its own thread so the UI does not stall.
                        let (tx, rx2) = mpsc::channel();
                        let path = path.clone();
                        let _ = std::thread::Builder::new()
                            .name("rust-testing-screenshot".into())
                            .stack_size(64 * 1024 * 1024)
                            .spawn(move || {
                                let _ = tx.send(save_png(&path, &img));
                            });
                        t.shot = None;
                        t.saving = Some(rx2);
                    }
                    Err(mpsc::TryRecvError::Empty) if Instant::now() < *limit => {
                        e.task = Some(t);
                        repaint(ctx, vp);
                        return;
                    }
                    Err(_) => {
                        // eframe only takes screenshots of the main window and of
                        // deferred viewports, not of immediate ones.
                        e.shot_waiters.retain(|(v, _)| *v != t.vp);
                        t.shot = None;
                        t.extra.insert("ok".into(), false.into());
                        t.extra.insert("error".into(), "eframe did not deliver the screenshot (immediate viewports cannot be captured)".into());
                    }
                }
            }
            if let Some(rx) = &t.saving {
                match rx.try_recv() {
                    Ok(Ok(r)) => {
                        log::info!(target: "ctl.screenshot", "Screenshot saved to {r}");
                        t.extra.insert("screenshot".into(), r.into());
                    }
                    Ok(Err(err)) => {
                        t.extra.insert("ok".into(), false.into());
                        t.extra.insert("error".into(), format!("could not save the screenshot: {err}").into());
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        e.task = Some(t);
                        ctx.request_repaint_after_for(Duration::from_millis(50), vp);
                        return;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        t.extra.insert("ok".into(), false.into());
                        t.extra.insert("error".into(), "the thread saving the screenshot failed".into());
                    }
                }
                t.saving = None;
            }
            if let Some(batch) = t.steps.pop_front() {
                e.inject = Some((t.vp, batch));
                e.task = Some(t);
                repaint(ctx, vp);
                return;
            }
            if t.reveal.is_some() {
                match reveal_step(e, &mut t) {
                    RevealStep::Wait => {
                        e.task = Some(t);
                        repaint(ctx, vp);
                        return;
                    }
                    RevealStep::Scrolled => {
                        e.task = Some(t);
                        continue;
                    }
                    RevealStep::Failed(msg) => {
                        t.req.reply(json!({"ok": false, "error": msg}));
                        continue;
                    }
                    RevealStep::Done(w) => {
                        let only = t.reveal.take().is_some_and(|r| r.only);
                        if only {
                            t.req.reply(json!({"ok": true, "widget": w.json()}));
                        } else {
                            // Run the command again, now on the visible widget.
                            e.task = interpret(ctx, e, t.req, false);
                        }
                        continue;
                    }
                }
            }
            if t.buffer > 0 {
                t.buffer -= 1;
                e.task = Some(t);
                repaint(ctx, vp);
                return;
            }
            let mut r = Map::new();
            r.insert("ok".into(), true.into());
            r.extend(t.extra);
            r.insert("events".into(), Value::Array(t.events));
            t.req.reply(Value::Object(r));
        }
    }

    // ------------------------------------------------------------ Scrolling into view

    enum RevealStep {
        Wait,
        Scrolled,
        Done(Box<W>),
        Failed(String),
    }

    fn reveal_step(e: &State, t: &mut Task) -> RevealStep {
        let r = t.reveal.as_mut().unwrap();
        let Some(w) = e.widgets.iter().find(|w| w.id == r.id && w.vp == t.vp) else {
            return RevealStep::Failed("the widget disappeared while scrolling to it".into());
        };
        // Wait until smooth scrolling stops moving it, so the click lands on it.
        if w.rect != r.last {
            r.last = w.rect;
            r.still = 0;
            return RevealStep::Wait;
        }
        r.still += 1;
        if r.still < 2 {
            return RevealStep::Wait;
        }
        if w.revealed() {
            log::debug!(target: "ctl.action", "{} scrolled into view", w.describe());
            return RevealStep::Done(Box::new(w.clone()));
        }
        if r.tries >= 40 {
            return RevealStep::Failed(format!("could not scroll {} into view", w.describe()));
        }
        // The scroll area that contains it: the widget egui registers for
        // the area itself (no info, drag sense) lined up with the target.
        let c = w.rect.center();
        let area = e
            .widgets
            .iter()
            .filter(|a| {
                a.vp == w.vp
                    && a.layer == w.layer
                    && a.info.is_none()
                    && a.drag
                    && a.visible()
                    && a.clip.width() >= 40.0
                    && a.clip.height() >= 40.0
                    // The area that clips it: overlaps the widget's own clip (a side panel
                    // lined up with it on one axis is not it).
                    && a.clip.intersects(w.clip)
                    && (a.clip.x_range().contains(c.x) || a.clip.y_range().contains(c.y))
            })
            .min_by(|a, b| a.clip.area().total_cmp(&b.clip.area()));
        // Without drag-to-scroll (the default on desktop from egui 0.37) the
        // area is not registered: use its scroll bar, whose span lines up with it.
        let bar = || {
            e.widgets
                .iter()
                .filter(|a| {
                    let (lo, hi) = (a.rect.width().min(a.rect.height()), a.rect.width().max(a.rect.height()));
                    a.vp == w.vp
                        && a.layer == w.layer
                        && a.visible()
                        && (a.kind == "ScrollBar" || (a.info.is_none() && a.interactive && lo <= 24.0))
                        && hi >= 40.0
                        && hi >= 3.0 * lo
                })
                .filter_map(|a| {
                    let vertical = a.rect.height() > a.rect.width();
                    // The content lies before the bar (left of a vertical one, above a horizontal one).
                    let (along, across) = if vertical { (c.y, c.x) } else { (c.x, c.y) };
                    let (range, edge) = if vertical { (a.clip.y_range(), a.clip.right()) } else { (a.clip.x_range(), a.clip.bottom()) };
                    let gap = edge - across;
                    (gap >= -1.0 && !range.contains(along)).then_some((a, vertical, gap))
                })
                .min_by(|x, y| x.2.total_cmp(&y.2))
        };
        let (p, target) = match (area, area.is_none().then(bar).flatten()) {
            (Some(a), _) => (a.clip.center(), a.clip),
            (None, Some((b, vertical, _))) => {
                let span = if vertical {
                    Rect::from_x_y_ranges(egui::Rangef::new(-1e6, 1e6), b.clip.y_range())
                } else {
                    Rect::from_x_y_ranges(b.clip.x_range(), egui::Rangef::new(-1e6, 1e6))
                };
                (b.clip.center(), span)
            }
            (None, None) => {
                let screen = e.view(w.vp).map(|v| v.screen).unwrap_or(Rect::NOTHING).shrink(8.0);
                let p = screen.clamp(c);
                (p, Rect::from_center_size(p, vec2(1.0, 1.0)))
            }
        };
        let dx = if target.x_range().contains(c.x) { 0.0 } else { c.x - p.x };
        let dy = if target.y_range().contains(c.y) { 0.0 } else { c.y - p.y };
        let (dx, dy) = (dx.clamp(-3000.0, 3000.0), dy.clamp(-3000.0, 3000.0));
        log::debug!(target: "ctl.action", "scrolling ({dx:.0},{dy:.0}) to reach {}", w.describe());
        r.tries += 1;
        r.still = 0;
        t.steps.push_back(vec![Event::PointerMoved(p)]);
        t.steps.push_back(vec![compat::wheel(vec2(-dx, -dy))]);
        RevealStep::Scrolled
    }

    // ------------------------------------------------------------ Selectors

    #[derive(Default)]
    struct Selector {
        text: Option<String>,
        kind: Option<String>,
        n: Option<usize>,
        near: Option<String>,
        id: Option<u64>,
        exact: bool,
        viewport: Option<String>,
    }

    impl std::fmt::Display for Selector {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            let mut p = Vec::new();
            if let Some(t) = &self.text {
                p.push(format!("\"{t}\""));
            }
            if let Some(t) = &self.kind {
                p.push(format!("type={t}"));
            }
            if let Some(j) = &self.near {
                p.push(format!("near=\"{j}\""));
            }
            if let Some(n) = self.n {
                p.push(format!("n={n}"));
            }
            if let Some(i) = self.id {
                p.push(format!("id={i:x}"));
            }
            if let Some(v) = &self.viewport {
                p.push(format!("viewport=\"{v}\""));
            }
            write!(f, "{}", p.join(" "))
        }
    }

    const KEYS: &[&str] = &[
        "type", "n", "near", "id", "exact", "text", "value", "ms", "pos", "exists", "selected", "enabled", "all",
        "viewport",
    ];

    /// Separates known `key=value` arguments from the free text.
    fn options(args: &[String]) -> (Vec<String>, HashMap<String, String>) {
        let mut free = Vec::new();
        let mut op = HashMap::new();
        for a in args {
            match a.split_once('=') {
                Some((k, v)) if KEYS.contains(&k.to_lowercase().as_str()) => {
                    op.insert(k.to_lowercase(), v.to_string());
                }
                _ => free.push(a.clone()),
            }
        }
        (free, op)
    }

    fn selector(free: &[String], op: &HashMap<String, String>) -> Selector {
        let text = free.join(" ");
        Selector {
            text: (!text.is_empty()).then_some(text),
            kind: op.get("type").cloned(),
            n: op.get("n").and_then(|n| n.parse().ok()),
            near: op.get("near").cloned(),
            id: op.get("id").and_then(|i| u64::from_str_radix(i.trim_start_matches("0x"), 16).ok()),
            exact: op.get("exact").is_some_and(|v| yes(v)),
            viewport: op.get("viewport").cloned(),
        }
    }

    fn yes(v: &str) -> bool {
        matches!(v.to_lowercase().as_str(), "1" | "yes" | "y" | "true")
    }

    fn reading_order(a: &&W, b: &&W) -> std::cmp::Ordering {
        (a.rect.top().round() as i32, a.rect.left().round() as i32)
            .cmp(&(b.rect.top().round() as i32, b.rect.left().round() as i32))
    }

    fn match_text<'a>(ws: &[&'a W], text: &str, exact: bool) -> Vec<&'a W> {
        let t = clean(text).to_lowercase();
        let exacts: Vec<&W> = ws
            .iter()
            .copied()
            .filter(|w| w.label().to_lowercase() == t || w.current.as_ref().is_some_and(|v| v.to_lowercase() == t))
            .collect();
        if !exacts.is_empty() || exact {
            return exacts;
        }
        ws.iter().copied().filter(|w| w.label().to_lowercase().contains(&t)).collect()
    }

    /// Windows matching `viewport=` (title contains, or id).
    fn matching_viewports(e: &State, v: &str) -> Vec<ViewportId> {
        let l = v.to_lowercase();
        e.views
            .iter()
            .filter(|x| {
                vp_hex(x.vp) == l.trim_start_matches("0x")
                    || x.title.to_lowercase().contains(&l)
                    || (l == "root" && x.vp == ViewportId::ROOT)
            })
            .map(|x| x.vp)
            .collect()
    }

    /// Preference among windows when a selector matches in several: the
    /// focused one, then the main one.
    fn vp_rank(e: &State, vp: ViewportId) -> u8 {
        match e.view(vp) {
            Some(v) if v.focused => 0,
            _ if vp == ViewportId::ROOT => 1,
            _ => 2,
        }
    }

    struct Found {
        w: W,
        total: usize,
    }

    /// Finds the widget: visible ones first, then those scrolled out of view.
    fn find(e: &State, sel: &Selector) -> Result<Found, String> {
        let vps = match &sel.viewport {
            Some(v) => {
                let l = matching_viewports(e, v);
                if l.is_empty() {
                    return Err(format!("no window matches viewport=\"{v}\" (see 'viewports')"));
                }
                Some(l)
            }
            None => None,
        };
        let pool: Vec<&W> = e.widgets.iter().filter(|w| vps.as_ref().is_none_or(|l| l.contains(&w.vp))).collect();
        if let Some(id) = sel.id {
            return pool
                .iter()
                .find(|w| w.id.value() == id)
                .map(|w| Found { w: (*w).clone(), total: 1 })
                .ok_or_else(|| format!("no widget with id={id:x}"));
        }
        let with_info: Vec<&W> = pool.iter().copied().filter(|w| w.info.is_some()).collect();
        let mut c = with_info.clone();
        if let Some(kind) = &sel.kind {
            let kind = kind.to_lowercase();
            c.retain(|w| w.kind.to_lowercase() == kind);
        }
        let mut m: Vec<&W> = if let Some(j) = &sel.near {
            let anchors = match_text(&with_info, j, sel.exact);
            let Some(anchor) = anchors
                .iter()
                .copied()
                // The label in the topmost layer wins (an open dialog over the content behind it),
                // as for the other selectors; then reading order.
                .min_by(|a, b| {
                    (!a.visible(), vp_rank(e, a.vp), std::cmp::Reverse(a.layer.order))
                        .cmp(&(!b.visible(), vp_rank(e, b.vp), std::cmp::Reverse(b.layer.order)))
                        .then(reading_order(a, b))
                })
            else {
                return Err(format!("label «{j}» not found"));
            };
            let a = anchor.rect;
            // The control is looked for in the label's own layer: not in a dialog over it, nor behind it.
            let c: Vec<&W> = c.iter().copied().filter(|w| w.vp == anchor.vp && w.layer == anchor.layer && w.id != anchor.id && w.interactive).collect();
            // Controls before texts; if there are none, selectable texts too.
            let mut cands: Vec<&W> = c.iter().copied().filter(|w| w.kind != "Label").collect();
            if cands.is_empty() {
                cands = c;
            }
            // To the right: overlapping the label vertically (works for tall fields).
            let right = cands
                .iter()
                .copied()
                .filter(|w| w.rect.left() >= a.right() - 2.0 && w.rect.top() < a.bottom() - 2.0 && w.rect.bottom() > a.top() + 2.0)
                .min_by(|x, y| x.rect.left().total_cmp(&y.rect.left()));
            let below = || {
                cands
                    .iter()
                    .copied()
                    .filter(|w| w.rect.top() >= a.bottom() - 2.0 && w.rect.right() >= a.left() && w.rect.left() <= a.right() + 200.0)
                    .min_by(|x, y| x.rect.top().total_cmp(&y.rect.top()))
            };
            right.or_else(below).into_iter().collect()
        } else if let Some(t) = &sel.text {
            match_text(&c, t, sel.exact)
        } else {
            c
        };
        // With n= the count includes those scrolled out of view, so that n=7 is always the
        // 7th in reading order (the chosen one is then scrolled into view).
        if sel.n.is_none() && m.iter().any(|w| w.visible()) {
            m.retain(|w| w.visible());
        }
        if let Some(best) = m.iter().map(|w| vp_rank(e, w.vp)).min() {
            let keep: Vec<ViewportId> = m.iter().filter(|w| vp_rank(e, w.vp) == best).map(|w| w.vp).take(1).collect();
            m.retain(|w| keep.contains(&w.vp));
        }
        m.sort_by(reading_order);
        let total = m.len();
        let chosen = match sel.n {
            Some(n) => m.get(n.saturating_sub(1)).copied(),
            // Several matches: the one in the topmost layer (an open menu or
            // dialog) and, within it, a control rather than a text.
            None => {
                let top = m.iter().map(|w| w.layer.order).max();
                let in_top: Vec<&W> = m.iter().copied().filter(|w| Some(w.layer.order) == top).collect();
                in_top.iter().copied().find(|w| w.interactive && w.kind != "Label").or_else(|| in_top.first().copied())
            }
        };
        chosen.map(|w| Found { w: w.clone(), total }).ok_or_else(|| {
            if total == 0 {
                format!("no visible widget found for {sel}")
            } else {
                format!("only {total} matches for {sel}")
            }
        })
    }

    // ------------------------------------------------------------ Building events

    fn point(w: &W, op: &HashMap<String, String>) -> Pos2 {
        match op.get("pos") {
            Some(p) => {
                let mut it = p.split(',').map(|v| v.trim().parse::<f32>().unwrap_or(0.5));
                let fx = it.next().unwrap_or(0.5);
                let fy = it.next().unwrap_or(0.5);
                w.clip.clamp(w.rect.min + vec2(w.rect.width() * fx, w.rect.height() * fy))
            }
            None if w.clip.contains(w.rect.center()) => w.rect.center(),
            None => w.clip.center(),
        }
    }

    fn click(p: Pos2, button: PointerButton, times: usize) -> VecDeque<Vec<Event>> {
        let mut v = VecDeque::new();
        v.push_back(vec![Event::PointerMoved(p)]);
        for _ in 0..times {
            v.push_back(vec![Event::PointerButton { pos: p, button, pressed: true, modifiers: Modifiers::NONE }]);
            v.push_back(vec![Event::PointerButton { pos: p, button, pressed: false, modifiers: Modifiers::NONE }]);
        }
        v
    }

    fn key(combo: &str) -> Result<Vec<Event>, String> {
        let parts: Vec<&str> = combo.split('+').collect();
        let (name, modifiers) = parts.split_last().ok_or("empty key")?;
        let mut m = Modifiers::NONE;
        for p in modifiers {
            match p.to_lowercase().as_str() {
                "ctrl" | "control" => {
                    m.ctrl = true;
                    m.command = true;
                }
                "alt" => m.alt = true,
                "shift" => m.shift = true,
                "cmd" => {
                    m.mac_cmd = true;
                    m.command = true;
                }
                other => return Err(format!("unknown modifier: {other}")),
            }
        }
        let mut c = name.chars();
        let capital: String = c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default();
        let alias = match name.to_lowercase().as_str() {
            "enter" | "return" => "Enter",
            "esc" => "Escape",
            "del" => "Delete",
            "space" => "Space",
            "up" => "ArrowUp",
            "down" => "ArrowDown",
            "left" => "ArrowLeft",
            "right" => "ArrowRight",
            _ => "",
        };
        let key = Key::from_name(name)
            .or_else(|| Key::from_name(&capital))
            .or_else(|| Key::from_name(alias))
            .ok_or_else(|| format!("unknown key: {name}"))?;
        // Ctrl+C / Ctrl+X: egui-winit turns them into clipboard events.
        if m.command && !m.alt && !m.shift {
            match key {
                Key::C => return Ok(vec![Event::Copy]),
                Key::X => return Ok(vec![Event::Cut]),
                _ => {}
            }
        }
        Ok(vec![
            Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: m },
            Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: m },
        ])
    }

    fn text(t: &str) -> VecDeque<Vec<Event>> {
        let mut v = VecDeque::new();
        for (i, chunk) in t.split("\\n").enumerate() {
            if i > 0 {
                v.push_back(key("Enter").unwrap());
            }
            if !chunk.is_empty() {
                v.push_back(vec![Event::Text(chunk.to_string())]);
            }
        }
        v
    }

    // ------------------------------------------------------------ Commands

    /// Window given with `viewport=`, else `default`.
    fn target_vp(e: &State, op: &HashMap<String, String>, default: ViewportId) -> Result<ViewportId, String> {
        match op.get("viewport") {
            None => Ok(default),
            Some(v) => matching_viewports(e, v)
                .first()
                .copied()
                .ok_or_else(|| format!("no window matches viewport=\"{v}\" (see 'viewports')")),
        }
    }

    fn interpret(ctx: &egui::Context, e: &mut State, req: Request, allow_reveal: bool) -> Option<Task> {
        let cmd = req.args.first().map(|s| s.to_lowercase()).unwrap_or_default();
        let rest: Vec<String> = req.args.iter().skip(1).cloned().collect();
        let (free, op) = options(&rest);
        let mut t = Task::new(req);

        macro_rules! fail {
            ($($a:tt)*) => {{
                t.req.reply(json!({"ok": false, "error": format!($($a)*)}));
                return None;
            }};
        }
        macro_rules! widget {
            ($free:expr) => {
                match find(e, &selector($free, &op)) {
                    Ok(f) => f,
                    Err(err) => fail!("{err}"),
                }
            };
        }
        // The command acts with the mouse on `w`: in its window, after scrolling it into view.
        macro_rules! act_on {
            ($w:expr, $only:expr) => {{
                let w: &W = $w;
                if w.vp != ViewportId::ROOT && !e.all_viewports {
                    fail!("acting on secondary windows needs eframe 0.33 or newer (reading them works)");
                }
                t.vp = w.vp;
                if !w.revealed() || $only {
                    if !allow_reveal {
                        fail!("could not scroll {} into view", w.describe());
                    }
                    if !w.revealed() {
                        log::info!(target: "ctl.action", "scrolling to {}", w.describe());
                    }
                    t.reveal = Some(Reveal { id: w.id, tries: 0, last: Rect::NOTHING, still: 0, only: $only });
                    t.deadline = Instant::now() + Duration::from_secs(30);
                    return Some(t);
                }
            }};
        }

        match cmd.as_str() {
            "widgets" | "list" => {
                let filter = free.join(" ").to_lowercase();
                let all = op.get("all").is_some_and(|v| yes(v));
                let vps = op.get("viewport").map(|v| matching_viewports(e, v));
                let mut ws: Vec<&W> = e
                    .widgets
                    .iter()
                    .filter(|w| all || (w.info.is_some() && w.visible()))
                    .filter(|w| vps.as_ref().is_none_or(|l| l.contains(&w.vp)))
                    .filter(|w| filter.is_empty() || w.label().to_lowercase().contains(&filter) || w.kind.to_lowercase() == filter)
                    .collect();
                ws.sort_by(|a, b| {
                    (a.vp != ViewportId::ROOT, vp_hex(a.vp), a.layer.order)
                        .cmp(&(b.vp != ViewportId::ROOT, vp_hex(b.vp), b.layer.order))
                        .then(reading_order(a, b))
                });
                let list: Vec<Value> = ws.iter().map(|w| w.json()).collect();
                t.req.reply(json!({"ok": true, "total": list.len(), "widgets": list}));
                None
            }
            "viewports" => {
                let list: Vec<Value> = e
                    .views
                    .iter()
                    .map(|v| {
                        json!({
                            "id": vp_hex(v.vp),
                            "title": v.title,
                            "root": v.vp == ViewportId::ROOT,
                            "size": [v.screen.width().round(), v.screen.height().round()],
                            "focused": v.focused,
                            "widgets": e.widgets.iter().filter(|w| w.vp == v.vp && w.info.is_some() && w.visible()).count(),
                        })
                    })
                    .collect();
                t.req.reply(json!({"ok": true, "total": list.len(), "viewports": list}));
                None
            }
            "read" => {
                let f = widget!(&free);
                t.req.reply(json!({"ok": true, "matches": f.total, "widget": f.w.json()}));
                None
            }
            "assert" | "check" => {
                let sel = selector(&free, &op);
                let r = find(e, &sel);
                if op.get("exists").is_some_and(|v| !yes(v)) {
                    match r {
                        Err(_) => t.req.reply(json!({"ok": true})),
                        Ok(f) => t.req.reply(json!({"ok": false, "error": format!("should not exist: {sel}"), "widget": f.w.json()})),
                    }
                    return None;
                }
                let w = match r {
                    Ok(f) => f.w,
                    Err(err) => fail!("{err}"),
                };
                let mut failures = Vec::new();
                if let Some(exp) = op.get("text")
                    && w.label() != clean(exp)
                {
                    failures.push(format!("text: expected «{exp}», got «{}»", w.label()));
                }
                if let Some(exp) = op.get("value").map(|v| v.replace("\\n", "\n")) {
                    let exp = exp.as_str();
                    let num = w.info.as_ref().and_then(|i| i.value);
                    let ok = match (w.current.as_deref(), num, exp.parse::<f64>()) {
                        (Some(actual), _, _) => actual == exp,
                        (None, Some(v), Ok(n)) => (v - n).abs() < 1e-3,
                        _ => false,
                    };
                    if !ok {
                        let actual = w.current.clone().or_else(|| num.map(|v| v.to_string()));
                        failures.push(format!("value: expected «{exp}», got {actual:?}"));
                    }
                }
                if let Some(exp) = op.get("selected") {
                    let actual = w.info.as_ref().and_then(|i| i.selected);
                    if actual != Some(yes(exp)) {
                        failures.push(format!("selected: expected {}, got {actual:?}", yes(exp)));
                    }
                }
                if let Some(exp) = op.get("enabled")
                    && w.enabled != yes(exp)
                {
                    failures.push(format!("enabled: expected {}, got {}", yes(exp), w.enabled));
                }
                if failures.is_empty() {
                    t.req.reply(json!({"ok": true, "widget": w.json()}));
                } else {
                    t.req.reply(json!({"ok": false, "error": failures.join("; "), "widget": w.json()}));
                }
                None
            }
            "click" | "right_click" | "double_click" | "hover" => {
                let f = widget!(&free);
                act_on!(&f.w, false);
                let pt = point(&f.w, &op);
                t.steps = match cmd.as_str() {
                    "right_click" => click(pt, PointerButton::Secondary, 1),
                    "double_click" => click(pt, PointerButton::Primary, 2),
                    "hover" => click(pt, PointerButton::Primary, 0),
                    _ => click(pt, PointerButton::Primary, 1),
                };
                log::info!(target: "ctl.action", "{cmd} {} at ({:.0},{:.0})", f.w.describe(), pt.x, pt.y);
                t.extra.insert("widget".into(), f.w.json());
                if f.total > 1 {
                    t.extra.insert("warning".into(), format!("{} matches; the chosen one was used (use n= for another)", f.total).into());
                }
                Some(t)
            }
            "scroll_to" => {
                let f = widget!(&free);
                act_on!(&f.w, true);
                None
            }
            "click_xy" => {
                let (Some(x), Some(y)) = (
                    free.first().and_then(|v| v.parse::<f32>().ok()),
                    free.get(1).and_then(|v| v.parse::<f32>().ok()),
                ) else {
                    fail!("usage: click_xy <x> <y> [viewport=]")
                };
                t.vp = match target_vp(e, &op, ViewportId::ROOT) {
                    Ok(v) => v,
                    Err(err) => fail!("{err}"),
                };
                if t.vp != ViewportId::ROOT && !e.all_viewports {
                    fail!("acting on secondary windows needs eframe 0.33 or newer (reading them works)");
                }
                let pt = Pos2::new(x, y);
                if let Some(w) = widget_at(e, t.vp, pt) {
                    t.extra.insert("widget".into(), w.json());
                }
                t.steps = click(pt, PointerButton::Primary, 1);
                Some(t)
            }
            "type" => {
                let s = free.join(" ");
                if s.is_empty() {
                    fail!("usage: type <text>");
                }
                t.vp = e.keyboard_vp();
                if e.view(t.vp).is_none_or(|v| v.focus.is_none()) {
                    t.extra.insert("warning".into(), "no widget has the focus".into());
                }
                t.steps = text(&s);
                Some(t)
            }
            "fill" => {
                let Some(s) = op.get("text").cloned() else { fail!("usage: fill <sel> text=<text>") };
                let f = widget!(&free);
                if !f.w.enabled {
                    fail!("{} is disabled", f.w.describe());
                }
                act_on!(&f.w, false);
                let pt = point(&f.w, &op);
                t.steps = click(pt, PointerButton::Primary, 1);
                t.steps.push_back(key("ctrl+A").unwrap());
                t.steps.push_back(key("Delete").unwrap());
                t.steps.extend(text(&s));
                log::info!(target: "ctl.action", "fill {}", f.w.describe());
                t.extra.insert("widget".into(), f.w.json());
                Some(t)
            }
            "key" | "keys" => {
                if free.is_empty() {
                    fail!("usage: key <combo> [...]");
                }
                t.vp = e.keyboard_vp();
                for c in &free {
                    match key(c) {
                        Ok(evs) => t.steps.push_back(evs),
                        Err(err) => fail!("{err}"),
                    }
                }
                Some(t)
            }
            "scroll" => {
                let Some(dy) = free.first().and_then(|v| v.parse::<f32>().ok()) else {
                    fail!("usage: scroll <px> [<sel>]")
                };
                let pt = if free.len() > 1 || ["type", "id", "near"].iter().any(|k| op.contains_key(*k)) {
                    let f = widget!(&free[1..]);
                    act_on!(&f.w, false);
                    point(&f.w, &HashMap::new())
                } else {
                    t.vp = match target_vp(e, &op, ViewportId::ROOT) {
                        Ok(v) => v,
                        Err(err) => fail!("{err}"),
                    };
                    let v = e.view(t.vp);
                    v.and_then(|v| v.pointer).unwrap_or(v.map(|v| v.screen.center()).unwrap_or(e.root_screen().center()))
                };
                t.steps.push_back(vec![Event::PointerMoved(pt)]);
                t.steps.push_back(vec![compat::wheel(vec2(0.0, -dy))]);
                Some(t)
            }
            "wait" => {
                let ms = op.get("ms").and_then(|v| v.parse::<u64>().ok()).unwrap_or(5000);
                let exists = !op.get("exists").is_some_and(|v| !yes(v));
                t.wait = Some(Wait { sel: selector(&free, &op), exists });
                t.deadline = Instant::now() + Duration::from_millis(ms);
                Some(t)
            }
            "frames" => {
                t.buffer = free.first().and_then(|v| v.parse().ok()).unwrap_or(1);
                Some(t)
            }
            "screenshot" => {
                t.vp = match target_vp(e, &op, ViewportId::ROOT) {
                    Ok(v) => v,
                    Err(err) => fail!("{err}"),
                };
                let path = PathBuf::from(if free.is_empty() { format!("screenshot-{}.png", e.frame) } else { free.join(" ") });
                let (tx, rx) = mpsc::channel();
                if let Some(tx) = compat::request_screenshot(ctx, t.vp, tx) {
                    e.shot_waiters.push((t.vp, tx));
                }
                t.shot = Some((path, rx, Instant::now() + Duration::from_secs(5)));
                repaint(ctx, t.vp);
                Some(t)
            }
            "state" => {
                let vp = match target_vp(e, &op, ViewportId::ROOT) {
                    Ok(v) => v,
                    Err(err) => fail!("{err}"),
                };
                let v = e.view(vp);
                let focus = v.and_then(|v| v.focus).and_then(|f| e.widgets.iter().find(|w| w.id == f)).map(W::json);
                let screen = v.map(|v| v.screen).unwrap_or(Rect::NOTHING);
                t.req.reply(json!({
                    "ok": true,
                    "frame": e.frame,
                    "window": [screen.width().round(), screen.height().round()],
                    "pointer": v.and_then(|v| v.pointer).map(|p| [p.x.round(), p.y.round()]),
                    "focus": focus,
                    "visible_widgets": e.widgets.iter().filter(|w| w.vp == vp && w.info.is_some() && w.visible()).count(),
                    "viewports": e.views.len(),
                }));
                None
            }
            "close" => {
                let vp = match target_vp(e, &op, ViewportId::ROOT) {
                    Ok(v) => v,
                    Err(err) => fail!("{err}"),
                };
                log::info!(target: "ctl.action", "Close requested by command{}", if vp == ViewportId::ROOT { String::new() } else { format!(" (window {})", vp_hex(vp)) });
                ctx.send_viewport_cmd_to(vp, egui::ViewportCommand::Close);
                repaint(ctx, vp);
                t.req.reply(json!({"ok": true}));
                None
            }
            _ if e.app_names.contains(&cmd) => {
                // Runs in `update`, with access to the app.
                e.app_pending.push(t.req);
                ctx.request_repaint();
                None
            }
            _ => fail!("unknown command: {cmd} (use 'help')"),
        }
    }
}
