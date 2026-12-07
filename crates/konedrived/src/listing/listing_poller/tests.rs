//! The poller over a real cycle, the fixture's store and the tests' fake OneDrive, on the
//! real clock with short waits: a request to the fake is real I/O, which a paused clock
//! would run ahead of.

use std::sync::atomic::Ordering;
use std::time::Duration;

use konedrive_tree::FullListingCause;

use super::*;
use crate::conditions::running::{Settings, SystemClock};
use crate::listing::listing_cycle::tests::ListedFolder;
use crate::status::sync_trouble::SyncTrouble;

const LONG: Duration = Duration::from_secs(3600);

/// How many cycles asked OneDrive for a page so far.
fn count_page_requests(folder: &ListedFolder) -> usize {
    folder.graph.with(|cloud| cloud.count("GET", "root/delta"))
}

/// Waits until `is_so` answers yes, for ten seconds at most.
async fn wait_until(what: &str, mut is_so: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !is_so() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("never: {what}"));
}

/// Waits until the first listing writes `LastChecked`. The cycle may still be pruning
/// conflict records.
async fn wait_for_first_cycle(folder: &ListedFolder) {
    wait_until("a first cycle ended", || folder.state.get().cycle.last_checked > 0).await;
}

fn start(folder: &ListedFolder, schedule: Schedule) -> ListingPoller {
    ListingPoller::start(Arc::clone(&folder.cycle), schedule, Arc::new(Running::default()))
}

#[tokio::test]
async fn a_cycle_runs_at_once_and_then_every_interval() {
    let folder = ListedFolder::start().await;
    let poller = start(&folder, Schedule::polled(Duration::from_millis(30), Vec::new()));

    wait_until("three cycles asked for a page", || count_page_requests(&folder) >= 3).await;

    poller.stop().await;
}

#[tokio::test]
async fn a_refresh_runs_a_cycle_now() {
    let folder = ListedFolder::start().await;
    let poller = start(&folder, Schedule::polled(LONG, Vec::new()));
    wait_for_first_cycle(&folder).await;
    let asked = count_page_requests(&folder);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(count_page_requests(&folder), asked, "no cycle runs before the interval");

    poller.handle().refresh();

    wait_until("the refresh ran a cycle", || count_page_requests(&folder) > asked).await;
    poller.stop().await;
}

#[tokio::test]
async fn a_refresh_given_while_a_cycle_runs_runs_another_after_it() {
    let folder = ListedFolder::start().await;
    let hold = folder.hold_next_page_request().await;
    let poller = start(&folder, Schedule::polled(LONG, Vec::new()));
    hold.wait_for_request().await;

    // The first cycle stands in its request: twice asked is one cycle more.
    poller.handle().refresh();
    poller.handle().refresh();
    hold.let_go();

    // The held request was answered by the test; what the fake counts is the cycle the
    // refresh ran, which no interval brings.
    wait_until("the refresh ran a cycle after the one under way", || count_page_requests(&folder) == 1).await;
    wait_until("it ended", || folder.fixture.read_rows(|reader| reader.find_listing_under_way()).is_none()).await;
    poller.stop().await;
    assert_eq!(count_page_requests(&folder), 1);
}

#[tokio::test]
async fn a_refresh_for_restore_waits_for_a_cycle_that_started_after_the_request() {
    let (progress_tx, progress) = watch::channel(CycleProgress { started: 1, reconciled: 0 });
    let (mut handle, _) = ListingPollHandle::for_tests();
    handle.progress = progress;
    let restore_refresh = handle.refresh_and_wait();
    tokio::pin!(restore_refresh);
    assert!(futures_util::poll!(&mut restore_refresh).is_pending());
    progress_tx.send_replace(CycleProgress { started: 1, reconciled: 1 });
    assert!(futures_util::poll!(&mut restore_refresh).is_pending(), "the earlier fetch cannot release the restore");
    progress_tx.send_replace(CycleProgress { started: 3, reconciled: 1 });
    assert!(futures_util::poll!(&mut restore_refresh).is_pending(), "a failure cannot release the restore");
    progress_tx.send_replace(CycleProgress { started: 3, reconciled: 3 });
    restore_refresh.await;
}

