use super::*;
use std::time::Duration;

fn rect(x: f64, y: f64, w: f64) -> VisualRect {
    VisualRect { x, y, w, h: w }
}
fn server(n: u128) -> RowKey {
    RowKey::Server(Uuid::from_u128(n))
}

#[test]
fn moving_between_parents_preserves_server_identity_even_when_folder_is_created_or_removed() {
    let key = server(1);
    let folder = Uuid::from_u128(2);
    let root = [(key, None)];
    let nested = [(RowKey::Folder(folder), None), (key, Some(folder))];
    let before = HashMap::from([(key, rect(0.0, 56.0, 48.0))]);
    let after = HashMap::from([(key, rect(7.0, 5.0, 16.0))]);
    assert_eq!(flight_keys(&root, &nested, &before, &after), vec![key]);
    assert_eq!(flight_keys(&nested, &root, &after, &before), vec![key]);
}

#[test]
fn moving_entire_folder_does_not_duplicate_miniature_motion() {
    let key = server(1);
    let folder = Uuid::from_u128(2);
    let old = [(key, Some(folder))];
    let before = HashMap::from([(key, rect(7.0, 5.0, 16.0))]);
    let after = HashMap::from([(key, rect(7.0, 80.0, 16.0))]);
    assert!(flight_keys(&old, &old, &before, &after).is_empty());
}

#[test]
fn interrupted_flight_starts_from_current_visual_rectangle() {
    let now = Instant::now();
    let from = rect(0.0, 0.0, 48.0);
    let to = rect(20.0, 100.0, 16.0);
    let flight = Flight::new(from, to, 1, now);
    let middle = flight.current(now + Duration::from_millis(100));
    assert!(middle.y > 0.0 && middle.y < 100.0 && middle.w > 16.0 && middle.w < 48.0);
    let reversed = Flight::new(middle, from, 2, now + Duration::from_millis(100));
    assert_eq!(reversed.current(reversed.started), middle);
    assert_eq!(
        reversed.current(reversed.started + Duration::from_millis(200)),
        from
    );
}

#[test]
fn moving_target_preserves_current_position_and_original_deadline() {
    let start = Instant::now();
    let mut flight = Flight::new(rect(0.0, 0.0, 48.0), rect(20.0, 100.0, 16.0), 1, start);
    let first = start + Duration::from_millis(50);
    let middle = flight.current(first);
    assert!(flight.retarget(rect(20.0, 80.0, 16.0), first));
    assert_eq!(flight.current(first), middle);
    let second = start + Duration::from_millis(125);
    let middle = flight.current(second);
    let target = rect(10.0, 60.0, 20.0);
    assert!(flight.retarget(target, second));
    assert_eq!(flight.current(second), middle);
    assert_eq!(flight.current(start + Duration::from_millis(200)), target);
    assert!(!flight.retarget(target, second));
    assert!(!flight.retarget(rect(0.0, 0.0, 48.0), start + Duration::from_millis(201)));
}
