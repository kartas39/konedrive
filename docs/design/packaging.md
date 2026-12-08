# Packaging

KOneDrive installs on Fedora as two RPM packages, built from one spec
(`packaging/rpm/konedrive.spec`) by `scripts/build-rpm.sh`: on the developer's machine, or, for a
release, by the release workflow, which publishes them on GitHub Releases (`docs/releasing.md`).
There is no package repository. "Install" and "Upgrading and removing" in `docs/user-guide.md`
and "Switching from the developer install to the packages" in `docs/developing.md` are the user's
side of this page.

## 1. The two packages

| Package | Contents | Relations |
|---|---|---|
| `konedrive` | `/usr/bin/konedrived`, `/usr/bin/konedrivectl`, `/usr/bin/konedrive` (the window); the user unit `/usr/lib/systemd/user/konedrived.service`; the D-Bus activation file `/usr/share/dbus-1/services/org.konedrive.Daemon.service`; the launcher entry `/usr/share/applications/org.konedrive.KOneDrive.desktop`; README, SECURITY.md, LICENSE and `docs/` | `Requires: fuse3`, since every folder is mounted with `fusermount3`; `Requires:` what the window loads with `dlopen`, which no library dependency names: `libxkbcommon`, `libxkbcommon-x11`, `libwayland-client`, `libX11`, `libX11-xcb`, `libXcursor`, `libXi`; `Recommends: libglvnd-egl`, without which the window is drawn by the processor; nothing of KDE or Qt; `Conflicts: konedrive-kde` older than itself, since an older one holds the window, and one before 0.2.1 required no `konedrive` |
| `konedrive-kde` | the Dolphin plugins, `/usr/lib64/qt6/plugins/kf6/overlayicon/konedriveoverlay.so` and `/usr/lib64/qt6/plugins/kf6/kfileitemaction/konedriveactions.so`; LICENSE | `Requires: konedrive` of the same version and release; `Requires: kf6-kio-core >= 6.21` (K34); `Requires: dolphin`; `Supplements: (konedrive and dolphin)` |

Nothing is installed as a system service and nothing runs as root: the daemon is a user service,
and `fusermount3`, the setuid program of `fuse3`, is the only privileged program involved.

There are no icons of our own for the desktop to find: the launcher entry, the autostart entry and
the notifications use the theme's `folder-cloud`. The window's own icons, and the tray's, are
built into the program ([desktop.md](desktop.md) §5).

**Why the Dolphin plugins are a package of their own.** The daemon, `konedrivectl` and the window
need nothing of KDE or Qt, so `konedrive` is all that a desktop without Dolphin installs. The
plugins load into Dolphin, and link KIO and Qt: they are `konedrive-kde`. It requires `konedrive`
of its own version and release, since the D-Bus interfaces carry no version
([desktop.md](desktop.md) §2), so the two are installed and upgraded together. From a repository,
`Supplements:` has `dnf` install it with `konedrive` where Dolphin is; from the downloaded files,
`dnf install ./konedrive-*.rpm` installs both. `sudo dnf remove konedrive-kde` takes the plugins
away and leaves the rest.

## 2. What the build does

`scripts/build-rpm.sh` runs as the user and builds under `target/rpm/` (rpmbuild's `_topdir`), which
it empties first, so that the output directories hold this build alone. Only the sources reach
outside it: `cargo vendor` fetches the crates from the network, through the user's cargo home, and
Source2 is downloaded.

1. **Source0** is `git archive` of `HEAD`: the committed tree, never the working tree.
2. **Source1** holds the crates of that tree's `Cargo.lock` (`cargo vendor --locked`, into
   `crates-io/`, since the tree has a `vendor/` of its own for `vendor/fuser`) and the
   `.cargo/config.toml` that `cargo vendor` prints, which points cargo at them. The spec unpacks it
   into the source tree.
