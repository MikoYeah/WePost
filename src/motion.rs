use gpui::{
    Animation, AnimationExt, AnyElement, ElementId, Hsla, SpringAnimation, SpringConfig, div,
    prelude::*, px, relative,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static REDUCE_MOTION: AtomicBool = AtomicBool::new(false);

pub fn set_reduce_motion(enabled: bool) {
    REDUCE_MOTION.store(enabled, Ordering::Relaxed);
}

pub fn is_reduce_motion() -> bool {
    REDUCE_MOTION.load(Ordering::Relaxed)
}

/// Sync OS reduced-motion accessibility preference via environment or platform defaults (#163).
#[allow(dead_code)]
pub fn detect_os_reduce_motion() -> bool {
    std::env::var("WEPOST_REDUCE_MOTION")
        .ok()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
}

/// Tactile, crisp spring for toggles, tabs, and micro-interactions.
/// Windows uses critically-damped WinUI 3 Fluent deceleration (zero wobble);
/// macOS/Linux uses Apple-like velvety spring physics.
#[cfg(target_os = "windows")]
pub const SPRING_SNAPPY: SpringConfig = SpringConfig::new(480.0, 44.0, 1.0);
#[cfg(not(target_os = "windows"))]
pub const SPRING_SNAPPY: SpringConfig = SpringConfig::new(420.0, 32.0, 1.0);

/// Smooth, velvety spring for sidebars and modals.
#[cfg(target_os = "windows")]
pub const SPRING_GENTLE: SpringConfig = SpringConfig::new(340.0, 37.0, 1.0);
#[cfg(not(target_os = "windows"))]
pub const SPRING_GENTLE: SpringConfig = SpringConfig::new(280.0, 29.0, 1.0);

/// Light, airy spring for popovers and dropdown menus.
#[cfg(target_os = "windows")]
pub const SPRING_POPOVER: SpringConfig = SpringConfig::new(460.0, 42.0, 0.92);
#[cfg(not(target_os = "windows"))]
pub const SPRING_POPOVER: SpringConfig = SpringConfig::new(400.0, 30.0, 0.88);

/// Fast spring for native toggle switches.
#[cfg(target_os = "windows")]
pub const SPRING_SWITCH: SpringConfig = SpringConfig::new(560.0, 46.0, 0.90);
#[cfg(not(target_os = "windows"))]
pub const SPRING_SWITCH: SpringConfig = SpringConfig::new(520.0, 34.0, 0.85);

/// Standard motion duration tokens.
#[allow(dead_code)]
pub const DUR_MICRO: Duration = Duration::from_millis(100);
#[allow(dead_code)]
pub const DUR_FAST: Duration = Duration::from_millis(160);
#[allow(dead_code)]
pub const DUR_NORMAL: Duration = Duration::from_millis(240);

/// Cubic ease-out curve for crisp content reveals.
pub fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

/// Cubic ease-in curve for subtle exits.
#[allow(dead_code)]
pub fn ease_in_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t
}

/// Smooth symmetric ease-in-out curve for progress sweeps and tab indicators.
#[allow(dead_code)]
pub fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// Quintic ease-out curve for ultra-smooth deceleration.
#[allow(dead_code)]
pub fn ease_out_quint(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv.powi(5)
}

