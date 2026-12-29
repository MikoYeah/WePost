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

/// Fast ASCII fast-path + UTF-16 code unit offset conversion (#185): O(1) for ASCII strings!
pub fn utf16_to_utf8_offset(s: &str, utf16_offset: usize) -> usize {
    if s.is_ascii() {
        return utf16_offset.min(s.len());
    }
    let mut u16_count = 0usize;
    for (byte_idx, ch) in s.char_indices() {
        if u16_count >= utf16_offset {
            return byte_idx;
        }
        u16_count += ch.len_utf16();
    }
    s.len()
}

/// Convert char index (used by our cursor) to UTF-16 code unit offset with O(1) ASCII fast-path (#185).
pub fn char_idx_to_utf16(s: &str, char_idx: usize) -> usize {
    if s.is_ascii() {
        return char_idx.min(s.len());
    }
    s.chars().take(char_idx).map(char::len_utf16).sum()
}

/// Convert UTF-8 byte offset to char index safely without ever panicking on
/// out-of-bounds or mid-codepoint byte offsets.
pub fn safe_byte_to_char_idx(s: &str, byte_idx: usize) -> usize {
    let mut clamped = byte_idx.min(s.len());
    while clamped > 0 && !s.is_char_boundary(clamped) {
        clamped -= 1;
    }
    s[..clamped].chars().count()
}

/// Convert UTF-8 byte offset to char index.
pub fn utf8_byte_to_char_idx(s: &str, byte_idx: usize) -> usize {
    safe_byte_to_char_idx(s, byte_idx)
}

/// Normalize and clamp a UTF-16 code-unit range so `start <= end <= s.encode_utf16().count()`.
#[allow(dead_code)]
pub fn clamp_utf16_range(s: &str, range: std::ops::Range<usize>) -> std::ops::Range<usize> {
    let total_u16: usize = s.chars().map(char::len_utf16).sum();
    let lo = range.start.min(range.end).min(total_u16);
    let hi = range.start.max(range.end).min(total_u16);
    lo..hi
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_byte_to_char_idx_never_panics_on_mid_codepoint_cjk_and_emoji() {
        // 'a' (1B, 0..1), '中' (3B, 1..4), '😀' (4B, 4..8), '文' (3B, 8..11), 'z' (1B, 11..12)
        let s = "a中😀文z";
        assert_eq!(s.len(), 12);

        assert_eq!(utf8_byte_to_char_idx(s, 0), 0);
        assert_eq!(utf8_byte_to_char_idx(s, 1), 1);
        // Inside 3-byte CJK '中' (bytes 2, 3) -> walks back to byte 1 -> char 1
        assert_eq!(utf8_byte_to_char_idx(s, 2), 1);
        assert_eq!(utf8_byte_to_char_idx(s, 3), 1);
        assert_eq!(utf8_byte_to_char_idx(s, 4), 2);
        // Inside 4-byte emoji '😀' (bytes 5, 6, 7) -> walks back to byte 4 -> char 2
        assert_eq!(utf8_byte_to_char_idx(s, 5), 2);
        assert_eq!(utf8_byte_to_char_idx(s, 6), 2);
        assert_eq!(utf8_byte_to_char_idx(s, 7), 2);
        assert_eq!(utf8_byte_to_char_idx(s, 8), 3);
        assert_eq!(utf8_byte_to_char_idx(s, 9), 3);
        assert_eq!(utf8_byte_to_char_idx(s, 10), 3);
        assert_eq!(utf8_byte_to_char_idx(s, 11), 4);
        assert_eq!(utf8_byte_to_char_idx(s, 12), 5);
        // Out-of-bounds byte offset clamps cleanly
        assert_eq!(utf8_byte_to_char_idx(s, 999), 5);
        assert_eq!(safe_byte_to_char_idx("", 5), 0);
    }

    #[test]
    #[allow(clippy::reversed_empty_ranges)]
    fn clamp_utf16_range_normalizes_and_clamps_cjk_and_emoji() {
        // UTF-16 lengths: 'a'(1) + '中'(1) + '😀'(2) + '文'(1) + 'z'(1) = 6
        let s = "a中😀文z";
        assert_eq!(clamp_utf16_range(s, 0..6), 0..6);
        assert_eq!(clamp_utf16_range(s, 4..2), 2..4);
        assert_eq!(clamp_utf16_range(s, 2..99), 2..6);
        assert_eq!(clamp_utf16_range(s, 99..1), 1..6);
        assert_eq!(clamp_utf16_range(s, 50..100), 6..6);
        assert_eq!(clamp_utf16_range("", 3..1), 0..0);
    }

    #[test]
    fn utf16_roundtrip_with_cjk_and_emoji() {
        let s = "Hi中文🚀!";
        // char indices: H(0), i(1), 中(2), 文(3), 🚀(4), !(5), end(6)
        // UTF-16 offsets: 0, 1, 2, 3, 4, 6, 7
        assert_eq!(char_idx_to_utf16(s, 4), 4);
        assert_eq!(char_idx_to_utf16(s, 5), 6);
        assert_eq!(char_idx_to_utf16(s, 6), 7);

        let b_after_emoji = utf16_to_utf8_offset(s, 6);
        assert_eq!(&s[b_after_emoji..], "!");
        assert_eq!(safe_byte_to_char_idx(s, b_after_emoji), 5);

        // Mid-surrogate UTF-16 offset (5) must land on a valid UTF-8 boundary
        let b_mid = utf16_to_utf8_offset(s, 5);
        assert!(s.is_char_boundary(b_mid));
    }
}
