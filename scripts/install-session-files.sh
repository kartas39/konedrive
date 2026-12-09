#!/bin/sh
# Installs the files the user's session starts the programs by, for a package whose programs are
# in /usr/bin, under the directory DESTDIR (a package's root):
#
#     scripts/install-session-files.sh DESTDIR
#
#   - the user unit:            /usr/lib/systemd/user/konedrived.service
#   - the D-Bus activation file: /usr/share/dbus-1/services/org.konedrive.Daemon.service
#   - the launcher entry:        /usr/share/applications/org.konedrive.KOneDrive.desktop
#
# The RPM's %install (packaging/rpm/konedrive.spec) and scripts/build-deb.sh both use it, so that
# every package holds the same files. Those in packaging/ are the developer install's, which runs
# the programs from ~/.local/bin: each path is rewritten to /usr/bin, and the script stops if a line
# it expects has changed, so the two installs keep one set of files and cannot drift apart silently.
set -eu

destdir=${1:?usage: $0 DESTDIR}
source=$(cd "$(dirname "$0")/.." && pwd)/packaging

unit=$destdir/usr/lib/systemd/user/konedrived.service
activation=$destdir/usr/share/dbus-1/services/org.konedrive.Daemon.service
launcher=$destdir/usr/share/applications/org.konedrive.KOneDrive.desktop
mkdir -p "$(dirname "$unit")" "$(dirname "$activation")" "$(dirname "$launcher")"

sed -e 's|^ExecStart=%h/\.local/bin/konedrived$|ExecStart=/usr/bin/konedrived|' \
    -e 's|^ExecStopPost=%h/\.local/bin/konedrived --tidy$|ExecStopPost=/usr/bin/konedrived --tidy|' \
    "$source/systemd/konedrived.service" >"$unit"
grep -qx 'ExecStart=/usr/bin/konedrived' "$unit"
grep -qx 'ExecStopPost=/usr/bin/konedrived --tidy' "$unit"

sed 's|^Exec=/bin/false$|Exec=/usr/bin/konedrived|' \
    "$source/dbus/org.konedrive.Daemon.service" >"$activation"
grep -qx 'Exec=/usr/bin/konedrived' "$activation"

sed 's|^Exec=konedrive$|Exec=/usr/bin/konedrive|' \
    "$source/applications/org.konedrive.KOneDrive.desktop" >"$launcher"
grep -qx 'Exec=/usr/bin/konedrive' "$launcher"

chmod 0644 "$unit" "$activation" "$launcher"
