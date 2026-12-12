#!/usr/bin/env python3
"""Run without a desktop, against an isolated HOME and simulated executables."""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "resources/omarchy/integration.py"


class Integration(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.main = self.root / ".config/hypr/hyprland.lua"
        self.module = self.main.with_name("dashtext.lua")
        self.theme = self.root / ".config/omarchy/themed/dashtext.json.tpl"
        self.state = self.root / ".local/state/dashtext/omarchy.json"
        self.bar = self.root / ".config/waybar/config.jsonc"
        self.main.parent.mkdir(parents=True)
        self.main.write_text("-- My configuration")
        self.bar.parent.mkdir()
        self.bar.write_text('{\n // menu\n "modules-right": ["clock",],\n}')
        self.env = {"PATH": str(self.root), "HOME": str(self.root)}
        self.mock("hyprctl", """
case "$1" in
    -j) echo '[{"modmask":65,"key":"V","description":""}]' ;;
    configerrors) echo "$FAIL" ;;
    reload) echo reload >>"$HOME/log" ;;
esac
""")
        self.mock("omarchy", """
case "$2" in
    keybindings) echo "ALT SUPER + D     → My launcher" ;;
    refresh) echo theme >>"$HOME/log" ;;
    select) /usr/bin/head -n1 ;;
esac
""")
        self.mock("omarchy-menu-select", "exit 2")
        self.mock("walker", 'test "$1" = --dmenu && /usr/bin/tail -n1')
        self.mock("dashtext", """
case "$1" in
    list) if [ "$2" = --inbox-count ]; then echo 1; else echo "$DRAFTS"; fi ;;
    open) echo "$2" >"$HOME/opened" ;;
esac
""")

    def mock(self, name, script):
        path = self.root / name
        path.write_text("#!/bin/sh\n" + script + "\n")
        path.chmod(0o700)

    def call(self, *args, succeeds=True):
        result = subprocess.run([sys.executable, SCRIPT, *args], env=self.env,
                                capture_output=True, text=True, timeout=10)
        self.assertEqual(result.returncode, 0 if succeeds else 1, result.stderr)
        return result.stdout + result.stderr

    def test_shell_widget_is_independent_and_preserves_edits(self):
        self.mock("omarchy-shell", "exit 0")
        widget = self.root / ".config/omarchy/plugins/phren0logy.dashtext"
        self.call("widget", "install")
        self.assertTrue((widget / "i18n/en.json").is_file())
        self.assertFalse(self.module.exists())
        self.call("widget", "install")
        self.mock("omarchy-shell", "exit 1")
        self.call("widget", "install", succeeds=False)
        self.assertTrue((widget / "Panel.js").is_file())
        extra = widget / "personal"
        extra.write_text("preserve me")
        self.call("widget", "remove", succeeds=False)
        self.assertEqual(extra.read_text(), "preserve me")
        extra.unlink()
        self.call("widget", "remove")
        self.assertFalse(widget.exists())

    def test_scratchpad_override_is_opt_in_reversible_and_preserved_on_upgrade(self):
        self.mock("hyprctl", """
if [ "$1" = -j ]; then
    echo '[{"modmask":65,"key":"W","description":"Omawrite"}]'
fi
""")
        self.call("setup")
        self.assertIn("local use_scratchpad = false", self.module.read_text())
        self.assertIn("Replacing SUPER + SHIFT + W", self.call("setup", "--scratchpad", "--dry-run"))
        self.assertIn("local use_scratchpad = false", self.module.read_text())
        self.call("setup", "--scratchpad")
        self.assertIn("local use_scratchpad = true", self.module.read_text())
        self.assertNotIn('["SUPER + SHIFT + W"] = true', self.module.read_text())
        self.assertIn("Already up to date", self.call("setup"))
        self.call("setup", "--no-scratchpad")
        self.assertIn("local use_scratchpad = false", self.module.read_text())

    def test_user_shortcuts_win_over_opt_in_and_primary_selection(self):
        self.mock("hyprctl", """
if [ "$1" = -j ]; then
    echo '[{"modmask":65,"key":"W","description":"My app"},
           {"modmask":73,"key":"V","description":"Personal paste"}]'
fi
""")
        self.call("setup", "--scratchpad")
        self.assertIn('["SUPER + SHIFT + W"] = true', self.module.read_text())
        self.assertIn('["SUPER + ALT + SHIFT + V"] = true', self.module.read_text())

    @unittest.skipUnless(shutil.which("lua"), "Lua interpreter unavailable")
    def test_capture_toggle_and_focus(self):
        self.call("setup", "--scratchpad")
        command = subprocess.check_output(
            [shutil.which("lua"), Path(__file__).with_name("test-bindings.lua"), self.module],
            env=self.env, text=True, timeout=10)
        self.mock("notify-send", 'echo "$@"')
        self.mock("dashtext", 'test "$*" = "clipboard --primary"')
        self.mock("omarchy", 'echo "[]"')
        self.mock("jq", 'exit "$WIDGET_DISABLED"')

        def save():
            return subprocess.check_output(["/bin/sh", "-c", command], env=self.env,
                                           text=True, timeout=10)

        self.assertIn("Selection saved", save())
        manifest = self.root / ".config/omarchy/plugins/phren0logy.dashtext/manifest.json"
        manifest.parent.mkdir(parents=True)
        manifest.touch()
        self.env["WIDGET_DISABLED"] = "1"
        self.assertIn("Selection saved", save())
        self.env["WIDGET_DISABLED"] = "0"
        self.assertEqual(save(), "")
        self.mock("dashtext", "exit 1")
        self.assertIn("Could not save selection", save())

    def test_install_conflict_and_remove(self):
        bar = self.bar.read_bytes()
        main = self.main.read_bytes()
        self.assertIn("My launcher", self.call("setup", "--dry-run", "--waybar"))
        self.assertFalse(self.module.exists())
        self.assertFalse((self.root / "log").exists())
        self.assertEqual(self.main.read_bytes(), main)
        self.call("setup", "--waybar")
        self.assertIn('["SUPER + ALT + D"] = true', self.module.read_text())
        self.assertIn('["SUPER + SHIFT + V"] = true', self.module.read_text())
        self.assertNotIn('["SUPER + D"]', self.module.read_text())
        self.assertTrue(self.theme.is_file())
        self.assertEqual(self.bar.read_text().count('"custom/dashtext"'), 2)
        self.assertIn("Already up to date", self.call("setup", "--waybar"))
        self.assertEqual((self.root / "log").read_text(), "reload\ntheme\n")
        self.assertIn("Shortcut conflict", self.call("doctor", succeeds=False))
        self.main.write_bytes(self.main.read_bytes() + b"-- Later edits\n")
        self.call("remove", "--dry-run")
        self.assertTrue(self.module.exists())
        self.call("remove")
        self.assertEqual(self.bar.read_bytes(), bar)
        self.assertEqual(self.main.read_bytes(), main + b"-- Later edits\n")
        for path in (self.state, self.module, self.theme):
            self.assertFalse(path.exists())
        self.call("remove")

    def test_rollback(self):
        main, bar = self.main.read_bytes(), self.bar.read_bytes()
        self.env["FAIL"] = "syntax error"
        self.assertIn("syntax error", self.call("setup", "--waybar", succeeds=False))
        self.assertEqual(self.main.read_bytes(), main)
        self.assertEqual(self.bar.read_bytes(), bar)
        self.assertFalse(self.state.exists())
        self.assertFalse(self.module.exists())
        self.assertFalse(self.theme.exists())

    def test_unmanaged_and_modified_files(self):
        self.module.write_text("manual")
        self.call("setup", succeeds=False)
        self.assertEqual(self.module.read_text(), "manual")
        self.module.unlink()
        self.module.symlink_to(self.main)
        self.call("setup", succeeds=False)
        self.assertTrue(self.module.is_symlink())
        self.module.unlink()
        self.call("setup")
        self.theme.write_text("keep")
        self.call("remove", succeeds=False)
        self.assertTrue(self.module.exists())
        self.assertEqual(self.theme.read_text(), "keep")

    def test_unrecognized_waybar(self):
        for original in ('[{"modules-right":[]}]', '{"modules-right":["custom/dashtext"]}', '{}'):
            self.bar.write_text(original)
            self.call("setup", "--waybar", succeeds=False)
            self.assertEqual(self.bar.read_text(), original)
            self.assertFalse(self.module.exists())

    def test_empty_bar_and_remove_after_edits(self):
        self.bar.write_text('{"modules-right":[]}')
        self.call("setup", "--waybar")
        self.assertEqual(json.loads(self.bar.read_text())["modules-right"], ["custom/dashtext"])
        self.call("remove")
        self.assertEqual(self.bar.read_text(), '{"modules-right":[]}')
        self.bar.write_text('{"modules-right":["clock"]}')
        self.call("setup", "--waybar")
        self.bar.write_text(self.bar.read_text().replace('"clock"', '"tray"'))
        self.call("remove")
        self.assertEqual(self.bar.read_text(), '{"modules-right":["tray"]}')

    def test_pagination(self):
        self.env["DRAFTS"] = json.dumps([
            {"folder": "inbox", "id": str(i), "title": str(i), "tags": []}
            for i in range(101)
        ])
        self.mock("omarchy", """
if [ ! -f "$HOME/first" ]; then
    /usr/bin/tail -n1
    echo selected > "$HOME/first"
else
    /usr/bin/head -n1
fi
""")
        self.call("search")
        self.assertEqual((self.root / "opened").read_text(), "100\n")

    def test_launchers_and_bar(self):
        self.env["DRAFTS"] = json.dumps([
            {"folder": folder, "id": ident, "title": "Same\tname\n$(exit 9)", "tags": ["a/b"]}
            for folder, ident in (("inbox", "first"), ("archive", "second"), ("trash", "gone"))
        ])
        self.call("search")
        self.assertEqual((self.root / "opened").read_text(), "first\n")
        self.call("search", "--walker")
        self.assertEqual((self.root / "opened").read_text(), "second\n")
        self.assertEqual(json.loads(self.call("waybar"))["text"], "Inbox 1")
        self.mock("walker", 'echo "unexpected"')
        self.call("search", "--walker", succeeds=False)
        self.mock("walker", "exit 1")
        self.call("search", "--walker")
        self.assertEqual((self.root / "opened").read_text(), "second\n")


if __name__ == "__main__":
    unittest.main()
