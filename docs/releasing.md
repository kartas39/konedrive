# Releasing

## How a release happens

`main` is the one working branch: every pull request goes into it and is squashed into one
commit. A release is a tag on `main`, pushed by hand, in three steps:

1. `version` in `[workspace.package]` of the root `Cargo.toml` on `main` is the version to
   release, `X.Y.Z` (the bump after the previous release put it there: step 3), and
   `docs/release-notes/X.Y.Z.md`, when the release has notes written by hand, is merged. So are
   the README's screenshots (`docs/screenshots/`), drawn again from that `main` when the window
   changed. One command draws Status, Issues and OneDrive Settings with example data, never a real
   account, and writes the three files; it is an ignored test, which CI never runs:

   ```
   TZ=UTC cargo test -p konedrive-window readme_screenshots -- --ignored
   ```

   It needs what the window's build needs ([developing.md](developing.md)), and Noto Sans as the
   system's sans-serif font (`fc-match sans-serif`), as on a Plasma desktop; no display. The
   sidebar's foot shows the version of `Cargo.toml`.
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
   and an upgrade does not install it over the release.

Every pushed tag `vX.Y.Z` runs the release workflow (`.github/workflows/release.yml`) on GitHub
Actions. It checks the tag, builds and publishes; it runs no test of the code:

1. It checks the tag first: it must be `v` and the version in `Cargo.toml` of the tagged commit
   (`scripts/version.sh release`), and that commit must be on `main`. Either check failing stops
   the run before anything is built.
2. It builds each package once for every distribution, on each of the two architectures, x86_64
   and aarch64 (arm64), on GitHub's runner of that architecture: nothing is cross-compiled
   ([design/packaging.md](design/packaging.md) §2). `konedrive` in a `debian:12` container, the
   oldest glibc, with the Rust of `RUST_VERSION` (`scripts/build-deb.sh konedrive --version
   X.Y.Z`); `konedrive-kde` in a `debian:13` container, the oldest Qt and KDE Frameworks
   (`scripts/build-deb.sh konedrive-kde --version X.Y.Z`). Each makes its `.deb`.
3. In a `fedora:44` container, on the same architecture's runner, it makes both RPMs from the
   programs and plugins those two built (`scripts/build-rpm.sh --prebuilt … --version X.Y.Z`), with
   no compiler: one pair for Fedora and openSUSE alike. It keeps the four packages of each
   architecture as the run's artifacts, named after it (`packages-rpm-x86_64`,
   `packages-deb-konedrive-aarch64`, …).
4. In a clean container of each of the nine releases (Debian 12 and 13, Ubuntu 26.04 and 26.10,
   openSUSE Tumbleweed, Leap 16.0 and 16.1, Fedora 44 and 45), on each architecture, eighteen in
   all, with that architecture's packages, it installs `konedrive` alone, and
   checks that it brings in no Qt, that `konedrived --version` and `konedrivectl --version` run,
   and that the window comes up hidden under Xvfb, on a bus of its own, which needs every library
   it loads with `dlopen`; then `konedrive-kde` (not on Debian 12, which has no KDE Frameworks 6),
   as a person with Dolphin would, and checks that every program and plugin finds its libraries
   and their symbols; then it removes both (`scripts/check-packages.sh`). A missing dependency, a
   package name a release lacks or a plugin that uses a symbol its Qt lacks shows here.
5. It publishes a GitHub Release for the tag, "KOneDrive X.Y.Z", with the eight packages, two
   `.deb` files and two RPMs for each architecture (`_amd64.deb` and `.x86_64.rpm`, `_arm64.deb`
   and `.aarch64.rpm`), and one `SHA256SUMS` for them all. The release notes are
   `docs/release-notes/X.Y.Z.md` of the tagged commit, written by hand and merged before the tag;
   without that file they list the pull requests merged since the previous tag.

If a check, a build or an install check fails on any release, nothing is released.

It uses only the workflow's own token, with `contents: write` for the last step; the tag is
pushed by a person, never by the workflow. Runs go one at a time, and a running release is never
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

Run by hand (`gh workflow run release.yml --ref <branch>`), the workflow is a dry run: it builds
and tries the packages, and publishes nothing. A dry run never takes the place of a release that
waits its turn.

## Where the tests run

Not in the release: on the pull requests (`.github/workflows/tests.yml`).

**A pull request into `main`** runs the fast tests:

- the unit tests of the daemon, the Graph client, the reasons and the tree store
  (`cargo test -p konedrived -p konedrive-graph -p konedrive-reason -p konedrive-tree --lib --features konedrived/dev-tools`),
  directly on GitHub's runner, as its unprivileged user. `sudo` only sets the runner up
  (`dbus-daemon` for the private buses);
- the window's tests, its dead code and its doc comments, on the runner too (`fontconfig` and
  `freetype` set it up); its first build downloads Skia's prebuilt library;
- the Dolphin plugins' tests (`ctest`), in a `debian:13` container, where Qt and KDE Frameworks
  are the ones the packages are built with;
