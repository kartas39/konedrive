# Releasing

A release is a pushed tag `vX.Y.Z` on `main`. The release workflow (`.github/workflows/release.yml`)
checks the tag, builds both packages as `.deb` and RPM on x86_64 and aarch64, and builds the
package repository with them, signed. It installs them from that repository in a clean container
of every supported release, publishes them on GitHub Releases, and then deploys the repository to
GitHub Pages. It runs no tests: the pull requests ran them
([developing.md](developing.md#tests)). How the packages are built:
[design/packaging.md](design/packaging.md) §2; the package repository: §6 there.

## Checklist

1. **The notes are merged.** `docs/release-notes/X.Y.Z.md` is on `main`
   ([below](#writing-release-notes)), and `version` in the root `Cargo.toml` is `X.Y.Z`.
2. **A dry run, if you want one.** Nothing requires it: the tagged run makes the same builds and
   checks, and publishes nothing when one fails. A dry run finds a failure before there is a tag
   to delete. Start it with `gh workflow run release.yml --ref main`, or on GitHub under
   **Actions → Release → Run workflow**. It builds and checks the package repository too, signed
   with a key made for the run, and deploys nothing. Its packages, and the repository as
   `github-pages`, are the run's artifacts for 90 days.
3. **Tag the commit and push the tag:**

   ```
   git fetch origin
   git tag vX.Y.Z origin/main
   git push origin vX.Y.Z
   ```

4. **Watch the run** with `gh run watch`, or on its page under **Actions**.
5. **Check that the release is published**, not a draft. It is a draft while its files upload.
   This prints `false` once it is published:

   ```
   gh release view vX.Y.Z --json isDraft --jq .isDraft
   ```

   Then check that the repository has it: `X.Y.Z-1` is among the versions this prints, within
   10 minutes of the `deploy` job:

   ```
   curl -s https://kartas39.github.io/konedrive/deb/dists/stable/main/binary-amd64/Packages | grep '^Version'
   ```

6. **Bump the version.** Open a one-line pull request that moves `version` in `Cargo.toml` from
   `X.Y.Z` to `X.Y.(Z+1)`, or to the next minor or major version. Merge nothing into `main` before
   it: a package built in between is `X.Y.Z~dev.N`, below the release, and never upgrades it.

Runs go one at a time, and a running release is never cancelled. GitHub keeps only one run
waiting: a tag pushed while another run waits replaces that run, and the replaced tag gets no
release until its run is run again. A dry run never takes a waiting release's place.

## When a run fails

The tag stays as it was pushed, and nothing is published unless every check passed. To delete a
tag:

```
git push origin :refs/tags/vX.Y.Z
git tag -d vX.Y.Z
```

- **The tag is not `v` and the version in `Cargo.toml`, or its commit is not on `main`.** Nothing
  was built. Delete the tag, then tag the right commit and push it. If the version in
  `Cargo.toml` is wrong, fix it by a pull request first.
- **A build or an install check failed outside the code** (a mirror, the network). Rerun the
  failed jobs: `gh run rerun <run id> --failed`, or **Re-run failed jobs** on the run's page.
- **The code must change.** Delete the tag, merge the fix into `main` by a pull request, and tag
  the new commit with the same version.
- **The version bump was merged before the release was published.** `main` now says the next
  version, so a fix on `main` cannot be tagged `vX.Y.Z`. Delete the tag, and release the fix as
  the next version: rename the notes to that version in the fix's pull request.
- **The `repository` job found no signing key.** The `package-signing` environment has no
  `PACKAGE_SIGNING_KEY` ([below](#the-signing-key)). Set it, then rerun the failed jobs.
- **Publishing failed.** Rerun it. A rerun replaces the files of a release that exists already,
  and publishes one left as a draft. The repository is deployed after it.
- **Deploying the repository failed.** The release is published already. Rerun the failed jobs:
  `deploy` alone runs again, with the same site.
- **`deploy` refused: a newer release is published.** A deploy replaces the whole site, so the
  run of an older tag, rerun after a newer release, deploys nothing: its site would take the newer
  release out of the repository. The repository stays as the newer release left it. Rerun a failed
  run before the next tag to avoid this.

A published version keeps its tag and its release. A fix to it is released as the next version.

## The signing key

The packages and the repository are signed with a key made for KOneDrive's packages alone
([design/packaging.md](design/packaging.md) §6): RSA 4096, for signing only, with no expiry, named
`KOneDrive packages`, with the fingerprint `145E 4B52 8FDC 2ED9 8ADF 58EE C379 20A8 9213 8E88`.
The user guide and the README show that fingerprint.

- **In GitHub:** the private key, armored and with no passphrase, is the secret
  `PACKAGE_SIGNING_KEY` of the environment `package-signing`. That environment admits only tags
  `v*`, so only a release's run reads the key; a branch's run cannot, even with its workflow
  changed. The repository's owner keeps the private key and its revocation certificate outside
  GitHub.
- **What the release needs set in GitHub:** Pages built by **GitHub Actions**; the
  `github-pages` environment admits `main` and tags `v*`; `package-signing` admits tags `v*`
  only.
- **A new key**, when the old one is lost, or leaked and revoked. Make it in a directory of its
  own, keep a copy of the private key and of `openpgp-revocs.d/` in it outside GitHub, and set
  the secret; then remove the directory. Write the new fingerprint into the user guide, the README
  and this section.

  ```
  export GNUPGHOME=$(mktemp -d)
  gpg --batch --pinentry-mode loopback --passphrase '' --quick-gen-key 'KOneDrive packages' rsa4096 sign never
  gpg --armor --export-secret-keys | gh secret set PACKAGE_SIGNING_KEY --env package-signing
  ```

  The next release is signed with it, and its deploy puts a site signed with it on Pages. A
  release whose deploy failed before the key change is not rerun: its site is signed with the old
  key, and a whole rerun cannot deploy again, as its run holds a Pages artifact already.

  dnf and zypper then ask each user to trust the new key, which they take from the site, and keep
  the old one too: each user removes it, on Fedora with `sudo rpmkeys --delete` and the old
  fingerprint (lowercase, no spaces), on openSUSE with `sudo rpmkeys --delete` and its last 8
  digits (lowercase). The earlier releases' RPMs, signed with it, then no longer install. On
  Debian and Ubuntu each user redoes the user guide's key steps
  ([user-guide.md](user-guide.md#install)): download the key, check its fingerprint, install it.
  The source file stays as it is.

## Writing release notes

The notes are `docs/release-notes/X.Y.Z.md` of the tagged commit; without that file, GitHub lists
the pull requests merged since the previous tag. Write them for users, in this order.
[0.3.0](release-notes/0.3.0.md) is the example.

1. One line: what the release brings.
2. The beta line: KOneDrive is a beta, so keep a copy of anything you cannot afford to lose.
3. `## New`: one line for each new feature, ending with its issue number: `(#330)`.
4. `## Fixed`: one line for each bug fixed, ending with its issue number.
5. `Install:` with a link to the user guide's "Install". Use the full GitHub address: the release
   page is not in the repository, so a relative link does not work there.
6. A line that thanks the contributors by their GitHub handle: `Thanks to @handle for … (#334).`

## The version

**One place holds it:** `version` in `[workspace.package]` of the root `Cargo.toml`. It is the
next release's version, `X.Y.Z`. The spec's `Version:` is a placeholder that
`scripts/build-rpm.sh` fills in. Only the bump after a release changes it, so feature pull
requests never touch it and can merge in any order.

**A release** is `X.Y.Z` exactly, `X.Y.Z-1` in the packages. The tag does not choose the version:
it must be `v` and the file's version. `--version X.Y.Z` of `scripts/build-rpm.sh` and
`scripts/build-deb.sh` refuses any other.

**Any other build**, such as a local package or a dry run, is `X.Y.Z~dev.N` in the packages and
`X.Y.Z-dev.N` in Cargo and on screen. `N` is the number of commits in `HEAD`'s history. `~` sorts
below the release in RPM and Debian alike, so the package managers order builds as they were made:
`0.1.1~dev.9 < 0.1.1~dev.12 < 0.1.1 < 0.1.2~dev.1`. Build packages only from `main`: a branch's
`N` can pass a later `main` build's. A plain `cargo build` shows the file's version with `-dev`.

```
scripts/version.sh release          # X.Y.Z: the file's version
scripts/version.sh local            # X.Y.Z~dev.N: any other build
scripts/version.sh commit           # HEAD's full hash
scripts/version.sh previous 0.1.2   # the tag before v0.1.2, for the release notes
```

**What is shown:** `konedrivectl --version`, `konedrived --version`, `konedrive --version` and the
daemon's `Version` and `Commit` properties show `Version 0.1.1-dev.57 · commit 5254595`. The
rule is in `crates/konedrive-dbus/build.rs`: the version is `KONEDRIVE_BUILD_VERSION` when a
package build sets it, else the file's with `-dev`. The commit is `KONEDRIVE_COMMIT` when set, else
`git rev-parse HEAD`, else `unknown`. The package builds write the version into their own copies
of `Cargo.toml`, `Cargo.lock` and the spec; nothing is committed back.
