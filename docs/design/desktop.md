# Desktop integration

What sits on top of `konedrived`: its D-Bus API, the command line, the window and tray,
notifications, thumbnails, Baloo and the Dolphin plugins. The daemon's own work is in
[sync.md](sync.md), [mount.md](mount.md) and [writes.md](writes.md). What the user sees is in
[the user guide](../user-guide.md), and the commands are in [the command line](../command-line.md).

## 1. Principles

- **Every client talks to the daemon.** The window, `konedrivectl` and the Dolphin menu call D-Bus
  methods and show what the daemon publishes. Only the Dolphin emblems read the folder (§11.1).
- **No client opens a file in the folder.** Opening a file that is not on disk downloads it.
- **The daemon decides, the clients say it.** A client turns `Folder.Overall` (§2.4) into words and
  an icon, and matches a refusal by its error name, never its message (§2.10).
- **Codes cross the bus.** Their sentences are written once (§2.12).
- **Every feature has a command-line path.**

## 2. The D-Bus API

The full reference is `dbus/*.xml`, one file per interface, with each member's meaning and types.
`crates/konedrived/tests/dbus_api.rs` holds each file against the live interface.

### 2.1 Names and objects

- **Service:** `org.konedrive.Daemon` on the session bus. It is D-Bus activated
  (`SystemdService=konedrived.service`): the first call starts the daemon.
- **Objects:** `/org/konedrive/Accounts` has `Accounts`, `Files` and the `ObjectManager`. Each
  account's `/org/konedrive/Accounts/<id>` has `Account`, `Folder`, `Transfers`, `UploadQueue`,
  `Conflicts`, `LocalScan` and `ActivityLog` ([accounts.md](accounts.md) §5).
- **No versions.** No name carries a version, because the daemon and its clients are installed at
  one version ([packaging.md](packaging.md) §1).

Properties change through `PropertiesChanged`. One table, `dbus/properties.rs`, decides how:

| Kind | Properties | Sent |
|---|---|---|
| coalesced | counters, `Conflicts.Count`, busy `Transfers` ones | at most every 250 ms |
| at once | state, path, errors, pause, hold, `Writable`, `LiveChanges` | on change |
| decided | `Overall`, `Trouble`, `NotUpdated` | on change, after pending counters |

So a drive of many items cannot flood the bus, and a reason never arrives before its count.

### 2.2 `Account`, per account

| Member | Meaning |
|---|---|
| `Id`, `Label` | The account's id and name |
| `ClientId`, `Tenant` | Its own app registration; empty for KOneDrive's |
| `Mode` | `read-only` or `read-write`, as it runs |
| `State` | `signed-out`, `signing-in` or `signed-in` |
| `LastError` | The last failure, or why it runs read-only |
| `ReadOnlyWanted`, `UnsentBeforeReadOnly` | A switch to read-only waiting for uploads |
| `DisplayName`, `Email` | From `GET /me` |
| `QuotaUsed`, `QuotaTotal`, `QuotaRemaining`, `QuotaState` | The quota |
| `BeginSignIn`, `CancelSignIn`, `SignOut`, `RefreshInfo` | As named |
| `SetLabel(label)` | Rename |
| `SetMode(mode, force)` | Switch the mode ([accounts.md](accounts.md) §10) |
| `SetAppRegistration(client_id, tenant)` | Change the app registration |

No token is ever exposed. A method that needs a sign-in answers its URL.

### 2.3 `Folder`: the methods, per account

| Method | Does |
|---|---|
| `Register(path)` | Bind a folder and bring it up ([accounts.md](accounts.md) §7.1) |
| `Unregister()` | Forget the folder; its files stay as a plain directory |
| `Refresh()` | Check OneDrive now, retry what waits |
| `Skipped()` | What the folder cannot show, and why |
| `FreeUpSpace()` | Free up every file nothing holds |
| `Pause(seconds)`, `Resume()` | The user's pause; 0 means until `Resume` |
| `SyncAnyway()` | Lift the automatic hold |
| `SetIgnorePatterns`, `SetThumbnails`, `SetFreeSpaceReserve` | Settings, written to `config.toml` |

