# Packaging

KOneDrive installs as two packages, `konedrive` and `konedrive-kde`, on Debian 12 and 13, Ubuntu
26.04 LTS and 26.10, openSUSE Tumbleweed, Leap 16.0 and 16.1, and Fedora 44 and 45, on x86_64 and
on aarch64 (arm64): the latest release of each and the one before it. Every release gets the same
four files for its architecture, a `.deb` and an `.rpm` of each package, built once by the release
workflow and published on GitHub Releases (`docs/releasing.md`); Debian 12, which has no KDE
Frameworks 6, gets `konedrive` alone. There is no package repository. "Install" and "Upgrading and
removing" in `docs/user-guide.md` and "Switching from the developer install to the packages" in
`docs/developing.md` are the user's side of this page.

## 1. The two packages

| Package | Contents | Relations |
|---|---|---|
| `konedrive` | `/usr/bin/konedrived`, `/usr/bin/konedrivectl`, `/usr/bin/konedrive` (the window); the user unit `/usr/lib/systemd/user/konedrived.service`; the D-Bus activation file `/usr/share/dbus-1/services/org.konedrive.Daemon.service`; the launcher entry `/usr/share/applications/org.konedrive.KOneDrive.desktop`; the license | `fuse3`, since every folder is mounted with `fusermount3`; `ca-certificates`, the roots the daemon checks OneDrive's certificate against; the desktop portal and one of its backends (the GTK one where the desktop has none: in a `.deb` `xdg-desktop-portal-gtk \| xdg-desktop-portal-backend`), through whose file chooser the window picks the folder; what the window loads with `dlopen`, which no library dependency names: xkbcommon and its X11 part, the Wayland client, X11, X11-xcb, Xcursor and Xi; EGL as a recommendation, without which the window is drawn by the processor; nothing of KDE or Qt. The RPM also conflicts with a `konedrive-kde` older than itself, which held the window |
| `konedrive-kde` | the Dolphin plugins, `kf6/overlayicon/konedriveoverlay.so` and `kf6/kfileitemaction/konedriveactions.so` in Qt's plugin directory (`/usr/lib/x86_64-linux-gnu/qt6/plugins` or `/usr/lib/aarch64-linux-gnu/qt6/plugins` on Debian and Ubuntu, `/usr/lib64/qt6/plugins` on openSUSE and Fedora); the license | `konedrive` of the same version; `dolphin`; Qt's SVG icon engine, which draws the emblems; the RPM's `Supplements: (konedrive and dolphin)`, the `.deb`'s `Enhances: dolphin` |

Nothing is installed as a system service and nothing runs as root: the daemon is a user service,
and `fusermount3`, the setuid program of `fuse3`, is the only privileged program involved.

**No documentation.** The documentation is the repository's, on GitHub: a package carries only
the license, which its distribution asks for, as `/usr/share/licenses/<package>/LICENSE` in the
RPM (`%license`) and as `/usr/share/doc/<package>/copyright` in the `.deb`. Nothing in the
programs opens an installed document. The `.deb` has no `changelog.Debian.gz`: `dpkg-deb` and
`dpkg-shlibdeps`, which build it, ask for none; only Debian's own archive does. The spec's
`%changelog` is the RPM's metadata, not a file it installs.

There are no icons of our own for the desktop to find: the launcher entry, the autostart entry and
the notifications use the theme's `folder-cloud`. The window's own icons, and the tray's, are
built into the program ([desktop.md](desktop.md) §5).

**Why the Dolphin plugins are a package of their own.** The daemon, `konedrivectl` and the window
need nothing of KDE or Qt, so `konedrive` is all that a desktop without Dolphin installs. The
plugins load into Dolphin, and link KIO and Qt: they are `konedrive-kde`. It requires `konedrive`
of its own version, since the D-Bus interfaces carry no version ([desktop.md](desktop.md) §2), so
the two are installed and upgraded together. From a repository, `Supplements:` has `dnf` and
`zypper` install it with `konedrive` where Dolphin is; from the downloaded files, installing both
files installs both. Removing `konedrive-kde` takes the plugins away and leaves the rest.

**The least KDE Frameworks is 6.13**, Debian 13's (`KF_MIN_VERSION` of `dolphin/CMakeLists.txt`),
and the least Qt 6.8. Below KDE Frameworks 6.21 "Move to Trash" in the folder downloads the file
into the home trash (K34): Debian 13 (6.13) and Leap 16.0 (6.16) have the plugins with that.

## 2. One build for every distribution

