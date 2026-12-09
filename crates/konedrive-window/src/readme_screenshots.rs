//! The README's screenshots (`docs/screenshots/`): the window with example data, never a real
//! OneDrive account, drawn by Skia into PNG files. The window takes the example data as the
//! daemon's answers to its own calls ([`answer`]), the same events the bus would bring, and two
//! minutes of transfers for the charts, on a clock of its own; then each page is drawn.
//! Made by hand for a release (`docs/releasing.md`), never by CI.

use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};

use konedrive_dbus::overall::{Overall, Reason};
use konedrive_dbus::rows::{Conflict, KeptBackReason, NotInFolder, Transfer};
use slint::{ComponentHandle, Rgba8Pixel, SharedPixelBuffer};
use zbus::zvariant::{OwnedObjectPath, Value};

use crate::account_connection::{AccountCall, AccountEvent};
use crate::account_list::AccountList;
use crate::app::{Action, App, Command, Message};
use crate::daemon_connection::{Call, DaemonCall, DaemonEvent, Event};
use crate::icons::IconCache;
use crate::properties::testing::of;
use crate::properties::Properties;
use crate::settings_view::DesktopSettings;
use crate::speed_history::LENGTH;
use crate::view::{Shown, View};
use crate::{Icons, MainWindow};

/// The two accounts, "Personal" first and shown.
pub const PERSONAL: &str = "/org/konedrive/Accounts/5f3a9c27e1d04b68";
pub const WORK: &str = "/org/konedrive/Accounts/b81e46d2a7c95f30";

/// The moment the pictures show: 2026-12-09 18:45 UTC.
pub const NOW: i64 = 1_796_841_900;

/// The home folder the folders are under.
pub const HOME: &str = "/home/ann";

/// The window's size in the README.
pub const WIDTH: u32 = 1000;
pub const HEIGHT: u32 = 760;

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;
const GIB: u64 = 1024 * MIB;

/// The window's state once the example daemon has answered everything it asked, after two
/// minutes of transfers on `start`'s clock, with `page` shown.
pub fn example_app(start: Instant, page: &str) -> App {
    let list = AccountList::new(PERSONAL.rsplit('/').next().unwrap_or_default().to_owned(), env!("CARGO_PKG_VERSION"), "example");
    let mut app = App::new(list, DesktopSettings::default(), HOME.to_owned());
    let mut now = start;
    let commands = app.message(Message::Bus(Event::Daemon(DaemonEvent::OwnerChanged(true))), now);
    settle(&mut app, commands, now);
    for second in 0..LENGTH {
        now = start + Duration::from_secs(second as u64 + 1);
        let changed = AccountEvent::Changed {
            interface: konedrive_dbus::TRANSFERS_INTERFACE_NAME.to_owned(),
            properties: transfers_at(second),
            invalidated: false,
        };
        let commands = app.message(Message::Bus(Event::Account(path(PERSONAL), changed)), now);
        settle(&mut app, commands, now);
        let commands = app.tick(now);
        settle(&mut app, commands, now);
    }
    let commands = app.action(Action::ShowPage(page.to_owned()), now);
    settle(&mut app, commands, now);
    app
}

/// Answers every call in `commands`, and every call that its answer brings, until none is left.
fn settle(app: &mut App, commands: Vec<Command>, now: Instant) {
    let mut waiting: VecDeque<Command> = commands.into();
    let mut answered = 0;
    while let Some(command) = waiting.pop_front() {
        let Command::Call(call) = command else { continue };
        let Some(event) = answer(&call) else { continue };
        answered += 1;
        assert!(answered < 1000, "the window keeps asking: {call:?}");
        waiting.extend(app.message(Message::Bus(event), now));
    }
}

