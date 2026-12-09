# Using KOneDrive

How to install KOneDrive, connect your OneDrive and use it — in the window, the tray and Dolphin.
Everything here can also be done from a terminal: [command-line.md](command-line.md). What
KOneDrive is, in short: [the README](../README.md). What does not work and cannot simply be
fixed: [limitations/](limitations/README.md).

## Install

KOneDrive is two packages, for x86_64 and for arm64 (aarch64):

- `konedrive` — the service, `konedrivectl` and the window, with its tray icon, on any desktop:
  KDE Plasma, GNOME or another;
- `konedrive-kde` — the Dolphin plugins, for KDE's file manager.

They are built for Debian 12 and 13, Ubuntu 26.04 LTS and 26.10, openSUSE Tumbleweed, Leap 16.0
and 16.1, and Fedora 44 and 45; Debian 12 has no KDE Frameworks 6, and takes `konedrive` alone. It
needs FUSE 3 (`fuse3`, which the package asks for). The Dolphin plugins need KDE Frameworks 6.13 or
later; before 6.21, which Debian 13 and Leap 16.0 have, **Move to Trash** in the folder downloads
the file into your home's trash first (K34 in [limitations/](limitations/README.md)). On GNOME the
tray icon shows only with the AppIndicator extension; without it, open KOneDrive from the launcher.

Download the packages from the Releases page of the repository on GitHub (`kartas39/konedrive`):
the two `.deb` files on Debian and Ubuntu, the two `.rpm` files on openSUSE and Fedora, for your
machine's architecture, which `uname -m` prints:

| `uname -m` | Machines | Debian, Ubuntu | openSUSE, Fedora |
|---|---|---|---|
| `x86_64` | Intel and AMD | `_amd64.deb` | `.x86_64.rpm` |
| `aarch64` | ARM: a Raspberry Pi 5, a Snapdragon laptop, a Mac with Apple Silicon on Fedora Asahi Remix | `_arm64.deb` | `.aarch64.rpm` |

The same files serve every release of the family. Then, in the directory they are in:

```
sudo apt install ./konedrive_*.deb ./konedrive-kde_*.deb               # Debian, Ubuntu
sudo zypper install --allow-unsigned-rpm ./konedrive-*.rpm             # openSUSE
sudo dnf install ./konedrive-*.rpm                                     # Fedora
```

Without Dolphin, `konedrive` alone is enough: `./konedrive_*.deb`, or `./konedrive-[0-9]*.rpm`.

There is no package repository yet, and the packages are not signed; `SHA256SUMS` on the same page
lists their checksums (`sha256sum -c --ignore-missing SHA256SUMS`).

## First steps

1. Open **KOneDrive** from the launcher.
2. Choose **Sign In…** under **Add your OneDrive**. KOneDrive asks how this OneDrive should
   sync: **Read-only**, where files arrive and open but cannot be changed here, or **Two-way
   sync**, where what you change in the folder is uploaded. Neither is chosen for you; you can
   change it later with **Two-way sync** on OneDrive Settings (see "Uploading changes").
3. Choose **Sign In…** in that dialog. Your browser opens Microsoft's sign-in, with its account
   picker; there is nothing to register or type in first. For two-way sync, Microsoft asks you to
   allow KOneDrive to change your files.
4. When the sign-in is done, KOneDrive asks for a folder: choose an **empty** one, for example a
   new `~/OneDrive`. A folder with anything in it, or another account's, is refused, and the
   dialog asks again. If you close it, **Choose Folder…** on Status opens it again.

Your OneDrive appears in that folder: every file with its real name and size, taking no space until
it is read.

A cancelled or failed sign-in leaves nothing behind. A personal Microsoft account and a work or
school account are added the same way: Microsoft's page asks which one. Some organizations let
konedrive in only once their administrator approves it; Microsoft's page then says so. Or add the
OneDrive with an app registration of the organization's own (see "Your own app registration").

## The sync folder

The sync folder is served by the KOneDrive service while it runs. What that means:

- **Every file is there from the start**, with its name, size and time, and takes no space on
  this computer.
- **Reading a file fetches it.** A program that reads a part of a file gets that part from
  OneDrive. Once more of it is read, the file is downloaded whole and stays on this computer; the
  next read asks OneDrive nothing.
