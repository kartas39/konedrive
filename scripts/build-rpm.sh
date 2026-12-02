#!/bin/sh
# Builds the RPM packages from the committed tree (HEAD), as yourself: no root.
#
#     scripts/build-rpm.sh                   # both binary packages and the source RPM
#     scripts/build-rpm.sh --sources-only    # only the two source tarballs
#     scripts/build-rpm.sh --version X.Y.Z   # a release (the release workflow): X.Y.Z must be
#                                            # the version in Cargo.toml
#     scripts/build-rpm.sh --dev-tools       # a local development package: its daemon
#                                            # serves the token export
#
# Everything lands under target/rpm/ in this repository (rpmbuild's _topdir);
# the RPMs are listed at the end. Needs rpmbuild (`sudo dnf install rpm-build`)
# and the spec's build dependencies (`sudo dnf builddep packaging/rpm/konedrive.spec`).
# Uncommitted changes are not packaged.
# A maintainer can bundle one shared registration for every user with
# KONEDRIVE_CLIENT_ID and, optionally, KONEDRIVE_OAUTH_TENANT (common by default).
# Those public values are written into the source tarball as well as the binary build.
#
# The version: Cargo.toml's (scripts/version.sh). Without --version, a local
# build's, such as 0.1.2~dev.57 (57 commits in HEAD's history), which the
# release 0.1.2 upgrades. It is written into the build's copies of Cargo.toml,
# Cargo.lock and the spec, with HEAD's hash; the version in the spec in git is
# a placeholder (docs/releasing.md).
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
spec="$root/packaging/rpm/konedrive.spec"
top="$root/target/rpm"
. "$root/scripts/version.sh"

sources_only=no
version=
dev_tools=no
local_build=no
while [ $# -gt 0 ]; do
    case $1 in
        --sources-only) sources_only=yes ;;
        --dev-tools) dev_tools=yes ;;
        --version)
            [ $# -ge 2 ] || { echo "--version needs a version, X.Y.Z" >&2; exit 2; }
            version=$2
            shift
            ;;
        *) echo "unknown argument: $1 (see the top of this script)" >&2; exit 2 ;;
    esac
    shift
done

if [ "$sources_only" = no ] && ! command -v rpmbuild >/dev/null 2>&1; then
    echo "rpmbuild is not installed: sudo dnf install rpm-build" >&2
    exit 1
fi

if [ -n "$version" ] && [ "$dev_tools" = yes ]; then
    echo "--dev-tools is for a local build, never a release's (--version)" >&2
    exit 2
fi

if [ -n "$version" ]; then
    if ! echo "$version" | grep -qx '[0-9][0-9]*\.[0-9][0-9]*\.[0-9][0-9]*'; then
        echo "--version takes a release's version, X.Y.Z, not '$version'" >&2
        exit 2
    fi
    konedrive_check_release_version "$root" "$version" || exit 2
else
    version=$(konedrive_local_version "$root")
    local_build=yes
fi
# RPM's form (`~` for a local build) and Cargo's (`-`), which is also the one
# the window, the daemon and konedrivectl show.
cargo_version=$(konedrive_cargo_version "$version")
commit=$(konedrive_commit "$root")
name=konedrive-$version

# Refuse invalid shared registration settings before replacing any build output.
if [ -n "${KONEDRIVE_CLIENT_ID:-}" ]; then
    sh "$root/scripts/oauth-defaults.sh" validate "$KONEDRIVE_CLIENT_ID" "${KONEDRIVE_OAUTH_TENANT:-common}"
elif [ -n "${KONEDRIVE_OAUTH_TENANT:-}" ]; then
    echo "KONEDRIVE_OAUTH_TENANT requires KONEDRIVE_CLIENT_ID" >&2
    exit 2
fi

if [ -n "$(git -C "$root" status --porcelain --untracked-files=no)" ]; then
    echo "note: the working tree has uncommitted changes; only what HEAD holds is packaged." >&2
fi

# Start from nothing, so that the output directories hold only this build.
rm -rf "$top"
mkdir -p "$top/SOURCES" "$top/SPECS" "$top/tree" "$top/vendor-stage"

# The committed tree, with the version written into its copies of Cargo.toml,
# Cargo.lock (every package without a source: the workspace's own) and the
# spec (Version:, the commit and build_version globals its %build hands to
# Cargo and CMake, and a changelog entry above the others, dated with HEAD's
# commit, in the name of the spec's newest entry). The build stops if a line
# it expects is not there.
tree="$top/tree/$name"
git -C "$root" archive --format=tar --prefix="$name/" HEAD | tar -xf - -C "$top/tree"

# The bundled defaults live in Source0: rebuilding a source RPM keeps the same identity
# without depending on the original builder's environment or GitHub variables.
if [ -n "${KONEDRIVE_CLIENT_ID:-}" ]; then
    sh "$tree/scripts/oauth-defaults.sh" write "$tree" "$KONEDRIVE_CLIENT_ID" "${KONEDRIVE_OAUTH_TENANT:-common}"
