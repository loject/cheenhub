//! Переход к сообщению через существующую пагинацию истории.

use std::collections::HashSet;
use std::time::Duration;

use cheenhub_contracts::realtime::TextChatMessage;
use dioxus::dioxus_core::Task;
use dioxus::prelude::*;

use crate::features::runtime::sleep_duration;

use super::history::{HistoryState, HistoryTarget};
use super::realtime;
use super::scroll::ScrollCommand;
use super::scroll_anchor_runtime::AnchorElements;

/// Локальное состояние одного перехода к сообщению.
#[derive(Clone, Copy)]
pub(super) struct MessageNavigation {
    search: Signal<Option<(String, Task)>>,
    highlighted: Signal<Option<String>>,
    error: Signal<Option<String>>,
    highlight_revision: Signal<u64>,
}

/// Создаёт независимое состояние навигации для конкретной комнаты.
pub(super) fn use_message_navigation() -> MessageNavigation {
    MessageNavigation {
        search: use_signal(|| None),
        highlighted: use_signal(|| None),
        error: use_signal(|| None),
        highlight_revision: use_signal(|| 0),
    }
}

impl MessageNavigation {
    /// Идентификатор сообщения, переход к которому сейчас выполняется.
    pub(super) fn busy(self) -> Option<String> {
        self.search.read().as_ref().map(|(id, _)| id.clone())
    }

    /// Последняя ошибка перехода, видимая в интерфейсе комнаты.
    pub(super) fn error(self) -> Option<String> {
        self.error.read().clone()
    }

    /// Идентификатор сообщения, временно подсвеченного в истории.
    pub(super) fn highlighted(self) -> Option<String> {
        self.highlighted.read().clone()
    }

    /// Находит сообщение в загруженном диапазоне или догружает историю до него.
    pub(super) fn jump(
        mut self,
        target: HistoryTarget,
        mut history: HistoryState,
        anchor_elements: AnchorElements,
        message_id: String,
    ) {
        let previous = self.search.write().take();
        if let Some((id, task)) = previous {
            task.cancel();
            history.older_loading.set(false);
            debug!(message_id = %id, "cancelled previous text chat message search");
        }
        if matches!(
            history.pending_scroll.peek().as_ref(),
            Some(ScrollCommand::Jump { .. })
        ) {
            anchor_elements.interacted();
            history.pending_scroll.set(None);
        }
        if history.changes.peek().is_deleted(&message_id) {
            self.error.set(Some("Сообщение удалено.".to_owned()));
            return;
        }
        if (history.initial_loading)() || (history.older_loading)() {
            self.error.set(Some(
                "История загружается. Попробуй ещё раз чуть позже.".to_owned(),
            ));
            return;
        }
        if history.messages.read().is_empty() {
            self.error.set(Some(
                "История пока недоступна. Повтори попытку после загрузки.".to_owned(),
            ));
            return;
        }
        self.error.set(None);
        if history
            .messages
            .peek()
            .iter()
            .any(|message| message.id == message_id)
        {
            self.show_message(&message_id, history.pending_scroll, anchor_elements);
            return;
        }
        if !*history.has_more.peek() {
            self.error
                .set(Some("Сообщение не найдено в доступной истории.".to_owned()));
            return;
        }
        history.older_loading.set(true);
        let search_id = message_id.clone();
        let task = spawn(async move {
            let result = seek_older_pages(&target, &history, &message_id).await;
            match result {
                Ok((pages, has_more)) => {
                    // Сохраняем сообщения, полученные обычными событиями во время загрузки.
                    let current = (history.messages)();
                    let mut merged = merge_pages(pages, current);
                    history.changes.write().reconcile(&mut merged);
                    if merged.iter().any(|message| message.id == message_id) {
                        history.messages.set(merged);
                        history.has_more.set(has_more);
                        self.show_message(&message_id, history.pending_scroll, anchor_elements);
                    } else {
                        self.error
                            .set(Some("Сообщение больше недоступно.".to_owned()));
                    }
                }
                Err(error) => {
                    warn!(server_id = %target.server_id, room_id = %target.room_id,
                        %message_id, %error, "failed to navigate to target message");
                    self.error.set(Some(error));
                }
            }
            history.older_loading.set(false);
            self.search.set(None);
        });
        self.search.set(Some((search_id, task)));
    }