### 2.4 `Folder`: the properties, per account

| Property | Meaning |
|---|---|
| `Path`, `Source` | The folder, and `onedrive`; empty with none |
| `State` | `none`, `waiting`, `ready`, `listing` or `error` |
| `LastError` | Every current problem, for people; no client decides by it |
| `Overall`, `Trouble` | The account's state and reason (below); the trouble's sentence |
| `NotUpdated` | Always empty |
| `ItemsListed`, `ItemsPlaced`, `SkippedCount` | Items in OneDrive, shown, not shown |
| `LastChecked` | The last good check with OneDrive |
| `LocalBytes`, `PinnedCount`, `PinnedBytes` | Space on disk; pins and what they keep |
| `Paused`, `PausedUntil`, `HeldBack` | The user's pause; the automatic hold's cause |
| `Writable` | The mount is up and read-write |
| `LiveChanges` | Graph's notification socket ([sync.md](sync.md) §5) |
| `IgnorePatterns`, `Thumbnails`, `FreeSpaceReserve` | The settings |

**`Overall`** is one function (`crates/konedrived/src/status/overall.rs`). The first row that holds
wins:

| State | Reason | When |
|---|---|---|
| `offline` | `signing-in` | The account is signing in |
| `offline` | `signed-out` | The account is not signed in |
| `offline` | `no-folder` | No folder is registered |
| `syncing` | `starting` | `State` is `waiting` |
| `warning` | `stopped` | `State` is `error` |
| `warning` | `conflicts` | Conflict copies are listed |
| `warning` | `quota-full` | OneDrive is full |
| `warning` | `too-big` | Files are too big for the space left |
| `warning` | `blocked` | Changes cannot be uploaded |
| `paused` | `paused` | The user paused the account |
| `paused` | `held-back` | The account holds back by itself |
| `paused` | `throttled` | OneDrive asked to wait |
| `offline` | `unreachable` | OneDrive is out of reach, and nothing else is wrong |
| `warning` | `trouble` | Other trouble that does not stop the folder |
| `syncing` | `listing` | `State` is `listing` |
| `syncing` | `transferring` | Files move, or changes wait to upload |
| `ok` | `up-to-date` | None of the above |

"Out of reach" is a kind the trouble carries (`TroubleKind`), never a wording. During a full
listing, trouble that does not stop the folder is not counted. When the service is not running, a
client shows `offline` by itself.

### 2.5 `Transfers`, per account

| Property | Meaning |
|---|---|
| `Downloads`, `Uploads` | Each transfer: path, bytes done, bytes in all |
| `DownloadSpeed`, `UploadSpeed` | Bytes per second |
| `ActiveDownloads`, `ActiveUploads`, `ThumbnailDownloads` | What moves now |
| `PoolInUse`, `PoolSize`, `PoolCeiling` | The transfer pool |
| `LargeFiles`, `LargeStreams`, `LargeStreamLimit` | Files of 100 MiB and up |
| `RetryAfter`, `RetryAfterRefusal` | OneDrive's wait, and the first file refused in it |
| `Download…` and `Upload…` `LeftCount`, `LeftBytes`, `DoneBytes`, `TimeLeft` | Queue totals |

They are sent once a second while anything moves or OneDrive's wait runs.

### 2.6 `UploadQueue`, per account

| Member | Meaning |
|---|---|
| `Changes(limit)` | The unsent changes, oldest first |
| `UnsentCount()` | How many; read before forgetting or removing, to warn |
| `NotUploaded`, `NotUploadedSummary`, `NotUploadedFiles` | What is kept back |
| `PendingCount`, `PendingBytes`, `BlockedCount`, `TooBigCount` | The counts |
| `QuotaFull`, `QuotaWaitingCount`, `QuotaWaitingBytes` | OneDrive is full |

The meanings are in [writes.md](writes.md) §7.

### 2.7 `Conflicts`, `ActivityLog` and `LocalScan`, per account

| Member | Meaning |
|---|---|
| `Conflicts.List`, `Count`, `MachineName` | Conflict copies; the name they carry |
| `Conflicts.Dismiss(kept_path)` | Take one off the list; the file stays |
| `ActivityLog.Recent(limit)`, `Added` | The newest 200 events; a signal per new one |
| `LocalScan.State`, `Reason`, `Started`, `Finished`, `Took` | The last start-up check |

