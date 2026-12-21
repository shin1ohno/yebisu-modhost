//! Linux headless mod runner; see the crate README for capture and inspection.
//!
//! The library half holds what the runner binary and a receiving client must
//! agree on byte for byte: the reflection tables whose digests the handshake
//! compares.
use yebisu_mod_wire as wire;

/// The wire validation tables of the copied shell. The table is pinned to the
/// copied shell, not inferred from a received frame; its digests are what a
/// renderer's Hello must match.
pub fn tables() -> wire::ValidationTables {
    wire::ValidationTables {
        styles: gpui_shell::snapshot::nullary_styles()
            .into_iter()
            .map(|(name, index)| (index, name.into()))
            .collect(),
        param_styles: gpui_shell::snapshot::param_styles()
            .map(str::to_owned)
            .collect(),
        methods: [
            "id",
            "track_focus",
            "content_focus_handle",
            "track_scroll",
            "overflow_y_scrollbar",
            "overflow_x_scrollbar",
            "tooltip",
            "font_family",
            "key_context",
            "tab_index",
            "tab_stop",
            "role",
            "axis",
            "viewport_from_layout",
            "with_sizing_behavior",
            "with_item_to_measure_index",
            "truncate",
            "drag_window",
            "disabled",
            "text_align",
            "scroll_to_item",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
        callbacks: [
            "on_click",
            "on_size_change",
            "on_mouse_down_left",
            "on_mouse_down_middle",
            "on_mouse_down_right",
            "on_mouse_up_left",
            "on_mouse_up_middle",
            "on_mouse_up_right",
            "on_key_down",
            "on_key_up",
            "on_scroll_wheel",
            "on_mouse_move",
            "on_hover",
            "on_mouse_down_out",
            "on_change",
            "on_item_click",
            "on_item_secondary_click",
            "on_drop",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
        // The headless host's `commands` returns an empty catalog; no actions are negotiated.
        actions: Default::default(),
        slots: ["content", "trigger"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
    }
}