The programs and the plugins are built once for each architecture, on the oldest release they
serve, and the same binaries go into the `.deb` and the `.rpm`:

- **`konedrive`** on Debian 12, the oldest glibc (2.36); its programs ask for glibc 2.35 and
  libstdc++ 11 at most, which every release has. It is built with the Rust of `RUST_VERSION`, the
  tests' (`tests.yml`), from rustup: Debian 12's own is too old.
- **`konedrive-kde`** on Debian 13, the oldest Qt (6.8) and KDE Frameworks (6.13). Qt loads a plugin
  built with an older Qt 6 and refuses one built with a newer one, and KDE Frameworks keep their
  binary interface within 6: a plugin built on the oldest loads on every release.

`scripts/build-deb.sh konedrive` and `scripts/build-deb.sh konedrive-kde` build each from the
committed tree, as the user, in a container of that Debian; then `scripts/build-rpm.sh --prebuilt`
makes both RPMs from what the two built, in a Fedora container, with no compiler. The release
workflow runs the three in that order on each architecture, x86_64 and aarch64, on GitHub's runner
of that architecture: nothing is cross-compiled, and the RPMs too are made where their objects
run. Then it installs each architecture's four files in a clean container of every release
(`scripts/check-packages.sh`, §2.3).

### 2.1 The Debian packages

`scripts/build-deb.sh` builds under `target/deb/`:

1. The tree is `git archive` of `HEAD`, with the version written into its `Cargo.toml` and
   `Cargo.lock` (`scripts/version.sh`, below).
2. **`konedrive`**: `cargo build --release --locked` of `konedrived`, `konedrivectl` and the window,
   with `KONEDRIVE_INSTALLED_PROGRAM=/usr/bin/konedrive`, the program "Start at login" starts; the
   crates and Skia's prebuilt library (the `skia-bindings` crate's build script) come from the
   network. A daemon built with `dev-tools` stops it. **`konedrive-kde`**: `dolphin/` configured
   with CMake under `/usr`, tests off, and installed with its own install rules, which put the
   plugins in Debian's Qt plugin directory.
3. The programs or plugins, stripped, go into the package's tree, and also into
   `target/deb/prebuilt/` (`bin/`, `plugins/`), for the RPMs. `konedrive`'s tree also gets the
   session's files (`scripts/install-session-files.sh`, below) and its maintainer scripts (§4).
   Each package's tree gets the license as `/usr/share/doc/<package>/copyright`.
4. `Depends:` is what `dpkg-shlibdeps` reads from the binaries, with the packages of
   `packaging/debian/<package>.control`, which also holds the description. `Architecture:`, and
   the file's name, is the architecture built on (`dpkg --print-architecture`: `amd64`, `arm64`).
   `dpkg-deb` makes the file, `xz`-compressed, which Debian 12's `dpkg` reads.

### 2.2 The RPMs

One spec, `packaging/rpm/konedrive.spec`, made by `scripts/build-rpm.sh` in one of two ways:

- **`--prebuilt DIR`** (`rpmbuild --with prebuilt`), the release's: Source0 is `git archive` of
  `HEAD`, Source3 the programs and plugins of `target/deb/prebuilt/`; nothing is compiled, and the
  RPMs carry no dist tag and no source RPM, which would hold binaries. They serve Fedora and
  openSUSE both, so every `Requires:` that is not one of ours names a library
  (`libxkbcommon.so.0()(64bit)`, the same on x86_64 and aarch64) or a package the two share
  (`fuse3`, `ca-certificates`, `dolphin`), not a package name one of them lacks. The scriptlets
  are Fedora's systemd macros, which call `systemd-update-helper`; openSUSE has the same helper.
- **From source**, offline, a local build on Fedora (`--dev-tools` among them): Source1 holds the
  crates of `Cargo.lock` (`cargo vendor --locked`, into `crates-io/`, since the tree has a
  `vendor/` of its own for `vendor/fuser`) and the `.cargo/config.toml` that points cargo at them;
  Source2 is Skia's prebuilt library, the archive `skia-bindings`' build script would download,
  named by that script's key (the first 20 digits of the commit the crate was made from, the
  target, and the Skia features the window asks of it, sorted, in the key's spelling) and handed
  to it as `SKIA_BINARIES_URL=file://…`, so that the package build reaches no network. `cargo`
  builds the programs with Fedora's `RUSTFLAGS`, and `%cmake_kf6` the plugins; `rpmbuild -ba`
  makes the binary packages and the source RPM. A local build keeps Cargo's output in
  `target/rpm-cargo/`, so that only what changed is compiled again.