The event kinds are `ActivityKind` in `crates/konedrive-tree/src/activity.rs`.

### 2.8 `Accounts`

| Member | Meaning |
|---|---|
| `List` | Every account's object, in order |
| `LastError` | Trouble of no account, such as an unreadable `config.toml` |
| `Version`, `Commit` | The daemon's build |
| `SignIn(client_id, tenant, mode)` | Add an account ([accounts.md](accounts.md) §8.2) |
| `CancelSignIn`, `SignInFinished` | Cancel it; the signal when it ends |
| `Remove(account)` | Remove an account ([accounts.md](accounts.md) §8.3) |
| `PauseOnMetered`, `OnBattery`, and their setters | The automatic hold's settings |

### 2.9 `Files`

Each call is routed by path to the account whose folder holds it ([accounts.md](accounts.md)
§3.3). A path in no folder is refused with `OutsideRoot`, with two exceptions: `ItemState` answers
`not-managed`, and `Menu` leaves the path out. The signatures are in `dbus/org.konedrive.Files.xml`.

| Method | Does |
|---|---|
| `Hydrate(path)`, `Dehydrate(path)` | Download one file, or free it up |
| `ItemState(path)` | `online-only`, `hydrating`, `hydrated` or `not-managed` |
| `Pin`, `Unpin`, `FreeUp` (paths) | Keep on this device, or not ([pinning.md](pinning.md) §4) |
| `WebUrl(path)` | The item's page in OneDrive's web interface |
| `Menu(paths)` | What a context menu may offer (§11.2) |

`Menu` decides in one place what the calls behind it would do (`account_folder/menu.rs`). It
changes nothing, opens no file, and never waits for the store's writer.

### 2.10 Errors

A refusal is an error name under `org.konedrive.Error` (`konedrive_dbus::Refusal`). The mapping is
`crates/konedrived/src/dbus/fault.rs`.

| Name | Meaning |
|---|---|
| `NotSignedIn` | No sign-in, or no token |
| `AlreadyRegistered`, `NotEmpty`, `Overlaps` | The folder cannot be registered |
| `Unsupported` | The folder or its filesystem cannot do it |
| `NoRoot`, `NotUp` | No folder, or it is not up |
| `OutsideRoot`, `NoAccount` | The path is in no account's folder |
| `NotManaged` | The user's own file |
| `NotHydrated`, `InUse`, `NotAllowed` | The file cannot be freed up now |
| `NotUploaded` | An unsent change, or not in OneDrive yet |
| `Unreachable` | OneDrive did not answer |
| `NoConflict` | The path names no conflict |
| `WritesNotAllowed`, `ModeNotGranted` | The token export's refusals (§2.11) |
| `Failed` | Anything else |

A bad argument is refused with the bus's `InvalidArgs`. A call `Accounts` or `Account` cannot make
now gets the bus's `Failed`. `SetMode` and `TokenExport` refuse under the names above instead:
`NotSignedIn`, `ModeNotGranted`, `WritesNotAllowed` and `org.konedrive.Error.Failed`.

### 2.11 A development build

A daemon built with the `dev-tools` feature (`scripts/dev-install.sh`,
`scripts/build-rpm.sh --dev-tools`) serves two more interfaces. A release has neither, and its
build stops if `konedrived` holds the token export ([packaging.md](packaging.md) §2).

| Member | Meaning |
|---|---|
| `TokenExport.ReadOnly()` | A `Files.Read` access token for about an hour, whatever the mode |
| `TokenExport.ReadWrite()` | A token that writes, for the test account's harness only |
| `DevTools.AddAccount(label)` | A signed-out, read-only account with no folder |

`TokenExport` never hands out the refresh token, and refuses `NotSignedIn` without a token.
`ReadWrite` is refused `WritesNotAllowed` unless the drive is in `write_test_drive_ids`, and
`ModeNotGranted` unless the account is read-write.

### 2.12 The words for the codes

What a code means to a person is written once, in English, in the crate `konedrive-text`.

