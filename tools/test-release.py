"""Offline packaging checks and opt-in verification of published release downloads."""
import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tarfile
import tempfile
import tomllib
import unittest
from urllib.request import urlopen
import xml.etree.ElementTree as ET
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
PACKAGE = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]
VERSION = PACKAGE["version"]
BROWSER = ROOT / "resources/browser"
FLATPAK = ROOT / "resources/flatpak"
APP_ID = "io.github.phren0logy.Dashtext"
MANIFEST = FLATPAK / f"{APP_ID}.json"
METAINFO = FLATPAK / f"{APP_ID}.metainfo.xml"


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def verify_local(directory):
    # Derive names only from the trusted local build, never from remote paths.
    local = {path.name: digest(path) for path in directory.iterdir() if path.is_file()}
    checksums = directory / "SHA256SUMS"
    expected = sorted(f"{sha}  ./{name}" for name, sha in local.items() if name != checksums.name)
    if not expected or sorted(checksums.read_text().splitlines()) != expected:
        raise ValueError("Local SHA256SUMS does not match the release files")
    return local


def verify_downloads(directory, assets, download):
    local = verify_local(directory)
    names = sorted(asset["name"] for asset in assets)
    if names != sorted(local):
        raise ValueError(f"Expected {sorted(local)}, found {names}")
    for name in names:
        with download(name) as response:
            actual = hashlib.file_digest(response, "sha256").hexdigest()
        if actual != local[name]:
            raise ValueError(f"SHA-256 mismatch for {name}: expected {local[name]}, got {actual}")


def compare_firefox_payload(upload, returned):
    """Compare the reviewed payload. Firefox itself must check the signature."""
    metadata = {"META-INF/manifest.mf", "META-INF/mozilla.sf", "META-INF/mozilla.rsa",
                "META-INF/cose.manifest", "META-INF/cose.sig"}
    with ZipFile(upload) as expected, ZipFile(returned) as candidate:
        names = candidate.namelist()
        if len(names) != len(set(names)) or set(names) - metadata != set(expected.namelist()):
            raise ValueError("Unexpected Firefox package contents")
        signatures = {"META-INF/mozilla.rsa", "META-INF/cose.sig"}
        if not any(candidate.getinfo(name).file_size for name in signatures.intersection(names)):
            raise ValueError("Missing or empty Firefox signature")
        for entry in expected.infolist():
            actual = candidate.getinfo(entry.filename)
            if actual.file_size != entry.file_size or candidate.read(actual) != expected.read(entry):
                raise ValueError(f"Changed Firefox payload: {entry.filename}")


class FirefoxPayload(unittest.TestCase):
    def test_compare_payload(self):
        def package(files):
            data = io.BytesIO()
            with ZipFile(data, "w") as archive:
                for name, content in files.items():
                    archive.writestr(name, content)
            return data

        original = {"popup.js": b"example", "manifest.json": b"{}"}
        signed = {**original, "META-INF/mozilla.rsa": b"fixture"}
        compare_firefox_payload(package(original), package(signed))
        compare_firefox_payload(package(original), package({**original, "META-INF/cose.sig": b"fixture"}))
        for invalid in (original, {**original, "META-INF/manifest.mf": b"fixture"},
                        {**original, "META-INF/mozilla.rsa": b""}, {**signed, "popup.js": b"changed"},
                        {**signed, "unexpected.js": b"extra"}, {**signed, "META-INF/extra.js": b"extra"}):
            with self.assertRaises(ValueError):
                compare_firefox_payload(package(original), package(invalid))

    @unittest.skipUnless(os.getenv("DASHTEXT_FIREFOX_XPI"), "no returned Firefox package supplied")
    def test_returned_xpi(self):
        directory = Path(os.environ["DASHTEXT_BROWSER_DIR"])
        compare_firefox_payload(directory / f"dashtext-capture-{VERSION}-firefox.zip",
                                Path(os.environ["DASHTEXT_FIREFOX_XPI"]))


