# Packaging

KOneDrive installs as two packages, `konedrive` and `konedrive-kde`. They are built for Debian 12
and 13, Ubuntu 26.04 LTS and 26.10, openSUSE Tumbleweed, Leap 16.0 and 16.1, and Fedora 44 and 45:
the latest release of each and the one before it, on x86_64 and aarch64. A release has a `.deb` and
an `.rpm` of each package for each architecture, on GitHub Releases. Debian 12 has no KDE
Frameworks 6, so it gets `konedrive` alone. There is no package repository.

How to install, upgrade and remove: [the user guide](../user-guide.md#install). The files, each
with comments that say what it does and why:

| File | What it is |
|---|---|
| `.github/workflows/release.yml` | The release: build, install check, GitHub Release |
| `scripts/build-deb.sh` | A `.deb` of either package |
| `scripts/build-rpm.sh`, `packaging/rpm/konedrive.spec` | Both RPMs, from the `.deb`s' binaries or from source |
| `scripts/check-packages.sh` | Installs the packages in a clean container and starts the programs |
| `scripts/version.sh` | The version of a build ([releasing.md](../releasing.md#the-version)) |
| `scripts/install-session-files.sh` | The unit, D-Bus and launcher files, with `/usr/bin` paths |
| `packaging/debian/` | The control files and the maintainer scripts |
| `packaging/systemd/`, `packaging/dbus/`, `packaging/applications/` | The session's files |

## 1. The two packages

**`konedrive`** holds the daemon, `konedrivectl`, the window, the user unit, the D-Bus activation
file and the launcher entry. It needs nothing of KDE or Qt. Two of its dependencies are easy to
miss: the libraries the window loads with `dlopen`, which no library dependency names, and the
desktop portal with a backend, whose file chooser picks the folder.

**`konedrive-kde`** holds the Dolphin plugins. They link KIO and Qt, so a desktop without Dolphin
installs `konedrive` alone. The plugins require `konedrive` of their own version, since the D-Bus
interfaces carry no version ([desktop.md](desktop.md) §2.1). Where Dolphin is, `dnf` and `zypper`
install `konedrive-kde` along with `konedrive` (`Supplements:`).

**Nothing runs as root.** The daemon is a user service, and `fusermount3` of `fuse3` is the only
privileged program involved.

**A package carries only the license.** The documentation is the repository's, on GitHub. The
launcher entry and the notifications use the theme's `folder-cloud`, and the window's own icons are
built into the program ([desktop.md](desktop.md) §5).

## 2. One build for every distribution

Each package is built once per architecture, on the oldest release it serves, on GitHub's runner of
that architecture. Nothing is cross-compiled, and the same binaries go into the `.deb` and the
`.rpm`:

- **`konedrive`** is built on Debian 12, which has the oldest glibc (2.36).
- **`konedrive-kde`** is built on Debian 13, which has the oldest Qt (6.8) and KDE Frameworks
  (6.13). Qt loads a plugin built with an older Qt 6 and refuses one built with a newer one, so a
  plugin built on the oldest loads everywhere. Below KDE Frameworks 6.21, "Move to Trash" in the
  folder downloads the file into the home trash first (K34): Debian 13 and Leap 16.0 have that.

The RPMs are made from those binaries with no compiler. They serve Fedora and openSUSE both, so
each of their dependencies names a library, or a package both distributions have. A release's
`konedrived` must not serve the token export: the RPM's `%check` stops the build if it does
([desktop.md](desktop.md) §2.5). The release then installs each architecture's packages in a clean
container of every release, where the programs must start.

## 3. The daemon's unit

`konedrived.service` is a user unit, which D-Bus starts at the first call. The packages enable
nothing. When the daemon exits with a failure, systemd starts it again after 5 seconds. After its
end, however it ended, `konedrived --tidy` takes off a mount it left ([mount.md](mount.md) §8).

## 4. Install, upgrade and removal

Only `konedrive` has scripts: the RPM's systemd user-unit macros, and the same by hand in the
`.deb`'s `postinst` and `prerm`, since Debian 12's debhelper cannot restart user units. They reach
every logged-in user's manager, and do nothing where systemd does not run. A first install starts
nothing, an upgrade restarts a daemon that runs, and a removal stops it.

**An upgrade** takes the folder away while the daemon restarts (F296). Until the new daemon has
mounted it again, the folder shows only what is on disk and takes no change, and a program that
held a file of it open gets an error. A running window restarts itself as the new program
([desktop.md](desktop.md) §4). The package manager cannot warn first, so the user guide says to
close such programs before upgrading.

**A removal** leaves each user's settings, stores, refresh tokens and folders. Each folder is left
read-only, showing its downloaded files, and `konedrivectl`, which could give the write bits back,
is gone. So the user guide says to disconnect every account first; the package cannot refuse
(R3).

## 5. The developer install and the packages

`scripts/dev-install.sh` installs for the user alone, and each of its files takes precedence over
the package's:

| Developer install | Takes precedence over |
|---|---|
| `~/.config/systemd/user/konedrived.service` | `/usr/lib/systemd/user/konedrived.service` |
| `~/.local/share/dbus-1/services/org.konedrive.Daemon.service` | `/usr/share/dbus-1/services/…` |
| `~/.local/bin/konedrive*`, ahead on the usual `PATH` | `/usr/bin/konedrive*` |
| `~/.local/share/applications/org.konedrive.KOneDrive.desktop` | the package's in `/usr/share` |
| Dolphin plugins installed by hand, with `QT_PLUGIN_PATH` | the `konedrive-kde` plugins |

So the two must not be used together. `scripts/dev-uninstall.sh` removes the developer install and
keeps the settings, the stores, the refresh tokens and the folders, so the packaged daemon starts
where the other stopped
([developing.md](../developing.md#switching-from-the-developer-install-to-the-packages)).
