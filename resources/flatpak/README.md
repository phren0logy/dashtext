# Build Dashtext as a Flatpak

This is a local build. Dashtext is not listed on Flathub.

Install Flatpak, flatpak-builder and Cargo. With the Flathub remote configured, run these commands from the checkout.

```sh
flatpak install --user flathub org.freedesktop.Platform//26.08 org.freedesktop.Sdk//26.08 org.freedesktop.Sdk.Extension.rust-stable//26.08
tools/package-flatpak
flatpak install --user target/flatpak/io.github.phren0logy.Dashtext.flatpak
flatpak run io.github.phren0logy.Dashtext capture
```

Cargo downloads the locked dependencies first. The build then runs offline. To request desktop shortcuts, run `flatpak run io.github.phren0logy.Dashtext shortcuts` and leave it running.

The sandbox keeps a separate library at `~/.var/app/io.github.phren0logy.Dashtext/data/dashtext/library.db`. Use Markdown export and import to copy drafts between builds. Back up the library before upgrading.

The app has no network or general home folder access. Use the native package for browser capture, Omarchy integration or actions that rely on host commands.

## Prepare a release

Run `tools/package-flatpak --prepare-flathub` with Python 3.11 or later and GNU tar. It writes a source archive with dependencies and a manifest with its SHA-256 checksum to `target/flatpak`. The manifest expects the archive on the matching GitHub release. The command uploads nothing. Test the manifest against the published archive before submitting it.