- **A downloaded file stays** until you free up its space (see "Freeing up space").
- **When OneDrive asks to wait.** OneDrive sometimes tells a computer that asked much of it to
  wait, for some seconds or a few minutes. Until then a file that is not downloaded cannot be
  opened: the program is told at once ("Resource temporarily unavailable") and is not kept
  waiting, a notification says how long the wait is and names the file, and the window, the tray
  and `konedrivectl sync status` say "OneDrive asked to wait" with the time left. Downloaded
  files open as always. Open the file again after the wait.
- **While the service is not running** — it was stopped, or it is being upgraded — the folder
  shows only what is on this computer: the downloaded files and files of your
  own that were not sent yet. It cannot be changed then. Everything is back when the service
  runs again.
- **Only you reach it.** Another user, and a program run as root, cannot open the folder.

To download a file without opening it: `konedrivectl sync hydrate <path>`. To keep files
downloaded for good, pin them ("Always keep on this device", under "Dolphin").

## The window

The sidebar starts with the **account switcher**: the OneDrive shown, and a menu with every one,
**Add Another OneDrive…** and **Add OneDrive with Own Application…**. Below it are the pages of
that OneDrive.

- **Status** — what the folder is doing now: up to date, syncing, paused, or what needs your
  attention, with a line that leads to Issues. At the top: **Sync Now**, **Pause** or **Resume**,
  and **Open Folder**. Below:
  - the space, in one bar as long as your OneDrive's storage: bright for what is on this computer,
    pale for the rest of what your OneDrive holds; how many items are always kept here, and their
    size; **Free Up Space…** and **Unpin All…**;
  - **Downloading** and **Uploading**: the speed, the files moving, what is left with its size and
    time, and a chart of the last two minutes;
  - **Files moving now**, folded into one line of how many download and upload; opened, the first
    three each way with how far each is, and how many more. Folded or opened, its size does not
    change as files start and end, so the page does not jump;
  - **History**, folded until you open it: what happened lately, with a search by name or folder.
- **Issues** — what needs you: the changes that **Can't Upload** and why (see "Uploading
  changes"); files changed on both sides, of which both versions are kept so that nothing is lost
  (**Kept Both Versions**, with **Show Both** and **Dismiss**); and what **Can't Be Shown in the
  Folder**, and why: the Personal Vault, a OneNote notebook, a shared folder, a name Linux cannot
  hold. Such an item keeps its name: nothing here can be given it, also in another case, until
  the item is renamed in OneDrive.
- **OneDrive Settings** — its name (**Rename…**), the Microsoft account, the app registration it
  signs in with, and **Change…** for it, **Two-way sync**, the
  folder (**Use Another Folder…**), previews, the free space to keep, what is never uploaded,
  **Sign Out** and **Disconnect This OneDrive…**.

**Settings** is for the whole app:

- **Start at login** — on after the first run.
- **Show download and upload progress** — a long transfer shows in Plasma's notifications; other
  desktops have no such place, and show nothing.
- **Show in Places** — each account's folder is in the file manager's places and in file dialogs:
  Dolphin's and KDE's, and Nautilus's and the other GTK ones.
- **Show a tray icon for each account**.
- **Check for new versions once a day** — KOneDrive asks GitHub for its latest release; nothing is
  downloaded or installed.
- **Pause on metered connections** and **On battery** — when every account pauses by itself.
- **Quit KOneDrive**.

Closing the window does not stop anything: KOneDrive stays in the tray, and the service that syncs
runs without the window at all. The foot of the sidebar names the version, for a bug report, and
**KOneDrive on GitHub** below it opens the releases. When a newer release is out, the link says
**New version available**, and a notification says so once.

## The tray

The tray icon shows an account's state: synced, syncing, paused, signed out, or needing your
attention. With several accounts each has its own icon, named in its tooltip; with that setting
off, one icon shows the most serious state of them all. Without a tray (GNOME without the
AppIndicator extension), closing the window quits it; the service goes on syncing.

A click shows the window on that account, or hides it. The menu opens the folder or the window,
refreshes, pauses for 2, 8 or 24 hours or until resumed, resumes, and quits.

