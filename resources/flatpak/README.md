# Dashtext for Linux x86_64

Download the [Flatpak](https://github.com/phren0logy/dashtext/releases/download/v0.10.0/io.github.phren0logy.Dashtext.flatpak) and [SHA256SUMS](https://github.com/phren0logy/dashtext/releases/download/v0.10.0/SHA256SUMS) from the same release. With Flatpak installed, run these commands in the download folder. Proceed only if the checksum passes.

```sh
grep -F '  ./io.github.phren0logy.Dashtext.flatpak' SHA256SUMS | sha256sum -c -
flatpak install --user ./io.github.phren0logy.Dashtext.flatpak
flatpak run io.github.phren0logy.Dashtext
```

Dashtext is distributed on GitHub. Flatpak can fetch the Freedesktop 26.08 runtime from Flathub. To update the app, quit Dashtext and install the newer bundle from [Releases](https://github.com/phren0logy/dashtext/releases).

The sandbox keeps a separate library at `~/.var/app/io.github.phren0logy.Dashtext/data/dashtext/library.db`. Use Markdown export and import to copy drafts between builds. Back up the library before upgrading.

The app has no network or general home folder access. Use the native package for Tailscale sync, browser capture, Omarchy integration or actions that rely on host commands.

## Build from source

Install Flatpak, flatpak-builder and Cargo. With the Flathub remote configured, run these commands from the checkout.

```sh
flatpak install --user flathub org.freedesktop.Platform//26.08 org.freedesktop.Sdk//26.08 org.freedesktop.Sdk.Extension.rust-stable//26.08
tools/package-flatpak
flatpak install --user target/flatpak/io.github.phren0logy.Dashtext.flatpak
flatpak run io.github.phren0logy.Dashtext capture
```

Cargo downloads the locked dependencies first. The build then runs offline. To request desktop shortcuts, run `flatpak run io.github.phren0logy.Dashtext shortcuts` and leave it running.

## Prepare a release

From the tagged source, run `tools/package-flatpak` and test the resulting bundle as described below. Include `io.github.phren0logy.Dashtext.flatpak` alongside the other GitHub release assets before generating `SHA256SUMS`. Check that the public download installs and opens. Update the versioned links here and in the main README.

Run `tools/package-flatpak --prepare-flathub` with Python 3.11 or later and GNU tar. It writes a source archive with dependencies and a manifest with its SHA-256 checksum to `target/flatpak`. The manifest expects the archive on the matching GitHub release. The command uploads nothing. Test the manifest against the published archive before submitting it.

## Validate locally

Run `just test-release` with Python 3.11 or later, AppStream (`appstreamcli`) and desktop-file-utils. It checks the sandbox permissions, frozen build, installed app IDs, desktop entry, release metadata and screenshot dimensions offline. It also checks the unsigned browser packages.

After preparing the archive, run `DASHTEXT_FLATHUB_DIR=target/flatpak just test-release`. This checks the generated manifest, release URL, SHA-256 and vendor configuration. It compares the packaged Dashtext and tailnet-sync sources, licenses, Cargo manifests, lockfiles and Flatpak metadata with the checkout. No runtime or SDK is needed for these checks. A full sandbox build still requires flatpak-builder.

## Verify the published release

From the matching checkout, point both checks at the complete local release directory. For v0.10.0 this downloads about 200 MiB from public GitHub endpoints. It needs no account and writes nothing to the release.

```sh
release=target/release-arch/dashtext-omarchy-0.10.0
DASHTEXT_RELEASE_DIR="$release" DASHTEXT_FLATHUB_DIR="$release" just test-release
```

The public check compares the GitHub asset list with every top-level file in the local directory. It verifies the local `SHA256SUMS` and hashes every download, including the checksum file. Use the original trusted build output. This checks consistency with that build and does not establish publisher identity.

Before submitting to Flathub, build the downloaded JSON manifest with flatpak-builder against the published source URL, lint the manifest and resulting repository, and test a bundle from that build as described below.
For the repository lint check, build with `--compose-url-policy=full --mirror-screenshots-url=https://dl.flathub.org/media`. This gives the generated AppStream metadata the absolute screenshot URLs expected by Flathub.

## Test an installed bundle

Run as an unprivileged user with Flatpak, OSTree, Python 3, Sway (including swaymsg), wtype and the Freedesktop 26.08 runtime with Mesa installed. The test uses the user runtime if available, otherwise the system runtime. No running desktop or network connection is needed.

```sh
bundle=target/flatpak/io.github.phren0logy.Dashtext.flatpak
tools/test-flatpak "$bundle"
tools/test-flatpak --previous /path/to/previous.flatpak "$bundle"
```

Each run imports trusted local bundles into a temporary repository and uses a disposable home, Flatpak user installation and headless Wayland session. The test creates an Inbox draft, runs `flatpak update`, checks that the installed commit changed and verifies that the same draft ID and title survived. With one bundle it creates a second commit of the same build. Supply an older bundle from the same branch to exercise a version upgrade.

The test checks permissions before and after the update, including a separate network namespace and an inaccessible home file. It opens the updated Inbox, invokes Quick Capture from a second process, saves with Ctrl+Enter, quits with Ctrl+Q and checks the saved draft on a fresh launch.
