use gpui::{
    App, Bounds, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler, FocusHandle,
    GlobalElementId, InspectorElementId, LayoutId, Pixels, Style, Window,
};

/// Zero-layout GPUI element that registers an `EntityInputHandler` on every paint frame
/// whenever `focus_handle` is focused — enabling native macOS/Windows/Linux IME
/// (Chinese Pinyin / Wubi / Japanese / Korean candidate window composition).
pub struct ImeBridge<V: EntityInputHandler> {
    entity: Entity<V>,
    focus_handle: FocusHandle,
}

impl<V: EntityInputHandler> ImeBridge<V> {
    pub fn new(entity: Entity<V>, focus_handle: FocusHandle) -> Self {
        Self {
            entity,
            focus_handle,
        }
    }
}

impl<V: EntityInputHandler> Element for ImeBridge<V> {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some("wepost-ime-bridge".into())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let layout_id = window.request_layout(Style::default(), [], cx);
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.handle_input(
            &self.focus_handle,
            ElementInputHandler::new(bounds, self.entity.clone()),
            cx,
        );
    }
}

/// Convert UTF-16 code unit offset (used by OS IME APIs) to UTF-8 byte offset in `s`.
pub fn utf16_to_utf8_offset(s: &str, utf16_offset: usize) -> usize {
    let mut u16_count = 0usize;
    for (byte_idx, ch) in s.char_indices() {
        if u16_count >= utf16_offset {
            return byte_idx;
        }
        u16_count += ch.len_utf16();
    }
    s.len()
}

/// Convert char index (used by our cursor) to UTF-16 code unit offset.
pub fn char_idx_to_utf16(s: &str, char_idx: usize) -> usize {
    s.chars().take(char_idx).map(char::len_utf16).sum()
}

/// Convert UTF-8 byte offset to char index.
pub fn utf8_byte_to_char_idx(s: &str, byte_idx: usize) -> usize {
    let clamped = byte_idx.min(s.len());
    s[..clamped].chars().count()
}
