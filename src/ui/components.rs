//! Independent GPUI `Entity<View>` + `EventEmitter` UI Components (#402).
//! Isolates rendering & state updates to focused view entities rather than redrawing
//! the entire `WePostApp` window on every minor UI change.

use crate::theme::AppTheme;
use gpui::{Context, EventEmitter, Render, SharedString, Window, div, prelude::*, px};

#[derive(Clone, Debug)]
pub enum BadgeEvent {
    Clicked(SharedString),
}

/// Decoupled status/protocol pill component rendered as its own GPUI `Entity`.
pub struct StatusBadgeView {
    pub label: SharedString,
    pub tone: BadgeTone,
    pub theme: AppTheme,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeTone {
    Ok,
    Warn,
    Err,
    Accent,
    Muted,
}

impl EventEmitter<BadgeEvent> for StatusBadgeView {}

impl Render for StatusBadgeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fg = match self.tone {
            BadgeTone::Ok => self.theme.status_ok,
            BadgeTone::Warn => self.theme.status_warn,
            BadgeTone::Err => self.theme.status_err,
            BadgeTone::Accent => self.theme.accent,
            BadgeTone::Muted => self.theme.text_muted,
        };
        let label = self.label.clone();
        div()
            .px(px(6.0))
            .py(px(2.0))
            .rounded(px(4.0))
            .bg(self.theme.bg_subtle)
            .text_size(px(10.5))
            .text_color(fg)
            .cursor_pointer()
            .child(label.clone())
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |_, _, _, cx| {
                    cx.emit(BadgeEvent::Clicked(label.clone()));
                }),
            )
    }
}

#[derive(Clone, Debug)]
pub enum OverlayActionEvent {
    Dismiss,
}

/// Decoupled modal/popover backdrop entity emitting `OverlayActionEvent::Dismiss`.
pub struct OverlayBackdropView {
    pub dim_alpha: f32,
}

impl EventEmitter<OverlayActionEvent> for OverlayBackdropView {}

impl Render for OverlayBackdropView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut bg = gpui::black();
        bg.a = self.dim_alpha.clamp(0.0, 0.85);
        div().absolute().inset_0().bg(bg).on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(|_, _, _, cx| {
                cx.emit(OverlayActionEvent::Dismiss);
            }),
        )
    }
}
