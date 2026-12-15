# Arch release checks

The package keeps the application ID, data directory and executable compatible with upstream. Only install one package at a time. Back up the library before moving between builds. A build with an older schema cannot open a newer database.

## Local builds

Run `just package-arch` to build this checkout without installing anything. Run `just release-arch` from a clean commit for the source archive, Arch package, AUR metadata and SHA-256 checksums. The release recipe excludes untracked files. Inspect the contents with `bsdtar -tf` and check the extracted binary with `just test-wayland /path/to/usr/bin/dashtext`.

For older GPUI libraries, use `dashtext verify /path/to/library.db` first. Run `dashtext restore /path/to/library.db --to /path/to/new.db` to upgrade an isolated copy and remove API credentials. Keep the original until the upgrade is verified. A 0.3 Tauri database is unsupported.

## Distribution

Keep the workspace, lockfile, browser manifest, PKGBUILD and documentation versions aligned. On the fork, enable GitHub Actions if disabled. Run the Arch workflow manually to build artifacts without publishing. A pushed version tag matching the package version also prepares a draft GitHub release. Review the build and checksums before publishing. The upstream signing workflow is separate.

The release includes a standalone Omarchy plugin Git bundle and tarball. Use a tag that matches the workspace version. To offer an early build, mark its draft as a GitHub prerelease before publishing. Promote those same artifacts to stable by clearing the prerelease flag after testing. Give changed builds a new version. The updater compares numeric version and package revision, ignores drafts and includes prereleases only with `--channel beta`. It requires Python 3.11 or newer and a GitHub SHA-256 asset digest. This check relies on the integrity of the fork’s release account.

## Omarchy package pilot

This x86-64 build is a downstream pilot. A GitHub release, AUR listing or local pass does not put it in the Omarchy repositories or default install.

From the project root on Arch, inspect a package without installing it. The second command also uses a trusted [omarchy-pkgs](https://github.com/omacom/omarchy-pkgs#contribute-a-package) checkout, Python 3.14+, jq, makepkg and the matching source tarball beside the package.

```sh
release=target/release-arch/dashtext-omarchy-0.13.2
tools/test-omarchy-package "$release"/*.pkg.tar.zst
OMARCHY_PKGS_DIR=../omarchy-pkgs tools/test-omarchy-package "$release"/*.pkg.tar.zst
```

The published recipes are packed separately. With the release path set above, verify and extract them into a fresh folder before using the upstream tooling.

```sh
recipes=$(mktemp -d)
( cd "$release" && grep -F "  ./${release##*/}-aur.tar.gz" SHA256SUMS | sha256sum -c - && tar -xzf "${release##*/}-aur.tar.gz" -C "$recipes" )
```

For an upstream candidate, copy `$recipes/dashtext-omarchy/PKGBUILD` to `pkgbuilds/dashtext-omarchy/PKGBUILD` in a separate omarchy-pkgs checkout and place `resources/arch/package.json` alongside it as `.omarchy/package.json`. The checkout-only recipe uses `$startdir` and fails upstream hygiene checks. Verify the source checksum against the published stable release. The [release watch](https://github.com/omacom/omarchy-pkgs/blob/master/docs/upstream-sources.md) skips drafts and prereleases.

From that checkout run `bin/release-owners dashtext-omarchy`, `python helpers/upstream-watch.py check pkgbuilds/dashtext-omarchy` and `bin/build --package dashtext-omarchy`. A dry run only plans the build. Official distribution requires upstream review, CI, merge and publication to edge, followed by promotion to rc and stable.

## Preview AUR packages

The source package `dashtext-omarchy` compiles the tagged source with the locked Rust dependencies. The prebuilt package `dashtext-omarchy-bin` extracts the x86-64 Arch release. Both provide `dashtext` and share its data directory. Install only one.

Use the latest stable release tag in place of `v0.13.2` when a newer version ships. The **AUR recipes** workflow verifies both downloads against GitHub’s SHA-256 digests and uploads the recipes as an artifact. With `build=true`, it also builds and installs each package in isolated Arch environments. Manual runs never publish.

```sh
gh workflow run aur.yml --ref omarchy -f tag=v0.13.2 -f build=true
```

To run the same checks locally on Arch, install Python 3.11 or later, Git, `base-devel` and Docker. Start with an empty or absent output directory.

```sh
tools/aur-recipes v0.13.2 target/aur-preview
tools/test-aur-build target/aur-preview/dashtext-omarchy
tools/test-aur-build target/aur-preview/dashtext-omarchy-bin
```

For a prerelease only, prefix the first command with `AUR_ALLOW_PRERELEASE=1`.

Each directory contains `PKGBUILD`, `.SRCINFO` and `LICENSE`. The release build uses the same generator with local assets before upload. Preview again from GitHub to verify the published files. Run `python3 tools/test-aur.py` for local metadata and digest checks. With `python-yaml` installed, `python3 tools/test-aur-publish.py` exercises the publishing step against two disposable Git repositories with network protocols disabled.

## First AUR submission

Once account registration reopens, check that both package names are available or owned by the publishing account. Run the full preview above against the latest stable release. Review each `PKGBUILD` and `.SRCINFO`, then follow the [ArchWiki submission steps](https://wiki.archlinux.org/title/AUR_submission_guidelines) for each package. Verify both listings and install each package in a separate clean Arch environment.

## Automate later releases

Automatic publishing is off by default. Enabling it applies to future stable releases. Never move a published tag to trigger automation.

1. Register a dedicated Ed25519 public key with the AUR account. Keep its private key out of the repository. Check the pinned AUR host key in the workflow against the [published fingerprint](https://aur.archlinux.org/).
2. Create the GitHub environment `aur` with required reviewers and restrict deployments to trusted release tags. Protect release tags and the default branch. Store the dedicated noninteractive private key as the environment secret `AUR_SSH_PRIVATE_KEY`. Set environment variables `AUR_GIT_NAME` and `AUR_GIT_EMAIL` to the identity intended for public commits.
3. Set the repository variable `AUR_PUBLISH_ENABLED` to `true` only when ready. Remove it to disable future publishing.

On a stable release, both validation jobs must pass before the environment can publish. The publishing job reads the generated files without running their contents. It checks both repositories before pushing, skips unchanged commits and rejects downgrades or changes without a version bump. The two pushes are independent. If the second fails, correct the cause and rerun the failed job. The first repository will be skipped if unchanged.