/// The example daemon's answer to `call`; none to a call that would change something, which
/// the pictures never make.
pub fn answer(call: &Call) -> Option<Event> {
    match call {
        Call::Daemon(DaemonCall::Fetch) => Some(Event::Daemon(DaemonEvent::Fetched(Ok(of([
            ("List", Value::from(vec![path(PERSONAL), path(WORK)])),
            ("Version", Value::from(env!("CARGO_PKG_VERSION"))),
            ("Commit", Value::from("example")),
            ("PauseOnMetered", Value::from(true)),
            ("OnBattery", Value::from("power-saver")),
            ("LastError", Value::from("")),
        ]))))),
        Call::Daemon(_) => None,
        Call::Account(at, call) => {
            let personal = at.as_str() == PERSONAL;
            let event = match call {
                AccountCall::FetchAccount { then_mode_call } => {
                    AccountEvent::AccountFetched { then_mode_call: *then_mode_call, properties: Ok(account(personal)) }
                }
                AccountCall::FetchSync { round } => AccountEvent::SyncFetched { round: *round, interfaces: sync(personal) },
                AccountCall::UnsentCount(purpose) => AccountEvent::UnsentCount(*purpose, 0),
                AccountCall::Recent => AccountEvent::Recent(Ok(if personal { recent() } else { Vec::new() })),
                AccountCall::Conflicts => AccountEvent::Conflicts(Ok(if personal { conflicts() } else { Vec::new() })),
                AccountCall::Skipped => AccountEvent::Skipped(Ok(if personal { skipped() } else { Vec::new() })),
                AccountCall::NotUploadedSummary => {
                    AccountEvent::NotUploadedSummary(Ok(if personal { not_uploaded() } else { Vec::new() }))
                }
                _ => return None,
            };
            Some(Event::Account(at.clone(), event))
        }
    }
}

fn path(text: &str) -> OwnedObjectPath {
    OwnedObjectPath::try_from(text).expect("an object path")
}

/// `org.konedrive.Account`'s properties.
fn account(personal: bool) -> Properties {
    let (label, email, name, mode, used, total) = if personal {
        ("Personal", "ann@outlook.com", "Ann", "read-write", 412 * GIB, 1024 * GIB)
    } else {
        ("Work", "ann@contoso.com", "Ann Example", "read-only", 96 * GIB, 1024 * GIB)
    };
    of([
        ("Label", Value::from(label)),
        ("ClientId", Value::from("")),
        ("Tenant", Value::from("")),
        ("Mode", Value::from(mode)),
        ("State", Value::from("signed-in")),
        ("LastError", Value::from("")),
        ("DisplayName", Value::from(name)),
        ("Email", Value::from(email)),
        ("QuotaUsed", Value::from(used)),
        ("QuotaTotal", Value::from(total)),
        ("ReadOnlyWanted", Value::from(false)),
        ("UnsentBeforeReadOnly", Value::from(0u64)),
    ])
}

/// The folder's interfaces, in the order the window asks them.
fn sync(personal: bool) -> Vec<(String, Option<Properties>)> {
    let folder = if personal {
        of([
            ("Path", Value::from(format!("{HOME}/OneDrive"))),
            ("State", Value::from("ready")),
            ("Source", Value::from("onedrive")),
            ("Overall", Value::from(Overall::from(Reason::Blocked))),
            ("Trouble", Value::from("")),
            ("NotUpdated", Value::from("")),
            ("ItemsListed", Value::from(48_213u64)),
            ("SkippedCount", Value::from(2u64)),
            ("LocalBytes", Value::from(37 * GIB)),
            ("LastChecked", Value::from(NOW - 60)),
            ("PinnedCount", Value::from(3u32)),
            ("PinnedBytes", Value::from(12 * GIB)),
            ("Paused", Value::from(false)),
            ("PausedUntil", Value::from(0i64)),
            ("IgnorePatterns", Value::from(vec!["*.tmp".to_owned(), "~$*".to_owned()])),
            ("HeldBack", Value::from("")),
            ("Writable", Value::from(true)),
            ("LiveChanges", Value::from("connected")),
            ("Thumbnails", Value::from(true)),
            ("FreeSpaceReserve", Value::from(10u64)),
        ])
    } else {
        of([
            ("Path", Value::from(format!("{HOME}/OneDrive - Contoso"))),
            ("State", Value::from("ready")),
            ("Source", Value::from("onedrive")),
            ("Overall", Value::from(Overall::from(Reason::UpToDate))),
            ("ItemsListed", Value::from(5_120u64)),
            ("LocalBytes", Value::from(4 * GIB)),
            ("LastChecked", Value::from(NOW - 20)),
            ("Writable", Value::from(false)),
            ("LiveChanges", Value::from("connected")),
            ("Thumbnails", Value::from(true)),
            ("FreeSpaceReserve", Value::from(10u64)),
        ])
    };
    let transfers = if personal { transfers_at(LENGTH - 1) } else { of([]) };
    let queue = if personal {
        of([
            ("PendingCount", Value::from(4u32)),
            ("PendingBytes", Value::from(6 * GIB)),
            ("BlockedCount", Value::from(3u32)),
            ("QuotaFull", Value::from(false)),
            ("QuotaWaitingCount", Value::from(0u32)),
            ("QuotaWaitingBytes", Value::from(0u64)),
            ("TooBigCount", Value::from(0u32)),
        ])
    } else {
        of([])
    };
    let conflicts = of([("Count", Value::from(if personal { 2u32 } else { 0 }))]);
    let scan = of([("State", Value::from("done")), ("Reason", Value::from("")), ("Started", Value::from(0i64))]);
    crate::account_connection::SYNC_INTERFACES
        .iter()
        .map(|interface| (*interface).to_owned())
        .zip([folder, transfers, queue, conflicts, scan].map(Some))
        .collect()
}

