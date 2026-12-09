# Upload stress tool

`stress_uploads.py` drives a running daemon through `konedrivectl` and the filesystem. It creates,
edits, moves and deletes real files in a read-write account's folder. After every scenario it
checks that:

- the upload queue drained cleanly;
- nothing of the run is stuck locally;
- the item counts agree after a refresh;
- every file OneDrive holds matches the disk: the same paths, sizes and
  [QuickXorHash](../../crates/konedrive-graph/src/quickxor.rs).

The last check reads Microsoft Graph directly, with GET requests only (`graph_check.py`). Matching
counts alone would not catch a file that went up with the wrong content or under the wrong name.
`quickxor.py` is the hash in Python; it checks itself against Rust's known-answer vectors on
import.

**Run it only against a separate test account, never your own.** It deletes real files and
folders, and every deletion reaches OneDrive at once.

## The test-account guard

Before it changes anything, the tool reads the daemon's `config.toml` (`account_guard.py`) and
finds the account `--account` names. It refuses to start unless that account's drive is listed in
`write_test_drive_ids` ([developing.md](../../docs/developing.md#exporting-an-access-token)). The
list is empty until you add the test account's drive by hand. The test harness
`konedrive-write-test` checks the same list.

That an account is read-write proves nothing: any account can be switched to read-write by its
user. So the tool asks for the mode only after the list. It then names the account to
`konedrivectl` by its id, so that every command of the run goes to the account it checked.

## Running it

```
konedrivectl --account <test-account> account mode read-write   # once, before the first run
python3 tests/stress/stress_uploads.py --account <test-account>
```

It needs Python 3.11 or newer and nothing else. It needs a development install
(`scripts/dev-install.sh`): its checks against OneDrive take a token from `konedrivectl dev
export-access-token`.

- `--account` is required: there is no "the only account there is", as `konedrivectl` has. Name
  the account by its id or its label. An email works only if it is the one `config.toml` keeps
  for the account. The run refuses before it touches anything unless the drive is listed and the
  account is read-write.
- `--daemon-config <path>` is the `config.toml` to read. By default it is the daemon's own,
  `$XDG_CONFIG_HOME/konedrive/config.toml` (`~/.config/konedrive/config.toml`).
- The run works only inside `<folder>/konedrive-stress-<time>-<pid>/`, where `<time>` is
  `YYYYMMDDTHHMMSS`. Scenarios that move things out of the folder use one temporary directory
  outside it.
- By default the run leaves everything it made in place, locally and in OneDrive, so that you can
  inspect it: the run folder, the outside directory and the report. The outside directory still
  holds scenario 5a's file, which is moved out mid-upload and never moved back.
- `--cleanup` removes the outside directory at the end, and scenario 6 deletes the run folder,
  which goes to OneDrive's recycle bin like any other delete. The soak phase then makes
  `<run folder>/Soak/` again, and nothing deletes it: delete the run folder by hand, or run with
  `--soak-minutes 0`. The report always stays, in two copies: `tests/stress/reports/` (or
  `--report`) and `<folder>/konedrive-stress-reports/`, which syncs to OneDrive.
- Other flags: `--files-per-folder` (50 by default, so 200 files in 4 folders), `--large-file-mb`
  (30), `--big-file-mb` (60, the files of scenarios 5, 5a and 5b), `--pin-files`, `--pin-timeout`,
  `--upload-queue-timeout`, `--refresh-timeout`, `--running-timeout`, `--report <path>`,
  `--soak-minutes`, `--seed`, `--soak-max-mb`, `--soak-max-files` and `--konedrivectl`. `--help`
  lists them all.
- Exit status: 0 if every scenario and the soak phase passed; 1 if anything failed, including a
  scenario that broke off with an error; 2 if the command line was wrong. On a normal exit, the
  last line printed is the report's path.

## Scenarios

1. Create many files (200 by default) in 4 folders, and one large file (30 MiB by default).
2. Edits: append, overwrite, truncate to 0, and save by rename (write a temporary file, then
   rename it over the original).
3. Renames, moves between folders, and a folder nested into another.
4. A file and a folder moved out of the folder and back in; they are checked to keep their
   content while outside. A new folder built outside and moved in whole.
5. A large file (60 MiB by default) moved to another folder while it uploads, and a second one
   edited while it uploads. The tool writes each, then polls `sync upload-queue` until its row is
   `running` before it touches it again. Once the queue drains, OneDrive must hold exactly one
   copy, at the new path, with the latest content. The old path must not show up as "extra in
   OneDrive".
5a. A large file moved out of the folder entirely while it uploads. It must be absent from the
    live OneDrive listing, whether deleted or in the recycle bin. Nothing may be stuck, and the
    file outside must keep the QuickXorHash it had before the move. It stays outside.
5b. A large file deleted (`rm`) while it uploads. It must be absent from OneDrive afterwards,
    with nothing stuck.
5c. About 30 small files, half of them renamed and a quarter deleted at once, before any starts
    to upload. OneDrive must match the disk: renamed files only under their new names, deleted
    files absent.
5d. A file written, then overwritten five more times in a row while it is still queued. OneDrive
    must end up with the last content.
5e. A folder of many small files (`--pin-files`, 2000 by default) created and uploaded, freed up
    with `sync free`, then pinned with `sync pin`. The report gives the time until every file is
    downloaded (read from `st_blocks`, which opens no file). It also gives the largest transfer
    pool `sync transfers` showed, and the number of `429` and `503` bursts: the daemon's
    `transfer pool throttled` lines in the user journal during the scenario. `--pin-timeout`
    (1800 s by default) bounds the wait. Then come the same checks as for every scenario.
6. Deletes: some single files, then a whole folder. With `--cleanup`, the whole run folder too.

## Soak mode

After the fixed scenarios, the tool runs a random mix of small operations for `--soak-minutes`
(15 by default, so a full run takes at least that long). The operations are create (small files,
and some of 1–5 MiB), edit, append, truncate, rename, move between subfolders, move out and back
in, delete, mkdir, and rmdir of a whole subfolder. They run inside a `Soak/` subfolder of the run
folder.

- `--seed` seeds the choice. Without it the seed is random, and the report prints it, so that a
  failing run can be replayed exactly.
- The tool keeps its own record of what it made, so it only touches what is still there.
- It does not wait or check between operations. Every 30 seconds or so it samples the upload
  queue with one `sync upload-queue` call, for the report's timeline.
- At the end it waits for the queue to drain and runs the full checks once: the item counts, and
  the Graph comparison of paths, sizes and hashes. The disk is the truth for what OneDrive should
  hold.
- `--soak-max-mb` (500 by default) and `--soak-max-files` (1500) are soft caps on what the soak
  phase has on disk now. Once one is reached, the tool picks creates less often; when deletes
  bring the total down, creates come back.

## The report

A Markdown file in `tests/stress/reports/` (ignored by git), or where `--report` points. It holds:

- every scenario's result and duration;
- for every failure: each problem in plain words, and the `sync upload-queue`,
  `sync not-uploaded` and `sync status` output at that moment, with any `failed`, `update-failed`
  or `upload-failed` activity;
- for the soak phase: its seed, the count of each kind of operation, the sampled upload queue
  timeline, and its final check with any problems;
- at the end, `journalctl --user -u konedrived --since <run start> -p warning` for the whole run.

So whoever debugs a failure has it all in one file. After the final checks, the tool also writes
the report into the account's folder, in `konedrive-stress-reports/` directly under `<folder>`.
That directory is shared by every run and never cleaned up, so the reports stay in OneDrive. It is
written after every check of the run and lies outside the run folder, so no comparison sees it.
The run prints both paths at the end.
