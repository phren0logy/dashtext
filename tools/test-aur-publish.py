"""Run the actual publish step against local-only, disposable Git repositories."""

import os
from pathlib import Path
import subprocess
import tempfile
import unittest

import yaml


class Publish(unittest.TestCase):
    def test_publication_and_retries(self):
        root = Path(__file__).resolve().parents[1]
        workflow = yaml.safe_load((root / ".github/workflows/aur.yml").read_text())
        steps = workflow["jobs"]["publish"]["steps"]
        script, = [step["run"] for step in steps if "run" in step]
        packages = ("dashtext-omarchy", "dashtext-omarchy-bin")
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp)
            env = dict(PATH=os.environ["PATH"], HOME=tmp, RUNNER_TEMP=tmp,
                       GIT_CONFIG_NOSYSTEM="1", GIT_ALLOW_PROTOCOL="file",
                       AUR_GIT_NAME="Local test", AUR_GIT_EMAIL="test@example.invalid",
                       AUR_SSH_PRIVATE_KEY="unused")

            def git(*args):
                return subprocess.check_output(["git", *args], env=env, cwd=home, text=True).strip()

            git("config", "--global", f"url.{home.as_uri()}/.insteadOf", "ssh://aur@aur.archlinux.org/")
            for pkg in packages:
                git("init", "-q", "--bare", "-b", "master", pkg + ".git")

            def run(version, revision, expected_commits, *, reject=False, invalid=False, changed=False,
                    binary_commits=None):
                for pkg in packages:
                    directory = home / "recipes" / pkg
                    directory.mkdir(parents=True, exist_ok=True)
                    info = (f"pkgbase = {pkg}\n\tpkgver = {version}\n\tpkgrel = {revision}\n"
                            f"pkgname = {pkg}\n")
                    (directory / ".SRCINFO").write_text("" if invalid and pkg.endswith("-bin") else info)
                    # Any attempt to source a recipe in the credentialed step must fail.
                    (directory / "PKGBUILD").write_text("exit 99\n" + ("# edit\n" if changed else ""))
                    (directory / "LICENSE").write_text("Apache-2.0\n")
                with tempfile.TemporaryDirectory(dir=tmp) as work:
                    result = subprocess.run(["bash", "-eo", "pipefail", "-c", script], cwd=work,
                                            env={**env, "TAG": "v" + version}, capture_output=True, text=True)
                self.assertEqual(result.returncode == 0, not reject, result.stderr)
                for pkg in packages:
                    count = git("-C", pkg + ".git", "rev-list", "--count", "--all")
                    expected = expected_commits
                    if pkg.endswith("-bin") and binary_commits is not None:
                        expected = binary_commits
                    self.assertEqual(int(count), expected, pkg)

            run("0.6.0", 1, 1)
            run("0.6.0", 1, 1)
            run("0.6.0", 1, 1, reject=True, changed=True)
            run("0.6.0", 10, 2)
            run("0.6.0", 2, 2, reject=True)
            run("0.5.9", 100, 2, reject=True)
            run("0.7.0", 1, 2, reject=True, invalid=True)
            # A failed second push must be retryable without another source commit.
            hook = home / "dashtext-omarchy-bin.git/hooks/pre-receive"
            hook.write_text("#!/bin/sh\nexit 1\n")
            hook.chmod(0o755)
            run("0.7.0", 1, 3, reject=True, binary_commits=2)
            hook.unlink()
            run("0.7.0", 1, 3)
            run("0.7.0", 1, 3)


if __name__ == "__main__":
    unittest.main()
