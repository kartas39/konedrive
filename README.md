# KOneDrive

A OneDrive client for the Linux desktop, with Windows' "Files On-Demand": your OneDrive is a
folder of files at their real sizes, and a file downloads when something reads it. The window
runs on any desktop, KDE Plasma, GNOME or another; in Dolphin, each file also shows its state, and
its menu keeps it on this device or frees it up.

## Features

- **Files on demand.** Every file is there from the start and takes no space until it is read;
  then it downloads by itself, and the program that opened it just reads it.
- **Always keep on this device** and **Free up space**, for files and folders.
- **Uploads.** What you change, move or delete in the folder goes back to OneDrive. You choose,
  account by account, as you add it and at any time later: two-way sync, or read-only, where the
  folder refuses changes. What you delete goes to OneDrive's recycle bin; there is no second trash
  on this computer.
- **Several accounts**, each with its own folder.
- **Nothing is lost in a conflict.** A file changed on both sides is kept twice, and listed.
- **A window and a tray icon** — one icon per account — with the state of each account, what is
  being transferred, recent activity, conflicts, and what could not be synced and why. It follows
  the desktop's light or dark scheme and its accent colour.
- **Dolphin.** An emblem on every file — online-only, downloading, downloaded, kept — and a
  right-click menu: keep, free up, open in OneDrive's web interface. Previews of images, videos, PDFs
  and office documents come from OneDrive without downloading the file.
- **Pause**, for a few hours or until resumed; and by itself on a metered connection or on battery,
  if you want.
- **Notifications** on any desktop, an entry per account in the file manager's places (Dolphin's,
  Nautilus's and the file dialogs'), and on Plasma the progress of long transfers.
- **Everything from the command line too**: `konedrivectl` does whatever the window does.
- **Nothing runs as root.** The folder is a FUSE mount the daemon serves as you.

## Screenshots

| Status | Issues | OneDrive Settings |
| --- | --- | --- |
| ![Status page](docs/screenshots/status.png) | ![Issues page](docs/screenshots/issues.png) | ![OneDrive Settings page](docs/screenshots/onedrive-settings.png) |

(Shown with example data from a test daemon, not a real OneDrive account: two accounts,
"Personal" chosen in the switcher at the top of the sidebar.)

## Status

Alpha. Packaged for Debian 12 and 13, Ubuntu 26.04 LTS and 26.10, openSUSE Tumbleweed, Leap 16.0
and 16.1, and Fedora 44 and 45, on x86_64 and arm64; checked on KDE Plasma 6. Personal Microsoft
accounts and work or school accounts (Microsoft 365, OneDrive for Business).

## Install

Needs FUSE 3 (`fuse3`, which the package asks for). The Dolphin plugins need KDE Frameworks 6.13+
(Debian 12 has none: `konedrive` alone there). On GNOME the tray icon needs the AppIndicator
extension.

Download the packages of the latest release from the Releases page — `konedrive` (the service,
the command line and the window) and, if you use Dolphin, `konedrive-kde` (the Dolphin plugins):
the `.deb` files on Debian and Ubuntu, the `.rpm` files on openSUSE and Fedora, for your machine
(`amd64` and `x86_64` on Intel and AMD, `arm64` and `aarch64` on ARM) — and install them:

```
sudo apt install ./konedrive_*.deb ./konedrive-kde_*.deb               # Debian, Ubuntu
sudo zypper install --allow-unsigned-rpm ./konedrive-*.rpm             # openSUSE
sudo dnf install ./konedrive-*.rpm                                     # Fedora
```

Without Dolphin, and on Debian 12, install `konedrive` alone: `./konedrive_*.deb`, or
`./konedrive-[0-9]*.rpm`.

Then open **KOneDrive** from the launcher, choose read-only or two-way sync, sign in and choose
an empty folder. There is no package repository yet. Upgrading, removing and the details:
[the user guide](docs/user-guide.md).

## How it works

```
        the folder: a FUSE mount                D-Bus (org.konedrive.*)
┌───────────────────┐   reads, changes     ┌───────────────┐   status, actions   ┌──────────┐
│ your programs      │ ───────────────────► │ konedrived     │ ──────────────────► │ KOneDrive│
│                    │ ◄─────────────────── │ (your user)    │ ◄────────────────── │ window   │
└───────────────────┘      the files       └───────────────┘                     └──────────┘
```

- **The daemon** (`konedrived`) runs as you. It talks to Microsoft Graph, keeps a store with one
  row per item, and serves the sync folder as a FUSE mount over a backing directory: every name
  comes from the store, a file's content is fetched when it is read, and the backing directory
  holds the downloaded copies and what you made here. It sends your changes to OneDrive and
  serves the D-Bus API. Nothing runs as root. While it is not running the folder shows only what
  is on disk, and cannot be changed.
- **The window** (`konedrive`) and `konedrivectl` only talk to the daemon; closing the window does
  not stop syncing.

## Documentation

- [User guide](docs/user-guide.md) — installing, the first steps, the window, the tray, Dolphin,
  uploading, troubleshooting.
- [Command line](docs/command-line.md) — the same with `konedrivectl`.
- [Design](docs/design/README.md) — how the pieces fit together and why. It describes the
  mechanism before the mount and is being rewritten; where it differs, the code map and the code
  are right.
- [Code map](docs/code-map.md) — where everything is in the code.
- [Limitations](docs/limitations/README.md) — what does not work and cannot simply be fixed. Read
  it before filing a bug.
- [Developing](docs/developing.md) and [CONTRIBUTING.md](CONTRIBUTING.md) — building, a
  development install, the tests, the checklist for a change.
- [SECURITY.md](SECURITY.md) — what runs with which rights, the credentials, and how to report a
  vulnerability privately.

## Roadmap

1. A package repository (COPR), so that `dnf install` and `dnf upgrade` find the packages.

## License

GNU General Public License, version 3 or later (GPL-3.0-or-later). See [LICENSE](LICENSE).