3. **Source2** is Skia's prebuilt library, which the window draws with: the archive the
   `skia-bindings` crate's build script would download from `rust-skia/skia-binaries` on GitHub.
   Its name is that build script's key: the first 20 digits of the commit the crate was made from
   (its `.cargo_vcs_info.json`), the target, and the Skia features the window's build asks of it
   (`cargo tree -e features`), sorted, in the key's spelling. The spec hands it to the build script
   (`SKIA_BINARIES_URL=file://…`), so that the package build reaches no network. A key the script
   gets wrong names no archive, and the download stops it.
4. `rpmbuild -ba` builds the binary packages and the source RPM. A local build keeps Cargo's output
   in `target/rpm-cargo/`, outside the emptied directory, so that only what changed is compiled
   again; a release's build compiles everything anew.

**The version** is the one in `Cargo.toml` (`[workspace.package]`; `scripts/version.sh`,
`docs/releasing.md`). A release's `X.Y.Z` is given with `--version`, and must be the file's. Any
other build takes the file's version with a suffix that sorts below it and grows with the history
(`0.1.2~dev.57`). The script writes it into the copies of `Cargo.toml`, `Cargo.lock` and the spec
that Source0 holds — the spec's `Version:`, the `commit` and `build_version` globals that `%build`
hands to Cargo, and a `%changelog` entry — and stops if a line it rewrites is not there;
`cargo vendor --locked` stops it if the rewritten lock file does not fit. The spec's `Version:` in
git is `0.0.0`, which every build writes over.

**Inside the spec:**

