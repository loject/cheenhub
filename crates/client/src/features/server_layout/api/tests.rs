use super::*;
use cheenhub_contracts::server_layout::{LayoutOperation, LayoutOperationStatus, SidebarLayout};
use futures_util::FutureExt;
use std::future::ready;
use uuid::Uuid;

fn response(status: LayoutOperationStatus) -> LayoutOperationResponse {
    LayoutOperationResponse {
        status,
        snapshot: LayoutSnapshot {
            instance_id: Uuid::from_u128(1),
            generation: Uuid::from_u128(42),
            layout: SidebarLayout::default(),
        },
    }
}

#[test]
fn lost_response_retries_same_operation_and_accepts_receipt() {
    let request = LayoutOperationRequest {
        operation_id: Uuid::new_v4(),
        expected_generation: Uuid::from_u128(42),
        expected_revision: 10,
        operation: LayoutOperation::DissolveFolder {
            folder_id: Uuid::new_v4(),
        },
    };
    let mut sent = Vec::new();
    let mut delays = Vec::new();

    let actual = retry_delivery(
        request.operation_id,
        || {
            sent.push(request.clone());
            ready(if sent.len() == 1 {
                Err(DeliveryError::Uncertain("lost response".into()))
            } else {
                Ok(response(LayoutOperationStatus::AlreadyApplied))
            })
        },
        |delay| {
            delays.push(delay);
            ready(())
        },
    )
    .now_or_never()
    .unwrap()
    .unwrap();

    assert_eq!(actual.status, LayoutOperationStatus::AlreadyApplied);
    assert_eq!(sent, vec![request.clone(), request]);
    assert_eq!(delays, vec![250]);
}

#[test]
fn uncertain_delivery_stops_after_bounded_attempts() {
    let mut attempts = 0;
    let mut delays = Vec::new();

    let actual = retry_delivery(
        Uuid::new_v4(),
        || {
            attempts += 1;
            ready(Err(DeliveryError::Uncertain("offline".into())))
        },
        |delay| {
            delays.push(delay);
            ready(())
        },
    )
    .now_or_never()
    .unwrap();

    assert_eq!(actual.unwrap_err(), "offline");
    assert_eq!(attempts, 3);
    assert_eq!(delays, vec![250, 500]);
}

#[test]
fn rejected_delivery_is_not_retried() {
    let mut attempts = 0;

    let actual = retry_delivery(
        Uuid::new_v4(),
        || {
            attempts += 1;
            ready(Err(DeliveryError::Rejected("unauthorized".into())))
        },
        |_| ready(()),
    )
    .now_or_never()
    .unwrap();

    assert_eq!(actual.unwrap_err(), "unauthorized");
    assert_eq!(attempts, 1);
}