## Dolphin

In the OneDrive folder every file and folder has an emblem. A check means it is all on this
computer, a cloud that some of it is only in OneDrive, and green fill that it is always kept here. A
folder's emblem tells about everything in it, at any depth:

- a cloud — only in OneDrive, takes no space; a folder with something only in OneDrive, or an empty
  one;
- a check mark — downloaded; a folder with everything in it downloaded;
- a filled check — always kept on this device; for a folder, everything in it too;
- a half-filled check — a folder always kept, with something in it that is not, all downloaded;
- a cloud half filled green — a folder always kept, with something in it that is not and is only in
  OneDrive;
- sync arrows — downloading, uploading or freeing up, or waiting to; a folder with something in it
  that is;
- a red cross — cannot be uploaded; a folder with something in it that cannot.

The right-click menu has, under **OneDrive**:

- **Always Keep on This Device** — downloads it and keeps it, for a file or a whole folder; what
  comes into a pinned folder later is downloaded too. Status says how many files are still to
  download, how much the folder takes on this computer, and how much of it is always kept;
- **Free Up Space** — makes it online-only again, and unpins it;
- **Open in OneDrive** — opens its page in OneDrive's web interface, where it can be shared and its
  versions seen. With two personal accounts this opens under the account your browser is signed in
  to (limitations log, F295).

Previews of images, videos, PDF and PostScript files, office documents (OpenDocument and Microsoft
Office) and EPUB books come from OneDrive's own thumbnails, so showing them downloads nothing. A
preview of another kind of file, plain text for one, or one at the largest zoom, does download the
file; to avoid that, turn previews off in that folder (View → Show Previews).

Desktop search (KRunner, Dolphin's search) finds nothing in the folder: indexing it would
download every file.

## Freeing up space

- One file or folder: **Free Up Space** in Dolphin's menu.
- Everything that is not in use: **Free Up Space…** on Status.

The file stays in the folder with its name and size; only its copy on this computer goes. A file
you changed that has not been uploaded yet, and a file a program has open for writing, is never
freed. Neither is a file always kept on this device: **Unpin All…** on Status makes nothing always
kept any more, and then **Free Up Space…** frees those files too.

## Pausing

**Pause** at the top of Status, or **Pause Syncing** in the tray menu: for 2, 8 or 24 hours, or
until you resume. Nothing is uploaded and OneDrive is not asked for changes meanwhile; opening a
file still downloads it. The pause stays across a restart.

An account can also pause by itself on a metered connection or on battery (Settings). **Sync
Anyway** on Status or in the tray lifts that, until the connection or the power changes
again.

## Several accounts

**Add Another OneDrive…** in the account switcher's menu asks how it should sync, opens the
browser to sign another Microsoft account in, then asks for its own empty folder. Two accounts'
folders cannot be inside one another, and one Microsoft account can be connected once. A file
moved from one account's folder to another's is copied and removed, as between two disks.

**Disconnect This OneDrive…** on OneDrive Settings signs the account out and forgets it on this
computer. Its files stay where they are — those that were downloaded, and your own; a file that was
never downloaded is not on this computer — and nothing in OneDrive is deleted. If changes were not
sent to OneDrive yet, the window says how many before it goes on: they stay only on this computer.

## Your own app registration

KOneDrive signs in with its own app registration in Microsoft Entra. Some organizations let their
people use only apps their administrator approved, or only their own: a OneDrive of such an
organization is added with an app registration made there. Each OneDrive keeps its own
registration until it is changed; the others are not affected.

Make the registration, or ask your administrator to, in the Microsoft Entra admin center:
**Entra ID → App registrations → New registration**.

- **Name**: anything, for example `KOneDrive`.
- **Supported account types**, and what goes into **Directory (tenant) ID** in KOneDrive:
  - *Accounts in this organizational directory only*: the **Directory (tenant) ID** from the
    registration's Overview, or a domain of the organization (`contoso.onmicrosoft.com`);
  - *Accounts in any organizational directory*: `organizations`;
  - *Accounts in any organizational directory and personal Microsoft accounts*: nothing;
  - *Personal Microsoft accounts only*: `consumers`.
- **Redirect URI**: the platform **Public client/native (mobile & desktop)** (the registration's
  Authentication page calls it **Mobile and desktop applications**), the address
  `http://localhost`. KOneDrive answers on a different port each time; Microsoft ignores the port
  of a `localhost` address.
- **API permissions → Add a permission → Microsoft Graph → Delegated permissions**: `Files.Read`,
  `Files.ReadWrite`, `User.Read`, `offline_access`. `Files.ReadWrite` is asked for only for
  two-way sync. Where people may not consent to apps themselves, the administrator
  chooses **Grant admin consent**.
- No client secret and no certificate.

Copy the **Application (client) ID** from the registration's Overview, and the **Directory
(tenant) ID** if the list above says so. Then choose **Add OneDrive with Own Application…** in
the account switcher's menu, or **Sign In with Own Application…** when there is no OneDrive yet;
**Next** asks how the OneDrive should sync. From a terminal: `konedrivectl account add --mode
read-only|read-write --client-id <id> [--tenant <tenant>]`.

To change a OneDrive's registration, for example when the organization stops allowing KOneDrive's
own and gives you one of its own, choose **Change…** beside **App registration** on its
**OneDrive Settings** page. From a terminal: `konedrivectl account app-registration --client-id
<id> [--tenant <tenant>]`, or `--konedrive` to go back to KOneDrive's own. You sign in again with
the new registration, to the same OneDrive: its folder, its files and the changes not yet uploaded
stay as they are. Until that sign-in succeeds nothing changes. A sign-in to another OneDrive is
refused: another organization or another Microsoft account is a different OneDrive, added as one
more.

If Microsoft shows an error instead of its sign-in page:
- *AADSTS700016* (application not found): the client ID is wrong, or the tenant is not the
  registration's.
- *AADSTS50011* (redirect URI): `http://localhost` is missing under **Mobile and desktop
  applications**.
- *AADSTS50194*: a registration for one organization needs its tenant.
- *AADSTS9002331*: a registration for personal accounts only needs `consumers`.
- *AADSTS90002*: the tenant is misspelt.

If KOneDrive says *AADSTS7000218* (`client_secret`), the redirect URI is under **Web**: move it to
**Mobile and desktop applications**.

## Uploading changes

**Your choice, for each OneDrive.** Adding a OneDrive asks how it should sync, with neither
chosen for you. A read-only OneDrive's files cannot be changed here (a program that tries is told
the folder is read-only), so nothing can drift from OneDrive by accident.