/// `org.konedrive.Transfers` of "Personal" in the second `second` of the two minutes: the
/// downloads start a quarter in, the uploads a little later, and both go up and down as
/// transfers do.
fn transfers_at(second: usize) -> Properties {
    let t = second as f64;
    let (download_speed, downloads) = if second < 30 {
        (0, 0)
    } else {
        let wave = 1.0 + 0.3 * (t * 0.45).sin() + 0.15 * (t * 1.3).sin();
        ((9.0 * wave * MIB as f64) as u64, 3 + (second / 9 % 3) as u32)
    };
    let (upload_speed, uploads) = if second < 45 {
        (0, 0)
    } else {
        let wave = 1.0 + 0.35 * (t * 0.6).sin() + 0.2 * (t * 1.9).sin();
        ((2.4 * wave * MIB as f64) as u64, 1 + (second / 13 % 3) as u32)
    };
    let file = |name: &str, done: u64, total: u64| Transfer { path: format!("{HOME}/OneDrive/{name}"), done, total };
    let all_downloads = vec![
        file("Videos/holiday.mp4", 300 * MIB, 900 * MIB),
        file("Pictures/2026/IMG_0412.jpg", 2 * MIB, 5 * MIB),
        file("Documents/thesis.pdf", 11 * MIB, 14 * MIB),
        file("Music/live-set.flac", 64 * MIB, 210 * MIB),
        file("Pictures/2026/IMG_0413.jpg", MIB, 4 * MIB),
    ];
    let all_uploads = vec![
        file("Projects/site/export.zip", 820 * MIB, 2 * GIB),
        file("Documents/budget.ods", 40 * KIB, 96 * KIB),
        file("Notes/todo.md", 2 * KIB, 3 * KIB),
    ];
    of([
        ("Downloads", Value::from(all_downloads.into_iter().take(downloads as usize).collect::<Vec<_>>())),
        ("Uploads", Value::from(all_uploads.into_iter().take(uploads as usize).collect::<Vec<_>>())),
        ("DownloadSpeed", Value::from(download_speed)),
        ("UploadSpeed", Value::from(upload_speed)),
        ("ActiveDownloads", Value::from(downloads)),
        ("ActiveUploads", Value::from(uploads)),
        ("ThumbnailDownloads", Value::from(2u32)),
        ("PoolInUse", Value::from(downloads + uploads + 2)),
        ("PoolSize", Value::from(16u32)),
        ("PoolCeiling", Value::from(16u32)),
        ("LargeFiles", Value::from(1u32)),
        ("LargeStreams", Value::from(2u32)),
        ("LargeStreamLimit", Value::from(4u32)),
        ("RetryAfter", Value::from(0u32)),
        ("RetryAfterRefusal", Value::from("")),
        ("DownloadLeftCount", Value::from(1_234u32)),
        ("DownloadLeftBytes", Value::from(3 * GIB)),
        ("DownloadDoneBytes", Value::from(672 * MIB)),
        ("DownloadTimeLeft", Value::from(720u32)),
        ("UploadLeftCount", Value::from(4u32)),
        ("UploadLeftBytes", Value::from(6 * GIB)),
        ("UploadDoneBytes", Value::from(112 * MIB)),
        ("UploadTimeLeft", Value::from(2_640u32)),
    ])
}

