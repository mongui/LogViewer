//! Toast notifications: short messages in the bottom-right corner that disappear by
//! themselves.

use std::time::Duration;

use egui::{Color32, RichText, Stroke};

use crate::icons;
use crate::theme::{self, Theme};
use crate::widgets::with_icon;

/// Kind of a toast: sets its colour and icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    /// Neutral information ([`Theme::info`]).
    Info,
    /// An operation succeeded ([`Theme::success`]).
    Success,
    /// Something needs attention ([`Theme::warning`]).
    Warning,
    /// An operation failed ([`Theme::danger`]).
    Error,
}

impl ToastKind {
    /// Background colour in `theme`.
    pub fn color(self, theme: &Theme) -> Color32 {
        match self {
            Self::Info => theme.info,
            Self::Success => theme.success,
            Self::Warning => theme.warning,
            Self::Error => theme.danger,
        }
    }

    /// Icon shown before the text.
    pub fn icon(self) -> &'static str {
        match self {
            Self::Info => icons::INFO,
            Self::Success => icons::CHECK_CIRCLE,
            Self::Warning => icons::WARNING,
            Self::Error => icons::ERROR,
        }
    }
}

#[derive(Clone, Debug)]
struct Toast {
    text: String,
    kind: ToastKind,
    /// Time (`InputState::time`) at which it disappears; set when first shown.
    expires_at: Option<f64>,
}

/// Queue of toast notifications. Keep one in the app state, add toasts from anywhere, and
/// call [`Toasts::show`] once per frame.
///
/// ```
/// # use rust_ui::egui;
/// # egui::__run_test_ctx(|ctx| {
/// let mut toasts = rust_ui::Toasts::default();
/// toasts.success("Saved");
/// toasts.show(ctx); // at the end of `update`
/// # });
/// ```
#[derive(Clone, Debug, Default)]
pub struct Toasts {
    list: Vec<Toast>,
}

impl Toasts {
    /// Time each toast stays on screen.
    pub const DURATION: Duration = Duration::from_secs(3);
    /// Width of each toast, in points.
    pub const WIDTH: f32 = 300.0;

    /// Adds a toast of the given kind.
    pub fn push(&mut self, kind: ToastKind, text: impl Into<String>) {
        self.list.push(Toast {
            text: text.into(),
            kind,
            expires_at: None,
        });
    }

    /// Adds an [`ToastKind::Info`] toast.
    pub fn info(&mut self, text: impl Into<String>) {
        self.push(ToastKind::Info, text);
    }

    /// Adds a [`ToastKind::Success`] toast.
    pub fn success(&mut self, text: impl Into<String>) {
        self.push(ToastKind::Success, text);
    }

    /// Adds a [`ToastKind::Warning`] toast.
    pub fn warning(&mut self, text: impl Into<String>) {
        self.push(ToastKind::Warning, text);
    }

    /// Adds an [`ToastKind::Error`] toast.
    pub fn error(&mut self, text: impl Into<String>) {
        self.push(ToastKind::Error, text);
    }

    /// Number of toasts waiting or on screen.
    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// `true` when there is nothing to show.
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Draws the toasts above everything else and drops the expired ones. Call it once per
    /// frame. It only asks for a repaint when the next toast is due to disappear, so idle
    /// toasts cost no CPU.
    pub fn show(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let duration = Self::DURATION.as_secs_f64();
        self.list
            .retain_mut(|t| *t.expires_at.get_or_insert(now + duration) > now);
        let Some(next) = self
            .list
            .iter()
            .filter_map(|t| t.expires_at)
            .reduce(f64::min)
        else {
            return;
        };
        ctx.request_repaint_after(Duration::from_secs_f64((next - now).max(0.0)));

        let theme = theme::current(ctx);
        egui::Area::new(crate::compat::id("rust_ui::toasts"))
            .order(egui::Order::Tooltip)
            .anchor(egui::Align2::RIGHT_BOTTOM, [-16.0, -40.0])
            .interactable(false)
            .show(ctx, |ui| {
                ui.set_width(Self::WIDTH);
                let margin = crate::compat::margin_xy(14.0, 10.0);
                for toast in &self.list {
                    egui::Frame::popup(ui.style())
                        .fill(toast.kind.color(&theme))
                        .stroke(Stroke::NONE)
                        .inner_margin(margin)
                        .show(ui, |ui| {
                            ui.set_width(Self::WIDTH - margin.sum().x);
                            let text = RichText::new(with_icon(toast.kind.icon(), &toast.text))
                                .color(theme.on_color)
                                .strong();
                            ui.add(crate::compat::wrap(egui::Label::new(text)));
                        });
                    ui.add_space(6.0);
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame_at(ctx: &egui::Context, time: f64, toasts: &mut Toasts) {
        let input = egui::RawInput {
            time: Some(time),
            ..Default::default()
        };
        crate::compat::run(ctx, input, |ctx| toasts.show(ctx));
    }

    #[test]
    fn toasts_expire_after_their_duration() {
        let ctx = egui::Context::default();
        let mut toasts = Toasts::default();
        toasts.success("a");
        frame_at(&ctx, 10.0, &mut toasts);
        toasts.error("b");
        frame_at(&ctx, 11.0, &mut toasts);
        assert_eq!(toasts.len(), 2);
        frame_at(&ctx, 13.5, &mut toasts);
        assert_eq!(toasts.len(), 1, "the first one expires at 13 s");
        frame_at(&ctx, 14.5, &mut toasts);
        assert!(toasts.is_empty());
    }

    #[test]
    fn kinds_have_distinct_colors() {
        let kinds = [
            ToastKind::Info,
            ToastKind::Success,
            ToastKind::Warning,
            ToastKind::Error,
        ];
        for (i, a) in kinds.iter().enumerate() {
            for b in &kinds[i + 1..] {
                assert_ne!(a.color(&Theme::LIGHT), b.color(&Theme::LIGHT));
            }
        }
    }
}
