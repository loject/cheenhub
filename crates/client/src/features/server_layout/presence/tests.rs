use super::*;

#[test]
fn removed_row_retains_slot_until_deadline() {
    let now = Instant::now();
    let old = vec![(1, None), (2, None), (3, None)];
    let next = merge_rows(&old, &[1, 3], |id| *id, now);

    assert_eq!(
        next.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    assert!(next[1].1.is_some());
    assert_eq!(
        merge_rows(&next, &[1, 3], |id| *id, now + Duration::from_millis(220)),
        vec![(1, None), (3, None)]
    );
}

#[test]
fn returning_row_cancels_exit_without_duplicate() {
    let now = Instant::now();
    let old = vec![(1, Some(now + Duration::from_millis(100))), (2, None)];

    assert_eq!(
        merge_rows(&old, &[2, 1], |id| *id, now),
        vec![(2, None), (1, None)]
    );
}

#[test]
fn consecutive_removed_rows_keep_their_relative_order() {
    let now = Instant::now();
    let old = vec![(1, None), (2, None), (3, None), (4, None)];
    let next = merge_rows(&old, &[3, 4], |id| *id, now);

    assert_eq!(
        next.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        vec![1, 2, 3, 4]
    );
    assert_eq!(merge_rows(&next, &[3, 4], |id| *id, now), next);
}
