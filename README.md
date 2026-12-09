# KOneDrive

A OneDrive client for Linux, with files on demand.

Your OneDrive shows up as an ordinary folder. Every file is there with its real size, but it
takes no space until you open it: then it downloads by itself. You can keep any file or folder on
this computer, or free up its space again. It works on KDE Plasma, GNOME and other desktops, and
Dolphin shows the state of every file.

| Status | Issues | OneDrive Settings |
| --- | --- | --- |
| ![Status page](docs/screenshots/status.png) | ![Issues page](docs/screenshots/issues.png) | ![OneDrive Settings page](docs/screenshots/onedrive-settings.png) |

## Features

- **Files on demand.** A file downloads when a program opens it.
- **Keep on this device** or **Free up space**, for any file or folder.
- **Two-way sync or read-only**, chosen for each account.
- **Several accounts**, personal or work and school, each with its own folder.
- **No lost changes.** A file changed in two places is kept twice.
- **A window and a tray icon**: what is moving, what needs your attention, and why.
- **Dolphin emblems and menu**:
  <img src="dolphin/icons/online-only.svg" width="18" alt="online only">
  <img src="dolphin/icons/locally-available.svg" width="18" alt="downloaded">
  <img src="dolphin/icons/kept-on-device.svg" width="18" alt="always kept">
  <img src="dolphin/icons/syncing.svg" width="18" alt="syncing">
  <img src="dolphin/icons/upload-blocked.svg" width="18" alt="cannot upload">
  ([what they mean](docs/user-guide.md#dolphin)).
- **Previews without downloading**: thumbnails of photos, videos and documents come from OneDrive.
- **Pause** for a few hours, or by itself on a metered connection or on battery.
- **The command line**: `konedrivectl` does everything the window does.
- **Nothing runs as root.**

## Not supported

- Folders other people shared with you, even when added to your files. They are not shown.
- The Personal Vault and OneNote notebooks. They are not shown.
- Choosing which folders to sync. Everything is in the folder, and only what you open downloads.

## Install

KOneDrive is in beta. Packages are built for Debian 12 and 13, Ubuntu 26.04 and 26.10, openSUSE
Tumbleweed and Leap 16, and Fedora 44 and 45, on x86_64 and arm64.

Download the packages from the [latest release](https://github.com/kartas39/konedrive/releases/latest),
then install them:

```
sudo apt install ./konedrive_*.deb ./konedrive-kde_*.deb       # Debian, Ubuntu
sudo zypper install --allow-unsigned-rpm ./konedrive-*.rpm     # openSUSE
sudo dnf install ./konedrive-*.rpm                             # Fedora
```

Without Dolphin, and on Debian 12, install `konedrive` alone: `./konedrive_*.deb`, or
`./konedrive-[0-9]*.rpm`.

Open **KOneDrive** from the launcher, choose read-only or two-way sync, sign in, and choose an
empty folder. Which file to download, upgrading and removing: see the
[user guide](docs/user-guide.md#install).

## Documentation

- [User guide](docs/user-guide.md): install, everyday use, Dolphin, known problems.
- [Command line](docs/command-line.md): `konedrivectl`.
- [SECURITY.md](SECURITY.md): what runs with which rights, your credentials, reporting a
  vulnerability.
- For contributors: [CONTRIBUTING.md](CONTRIBUTING.md), [Developing](docs/developing.md),
  [Design](docs/design/README.md), [Code map](docs/code-map.md).

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
