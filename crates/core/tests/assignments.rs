use std::{
    fs,
    path::{Path, PathBuf},
};

use numo_core::{AssignmentState, AssignmentState::*, NewAssignment, Record, new_key, now};

fn folder() -> PathBuf {
    let path = std::env::temp_dir().join(new_key().unwrap());
    fs::create_dir(&path).unwrap();
    path
}

fn open(base: &Path) -> Record {
    Record::open(&base.join("numo.db"), &"ab".repeat(32)).unwrap()
}

#[test]
fn assignments_survive_a_restart() {
    let base = folder();
    let record = open(&base);
    let parent = record.create_assignment(&NewAssignment::default()).unwrap();
    let new = NewAssignment {
        parent: Some(parent.id),
        from_bot: 1,
        to_bot: Some(2),
        brief: "Total the receipts".into(),
        provider: "claude".into(),
        model: "haiku".into(),
        effort: "low".into(),
    };
    let start = now();
    let saved = record.create_assignment(&new).unwrap();
    assert!(saved.id > parent.id);
    assert_eq!(saved.state, Proposed);
    assert_eq!(saved.parent, new.parent);
    assert_eq!(saved.from_bot, new.from_bot);
    assert_eq!(saved.to_bot, new.to_bot);
    assert_eq!(saved.brief, new.brief);
    assert_eq!(saved.provider, new.provider);
    assert_eq!(saved.model, new.model);
    assert_eq!(saved.effort, new.effort);
    assert!((start..=now()).contains(&saved.created));
    assert_eq!(saved.updated, saved.created);
    assert!(saved.result.is_none() && saved.failure.is_none());
    drop(record);

    let record = open(&base);
    assert_eq!(record.assignment(saved.id).unwrap(), Some(saved));
    assert_eq!(record.assignment(parent.id).unwrap(), Some(parent));
    assert_eq!(record.assignment(-1).unwrap(), None);
    drop(record);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn only_the_allowed_transitions_are_possible() {
    let states = [Proposed, Queued, Running, WaitingForApproval, Done, Failed, Cancelled];
    let allowed: &[(AssignmentState, &[AssignmentState])] = &[
        (Proposed, &[Queued, Cancelled]),
        (Queued, &[Running, Cancelled]),
        (Running, &[WaitingForApproval, Done, Failed, Cancelled]),
        (WaitingForApproval, &[Running, Failed, Cancelled]),
        (Done, &[]),
        (Failed, &[]),
        (Cancelled, &[]),
    ];
    for &(from, next) in allowed {
        assert_eq!(from.is_finished(), next.is_empty());
        for to in states {
            assert_eq!(from.can_become(to), next.contains(&to), "{from:?} -> {to:?}");
        }
    }
}

#[test]
fn transitions_require_the_expected_state() {
    let base = folder();
    let record = open(&base);
    let id = record.create_assignment(&NewAssignment::default()).unwrap().id;
    assert!(record.transition_assignment(id, Proposed, Running, None).is_err());
    assert!(record.transition_assignment(id, Proposed, Queued, None).unwrap());
    assert!(!record.transition_assignment(id, Proposed, Cancelled, None).unwrap());
    assert!(record.transition_assignment(id, Queued, Running, None).unwrap());
    assert!(record.transition_assignment(id, Running, WaitingForApproval, None).unwrap());
    assert!(record.transition_assignment(id, WaitingForApproval, Done, None).is_err());
    assert!(record.transition_assignment(id, WaitingForApproval, Running, None).unwrap());
    assert!(record.transition_assignment(id, Running, Done, Some("USD 120")).unwrap());
    assert!(record.transition_assignment(id, Done, Failed, None).is_err());
    let done = record.assignment(id).unwrap().unwrap();
    assert_eq!(done.state, Done);
    assert_eq!(done.result.as_deref(), Some("USD 120"));
    assert_eq!(done.failure, None);
    assert!(record.active_assignments().unwrap().is_empty());
    drop(record);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn a_late_result_cannot_undo_cancellation() {
    let base = folder();
    let record = open(&base);
    let id = record.create_assignment(&NewAssignment::default()).unwrap().id;
    assert!(record.transition_assignment(id, Proposed, Queued, None).unwrap());
    assert!(record.transition_assignment(id, Queued, Running, None).unwrap());
    assert!(record.transition_assignment(id, Running, Cancelled, None).unwrap());
    assert!(!record.transition_assignment(id, Running, Done, Some("late")).unwrap());
    assert!(record.transition_assignment(id, Cancelled, Done, Some("late")).is_err());
    let cancelled = record.assignment(id).unwrap().unwrap();
    assert_eq!(cancelled.state, Cancelled);
    assert_eq!(cancelled.result, None);
    assert!(record.active_assignments().unwrap().is_empty());
    drop(record);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn recovery_fails_only_interrupted_work() {
    let base = folder();
    let record = open(&base);
    let create = || record.create_assignment(&NewAssignment::default()).unwrap().id;
    let proposed = create();
    let queued = create();
    let running = create();
    let waiting = create();
    let failed = create();
    for id in [queued, running, waiting, failed] {
        assert!(record.transition_assignment(id, Proposed, Queued, None).unwrap());
    }
    for id in [running, waiting, failed] {
        assert!(record.transition_assignment(id, Queued, Running, None).unwrap());
    }
    assert!(record.transition_assignment(waiting, Running, WaitingForApproval, None).unwrap());
    assert!(record.transition_assignment(failed, Running, Failed, Some("offline")).unwrap());
    let active = record.active_assignments().unwrap();
    let ids: Vec<_> = active.iter().map(|a| a.id).collect();
    assert_eq!(ids, [proposed, queued, running, waiting]);
    drop(record);

    let record = open(&base);
    assert_eq!(record.recover_assignments().unwrap(), 2);
    assert_eq!(record.recover_assignments().unwrap(), 0);
    let active = record.active_assignments().unwrap();
    let states: Vec<_> = active.iter().map(|a| (a.id, a.state)).collect();
    assert_eq!(states, [(proposed, Proposed), (queued, Queued)]);
    for id in [running, waiting] {
        let saved = record.assignment(id).unwrap().unwrap();
        assert_eq!(saved.state, Failed);
        assert_eq!(saved.failure.as_deref(), Some("Numo closed while this was running"));
        assert_eq!(saved.result, None);
    }
    let saved = record.assignment(failed).unwrap().unwrap();
    assert_eq!(saved.failure.as_deref(), Some("offline"));
    assert_eq!(saved.result, None);
    drop(record);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn forgetting_a_bot_forgets_its_assignments() {
    let base = folder();
    let record = open(&base);
    let lead = record.lead().unwrap();
    let helper = record.create(&numo_core::Bot { name: "Receipts".into(), ..Default::default() });
    let helper = helper.unwrap().id;
    let mut ids = Vec::new();
    for (from_bot, to_bot) in [(lead, Some(helper)), (helper, None), (lead, None)] {
        let new =
            NewAssignment { from_bot, to_bot, brief: "Total them".into(), ..Default::default() };
        ids.push(record.create_assignment(&new).unwrap().id);
    }
    record.forget(helper).unwrap();
    assert_eq!(record.assignment(ids[0]).unwrap(), None);
    assert_eq!(record.assignment(ids[1]).unwrap(), None);
    assert!(record.assignment(ids[2]).unwrap().is_some());
    assert!(record.forget(lead).is_err());
    assert!(record.assignment(ids[2]).unwrap().is_some());
    drop(record);
    fs::remove_dir_all(base).unwrap();
}