| Module | The codes |
|---|---|
| `reasons` | `Reason`: why a change is not uploaded |
| `waits` | `WaitsFor`: what keeps an item here |
| `skipped` | `Folder.Skipped()`: why an item is not shown |
| `files` | `Refusal`, for each file operation |
| `menu` | `Files.Menu`'s `free-up-why` |

The window and `konedrivectl` read the catalogue directly. The Dolphin plugin uses C++ generated
from it (`dolphin/src/generated/`), each sentence inside `i18nc` for KDE's translators. The
generated files are in git, so the C++ build needs no cargo. A new code without words fails the
tests. The steps are in `docs/developing.md`, "A new reason or refusal".

## 3. The command line

`konedrivectl` calls the same interfaces as the window. Its commands are in
[the command line](../command-line.md), and `konedrivectl <command> --help` has each in full.

**Choosing the account** (`choice.rs`). A command for one account takes `--account`, else
`KONEDRIVE_ACCOUNT`, else the only account. The name matches an id exactly, or a label or email in
any case.

- A name that fits no account or several, or several accounts with none named, stop the command
  with status 2. It never guesses.
- With no account at all, it stops with status 1. `login` then names `account add`.
- Path commands refuse `--account`: the path decides the account.
- `account list` shows every account in the order added.

**Refusals** become sentences by their error name (`text/refusals.rs`, §2.12). A path's last part
is never resolved, so a symbolic link reaches the daemon as a link.

## 4. The window

The window is `konedrive` (`crates/konedrive-window`): Slint in its Fluent style, with no Qt or KDE
library, under Wayland or X11. Its pages are in [the user guide](../user-guide.md).

**What it asks the daemon.** Every call runs on a tokio worker, and its answer returns to Slint's
event loop as an event. Calls time out after 25 s. Calls the daemon answers only when the work is
done (`Register`, `Unregister`, `FreeUpSpace`, `SetIgnorePatterns`, `Remove`) use a second
connection with no limit.

**How it stays current.**

- Each interface is read once with `GetAll`, then followed by `PropertiesChanged`.
- It hears every signal under `/org/konedrive/Accounts`, and `NameOwnerChanged` of the service.
- A list is read again when the count beside it changes.
- A one-second clock ages the times it shows.

**The state is the daemon's.** The words and icon of an account come from `Folder.Overall` alone.
The window says only one thing by itself: that the service is not running.

**Adding an account** asks for the mode, then calls `Accounts.SignIn` and waits for its
`SignInFinished`. The folder comes from the desktop's FileChooser portal. Without one, or with no
answer in 5 s, the window takes a typed path. Before `Folder.Register`, `folder_choice::check` (a
`FolderCheck`) refuses a folder that is missing, not empty, or in an account's folder.

**Before loss.** Forgetting a folder and removing an account read `UploadQueue.UnsentCount`, and
warn when changes are unsent.

**Versions.** The sidebar shows the window's version, and says to restart the service when the
daemon's `Version` or `Commit` differ. `release_check` asks GitHub for the latest release once a
day, unless turned off, and only notifies.

**After an update** the packages restart the daemon, not the window. When the daemon comes back as
another build and the program file changed, the window runs the new program in the same process
(`SelfRestart`).

**Places.** Each folder gets an entry `OneDrive — <label>` in KDE's `user-places.xbel` and in GTK's
bookmarks, on any desktop. The user's own entries are never changed.

**One instance.** The window owns `org.konedrive.konedrive`. A second start activates the first and
exits. Its settings are in `konedriverc` (`[General]`), and the daemon knows none of them.

## 5. The tray icon

Each account has one of five states, from `Folder.Overall`. With several accounts, each has its own
icon if "Show a tray icon for each account" is on. Otherwise one icon shows the worst state
(`app_status::rank`).

| State | Icon | `Overall` |
|---|---|---|
| needs attention | `cloud_error`, red | `warning` |
| signed out | `cloud_off`, grey | `offline`, or no service |
| paused | `cloud`, grey | `paused` |
| syncing | `cloud_sync`, blue | `syncing` |
| synced | `cloud_checkmark`, blue | `ok` |

