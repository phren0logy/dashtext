"""Exercise release selection and makepkg verification without a network."""
from pathlib import Path
import os
import runpy
import shutil
import subprocess
import tempfile
import unittest

aur = runpy.run_path(str(Path(__file__).with_name("aur-recipes")))
tag = "v1.2.3"
prefix = "dashtext-omarchy-1.2.3"
source = prefix + ".tar.gz"
package = prefix + "-12-x86_64.pkg.tar.zst"


def release(*names, **kwargs):
    return {"tag_name": tag, "draft": False, "prerelease": False,
            "assets": [{"name": name, "digest": "sha256:" + "a" * 64} for name in names], **kwargs}


class Recipes(unittest.TestCase):
    def test_wayland_source_build(self):
        current = aur["recipe"]("0.15.0", 1, False, "a" * 64)
        self.assertIn("CARGO_NET_OFFLINE=true tools/build-primary-seat", current)
        self.assertEqual(current.count("target/primary-seat/release-fast/dashtext"), 2)
        self.assertIn("vendor/okf-index/LICENSE", current)
        legacy = aur["recipe"]("0.14.0", 1, False, "a" * 64)
        self.assertNotIn("okf-index", legacy)
        self.assertIn("THIRD-PARTY.txt", current)
        self.assertNotIn("THIRD-PARTY", legacy)
        self.assertNotIn("primary-seat", legacy)
        self.assertEqual(legacy.count("target/release-fast/dashtext"), 2)

    def test_stable_by_default(self):
        beta = release(source, package, prerelease=True)
        with self.assertRaises(ValueError):
            aur["assets"](tag, beta)
        self.assertEqual(aur["assets"](tag, beta, True)[0], 12)
        for data in (release(source, package, draft=True), release(source, package, tag_name="v1.2.4"),
                     release(package), release(source), release(source, package, package),
                     release(source, "../" + package), release(source, package.replace("x86_64", "aarch64"))):
            with self.assertRaises(ValueError):
                aur["assets"](tag, data, True)

    def test_selects_latest_revision_and_rejects_missing_digests(self):
        data = release(source, package, package.replace("-12-", "-9-"))
        self.assertEqual(aur["assets"](tag, data)[0], 12)
        data["assets"][0]["digest"] = "sha256:bad"
        with self.assertRaises(ValueError):
            aur["assets"](tag, data)

    @unittest.skipUnless(shutil.which("makepkg"), "Arch Linux only")
    def test_makepkg_and_failed_verification(self):
        with tempfile.TemporaryDirectory() as tmp:
            local = Path(tmp)
            output = local / "out"
            (local / source).write_bytes(b"source")
            (local / package).write_bytes(b"binary")
            aur["generate"](tag, output, local)
            for name in ("dashtext-omarchy", "dashtext-omarchy-bin"):
                directory = output / name
                self.assertEqual({p.name for p in directory.iterdir()}, {".SRCINFO", "PKGBUILD", "LICENSE"})
                info = (directory / ".SRCINFO").read_text()
                self.assertIn("pkgrel = 12", info)
                self.assertIn(package if name.endswith("-bin") else source, info)
                self.assertEqual("makedepends = cargo" in info, not name.endswith("-bin"))
            with self.assertRaises(ValueError):
                aur["generate"](tag, output, local)
            (local / package).write_bytes(b"changed")
            with self.assertRaises(subprocess.CalledProcessError):
                subprocess.run(["makepkg", "--verifysource"], cwd=output / "dashtext-omarchy-bin",
                               env={**os.environ, "SRCDEST": tmp}, check=True, capture_output=True)


if __name__ == "__main__":
    unittest.main()