In both, `%install` puts the unit, the activation file and the launcher entry in place with
`scripts/install-session-files.sh`; `%check` runs `desktop-file-validate` on the launcher entry
and stops the build if a release's `konedrived` serves `org.konedrive.TokenExport`, or a
`--dev-tools` build's does not ([desktop.md](desktop.md) §2.11). The test suites do not run in
the package build: they run in development (`CONTRIBUTING.md`), and the VM suite needs a VM. No
debuginfo packages (`%global debug_package %{nil}`): the RPMs are installed with a glob over the
output directory, which the debuginfo and debugsource packages would match too.

### 2.3 What both share

**The version** is the one in `Cargo.toml` (`[workspace.package]`; `scripts/version.sh`,
`docs/releasing.md`). A release's `X.Y.Z` is given with `--version`, and must be the file's. Any
other build takes the file's version with a suffix that sorts below it and grows with the history
(`0.1.2~dev.57`; `0.1.2~dev.57-1` in Debian, whose `~` sorts the same way). The scripts write it
into their copies of `Cargo.toml` and `Cargo.lock` (`konedrive_write_version`), and
`build-rpm.sh` into the spec too — its `Version:`, the `commit` and `build_version` globals that
`%build` hands to Cargo, and a `%changelog` entry. The spec's `Version:` in git is `0.0.0`, which
every build writes over. The programs show the version and the commit they were built from
(`KONEDRIVE_BUILD_VERSION`, `KONEDRIVE_COMMIT`).

**The session's files** in `packaging/`, the unit, the D-Bus activation file and the launcher
entry, are the developer install's: the unit runs `%h/.local/bin/konedrived`, the D-Bus file's
`Exec=` is `/bin/false`, leaving the start to systemd (`SystemdService=konedrived.service`), and
the launcher entry's is `konedrive`, which the developer install writes with its own path.
`scripts/install-session-files.sh` rewrites `ExecStart=`, `ExecStopPost=` and `Exec=` to
`/usr/bin/konedrived` and the launcher's `Exec=` to `/usr/bin/konedrive`, and stops if a line it
expects is not there, so the two installs, and the two families of packages, keep one set of files.

**The install check**, `scripts/check-packages.sh`, runs as root in a clean container of each of
the nine releases: `konedrive` alone first, which must bring in no Qt; `konedrived --version` and
`konedrivectl --version` must run, and the window must come up, hidden, under Xvfb, which needs
every library it loads with `dlopen`; then `konedrive-kde`, after which every program and plugin
must find its libraries and their symbols (`ldd -r`); then both are removed again, which runs
their removal scripts. A plugin that uses a symbol of a newer Qt or KDE Frameworks than a
release's, or a package name a release lacks, shows here. Qt's own refusal of a plugin built with
a newer Qt is not tried, since no plugin is loaded: the plugins are built with the oldest Qt
(§2).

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

The scripts are `konedrive`'s; `konedrive-kde` has none. The RPM's are the systemd user-unit
macros alone. The `.deb`'s, `packaging/debian/konedrive.postinst` and `.prerm`, do the same by
hand: debhelper's restart of user units needs `init-system-helpers` 1.66, and Debian 12 has 1.65.
Both reach each logged-in user's manager with `systemctl --user -M <uid>@`, and do nothing where
systemd does not run (a container).

| When | `konedrived.service`, per user |
|---|---|
| First install | nothing is started: D-Bus starts the daemon on the first call of the window or `konedrivectl` (`%systemd_user_post`) |
| Upgrade | restarted, for every logged-in user whose daemon runs: when the transaction ends (`%systemd_user_postun_with_restart`); in the `.deb`'s `postinst`, `daemon-reload` and `try-restart` |
| Removal | stopped and disabled for every logged-in user (`%systemd_user_preun`; the `.deb`'s `prerm`, `disable --now`) |

**What an upgrade costs.** The daemon is restarted so that the new binary runs. While it restarts
the folder is not served (F296): the stopping daemon takes its mount off, and until the new one has
mounted the folder again it is the backing directory, which shows only what is on disk and takes
nothing. A program that held a file of the folder open gets an error from it. The new daemon mounts
the folder again and tells KDE's programs to list it again. A running window restarts itself as the
installed program once the daemon is back ([desktop.md](desktop.md) §4, "After an update"). The
package manager asks once for the whole transaction, so the package cannot warn first: the user
guide says to close programs that have files of the folder open before upgrading.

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
them, and says to restart a window that still runs the removed program. Then both packages are
installed (`docs/user-guide.md`, "Install"). Nothing of the developer install needs root to remove.