/// What happened lately in "Personal", newest first.
fn recent() -> Vec<konedrive_dbus::rows::Event> {
    let event = |ago: i64, kind: &str, name: &str| konedrive_dbus::rows::Event {
        at: NOW - ago,
        kind: kind.to_owned(),
        path: format!("{HOME}/OneDrive/{name}"),
        detail: String::new(),
    };
    vec![
        event(20, "downloaded", "Pictures/2026/IMG_0411.jpg"),
        event(95, "uploaded", "Notes/ideas.md"),
        event(300, "conflict", "Documents/budget.ods"),
        event(1_800, "added", "Documents/invoice-2026-11.pdf"),
    ]
}

/// The files kept in both versions.
fn conflicts() -> Vec<Conflict> {
    let kept = |ago: i64, folder: &str, name: &str, copy: &str| Conflict {
        at: NOW - ago,
        original: format!("{HOME}/OneDrive/{folder}/{name}"),
        kept: format!("{HOME}/OneDrive/{folder}/{copy}"),
        how: "copy".to_owned(),
    };
    vec![
        kept(300, "Documents", "budget.ods", "budget-fedora.ods"),
        kept(86_400 + 3_600, "Notes", "todo.md", "todo-fedora.md"),
    ]
}

/// What OneDrive has and the folder can't show.
fn skipped() -> Vec<NotInFolder> {
    let item = |name: &str, reason: &str| NotInFolder {
        path: format!("{HOME}/OneDrive/{name}"),
        reason: reason.to_owned(),
        waits: String::new(),
        here: String::new(),
    };
    vec![item("Personal Vault", "personal-vault"), item("Team plans", "shared")]
}

/// Why changes are kept back: two OneDrive refuses, one name it refuses, and one that waits.
fn not_uploaded() -> Vec<KeptBackReason> {
    let reason = |group: &str, reason: &str, count, bytes| KeptBackReason { group: group.to_owned(), reason: reason.to_owned(), count, bytes };
    vec![
        reason("one-action", "forbidden", 2, 2 * KIB),
        reason("per-file", "name-characters", 1, 12 * KIB),
        reason("waiting", "open-for-writing", 1, 3 * MIB),
    ]
}

/// `app` drawn in a window of the README's size, in the light theme.
pub fn draw(app: &App) -> SharedPixelBuffer<Rgba8Pixel> {
    let window = MainWindow::new().expect("the window");
    let icons = Rc::new(IconCache::default());
    window.global::<Icons>().on_get(move |name, _size, _dark| icons.get(&name));
    let mut shown = Shown::new(&window);
    shown.show(&window, View::of(app, NOW));
    window.window().set_size(slint::PhysicalSize::new(WIDTH, HEIGHT));
    window.show().expect("the window shows");
    // What animates has come to its end.
    i_slint_backend_testing::mock_elapsed_time(Duration::from_secs(5));
    let pixels = window.window().take_snapshot().expect("the window is drawn");
    window.hide().expect("the window hides");
    pixels
}

/// Writes `pixels` to `file` as a PNG.
pub fn write_png(file: &std::path::Path, pixels: &SharedPixelBuffer<Rgba8Pixel>) {
    let out = std::io::BufWriter::new(std::fs::File::create(file).expect("the PNG file"));
    let mut encoder = png::Encoder::new(out, pixels.width(), pixels.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("the PNG header");
    writer.write_image_data(pixels.as_bytes()).expect("the PNG data");
}

mod tests;
