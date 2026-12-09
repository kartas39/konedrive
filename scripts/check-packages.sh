#!/bin/sh
# Installs a build's packages where nothing was built, and checks that they work there. As root,
# in a clean container of a release: the release workflow's install job runs it in each one
# (.github/workflows/release.yml), and a podman container runs it the same way locally.
#
#     scripts/check-packages.sh DIR            # konedrive, then konedrive-kde
#     scripts/check-packages.sh DIR --no-kde   # konedrive alone: a release without KDE
#                                              # Frameworks 6 (Debian 12)
#
# DIR holds the .deb or the .rpm files. The package manager follows /etc/os-release: apt on Debian
# and Ubuntu, zypper on openSUSE, dnf on Fedora. In order, and the first failure stops it:
#
#   1. konedrive alone, as a desktop without Dolphin has it: it brings in no Qt;
#   2. konedrived and konedrivectl start (`--version`);
#   3. the window comes up hidden on a display and a bus of its own (Xvfb, dbus-run-session),
#      which needs every library it loads with dlopen; "ready" is its last line of a start
#      (crates/konedrive-window/src/program.rs);
#   4. konedrive-kde, which brings in Dolphin;
#   5. every program and plugin finds its libraries and their symbols (`ldd -r`): a plugin that
#      uses a symbol of a newer Qt or KDE Frameworks than the release's would not;
#   6. both packages are removed again, which runs their removal scripts.
set -eu

dir=$(cd "${1:?usage: $0 DIR [--no-kde]}" && pwd)
kde=yes
[ "${2-}" = --no-kde ] && kde=no

# shellcheck source=/dev/null # the release the container runs
. /etc/os-release
case " $ID ${ID_LIKE-} " in
    *" debian "* | *" ubuntu "*) family=deb ;;
    *" suse "* | *" opensuse "*) family=suse ;;
    *" fedora "*) family=fedora ;;
    *) echo "no package manager known for $ID" >&2; exit 2 ;;
esac

step() {
    echo
    echo "== $*"
}

install_packages() {
    case $family in
        deb) DEBIAN_FRONTEND=noninteractive apt-get install -y -q --no-install-recommends "$@" ;;
        suse) zypper -n install --no-recommends --allow-unsigned-rpm "$@" ;;
        fedora) dnf -y install --setopt=install_weak_deps=False "$@" ;;
    esac
}

# The package files: konedrive-kde's only when it is checked, so that DIR may hold konedrive alone.
case $family in
    deb) konedrive=$dir/$(cd "$dir" && ls konedrive_*.deb) ;;
    *) konedrive=$dir/$(cd "$dir" && ls konedrive-[0-9]*.rpm) ;;
esac
konedrive_kde=
if [ "$kde" = yes ]; then
    case $family in
        deb) konedrive_kde=$dir/$(cd "$dir" && ls konedrive-kde_*.deb) ;;
        *) konedrive_kde=$dir/$(cd "$dir" && ls konedrive-kde-*.rpm) ;;
    esac
fi

step "the tools: a session bus and a display"
case $family in
    deb)
        apt-get update -q
        install_packages dbus-daemon dbus-bin xvfb
        ;;
    suse) install_packages dbus-1-daemon dbus-1-tools xorg-x11-server-Xvfb ;;
    fedora) install_packages dbus-daemon xorg-x11-server-Xvfb ;;
esac

step "1. konedrive alone ($PRETTY_NAME)"
install_packages "$konedrive"
if ldconfig -p | grep -q 'libQt6Core\.so'; then
    echo "the konedrive package brought in Qt" >&2
    exit 1
fi

step "2. the daemon and the command line start"
konedrived --version
dbus-run-session -- konedrivectl --version

step "3. the window starts"
home=$(mktemp -d)
runtime=$(mktemp -d)
chmod 700 "$runtime"
Xvfb :99 -nolisten tcp >/dev/null 2>&1 &
xvfb=$!
for _ in $(seq 50); do
    [ -S /tmp/.X11-unix/X99 ] && break
    sleep 0.1
done
set +e
HOME=$home XDG_RUNTIME_DIR=$runtime DISPLAY=:99 \
    dbus-run-session -- timeout 30 konedrive --background >"$home/window.log" 2>&1
rc=$?
set -e
kill "$xvfb"
cat "$home/window.log"
if ! grep -q 'ready, window hidden' "$home/window.log"; then
    echo "the window did not come up (exit $rc)" >&2
    exit 1
fi

objects="/usr/bin/konedrived /usr/bin/konedrivectl /usr/bin/konedrive"
if [ "$kde" = yes ]; then
    step "4. konedrive-kde"
    install_packages "$konedrive_kde"
    case $family in
        deb) plugins=$(dpkg -L konedrive-kde | grep '\.so$') ;;
        *) plugins=$(rpm -ql konedrive-kde | grep '\.so$') ;;
    esac
    objects="$objects $plugins"
fi

step "5. the programs and plugins find their libraries"
missing=0
for object in $objects; do
    echo "-- $object"
    if ldd -r "$object" 2>&1 | grep -e 'not found' -e 'undefined symbol'; then
        missing=1
    fi
done
[ "$missing" = 0 ] || { echo "a library or a symbol is missing" >&2; exit 1; }

step "6. the packages are removed"
removed="konedrive"
[ "$kde" = yes ] && removed="konedrive-kde konedrive"
# shellcheck disable=SC2086 # $removed is a list of package names
case $family in
    deb) DEBIAN_FRONTEND=noninteractive apt-get remove -y -q $removed ;;
    suse) zypper -n remove $removed ;;
    fedora) dnf -y remove $removed ;;
esac

echo
echo "The packages install, start and are removed on $PRETTY_NAME."