class PublishedRelease(unittest.TestCase):
    def test_download_integrity(self):
        directory = Path(self.enterContext(tempfile.TemporaryDirectory()))
        package = directory / "capture.zip"
        package.write_bytes(b"package")
        checksums = directory / "SHA256SUMS"
        checksums.write_text(f"{digest(package)}  ./{package.name}\n")
        assets = [{"name": package.name}, {"name": checksums.name}]
        remote = {path.name: path.read_bytes() for path in directory.iterdir()}

        def download(name):
            return io.BytesIO(remote[name])

        verify_downloads(directory, assets, download)
        for invalid in (assets[:1], assets * 2, assets + [{"name": "extra"}]):
            with self.assertRaisesRegex(ValueError, "Expected"):
                verify_downloads(directory, invalid, download)
        for name, data in remote.items():
            remote[name] = data + b"changed"
            with self.assertRaisesRegex(ValueError, f"mismatch for {name}"):
                verify_downloads(directory, assets, download)
            remote[name] = data
        package.write_bytes(b"stale")
        with self.assertRaisesRegex(ValueError, "Local SHA256SUMS"):
            verify_downloads(directory, assets, download)

    @unittest.skipUnless(os.getenv("DASHTEXT_PREVIOUS_FLATPAK"), "no upgrade staging requested")
    def test_stage_release(self):
        release = Path(os.environ["DASHTEXT_FLATHUB_DIR"])
        previous = Path(os.environ["DASHTEXT_PREVIOUS_FLATPAK"])
        expected = verify_local(release)
        del expected["SHA256SUMS"]  # The order of older release checksums can differ.
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        arch, output = root / "arch", root / "output"
        arch.mkdir()
        sums = []
        for name, sha in expected.items():
            if name.startswith(("dashtext-omarchy-", "phren0logy.dashtext.")):
                shutil.copyfile(release / name, arch / name)
                sums.append(f"{sha}  ./{name}\n")
        (arch / "SHA256SUMS").write_text("".join(sums))
        command = [ROOT / "tools/stage-release", arch, previous, output, release]
        subprocess.run(command, check=True)
        staged = verify_local(output)
        original = staged.pop("SHA256SUMS")
        self.assertEqual(staged, expected)
        self.assertNotEqual(subprocess.run(command).returncode, 0)
        self.assertEqual(verify_local(output)["SHA256SUMS"], original)
        (arch / "phren0logy.dashtext.bundle").write_bytes(b"changed")
        command[3] = root / "invalid"
        self.assertNotEqual(subprocess.run(command).returncode, 0)
        self.assertFalse(command[3].exists())

    @unittest.skipUnless(os.getenv("DASHTEXT_RELEASE_DIR"), "no public release check requested")
    def test_public_downloads(self):
        directory = Path(os.environ["DASHTEXT_RELEASE_DIR"])
        repository = PACKAGE["repository"]
        slug = repository.removeprefix("https://github.com/")
        tag = f"v{VERSION}"
        with urlopen(f"https://api.github.com/repos/{slug}/releases/tags/{tag}", timeout=60) as response:
            release = json.load(response)
        self.assertEqual(release["tag_name"], tag)
        self.assertFalse(release["draft"])
        self.assertIn(f"{APP_ID}.flatpak", [asset["name"] for asset in release["assets"]])

        def download(name):
            return urlopen(f"{repository}/releases/download/{tag}/{name}", timeout=60)

        verify_downloads(directory, release["assets"], download)


