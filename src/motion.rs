use gpui::{
    div, prelude::*, px, Animation, AnimationExt, AnyElement, ElementId, Hsla, SpringAnimation,
    SpringConfig,
};
use std::time::Duration;

/// Tactile, crisp spring for toggles, tabs, and micro-interactions.
pub const SPRING_SNAPPY: SpringConfig = SpringConfig::new(420.0, 32.0, 1.0);

/// Smooth, velvety spring for sidebars and modals.
pub const SPRING_GENTLE: SpringConfig = SpringConfig::new(280.0, 29.0, 1.0);

/// Light, airy spring for popovers and dropdown menus.
pub const SPRING_POPOVER: SpringConfig = SpringConfig::new(400.0, 30.0, 0.88);

/// Fast spring for native macOS-like toggle switches.
pub const SPRING_SWITCH: SpringConfig = SpringConfig::new(520.0, 34.0, 0.85);

/// Cubic ease-out curve for crisp content reveals.
pub fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

/// Linearly interpolates between two HSLA colors in RGBA-like component space.
pub fn lerp_hsla(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let t = t.clamp(0.0, 1.0);
    Hsla {
        h: a.h + (b.h - a.h) * t,
        s: a.s + (b.s - a.s) * t,
        l: a.l + (b.l - a.l) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

/// Wraps a popover / dropdown panel with a spring slide-down + fade-in entrance.
pub fn animate_popover(id: impl Into<ElementId>, content: impl IntoElement) -> AnyElement {
    div()
        .child(content)
        .with_spring(
            id,
            SpringAnimation::new(SPRING_POPOVER).to(1.0_f32).from(0.0_f32),
            |el, v| {
                let opacity = v.clamp(0.0, 1.0);
                let dy = (1.0 - v) * -7.0;
                el.opacity(opacity).mt(px(dy))
            },
        )
        .into_any_element()
}

/// Wraps a modal dialog card with a spring lift-up + fade-in entrance.
pub fn animate_modal_card(id: impl Into<ElementId>, content: impl IntoElement) -> AnyElement {
    div()
        .child(content)
        .with_spring(
            id,
            SpringAnimation::new(SPRING_GENTLE).to(1.0_f32).from(0.0_f32),
            |el, v| {
                let opacity = v.clamp(0.0, 1.0);
                let dy = (1.0 - v) * 14.0;
                el.opacity(opacity).mt(px(dy))
            },
        )
        .into_any_element()
}

/// Wraps a toast pill with a snappy upward spring pop-in.
pub fn animate_toast(id: impl Into<ElementId>, content: impl IntoElement) -> AnyElement {
    div()
        .child(content)
        .with_spring(
            id,
            SpringAnimation::new(SPRING_SNAPPY).to(1.0_f32).from(0.0_f32),
            |el, v| {
                let opacity = v.clamp(0.0, 1.0);
                let dy = (1.0 - v) * 8.0;
                el.opacity(opacity).mb(px(-dy))
            },
        )
        .into_any_element()
}

/// Subtle, fast content reveal (180ms ease-out fade + 4px micro-lift) for response & tab swaps.
pub fn animate_reveal(id: impl Into<ElementId>, content: impl IntoElement) -> AnyElement {
    div()
        .size_full()
        .flex()
        .flex_col()
        .min_h_0()
        .child(content)
        .with_animation(
            id,
            Animation::new(Duration::from_millis(180)).with_easing(ease_out_cubic),
            |el, t| {
                let dy = (1.0 - t) * 4.0;
                el.opacity(t).mt(px(dy))
            },
        )
        .into_any_element()
}

/// Three staggered pulsing dots for the Send button & loading indicators.
pub fn render_loading_dots(id_prefix: &'static str, color: Hsla, size_px: f32) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(3.5))
        .children((0..3usize).map(|idx| {
            let phase_offset = idx as f32 * 0.22;
            div()
                .w(px(size_px))
                .h(px(size_px))
                .rounded_full()
                .bg(color)
                .with_animation(
                    ElementId::Name(format!("{id_prefix}-{idx}").into()),
                    Animation::new(Duration::from_millis(900)).repeat_synced(),
                    move |el, t| {
                        let p = (t + phase_offset) % 1.0;
                        let wave = (p * std::f32::consts::TAU).sin() * 0.5 + 0.5;
                        let alpha = 0.30 + 0.70 * wave;
                        let lift = -wave * 2.0;
                        el.opacity(alpha).mt(px(lift))
                    },
                )
        }))
        .into_any_element()
}

/// Smooth horizontal indeterminate sweep bar for in-flight HTTP / JRPC requests.
pub fn render_loading_sweep_bar(accent: Hsla, track_bg: Hsla) -> AnyElement {
    div()
        .w_full()
        .h(px(2.5))
        .bg(track_bg)
        .overflow_hidden()
        .relative()
        .child(
            div()
                .absolute()
                .top(px(0.0))
                .h(px(2.5))
                .w(px(140.0))
                .rounded_full()
                .bg(accent)
                .with_animation(
                    "loading-sweep-bar",
                    Animation::new(Duration::from_millis(1150)).repeat_synced(),
                    |el, t| {
                        let eased = ease_out_cubic(t);
                        let x = -140.0 + eased * 720.0;
                        let opacity = if t < 0.15 {
                            t / 0.15
                        } else if t > 0.85 {
                            (1.0 - t) / 0.15
                        } else {
                            1.0
                        };
                        el.left(px(x)).opacity(opacity)
                    },
                ),
        )
        .into_any_element()
}

/// Gentle breathing status dot (e.g. engine ready indicator or 2xx badge).
pub fn render_pulse_dot(id: &'static str, color: Hsla, size_px: f32) -> AnyElement {
    div()
        .w(px(size_px))
        .h(px(size_px))
        .rounded_full()
        .bg(color)
        .with_animation(
            id,
            Animation::new(Duration::from_millis(2400)).repeat_synced(),
            |el, t| {
                let wave = (t * std::f32::consts::TAU).sin() * 0.5 + 0.5;
                el.opacity(0.55 + 0.45 * wave)
            },
        )
        .into_any_element()
}

/// macOS-style spring-animated toggle switch (no click handler attached — wrap in an interactive container).
pub fn render_spring_switch(
    id: impl Into<ElementId>,
    checked: bool,
    on_color: Hsla,
    off_color: Hsla,
    thumb_color: Hsla,
) -> AnyElement {
    let target = if checked { 1.0_f32 } else { 0.0_f32 };
    div()
        .w(px(34.0))
        .h(px(20.0))
        .rounded_full()
        .p(px(2.0))
        .flex()
        .items_center()
        .with_spring(
            id,
            SpringAnimation::new(SPRING_SWITCH).to(target),
            move |el, v| {
                let t = v.clamp(0.0, 1.0);
                let track = lerp_hsla(off_color, on_color, t);
                let thumb_x = v.clamp(-0.08, 1.08) * 14.0;
                el.bg(track).child(
                    div()
                        .w(px(16.0))
                        .h(px(16.0))
                        .rounded_full()
                        .bg(thumb_color)
                        .ml(px(thumb_x)),
                )
            },
        )
        .into_any_element()
}