- **Rust.** `cargo build --release --offline --locked -p konedrived -p konedrivectl`, then `-p
  konedrive-window` with Source2 and with `KONEDRIVE_INSTALLED_PROGRAM=/usr/bin/konedrive`, the
  program "Start at login" starts; with Fedora's `RUSTFLAGS`, and cargo's home and output inside the
  build directory. The `fault-injection`
  feature is the VM suite's alone and is never packaged. `--dev-tools` (`rpmbuild --with
  dev_tools`), never together with `--version`, builds a local development package whose daemon
  serves the token export ([desktop.md](desktop.md) §2.11); the build checks the binary both ways,
  and stops if a release build's `konedrived` holds `org.konedrive.TokenExport` or a `--dev-tools`
  build's does not.
- **C++.** `dolphin/` is configured with Fedora's `%cmake_kf6` (installed under `/usr`, KDE's
  system directories, tests off) and installed with its own CMake install rules.
- **The unit, the activation file and the launcher entry** come from `packaging/`, where they serve
  the developer install: the unit runs `%h/.local/bin/konedrived`, the D-Bus file's `Exec=` is
  `/bin/false`, leaving the start to systemd (`SystemdService=konedrived.service`), and the launcher
  entry's is `konedrive`, which the developer install writes with its own path. `%install` rewrites
  `ExecStart=`, `ExecStopPost=` and `Exec=` to `/usr/bin/konedrived` and the launcher's `Exec=` to
  `/usr/bin/konedrive`, and stops if a line it expects is not there, so the two installs keep one
  set of files and cannot drift apart silently.
- **`%check`** runs `desktop-file-validate` on the launcher entry. The test suites do not run in the
  package build: they run in development (`CONTRIBUTING.md`), and the VM suite needs a VM.
- **No debuginfo packages** (`%global debug_package %{nil}`): the RPMs are installed with a glob over
  the output directory, which the debuginfo and debugsource packages would match too, and the
  debugsource one would carry every vendored crate.

Releases are built the same way by `.github/workflows/release.yml`, in a `fedora:44` and a
`fedora:45` container; each pair is then installed in a clean container of the same Fedora before
the release is published: `konedrive` first and alone, which must bring in no Qt;
`konedrived --version` and `konedrivectl --version` must run, and the window must come up, hidden,
under Xvfb, which needs every library it loads with `dlopen`; then `konedrive-kde`, and every
program and plugin must find its libraries.

## 3. The daemon's unit

`konedrived.service` is a user unit of `Type=dbus` with `BusName=org.konedrive.Daemon`:

- **`Restart=on-failure`**, `RestartSec=5`: the daemon exits with a failure when a task it needs is
  gone, and each start brings every folder up again, so a failure that comes back is tried every few
  seconds, not in a tight loop.
- **`ExecStopPost=konedrived --tidy`**, after the daemon's end however it ended: the tidy step takes
  off a mount the daemon left on a folder and leaves the folder a plain directory without its write
  bits that shows the downloaded files, and tells KDE's programs to read it again
  ([mount.md](mount.md) §8; [desktop.md](desktop.md) §10).
- **`LimitNOFILE=16384`**, well clear of anything the daemon needs.
- `WantedBy=default.target`; the package enables nothing: D-Bus starts the daemon on demand.

## 4. Install, upgrade and removal

The scriptlets are `konedrive`'s, the systemd user-unit macros alone; `konedrive-kde` has none.

| When | `konedrived.service`, per user |
|---|---|
| First install | `%systemd_user_post`, which starts nothing: D-Bus starts the daemon on the first call of the window or `konedrivectl` |
| Upgrade | restarted when the transaction ends, for every logged-in user whose daemon runs (`%systemd_user_postun_with_restart`) |
| Removal | stopped and disabled for every logged-in user (`%systemd_user_preun`) |

**What an upgrade costs.** The daemon is restarted so that the new binary runs. While it restarts
the folder is not served (F296): the stopping daemon takes its mount off, and until the new one has
mounted the folder again it is the backing directory, which shows only what is on disk and takes
nothing. A program that held a file of the folder open gets an error from it. The new daemon mounts
the folder again and tells KDE's programs to list it again. A running window restarts itself as the
installed program once the daemon is back ([desktop.md](desktop.md) §4, "After an update"). `dnf`
asks once for the whole transaction, so the package cannot warn first: the user guide says to close
programs that have files of the folder open before upgrading.

**What removal leaves.** Each user's `config.toml`, stores, refresh tokens in the secret store
(KWallet on Plasma) and folders stay. The
daemon is stopped, so each folder is left the backing directory without its write bits, showing the
downloaded files, and `konedrivectl`, which could forget it and give the write bits back, goes with
the package. So `konedrivectl --account <account> sync forget` comes first, for every account's
folder; the package cannot refuse (R3).

## 5. The developer install and the packages

`scripts/dev-install.sh` builds with the `dev-tools` feature and installs for the user alone. The
two installs must not be used together: each file of the developer install takes precedence over
the package's.

| Developer install | Takes precedence over |
|---|---|
| `~/.config/systemd/user/konedrived.service`, running `~/.local/bin/konedrived` | `/usr/lib/systemd/user/konedrived.service` |
| `~/.local/share/dbus-1/services/org.konedrive.Daemon.service` | `/usr/share/dbus-1/services/org.konedrive.Daemon.service` |
| `~/.local/bin/konedrive*`, ahead of `/usr/bin` on the usual `PATH` | `/usr/bin/konedrive*` |
| `~/.local/share/applications/org.konedrive.KOneDrive.desktop` | the package's in `/usr/share` |
| Dolphin plugins installed for the user by hand, with `QT_PLUGIN_PATH` | the `konedrive-kde` plugins |

So the switch removes the developer install first. `scripts/dev-uninstall.sh`, as the user,
disables the user unit, removes exactly the files `scripts/dev-install.sh` installs, stops the
daemon, and reloads the user's systemd and D-Bus. It leaves the settings, the stores, the refresh
tokens and the folders alone, so the packaged daemon starts where this one stopped. It points the
"Start at login" entry at `/usr/bin/konedrive`, points out per-user Dolphin plugins without removing
them, and says to restart a window that still runs the removed program. Then `sudo dnf install` of
both RPMs. Nothing of the developer install needs root to remove.