The icons are StatusNotifierItems served through ksni (`tray_icons`). Each has a stable id,
`konedrive-<account id>` or `konedrive`, so the panel remembers whether to show it. The window
draws them, so they look the same on every desktop.

## 6. Notifications

The window's process sends them, not the daemon, to `org.freedesktop.Notifications`. They carry
the hint `desktop-entry=org.konedrive.KOneDrive`, so the desktop's settings control them.
`notifier` decides what to tell.

| Event | When |
|---|---|
| `signedOut` | An account signed out by itself |
| `diskFull`, `downloadFailed`, `updateFailed` | A download or update failed |
| `uploadFailed` | A change cannot be uploaded, or OneDrive is full |
| `conflict` | A conflict copy was made |
| `notRemovedHere`, `nameTaken` | OneDrive holds what the folder cannot show (F299, F304) |
| `throttled` | A file was refused during OneDrive's wait |
| `newerRelease` | A newer release is out |

An event is chosen by its kind, never its wording. The first is sent at once, and the rest within
10 s become one summary. With several accounts, the title names the account. A click opens the
window where the event is dealt with (`Notice.section`). With the app quit, nothing notifies, and
nothing is told later.

## 7. Download and upload progress in Plasma

A transfer still running after 2 s becomes a Plasma job (`transfer_jobs`, `plasma_job_view`), the
way Dolphin shows its own copies. It uses `org.kde.JobViewServerV2` on `org.kde.kuiserver`, which
only Plasma serves. At most 5 jobs show per account and way, and the rest are one job. With several
accounts, the title names the account. A failure event for the same path fails its job.

## 8. Thumbnails

Dolphin draws a preview by reading the file, and reading a file that is not on disk downloads it.
So KOneDrive writes OneDrive's own thumbnails into the cache KIO reads (`desktop/thumbs.rs`).

**Why it works.** KIO finds a cached thumbnail by the MD5 of the file's FullyEncoded `file://` URI,
and draws it without opening the file. `tests/kio/kio_probe.cpp` measured this on KIO 6.30.0 on
2026-09-24.

**The filler** is a task of the folder's sync ([sync.md](sync.md) §9).

- **What.** Images, videos, PDF, PostScript, OpenDocument, Office documents and EPUB. Not plain
  text: a folder of code would ask for thousands.
- **How.** One Graph request per file, `c512x512`, scaled down into `x-large`, `large` and `normal`.
  `xx-large` (1024 px) is not filled: it would be a second request at four times the bytes.
- **Once.** Each settled answer is recorded in `thumbnail_marks`. A file is asked again only when
  its content or path changes.
- **When.** After every listing cycle and every ten minutes. The ten-minute drain also remakes
  thumbnails missing from the cache.
- **Out of the way.** A thumbnail is a Graph request, not a download, and takes no slot of the
  transfer pool. At most two run at once, and none while anything else waits for OneDrive
  (`desktop/thumbs/request_start.rs`).

The setting is per account and on by default: "Previews without downloading" in the window,
`konedrivectl sync thumbnails`. Off, Dolphin reads every file it previews. For a name with no
extension, KIO still reads the first bytes, as a range read (K1).

## 9. Baloo

KDE's file indexer reads every file, which would download the whole drive. So each folder is
excluded from Baloo (`desktop/baloo.rs`) with `balooctl6`, when it is registered or brought up.
Forget and an account's removal take the exclusion off, but only one the daemon added: that is
recorded in `config.toml` (`baloo_excluded`). The daemon reads `baloofilerc` itself, since
`balooctl6 config list` was seen to print an empty list. Each call is killed after 10 s.

The cost: no desktop search inside the folder (W14).

## 10. KDE's directory notifications

A file manager's watch on a directory ends when the mount under it goes. So when a folder is
mounted again or taken off, the daemon sends `org.kde.KDirNotify.FilesAdded`
(`desktop/dirnotify.rs`), and KDE's programs list it again. Changes inside a mounted folder reach
watchers through the mount ([mount.md](mount.md) §9).

## 11. Dolphin plugins

