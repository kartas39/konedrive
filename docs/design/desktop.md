# Desktop integration

What sits on top of the daemon: its D-Bus API, the command line, the KOneDrive window and tray
icon, notifications, progress in Plasma, thumbnails, the Baloo exclusion, KDE's directory
notifications, and the Dolphin plugins. The daemon's own work is in [sync.md](sync.md),
[mount.md](mount.md) and [writes.md](writes.md).

## 1. Principles

- **Every client talks to the daemon.** The window, the tray, the command line and the Dolphin menu
  call D-Bus methods and show what the daemon publishes. The window never touches the folder. The
  Dolphin emblems are the one exception: they read the attributes the mount answers, by name
  (§11.1).
- **Every feature has a command-line path.** Anything the window can do, `konedrivectl` can do.
- **The daemon decides, the clients say it.** The state of an account as a whole is one function in
  the daemon (`Folder.Overall`, §2.4); a client turns its reason into words and an icon, and decides
  nothing from a sentence.
- **Refusals have names.** A refusal is a D-Bus error name; clients match the name, never the
  message, and turn it into a sentence about the user's file and what to do next (§2.10).
- **Codes cross the bus, and their sentences are written once** (§2.12).
- **No client opens a file in the folder.** Opening a file that is not on disk reads it from
  OneDrive; the plugins and the daemon's queries read attributes by name instead.

## 2. The D-Bus API

### 2.1 Names and objects

Session bus, service `org.konedrive.Daemon`. The objects are in [accounts.md](accounts.md) §5:
`/org/konedrive/Accounts` with `Accounts`, `Files` and the `ObjectManager`, and one
`/org/konedrive/Accounts/<id>` per account with `Account`, `Folder`, `Transfers`, `UploadQueue`,
`Conflicts`, `LocalScan` and `ActivityLog`. A development build adds `DevTools` and `TokenExport`
(§2.11).

No name carries a version: the daemon and its clients are installed at one version
([packaging.md](packaging.md) §1). A member does not repeat its interface's name (`Conflicts.List`,
not `Conflicts.Conflicts`). The definitions are `dbus/*.xml`, one file per interface, with each
member's meaning in its comment; a test (`crates/konedrived/tests/dbus_api.rs`) holds each against
the live interface's signatures. The daemon is D-Bus activated
(`SystemdService=konedrived.service`), so the first call from any client starts it, and every object
is on the bus before the name is claimed ([accounts.md](accounts.md) §3.2).

Properties change through `PropertiesChanged`, each under the interface that holds it. Which
property goes out how is one table (`dbus/properties.rs`), which the getters answer through too, so
a property cannot be read one way and announced another:

- **coalesced**: the counters, `Conflicts.Count` and what of `Transfers` changes often: at most one
  signal per interface per 250 ms (`dbus/signals.rs`), so a drive of hundreds of thousands of items
  cannot flood the bus;
- **at once**: the folder's state, path, errors, the pause and the hold, `Writable`, `LiveChanges`,
  `QuotaFull`;
- **decided**: `Overall`, `Trouble` and `NotUpdated`, each announced the moment what it says
  changes, and never otherwise. When `Overall` changes, the coalesced properties that changed and
  are not sent yet go first, so a reason never arrives ahead of the count a client says with it.

`IgnorePatterns`, `FreeSpaceReserve` and `Thumbnails` are announced by the call that sets them.

### 2.2 `Account`, per account

| Member | Meaning |
|---|---|
| `Id` (`s`), `Label` (`s`) | the account's id, the last element of its object path, and its name ([accounts.md](accounts.md) §2) |
| `ClientId` (`s`), `Tenant` (`s`) | the app registration the account signs in with ([accounts.md](accounts.md) §8.1): its own client ID, empty for konedrive's; the tenant as stored, empty for `common`. Only `SetAppRegistration` changes them |
| `Mode` (`s`) | the access mode the account runs in, `read-only` or `read-write` ([accounts.md](accounts.md) §10) |
| `State` (`s`) | `signed-out`, `signing-in` or `signed-in` |
| `LastError` (`s`) | the reason for the last failure, a sign-in refused as another account's included; with none, why an account `config.toml` says is read-write runs read-only, or that Microsoft answered a read-only request with a token that can write (F66); empty otherwise |
| `ReadOnlyWanted` (`b`), `UnsentBeforeReadOnly` (`t`) | a switch to read-only that waits for the unsent changes, and how many are still to send ([writes.md](writes.md) §2.3) |
| `DisplayName`, `Email` (`s`) | from `GET /me`; empty for a signed-out account |
| `QuotaUsed`, `QuotaTotal`, `QuotaRemaining` (`t`), `QuotaState` (`s`) | the account's one quota, whoever reads it: the account's info (a sign-in, `RefreshInfo`) or the uploads' space check. `QuotaRemaining` is Graph's `quota.remaining`, never `total - used`; between reads the bytes uploaded come off it. Kept in `account.json` across restarts |
| `BeginSignIn() → s url` | starts a sign-in of this account and answers the URL to open; the bus's `Failed` for an account that is signed in or signing in |
| `CancelSignIn()`, `SignOut()`, `RefreshInfo()` | as named; `SignOut` deletes the refresh token and the cached profile and quota |
| `SetLabel(s)` | renames the account; `InvalidArgs` for a label the rules refuse, with the rule |
| `SetMode(s mode, b force) → s sign_in_url` | switches the access mode ([accounts.md](accounts.md) §10); the URL of the sign-in a switch to read-write needs, empty when none. Refused `NotSignedIn` (to read-write), `InvalidArgs` for another mode, `Failed` when it cannot be done now. A switch to read-write ends in `Mode` turning `read-write`, or in `LastError` saying why not; cancelled, in neither |
| `SetAppRegistration(s client_id, s tenant) → s sign_in_url` | changes the account's app registration ([accounts.md](accounts.md) §8.1), two empty strings for konedrive's own: the URL of a sign-in with it, empty for the registration the account has already. Refused `InvalidArgs` with `SignIn`'s messages, the bus's `Failed` when it cannot be done now. It ends in `ClientId` and `Tenant` turning the new ones, or in `LastError` saying why not; cancelled, in neither |

No token is ever exposed through `Account`.

### 2.3 `Folder`: the methods, per account

| Method | Does |
|---|---|
| `Register(s path)` | binds a folder to the account and brings it up; the refusals and their order are in [accounts.md](accounts.md) §7.1 |
| `Unregister()` | Forget: the mount comes off, and the folder is a plain directory with what it holds on this computer ([accounts.md](accounts.md) §7.2). Never refused for unsent changes; a client warns first with `UploadQueue.UnsentCount` |
| `Refresh()` | asks OneDrive for changes now, tries the changes in backoff now and once more those OneDrive refused as not allowed (`forbidden`), and reads the quota again. A folder that is down after a failure is brought up first, and one whose sync could not start has it started. Refused `NotUp`, with why, when that fails and for a folder that only waits (`State` `waiting`) |
| `Skipped() → a(ssss)` | everything OneDrive has that the folder cannot hold: (path in OneDrive, reason, what keeps it here, where it is here) ([sync.md](sync.md) §5, §6) |
| `FreeUpSpace() → (u files, t bytes)` | frees up every downloaded file that nothing holds ([mount.md](mount.md) §6): the files freed and their bytes. A file a pin keeps, a download is filling, or that holds an unsent change is left, and is not counted in the answer |
| `Pause(u seconds)`, `Resume()` | the user's pause, for `seconds` or until `Resume` when 0 ([writes.md](writes.md) §6.3); `NoRoot` with no folder |
| `SyncAnyway()` | lifts this account's automatic hold until a source or the hold's settings change ([writes.md](writes.md) §6.3) |
| `SetIgnorePatterns(as)` | the names of the user's own files that are never uploaded ([writes.md](writes.md) §3); `InvalidArgs` for an empty pattern, one holding `/` or a NUL, or one longer than 255 bytes |
| `SetThumbnails(b)` | whether Graph's thumbnails are fetched for this account (§8) |
| `SetFreeSpaceReserve(t gigabytes)` | the free space the downloads of pinned files leave on the folder's disk ([pinning.md](pinning.md) §3) |

