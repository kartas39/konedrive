# Releasing

## How a release happens

`main` is the one working branch: every pull request goes into it and is squashed into one
commit. A release is a tag on `main`, pushed by hand, in three steps:

1. `version` in `[workspace.package]` of the root `Cargo.toml` on `main` is the version to
   release, `X.Y.Z` (the bump after the previous release put it there: step 3), and
   `docs/release-notes/X.Y.Z.md`, when the release has notes written by hand, is merged.
2. Tag the commit of `main` that is released, and push the tag:

   ```
   git fetch origin
   git tag vX.Y.Z <commit on main>      # usually origin/main
   git push origin vX.Y.Z
   ```

3. Right after the release is published (its run has passed, and
   `gh release view vX.Y.Z --json isDraft --jq .isDraft` prints `false`: while its files upload,
   the release is a draft), a one-line pull request into `main` that moves `version` from `X.Y.Z`
   to `X.Y.(Z+1)` (or to the next minor or major version, when that is what comes next). No other
   pull request changes it (below). Between the pushed tag and the merged bump nothing else is
   merged into `main`: a package built from such a commit is `X.Y.Z~dev.N`, below the release,
   and `dnf upgrade` does not install it over the release.

Every pushed tag `vX.Y.Z` runs the release workflow (`.github/workflows/release.yml`) on GitHub
Actions. It checks the tag, builds and publishes; it runs no test of the code:

1. For Fedora 44 and for Fedora 45, each in its own container (`fedora:44`, `fedora:45`), it
   first checks the tag: it must be `v` and the version in `Cargo.toml` of the tagged commit
   (`scripts/version.sh release`), and that commit must be on `main`. Either check failing stops
   the run before anything is built. Then it installs the spec's build dependencies and builds the
   RPMs with `scripts/build-rpm.sh --version X.Y.Z`, the same script a local build uses, with that
   Fedora's own Rust: `konedrive` and `konedrive-kde` for x86_64, and the source RPM. The dist tag
   in the file names tells the two apart (`.fc44`, `.fc45`).
2. It keeps each Fedora's RPMs as the run's artifacts.
3. In a clean container of that Fedora it installs `konedrive` alone, and checks that it brings
   in no Qt and that `konedrived --version` and `konedrivectl --version` run; then `konedrive-kde`,
   as a person on Plasma would, and checks that every program finds its libraries and that the
   window loads its interface and comes up hidden, with no display, on a bus of its own. A missing
   dependency of either package shows here.
4. It publishes a GitHub Release for the tag, "KOneDrive X.Y.Z", with the six RPMs and one
   `SHA256SUMS` for them all. The release notes are `docs/release-notes/X.Y.Z.md` of the tagged
   commit, written by hand and merged before the tag; without that file they list the pull
   requests merged since the previous tag.
5. If COPR is configured, it queues each published source RPM for the Fedora x86_64 chroot
   matching its dist tag. COPR rebuilds and publishes both binary packages from each source RPM.

If a check, a build or an install check fails for either Fedora, nothing is released.

Publishing to GitHub uses the workflow's own token, with `contents: write` for the publish job.
A person pushes the tag. Runs go one at a time, and a running release is never
cancelled. GitHub keeps only one run waiting behind it, though: a tag pushed while another run
already waits replaces that run, and the replaced run's tag has no release until that run is run
again.

**When a run fails**, the tag stays as it was pushed, and nothing is published before every check
has passed:

- **The tag is not `v` and the file's version** (the bump of step 3 was forgotten, or the number
  was mistyped), or **its commit is not on `main`**: nothing was built. Delete the tag
  (`git push origin :refs/tags/vX.Y.Z` and `git tag -d vX.Y.Z`), then tag the right commit of
  `main` with its version and push that tag. When it is the file's version that is wrong, its
  pull request into `main` comes first.
- **A build or an install check failed** for a reason outside the code (a mirror, the network):
  rerun the failed jobs (`gh run rerun <run id> --failed`, or "Re-run failed jobs" on the run's
  page). When the code must change: delete the tag as above, merge the fix into `main` by a pull
  request, and tag the new commit with the same version; that tag never had a release. If
  `X.Y.Z` has no published release but the bump of step 3 was merged anyway (too early), `main`
  says the next version, and the workflow refuses that tag: `X.Y.Z` is not released then. Delete
  its tag as above, and release the fix as the next version, with `docs/release-notes/X.Y.Z.md`
  renamed to that version in the fix's pull request. A version already published keeps its tag
  and its release; a fix to it is released as the next version, like any change.
- **Publishing failed**: rerun it the same way. A rerun builds the same version from the same
  commit, and replaces the files of a release that already exists for the tag instead of making
  a second one. A release left a draft by an upload that broke off is published by the rerun.
- **A COPR submission failed.** The GitHub release is already available. Rerun the failed jobs
  to retry the affected Fedora submission. Check COPR for the build result after submission.

Run by hand (`gh workflow run release.yml --ref <branch>`), the workflow is a dry run: it builds
and tries the packages, and publishes nothing. A dry run never takes the place of a release that
waits its turn.

## Enable COPR builds

1. In COPR, enable the Fedora x86_64 chroots used by the release workflow.
2. In GitHub's repository settings under **Secrets and variables → Actions**, set the repository
   variable `COPR_PROJECT` to the COPR project's exact `OWNER/PROJECT` name, including capital
   letters.