#[tokio::test]
async fn a_restore_refresh_acknowledges_the_final_commit_even_when_last_checked_fails() {
    let folder = ListedFolder::start().await;
    let poller = start(&folder, Schedule::polled(LONG, Vec::new()));
    wait_for_first_cycle(&folder).await;
    let listed_etag = || {
        folder.fixture.list_items().into_iter()
            .find(|item| item.onedrive_item.as_ref().is_some_and(|remote| remote.item_id.as_str() == "a.txt"))
            .expect("the listed file").onedrive_etag.expect("its revision")
    };
    let before = listed_etag();
    let restored = folder.graph.with(|cloud| {
        cloud.edit("a.txt", b"restored content");
        cloud.item("a.txt").unwrap().etag.clone()
    });
    let db = rusqlite::Connection::open(&folder.fixture.store_path).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_delta_link BEFORE INSERT ON meta
         WHEN NEW.key = 'delta_link' BEGIN SELECT RAISE(ABORT, 'delta link rejected'); END;"
    ).unwrap();
    let state = &folder.state;
    let wait_for_store_error = |message: &'static str| {
        wait_until(message, move || matches!(
            state.get().cycle.sync_trouble,
            Some(SyncTrouble::Cycle(CycleError::Store(error))) if error.contains(message)
        ))
    };

    let handle = poller.handle();
    let refresh = handle.refresh_and_wait();
    tokio::pin!(refresh);
    assert!(futures_util::poll!(&mut refresh).is_pending());
    wait_for_store_error("delta link rejected").await;
    assert_eq!(listed_etag(), before);
    assert!(futures_util::poll!(&mut refresh).is_pending(), "a rolled-back page cannot release the restore");

    db.execute_batch(
        "DROP TRIGGER reject_delta_link;
         CREATE TRIGGER reject_last_checked BEFORE INSERT ON meta
         WHEN NEW.key = 'last_checked' BEGIN SELECT RAISE(ABORT, 'last checked rejected'); END;"
    ).unwrap();
    handle.refresh();
    wait_for_store_error("last checked rejected").await;

    assert_eq!(listed_etag(), restored);
    assert!(folder.fixture.read_rows(|reader| reader.find_listing_under_way()).is_none());
    assert!(futures_util::poll!(&mut refresh).is_ready(), "the committed listing releases the restore");
    poller.stop().await;
}

#[tokio::test]
async fn a_failed_cycle_is_tried_again_on_the_retry_schedule() {
    let folder = ListedFolder::start().await;
    // The delta link is refused once: the cycle fails, and the link is kept.
    folder.graph.with(|cloud| cloud.script("GET", "root/delta", wiremock::ResponseTemplate::new(400), 1));
    let poller = start(&folder, Schedule::polled(LONG, vec![Duration::from_millis(20)]));

    wait_for_first_cycle(&folder).await;

    // The cycle that failed said its trouble; the one tried again takes it away when it
    // ends, which is after its listing's end is told.
    wait_until("the cycle tried again ended with no trouble", || folder.state.get().cycle.sync_trouble.is_none()).await;
    assert_eq!(count_page_requests(&folder), 2);
    poller.stop().await;
}

#[tokio::test]
async fn a_full_refresh_asks_the_store_for_a_full_listing_before_the_cycle() {
    let folder = ListedFolder::start().await;
    let poller = start(&folder, Schedule::polled(LONG, Vec::new()));
    wait_for_first_cycle(&folder).await;
    let asked = count_page_requests(&folder);
    // The caller asks the store; the handle only wakes the poller.
    folder.fixture.write_rows(|store| store.item_store().request_full_listing(FullListingCause::BoundByMarkAtStart));

    poller.handle().refresh_after_full_listing_request();

    wait_until("the full listing was begun", || !folder.fixture.read_rows(|reader| reader.is_full_listing_requested())).await;
    wait_until("it ended", || folder.fixture.read_rows(|reader| reader.find_listing_under_way()).is_none()).await;
    assert!(count_page_requests(&folder) > asked);
    // From the start, with no token: a full listing.
    assert!(folder.graph.server.received_requests().await.expect("the requests").last().is_some_and(|request| request.url.path() == "/me/drive/root/delta" && request.url.query().is_none()));
    poller.stop().await;
}

#[tokio::test]
async fn a_stop_cancels_the_cycle_between_two_requests_and_waits_for_the_page_being_written() {
    let folder = ListedFolder::start().await;
    folder.graph.with(|cloud| cloud.delay("GET", "root/delta", Duration::from_secs(60), 1));
    let poller = start(&folder, Schedule::polled(LONG, Vec::new()));
    let handle = poller.handle();
    wait_until("the cycle asked for its page", || count_page_requests(&folder) == 1).await;

    tokio::time::timeout(Duration::from_secs(10), poller.stop()).await.expect("the stop does not wait for OneDrive");

    // The cycle was under way and wrote nothing; its listing is the store's to go on with.
    assert_eq!(folder.state.get().cycle.last_checked, 0);
    assert!(folder.fixture.read_rows(|reader| reader.find_listing_under_way()).is_some());
    // Asking a stopped poller does nothing.
    handle.refresh();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(count_page_requests(&folder), 1);
}

#[tokio::test]
async fn no_cycle_runs_while_the_accounts_work_is_stopped() {
    let folder = ListedFolder::start().await;
    let running = Arc::new(Running::new(Settings { paused_until: Some(0), ..Settings::default() }, Arc::new(SystemClock)));
    let poller = ListingPoller::start(Arc::clone(&folder.cycle), Schedule::polled(Duration::from_millis(20), Vec::new()), Arc::clone(&running));

    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(folder.graph.server.received_requests().await.expect("the requests").is_empty(), "OneDrive is not asked while paused");

    running.change(|settings| settings.paused_until = None);
    wait_for_first_cycle(&folder).await;
    poller.stop().await;
}

#[test]
fn a_handle_with_no_poller_counts_the_cycles_it_is_asked_for() {
    let (handle, asked_cycle_count) = ListingPollHandle::for_tests();

    handle.refresh();
    handle.refresh_after_full_listing_request();
    handle.wake_live();

    assert_eq!(asked_cycle_count.load(Ordering::SeqCst), 2);
}
