//! Text chat client feature.

mod author_role_resolution;
mod compose;
mod history;
mod history_loading_state;
mod history_refresh;
mod history_status;
mod history_viewport;
mod image_attachment;
mod message_changes;
mod message_date;
mod message_date_divider;
mod message_edit_dialog;
mod message_group;
mod message_item;
mod message_navigation;
mod messages;
mod panel;
mod pins;
mod pins_panel;
pub(crate) mod read_only_notice;
pub(crate) mod realtime;
mod reply_actions;
mod reply_quote;
mod room_events;
mod room_pins;
mod scroll;
mod scroll_anchor;
mod scroll_anchor_runtime;
mod surface;
mod virtual_list;

/// Общая ширина списка сообщений.
pub(crate) const CHAT_CONTENT_CLASS: &str = "mx-auto flex min-w-0 w-full max-w-5xl flex-col gap-5";
pub(crate) use history_loading_state::ChatHistoryLoadingState;
pub(crate) use history_viewport::use_history_overflow;
pub(crate) use message_date::{friendly_message_date, full_message_datetime, message_day_key};
pub(crate) use message_date_divider::ChatMessageDateDivider;
pub(crate) use message_edit_dialog::InlineMessageEditState;
pub(crate) use message_group::ChatMessageGroup;
pub(crate) use message_item::{ChatMessageItem, message_time};
pub(crate) use messages::{group_consecutive_messages, is_appearing_message};
pub(crate) use scroll::{
    ScrollCommand, apply_scroll_command, capture_scroll_position, update_near_bottom_state,
};
pub(crate) use surface::{RoomChatSurface, RoomChatSurfaceMode};
pub(crate) use virtual_list::{
    VirtualChatLayout, VirtualChatRow, estimated_group_height, estimated_image_preview_height,
    prepare_text_chat_groups,
};
