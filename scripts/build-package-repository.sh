#!/bin/sh
# Builds KOneDrive's package repository: the site the release publishes on GitHub Pages
# (.github/workflows/release.yml, docs/design/packaging.md §6). It holds an rpm-md repository for
# Fedora and openSUSE and an apt repository for Debian and Ubuntu, each of both architectures,
# signed with the one secret key of the GnuPG keyring ($GNUPGHOME).
#
#     scripts/build-package-repository.sh URL SITE NEW [EARLIER...]
#
# URL is the address the site is published at, written into the files that add the repository.
# SITE is made anew. NEW holds this build's packages, whose RPMs are signed here. Each EARLIER
# holds packages of earlier releases as their release pages have them, signed already. The .rpm
# and .deb files are taken from anywhere below each directory. What SITE holds:
#
#   konedrive.asc              the public key
#   rpm/konedrive.repo         what `dnf config-manager addrepo` and `zypper addrepo` add
#   rpm/*.rpm, rpm/repodata/   createrepo_c's metadata; repomd.xml.asc is its signature
#   deb/konedrive.sources      what /etc/apt/sources.list.d takes (deb822)
#   deb/pool/main/*.deb
#   deb/dists/stable/          Release, signed as InRelease and Release.gpg, and the Packages
#                              index of main for amd64 and arm64, under by-hash/ too
#
# The apt indexes are also kept under their hashes (Acquire-By-Hash). GitHub Pages lets a cache
# keep a file for 10 minutes, so for those minutes a client may read either site's InRelease:
#
#   - the new one names the new indexes by hash, so no older copy under an unchanged name is read;
#   - the published one names the indexes it was made with, which this site keeps beside its own:
#     they are fetched from URL, each checked against its hash. Without them (the first publish,
#     the site out of reach) the site is built all the same, and the log says so.
#
# Every index the new Release names is checked to be there by its hash, and the build stops if one
# is not.
#
# Needs gpg, rpmsign (rpm), createrepo_c, apt-ftparchive (apt-utils) and curl: the release workflow
# runs it on Debian 13.
set -eu

url=${1:?usage: $0 URL SITE NEW [EARLIER...]}
site=${2:?usage: $0 URL SITE NEW [EARLIER...]}
new=${3:?usage: $0 URL SITE NEW [EARLIER...]}
shift 3

# The key: the keyring's one secret key.
keys=$(gpg --batch --with-colons --list-secret-keys | grep -c '^sec:' || true)
if [ "$keys" != 1 ]; then
    echo "the keyring has $keys secret keys; the repository is signed with exactly one" >&2
    exit 1
fi
key=$(gpg --batch --with-colons --list-secret-keys | awk -F: '/^fpr:/ { print $10; exit }')
sign() {
    gpg --batch --yes --local-user "$key" "$@"
}

rm -rf "$site"
mkdir -p "$site/rpm" "$site/deb/pool/main"
gpg --batch --armor --export "$key" >"$site/konedrive.asc"

# This build's RPMs, signed, then the earlier releases' beside them, as they are. Each name holds
# its version, so none replaces another.
find "$new" -name '*.rpm' -exec cp -t "$site/rpm" {} +
signed=$(find "$site/rpm" -name '*.rpm')
[ -n "$signed" ] || { echo "no RPM in $new" >&2; exit 1; }
# shellcheck disable=SC2086 # $signed is a list of paths this script made, without spaces
rpmsign --addsign --define "_gpg_name $key" $signed
for earlier in "$@"; do
    find "$earlier" -name '*.rpm' -exec cp -t "$site/rpm" {} +
done
createrepo_c --quiet "$site/rpm"
sign --armor --detach-sign --output "$site/rpm/repodata/repomd.xml.asc" "$site/rpm/repodata/repomd.xml"
# dnf reads pkg_gpgcheck, and zypper both: the packages are checked even though the metadata is
# signed too. The metadata is looked at again after 6 hours, as Fedora's updates are.
cat >"$site/rpm/konedrive.repo" <<EOF
[konedrive]
name=KOneDrive
baseurl=$url/rpm/
enabled=1
gpgcheck=1
pkg_gpgcheck=1
repo_gpgcheck=1
gpgkey=$url/konedrive.asc
metadata_expire=6h
EOF

