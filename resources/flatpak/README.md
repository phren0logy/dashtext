# Dashtext for Linux x86_64

Download the [Flatpak](https://github.com/phren0logy/dashtext/releases/download/v0.14.0/io.github.phren0logy.Dashtext.flatpak) and [SHA256SUMS](https://github.com/phren0logy/dashtext/releases/download/v0.14.0/SHA256SUMS) from the same release. With Flatpak installed, run these commands in the download folder. Proceed only if the checksum passes.

```sh
grep -F '  ./io.github.phren0logy.Dashtext.flatpak' SHA256SUMS | sha256sum -c -
flatpak install --user ./io.github.phren0logy.Dashtext.flatpak
flatpak run io.github.phren0logy.Dashtext
```

Dashtext is distributed on GitHub. Flatpak can fetch the Freedesktop 26.08 runtime from Flathub. To update the app, quit Dashtext and install the newer bundle from [Releases](https://github.com/phren0logy/dashtext/releases).

The sandbox keeps a separate library at `~/.var/app/io.github.phren0logy.Dashtext/data/dashtext/library.db`. Use Markdown export and import to copy drafts between builds. Back up the library before upgrading.

In 0.15.0, the Flatpak can open a Markdown file but cannot save it in place. Use **Save As…** to write a new file, or use the native package.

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

The Arch tag workflow owns the GitHub draft. Wait for it to finish and download its `dashtext-arch` artifact. Use the directory containing the five Arch and plugin files and their original `SHA256SUMS`. Verify the previous standalone bundle against its own release checksums. Check out the new tag and install the build and test prerequisites below, including Python 3.11 or later and GNU tar.

```sh
tools/stage-release /path/to/arch-artifact /path/to/previous.flatpak target/staged-release
(cd target/staged-release && sha256sum -c SHA256SUMS)
```

The tool verifies the Arch checksums and compares the uncompressed source archive with the tag. It builds the standalone bundle and Flathub archive from one vendored tree, builds the unsigned browser ZIPs and checks both handoffs. The disposable upgrade must move from an older version to the tag version and pass the capture and persistence checks. Only then does the tool write a combined checksum file and move the ten assets and checksums into a new directory. It never creates a release, uploads files or changes the input directories.

To reuse a trusted build, pass a fourth argument containing the bundle, generated JSON and vendored archive from `tools/package-flatpak --release /path/to/build`. The same validation and upgrade checks run. For a source-only handoff, `tools/package-flatpak --prepare-flathub` writes the archive and generated JSON to `target/flatpak`.

Before publication, the release owner should compare the five draft assets with the staged copies, add the two ZIPs, bundle, generated JSON and vendored archive to that same draft, then replace the Arch-only checksums last. Stop if the draft is already public or its files differ. Check the complete asset list and checksums before publishing. Update the versioned links here and in the main README for the new release.

## Validate locally

Run `just test-release` with Python 3.11 or later, AppStream (`appstreamcli`) and desktop-file-utils. It checks the sandbox permissions, frozen build, installed app IDs, desktop entry, release metadata and screenshot dimensions offline. It also checks the unsigned browser packages.

After preparing the archive, run `DASHTEXT_FLATHUB_DIR=target/flatpak just test-release`. This checks the generated manifest, release URL, SHA-256 and vendor configuration. It compares the packaged Dashtext and tailnet-sync sources, licenses, Cargo manifests, lockfiles and Flatpak metadata with the checkout. No runtime or SDK is needed for these checks. A full sandbox build still requires flatpak-builder.

To repeat the staging test against a complete trusted release directory from the matching tag, set `DASHTEXT_FLATHUB_DIR` to that directory and `DASHTEXT_PREVIOUS_FLATPAK` to the older bundle. Run `python3 tools/test-release.py PublishedRelease.test_stage_release`. It reconstructs disposable inputs, compares every staged asset and checks that tampered input and an existing destination are rejected.

## Verify the published release

From the matching checkout, point both checks at the complete local release directory. Once published, this downloads about 200 MiB from public GitHub endpoints. It needs no account and writes nothing to the release.

```sh
release=target/release-arch/dashtext-omarchy-0.15.0
DASHTEXT_RELEASE_DIR="$release" DASHTEXT_FLATHUB_DIR="$release" just test-release
```

The public check compares the GitHub asset list with every top-level file in the local directory. It verifies the local `SHA256SUMS` and hashes every download, including the checksum file. Use the original trusted build output. This checks consistency with that build and does not establish publisher identity.

## Flathub handoff

Use the generated release JSON to test the published archive. The checkout JSON uses a local source directory. Keep the vendored archive on the matching GitHub release and verify its SHA-256 against the release checksums.

Before submitting, check [Flathub’s requirements](https://docs.flathub.org/docs/for-app-authors/requirements#generative-ai-policy). Flathub prohibits AI assistance in manifests. Verify how the manifest was authored. If its provenance is uncertain or AI contributed to it, have a maintainer write the submission manifest independently without AI assistance and repeat the checks below with that file. Disclose any known or reasonably suspected AI-generated material in the app or packaging, identifying the affected parts and approximate extent.

With flatpak-builder-lint available, check the published archive and screenshot URLs in a fresh build directory before submitting. These commands do not submit anything.

```sh
id=io.github.phren0logy.Dashtext
manifest="$release/$id.json"
work=$(mktemp -d)
flatpak-builder-lint manifest "$manifest"
flatpak-builder --sandbox --state-dir="$work/state" --repo="$work/repo" \
    --compose-url-policy=full --mirror-screenshots-url=https://dl.flathub.org/media \
    "$work/app" "$manifest"
flatpak-builder-lint repo "$work/repo"
flatpak build-bundle "$work/repo" "$work/$id.flatpak" "$id"
tools/test-flatpak --previous /path/to/previous.flatpak --expected-version 0.15.0 "$work/$id.flatpak"
```

## Test an installed bundle

Run as an unprivileged user with Flatpak, OSTree, Python 3, Sway (including swaymsg), wtype and the Freedesktop 26.08 runtime with Mesa installed. The test uses the user runtime if available, otherwise the system runtime. No running desktop or network connection is needed.

```sh
bundle=target/flatpak/io.github.phren0logy.Dashtext.flatpak
tools/test-flatpak "$bundle"
tools/test-flatpak --previous /path/to/previous.flatpak "$bundle"
```

Each run imports trusted local bundles into a temporary repository and uses a disposable home, Flatpak user installation and headless Wayland session. The test creates an Inbox draft, runs `flatpak update`, checks that the installed commit changed and verifies that the same draft ID and title survived. With one bundle it creates a second commit of the same build. Supply an older bundle from the same branch to exercise a version upgrade.

The test checks permissions before and after the update, including a separate network namespace and an inaccessible home file. It opens the updated Inbox, invokes Quick Capture from a second process, saves with Ctrl+Enter, quits with Ctrl+Q and checks the saved draft on a fresh launch.