/// Hue-safe HSLA interpolation: avoids muddy rainbow hue sweeps when transitioning
/// between neutral grays (`s < 0.01`) and saturated brand accents, and takes the
/// shortest circular arc between chromatic hues.
pub fn lerp_hsla(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let t = t.clamp(0.0, 1.0);
    let h = if a.s < 0.01 {
        b.h
    } else if b.s < 0.01 {
        a.h
    } else {
        let mut dh = b.h - a.h;
        if dh > 0.5 {
            dh -= 1.0;
        } else if dh < -0.5 {
            dh += 1.0;
        }
        (a.h + dh * t).rem_euclid(1.0)
    };
    Hsla {
        h,
        s: a.s + (b.s - a.s) * t,
        l: a.l + (b.l - a.l) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

/// Wraps a popover / dropdown panel with a reflow-free spring slide-down + fade-in entrance.
pub fn animate_popover(id: impl Into<ElementId>, content: impl IntoElement) -> AnyElement {
    if is_reduce_motion() {
        return div().child(content).into_any_element();
    }
    div()
        .relative()
        .child(content)
        .with_spring(
            id,
            SpringAnimation::new(SPRING_POPOVER)
                .to(1.0_f32)
                .from(0.0_f32),
            |el, v| {
                let opacity = v.clamp(0.0, 1.0);
                let dy = (1.0 - v) * -6.0;
                el.opacity(opacity).top(px(dy))
            },
        )
        .into_any_element()
}

/// Wraps a modal dialog card with a reflow-free spring lift-up + fade-in entrance.
pub fn animate_modal_card(id: impl Into<ElementId>, content: impl IntoElement) -> AnyElement {
    if is_reduce_motion() {
        return div().child(content).into_any_element();
    }
    div()
        .relative()
        .child(content)
        .with_spring(
            id,
            SpringAnimation::new(SPRING_GENTLE)
                .to(1.0_f32)
                .from(0.0_f32),
            |el, v| {
                let opacity = v.clamp(0.0, 1.0);
                let dy = (1.0 - v) * 12.0;
                el.opacity(opacity).top(px(dy))
            },
        )
        .into_any_element()
}

/// Wraps a toast pill with a snappy, reflow-free upward spring pop-in.
pub fn animate_toast(id: impl Into<ElementId>, content: impl IntoElement) -> AnyElement {
    if is_reduce_motion() {
        return div().child(content).into_any_element();
    }
    div()
        .relative()
        .child(content)
        .with_spring(
            id,
            SpringAnimation::new(SPRING_SNAPPY)
                .to(1.0_f32)
                .from(0.0_f32),
            |el, v| {
                let opacity = v.clamp(0.0, 1.0);
                let dy = (1.0 - v) * 6.0;
                el.opacity(opacity).top(px(dy))
            },
        )
        .into_any_element()
}

/// Subtle, fast content reveal (160ms ease-out fade, reflow-free) for new responses.
pub fn animate_reveal(id: impl Into<ElementId>, content: impl IntoElement) -> AnyElement {
    if is_reduce_motion() {
        return div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .child(content)
            .into_any_element();
    }
    div()
        .size_full()
        .relative()
        .flex()
        .flex_col()
        .min_h_0()
        .child(content)
        .with_animation(
            id,
            Animation::new(Duration::from_millis(160)).with_easing(ease_out_cubic),
            |el, t| el.opacity(t),
        )
        .into_any_element()
}

/// Three staggered pulsing dots for the Send button & loading indicators (reflow-free).
pub fn render_loading_dots(id_prefix: &'static str, color: Hsla, size_px: f32) -> AnyElement {
    if is_reduce_motion() {
        return div()
            .flex()
            .items_center()
            .gap(px(3.5))
            .children((0..3usize).map(|idx| {
                div()
                    .w(px(size_px))
                    .h(px(size_px))
                    .rounded_full()
                    .bg(color)
                    .opacity(0.45 + idx as f32 * 0.25)
            }))
            .into_any_element();
    }
    div()
        .flex()
        .items_center()
        .gap(px(3.5))
        .children((0..3usize).map(|idx| {
            let phase_offset = idx as f32 * 0.22;
            div()
                .relative()
                .w(px(size_px))
                .h(px(size_px))
                .rounded_full()
                .bg(color)
                .with_animation(
                    ElementId::Name(format!("{id_prefix}-{idx}").into()),
                    Animation::new(Duration::from_millis(900))
                        .repeat_synced()
                        .with_max_fps(30.0),
                    move |el, t| {
                        let p = (t + phase_offset) % 1.0;
                        let wave = (p * std::f32::consts::TAU).sin() * 0.5 + 0.5;
                        let alpha = 0.30 + 0.70 * wave;
                        let lift = -wave * 2.0;
                        el.opacity(alpha).top(px(lift))
                    },
                )
        }))
        .into_any_element()
}

/// Smooth horizontal indeterminate sweep bar that spans edge-to-edge at any pane width.
pub fn render_loading_sweep_bar(accent: Hsla, track_bg: Hsla) -> AnyElement {
    if is_reduce_motion() {
        return div()
            .w_full()
            .h(px(2.5))
            .bg(track_bg)
            .child(div().w(relative(0.35)).h(px(2.5)).bg(accent))
            .into_any_element();
    }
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
                .w(relative(0.28))
                .rounded_full()
                .bg(accent)
                .with_animation(
                    "loading-sweep-bar",
                    Animation::new(Duration::from_millis(1150))
                        .repeat_synced()
                        .with_max_fps(30.0),
                    |el, t| {
                        let eased = ease_out_cubic(t);
                        let frac = -0.28 + eased * 1.28;
                        let opacity = if t < 0.15 {
                            t / 0.15
                        } else if t > 0.85 {
                            (1.0 - t) / 0.15
                        } else {
                            1.0
                        };
                        el.left(relative(frac)).opacity(opacity)
                    },
                ),
        )
        .into_any_element()
}

/// Crisp status indicator dot (static when idle so the app uses 0% idle CPU and never stutters window zoom).
pub fn render_pulse_dot(_id: &'static str, color: Hsla, size_px: f32) -> AnyElement {
    div()
        .w(px(size_px))
        .h(px(size_px))
        .rounded_full()
        .bg(color)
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
    if is_reduce_motion() {
        let track = if checked { on_color } else { off_color };
        let thumb_x = if checked { 14.0 } else { 0.0 };
        return div()
            .relative()
            .w(px(34.0))
            .h(px(20.0))
            .rounded_full()
            .bg(track)
            .child(
                div()
                    .absolute()
                    .top(px(2.0))
                    .left(px(2.0 + thumb_x))
                    .w(px(16.0))
                    .h(px(16.0))
                    .rounded_full()
                    .bg(thumb_color),
            )
            .into_any_element();
    }
    let target = if checked { 1.0_f32 } else { 0.0_f32 };
    div()
        .relative()
        .w(px(34.0))
        .h(px(20.0))
        .rounded_full()
        .with_spring(
            id,
            SpringAnimation::new(SPRING_SWITCH).to(target),
            move |el, v| {
                let t = v.clamp(0.0, 1.0);
                let track = lerp_hsla(off_color, on_color, t);
                let thumb_x = v.clamp(-0.08, 1.08) * 14.0;
                el.bg(track).child(
                    div()
                        .absolute()
                        .top(px(2.0))
                        .left(px(2.0 + thumb_x))
                        .w(px(16.0))
                        .h(px(16.0))
                        .rounded_full()
                        .bg(thumb_color),
                )
            },
        )
        .into_any_element()
}