Two plugins in `dolphin/` run inside Dolphin, where a crash takes the file manager down. Both are
tested never to open a file in the folder (`dolphin/tests/noopentest.cpp`).

### 11.1 Emblems

The overlay plugin reads attributes by name with `lstat` and `lgetxattr`, and never opens anything
(`dolphin/src/filestate.cpp`). The mount answers them from the item's row ([mount.md](mount.md)
§4). The upload mark `user.konedrive.sync` decides alone when it is there.

| `user.konedrive.sync` | Emblem |
|---|---|
| `pending`, `uploading` | White circular arrows in a solid blue circle |
| `blocked` | White × in a solid red circle |
| absent | By the state and the pin, below |

| File state | Pinned | Emblem |
|---|---|---|
| `online-only` | no | Blue cloud |
| `online-only` | yes | White circular arrows in a solid blue circle |
| `hydrating` | either | White circular arrows in a solid blue circle |
| `hydrated` | no | Green check in an outlined circle |
| `hydrated` | yes | White check in a solid green circle |
| outside a folder, or unknown | — | None |

**A folder's attributes** sum up everything below it, at any depth (`mount/item_lookup.rs`):

- `sync`: `blocked` if anything below is blocked. Else its own mark. Else `pending` if anything
  below is unsent.
- `state`: `hydrating` while a file below downloads. Else `online-only` while a file below is not
  on disk. Else `hydrated`. An empty folder is `online-only`, or `hydrated` when pinned.
- `pin`: `1` when a pin holds everything below. `partial` when something below is excepted
  ([pinning.md](pinning.md) §2.2).

A folder OneDrive does not have yet has no state. The emblem's shape says whether everything below
is on disk (a check) or not (a cloud). The green fill says whether a pin holds: whole, or half when
something below is excepted.

| Folder state | Pin | Emblem |
|---|---|---|
| `hydrating` | any | White circular arrows in a solid blue circle |
| `online-only` | none | Blue cloud |
| `online-only` | `partial` | Blue cloud, its left half filled green |
| `online-only` | `1` | White circular arrows in a solid blue circle |
| `hydrated` | none | Green check in an outlined circle |
| `hydrated` | `partial` | Check in a circle filled green on its left half |
| `hydrated` | `1` | White check in a solid green circle |
| none | none | None |
| none | `partial`, `1` | The check of `hydrated` |

No walk of the folder is needed. Triggers keep the counts below each directory on its row
(`item_store/counts_below.rs`). Exceptions to a pin are found from the few exceptions up
(`ItemReader::has_exception_below`). The mount counts downloads below, and the plan blocked items.
The mount announces a folder's change when what is below it turns, and `IN_ATTRIB` tells the
plugin ([mount.md](mount.md) §9). With the daemon stopped, downloaded copies keep their marks and
show as downloaded.

### 11.2 The context menu

The action plugin adds "Always Keep on This Device", "Free Up Space" and "Open in OneDrive"
([pinning.md](pinning.md) §4).

**The daemon decides.** For a selection inside a folder, the plugin makes one `Files.Menu` call
and sets each entry from the answer. Elsewhere it makes no call.

**Dolphin never waits.** Dolphin asks for entries synchronously, so the plugin shows them disabled
at once and calls asynchronously. An error or no answer within 2 s hides the section. Building a
menu never starts the daemon.

A disabled entry shows the catalogue's reason as its tooltip (§2.12). A value the plugin does not
know hides the entry.

**An entry's action** calls `Pin`, `Unpin` or `FreeUp` with the answer's paths, with no timeout,
since downloads can take minutes. A click starts the daemon if it stopped. "Open in OneDrive"
calls `WebUrl` and opens only an `https` address. Refusals use the catalogue's words.

## 12. Known limits

- Dolphin still reads some files itself (K1).
- "Move to Trash" needs KDE Frameworks 6.21 to avoid a download (K34).
- No desktop search inside the folder (W14).
- "Open in OneDrive" uses whichever personal account the browser has (F295).
- With the daemon stopped, the folder shows only what is on disk (F296).
- Notifications need the app running (§6).
- Search results and Recent Files show no emblems, since they do not use `file://` URLs.
- How the tray, popups and job tracker render is not tested.