fi

# The version the workspace's packages have in git: only they take the build's version in
# Cargo.lock. A package with no source that is not the workspace's (vendor/fuser) keeps its own.
git_version=$(sed -n '/^\[workspace\.package\]$/,/^\[/s/^version = "\(.*\)"$/\1/p' "$tree/Cargo.toml")
[ -n "$git_version" ]
sed -i '/^\[workspace\.package\]$/,/^\[/s/^version = ".*"$/version = "'"$cargo_version"'"/' "$tree/Cargo.toml"
sed -n '/^\[workspace\.package\]$/,/^\[/p' "$tree/Cargo.toml" | grep -qx "version = \"$cargo_version\""

awk -v v="$cargo_version" -v git="$git_version" '
    function flush(   i) {
        for (i = 1; i <= n; i++) {
            if (package && !source && buf[i] == "version = \"" git "\"") buf[i] = "version = \"" v "\""
            print buf[i]
        }
        n = 0; package = 0; source = 0
    }
    /^$/ { flush(); print; next }
    { buf[++n] = $0 }
    $0 == "[[package]]" { package = 1 }
    /^source = / { source = 1 }
    END { flush() }' "$tree/Cargo.lock" >"$top/Cargo.lock"
mv "$top/Cargo.lock" "$tree/Cargo.lock"
grep -A1 -x 'name = "konedrived"' "$tree/Cargo.lock" | grep -qx "version = \"$cargo_version\""

packager=$(sed -n '/^%changelog$/,$s/^\* [A-Z][a-z][a-z] [A-Z][a-z][a-z] [0-9][0-9]* [0-9][0-9]* \(.*\) - .*$/\1/p' "$spec" | head -n 1)
[ -n "$packager" ] || { echo "no changelog entry to take the packager from in $spec" >&2; exit 1; }
date=$(LC_ALL=C TZ=UTC git -C "$root" log -1 --format=%cd --date='format-local:%a %b %d %Y' HEAD)
sha=$(git -C "$root" rev-parse --short=7 HEAD)
awk -v version="$version" -v entry="* $date $packager - $version-1" -v sha="$sha" \
    -v commit="$commit" -v shown="$cargo_version" '
    /^Version:/ { sub(/[^ ]+$/, version); print; next }
    /^%global commit / { print "%global commit " commit; next }
    /^%global build_version / { print "%global build_version " shown; next }
    /^%changelog$/ { print; print entry; print "- Built from commit " sha "."; print ""; next }
    { print }' "$spec" >"$top/SPECS/konedrive.spec"
grep -qx "Version: *$version" "$top/SPECS/konedrive.spec"
grep -qx "%global commit $commit" "$top/SPECS/konedrive.spec"
grep -qx "%global build_version $cargo_version" "$top/SPECS/konedrive.spec"
cp "$top/SPECS/konedrive.spec" "$tree/packaging/rpm/konedrive.spec"

# Source0: that tree.
tar -czf "$top/SOURCES/$name.tar.gz" -C "$top/tree" "$name"

# Source1: the crates of that tree's Cargo.lock, and the configuration that
# `cargo vendor` prints to use them, saved as .cargo/config.toml. --locked
# also stops the build if the rewritten lock file does not fit Cargo.toml.
stage="$top/vendor-stage"
mkdir -p "$stage/.cargo"
# The directory is crates-io, not vendor: the tree has a vendor/ of its own (vendor/fuser, a
# path dependency), which a directory source must not hold.
(cd "$stage" && cargo vendor --locked --manifest-path "$tree/Cargo.toml" crates-io) >"$stage/.cargo/config.toml"
tar -czf "$top/SOURCES/$name-vendor.tar.gz" -C "$stage" crates-io .cargo
rm -rf "$stage" "$top/tree"

if [ "$sources_only" = yes ]; then
    echo "Source tarballs ($version):"
    ls -1 "$top/SOURCES/$name.tar.gz" "$top/SOURCES/$name-vendor.tar.gz"
    exit 0
fi

with=
[ "$dev_tools" = yes ] && with="--with dev_tools"
# A release's build compiles everything anew, in its build directory. A local build keeps
# Cargo's output beside target/rpm (which every build removes), so that only what changed is
# compiled again.
cargo_target=target
[ "$local_build" = yes ] && cargo_target="$root/target/rpm-cargo"
# shellcheck disable=SC2086 # $with is empty or two words
rpmbuild -ba --define "_topdir $top" --define "cargo_target $cargo_target" $with "$top/SPECS/konedrive.spec"

echo
echo "Built ($version$([ "$dev_tools" = yes ] && echo ", with dev-tools")):"
find "$top/RPMS" "$top/SRPMS" -name '*.rpm' | sort
echo
echo "Install both packages (see docs/user-guide.md, \"Install\"):"
echo "    sudo dnf install $top/RPMS/*/konedrive-*$version-*.rpm"
