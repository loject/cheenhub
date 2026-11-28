use super::*;

#[test]
fn mutation_budget_limits_burst_and_refills_independently_per_user() {
    let mut budget = MutationBudget::default();
    let user = Uuid::new_v4();
    let other = Uuid::new_v4();
    let now = Instant::now();

    for _ in 0..MUTATION_BURST {
        assert!(budget.try_take(user, now));
    }
    assert!(!budget.try_take(user, now));
    assert!(budget.try_take(other, now));
    assert!(!budget.try_take(user, now + MUTATION_INTERVAL - Duration::from_millis(1)));
    assert!(budget.try_take(user, now + MUTATION_INTERVAL));
    assert!(!budget.try_take(user, now + MUTATION_INTERVAL));

    let restored = now + MUTATION_INTERVAL * (MUTATION_BURST + 1);
    for _ in 0..MUTATION_BURST {
        assert!(budget.try_take(user, restored));
    }
    assert!(!budget.try_take(user, restored));
    assert!(!budget.users.contains_key(&other));
}

#[test]
fn user_capacity_is_released_and_does_not_block_other_users() {
    let admission = LayoutAdmission::default();
    let user = Uuid::new_v4();
    let mut permits = (0..MAX_PER_USER)
        .map(|_| admission.try_reserve(user).unwrap())
        .collect::<Vec<_>>();

    assert!(admission.try_reserve(user).is_err());
    assert!(admission.try_reserve(Uuid::new_v4()).is_ok());
    permits.pop();
    assert!(admission.try_reserve(user).is_ok());
}

#[test]
fn global_capacity_limits_distinct_users() {
    let admission = LayoutAdmission::default();
    let mut permits = (0..MAX_TOTAL)
        .map(|_| admission.try_reserve(Uuid::new_v4()).unwrap())
        .collect::<Vec<_>>();

    assert!(admission.try_reserve(Uuid::new_v4()).is_err());
    permits.pop();
    assert!(admission.try_reserve(Uuid::new_v4()).is_ok());
}

#[test]
fn bulk_jobs_have_independent_bounded_capacity() {
    let admission = LayoutAdmission::default();
    let user = Uuid::new_v4();
    let mut jobs = (0..MAX_BULK_JOBS)
        .map(|_| admission.try_reserve_bulk().unwrap())
        .collect::<Vec<_>>();

    assert!(admission.try_reserve_bulk().is_err());
    let commands = (0..MAX_PER_USER)
        .map(|_| admission.try_reserve(user).unwrap())
        .collect::<Vec<_>>();
    assert!(admission.try_reserve(user).is_err());
    drop(commands);
    jobs.pop();
    assert!(admission.try_reserve_bulk().is_ok());
}

#[test]
fn delivery_budget_limits_replays_independently_of_mutations() {
    let admission = LayoutAdmission::default();
    let user = Uuid::new_v4();
    for _ in 0..MUTATION_BURST {
        assert!(admission.try_mutation(user).is_ok());
    }
    assert!(admission.try_mutation(user).is_err());
    for _ in 0..DELIVERY_BURST {
        assert!(admission.try_delivery(user).is_ok());
    }
    assert!(admission.try_delivery(user).is_err());
    assert!(admission.try_delivery(Uuid::new_v4()).is_ok());
}
