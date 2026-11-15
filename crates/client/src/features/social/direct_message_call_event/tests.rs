use cheenhub_contracts::rest::DmCallEvent;

use super::call_event_label;

#[test]
fn completed_direct_call_shows_duration() {
    assert_eq!(
        call_event_label(&DmCallEvent::DirectEnded {
            duration_seconds: 125
        }),
        "Звонок завершён · 2 мин 5 сек"
    );
    assert_eq!(
        call_event_label(&DmCallEvent::DirectEnded {
            duration_seconds: 3660
        }),
        "Звонок завершён · 1 ч 1 мин"
    );
}

#[test]
fn missed_room_invite_includes_room_and_server_names() {
    assert_eq!(
        call_event_label(&DmCallEvent::RoomInviteMissed {
            server_name: "Сервер".to_owned(),
            room_name: "Игровая".to_owned(),
        }),
        "Пропущено приглашение в «Игровая» · Сервер"
    );
}