    fn show_message(
        mut self,
        message_id: &str,
        mut pending_scroll: Signal<Option<ScrollCommand>>,
        anchor_elements: AnchorElements,
    ) {
        pending_scroll.set(Some(anchor_elements.jump_command(message_id.to_owned())));
        self.highlighted.set(Some(message_id.to_owned()));
        let next_revision = self.highlight_revision.peek().wrapping_add(1);
        self.highlight_revision.set(next_revision);
        debug!(%message_id, "navigating to target message in text history");
        spawn(async move {
            sleep_duration(Duration::from_secs(3)).await;
            if *self.highlight_revision.peek() == next_revision {
                self.highlighted.set(None);
            }
        });
    }
}

async fn seek_older_pages(
    target: &HistoryTarget,
    history: &HistoryState,
    message_id: &str,
) -> Result<(Vec<Vec<TextChatMessage>>, bool), String> {
    let mut cursor = history
        .messages
        .read()
        .first()
        .map(|m| m.id.clone())
        .ok_or_else(|| "История пока недоступна.".to_owned())?;
    let mut visited = HashSet::new();
    let mut pages = Vec::new();
    loop {
        if !visited.insert(cursor.clone()) {
            return Err("Не удалось продолжить загрузку истории. Попробуй ещё раз.".to_owned());
        }
        let generation = target.registry.author_role_generation(&target.server_id);
        let page = realtime::load_room_history(
            &target.realtime,
            target.server_id.clone(),
            target.room_id.clone(),
            Some(cursor.clone()),
        )
        .await
        .map_err(|error| {
            warn!(server_id = %target.server_id, room_id = %target.room_id,
                %cursor, %error, "failed to load target message history page");
            "Не удалось загрузить старые сообщения. Проверь соединение и повтори.".to_owned()
        })?;
        target.absorb_author_roles(generation, &page);
        let next = next_cursor(message_id, &cursor, &page.messages, page.has_more)?;
        let has_more = page.has_more;
        pages.push(page.messages);
        match next {
            None => {
                debug!(server_id = %target.server_id, room_id = %target.room_id,
                    %message_id, pages = pages.len(), "loaded history up to target message");
                return Ok((pages, has_more));
            }
            Some(next_cursor) => cursor = next_cursor,
        }
    }
}

/// Определяет, нужно ли загружать ещё одну страницу истории.
fn next_cursor(
    target_id: &str,
    previous_cursor: &str,
    page: &[TextChatMessage],
    has_more: bool,
) -> Result<Option<String>, String> {
    if page.iter().any(|message| message.id == target_id) {
        return Ok(None);
    }
    if !has_more {
        return Err("Сообщение не найдено в доступной истории.".to_owned());
    }
    let Some(oldest) = page.first() else {
        return Err("История не содержит следующей страницы.".to_owned());
    };
    if oldest.id == previous_cursor {
        return Err("История не продвинулась при загрузке.".to_owned());
    }
    Ok(Some(oldest.id.clone()))
}

/// Объединяет страницы от старых к новым, сохраняя поступившие realtime-сообщения.
fn merge_pages(
    pages: Vec<Vec<TextChatMessage>>,
    current: Vec<TextChatMessage>,
) -> Vec<TextChatMessage> {
    let mut current = current;
    let current_indices = current
        .iter()
        .enumerate()
        .map(|(index, message)| (message.id.clone(), index))
        .collect::<std::collections::HashMap<_, _>>();
    let mut merged = Vec::new();
    let mut indices = std::collections::HashMap::<String, usize>::new();
    for page in pages.into_iter().rev() {
        for message in page {
            if let Some(&index) = current_indices.get(&message.id) {
                super::message_changes::merge_message_edit(&mut current[index], &message);
            } else if let Some(&index) = indices.get(&message.id) {
                super::message_changes::merge_message_edit(&mut merged[index], &message);
            } else {
                indices.insert(message.id.clone(), merged.len());
                merged.push(message);
            }
        }
    }
    merged.extend(current);
    merged
}

#[cfg(test)]
mod tests;
