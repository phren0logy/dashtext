"""Release selection and download checks with no network or real user data."""
import hashlib
import io
from pathlib import Path
import runpy
import tempfile
import unittest
from unittest.mock import patch

update = runpy.run_path(str(Path(__file__).with_name("update-omarchy")))


def release(version, revision=1, beta=False, draft=False):
    name = f"dashtext-omarchy-{version}-{revision}-x86_64.pkg.tar.zst"
    digest = "sha256:" + hashlib.sha256(b"verified").hexdigest()
    return {"tag_name": "v" + version, "prerelease": beta, "draft": draft,
            "assets": [{"name": name, "digest": digest}]}


class Releases(unittest.TestCase):
    def test_channels_ignore_drafts_and_sort_numerically(self):
        releases = [release("0.9.0"), release("1.0.0", draft=True),
                    release("0.11.0", beta=True), release("0.10.0", 3)]
        self.assertEqual(update["latest"](releases, False)[0], (0, 10, 0, 3))
        self.assertEqual(update["latest"](releases, True)[0], (0, 11, 0, 1))

    def test_only_matching_arch_assets(self):
        item = release("0.6.0")
        item["tag_name"] = "v0.7.0"
        self.assertIsNone(update["latest"]([item], True))
        item["tag_name"] = "v0.6.0"
        item["assets"][0]["name"] = "../" + item["assets"][0]["name"]
        self.assertIsNone(update["latest"]([item], False))

    def test_verify_before_upgrading(self):
        _, tag, asset = update["latest"]([release("0.6.0")], False)
        for data in (b"verified", b"corrupt", None):
            with self.subTest(data=data), tempfile.TemporaryDirectory() as temp:
                with patch("urllib.request.urlopen", return_value=io.BytesIO(data)) as get:
                    if data == b"verified":
                        self.assertEqual(update["download"](tag, asset, Path(temp)).read_bytes(), data)
                    else:
                        if data is None:
                            asset.pop("digest")
                        with self.assertRaises(ValueError):
                            update["download"](tag, asset, Path(temp))
                        if data is None:
                            get.assert_not_called()


if __name__ == "__main__":
    unittest.main()
