use super::*;

const PATH: &str = "/org/konedrive/Accounts/0123456789ab";

fn nowhere(_: &str) -> bool {
    false
}

fn everywhere(_: &str) -> bool {
    true
}

#[test]
fn the_page_is_opened_once_sign_in_answers() {
    let mut wait = SignInWait::new(1);
    assert_eq!(wait.started(7, "https://login".into(), &nowhere), SignInStep::Open("https://login".into()));
    assert_eq!(wait.url, "https://login");
}

#[test]
fn signed_in_ends_once_the_account_is_listed() {
    let mut wait = SignInWait::new(1);
    wait.started(7, "https://login".into(), &nowhere);
    assert_eq!(wait.finished(7, sign_in::SIGNED_IN, "Work", PATH, &nowhere), SignInStep::Wait);
    assert_eq!(wait.listed(&nowhere), SignInStep::Wait);
    assert_eq!(wait.listed(&everywhere), SignInStep::End(SignInEnd::Added(PATH.into())));
}

#[test]
fn signed_in_with_the_row_there_ends_at_once() {
    let mut wait = SignInWait::new(1);
    wait.started(7, "https://login".into(), &nowhere);
    assert_eq!(wait.finished(7, sign_in::SIGNED_IN, "Work", PATH, &everywhere), SignInStep::End(SignInEnd::Added(PATH.into())));
}

#[test]
fn another_clients_sign_in_is_not_this_one() {
    let mut wait = SignInWait::new(1);
    wait.started(7, "https://login".into(), &nowhere);
    assert_eq!(wait.finished(8, sign_in::FAILED, "boom", "/", &nowhere), SignInStep::Wait);
}

#[test]
fn an_end_before_the_answer_is_kept_for_its_number() {
    let mut wait = SignInWait::new(1);
    assert_eq!(wait.finished(8, sign_in::FAILED, "other", "/", &nowhere), SignInStep::Wait);
    assert_eq!(wait.finished(7, sign_in::CANCELLED, "", "/", &nowhere), SignInStep::Wait);
    assert_eq!(wait.started(7, "https://login".into(), &nowhere), SignInStep::End(SignInEnd::NotAdded(None)));
}

#[test]
fn each_outcome_says_its_words() {
    let end = |outcome: &str, message: &str| {
        let mut wait = SignInWait::new(1);
        wait.started(7, "https://login".into(), &nowhere);
        wait.finished(7, outcome, message, "/", &nowhere)
    };
    assert_eq!(end(sign_in::CANCELLED, ""), SignInStep::End(SignInEnd::NotAdded(None)));
    assert_eq!(
        end(sign_in::ALREADY_ADDED, "Work"),
        SignInStep::End(SignInEnd::NotAdded(Some("This account is already added as Work.".into())))
    );
    assert_eq!(end(sign_in::FAILED, "timed out"), SignInStep::End(SignInEnd::NotAdded(Some("timed out".into()))));
    assert_eq!(end(sign_in::FAILED, ""), SignInStep::End(SignInEnd::NotAdded(Some("The account could not be added.".into()))));
}

#[test]
fn cancel_before_the_number_cancels_once_it_comes() {
    let mut wait = SignInWait::new(1);
    assert_eq!(wait.cancel(), SignInStep::Wait);
    assert_eq!(wait.started(7, "https://login".into(), &nowhere), SignInStep::Cancel(7));
}

#[test]
fn cancel_with_a_number_cancels_it_and_a_failed_cancel_ends() {
    let mut wait = SignInWait::new(1);
    wait.started(7, "https://login".into(), &nowhere);
    assert_eq!(wait.cancel(), SignInStep::Cancel(7));
    assert_eq!(wait.cancel_failed(7), SignInStep::End(SignInEnd::NotAdded(None)));
}

#[test]
fn cancel_after_signing_in_just_ends() {
    let mut wait = SignInWait::new(1);
    wait.started(7, "https://login".into(), &nowhere);
    wait.finished(7, sign_in::SIGNED_IN, "Work", PATH, &nowhere);
    assert_eq!(wait.cancel(), SignInStep::End(SignInEnd::NotAdded(None)));
}

#[test]
fn a_failed_sign_in_says_why_unless_cancel_was_pressed() {
    let mut wait = SignInWait::new(1);
    assert_eq!(wait.failed("no client id"), SignInStep::End(SignInEnd::NotAdded(Some("no client id".into()))));
    assert_eq!(wait.failed(""), SignInStep::End(SignInEnd::NotAdded(Some("The account could not be added.".into()))));
    wait.cancel();
    assert_eq!(wait.failed("no client id"), SignInStep::End(SignInEnd::NotAdded(None)));
}

#[test]
fn the_service_stopping_ends_the_adding() {
    let wait = SignInWait::new(1);
    assert!(matches!(wait.service_gone(), SignInStep::End(SignInEnd::NotAdded(Some(error))) if error.starts_with("The KOneDrive service stopped")));
    let mut wait = SignInWait::new(1);
    wait.cancel();
    assert_eq!(wait.service_gone(), SignInStep::End(SignInEnd::NotAdded(None)));
}
