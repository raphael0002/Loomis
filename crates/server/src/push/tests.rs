use super::*;

#[test]
fn one_workspace_does_not_fill_the_queue_nor_hold_up_rings() {
    let (phones, [_committed, mut ringing]) = queues();
    let share = || Arc::new(Semaphore::new(WAITING_EACH));
    let (loud, quiet) = (share(), share());
    let workspace = || WorkspaceId::from_uuid(Uuid::now_v7());
    let changes: Arc<[Change]> = Arc::from([]);
    let (one, other) = (workspace(), workspace());
    let told = (0..1_000)
        .filter(|_| phones.tell(&loud, one, &changes))
        .count();
    assert_eq!(told, WAITING_EACH);
    assert!(phones.tell(&quiet, other, &changes));
    assert!(phones.ring(other, Vec::new()));
    assert!(ringing.try_recv().is_ok());
}