Choose **Two-way sync** as you add it, and its sign-in asks for permission to change your files;
or turn it on later with **Two-way sync** on OneDrive Settings, and the browser opens once more for
that permission. From then on, what you add, change, move or delete in the folder is added,
changed, moved or deleted in your OneDrive. If Microsoft does not give that permission, for
example because your organization does not allow it, the OneDrive stays read-only and Status says
why.

- **What goes up**: new files and folders, edits, renames, moves and deletes. A changed file goes
  up a couple of seconds after the last change, once no program has it open for writing. Status
  counts what is waiting; Dolphin shows an emblem on each.
- **Changed on both sides**: both are kept. OneDrive's version keeps the name, and yours stays
  beside it as `Report-<computer name>.docx` and goes up under that name. Issues lists it under
  **Kept Both Versions**.
- **What stays on this computer**, listed on Issues under **Can't Upload**: a file whose name
  OneDrive refuses (rename it to upload it), a file larger than OneDrive takes, and, while OneDrive
  is full, every file with new content. Editors' temporary files stay too; the list of such names is
  on OneDrive Settings ("Never uploaded").
- **What the folder does not take**: symbolic and hard links, device files, pipes and sockets.
  OneDrive holds none of them.
- **Moving a file out of the folder** removes it in OneDrive. The file is copied to where it
  goes first, so one that was not downloaded is downloaded on the way.

### Removing files

A file or folder removed here is removed in OneDrive, and goes to **OneDrive's recycle bin**.

- **There is no trash on this computer for the sync folder**, and no question before a large
  removal: removing a folder with a thousand files removes them in OneDrive.
- **To get something back**, open the recycle bin in OneDrive on the web and restore it there; it
  appears in the folder again.
