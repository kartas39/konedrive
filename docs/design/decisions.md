# Design decisions

The choices that shape KOneDrive: what was decided, why, and what it costs. Each entry links to
where the mechanism is described, and names the pull request (#N) that made it where one does.
Code comments cite the entries by number, so the numbers stay.

## The big decisions

These choices are hard to reverse, and the rest of the log follows from them.

- Each account's folder is a FUSE mount over the folder itself, served by `konedrived` as the user
  ([1.1](#11-each-folder-is-a-fuse-mount-over-the-folder-itself)).
- One daemon per user serves every account ([1.2](#12-one-daemon-serves-every-account)).
- Rust for the daemon, the command line and the window; C++ only for the Dolphin plugins
  ([1.5](#15-rust-for-the-daemon-the-cli-and-the-window-c-for-the-dolphin-plugins)).
- Write access is chosen per account, as it is added
  ([1.6](#16-write-access-is-chosen-per-account)).
- The kernel's node id is the local item id ([2.1](#21-the-kernels-node-id-is-the-local-item-id)).
- Every change of a folder runs on one thread, under the folder's tree lock
  ([2.3](#23-every-change-of-a-folder-runs-on-one-thread)).
- The store's row is the truth, and the differences are derived
  ([3.1](#31-the-store-row-is-the-truth)).
- The plan is a pure function of the rows, and every step is guarded by the versions it was
  planned from ([3.3](#33-the-sync-plan-is-a-pure-function-of-the-rows),
  [3.4](#34-every-step-is-conditional)).
- A record is written before the disk changes and before a request leaves
  ([2.4](#24-a-change-of-a-name-is-recorded-before-the-disk-changes),
  [3.5](#35-a-request-is-recorded-before-it-leaves)).
- The start-up check does not guess what a person did
  ([2.10](#210-the-start-up-check-does-not-guess)).
- A store of another version is rebuilt from OneDrive and the disk; only an additive change
  migrates in place ([3.10](#310-a-store-of-another-version-is-rebuilt-not-migrated)).
- Every write to OneDrive is guarded ([4.3](#43-every-write-is-guarded)).
- A conflict keeps both copies, named after the computer
  ([4.6](#46-changed-on-both-sides-keep-both)).
- KOneDrive ships its own client ID, and an account may bring its own
  ([5.2](#52-konedrive-ships-its-own-client-id)).
- The daemon owns the tokens, and refresh tokens live only in the Secret Service
  ([5.3](#53-the-daemon-owns-the-tokens)).
- A read-only account asks for `Files.Read` only
  ([5.4](#54-a-read-only-account-asks-for-filesread)).
- An account is its drive ([5.7](#57-an-account-is-its-drive)).
- The parts are tested without a mount, a mounted folder only in a VM, and OneDrive itself only on
  a test account ([7.1](#71-every-part-is-tested-without-a-mount) to
  [7.4](#74-writes-to-onedrive-only-on-a-test-account)).

## 1. Architecture

### 1.1 Each folder is a FUSE mount over the folder itself

- **Decision.** Each account's folder is a FUSE mount (`nosuid`, `nodev`, no `allow_other`) that
  `konedrived` serves as the user, through `fusermount3`. Below the mount, the backing directory
  holds the downloaded copies and the files made here. There is no privileged helper, system
  service or kernel module ([mount.md](mount.md) §2, §3; #260).
- **Why.** A file not on disk has nothing on disk, so no program can read it as zeros. Every name,
  read and change reaches the daemon as a kernel request, so nothing is inferred after the fact.
  Nothing runs with privilege, and with no daemon the folder still shows the downloaded files.
- **Trade-off.** Every read and write passes through the daemon, slowest for many small files
  (passthrough would need `CAP_SYS_ADMIN`). Only the user reaches the folder, not root (F301). A
  move in or out is a copy and a removal (F124). Links and special files are refused (F300).

The fanotify design this replaced was measured in `docs/kernel-behavior-7.2/`, which git keeps at
commit `b60144a0^`.

### 1.2 One daemon serves every account

- **Decision.** One `konedrived` per user serves all the user's accounts, each with its own
  sign-in, folder, mount, store and D-Bus objects ([accounts.md](accounts.md) §3; #6).
- **Why.** The clients talk to one name on the bus, and one user service is started, stopped and
  upgraded. The settings every account shares have one owner.
- **Trade-off.** A daemon that dies takes every account's folder down until the tidy step or the
  next start (F296).

### 1.3 Per-file calls go to one interface, routed by path

- **Decision.** The calls on files and chosen paths are on the daemon-wide `org.konedrive.Files`,
  which finds each path's account by its folder ([accounts.md](accounts.md) §3.3; #6).
- **Why.** Dolphin and `konedrivectl` know a path, not an account, and a selection may span two
  accounts' folders.
- **Trade-off.** One path in no account's folder refuses a whole `Pin`, `Unpin` or `FreeUp` call.

### 1.4 No alias for a single-account D-Bus object

- **Decision.** `/org/konedrive/Daemon` is not served. Every client uses `/org/konedrive/Accounts`
  and the per-account objects.
- **Why.** The clients are installed at the daemon's version. An alias would need a "first
  account" that changes when that account is removed, and tests of its own, for no client.
- **Trade-off.** None.

### 1.5 Rust for the daemon, the CLI and the window; C++ for the Dolphin plugins

- **Decision.** The daemon, `konedrivectl` and the window are Rust, the window drawn with Slint
  (#338, issue #330). The Dolphin plugins are C++ against KIO.
- **Why.** Memory safety matters most in the daemon, which parses network input and answers the
  kernel. The window shares the daemon's D-Bus proxies and sentences, and needs no KDE library, so
  it runs on any desktop. Dolphin is C++.
- **Trade-off.** Two toolchains. The plugins' sentences are generated from `konedrive-text`, and a
  test keeps them in step. The tray and notifications no longer follow KDE's settings (§6.1).

### 1.6 Write access is chosen per account

- **Decision.** The user chooses read-only or read-write as an account is added, with neither
  chosen for them. Only a read-write account's folder takes and uploads changes
  ([writes.md](writes.md) §2; #212, #341).
- **Why.** A read-only client cannot damage the copy in OneDrive, since Microsoft refuses its writes
  (§5.4). Asking at the adding spares a second sign-in to whoever wants two-way sync.
- **Trade-off.** A read-only folder refuses every change a program makes (`EROFS`).

### 1.7 A folder an older konedrive kept is not taken over

- **Decision.** No mount goes over a folder that holds an older konedrive's placeholders or its
  holding directory. The folder does not start, and says to remove the account and add it again
  (`mount/backing_directory/legacy_placeholders.rs`; #260, #269).
- **Why.** A placeholder would be taken for a downloaded copy or a user's file, and its emptiness
  could be uploaded. A conversion would run once per folder and lose data when wrong.
- **Trade-off.** The folder is set up anew: listed again in full, its pins and activity log gone.

## 2. The mount

### 2.1 The kernel's node id is the local item id

- **Decision.** The node id the kernel holds is the item's local item id; the root is item 1, and
  the generation is always 0, since ids are never reused. No table of nodes is kept
  ([sync.md](sync.md) §2; #260).
- **Why.** A node means the same item through renames, listings and restarts, and nothing kept per
  node can disagree with the row. The kernel's `forget` needs nothing.
- **Trade-off.** A request for a node whose row is gone gets `ESTALE`, unless it has an open
  handle. An item has one place, so hard links are refused (F300).

### 2.2 The folder shows the local version, with three exceptions

- **Decision.** Every name, place and attribute is read from the item's local version in the
  store. The exceptions: the sync state, derived from the row; the blocks, the backing file's; and
  the size and times of a file open for writing, the backing file's ([sync.md](sync.md) §3; #260).
- **Why.** One source cannot disagree with itself, and the blocks are what the disk holds. The
  kernel asks for the size before each append: answered the old size, an appending program was
  measured to keep one line of 60, and the short file was uploaded.
- **Trade-off.** A `getattr` of a file open for writing reads the backing file. The kernel's
  writeback cache stays off, so a daemon's death cannot lose writes that returned.

### 2.3 Every change of a folder runs on one thread

- **Decision.** Programs' changes, steps towards the folder, landings and free-ups run one at a
  time on the mount's write-operation thread, under the folder's tree lock. Reads, lookups and
  byte writes stay on the mount's own threads ([mount.md](mount.md) §2; #260).
- **Why.** No two renames interleave, no step runs beside a program's change, and a program hears
  of its change only once the row says so. The listing takes no tree lock ([sync.md](sync.md) §5).
- **Trade-off.** One slow job, such as a landing that syncs a large file, holds every other change
  of that folder behind it.

### 2.4 A change of a name is recorded before the disk changes

- **Decision.** A make, rename or removal is written to the store first, then the disk, then the
  row, which settles the record. A row that cannot be written is undone on disk. Content goes the
  other way: a writer's open marks the row changed, then bytes go to disk ([mount.md](mount.md) §3;
  #260).
- **Why.** A daemon that dies between disk and row leaves the record, and the start-up check
  finishes or undoes exactly that change. A row never says clean while the disk may hold new bytes.
- **Trade-off.** One more store transaction per change of a name. An undo that fails takes the
  mount down.

### 2.5 A file not on disk is read as ranges, then downloaded whole

- **Decision.** An open is answered at once. A read fetches the range asked for; past
  `[transfers] download_after` (1 MiB by default) the file is downloaded whole, and the reads follow
  the download ([mount.md](mount.md) §5; #260).
- **Why.** A program that reads the start of a file costs a range, not the file. One that reads it
  through gets one checked download, kept on disk. A patched `fuser` lets a waiting read be
  interrupted (`vendor/fuser/README.konedrive.md`).
- **Trade-off.** A range is not checked against the content's version (F297). Every read before the
  threshold is a request to OneDrive. The repository keeps a patched copy of `fuser`.

### 2.6 A read never mixes two contents

- **Decision.** A handle remembers the content it was opened as, and reads only that content. When
  OneDrive has another content, the read fails `ESTALE`, and the next open reads the new one
  ([mount.md](mount.md) §5; #260).
- **Why.** Half of one version and half of another is a corrupt file with no error to say so.
- **Trade-off.** A program reading a file while it changes in OneDrive must open it again. Through
  ranges alone, a new content is seen only once a download or a listing told it (F297).

### 2.7 A download lands only checked and synced

- **Decision.** A download is written into a nameless file, checked against size and
  `quickXorHash`, synced, linked under the row's name, and only then does the row say "on disk",
  if the row still matches ([mount.md](mount.md) §5; #260).
- **Why.** A row never says "on disk" for what the disk does not hold for good. A death before the
  link leaves no name; after it, a whole copy the start-up check recognises.
- **Trade-off.** Two syncs per download. A file without a hash lands unchecked (F34). A download
  resumes within a run, but not across a daemon's stop.

### 2.8 A downloaded copy that OneDrive changed is dropped, not replaced

- **Decision.** When OneDrive has new content for a clean local copy, the copy goes; a pinned file
  is then downloaded again ([sync.md](sync.md) §6; #260).
- **Why.** The folder never shows old bytes as new content, and no second copy needs room. A
  program that holds the old copy open goes on reading it through its handle.
- **Trade-off.** An unpinned file is read from OneDrive again after it changed there.

### 2.9 Freeing up removes only a clean copy, and the row says so first

- **Decision.** A copy is freed only if it is synced, not open for writing, not busy with a step
  or a download, and not pinned. The row says "not on disk" first, then the copy goes
  ([mount.md](mount.md) §6; [pinning.md](pinning.md) §4.1; #260).
- **Why.** A copy changed here is the only one there is. With the row first, a death in between
  leaves a whole copy that the start-up check reads as landed.
- **Trade-off.** "Free up space" leaves every changed, open or busy file, and says so.

### 2.10 The start-up check does not guess

- **Decision.** Before the mount goes on, the backing directory is compared with the rows, place by
  place. A file missing from its place shows again as not on disk, and nothing is removed or moved
  in OneDrive. A file found elsewhere is a new file ([mount.md](mount.md) §7; #260).
- **Why.** A copy, a restored backup or a power loss looks like a move or removal by hand. A wrong
  guess would remove or move the file in OneDrive and on every device.
- **Trade-off.** A move or removal made on disk while the daemon is stopped is not sent, and an edit
  that keeps size and time is not seen (F298). Every start walks the whole backing directory.

### 2.11 With no daemon, the folder is a plain directory without write bits

- **Decision.** The unit's tidy step (`konedrived --tidy`) takes a dead mount off and the write
  bits off everything in the folder. The next mount gives them back, and so does a Forget
  ([mount.md](mount.md) §8; #260).
- **Why.** A dead mount fails every path. A program's writes into an unserved folder could be found
  only by the start-up check, which sees no moves or removals (§2.10).
- **Trade-off.** A stopped daemon leaves the downloaded files read-only and the others missing
  (F296). Removing the package leaves a registered folder so (R3).

### 2.12 What a step changed is told through the mount

- **Decision.** A change made by a step or a landing is announced by the inotify bridge: its thread
  touches the name through the mount, and the mount answers from the rows ([mount.md](mount.md) §9;
  #260).
- **Why.** The kernel tells inotify only of calls on the mount, and file managers watch with
  inotify. A row the daemon writes raises nothing.
- **Trade-off.** Every announcement costs requests through the mount, in order, on one thread.

### 2.13 A file's mode is its kind and one executable bit

- **Decision.** A file shows `0644`, or `0755` with its executable bit; a directory `0755`; a
  read-only folder no write bit. `chmod` keeps only the owner's executable bit, in the store
  (`mount/item_attributes.rs`; #269).
- **Why.** OneDrive keeps no Unix permissions, and the mount is its owner's alone, so no other bit
  would protect anything.
- **Trade-off.** The bit stays on this computer (F303).

### 2.14 No trash inside the folder

- **Decision.** The mount refuses to make a file manager's trash: a name beginning `.Trash` at the
  top of the folder (`UploadRules::is_trash`; #260).
- **Why.** A trash inside the folder would be uploaded, and a trashed file would stay in OneDrive
  under another name. With none, KIO offers to remove the file instead.
- **Trade-off.** Before KDE Frameworks 6.21, "Move to Trash" downloads the file into the home trash
  (K34).

## 3. The store and the sync

### 3.1 The store row is the truth

- **Decision.** The store (`fuse.sqlite`) has one row per item: its local id, its binding to a
  OneDrive item, its local and OneDrive versions, and what both last agreed on. What is unsent, the
  sync state and the path are derived, never stored ([sync.md](sync.md) §2; #260).
- **Why.** What the folder shows is written in one place, and no queue of changes can lose a row or
  disagree with the folder. An item has one identity from the start. The schema holds the rules.
- **Trade-off.** The store is the only record of a file not on disk, and of an unsent change that
  left nothing on disk (§3.9).

### 3.2 The local id follows the file; the binding follows OneDrive's item

- **Decision.** A binding moves between items only by three store operations: a save by rename
  takes the binding; a file changed here that OneDrive changed or removed gives it up; a new item
  on each side that are the same are merged ([sync.md](sync.md) §4; #260).
- **Why.** An editor's save by rename is one item in OneDrive with new content: its id, history
  and sharing links stay.
- **Trade-off.** A file made where one was removed, before the removal is sent, is sent as a change
  of the removed one.

### 3.3 The sync plan is a pure function of the rows

- **Decision.** `make_sync_plan` takes a bounded set of rows and a few facts as values, and answers
  the steps that can run and why every other item waits. No disk, network, clock or store is in it
  ([sync.md](sync.md) §6; #260).
- **Why.** Every case is a test with nothing around it, and a convergence test plans and applies
  random rows. Nothing is kept between two plans that could go stale.
- **Trade-off.** A plan is made again after every round of steps. A missing item makes the plan
  answer "waits", and the caller widens the set and asks again.

### 3.4 Every step is conditional

- **Decision.** A step carries the versions it was planned from. Its commit, in one transaction,
  writes only if those are still the row's; otherwise it changes nothing and the next plan decides.
  This holds for steps both ways, landings and free-ups ([sync.md](sync.md) §7; #260).
- **Why.** A step runs for minutes while programs and the listing change the rows. Writing over that
  would undo a user's change or OneDrive's.
- **Trade-off.** Work is thrown away when the row changed. What OneDrive confirmed is still written;
  what a program did since is sent again.

### 3.5 A request is recorded before it leaves

- **Decision.** Every request that changes OneDrive is written to the store before it leaves, and
  removed when its outcome is known. A standing record keeps its item and the directory it went
  into busy, across a restart too, until reading the item settles it ([sync.md](sync.md) §7; #260).
- **Why.** An answer lost to a dropped connection or a killed daemon is never invisible to the plan:
  the step finds its own request's effect, instead of sending it twice.
- **Trade-off.** One transaction before every request, and one read per record left standing.

### 3.6 A refusal decides nothing; OneDrive judges names

- **Decision.** A refused step writes nothing. A taken name (`409`) or a changed item (`412`) asks
  for a listing. Where OneDrive says a name is taken that the plan's cautious rule allowed, the step
  memory keeps it, and the next plan treats the two as one name ([sync.md](sync.md) §6, §7; #260).
- **Why.** OneDrive compares names by a rule it does not publish. A wrong guess costs one refused
  request, never a loop or a loss.
- **Trade-off.** One listing per such refusal. Two cases decide from the step's memory instead: an
  upload session's empty file (F172), and the step's own request whose answer was lost.

### 3.7 The listing writes OneDrive versions only

- **Decision.** The delta listing writes only the rows' OneDrive versions, with no tree lock. A
  page fetched before a step's confirmation is taken only if it agrees with it; otherwise the item
  is read again. A full listing sweeps what it did not see, and the delta link is written once
  nothing is left to read again ([sync.md](sync.md) §5; #260).
- **Why.** An outdated page would undo an upload, and dropping it would lose the change made just
  after. Page by page, a first listing fills the folder as it goes and resumes after a stop.
- **Trade-off.** One `GET` per outdated entry.

### 3.8 Check the account at every listing

- **Decision.** Each listing compares the drive the token reaches with the folder's, from the store
  or `config.toml`. A mismatch fails the listing ([accounts.md](accounts.md) §6; #6).
- **Why.** A sign-in check alone misses a sign-out and a different sign-in between two listings.
  The drive in `config.toml` covers a store made anew.
- **Trade-off.** One `GET /me/drive` per listing.

### 3.9 A lost store is rebuilt from OneDrive and the disk

- **Decision.** With no store, a full listing makes the OneDrive versions again, and the start-up
  check makes the local ones. A file marked with a OneDrive item id is bound to it, and is clean
  where its marks, size and time match. An unmarked file is new ([mount.md](mount.md) §7; #260).
- **Why.** The downloaded copies carry their ids, so losing the store costs one listing and no
  download.
- **Trade-off.** Lost with the store: the pins, the executable bits, the activity log, the
  conflicts, open upload sessions, and unsent changes that left nothing on disk (D36).

### 3.10 A store of another version is rebuilt, not migrated

- **Decision.** A store one version old is migrated in place when the change only adds or rebuilds
  an index. Any other version, or a file that is no store, is rebuilt as a lost one, after telling
  what the rebuild loses (`konedrive-tree/src/schema/old_store.rs`; #260, #269).
- **Why.** The store can be made again from OneDrive and the disk. A migration for every layout
  would run once and lose data when wrong. An additive change is no reason to lose the pins.
- **Trade-off.** An upgrade across several layouts, or a downgrade, costs a full listing and what a
  lost store costs (D36).

### 3.11 The whole drive is listed

- **Decision.** The daemon lists the drive from its root (#1).
- **Why.** Graph's delta for a personal drive works only from the root.
- **Trade-off.** Parts of the drive the user never opens are listed all the same.

### 3.12 What cannot be a local file is not shown, and is listed

- **Decision.** Names over 255 bytes, the Personal Vault, shared items, OneNote notebooks, names
  with the `.konedrive-` prefix and other items the folder cannot show are left out, and listed
  with their reason ([sync.md](sync.md) §5).
- **Why.** Each cannot exist as a local file or is not of this drive. A renamed copy would mislead,
  and a skip nobody can see looks like data loss.
- **Trade-off.** Those items are not available here (P7), and a directory holding one cannot be
  removed here (F299).

### 3.13 A download's address comes from the item's metadata

- **Decision.** A download asks Graph for the item's metadata afresh and streams from its
  `@microsoft.graph.downloadUrl`. Range reads reuse an address for 30 minutes, until it fails
  (`content_source/graph_source.rs`).
- **Why.** One request gives size, cTag, hash and address, and replaces an expired address. A small
  read should not cost a request for an address.
- **Trade-off.** None.

### 3.14 A stream is written where it starts, or not at all

- **Decision.** Every content source reports where its stream starts, and a download or range
  refuses a stream that starts elsewhere than asked.
- **Why.** A server may answer a `Range` request with `200` and the whole body, which would put the
  file's start in its middle.
- **Trade-off.** None.

## 4. Uploads

These describe a read-write folder ([writes.md](writes.md)). Where Windows' OneDrive client has an
answer a user already knows, it is followed.

### 4.1 Nothing of a file is sent until its last writer closes it

- **Decision.** A file open for writing is not planned at all. Content changed in the last two
  seconds is not sent yet ([sync.md](sync.md) §6; #260).
- **Why.** At the last close all the bytes are in the backing file, mapped writes too, and a
  program that saves in several writes is not sent half-way.
- **Trade-off.** A file kept open for writing for hours is not uploaded for hours.

### 4.2 Small files go up in an upload session too

- **Decision.** Every non-empty file is uploaded through an upload session, in fragments of up to
  10 MiB. Only an empty file uses a plain `PUT`.
- **Why.** The session supports `If-Match`, `conflictBehavior` and the file's time, and it survives
  a stop: the upload resumes where OneDrive says it got.
- **Trade-off.** Two requests per small file. The session is not told the size, so a full drive
  shows only when a fragment is refused (F39). An unfinished session holds its name with an empty
  file (F172).

### 4.3 Every write is guarded

- **Decision.** `If-Match` on every change of an item OneDrive has, `conflictBehavior=fail` on
  everything new. Only a directory's removal is sent without a guard (§4.4; #7).
- **Why.** Two writers then cannot overwrite each other, and with the request records (§3.5) every
  step is safe to retry. OneDrive refuses a session's last fragment if the item changed meanwhile.
- **Trade-off.** A refused guard costs a listing before the plan decides (§3.6).

### 4.4 A directory's removal is one unguarded request, sent only when all of it was removed here

- **Decision.** A directory removed here with everything in it is one `DELETE`, with no
  `If-Match`. It is sent only while the rows say all OneDrive has below it was shown and removed
  here, and no listing or unsettled request concerns it: checked when planned, before it is sent and
  at its commit. `404` is success ([writes.md](writes.md) §4; #10).
- **Why.** Windows does the same, and one request removes a tree of thousands of files. What the
  folder never showed is never removed with it.
- **Trade-off.** A directory holding what the folder cannot show cannot be removed here (F299).

### 4.5 A removal is sent like any change, with no trash and no confirmation

- **Decision.** A file or tree removed in the folder is removed in OneDrive, into its recycle bin,
  however many files it holds.
- **Why.** OneDrive's recycle bin is the safety net on every device. A trash here would be
  uploaded, and a confirmation would depend on a window being open.
- **Trade-off.** A mistaken removal is undone from OneDrive's recycle bin, on the web (F302).

### 4.6 Changed on both sides: keep both

- **Decision.** OneDrive's version keeps the name. This computer's content is renamed to
  `<name>-<computer>.<ext>`, uploaded as a new file, and listed as a conflict. Removed on one side
  and changed on the other, the change wins ([writes.md](writes.md), "Conflicts"; #7).
- **Why.** It is what Windows does, and neither side's work is lost. The name says where the copy
  came from.
- **Trade-off.** Copies pile up until the user merges them. A move here can be undone by one in
  OneDrive: OneDrive's place stands.

### 4.7 Names OneDrive refuses are listed, not changed

- **Decision.** An item whose name OneDrive cannot hold (`" * : < > ? \ |`, a space at either end,
  not UTF-8, a reserved name) is not sent and not renamed. It waits under Issues' "Can't Upload"
  with the reason.
- **Why.** Windows does the same. A changed name would differ between here and OneDrive for good.
- **Trade-off.** A `:` or `?` is common in Linux names, and each such file waits until renamed by
  hand.

### 4.8 A switch to read-only sends what is unsent first

- **Decision.** With nothing unsent, the switch is made at once. Otherwise it waits, and the folder
  goes on sending until nothing is unsent. Forced, it is made at once, and what is unsent is kept
  here until the folder is read-write again ([writes.md](writes.md) §2; #260).
- **Why.** A switch must not lose a change, nor leave it unsent without the user knowing.
- **Trade-off.** An account may stay read-write as long as something cannot be sent;
  `Account.LastError` says it waits.

## 5. Account and security

### 5.1 Sign-in in the system browser, with PKCE and a loopback redirect

- **Decision.** OAuth authorization code with PKCE, in the system browser, with a single-use
  loopback listener.
- **Why.** Microsoft recommends it for desktop apps (RFC 8252). The password stays in the browser,
  with the user's Microsoft session, and there is no embedded web view to trust.
- **Trade-off.** The consent screen calls the app unverified.

### 5.2 KOneDrive ships its own client ID

- **Decision.** KOneDrive signs in with its own Entra app registration (`DEFAULT_CLIENT_ID`). An
  account may be added with its own registration instead, kept in its `config.toml` entry
  ([accounts.md](accounts.md) §8.1; #329).
- **Why.** A public client's id is no secret. Registering an app would be a step with no security
  purpose. Some organizations allow only approved apps, so a registration per account lets such an
  account sit beside the others.
- **Trade-off.** Every install shares one app's rate limits and "unverified" consent screen. A
  change of registration needs a new sign-in. A daemon of 0.2.4 or before drops an account's own.

### 5.3 The daemon owns the tokens

- **Decision.** The daemon keeps each account's refresh token in the Secret Service, with no
  plaintext fallback, and the access token in memory only. The window never sees a token.
- **Why.** The daemon needs the token while the window is closed, and one owner of a secret is
  easier to reason about. A plaintext fallback would put the most valuable secret on disk.
- **Trade-off.** No Secret Service, no sign-in. A locked one prompts, and other account changes wait
  meanwhile (A31).

### 5.4 A read-only account asks for `Files.Read`

- **Decision.** A read-only account asks for `Files.Read User.Read offline_access`, at sign-in and
  every refresh. A read-write account asks for `Files.ReadWrite` instead ([accounts.md](accounts.md)
  §10; #1, #341).
- **Why.** Microsoft refuses any write made with a `Files.Read` token, so the server enforces
  read-only. A token that can write anyway, from consent Microsoft keeps, is used to read only
  (F66).
- **Trade-off.** Switching to read-write needs a sign-in of its own.

### 5.5 The mode is the user's choice, and the token decides it

- **Decision.** Each account's mode is in `config.toml`, chosen as it is added (§1.6).
  `Account.Mode` is read-write only while the last token was granted `Files.ReadWrite` for the
  account's own drive; otherwise the folder sends nothing. The switch signs in again, pinned to the
  account ([writes.md](writes.md) §2; #212, #341).
- **Why.** Microsoft, not the client, then decides whether a write can happen. The pinned sign-in
  asks for the password with the email filled in, so a stray click cannot make another account
  writable.
- **Trade-off.** Once read-write, only the user's own switch stands between the folder and
  OneDrive. An account that loses its grant runs read-only until it signs in again.

### 5.6 An access-token export for tests, in development builds only

- **Decision.** `TokenExport.ReadOnly()` and `konedrivectl dev export-access-token` hand out a
  read-only access token, never the refresh token, to a `0600` file. A read-write one is only for
  a read-write account whose drive is in `write_test_drive_ids` (#82).
- **Why.** A test run needs Graph without its own sign-in, and the refresh token never leaves the
  Secret Service. Only the `dev-tools` feature builds it: the released package has neither the
  interface nor `konedrivectl dev`, and its build checks so ([packaging.md](packaging.md) §2.2).
- **Trade-off.** On a development install, any process of the user can get an hour of read access:
  no more than opening the folder's files gives.

### 5.7 An account is its drive

- **Decision.** An account's identity is its Graph drive id, recorded once. A sign-in that reaches
  another drive, or a drive another account has, is refused, in one fail-closed check under the
  configuration's lock ([accounts.md](accounts.md) §6; #6).
- **Why.** An account's folder and store belong to one drive. Two accounts of one drive would
  download everything twice.
- **Trade-off.** A sign-in is refused when the drive cannot be checked. Another Microsoft account is
  a new account.

### 5.8 A folder belongs to one account, and remembers which

- **Decision.** Two accounts' folders never nest (`Overlaps`). A folder carries its account's
  drive in `user.konedrive.drive`, and a non-empty folder with another drive is refused
  (`NotEmpty`; #6).
- **Why.** A folder inside another's would be inside its mount. Without the mark, another account
  could take over a forgotten folder and list its drive over the first account's files.
- **Trade-off.** A folder that carries no drive can be taken by any account.

### 5.9 Account ids are random; labels are for people

- **Decision.** An account is known by 12 random hexadecimal characters, which name its D-Bus
  object and directories. People see and type a label, which can change and names nothing on disk
  (#6).
- **Why.** D-Bus paths and file names need something valid in both and stable across renames. An
  email is neither.
- **Trade-off.** `--account` refuses a name that fits two accounts, as a label equal to another
  account's email does.

### 5.10 `config.toml` has one owner

- **Decision.** Every change goes through `ConfigStore`, which re-reads, changes and writes the
  file atomically under one lock, and never overwrites a file it cannot read. A version-1 file is
  copied to `config.toml.v1` and rewritten ([accounts.md](accounts.md) §4; #6).
- **Why.** With several accounts every change touches one file, and two writers could save over
  each other.
- **Trade-off.** The only way back to version 1 is copying `config.toml.v1` by hand.

### 5.11 Each account's token is a Secret Service item of its own kind

- **Decision.** An account's refresh token has `kind=account-refresh-token` and `account=<id>`,
  not version 1's `kind=refresh-token` with an `account` added (#6).
- **Why.** A Secret Service search returns every item that has the attributes asked for, so a search
  for the version-1 item would find every account's too.
- **Trade-off.** Until an account's version-1 item has moved, both kinds are looked for and removed
  at sign-out.

### 5.12 Removing an account keeps the user's files

- **Decision.** Removing an account forgets its folder as a Forget does, signs it out, and removes
  its token, cached profile, store and directory. It is not refused for unsent changes: the caller
  warns first ([accounts.md](accounts.md) §8; #6).
- **Why.** Nothing KOneDrive does removes a user's file on this computer.
- **Trade-off.** The folder keeps only the downloaded files and what was made here. An unsent change
  is lost with the store.

### 5.13 Personal and work or school accounts through one authority

- **Decision.** On KOneDrive's own registration an account signs in at `common`, which takes
  personal and organization accounts. An account's own registration signs in at its tenant
  ([accounts.md](accounts.md) §8.1; #318, #329).
- **Why.** Microsoft's page finds the account's directory, so adding a work account is like adding
  a personal one. A registration made for one organization is refused at `common`.
- **Trade-off.** An organization may admit KOneDrive only after its administrator approves it.
  "Open in OneDrive" opens under the browser's personal account (F295).

## 6. The desktop

### 6.1 Notifications come from the app

- **Decision.** The window app, which runs in the tray from login, sends notifications to
  `org.freedesktop.Notifications`. The daemon sends none (#338).
- **Why.** The app belongs to the desktop session, and every desktop serves that interface.
- **Trade-off.** With the app quit, nothing notifies, and missed events are never announced. The
  desktop switches KOneDrive's notifications on or off as a whole, with no switch per event.

### 6.2 Events have kinds; the app never parses wording

- **Decision.** Every activity event has a kind, a conflict is carried as a conflict, and refusals
  are D-Bus error names ([desktop.md](desktop.md) §2).
- **Why.** A heuristic on the daemon's wording breaks at any rewording.
- **Trade-off.** One exception: a full disk is recognised by the detail "not enough disk space".

### 6.3 The window has four pages, and Issues is always one

- **Decision.** Status, Issues, OneDrive Settings and Settings, in a sidebar. Issues is always
  there, with a count badge while anything needs the user ([desktop.md](desktop.md) §4; #298).
- **Why.** A page that comes and goes is hard to find and moves the others. A badge says the same.
- **Trade-off.** None.

### 6.4 An account switcher heads the sidebar

- **Decision.** The window shows one account at a time, chosen at the top of the sidebar. Settings
  stays one page for the whole app. With one account the switcher is still there, and it warns when
  another account needs attention.
- **Why.** The pages stay where they are. KDE's multi-account apps, such as NeoChat and Tokodon, do
  the same.
- **Trade-off.** Two accounts cannot be seen side by side; the tray is the overview.

### 6.5 The tray shows each account, or the worst one

- **Decision.** One tray icon shows the worst state across accounts, with a tooltip line per
  account. A setting, on by default, gives each account its own icon instead. Notifications and
  progress name the account once there are several; every Places entry names it (#244).
- **Why.** One icon cannot show several states, and trouble must not hide behind a healthy account.
- **Trade-off.** In the tooltip, an account that needs attention shows why instead of when it was
  last checked.

### 6.6 The command line names the account, and a path decides it

- **Decision.** `konedrivectl` takes `--account`, else `KONEDRIVE_ACCOUNT`, else the only account.
  With several and none named, a command stops with exit status 2 and lists them. Path commands
  take the account from the path ([desktop.md](desktop.md) §3; #6).
- **Why.** Guessing would act on the wrong account sooner or later; a refusal costs one retry. An
  account is added only by signing in, so `login` adds none.
- **Trade-off.** An email names an account only once it has signed in. Commands that act on no
  chosen account ignore `KONEDRIVE_ACCOUNT`.

### 6.7 Thumbnails from OneDrive, up to 512 px

- **Decision.** The daemon writes OneDrive's thumbnails into the freedesktop cache at `normal`,
  `large` and `x-large`, from one `c512x512` request per file ([desktop.md](desktop.md) §8).
- **Why.** Dolphin draws a cached thumbnail without opening the file, so previews cost no download.
  A 1024 px request would be four times the bytes for maximum zoom alone.
- **Trade-off.** At maximum zoom KIO reads the file to make its own. Type detection of files with no
  telling extension still reads them (K1).

### 6.8 Baloo is kept out of the folder

- **Decision.** A folder is excluded from Baloo. Whether it is excluded already is read from
  `baloofilerc` directly. The daemon records whether it added the exclusion, and a Forget removes
  only that one ([desktop.md](desktop.md) §9).
- **Why.** Baloo reads every file, which would download the whole drive. `balooctl6 config list`
  was seen to print an empty list while exclusions existed, so relying on it would re-add, and
  later remove, the user's own exclusions.
- **Trade-off.** No desktop search inside the folder, and the daemon follows `baloofilerc`'s
  present format (W14).

### 6.9 Download and upload progress as a Plasma job

- **Decision.** A transfer still running after 2 s shows as a job in Plasma's notifications
  (`org.kde.JobViewServerV2`), at most 5 per account and direction, plus one for the rest.
  Outside Plasma nothing serves it, and nothing is shown ([desktop.md](desktop.md) §7).
- **Why.** Dolphin shows its own copy progress so, and short transfers would only flicker.
- **Trade-off.** The daemon's order of "gone" and "failed" is not fixed, so a job waits 1.5 s before
  it is called a success.

### 6.10 Dolphin: a menu action starts the daemon; the plugins never open a file

- **Decision.** An action starts a stopped daemon; asking what the menu offers does not. Emblems
  come from `lgetxattr`, never an open. At most 1000 calls wait at once ([desktop.md](desktop.md)
  §11; #214).
- **Why.** A click on "Always Keep on This Device" expects a download. An open inside Dolphin would
  download whatever is shown. The cap bounds Dolphin's memory against a daemon that never answers.
- **Trade-off.** With the daemon stopped the entries are not shown. A selection of over 1000 paths
  takes several clicks.

### 6.11 Pinning: unchecking only unpins; "Free up space" works on any folder

- **Decision.** Unchecking "Always Keep on This Device" calls `Unpin`, never `FreeUp`: downloaded
  files stay, and downloads only the pin asked for stop. Under a pinned folder it adds an exception
  (`account_folder/pins.rs`). "Free Up Space" is offered for any folder ([pinning.md](pinning.md);
  #4, #270, #335).
- **Why.** It matches Windows, and keeps the two actions apart: one manages the pin, the other
  frees space.
- **Trade-off.** Unpinning frees no space: the user frees it with a second action.

## 7. Testing

### 7.1 Every part is tested without a mount

- **Decision.** The mount's parts, the steps and the plan's task are tested over one fixture: a
  store, a backing directory under no mount, and a fake OneDrive behind wiremock
  (`mount/item_fixture.rs`; [sync.md](sync.md) §10; #260).
- **Why.** A part that owns its state and decides by a pure function is tested alone, in
  milliseconds, on any machine.
- **Trade-off.** What only the kernel decides, such as what it caches, shows only in the VM suite
  (§7.3).

### 7.2 The plan is tested for convergence, and the steps against races

- **Decision.** A convergence test changes rows at random on both sides, plans and applies until no
  step is left, and checks that both sides match and nothing was lost. The steps run against
  writes, listings and deaths in orders made from a seed ([sync.md](sync.md) §10; #260).
- **Why.** Ordering bugs between disk, row and request show only in many orders, and a seed makes a
  failure repeatable.
- **Trade-off.** These tests run longer than the rest of the workspace.

### 7.3 A mounted folder is tested only in a VM

- **Decision.** Everything that needs a mount runs in a virtme-ng VM on the host's kernel
  (`tests/fuse-probe/run.sh`), on ext4, against the fake OneDrive, as an ordinary user (#260).
- **Why.** A stalled or crashing mount stays in the VM, and the host's session and files are never
  touched. No step needs `sudo`.
- **Trade-off.** One filesystem is covered. The suite runs once per finished piece that touches the
  mount or the sync.

### 7.4 Writes to OneDrive only on a test account

- **Decision.** Uploads meet OneDrive itself only in `tests/write-account/`, on a test account whose
  drive is in `write_test_drive_ids` and looks like a test account. A proxy admits a write only in
  the run's own folder, within fixed caps ([writes.md](writes.md) §8; #7).
- **Why.** Some of what uploads rely on is the service's behaviour, which no fake can say. A guard
  at the wire sees every request, so a bug in a check cannot write elsewhere. The drive's look
  refuses a real account listed by mistake.
- **Trade-off.** It runs by hand, with exported tokens.
