use super::*;

fn row(path: &str, done: u64, total: u64) -> Transfer {
    Transfer { path: path.into(), done, total }
}

fn starts(commands: &[JobCommand]) -> Vec<String> {
    commands
        .iter()
        .filter_map(|command| match command {
            JobCommand::Start { value, .. } => Some(value.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_transfer_becomes_a_job_after_two_seconds_and_ends_as_done() {
    let mut jobs = TransferJobs::new(Direction::Download);
    let mut ids = JobIds::default();
    let start = Instant::now();
    assert!(jobs.reconcile(&[row("/o/a.iso", 0, 100)], "", &mut ids, start).is_empty());
    assert!(jobs.tick("", &mut ids, start + Duration::from_secs(1)).is_empty());
    let shown = jobs.tick("", &mut ids, start + PROMOTE_AFTER);
    assert_eq!(
        shown,
        [
            JobCommand::Start { id: 1, title: "Downloading from OneDrive".into(), label: "File".into(), value: "a.iso".into() },
            JobCommand::Progress { id: 1, done: 0, total: Some(100), speed: None },
        ]
    );
    let later = start + PROMOTE_AFTER + Duration::from_secs(1);
    assert_eq!(
        jobs.reconcile(&[row("/o/a.iso", 50, 100)], "", &mut ids, later),
        [JobCommand::Progress { id: 1, done: 50, total: Some(100), speed: Some(50) }]
    );
    // Gone from the list: held, then done.
    assert!(jobs.reconcile(&[], "", &mut ids, later).is_empty());
    assert!(jobs.tick("", &mut ids, later + Duration::from_secs(1)).is_empty());
    assert_eq!(jobs.tick("", &mut ids, later + REMOVAL_GRACE), [JobCommand::Finish { id: 1, error: None }]);
}

#[test]
fn a_short_transfer_shows_nothing_and_a_failure_ends_its_job_with_why() {
    let mut jobs = TransferJobs::new(Direction::Upload);
    let mut ids = JobIds::default();
    let start = Instant::now();
    jobs.reconcile(&[row("/o/short", 0, 1)], "Work", &mut ids, start);
    assert!(jobs.reconcile(&[], "Work", &mut ids, start + Duration::from_secs(1)).is_empty());
    jobs.reconcile(&[row("/o/long", 0, 0)], "Work", &mut ids, start);
    let shown = jobs.tick("Work", &mut ids, start + PROMOTE_AFTER);
    assert!(matches!(&shown[0], JobCommand::Start { title, .. } if title == "Uploading to OneDrive — Work"));
    assert!(matches!(shown[1], JobCommand::Progress { total: None, .. }));
    jobs.reconcile(&[], "Work", &mut ids, start + PROMOTE_AFTER);
    let ended = jobs.activity("upload-failed", "/o/long", "The name is not allowed.", "Work", &mut ids, start + PROMOTE_AFTER);
    assert_eq!(ended, [JobCommand::Finish { id: 1, error: Some("The name is not allowed.".into()) }]);
    // A download's failure is not an upload's.
    assert!(jobs.activity("failed", "/o/other", "", "Work", &mut ids, start).is_empty());
}

#[test]
fn past_five_the_rest_are_one_job_and_take_a_place_that_frees() {
    let mut jobs = TransferJobs::new(Direction::Download);
    let mut ids = JobIds::default();
    let start = Instant::now();
    let rows: Vec<Transfer> = (0..7).map(|index| row(&format!("/o/{index}"), 10, 100)).collect();
    jobs.reconcile(&rows, "", &mut ids, start);
    let shown = jobs.tick("", &mut ids, start + PROMOTE_AFTER);
    assert_eq!(starts(&shown), ["0", "1", "2", "3", "4", "and 1 more file"]);
    assert!(shown.contains(&JobCommand::Describe { id: 6, label: String::new(), value: "and 2 more files".into() }));
    assert!(shown.contains(&JobCommand::Progress { id: 6, done: 20, total: Some(200), speed: None }));
    let failed = jobs.activity("failed", "/o/0", "gone", "", &mut ids, start + PROMOTE_AFTER);
    assert_eq!(failed[0], JobCommand::Finish { id: 1, error: Some("gone".into()) });
    assert_eq!(starts(&failed), ["5"]);
    assert!(failed.contains(&JobCommand::Describe { id: 6, label: String::new(), value: "and 1 more file".into() }));
    assert_eq!(jobs.kill_all().len(), 6);
}

/// The daemon drops a transfer before it tells of its failure: inside the grace the failure
/// still ends the job with why, and the job ends once only.
#[test]
fn a_failure_just_after_the_transfer_left_still_ends_its_job_with_why() {
    let mut jobs = TransferJobs::new(Direction::Download);
    let mut ids = JobIds::default();
    let start = Instant::now();
    jobs.reconcile(&[row("/o/big.iso", 1000, 5000)], "", &mut ids, start);
    jobs.tick("", &mut ids, start + PROMOTE_AFTER);
    assert!(jobs.reconcile(&[], "", &mut ids, start + PROMOTE_AFTER).is_empty());
    let half = start + PROMOTE_AFTER + Duration::from_millis(500);
    let ended = jobs.activity("failed", "/o/big.iso", "the connection was reset", "", &mut ids, half);
    assert_eq!(ended, [JobCommand::Finish { id: 1, error: Some("the connection was reset".into()) }]);
    assert!(jobs.tick("", &mut ids, half + REMOVAL_GRACE).is_empty());
    assert!(jobs.reconcile(&[], "", &mut ids, half + REMOVAL_GRACE).is_empty());
}

/// The service gone: every job, the one for the rest too, ends with an error at once.
#[test]
fn a_service_that_stops_fails_every_job_at_once() {
    let mut jobs = TransferJobs::new(Direction::Download);
    let mut ids = JobIds::default();
    let start = Instant::now();
    let rows: Vec<Transfer> = (0..6).map(|index| row(&format!("/o/f{index}.bin"), index * 10, 1000)).collect();
    jobs.reconcile(&rows, "", &mut ids, start);
    assert_eq!(starts(&jobs.tick("", &mut ids, start + PROMOTE_AFTER)).len(), 6);
    let failed = jobs.fail_all("the KOneDrive service stopped");
    assert_eq!(failed.len(), 6);
    assert!(failed.iter().all(|command| matches!(command, JobCommand::Finish { error: Some(why), .. } if why == "the KOneDrive service stopped")));
    assert!(jobs.fail_all("again").is_empty());
}