3. Set the repository secret `COPR_CONFIG` to the full `[copr-cli]` config from the
   [COPR API settings](https://copr.fedorainfracloud.org/api/) of an account with permission to
   submit builds to that project. Replace the secret when the COPR token expires.

The next tagged release queues the COPR builds after the GitHub release is public. Each Fedora
submission runs in its own job. COPR tracks the build results, and a full GitHub workflow rerun can
submit the same release again.

## Where the tests run

Not in the release: on the pull requests (`.github/workflows/tests.yml`).

**A pull request into `main`** runs the fast tests:

- the unit tests of the daemon, the Graph client, the reasons and the tree store
  (`cargo test -p konedrived -p konedrive-graph -p konedrive-reason -p konedrive-tree --lib --features konedrived/dev-tools`),
  directly on GitHub's runner, as its unprivileged user. `sudo` only sets the runner up
  (`dbus-daemon` for the private buses);
- the window's and the Dolphin plugins' tests (`ctest`), in a `fedora:45` container, where Qt and
  KDE Frameworks are the ones the packages are built with;
- the catalogue of sentences and the generated files, with the structure rules
  (`.github/workflows/structure.yml`).

The suite that mounts a folder (`tests/fuse-probe/run.sh`) runs by hand, in a `virtme-ng` VM on a
developer's machine.

**The Rust of the tests is fixed** (`RUST_VERSION` in `tests.yml` and `structure.yml`), so that a
new compiler does not fail a pull request by itself; it is moved by hand, in a pull request. The
packages are not tied to it: each is built with its Fedora's own `rust`, as a package is.

## The version

**One file holds it**: `version` in `[workspace.package]` of the root `Cargo.toml`. It is the
**next** release's version, `X.Y.Z`. Nothing else holds it: the spec's `Version:` is a placeholder
that `scripts/build-rpm.sh` fills in, and the window's CMake reads the file. Only the bump right
after a release (above) changes it, so feature pull requests never touch it and can merge in any
order. `scripts/version.sh` reads it, for the workflow and for `scripts/build-rpm.sh` alike:

```
scripts/version.sh release          # X.Y.Z: the file's version
scripts/version.sh local            # X.Y.Z~dev.N: any other build
scripts/version.sh commit           # HEAD's full hash
scripts/version.sh previous 0.1.2   # the tag before v0.1.2 (the release notes)
```

**A release** is `X.Y.Z` exactly. `scripts/build-rpm.sh --version X.Y.Z` refuses any version but
the file's. The tag does not choose the version: it must be `v` and the file's version, or the
release stops before anything is built.

**Any other build** — a local package, a dry run — is `X.Y.Z~dev.N` in the spec (RPM's `~`) and
`X.Y.Z-dev.N` in `Cargo.toml` and on screen (a semver pre-release; Cargo refuses `~`, RPM refuses
`-`). `N` is the number of commits in `HEAD`'s history, `git rev-list --count HEAD`: local history
only, no tags, no network. Every merge into `main` is one squashed commit, so `N` grows with each,
and RPM orders the builds as they were made:

```
0.1.1~dev.9  <  0.1.1~dev.12  <  0.1.1  <  0.1.2~dev.1
```

A newer build upgrades an older one with a plain `dnf upgrade`, and the release `X.Y.Z` upgrades
every `X.Y.Z~dev.N`. Packages are built only from `main` (a branch's `N` can pass a later `main`
build's).

**What is shown**, as `Version 0.1.1-dev.57 · commit 5254595`: `konedrivectl --version` (its own
build, then the running daemon's, and a line asking to restart the daemon when the two differ),
`konedrived --version`, the daemon's `Version` and `Commit` properties on `org.konedrive.Accounts`,
and the window (`konedrive --version`, from `KAboutData`; the foot of its sidebar shows the version
alone, with a link to the releases that says when a newer one is out, and a line while the running
daemon is another build: `docs/design/desktop.md` §4). The rule is one for Rust
(`crates/konedrive-dbus/build.rs`) and for CMake (`app/CMakeLists.txt`):

- the version: `KONEDRIVE_BUILD_VERSION` when `scripts/build-rpm.sh` sets it (the spec's `%build`
  exports it for Cargo and passes `-DKONEDRIVE_BUILD_VERSION=` to CMake); otherwise, a plain
  `cargo build` or CMake build, the file's version with `-dev`, so that it never looks like a
  release;
- the commit: `KONEDRIVE_COMMIT` when set (the same way), else `git rev-parse HEAD` at build time,
  else `unknown`.

**Nothing is committed back.** `scripts/build-rpm.sh` writes the build's version into its own
copies of `Cargo.toml`, `Cargo.lock` and the spec (`Version:`, the `commit` and `build_version`
globals, and a `%changelog` entry naming the commit). The user agent sent to Microsoft Graph
carries Cargo's version of that copy.

`--dev-tools` makes a local development package whose daemon serves the token export, for the developer's own machine; it is refused together with `--version`, and CI never
passes it.

## A dry run

On GitHub, **Actions → Release → Run workflow**, on any branch. The run builds the RPMs, tries
them in a clean container and keeps them as its artifacts (downloadable from the run's page for 90
days), and releases nothing. Its RPMs carry a local build's version, not the release's: the
file's version with a suffix that sorts below it (`0.1.2~dev.57`, as `scripts/version.sh local`
prints it), so a machine that installs them is upgraded by the release with a plain `dnf
upgrade`. Only a pushed tag is built as `X.Y.Z` and released; a run by hand never is.

Locally, the same build: `scripts/build-rpm.sh --version X.Y.Z`, with `X.Y.Z` the file's version.
