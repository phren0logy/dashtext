# Arch release checks

The package keeps the application ID, data directory and executable compatible with upstream. Only install one package at a time. Back up the library before moving between builds. A build with an older schema cannot open a newer database.

## Local builds

Run `just package-arch` to build this checkout without installing anything. Run `just release-arch` from a clean commit for the source archive, Arch package, AUR metadata and SHA-256 checksums. The release recipe excludes untracked files. Inspect the contents with `bsdtar -tf` and check the extracted binary with `just test-wayland /path/to/usr/bin/dashtext`.

For older GPUI libraries, use `dashtext verify /path/to/library.db` first. Run `dashtext restore /path/to/library.db --to /path/to/new.db` to upgrade an isolated copy and remove API credentials. Keep the original until the upgrade is verified. A 0.3 Tauri database is unsupported.

## Distribution

Keep the workspace, lockfile, browser manifest, PKGBUILD and documentation versions aligned. On the fork, enable GitHub Actions if disabled. Run the Arch workflow manually to build artifacts without publishing. A pushed version tag matching the package version also prepares a draft GitHub release. Review the build and checksums before publishing. The upstream signing workflow is separate.

The generated AUR archive contains PKGBUILD and .SRCINFO for a source build. It expects the exact source tarball attached to the corresponding GitHub release. After publication, verify the recipe in a clean Arch environment with `makepkg --verifysource` followed by `makepkg`. Check name availability and AUR submission requirements before uploading separately. No AUR credentials are needed for a local build.

The release includes a standalone Omarchy plugin Git bundle and tarball. Use a matching version tag such as `v0.6.0`. To offer an early build, mark its draft as a GitHub prerelease before publishing. Promote those same artifacts to stable by clearing the prerelease flag after testing. Give changed builds a new version. The updater compares numeric version and package revision, ignores drafts and includes prereleases only with `--channel beta`. It requires Python 3.11 or newer and a GitHub SHA-256 asset digest. This check relies on the integrity of the fork’s release account.
