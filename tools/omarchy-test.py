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

    def test_native_icon_templates_and_legacy_icon_migration(self):
        icon = "app.dashtext.Dashtext.svg"
        stock = (SCRIPT.parent.parent / "linux" / icon).read_bytes()
        root = self.root / "data/icons"
        self.env["XDG_DATA_HOME"] = str(root.parent)
        hicolor = root / "hicolor/scalable/apps" / icon
        hicolor.parent.mkdir(parents=True)
        hicolor.write_bytes(stock)
        templates = [self.root / ".config/omarchy/icons" / name / (icon + ".tpl")
                     for name in ("papercraft", "arcade")]
        self.call("setup", "--dry-run")
        self.assertFalse(any(path.exists() for path in templates))
        self.assertEqual(hicolor.read_bytes(), stock)
        self.call("setup")
        self.assertFalse(hicolor.exists())
        self.assertEqual((root / icon).read_bytes(), stock)
        for path in templates:
            self.assertIn("{{ icon_main }}", path.read_text())
        hicolor.symlink_to(root / icon)
        self.assertIn("Already up to date", self.call("setup"))
        self.call("remove")
        self.assertTrue(hicolor.is_symlink())
        self.assertEqual((root / icon).read_bytes(), stock)
        self.assertFalse(any(path.exists() for path in templates))

    def test_custom_icons_are_preserved(self):
        icon = "app.dashtext.Dashtext.svg"
        hicolor = self.root / ".local/share/icons/hicolor/scalable/apps" / icon
        static = self.root / ".config/omarchy/icons/papercraft" / icon
        custom = self.root / ".config/omarchy/icons/arcade" / (icon + ".tpl")
        for path in (hicolor, static, custom):
            path.parent.mkdir(parents=True)
            path.write_bytes(b"custom")
        self.call("setup")
        self.assertFalse(static.with_suffix(".svg.tpl").exists())
        self.call("remove")
        for path in (hicolor, static, custom):
            self.assertEqual(path.read_bytes(), b"custom")

    def test_edited_icon_template_blocks_changes(self):
        path = self.root / ".config/omarchy/icons/arcade/app.dashtext.Dashtext.svg.tpl"
        self.call("setup")
        path.write_text("mine")
        for action in ("remove", "setup"):
            self.assertIn("edited icon", self.call(action, succeeds=False))
            self.assertEqual(path.read_text(), "mine")

    def test_shortcut_changes_validate_then_persist(self):
        self.assertEqual(json.loads(self.call("shortcuts", "--installed")), {})
        self.call("setup")
        keys = json.loads(self.call("shortcuts"))
        self.assertEqual(json.loads(self.call("shortcuts", "--installed")), keys)
        self.assertEqual(keys["capture"], "SUPER + D")
        self.assertEqual(keys["inbox"], "")
        self.assertEqual(keys["clipboard"], "")
        self.assertEqual(keys["scratchpad"], "")
        original = self.module.read_bytes()
        changes = {"search": "super+d", "capture": "shift + alt + super + d", "selection": ""}
        self.call("shortcuts", "--set", json.dumps(changes), "--dry-run")
        self.assertEqual(self.module.read_bytes(), original)
        self.call("shortcuts", "--set", json.dumps(changes))
        self.assertIn('shortcut("SUPER + D", "Find a Dashtext draft"', self.module.read_text())
        self.assertIn('shortcut("", "Save selection', self.module.read_text())
        self.assertIn("Already up to date", self.call("setup"))
        self.assertEqual(json.loads(self.call("shortcuts"))["capture"], "SUPER + ALT + SHIFT + D")

    def test_shortcut_conflicts_and_invalid_keys_leave_files_unchanged(self):
        self.call("setup")
        before = self.module.read_bytes(), self.state.read_bytes()
        for value in ('SUPER + D")', "CTRL + CTRL + X", "SHIFT + F25", "D", 3,
                      "SUPER + SHIFT + V", "SUPER + ALT + D", "SUPER + ALT + SHIFT + D"):
            with self.subTest(value=value):
                self.call("shortcuts", "--set", json.dumps({"capture": value}), succeeds=False)
                self.assertEqual(before, (self.module.read_bytes(), self.state.read_bytes()))

    @unittest.skipUnless(shutil.which("lua"), "requires Lua")
    def test_scratchpad_animation_is_optional(self):
        self.call("setup", "--scratchpad", "--scratchpad-animation")
        self.assertIn("Already up to date", self.call("setup"))
        subprocess.check_output([shutil.which("lua"), Path(__file__).with_name("test-bindings.lua"),
                                 self.module, "animate"], env=self.env, timeout=10)
        self.call("shortcuts", "--set", '{"capture":"SUPER+SHIFT+W","scratchpad":""}', succeeds=False)
        self.call("setup", "--no-scratchpad-animation")
        self.assertIn("local animate_scratchpad = false", self.module.read_text())

    @unittest.skipUnless(shutil.which("lua"), "requires Lua")
    def test_floating_scratchpad_is_optional_and_survives_setup(self):
        self.call("setup", "--scratchpad", "--floating-scratchpad")
        self.assertIn("Already up to date", self.call("setup"))
        subprocess.check_output([shutil.which("lua"), Path(__file__).with_name("test-bindings.lua"),
                                 self.module, "floating"], env=self.env, timeout=10)
        self.call("setup", "--no-floating-scratchpad")
        self.assertIn("local floating_scratchpad = false", self.module.read_text())

    def test_menu_preserves_comments_and_unrelated_changes(self):
        menu = self.root / ".config/omarchy/extensions/omarchy-menu.jsonc"
        menu.parent.mkdir(parents=True)
        original = '// custom\n{"items": {/* test */ "mine":{"action":"https://local"},},}\n'
        menu.write_text(original)
        self.call("menu", "install")
        self.call("menu", "install")
        self.assertEqual(menu.read_text().count('"dashtext.capture"'), 1)
        for source in ("primary", "clipboard"):
            self.assertEqual(menu.read_text().count(f'"dashtext capture --ai --{source}"'), 1)
        menu.write_text(menu.read_text().replace("mine", "edited"))
        self.call("menu", "remove")
        self.assertEqual(menu.read_text(), original.replace("mine", "edited"))
        menu.unlink()
        self.call("menu", "install")
        self.call("menu", "remove")
        self.assertFalse(menu.exists())

    def test_menu_accepts_new_entries_after_managed_block(self):
        self.call("menu", "install")
        menu = self.root / ".config/omarchy/extensions/omarchy-menu.jsonc"
        menu.write_text(menu.read_text().rstrip()[:-1] + '"personal": {"label": "Mine"}}')
        self.call("menu", "remove")
        self.assertEqual(json.loads(menu.read_text()), {"personal": {"label": "Mine"}})

    def test_menu_respects_user_owned_actions(self):
        menu = self.root / ".config/omarchy/extensions/omarchy-menu.jsonc"
        menu.parent.mkdir(parents=True)
        menu.write_text('{"dashtext.custom": {}}')
        self.call("menu", "install", succeeds=False)
        menu.unlink()
        self.call("menu", "install")
        edited = menu.read_text().replace("Quick Capture", "My action")
        menu.write_text(edited)
        self.call("menu", "remove", succeeds=False)
        self.assertEqual(menu.read_text(), edited)

    def test_history_only_saves_current_text_via_stdin(self):
        self.mock("dashtext", 'echo "$*" > "$HOME/args"; /usr/bin/cat > "$HOME/saved"')
        path = self.root / ".local/state/omarchy/clipboard-history.json"
        path.parent.mkdir(parents=True)
        self.assertEqual(json.loads(self.call("history", "--json")), [])
        text = "  $(echo hello)\n🌙\n "
        path.write_text(json.dumps([{"type": "image", "text": "image"},
                                    {"type": "text", "text": "private", "sensitive": True},
                                    {"type": "text", "text": text}] + ["old"] * 20))
        clips = json.loads(self.call("history", "--json"))
        self.assertEqual(len(clips), 10)
        self.assertEqual(clips[0]["title"], "$(echo hello) 🌙")
        self.call("history", "--save", clips[0]["token"])
        self.assertEqual((self.root / "args").read_text().strip(), "new --verbatim")
        self.assertEqual((self.root / "saved").read_text(), text)
        path.write_text('["changed"]')
        self.call("history", "--save", clips[0]["token"], succeeds=False)
        self.assertEqual((self.root / "saved").read_text(), text)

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