for dir in "$new" "$@"; do
    find "$dir" -name '*.deb' -exec cp -t "$site/deb/pool/main" {} +
done
[ -n "$(find "$site/deb/pool/main" -name '*.deb')" ] || { echo "no .deb in $new" >&2; exit 1; }
dists=$site/deb/dists/stable
for arch in amd64 arm64; do
    index=$dists/main/binary-$arch
    mkdir -p "$index"
    (cd "$site/deb" && apt-ftparchive --arch "$arch" packages pool/main) >"$index/Packages"
    gzip -9n --keep "$index/Packages"
done
# Written beside dists/stable first, so that the Release being written is not listed in itself.
apt-ftparchive \
    -o APT::FTPArchive::DoByHash=true \
    -o APT::FTPArchive::Release::Origin=KOneDrive \
    -o APT::FTPArchive::Release::Label=KOneDrive \
    -o APT::FTPArchive::Release::Suite=stable \
    -o APT::FTPArchive::Release::Codename=stable \
    -o "APT::FTPArchive::Release::Architectures=amd64 arm64" \
    -o APT::FTPArchive::Release::Components=main \
    -o "APT::FTPArchive::Release::Description=KOneDrive, the OneDrive client with files on demand" \
    release "$dists" >"$site/deb/Release"
mv "$site/deb/Release" "$dists/Release"
sign --clearsign --output "$dists/InRelease" "$dists/Release"
sign --armor --detach-sign --output "$dists/Release.gpg" "$dists/Release"

# The indexes a Release or an InRelease names, as "TYPE HASH PATH" lines: the Packages indexes of
# main, by the hashes by-hash keeps them under.
indexes() {
    awk '/^[^ ]/ { type = ""; if ($1 == "SHA256:" || $1 == "SHA512:") type = substr($1, 1, length($1) - 1); next }
        type != "" { print type, $1, $3 }' "$1" |
        grep -E '^SHA(256|512) [0-9a-f]+ main/binary-[a-z0-9]+/Packages(\.gz)?$' || true
}

file_hash() {
    case $1 in
        SHA256) sha256sum <"$2" | cut -d ' ' -f 1 ;;
        SHA512) sha512sum <"$2" | cut -d ' ' -f 1 ;;
    esac
}

# The indexes the published site's InRelease names, beside the new ones (above).
published=$(mktemp -d)
if curl -fsS --max-time 60 -o "$published/InRelease" "$url/deb/dists/stable/InRelease" 2>"$published/error"; then
    indexes "$published/InRelease" >"$published/list"
    kept=0
    lost=0
    while read -r type hash path; do
        index=$(dirname "$path")/by-hash/$type/$hash
        [ ! -f "$dists/$index" ] || continue
        if curl -fsS --max-time 60 -o "$published/index" "$url/deb/dists/stable/$index" 2>/dev/null &&
            [ "$(file_hash "$type" "$published/index")" = "$hash" ]; then
            mkdir -p "$(dirname "$dists/$index")"
            mv "$published/index" "$dists/$index"
            kept=$((kept + 1))
        else
            lost=$((lost + 1))
        fi
    done <"$published/list"
    echo "Kept $kept indexes of the published site beside the new ones; $lost could not be fetched."
else
    echo "Kept no index of the published site: its InRelease could not be read ($(cat "$published/error"))."
fi
rm -rf "$published"

# Every index the new Release names is there by its hash.
named=$(indexes "$dists/Release")
[ -n "$named" ] || { echo "$dists/Release names no index" >&2; exit 1; }
echo "$named" | while read -r type hash path; do
    if [ ! -f "$dists/$(dirname "$path")/by-hash/$type/$hash" ]; then
        echo "$path is not under by-hash/$type/$hash, which the Release names" >&2
        exit 1
    fi
done

cat >"$site/deb/konedrive.sources" <<EOF
Types: deb
URIs: $url/deb
Suites: stable
Components: main
Signed-By: /etc/apt/keyrings/konedrive.asc
EOF

echo "Built the package repository for $url in $site, signed with $key:"
find "$site" -type f \( -name '*.rpm' -o -name '*.deb' \) -printf '%P\n' | sort