Each setting is written to the account's section of `config.toml` and taken at once.

### 2.4 `Folder`: the properties, per account

| Property | Meaning |
|---|---|
| `Path` (`s`) | the account's folder, empty when it has none; a folder `config.toml` records has its path from the daemon's start, while `State` is `waiting` |
| `State` (`s`) | `none` (no folder), `waiting` (recorded and being brought up, nothing known to be wrong), `ready`, `listing` (the folder is up and a full listing runs, in place of `ready`), or `error` (it could not be brought up, its sync stopped on an error, or its account is held back at load); computed (`status::snapshot::published_state`), never stored |
| `Source` (`s`) | `onedrive`, or empty with no folder |
| `LastError` (`s`) | every current problem, joined with ". ": the registration's, the sync's, the upload queue's note, the pinned files that wait for disk space. For the log and for people; no client decides anything by it |
| `Overall` (`(ss)`) | the state the account is in as a whole, and the reason (below) |
| `Trouble` (`s`) | the sentence of the trouble there is now, whatever `Overall`'s reason is: while `State` is `error`, what `LastError` says; while it is `ready`, the problems that do not stop the folder, OneDrive out of reach among them; empty otherwise |
| `NotUpdated` (`s`) | empty: a file changed in OneDrive has its downloaded copy removed and is read from OneDrive again, so no update fails and waits |
| `ItemsListed`, `ItemsPlaced`, `SkippedCount` (`t`) | items in OneDrive, items the folder shows, and what it cannot hold |
| `LastChecked` (`x`) | unix time of the last successful check with OneDrive; 0 for never |
| `LocalBytes` (`t`) | the space the folder's files take in the backing directory (`st_blocks × 512`): a file that is not on disk takes none |
| `PinnedCount` (`u`) | how many files and folders carry a pin of their own |
| `PinnedBytes` (`t`) | the sizes the folder shows of the files those pins hold |
| `IgnorePatterns` (`as`), `Thumbnails` (`b`), `FreeSpaceReserve` (`t`) | the settings of §2.3 |
| `Paused` (`b`), `PausedUntil` (`x`) | the user's pause, and when it ends by itself (0: until `Resume`) |
| `HeldBack` (`s`) | why the account holds back by itself: `metered`, `on-battery`, `power-saver`, or empty |
| `Writable` (`b`) | the folder's mount is up and switched to read-write, which follows `Account.Mode` |
| `LiveChanges` (`s`) | `connected` (Graph's notification socket is up; the poll runs every 5 minutes), `connecting` (the poll runs every minute), or `off` (paused, held back, or no sync) ([sync.md](sync.md) §5) |

**The account as a whole.** `Folder.Overall` is a state — `ok`, `syncing`, `warning`, `paused` or
`offline` — and a reason. The rule is one function over what the account and its folder publish
(`crates/konedrived/src/status/overall.rs`); the spellings are `konedrive_dbus::overall`'s. The
first row that holds decides:

| State | Reason | When |
|---|---|---|
| `offline` | `signing-in` | the account is signing in |
| `offline` | `signed-out` | the account is not signed in |
| `offline` | `no-folder` | no folder is registered |
| `syncing` | `starting` | `State` is `waiting` |
| `warning` | `stopped` | `State` is `error` |
| `warning` | `conflicts` | conflict copies are listed |
| `warning` | `quota-full` | OneDrive is full |
| `warning` | `too-big` | files are too big for the space left |
| `warning` | `blocked` | changes cannot be uploaded |
| `paused` | `paused` | the user paused the account |
| `paused` | `held-back` | the account holds back by itself |
| `paused` | `throttled` | OneDrive asked the account to wait (`Transfers.RetryAfter`) |
| `offline` | `unreachable` | OneDrive cannot be reached, and nothing else is wrong |
| `warning` | `trouble` | any other trouble that does not stop the folder |
| `syncing` | `listing` | `State` is `listing` |
| `syncing` | `transferring` | files are downloading or uploading, or changes wait to upload |
| `ok` | `up-to-date` | none of the above |

- Nothing is decided by a sentence: out of reach is a kind the sync's trouble carries
  (`TroubleKind`), never a wording.
- While a full listing runs, trouble that does not stop the folder is not counted.
- `konedrive_dbus::overall` also spells `not-updated`, which the daemon never decides.
- The one state no daemon can say is "the service is not running": a client shows `offline` for it
  by itself.

### 2.5 `Transfers`, per account

| Property | Meaning |
|---|---|
| `Downloads`, `Uploads` (`a(stt)`) | each transfer under way as (path, bytes done, bytes total): a download for as long as it holds its slot of the pool, until the file landed or the try failed; no thumbnail is one |
| `DownloadSpeed`, `UploadSpeed` (`t`) | bytes a second each way, the average of the last 3 s |
| `ActiveDownloads`, `ActiveUploads` (`u`) | the files moving now, each once however many streams it runs |
| `ThumbnailDownloads` (`u`) | the thumbnails being downloaded now (§8); none of them is a file of `Downloads`, and their bytes count in `DownloadSpeed` |
| `PoolInUse`, `PoolSize`, `PoolCeiling` (`u`) | the account's transfer pool: every slot held now (it may be above the size), how many requests it has in flight at most now, which adapts to OneDrive's throttling, and its ceiling (`[transfers] max`) |
| `LargeFiles`, `LargeStreams`, `LargeStreamLimit` (`u`) | the large files (100 MiB and up) the sync moves now, their streams, and how many may run at once (`[transfers] large`); a file being opened is never one |
| `RetryAfter` (`u`) | the seconds left of OneDrive's `Retry-After`, during which no transfer starts |
| `RetryAfterRefusal` (`s`) | the first file a program was refused during that wait: a read of content not on disk, an open for writing or a `Hydrate` fails at once with `EAGAIN` meanwhile ([mount.md](mount.md) §5) |
| `DownloadLeftCount`, `DownloadLeftBytes`, `DownloadDoneBytes`, `DownloadTimeLeft`, and the same four for uploads | the queue totals: the pinned files not on disk yet and each file being opened while its download runs, or the unsent changes; their bytes less what is moved; the bytes moved since nothing was last left; the seconds left at the speed of the last 30 s (0: unknown). What is kept back is not left |

They are published once a second while anything moves or a `Retry-After` runs.

### 2.6 `UploadQueue`, per account

What waits to go up and what is kept back. The meaning of each is in [writes.md](writes.md) §7
and in the comments of `dbus/org.konedrive.UploadQueue.xml`.

| Member | |
|---|---|
| `Changes(u limit) → a(tsssttsx)` | the unsent changes, oldest first: (seq, kind, path, state, bytes sent, bytes in all, reason, next try) |
| `UnsentCount() → t` | every unsent change, whatever holds it: what a client reads to warn before `Folder.Unregister` and `Accounts.Remove`; answered in any state of the folder |
| `NotUploaded() → a(ss)`, `NotUploadedSummary() → a(ssut)`, `NotUploadedFiles(s reason, u limit) → (a(ss) items, u total)` | what is kept back, by path, by reason, and the files of one reason |
| `PendingCount` (`u`), `PendingBytes` (`t`), `BlockedCount` (`u`), `QuotaFull` (`b`), `QuotaWaitingCount` (`u`), `QuotaWaitingBytes` (`t`), `TooBigCount` (`u`) | the counts of the window's Status page |

`Changes` and the three lists are refused `Unsupported` with no OneDrive folder, `NoRoot` with no
folder, and `NotUp`, with why, for a folder that is not up or whose sync has not started.

### 2.7 `Conflicts`, `ActivityLog` and `LocalScan`, per account

- **`Conflicts.List() → a(xsss)`**: (time, original path, path of the kept version, kind); the kind
  is `copy`, a conflict copy ([writes.md](writes.md) §5). `Dismiss(s kept_path)` takes one off the
  list, `NoConflict` for a path that names none; the file stays. `Count` (`u`) and `MachineName`
  (`s`), the name conflict copies are named after.
- **`ActivityLog.Recent(u limit) → a(xsss)`**: (time, kind, path, detail), newest first; the store
  keeps the newest 200. `Added(x, s, s, s)` announces each event as it is recorded; a client that
  falls behind can miss some, and `Recent` still has them. The kinds are `konedrive_tree`'s
  `ActivityKind` (`crates/konedrive-tree/src/activity.rs`): `downloaded`, `freed`, `added`,
  `updated`, `removed`, `moved`, `first-sync-began`, `first-sync-ended`, `conflict`,
  `not-removed-here`, `name-taken-in-onedrive`, `store-rebuilt`, `failed`, `update-failed`, and
  for a read-write account
  `uploaded`, `cloud-moved`, `cloud-deleted`, `upload-failed`, `restored`, `not-uploaded`. A full
  disk is the exact detail `not enough disk space`. The log is a summary: a first listing is two
  events of the folder, not one per item; at most 50 events of each kind of what OneDrive changed
  are logged between the ends of two listings; a `FreeUpSpace` is one `freed` event.
- **`LocalScan`**: the start-up check as the bus shows it ([mount.md](mount.md) §7). `State`
  (`running`, `idle`, or `none` before the first since the daemon started), `Reason` (`start`),
  `Started`, `Finished` and `Took`. Published when a check begins and when it ends.

### 2.8 `Accounts`

| Member | Meaning |
|---|---|
| `List` (`ao`) | every account's object, in account order |
| `LastError` (`s`) | trouble that belongs to no account: `config.toml` cannot be read or was written by a newer version, a migration step failed, an account could not be loaded |
| `Version`, `Commit` (`s`) | the daemon's build; never change while it runs (§4, the version line) |
| `PauseOnMetered` (`b`), `OnBattery` (`s`) | the automatic hold's settings, one pair for every account ([writes.md](writes.md) §6.3) |
| `SignIn(s client_id, s tenant, s mode) → (u sign_in, s url)`, `CancelSignIn(u) → b`, `SignInFinished(u, s, s, o)` (signal) | adding an account by signing in with an app registration, two empty strings for konedrive's own, in the mode chosen, `read-only` or `read-write` ([accounts.md](accounts.md) §8.2) |
| `Remove(o account)` | removing an account ([accounts.md](accounts.md) §8.3) |
| `SetPauseOnMetered(b)`, `SetOnBattery(s)` | change the hold's settings for every account at once, written to `config.toml`; each ends every account's `SyncAnyway`. `InvalidArgs` for an `on_battery` choice other than `sync`, `power-saver` or `pause` |

The same object is an `org.freedesktop.DBus.ObjectManager` ([accounts.md](accounts.md) §5).

### 2.9 `Files`

The calls on one file or on chosen paths, each routed by path to the account whose folder holds it
([accounts.md](accounts.md) §3.3). A path in no account's folder is refused `OutsideRoot`.

| Method | Does |
|---|---|
| `Hydrate(s path)` | downloads one file now ([mount.md](mount.md) §5) |
| `Dehydrate(s path)` | frees up one file ([mount.md](mount.md) §6): `NotUploaded` for one with an unsent change, `NotAllowed` for one a pin holds for, `NotHydrated` for one that is being downloaded, `InUse` for one that could not be freed after all; one that is not on disk is answered at once, as freed |
| `ItemState(s path) → s` | `online-only`, `hydrating`, `hydrated`, or `not-managed` (a file or a folder OneDrive has not yet, a path in no folder): the folder's `user.konedrive.state`, read by name through the mount, never by opening the file; a folder's says what is below it (§11.1) |
| `Pin(as) → u`, `Unpin(as) → u`, `FreeUp(as) → (u files, t bytes, u skipped_pinned)` | "Always keep on this device", unpinning, and "Free up space" for chosen paths ([pinning.md](pinning.md) §4, §4.1) |
| `WebUrl(s path) → s url` | "Open in OneDrive": the address of the item's page in OneDrive's web interface, asked of Graph each time; an account's folder itself answers the drive's root. `NotUploaded` for an item OneDrive does not have yet, `NotSignedIn`, `Unreachable` when OneDrive does not answer, `NotManaged` for a file of the user's own, `Failed` otherwise. The caller opens the address (F295) |
| `Menu(as) → a{sv}` | what a file manager's context menu may offer for a selection ([pinning.md](pinning.md) §4.2): the keys `paths`, `always-keep` (`hidden`, `off`, `on`), `free-up` (`hidden`, `enabled`, `disabled`), `free-up-why` (`not-uploaded`), `open-online` (`hidden`, `enabled`, `disabled`) and `open-online-path` |

`Menu` decides in one place what the calls behind it would take and refuse
(`account_folder/menu.rs`). It changes nothing, opens no file, and waits for nothing that can take
long: each account's mount answers from its own reading connection to the store, which never waits
for the store's writer. Over several accounts' folders, `free-up-why` is that of the first account
that refuses, in the order the accounts' paths first come in the selection. The answer is about
the moment it was asked: a call made after it can still be refused.

### 2.10 Errors

A refusal is an error name under `org.konedrive.Error` (`konedrive_dbus::Refusal`). The daemon
answers: `NotSignedIn`, `AlreadyRegistered`, `NotEmpty`, `Overlaps`, `Unsupported`, `NoRoot`,
`NotUp` (the folder is not up, or its sync is not running), `OutsideRoot`, `NotManaged`,
`NotHydrated`, `InUse`, `NotAllowed` (a pin holds for it), `NotUploaded` (an unsent change, or an
item OneDrive does not have yet), `Unreachable`, `NoConflict`, `NoAccount`, `WritesNotAllowed` and
`ModeNotGranted` (the token export, §2.11), and `Failed` for everything without a name of its own
(an I/O failure, an account held back at load, a `Hydrate` during OneDrive's `Retry-After`).

An argument that will not do — a label, a client ID, a tenant, a mode, an `on_battery` choice, an
ignore pattern — is refused with the bus's own `InvalidArgs`. `Accounts` refuses with the bus's
`Failed` (`org.freedesktop.DBus.Error.Failed`) a call that is not possible now: anything while
`config.toml` cannot be read. `Account`'s `BeginSignIn`, `SignOut`, `SetLabel` and
`SetAppRegistration` refuse with the bus's `Failed` too; `SetMode`'s `Failed` is
`org.konedrive.Error.Failed`. The mapping is one file, `crates/konedrived/src/dbus/fault.rs`.

### 2.11 A development build

A daemon built with the `dev-tools` feature (`scripts/dev-install.sh`, `scripts/build-rpm.sh
--dev-tools`) serves two more interfaces; the released package has neither, and its build stops if
`konedrived` holds the token export ([packaging.md](packaging.md) §2).

- **`TokenExport`**, per account. `ReadOnly() → s`: an access token for a test run in the VM, about
  an hour of `Files.Read` on the account's drive, whatever its mode; never the refresh token.
  `ReadWrite() → s`, for the test account's harness only: refused `WritesNotAllowed` unless the
  account's drive is in `write_test_drive_ids`, `ModeNotGranted` unless the account is read-write.
  Both are refused `NotSignedIn` when there is no token.
- **`DevTools`**, on `/org/konedrive/Accounts`. `AddAccount(s label) → o`: a signed-out, read-only
  account with no folder, which never has to sign in; `InvalidArgs` for a label the rules refuse.

### 2.12 The words for the codes

What a code means to a person is written once, in English, in the crate `konedrive-text`, which
knows only the codes (`konedrive-reason`, `konedrive-dbus`):

| Module | The codes | Shown by |
|---|---|---|
| `reasons` | every key of `Reason` and `LocalSkip`: why a change is not uploaded | the window, `konedrivectl` |
| `waits` | every key of `WaitsFor`: what keeps an item here that the folder cannot hold | the window, `konedrivectl` |
| `skipped` | every reason of `Folder.Skipped()`: why an item OneDrive has is not shown in the folder | the window, `konedrivectl` |
| `files` | every name of `Refusal`, for each of four operations on a file: keep on this device, unpin, free up, open in OneDrive; and what the Dolphin plugin says of a call the daemon never answered | the Dolphin plugin, `konedrivectl` |
| `menu` | every `free-up-why` of `Files.Menu`, and the tooltip of a disabled "Open in OneDrive" | the Dolphin plugin |

- **A sentence** is written as the window or the plugin shows it: a capital first letter, a full
  stop, and named places for what is filled in. A code may have no sentence: such a reason is shown
  as the daemon stored it, and such a refusal with the daemon's message.
- **`konedrivectl` and the window** read the catalogue directly.
- **The Dolphin plugin** is built with C++ generated from the catalogue, every sentence a literal
  inside `i18nc`, so that translation stays where KDE's tools expect it:
  `dolphin/src/generated/refusaltexts.{h,cpp}`. The files are in git, and the C++ build does not
  run cargo.
- **A new code gets its words or the tests fail.** The crate's tests hold the catalogue against the
  codes, and `crates/konedrive-text/tests/generated.rs` fails when a generated file in git differs
  from what the generator writes now. The steps are in `CONTRIBUTING.md`, "A new reason or
  refusal".

The words for `Overall`'s reasons are written in the window and in `konedrivectl`, each on its
own.

## 3. The command line

`konedrivectl` talks to the same interfaces (`crates/konedrivectl/`). The user's list of commands
is `docs/command-line.md`; `konedrivectl <command> --help` has each in full.

**Choosing the account** (`choice.rs`). A command that acts on one account takes it from the
global option `--account <id | label | email>`, else from `KONEDRIVE_ACCOUNT` (empty counts as
unset), else it is the only account there is. The name is matched as an id, a label and an email,
label and email in any case. A name that fits no account, or several, or several accounts and none
named, stops the command with exit status 2 and lists them; with no account at all it stops with
status 1 and says how to add one. A name that fits two accounts — one's label is another's email,
or a hand-edited `config.toml` — is refused, never taken as the first. The commands that take a
path, and `account list`, `account add`, `account rename`, `account remove`, `settings` and
`sync anyway --all`, refuse `--account` with status 2 and ignore
`KONEDRIVE_ACCOUNT`. With several accounts each success line starts with the account's label.

| Command | Account | Calls |
|---|---|---|
| `--version` | — | the command's own build, then `Accounts.Version` and `Commit` |
| `account list` | — | every account's id, label, email, sign-in state, mode, app registration (`KOneDrive's own` or `your own`), and folder with its `Folder.State` |
| `account add --mode <read-only\|read-write> [--client-id <id> [--tenant <tenant>]]` | — | `Accounts.SignIn` in that mode, required, with the user's own app registration when given; waits for its `SignInFinished`, six minutes at most. Ctrl-C and the limit call `CancelSignIn`: on `true` it says "cancelled" or "timed out", on `false` it waits for the outcome, so it never says "cancelled" for an account that is then added. A daemon that leaves the bus ends the wait |
| `account rename <account> <label>` | — | `Account.SetLabel` |
| `account remove <account> [--yes]` | — | `UploadQueue.UnsentCount`, and with any unsent change asks first; then `Accounts.Remove`, and says what was deleted and what was kept |
| `account mode [read-only\|read-write] [--force]` | chosen | shows the mode, or `Account.SetMode`: read-write opens the browser and waits, six minutes at most, until `Mode` is `read-write` or `LastError` says why not |
| `account app-registration [--client-id <id> [--tenant <tenant>] \| --konedrive]` | chosen | shows the app registration, or `Account.SetAppRegistration`: opens the browser and waits, six minutes at most, until `ClientId` and `Tenant` are the new ones or `LastError` says why not |
| `settings on-metered [pause\|sync]`, `settings on-battery [sync\|power-saver\|pause]` | — | shows or changes the hold's settings |
| `login`, `logout` | chosen | `Account.BeginSignIn` and waits; `Account.SignOut`. With no account at all `login` is refused and names `account add` |
| `status` | chosen, or all | the sign-in state, the mode, an `Overall:` line in words by its reason, and an account's own app registration; every account under its label when several and none is named |
| `sync register <path>` | chosen | `Folder.Register` |
| `sync forget [--yes]` | chosen | `UploadQueue.UnsentCount`, and with any unsent change asks first; then `Folder.Unregister` |
| `sync status` | chosen, or all | the folder, its `Overall:` line, its state and counts, live changes, the mode, what waits each way, the pause or the hold, the space on disk, pins, conflicts, the last start-up check (`Local scan:`), and OneDrive's wait with the first file refused |
| `sync refresh`, `sync skipped`, `sync activity [--limit N]`, `sync transfers`, `sync conflicts`, `sync dismiss <kept path>`, `sync free-up-space` | chosen | the `Folder`, `Transfers`, `Conflicts` and `ActivityLog` members of the same name |
| `sync upload-queue [--all]`, `sync not-uploaded [--all]`, `sync ignore [list\|add\|remove]` | chosen | `UploadQueue` and `SetIgnorePatterns` |
| `sync pause [--for <duration>]`, `sync resume`, `sync anyway [--all]` | chosen; `--all` — | `Pause`, `Resume`, `SyncAnyway`; `--all` for every account that holds back by itself and is not paused by the user |
| `sync thumbnails [on\|off]`, `sync free-space [GiB]` | chosen | shows or changes `Thumbnails` and `FreeSpaceReserve` |
| `sync hydrate`, `dehydrate`, `state` `<path>`; `sync pin`, `unpin`, `free`, `menu` `<paths…>`; `sync open <path> [--print]` | by path | `Files`; `sync open` prints the address and, without `--print`, opens it, only an `https` one |
| `dev add-account <label>`, `dev export-access-token --out <file> [--read-write]` | —; chosen | a development build's only (§2.11); the token is written to a `0600` file atomically, never through a symbolic link |

A browser is opened only when stdout is a terminal and `KONEDRIVE_NO_BROWSER` is not set; the URL
is printed in any case. A command that asks a question (`sync forget`, `account remove`) fails when
its input is not a terminal, unless given `--yes`.

When the daemon refuses, the command says what that means for the user's file and what to do,
chosen by the error name (`text/refusals.rs`). For `sync pin`, `unpin`, `free` and `open` the
sentences are the catalogue's (§2.12), the ones Dolphin shows. When a path command is refused, the
command reads every account's folder to say where the path is or is not. It resolves only the
directory a path is in, never its last component, so a symbolic link given as a folder reaches the
daemon as a link and is refused.

## 4. The window

The window is the program `konedrive` (`crates/konedrive-window`), drawn with Slint in its Fluent
style; it needs no Qt and no KDE library, and runs under Wayland and X11. Its colours follow the
desktop's light or dark scheme and its accent colour. Its sidebar, which folds into a drawer when
the window is narrow, is headed by an **account switcher**,
below which are three pages about the OneDrive chosen there and, after a separator, Settings,
which is the whole app's. With no account at all the window is one page, "Add your OneDrive", with
"Sign In…".

| Page | Shows |
|---|---|
| **Status** | in its header "Sync Now", "Pause" (2, 8 or 24 hours, or until resumed) or "Resume", and "Open Folder". The state: the headline and the line under it by `Overall`, the mode ("Read-only", or "Read-only for now" while the folder of a read-write account is not writable), the trouble, the last start-up check, "Sign In Again" or "Sync Anyway" when they apply, and one line of what Issues lists, which opens it. The space: one bar as long as the OneDrive's storage (`QuotaTotal`), bright for what is on this device (`LocalBytes`), pale for the rest of what is used in OneDrive (`QuotaUsed`), with "N items always kept (size)" (`PinnedCount`, `PinnedBytes`); "Free Up Space…", and "Unpin All…" while anything is pinned. Two cards, "Downloading" and "Uploading": the title with the speed beside it, the files moving with what is done, what is left with its size and time ("0 files left" too), and a chart of the last two minutes that takes most of the card; under Downloading the thumbnails being downloaded, under Uploading what waits and why. The transfer pool once below them. Then "Files moving now", folded into one line of how many download and upload ("Nothing moving" with none), folded again whenever the window starts; opened, "Downloading now" and "Uploading now", each a card as tall with no file as with many: three rows with progress bars for the first files seen, as long as they move, and "and N more" under them; with none, "Nothing downloading now" or "Nothing uploading now". Folded or opened, what is below stays where it is as files start and end. **History**, folded until opened: the events the daemon keeps, newest first, with a search by name or folder. With no folder yet, the head says so, with "Choose Folder…"; a folder that stopped has only why, with "Try Again" and "Use Another Folder…" (below) |
| **Issues** | one list in three sections, with a count badge while anything needs the user: **Can't Upload**, `NotUploadedSummary()` by what can be done about it, a reason one action fixes as one line with its button, and the files of a reason when it is opened (`NotUploadedFiles(reason, 20)`); **Kept Both Versions**, each conflict copy with "Show Both" and "Dismiss"; **Can't Be Shown in the Folder**, `Skipped()` and why, in the words `sync skipped` uses. The last two show their first 200 rows and count the rest |
| **OneDrive Settings** | the name with "Rename…"; the Microsoft account's name and email; the app registration, with "Change…" (below); **Two-way sync** (below); the folder with "Use Another Folder…"; "Previews without downloading" (§8) and the free space to keep for pinned files, changed after "Edit", which turns into "Save"; the ignore list ("Never uploaded"); "Sign Out"; "Disconnect This OneDrive…". With no folder yet, only the account's part, "Sign Out" and "Disconnect This OneDrive…" |
| **Settings** | "Start at login", "Show download and upload progress", "Show in Places", "Show a tray icon for each account", "Check for new versions once a day"; for every account, "Pause on metered connections" and "On battery"; "Quit KOneDrive" |

Nothing on a page turns with the mouse wheel, so that scrolling a page changes no setting: a
number's box takes input only after "Edit", and a choice's combo box takes the wheel only once it
has the focus.

**The switcher** shows the chosen account and opens a menu of every account, each with its state's
icon (§5), then "Add Another OneDrive…" and "Add OneDrive with Own Application…". When another account than the chosen one is in `warning`, a sign on
the switcher says so. The choice is remembered (`CurrentAccount=<id>` in `konedriverc`). With more
than one account each page's title names the account.

**The state is the daemon's.** An account's state, its icon and what needs attention come from
`Folder.Overall` (`AccountStatus`): the reason chooses the words — a fixed line, `Trouble` for
`stopped`, the wait's time left for `throttled`, or the attention text with its count. Nothing is
worked out from the other properties, and `Folder.LastError` is not read. The window says by itself
only "The KOneDrive service is not running". The status line reads, for example, "Up to date ·
checked 20 s ago", "· live" while `LiveChanges` is `connected`, "Listing your OneDrive: N items so
far", "Downloading 3 files", "Paused until 14:00", or the trouble, refreshed while it ages.

**The version line.** The foot of the sidebar names the window's version on every page: "Version
0.1.1-dev.57" (`docs/releasing.md`), selectable, to copy; the commit is not in it (`konedrive
--version` and `konedrivectl --version` say it). Below it "KOneDrive on GitHub" links to the
releases (`github.com/kartas39/konedrive/releases`); while a newer release is out the same link
says "New version available: 0.2.2". When the daemon on the bus runs another build — its `Version`
or `Commit` differs — a last line names its version and says to restart it. `konedrivectl
--version` says the build and the daemon's, not the newer release.

**The newer release** is the window's own check (`ReleaseCheck`; the daemon takes no part). It
asks only while "Check for new versions once a day" is on in Settings, as it is unless turned off
(`CheckForNewVersions` in `konedriverc`'s `[General]` group); turned off, the ask under way is
dropped and no newer release is said, and turned on again it asks at once. At start and then once
a day it asks GitHub for the latest release (`api.github.com/repos/kartas39/konedrive/releases/latest`)
and compares its tag with the window's build (`BuildVersion`: a build `X.Y.Z-dev.N` or `X.Y.Z-dev`
comes before the release `X.Y.Z` and after the one before). An ask that gets no answer says nothing
and is asked again an hour later. The first time a release is newer, the `newerRelease`
notification says so once and opens the release's page; the release notified is kept as
`NotifiedRelease` in the same group. Nothing is downloaded or installed.

**After an update** the packages replace the window's program file and restart the daemon, not
the window. So when the daemon comes back as another build and the window's own program file is no
longer the one it started from, the window starts the installed program in its place, in the same
process (`SelfRestart`): hidden in the tray if it was hidden, on the same account if it was shown.
A window built by hand and run against an installed daemon stays, with the version line.

**Sign In…**, and "Add Another OneDrive…" in the switcher's menu, ask first how the OneDrive
syncs, in a dialog, `ModeChoiceDialog`: "Read-only" or "Two-way sync", each with a line that says
what it means, neither chosen, and a note that Two-way sync on OneDrive Settings changes it later.
Its "Sign In…" is off until one is chosen, and is `Accounts.SignIn` in that mode; "Cancel" starts
nothing. The window then waits for `SignInFinished` with that number ([accounts.md](accounts.md)
§8.2), with the link to copy and "Cancel". While an add waits, both show its page instead of the
dialog. `signed-in` chooses the new account,
shows its Status and opens the dialog that picks its folder. A cancel shows nothing, and with an
account already there leads back to its Status; `already-added` names the account it is, a failure
says the daemon's reason, with "Sign In…" to try again, and a daemon that leaves the bus ends the
adding with a message that says so.

**An own app registration** ([accounts.md](accounts.md) §8.1) is entered in one dialog,
`AppRegistrationDialog`: the Application (client) ID and the Directory (tenant) ID, checked as they
are typed by the daemon's rules (`app_registration::check`). "Add OneDrive
with Own Application…" in the switcher's menu, and "Sign In with Own Application…" under "Sign
In…", open it for an add; its "Next" asks how the OneDrive syncs as "Add Another OneDrive…" does,
whose "Sign In…" signs in with the registration typed, and the wait says
what to do if Microsoft shows an error instead of its sign-in. While an add waits, "Add OneDrive
with Own Application…" shows that add's page instead of the dialog. What was typed stays while the
window runs. "Change…" on OneDrive Settings opens it for the account, with what the account has, or
with what its last change asked for until a change goes through; an empty client ID goes back to
konedrive's own. The change is `Account.SetAppRegistration`: its sign-in opens as Sign In's does,
the line under the registration says it waits, with the link to copy and "Cancel", and the line
shows the new registration once `ClientId` and `Tenant` change; otherwise the page's error says why.
A sign-out gives the change up. One sign-in of an account at a time: "Change…" is off while another
is asked for or waits for its browser, and Two-way sync with its buttons while a change is asked
for or waits.

**The folder** is picked in a dialog, "Choose an Empty Folder for OneDrive", which nothing fills in:
after a sign-in, by "Choose Folder…" on Status, and by "Use Another Folder…" of a folder that
stopped. The window checks the folder picked first (`FolderChoice`): one that is another account's
folder or inside one, has anything in it, or is not there, is not registered; Status says why, and
the dialog opens again with that as its title. With no FileChooser portal, one that fails, or one
that does not answer in 5 s that it is there, the window's own dialog takes the folder's path
typed, with the same checks. A dialog asked for that never shows has no limit, as the user's
choice has none: "Type the Path Instead", on the card under it, opens the window's own. The daemon refuses a folder that is not empty too
(`NotEmpty`). A folder that passes is registered (`Folder.Register`), in the mode the account was
added in; two-way sync is switched on or off in OneDrive Settings. A dialog closed with no folder leaves "Choose
Folder…" on Status, and OneDrive Settings, where the account can be disconnected. For a folder that
stopped (`Overall` is `stopped`) Status says why (`Trouble`), with "Try Again" (`Refresh`), and how
many changes made there are not uploaded (`UploadQueue.UnsentCount`): they stay in the old folder
as plain files. The folder picked by "Use Another Folder…" is registered once the old one is
forgotten (`Unregister`). An error a call left on Status goes once a folder is registered or
forgotten.

**Use Another Folder…** and **Disconnect This OneDrive…** read `UploadQueue.UnsentCount` first and,
with any, say that those changes stay only on this computer. Both say that the files downloaded so
far and the user's own stay in the folder as plain files. Use Another Folder… then shows Status,
with "Choose Folder…".

**Two-way sync** is the access mode, and shows `Account.Mode`. Turned on, it says that the browser
opens for a sign-in allowing KOneDrive to change files; then `SetMode("read-write", false)`, whose
URL opens as Sign In's does, and while that sign-in waits the switch says so. Turned off while
changes are unsent, the switch to read-only waits for them, and the page says how many are still to
send, with "Switch Now" (`force`) and "Keep Two-Way Sync" ([writes.md](writes.md) §2).

**Places.** Each account's folder has an entry in the file manager's places and in file dialogs,
`OneDrive — <label>`, with one account too, written into both files there are on every desktop:
KDE's `user-places.xbel` (Dolphin, KDE's file dialogs) and GTK's `gtk-3.0/bookmarks` (Nautilus,
Nemo, Thunar, the GTK file dialogs). In KDE's the entry is found again by a tag of its own
(`konedrive-account=<id>`), not by its URL; GTK's file has no tags, so there a line named
`OneDrive — …` is matched to its account by the folder's URL, and a line the user renamed is no
longer KOneDrive's. Renaming the account renames the entry, a new folder moves it, and forgetting
the folder or removing the account removes it; the user's own entries stay as they are. "Show in
Places" is one switch for every account.

**One instance.** The first start owns the bus name `org.konedrive.konedrive` and serves
`org.freedesktop.Application` at `/org/konedrive/konedrive` (the name and path the Qt window had, so
a Qt window still running from before an update and this one never run together); a second launch
calls `Activate` on it, which shows the running window, and exits. It starts at login, hidden in the
tray, through an XDG autostart entry that "Start at login" writes or removes; the entry is the
truth, so removing it in System Settings turns the switch off. With a system tray, closing the
window hides it; without one, closing quits.

## 5. The tray icon

Each account has one of five states, decided by the daemon (`Folder.Overall`). With several
accounts and "Show a tray icon for each account" on, as it is unless turned off, each account has
its own icon. Otherwise there is one icon, which shows the worst state across the accounts in this
order (`app_status::rank`): it compares states the daemon gave, across accounts, which no single
account's object knows.

The icons are StatusNotifierItems (`tray_icons`, through ksni), each with an id of its own,
`konedrive-<account id>` for an account's and `konedrive` for the one icon, so that the panel
keeps each one's choice to be shown or hidden. Each is the Fluent icon of its state, drawn by the
window in its colour, the same on every desktop; it does not follow the panel's icon theme.

| State | Icon | `Overall` |
|---|---|---|
| needs attention | `cloud_error`, red | `warning` |
| signed out | `cloud_off`, grey | `offline`, and the service not running |
| paused | `cloud`, grey | `paused` |
| syncing | `cloud_sync`, blue | `syncing` |
| synced | `cloud_checkmark`, blue | `ok` |

- **Tooltip.** With one account, its status line and what needs attention. With several, one line
  per account in account order, "Personal — Up to date · checked 20 s ago"; an account's own icon
  has its label as the title.
- **Menu.** "Open OneDrive Folder" (with several accounts on one icon, an "Open Folder" submenu),
  "Open KOneDrive", "Sync Now", "Pause Syncing" (2, 8 or 24 hours, or until resumed), "Resume
  Syncing" while an account is paused by the user, "Sync Anyway" while an account holds back by
  itself and is not paused by the user, and "Quit". On the one icon each entry acts on every
  account it applies to; on an account's own icon, on that account only.
- **Click.** Shows the window, or hides it when it is the active one; on the account that needs
  attention when exactly one does, or on the icon's own account.

An account added or removed gains or loses its icon at once. The setting is the window's,
`TrayIconPerAccount` in `konedriverc`'s `[General]` group; the daemon knows nothing of it.

## 6. Notifications

Notifications are sent by the **window's process**, not the daemon, to the desktop's notification
server (`org.freedesktop.Notifications`, `desktop_notifications`), as "KOneDrive" with the
`desktop-entry` hint `org.konedrive.KOneDrive`, so that the desktop's settings turn them on or off
for the app as a whole; there is no switch per event. What is told is decided by `notifier`
(`newerRelease` by `release_check`):

| Event | When |
|---|---|
| `signedOut` | the account went from signed in to signed out by itself, and still is two seconds later; not after a sign-out asked for in the window |
| `diskFull` | a download failed for want of disk space (the detail `not enough disk space`) |
| `downloadFailed` | a download failed |
| `updateFailed` | an `update-failed` event |
| `uploadFailed` | a change cannot be uploaded (`upload-failed`): the reason in words, with "Show in Folder"; and once when `QuotaFull` turns true, "OneDrive is full" |
| `conflict` | a conflict copy: "Both are kept: your version as …", with "Show in Folder" |
| `notRemovedHere` | a directory could not be removed here because it holds in OneDrive what the folder cannot show (F299) |
| `nameTaken` | a name could not be used here because OneDrive holds it with an item the folder cannot show (F304): that item's reason, and to rename it in OneDrive |
| `throttled` | a program was refused a file during OneDrive's `Retry-After`: once per wait, naming the first file and the time left |
| `newerRelease` | a newer release is out on GitHub, once per release (§4, the version line); not an account's, so it names none and is never summed up |

The first notification of an event is sent at once; more of the same event within 10 s are sent as
one summary. A notification is chosen by the event's kind, never by its wording, except that a full
disk is the exact detail `not enough disk space`. Each account's events notify on their own; with
more than one account a notification's title names the account. Clicking it opens the window on that
account where the event is dealt with (`WindowSection`): `uploadFailed`, `conflict`,
`notRemovedHere` and `nameTaken` open their section of Issues, `downloadFailed` and `updateFailed` open Status with
History unfolded, `newerRelease` opens the release's page in the browser, the others Status. With the app quit nothing notifies, and what happened meanwhile
is never announced later; the window's lists still show it.

## 7. Download and upload progress in Plasma

The window watches `Transfers.Downloads` (`transfer_jobs`). A transfer still running 2 s after it
first appears is reported to Plasma as a job (`plasma_job_view`): through `org.kde.JobViewServerV2`
on `org.kde.kuiserver`, the D-Bus API KJobWidgets speaks for Dolphin's own copy progress; where
nothing serves it, outside Plasma, nothing is shown. It is titled "Downloading from OneDrive", with
the file name, bytes done of total, and speed. At most 5 jobs are visible at once per account; the
rest are summed into one, "and N more files". A job whose transfer leaves `Downloads` is held for
1.5 s: a `failed` or `update-failed` event naming the same path fails it with the reason, and
otherwise it finishes as a success. A daemon that leaves the bus ends every job with an error.
**Uploads** are reported the same way from `Uploads`, "Uploading to OneDrive", and an
`upload-failed` event fails its job. With several accounts a job's title names the account. "Show
download and upload progress" in Settings is on by default.

## 8. Thumbnails

Dolphin draws a preview by reading the file, and reading a file that is not on disk fetches it:
scrolling past a folder of photos would download them. konedrive writes OneDrive's own thumbnails
into the cache KIO reads (`desktop/thumbs.rs`).

**What KIO does** (`docs/kio-behavior.md`): a thumbnail is found by the MD5 of the file's
percent-encoded `file://` URI in `~/.cache/thumbnails/{normal,large,x-large,xx-large}` (128, 256,
512, 1024 px). A cached PNG tagged with `Thumb::URI` and a `Thumb::MTime` equal to the file's time
is drawn without opening the file.

**The filler**, a task of the folder's sync ([sync.md](sync.md) §9):

- its candidates are the files the folder shows that OneDrive has, whose MIME type is one a
  thumbnail is made for, and that have no thumbnail recorded for the content OneDrive has now at
  the path they are at (`ItemReader::list_thumbnail_candidates`, the store's `thumbnail_marks`).
  The types are images and videos (`image/*`, `video/*`); PDF and PostScript (`application/pdf`,
  `application/postscript`); OpenDocument (`application/vnd.oasis.opendocument.*`) and Office Open
  XML (`application/vnd.openxmlformats-officedocument.*`); the older Word, Excel and PowerPoint
  (`application/msword`, `application/vnd.ms-excel`, `application/vnd.ms-powerpoint`); EPUB
  (`application/epub+zip`). Graph draws a thumbnail of a document too (measured on 2026-10-16 for
  a PDF, a DOCX and an ODT). Plain text is left out: a folder of code would ask for thousands;
- for each it asks Graph for one thumbnail, `c512x512`, and writes it as a PNG to `x-large`,
  `large` and `normal`, scaled down and never up, tagged with the file's URI and the content's time;
  a `406` is asked once more at Graph's named size `large`;
- every answer that settles whether the item has a usable thumbnail is recorded — a thumbnail
  written, none to be had (`404`), a refusal, a body that will not decode or is over the decode
  limits (4096 × 4096 px, 64 MiB) — and the item is not asked again until its content or its path
  changes. Only a passing trouble (no answer, `401`, `408`, `429`, a 5xx) is tried again at the
  next drain. A thumbnail that cannot be written into the cache (a full disk, a directory that
  cannot be written) records nothing and ends the drain: no further request starts in it, what
  was started ends, and the next drain asks again;
- the cache is looked at in the first drain after the folder's sync starts and in the one the
  ten-minute timer starts: a thumbnail written of which the cache lacks a size (`normal`, `large`
  or `x-large`) has its mark forgotten (`ItemReader::list_thumbnail_marks`,
  `ItemStore::forget_thumbnail_marks`), and the same drain makes it again. Three `stat`s per such
  thumbnail every ten minutes; not after every cycle, which come often while files change;
- it runs after every cycle, when thumbnails are turned on again, and every ten minutes by a timer
  that no cycle starts over, draining 200 candidates at a time until each has been looked at once;
- a thumbnail is a request to the Graph API, not a download, and takes no slot of the transfer pool.
  At most two run at once, and none starts before the folder's first listing ended, during a
  listing, while Microsoft does not answer the account's requests ([writes.md](writes.md) §6.4),
  during a `Retry-After`, while a file is being opened, or while anything waits for a slot of the
  pool (`desktop/thumbs/request_start.rs`).

`xx-large` is not filled: it would be a second request per file at about four times the bytes.
Where Dolphin asks for that size, KIO makes its own thumbnail, which reads the file.

**The setting.** Thumbnails are fetched per account, on by default (`Folder.Thumbnails`,
`SetThumbnails`, `sync thumbnails`, "Download thumbnails"). Off, the filler asks for nothing, and
Dolphin, with its previews on, reads in full every file it previews; the thumbnails in the cache
stay. The filler also asks for nothing while the account is paused or holds back by itself.

**What still reads a file.** For a name with no extension, or an ambiguous one, KIO reads the first
bytes to learn the type (K1). Those bytes are a range read, not a download: the file is downloaded
whole only once more than `[transfers] download_after` of it was read ([mount.md](mount.md) §5). A
preview of any other kind of file, and the `xx-large` zoom, read the file. Turning previews off for
the folder avoids those reads.

## 9. Baloo

KDE's file indexer reads every file's content, and reading a file that is not on disk fetches it:
left alone, Baloo would download the whole drive. So a OneDrive folder is excluded from Baloo
(`desktop/baloo.rs`):

- the exclusion is added with `balooctl6 config add excludeFolders` at registration and at every
  bring-up of a folder not recorded as excluded, and removed with `config rm` on Forget and on the
  account's removal;
- before adding, the daemon checks whether the folder, or a directory above it, is excluded already,
  by reading Baloo's own settings file (`baloofilerc`, `[General]`, `exclude folders`):
  `balooctl6 config list excludeFolders` was observed printing an empty list while the file held
  exclusions;
- whether this daemon added the exclusion is recorded in `config.toml` (`baloo_excluded` in the
  account's `[accounts.root]`), and a Forget removes only an exclusion recorded so, never one the
  user had set. An exclusion added but not recorded before the daemon stopped is found at the next
  bring-up and taken for the user's own;
- every call of `balooctl6` runs under a 10 s timeout and is killed when it expires.

The cost: no desktop search inside the folder (W14).

## 10. KDE's directory notifications

A program that lists a directory follows it with a watch of its own, and that watch ends when the
mount under it goes. So when a folder is mounted again, and when a stopping daemon or the tidy step
has taken its mount off, the daemon tells KDE's programs to list it again with
`org.kde.KDirNotify.FilesAdded` on the session bus (`desktop/dirnotify.rs`); a program that does
not show the directory ignores it. What tells a watcher of a change inside a mounted folder is the
mount's own inotify bridge ([mount.md](mount.md) §9).

## 11. Dolphin plugins

Two plugins in `dolphin/`, both running inside Dolphin, where a crash takes the file manager down
and any `open()` reads what is shown. Both are tested never to open a file in the folder
(`dolphin/tests/noopentest.cpp`, which drives every code path under an inotify watch), and the
tests run under a poisoned allocator.

### 11.1 Emblems

The overlay plugin gives each file and folder an emblem from attributes it reads by name with
`lstat` and `lgetxattr`, never opening anything (`dolphin/src/filestate.cpp`). Inside a mounted
folder the mount answers those attributes from the item's row ([mount.md](mount.md) §4). The upload
mark `user.konedrive.sync` is read first, and decides alone when it is there:

| `user.konedrive.sync` | Emblem |
|---|---|
| `pending`, `uploading` | White circular arrows in a solid blue circle |
| `blocked` | White × in a solid red circle |
| absent | by the state and the pin, below |

Otherwise `user.konedrive.state` and the pin decide:

| State | Pinned | Emblem |
|---|---|---|
| `online-only` | no | Blue cloud |
| `online-only` | yes (its download is queued) | White circular arrows in a solid blue circle |
| `hydrating` | either | White circular arrows in a solid blue circle |
| `hydrated` | no | Green check in an outlined circle |
| `hydrated` | yes | White check in a solid green circle |
| outside a folder, or a state the plugin does not know | — | none |

A folder's two attributes say what is below it, at any depth, so that a folder that is not kept
on this device shows it too. The mount answers them (`mount/item_lookup.rs`,
`decide_directory_state` and `decide_directory_sync_mark`):

- `user.konedrive.sync`: `blocked` when the folder or an item below it is blocked; else the
  folder's own `uploading` or `pending`; else `pending` while an item below it is unsent;
- `user.konedrive.state`: `hydrating` while a file below it is being downloaded; else
  `online-only` while a file below it is not on disk; else `hydrated`. An empty folder, with no
  file of OneDrive below it, keeps nothing on this device: `online-only`, but `hydrated` where a
  pin holds for it, which keeps whatever comes. None for a folder OneDrive does not have yet;
- `user.konedrive.pin`: `1` where a pin holds for the folder and everything below it, `partial`
  where a pin holds for it and an item below it is excepted from the pin
  ([pinning.md](pinning.md) §2.2).

A folder's emblem answers two things of the folder itself: whether everything below it is on
disk — a check — or not — a cloud —, and whether a pin holds for it — the green fill: whole, or
half where something below is excepted from the pin. A folder that a whole pin holds for and that
has a file below not on disk is being filled by the pin's downloads: the arrows.

| A folder's state | Pin | Emblem |
|---|---|---|
| `hydrating` | any | White circular arrows in a solid blue circle |
| `online-only` | none | Blue cloud |
| `online-only` | `partial` | Blue cloud, its left half filled green |
| `online-only` | `1` (its downloads are queued) | White circular arrows in a solid blue circle |
| `hydrated` | none | Green check in an outlined circle |
| `hydrated` | `partial` | Check in a circle filled green on its left half |
| `hydrated` | `1` | White check in a solid green circle |
| none | none | none |
| none | `partial`, `1` | the check of `hydrated` |

What a folder's attributes are answered from is read without a walk of what it holds: how many
files, how many online-only files and how many unsent items are below each directory is kept on
the directory's row of the store by triggers (`item_store/counts_below.rs`), an exception below it
is found from the few exceptions up (`ItemReader::has_exception_below`), a download below it is the mount's
count (`mount/directories_with_downloads.rs`), and a blocked item below it the plan's last answers
(`PublishedPlan::is_blocked_below`). The folder of an account itself has no emblem: Dolphin asks
the plugin about an item by its parent, which is in no folder.

All seven emblems are SVGs bundled into the overlay plugin.

"Pinned" is `user.konedrive.pin` on the item itself, read fresh at every call: the mount answers
it on every item a pin holds for, and not on an item excepted from a directory's pin
([pinning.md](pinning.md) §2.2), so nothing above or below the item is read. A file is inside a folder when a directory above it carries
`user.konedrive.root`; ancestors are resolved with `lstat` and `readlink` per component, so a
symbolic link out of the folder does not count as inside. The root answer is cached per directory
while an inotify watch on that directory stays in place, for the 256 most recently shown
directories. `IN_ATTRIB` on a watched directory reports a change of a child's attributes, which the
mount's announcements make ([mount.md](mount.md) §9), so the emblems update live; a folder's is
announced when what is below it turns: a count to or from 0, the first download below it begun or
the last ended, an item below it blocked or no longer, a pin or an exception set or taken off below
it. Emblems need no
call to the daemon. With the daemon stopped the folder is the backing directory, whose downloaded
copies carry the marks the mount's steps leave on them ([mount.md](mount.md) §3.5): they show as
downloaded, and the user's own files show none.

### 11.2 The context menu

The action plugin adds a section "OneDrive" with **Always Keep on This Device** (checkable),
**Free Up Space** and **Open in OneDrive** ([pinning.md](pinning.md) §4, §6).

**What is offered is the daemon's answer.** For a selection with something in a sync folder — by
the marks alone: the nearest directory at or above a path carries `user.konedrive.root` — the
plugin makes one `Files.Menu(paths)` call and sets the entries from the answer, value by value. A
right click anywhere else makes no call.

**The plugin never blocks Dolphin.** Dolphin asks for the entries synchronously, so the plugin hands
over the section at once in a waiting state — shown, disabled, unchecked — and sends the call
asynchronously. When the answer comes, each entry is set from it. An error, no daemon, or no answer
within two seconds hides the section. The call carries no auto-start, so building a menu never
starts the daemon. An answer that comes after its menu is gone is dropped.

| Answer | Entry |
|---|---|
| `always-keep`: `off`, `on` | "Always Keep on This Device", unchecked or checked |
| `free-up`: `enabled` | "Free Up Space" |
| `free-up`: `disabled` | disabled, with the catalogue's tooltip for `free-up-why` (§2.12) |
| `open-online`: `enabled`, `disabled` | "Open in OneDrive"; disabled with "Not in OneDrive yet." |
| `hidden`, or a value the plugin does not know | hidden |

**What an entry does.** Checking "Always Keep" calls `Pin`, unchecking it `Unpin`, and "Free Up
Space" `FreeUp`, each with the answer's `paths`, not with the selection. Each is one asynchronous
call on `Files` with no reply timeout, since downloads can take minutes; a click starts a daemon
that stopped after the menu was built. A path already waiting in an earlier call is never sent
again, and at most 1000 calls wait at once. "Open in OneDrive" calls `WebUrl` with the answer's
`open-online-path` and opens the address with `QDesktopServices::openUrl`, only an `https` one.
Refusals are told by their error name, in the catalogue's words. The actions can be switched off
in Dolphin's context-menu settings.

## 12. Known limits

In the limitations log: Dolphin still reads some files itself (K1); "Move to Trash" needs KDE
Frameworks 6.21 to delete without a download (K34); there is no desktop search inside the folder
(W14); "Open in OneDrive" opens under whichever personal account the browser is signed in to
(F295); with the daemon stopped the folder shows only what is on disk (F296). Others, in plain
words: notifications need the app running (§6); there are no emblems in search results or Recent
Files, which do not use `file://` URLs; and the Plasma side — how the tray, the popups and the job
tracker render — is not covered by the tests, which run offscreen on private buses.
