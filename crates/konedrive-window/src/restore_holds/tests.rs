use konedrive_dbus::rows::FileVersion;

use super::*;

fn state() -> RestoreHolds {
    RestoreHolds {
        rows: vec![RestoreHold { id: "hold".into(), path: "/folder/notes".into(), removing: false }],
        ..RestoreHolds::default()
    }
}

fn review(kind: &str, removing: bool) -> RestoreReview {
    RestoreReview {
        path: "/folder/notes".into(),
        etag: if kind == "removed" { String::new() } else { "live-etag".into() },
        removing,
        versions: vec![FileVersion { id: "1.0".into(), modified_at: String::new(), modified_by: String::new(), size: -1 }],
        kind: kind.into(),
    }
}

fn start(holds: &mut RestoreHolds) -> u64 {
    match holds.read("hold").calls.as_slice() {
        [AccountCall::ReviewRestoreHold { id, request }] if id == "hold" => *request,
        calls => panic!("expected a review call, got {calls:?}"),
    }
}

#[test]
fn closing_the_review_invalidates_its_reply() {
    let mut holds = state();
    let old = start(&mut holds);
    holds.close();
    let current = start(&mut holds);
    holds.reviewed(old, Ok(review("mismatch", false)));
    assert!(holds.recover(Recovery::UseLive, true).calls.is_empty());
    holds.reviewed(current, Ok(review("mismatch", true)));
    assert_eq!(
        holds.recover(Recovery::UseLive, true).calls,
        vec![AccountCall::UseLiveRestoreCopy { id: "hold".into(), etag: "live-etag".into(), removing: true }],
    );
    assert!(holds.recover(Recovery::UseLive, true).calls.is_empty());
}

#[test]
fn recovery_dispatches_only_an_action_available_for_the_review() {
    let mut holds = state();
    let request = start(&mut holds);
    holds.reviewed(request, Ok(review("mismatch", false)));
    assert!(holds.recover(Recovery::Clear, true).calls.is_empty());
    assert!(holds.recover(Recovery::Replace(0), false).calls.is_empty());
    assert!(holds.recover(Recovery::Replace(1), true).calls.is_empty());
    assert_eq!(
        holds.recover(Recovery::Replace(0), true).calls,
        vec![AccountCall::RestoreHeldVersion { id: "hold".into(), etag: "live-etag".into(), version: "1.0".into() }],
    );
    holds.recovered(Ok(()));
    let request = start(&mut holds);
    holds.reviewed(request, Ok(review("removed", true)));
    assert_eq!(
        holds.recover(Recovery::Clear, true).calls,
        vec![AccountCall::ClearRestoreHold { id: "hold".into(), etag: String::new(), removing: true }],
    );
}
