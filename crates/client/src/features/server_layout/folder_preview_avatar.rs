//! Миниатюра сервера с устойчивой визуальной идентичностью в закрытой папке.

use super::motion::{Motion, RowKey, use_preview_anchor};
use crate::features::app::components::server_avatar::ServerAvatar;
use dioxus::prelude::*;
use uuid::Uuid;

#[component]
pub(super) fn FolderPreviewAvatar(
    id: String,
    name: String,
    avatar_url: Option<String>,
    index: usize,
    present: bool,
    folder_id: Uuid,
    motion: Option<Motion>,
) -> Element {
    let key = RowKey::server(&id);
    let onmounted = use_preview_anchor(motion, key.filter(|_| present), folder_id);
    let flying = motion.is_some_and(|motion| motion.flying(key));
    let x = (index % 2) * 18;
    let y = (index / 2) * 18;
    rsx! {
        div { class: "server-folder-miniature", style: "--mini-x: {x}px; --mini-y: {y}px;", "data-present": "{present}", "data-flying": "{flying}", onmounted,
            ServerAvatar { name, avatar_url, class: "flex size-4 items-center justify-center overflow-hidden rounded-md bg-zinc-700 text-[8px] font-semibold text-zinc-200".to_owned() }
        }
    }
}
