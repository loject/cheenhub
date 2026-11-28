use super::*;
use std::time::Duration;

#[test]
fn cross_folder_flight_inherits_unfinished_row_and_parent_motion() {
    let started = Instant::now();
    let folder = Uuid::from_u128(2);
    let key = server(3);
    let rect = VisualRect {
        x: 0.0,
        y: 120.0,
        w: 48.0,
        h: 48.0,
    };
    let offsets = HashMap::from([
        (
            RowKey::Folder(folder),
            Reorder {
                delta: -56.0,
                alternate: false,
                started,
            },
        ),
        (
            key,
            Reorder {
                delta: 24.0,
                alternate: false,
                started,
            },
        ),
    ]);
    let now = started + Duration::from_millis(60);
    let expanded = flight_origin(rect, key, Some(folder), true, &offsets, now);
    let collapsed = flight_origin(rect, key, Some(folder), false, &offsets, now);

    assert!(expanded.y > 88.0 && expanded.y < 120.0);
    assert!(collapsed.y < expanded.y);
    assert_eq!(
        flight_origin(rect, key, Some(folder), true, &offsets, started),
        VisualRect { y: 88.0, ..rect }
    );
    assert_eq!(
        flight_origin(
            rect,
            key,
            Some(folder),
            true,
            &offsets,
            started + Duration::from_millis(180)
        ),
        rect
    );
}

#[test]
fn root_server_flight_starts_from_remaining_reorder_offset() {
    let started = Instant::now();
    let key = server(1);
    let rect = VisualRect {
        x: 0.0,
        y: 100.0,
        w: 48.0,
        h: 48.0,
    };
    let offsets = HashMap::from([(
        key,
        Reorder {
            delta: -80.0,
            alternate: true,
            started,
        },
    )]);
    let midpoint = flight_origin(
        rect,
        key,
        None,
        false,
        &offsets,
        started + Duration::from_millis(90),
    );

    assert!(midpoint.y > 60.0 && midpoint.y < 100.0);
    assert_eq!(
        flight_origin(rect, key, None, false, &offsets, started),
        VisualRect { y: 20.0, ..rect }
    );
}

#[test]
fn removing_and_reordering_rows_animates_surviving_permutation() {
    let (a, b, c, d) = (server(1), server(2), server(3), server(4));
    let old = [(a, None), (b, None), (c, None), (d, None)];
    let next = [(c, None), (a, None), (d, None)];

    assert_eq!(
        reordered_rows(&old, &next),
        std::collections::HashSet::from([a, c])
    );
}

#[test]
fn insertion_and_removal_without_reordering_use_only_flow_motion() {
    let (a, b, c, d) = (server(1), server(2), server(3), server(4));
    let old = [(a, None), (b, None), (c, None)];
    let next = [(d, None), (a, None), (c, None)];

    assert!(reordered_rows(&old, &next).is_empty());
}

#[test]
fn changing_parent_does_not_duplicate_cross_folder_flight() {
    let (a, b) = (server(1), server(2));
    let folder = Uuid::from_u128(3);
    let old = [(a, None), (b, Some(folder))];
    let next = [(b, Some(folder)), (a, Some(folder))];

    assert!(reordered_rows(&old, &next).is_empty());
}

fn server(id: u128) -> RowKey {
    RowKey::Server(Uuid::from_u128(id))
}

fn row(parent: Option<Uuid>, layout: f64, shift: f64) -> Measurement {
    Measurement {
        parent,
        layout,
        shift,
    }
}

#[test]
fn interrupted_reorder_starts_at_current_visual_position() {
    let key = server(1);
    let old = positions(&HashMap::from([(key, row(None, 100.0, 0.0))]));
    let measured = HashMap::from([(key, row(None, 200.0, -40.0))]);

    let offsets = displacement(&old, &positions(&measured), &measured, None);

    assert_eq!(offsets[&key], -140.0);
}

#[test]
fn moving_expanded_folder_does_not_double_child_offset() {
    let id = Uuid::from_u128(2);
    let folder = RowKey::Folder(id);
    let child = server(3);
    let old = positions(&HashMap::from([
        (folder, row(None, 0.0, 0.0)),
        (child, row(Some(id), 56.0, 0.0)),
    ]));
    let measured = HashMap::from([
        (folder, row(None, 112.0, 0.0)),
        (child, row(Some(id), 168.0, 0.0)),
    ]);

    let offsets = displacement(&old, &positions(&measured), &measured, None);

    assert_eq!(offsets[&folder], -112.0);
    assert!(!offsets.contains_key(&child));
}

#[test]
fn interrupted_folder_motion_preserves_child_position() {
    let id = Uuid::from_u128(2);
    let folder = RowKey::Folder(id);
    let child = server(3);
    let old = positions(&HashMap::from([
        (folder, row(None, 112.0, 0.0)),
        (child, row(Some(id), 168.0, 0.0)),
    ]));
    let measured = HashMap::from([
        (folder, row(None, 0.0, -40.0)),
        (child, row(Some(id), 16.0, 0.0)),
    ]);

    let offsets = displacement(&old, &positions(&measured), &measured, None);

    assert_eq!(offsets[&folder], 72.0);

    assert!(!offsets.contains_key(&child));
}

#[test]
fn unrelated_membership_change_keeps_running_reorder_and_deadline() {
    let key = server(1);
    let start = Instant::now();
    let active = HashMap::from([(
        key,
        Reorder {
            delta: -56.0,
            alternate: true,
            started: start,
        },
    )]);
    let old = positions(&HashMap::from([(key, row(None, 56.0, 0.0))]));
    let measured = HashMap::from([
        (key, row(None, 56.0, -20.0)),
        (server(2), row(None, 112.0, 0.0)),
    ]);
    let now = start + Duration::from_millis(60);
    let offsets = update_offsets(
        &old,
        &positions(&measured),
        &measured,
        Some(&Default::default()),
        &active,
        now,
    );

    assert_eq!(offsets[&key].started, start);
    assert!(offsets[&key].alternate);
    assert_eq!(offsets[&key].delta, -56.0);
    assert!(offsets[&key].finished(start + Duration::from_millis(180)));
}

#[test]
fn restarted_reorder_alternates_name_for_each_affected_row() {
    let key = server(1);
    let start = Instant::now();
    let active = HashMap::from([(
        key,
        Reorder {
            delta: -56.0,
            alternate: false,
            started: start,
        },
    )]);
    let old = positions(&HashMap::from([(key, row(None, 56.0, 0.0))]));
    let measured = HashMap::from([(key, row(None, 0.0, -20.0))]);
    let now = start + Duration::from_millis(60);
    let offsets = update_offsets(&old, &positions(&measured), &measured, None, &active, now);

    assert_eq!(offsets[&key].delta, 36.0);
    assert_eq!(offsets[&key].started, now);
    assert!(offsets[&key].alternate);
}
