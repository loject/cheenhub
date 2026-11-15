//! Единая человекочитаемая подпись системных событий звонков для ЛС и списка собеседников.

use cheenhub_contracts::rest::DmCallEvent;

/// Возвращает текст события без технических идентификаторов и пустых сообщений.
pub(super) fn call_event_label(event: &DmCallEvent) -> String {
    match event {
        DmCallEvent::DirectMissed => "Пропущенный звонок".to_owned(),
        DmCallEvent::DirectDeclined => "Звонок отклонён".to_owned(),
        DmCallEvent::DirectCancelled => "Звонок отменён".to_owned(),
        DmCallEvent::DirectEnded { duration_seconds } => {
            format!("Звонок завершён · {}", duration_label(*duration_seconds))
        }
        DmCallEvent::RoomInviteMissed {
            server_name,
            room_name,
        } => {
            format!("Пропущено приглашение в «{room_name}» · {server_name}")
        }
        DmCallEvent::RoomInviteDeclined {
            server_name,
            room_name,
        } => {
            format!("Приглашение в «{room_name}» отклонено · {server_name}")
        }
        DmCallEvent::RoomInviteCancelled {
            server_name,
            room_name,
        } => {
            format!("Приглашение в «{room_name}» отменено · {server_name}")
        }
        DmCallEvent::RoomInviteEnded {
            server_name,
            room_name,
            duration_seconds,
        } => {
            format!(
                "Выход из «{room_name}» · {server_name} · {}",
                duration_label(*duration_seconds)
            )
        }
    }
}

fn duration_label(seconds: u64) -> String {
    if seconds >= 3600 {
        format!("{} ч {} мин", seconds / 3600, seconds % 3600 / 60)
    } else if seconds >= 60 {
        format!("{} мин {} сек", seconds / 60, seconds % 60)
    } else {
        format!("{seconds} сек")
    }
}

#[cfg(test)]
mod tests;
