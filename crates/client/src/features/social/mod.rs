//! Клиентская часть друзей и личных сообщений.

pub(crate) mod api;
mod conversation_notice;
mod direct_message_call_event;
mod direct_message_chat_platform;
mod direct_message_editing;
mod direct_message_group;
mod direct_message_history;
mod direct_message_image;
mod direct_message_route;
mod direct_message_scroll_button;
mod direct_message_sending;
mod direct_message_state;
mod direct_message_typing;
mod direct_message_voice_button;
mod direct_message_voice_surface;
mod direct_message_workspace;
mod friend_context_menu;
mod friend_search_modal;
mod open_direct_message_button;
mod page;
mod presentation;
pub(crate) mod realtime;
mod requests_section;
mod social_entries_section;
mod social_list_state;
mod voice_target;

pub(crate) use open_direct_message_button::OpenDirectMessageButton;
pub(crate) use page::SocialPage;