- **"Move to Trash" in Dolphin** asks whether to delete instead, and then deletes. Nothing is
  downloaded and nothing lands in the trash of your home directory. Shift+Delete deletes without
  the detour.
- **A folder that will not go.** A folder that holds in OneDrive something this computer cannot
  show (Issues lists it under **Can't Be Shown in the Folder**) cannot be removed here: removing
  it fails with "directory not empty", though it looks empty. The files shown in it are removed as
  you asked. A notification and Status's History name the folder; remove it in OneDrive on the
  web.

### Turning uploading off

Turning **Two-way sync** off does not drop what is still to be sent.

- **Nothing waiting**: the folder is read-only again at once.
- **Changes still to send**: the account sends them first and then switches by itself. OneDrive
  Settings says **Switching to read-only: 3 changes still to send** meanwhile.
- **Switch Now** there switches at once. What is not sent stays on this computer as it is, and is
  sent when two-way sync is turned on again.
- **Keep Two-Way Sync** leaves it on.

The wish survives a restart of the service.

## Using another folder

**Use Another Folder…** on OneDrive Settings stops keeping the folder in step, and Status then has
**Choose Folder…** for another empty one. The old folder becomes a plain folder again: the files that were downloaded
and your own stay in it, and can be changed; files that were never downloaded are not in it.
Nothing in OneDrive is deleted.

If changes were not sent to OneDrive yet, the window says how many before it goes on. Leaving the
folder then leaves them as plain local files, and they are not sent.

If the OneDrive folder itself is moved, renamed or deleted while the service is not running,
KOneDrive stops syncing that account, and Status says why, with **Try Again**. Move the folder back
and try again, or choose **Use Another Folder…** right there: the old one is forgotten once you
picked the new one.

## While the service was not running

What you do in the folder while the service is stopped is not followed as you did it. The folder
is locked then, to keep that from happening by mistake. If it is changed anyway:

- a new file, and a file whose content you changed, is uploaded once the service runs and
  uploading is on;
- a file of OneDrive that you moved is a new file at its new place, and the file is shown again
  at its old place;
- a file of OneDrive that you removed is shown again, not downloaded. Nothing is removed in
  OneDrive.

To move or remove something in OneDrive, do it while the service runs.

## Upgrading and removing

- **Upgrading** is the same install command with the newer packages. The service and the window
  restart by themselves. While the service restarts, the folder shows only the files that are on
  this computer, and a program reading a file in it gets an error: close programs that have files
  of the folder open first.
- **Removing**: first **Disconnect This OneDrive…** for every account, then both packages:
  `sudo apt remove konedrive konedrive-kde`, `sudo zypper remove konedrive konedrive-kde` or
  `sudo dnf remove konedrive konedrive-kde`; where only `konedrive` is installed (Debian 12, or
  without Dolphin), `konedrive` alone. A folder still registered when the package goes stays
  locked, and shows only the files that are on this computer.

## Troubleshooting

- The service's log: `journalctl --user -u konedrived -f`; more detail with
  `systemctl --user edit konedrived` →
  `Environment=RUST_LOG=konedrived=debug,konedrive_graph=debug,konedrive_tree=debug`.
- **Every file in the folder fails with "Transport endpoint is not connected".** The service
  ended without taking its folder off. Start it again (`systemctl --user start konedrived`): it
  clears the folder and serves it again.
- **The folder stopped by itself.** After a fault the service takes the folder down, shows the
  cause on Status and starts it again by itself: after 1 minute, then 5, then 30, then every hour.
  **Try Again** there tries at once.
- Files: `~/.config/konedrive/config.toml` (each account with its name, its folder and, when it
  has one, its own app registration; `config.toml.v1` is the single-account file it was migrated from, if any). Each
  account's state is in `~/.local/state/konedrive/accounts/<id>/`: `account.json` (cached name
  and quota) and `fuse.sqlite` (the items of the drive, the pins, the activity log and the
  conflicts). That file can be lost without losing a file: it is made again from OneDrive and
  the folder, but the pins and the activity log start empty. Each account's refresh token is in
  the secret store (KWallet on Plasma, GNOME Keyring on GNOME), under `KOneDrive: <email>`, and
  never leaves it (see SECURITY.md).