- the catalogue of sentences and the generated files, with the structure rules
  (`.github/workflows/structure.yml`).

The suite that mounts a folder (`tests/fuse-probe/run.sh`) runs by hand, in a `virtme-ng` VM on a
developer's machine.

**The Rust of the tests is fixed** (`RUST_VERSION` in `tests.yml` and `structure.yml`), so that a
new compiler does not fail a pull request by itself; it is moved by hand, in a pull request. The
release builds the programs with the same one (`RUST_VERSION` in `release.yml`), moved with it.

## The version

**One file holds it**: `version` in `[workspace.package]` of the root `Cargo.toml`. It is the
**next** release's version, `X.Y.Z`. Nothing else holds it: the spec's `Version:` is a placeholder
that `scripts/build-rpm.sh` fills in. Only the bump right
after a release (above) changes it, so feature pull requests never touch it and can merge in any
order. `scripts/version.sh` reads it, for the workflow, `scripts/build-rpm.sh` and
`scripts/build-deb.sh` alike:

```
scripts/version.sh release          # X.Y.Z: the file's version
scripts/version.sh local            # X.Y.Z~dev.N: any other build
scripts/version.sh commit           # HEAD's full hash
scripts/version.sh previous 0.1.2   # the tag before v0.1.2 (the release notes)
```

**A release** is `X.Y.Z` exactly (`X.Y.Z-1` in the packages). `--version X.Y.Z` of
`scripts/build-rpm.sh` and `scripts/build-deb.sh` refuses any version but the file's. The tag does
not choose the version: it must be `v` and the file's version, or the release stops before
anything is built.

**Any other build** — a local package, a dry run — is `X.Y.Z~dev.N` in the packages (`~` sorts
below the release in RPM and Debian alike) and
`X.Y.Z-dev.N` in `Cargo.toml` and on screen (a semver pre-release; Cargo refuses `~`, RPM refuses
`-`). `N` is the number of commits in `HEAD`'s history, `git rev-list --count HEAD`: local history
only, no tags, no network. Every merge into `main` is one squashed commit, so `N` grows with each,
and the package managers order the builds as they were made:

```
0.1.1~dev.9  <  0.1.1~dev.12  <  0.1.1  <  0.1.2~dev.1
```

A newer build upgrades an older one, and the release `X.Y.Z` upgrades every `X.Y.Z~dev.N`.
Packages are built only from `main` (a branch's `N` can pass a later `main` build's).

**What is shown**, as `Version 0.1.1-dev.57 · commit 5254595`: `konedrivectl --version` (its own
build, then the running daemon's, and a line asking to restart the daemon when the two differ),
`konedrived --version`, the daemon's `Version` and `Commit` properties on `org.konedrive.Accounts`,
and the window (`konedrive --version`; the foot of its sidebar shows the version alone, with a
link to the releases that says when a newer one is out, and a line while the running daemon is
another build: `docs/design/desktop.md` §4). One rule makes them all
(`crates/konedrive-dbus/build.rs`):

- the version: `KONEDRIVE_BUILD_VERSION` when a package build sets it (`scripts/build-deb.sh`, and
  the spec's `%build` for `scripts/build-rpm.sh`); otherwise, a plain `cargo build`, the file's
  version with `-dev`, so that it never looks like a release;
- the commit: `KONEDRIVE_COMMIT` when set (the same way), else `git rev-parse HEAD` at build time,
  else `unknown`.

**Nothing is committed back.** The package builds write the build's version into their own
copies of `Cargo.toml` and `Cargo.lock`, and `scripts/build-rpm.sh` into its copy of the spec
(`Version:`, the `commit` and `build_version` globals, and a `%changelog` entry naming the
commit). The user agent sent to Microsoft Graph carries Cargo's version of that copy.

`--dev-tools` makes a local development package whose daemon serves the token export, for the developer's own machine; it is refused together with `--version`, and CI never
passes it.

## A dry run

On GitHub, **Actions → Release → Run workflow**, on any branch. The run builds the packages, tries
them in a clean container of every release and keeps them as its artifacts (downloadable from the
run's page for 90 days), and releases nothing. Its packages carry a local build's version, not the
release's: the file's version with a suffix that sorts below it (`0.1.2~dev.57`, as
`scripts/version.sh local` prints it), so a machine that installs them is upgraded by the release.
Only a pushed tag is built as `X.Y.Z` and released; a run by hand never is.

Locally, the same build, for the machine's own architecture, in podman containers of
`debian:12`, `debian:13` and `fedora:44` with the tools the workflow installs:
`scripts/build-deb.sh konedrive`, `scripts/build-deb.sh konedrive-kde`, then `scripts/build-rpm.sh
--prebuilt target/deb/prebuilt`, with a local build's version, as the dry run has; and, as root in
a clean container of each release, `scripts/check-packages.sh DIR` with `DIR` the directory that
holds the four packages (`--no-kde` on Debian 12).
