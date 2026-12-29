use crate::theme::{AppTheme, FONT_MONO, FONT_UI, shadow_popover};
use gpui::{App, Context, FontWeight, SharedString, Window, div, point, prelude::*, px};

pub struct WePostTooltip {
    pub text: SharedString,
    pub shortcut: Option<SharedString>,
    pub is_dark: bool,
}

impl gpui::Render for WePostTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let (bg, border, fg, kbd_bg, kbd_fg, shadow_col) = if self.is_dark {
            (
                gpui::rgba(0x262a34ff),
                gpui::rgba(0xffffff1c),
                gpui::rgba(0xedf0f6ff),
                gpui::rgba(0xffffff12),
                gpui::rgba(0xa9b1c2ff),
                gpui::rgba(0x00000052),
            )
        } else {
            (
                gpui::rgba(0xffffffff),
                gpui::rgba(0x00000018),
                gpui::rgba(0x1f2430ff),
                gpui::rgba(0x0000000b),
                gpui::rgba(0x5c6475ff),
                gpui::rgba(0x00000018),
            )
        };
        div()
            .px(px(9.0))
            .py(px(5.0))
            .rounded(px(7.0))
            .bg(bg)
            .border_1()
            .border_color(border)
            .shadow(vec![gpui::BoxShadow {
                color: shadow_col.into(),
                offset: point(px(0.0), px(4.0)),
                blur_radius: px(12.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .font_family(FONT_UI)
            .flex()
            .items_center()
            .gap(px(7.0))
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(fg)
            .whitespace_nowrap()
            .child(self.text.clone())
            .when_some(self.shortcut.clone(), |d, sc| {
                d.child(
                    div()
                        .px(px(4.5))
                        .py(px(1.0))
                        .rounded(px(3.5))
                        .bg(kbd_bg)
                        .font_family(FONT_MONO)
                        .text_size(px(10.0))
                        .text_color(kbd_fg)
                        .child(sc),
                )
            })
    }
}

pub struct TabTooltip {
    pub method: SharedString,
    pub method_fg: gpui::Hsla,
    pub method_bg: gpui::Hsla,
    pub name: SharedString,
    pub url: Option<SharedString>,
    pub bg: gpui::Hsla,
    pub border: gpui::Hsla,
    pub fg: gpui::Hsla,
    pub muted: gpui::Hsla,
    pub shadow: Vec<gpui::BoxShadow>,
}

impl gpui::Render for TabTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(360.0))
            .px(px(10.0))
            .py(px(7.0))
            .rounded(px(8.0))
            .bg(self.bg)
            .border_1()
            .border_color(self.border)
            .shadow(self.shadow.clone())
            .font_family(FONT_UI)
            .flex()
            .flex_col()
            .gap(px(3.5))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .bg(self.method_bg)
                            .flex_shrink_0()
                            .font_family(FONT_MONO)
                            .text_size(px(9.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(self.method_fg)
                            .child(self.method.clone()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(self.fg)
                            .whitespace_nowrap()
                            .truncate()
                            .child(self.name.clone()),
                    ),
            )
            .when_some(self.url.clone(), |d, url| {
                d.child(
                    div()
                        .min_w_0()
                        .font_family(FONT_MONO)
                        .text_size(px(10.5))
                        .text_color(self.muted)
                        .whitespace_nowrap()
                        .truncate()
                        .child(url),
                )
            })
    }
}

pub fn tab_tip_fn(
    method: impl Into<SharedString>,
    method_fg: gpui::Hsla,
    method_bg: gpui::Hsla,
    name: impl Into<SharedString>,
    url: Option<String>,
    theme: &AppTheme,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
    let method: SharedString = method.into();
    let name: SharedString = name.into();
    let url: Option<SharedString> = url.map(Into::into);
    let bg = theme.bg_elevated;
    let border = theme.border_subtle;
    let fg = theme.text_primary;
    let muted = theme.text_muted;
    let shadow = shadow_popover(theme);
    move |_window, cx| {
        cx.new(|_| TabTooltip {
            method: method.clone(),
            method_fg,
            method_bg,
            name: name.clone(),
            url: url.clone(),
            bg,
            border,
            fg,
            muted,
            shadow: shadow.clone(),
        })
        .into()
    }
}

#[allow(dead_code)]
pub fn tip_fn_themed(
    text: impl Into<SharedString>,
    shortcut: Option<String>,
    theme: &AppTheme,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
    tip_fn(text, shortcut, theme.is_dark)
}

pub fn tip_fn(
    text: impl Into<SharedString>,
    shortcut: Option<String>,
    is_dark: bool,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
    let text: SharedString = text.into();
    let shortcut: Option<SharedString> = shortcut.map(Into::into);
    move |_window, cx| {
        let t = text.clone();
        let s = shortcut.clone();
        cx.new(|_| WePostTooltip {
            text: t,
            shortcut: s,
            is_dark,
        })
        .into()
    }
}

#[derive(Clone)]
pub struct DragTreeNode {
    pub id: String,
    pub label: String,
}

#[derive(Clone)]
pub struct DragTabId {
    pub id: String,
    pub label: String,
}

pub struct DragPreview {
    pub label: SharedString,
}

impl gpui::Render for DragPreview {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.0))
            .py(px(5.0))
            .rounded(px(8.0))
            .bg(gpui::rgba(0x1e2027ee))
            .border_1()
            .border_color(gpui::rgba(0x3b82f6cc))
            .font_family(FONT_UI)
            .text_size(px(12.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(gpui::rgba(0xf0f3f8ff))
            .whitespace_nowrap()
            .child(self.label.clone())
    }
}