class Release(unittest.TestCase):
    def check_png(self, path, width, height, color=2):
        with path.open("rb") as stream:
            self.assertEqual(stream.read(16), b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR", path)
            self.assertEqual(struct.unpack(">IIBB", stream.read(10)), (width, height, 8, color), path)

    def test_store_materials(self):
        listing = (BROWSER / "store/README.md").read_text()
        manifest = json.loads((BROWSER / "manifest.json").read_text())
        self.assertIn(manifest["description"], listing)
        self.assertIn("resources/browser/PRIVACY.md", listing)
        self.assertTrue((BROWSER / "PRIVACY.md").read_text().strip())
        self.check_png(BROWSER / "store/capture.png", 1280, 800)
        self.check_png(BROWSER / "store/promo.png", 440, 280)
        for size in (16, 32, 48, 128):
            self.check_png(BROWSER / f"icon-{size}.png", size, size, color=6)

    def test_browser_uploads(self):
        output = os.getenv("DASHTEXT_BROWSER_DIR")
        if output:
            directory = Path(output)
        else:
            directory = Path(self.enterContext(tempfile.TemporaryDirectory())) / "browser"
            subprocess.run([ROOT / "tools/package-browser", directory], check=True)

        manifest = json.loads((BROWSER / "manifest.json").read_text())
        self.assertEqual(manifest["version"], VERSION)
        self.assertEqual(manifest["manifest_version"], 3)
        self.assertCountEqual(manifest["permissions"], ["activeTab", "scripting", "storage"])
        self.assertEqual(manifest["host_permissions"], ["http://127.0.0.1/*"])
        self.assertEqual(manifest["content_security_policy"], {
            "extension_pages": "default-src 'self'; object-src 'none'; connect-src http://127.0.0.1:38471"
        })
        self.assertFalse({"background", "content_scripts", "optional_permissions",
                          "optional_host_permissions"}.intersection(manifest))
        self.assertEqual(manifest["action"]["default_popup"], "popup.html")
        self.assertEqual(manifest["icons"], {str(n): f"icon-{n}.png" for n in (16, 32, 48, 128)})
        gecko = manifest["browser_specific_settings"]["gecko"]
        self.assertEqual(gecko["id"], "capture@dashtext.app")
        self.assertEqual(gecko["strict_min_version"], "140.0")
        self.assertCountEqual(gecko["data_collection_permissions"]["required"],
                              ["authenticationInfo", "browsingActivity", "websiteContent"])

        names = {"LICENSE", "manifest.json", "capture.js", "popup.html", "popup.js",
                 "popup.css", *manifest["icons"].values()}
        checksums = []
        for browser in ("firefox", "chrome"):
            package = directory / f"dashtext-capture-{VERSION}-{browser}.zip"
            checksums.append(f"{digest(package)}  {package.name}")
            expected = manifest.copy()
            if browser == "chrome":
                del expected["browser_specific_settings"]
                expected["minimum_chrome_version"] = "116"
            with ZipFile(package) as archive:
                self.assertCountEqual(archive.namelist(), names)
                self.assertEqual(json.loads(archive.read("manifest.json")), expected, browser)
                unpacked = directory / browser
                if unpacked.exists():
                    self.assertCountEqual([p.name for p in unpacked.iterdir()], names)
                for name in names:
                    data = archive.read(name)
                    if name != "manifest.json":
                        source = ROOT if name == "LICENSE" else BROWSER
                        self.assertEqual(data, (source / name).read_bytes(), name)
                    if unpacked.exists():
                        self.assertEqual(data, (unpacked / name).read_bytes(), unpacked / name)
        if (directory / f"{APP_ID}.flatpak").is_file():
            verify_local(directory)
        else:
            self.assertCountEqual((directory / "SHA256SUMS").read_text().splitlines(), checksums)

    def test_flatpak(self):
        spec = json.loads(MANIFEST.read_text())
        self.assertEqual(spec["id"], APP_ID)
        self.assertEqual(spec["build-options"]["env"]["DASHTEXT_APP_ID"], APP_ID)
        self.assertEqual(spec["command"], "dashtext")
        self.assertCountEqual(spec["finish-args"], [
            "--socket=wayland", "--socket=fallback-x11", "--share=ipc", "--device=dri"
        ])
        module, = spec["modules"]
        self.assertEqual(module["sources"], [{"type": "dir", "path": "source"}])
        build, = [c for c in module["build-commands"] if c.startswith("cargo build ")]
        self.assertIn("--frozen", build.split())

        subprocess.run(["appstreamcli", "validate", "--no-net", METAINFO], check=True)
        metadata = ET.parse(METAINFO)
        self.assertEqual(metadata.findtext("id"), APP_ID)
        self.assertEqual(metadata.findtext("provides/binary"), spec["command"])
        self.assertEqual(metadata.findtext("launchable[@type='desktop-id']"), APP_ID + ".desktop")
        self.assertEqual(metadata.findtext("project_license"), PACKAGE["license"])
        self.assertEqual(metadata.find("releases/release").get("version"), VERSION)
        for image in metadata.findall("screenshots/screenshot/image"):
            path = ROOT / "assets" / Path(image.text).name
            self.check_png(path, int(image.get("width")), int(image.get("height")))

        native = "app.dashtext.Dashtext"
        commands = module["build-commands"]
        desktop = ROOT / "resources/linux" / f"{native}.desktop"
        destination = "/app/share/applications/$FLATPAK_ID.desktop"
        self.assertIn(f"install -Dm644 {desktop.relative_to(ROOT)} {destination}", commands)
        self.assertIn(f"sed -i s/{native}/$FLATPAK_ID/g {destination}", commands)
        self.assertIn("install -Dm644 resources/flatpak/$FLATPAK_ID.metainfo.xml "
                      "/app/share/metainfo/$FLATPAK_ID.metainfo.xml", commands)
        self.assertTrue(desktop.with_suffix(".svg").is_file())
        self.assertIn(f"install -Dm644 resources/linux/{native}.svg "
                      "/app/share/icons/hicolor/scalable/apps/$FLATPAK_ID.svg", commands)
        with tempfile.TemporaryDirectory() as tmp:
            staged = Path(tmp) / f"{APP_ID}.desktop"
            contents = desktop.read_text().replace(native, APP_ID)
            staged.write_text(contents)
            subprocess.run(["desktop-file-validate", staged], check=True)
            self.assertIn(f"Icon={APP_ID}", contents.splitlines())
            self.assertIn(f"Exec={spec['command']} open %u", contents.splitlines())

    @unittest.skipUnless(os.getenv("DASHTEXT_FLATHUB_DIR"), "no prepared Flathub archive supplied")
    def test_prepared_flathub(self):
        directory = Path(os.environ["DASHTEXT_FLATHUB_DIR"])
        archive = directory / f"dashtext-{VERSION}-vendored.tar.gz"
        spec = json.loads(MANIFEST.read_text())
        spec["modules"][0]["sources"] = [{
            "type": "archive",
            "url": f"{PACKAGE['repository']}/releases/download/v{VERSION}/{archive.name}",
            "sha256": digest(archive),
        }]
        self.assertEqual(json.loads((directory / MANIFEST.name).read_text()), spec)

        # Read in archive order without extracting the dependency tree.
        # A stale archive can have the current version and lockfile while
        # missing a security fix in an application or transport module.
        required = {METAINFO, MANIFEST, ROOT / "resources/licenses/THIRD-PARTY.txt", ROOT / "skills/dashtext/SKILL.md"}
        transport = ROOT / "tools/tailnet-sync"
        for project in (ROOT, transport):
            required.update(project / name for name in ("Cargo.toml", "Cargo.lock", "LICENSE"))
        required.add(transport / "README.md")
        required.update(transport.joinpath("src").rglob("*.rs"))
        required.update((ROOT / "crates").glob("*/Cargo.toml"))
        required.update(path for path in (ROOT / "crates").glob("*/src/**/*") if path.is_file())
        files = {"source/" + str(path.relative_to(ROOT)): path for path in required}
        config = "source/.cargo/config.toml"
        found_config = found_vendor = False
        with tarfile.open(archive, "r|gz") as sources:
            for member in sources:
                if member.name in files:
                    path = files.pop(member.name)
                    self.assertTrue(member.isfile(), member.name)
                    self.assertEqual(hashlib.file_digest(sources.extractfile(member), "sha256").hexdigest(),
                                     digest(path), member.name)
                elif member.name == config:
                    settings = tomllib.loads(sources.extractfile(member).read().decode())["source"]
                    vendor = settings["crates-io"]["replace-with"]
                    self.assertEqual(settings[vendor]["directory"], "vendor")
                    found_config = True
                elif member.name.startswith("source/vendor/") and member.isfile():
                    found_vendor = True
                if found_config and found_vendor and not files:
                    break
        self.assertFalse(files)
        self.assertTrue(found_config and found_vendor, "Missing Cargo vendor configuration or files")


if __name__ == "__main__":
    unittest.main()
