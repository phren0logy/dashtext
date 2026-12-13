import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const directory = new URL("../resources/omarchy/phren0logy.dashtext/", import.meta.url);
const read = name => readFileSync(new URL(name, directory), "utf8");
const panel = vm.createContext({});
vm.runInContext(read("Panel.js"), panel);
const draft = { id: "01900000-0000-7000-8000-000000000001", pinned: true, title: '<img src="https://invalid/"> 📝' };

test("the bar never starts a recurring poll", () => {
  assert.doesNotMatch(read("BarWidget.qml"), /\brepeat:\s*true/);
});

test("only bounded, typed titles and UUIDs enter the menu", () => {
  for (const bad of ["", "{", "null", "{}", JSON.stringify(Array(9).fill(draft)),
    JSON.stringify([{...draft, id: "a; rm"}]), JSON.stringify([{...draft, pinned: "no"}])]) {
    assert.equal(panel.rows(bad), null);
  }
  const [row] = panel.rows(JSON.stringify([draft]));
  assert.equal(row.title, draft.title);
  const qml = read("BarWidget.qml");
  assert.match(qml, /textFormat: Text.PlainText\s+text: entry.label/);
  assert.equal(qml.match(/tooltipText: .+/g).every(line => line.startsWith("tooltipText: strings.t(")), true);
  assert.equal(qml.includes("bar.run("), false);
});

test("widget reads bounded status and only accepts known save destinations", () => {
  const event = { id: "event-1", pending: false, saved: "inbox" };
  for (const saved of ["inbox", "daily", "draft", "refresh", null]) {
    const parsed = panel.widgetEvent(JSON.stringify({ ...event, saved, pending: null }));
    assert.equal(parsed.saved, saved);
  }
  for (const bad of ["", "null", "{", "a".repeat(513), JSON.stringify({ ...event, id: "" }),
    JSON.stringify({ ...event, pending: "false" }), JSON.stringify({ ...event, saved: draft.title })]) {
    assert.equal(panel.widgetEvent(bad), null);
  }
  const state = { count: 0, pending: true };
  assert.equal(panel.widgetState(JSON.stringify(state)).pending, true);
  for (const count of ["12", -1, 1.5, 1e10, null]) {
    assert.equal(panel.widgetState(JSON.stringify({ ...state, count })), null);
  }
  for (const input of ["null", "{", "0", '{"count": 1}', "a".repeat(129)]) {
    assert.equal(panel.widgetState(input), null);
  }
});

test("keyboard order matches visible actions, then pins and recent drafts", () => {
  const recent = { ...draft, id: "01900000-0000-7000-8000-000000000002", pinned: false };
  const entries = panel.menu([recent, draft, { ...draft, id: "bad" }]);
  assert.deepEqual(Array.from(entries, item => item.args?.join(" ") || item.key), [
    "capture", "scratchpad", "daily", "omarchy search", "history", "open " + draft.id, "open " + recent.id,
  ]);
  assert.equal(entries[5].heading, "pinned");
  assert.equal(entries[6].heading, "recent");
  assert.equal(entries[5].title, draft.title);
  assert.equal(panel.menu([]).length, 5);
});

test("history is explicitly requested, bounded and hidden in private mode", () => {
  assert.equal(panel.menu([], false).some(item => item.key === "history"), false);
  const row = { token: "a".repeat(64), title: draft.title, args: ["invalid"] };
  const [entry] = panel.clipboardRows(JSON.stringify([row]));
  assert.equal(entry.title, row.title);
  assert.equal(entry.args, undefined);
  for (const invalid of [null, {}, [null], [{ ...row, token: "--other" }], Array(11).fill(row)]) {
    assert.equal(panel.clipboardRows(JSON.stringify(invalid)), null);
  }
});

test("drops preserve literal text and only copy bounded web URL lists", () => {
  const text = "  --help $(echo hello) <b>🙂</b>\n";
  assert.equal(panel.droppedText(text, []), text);
  assert.equal(panel.droppedText("title", ["https://example.org", "http://a.test/"]), "https://example.org\nhttp://a.test/");
  for (const bad of ["", " ", "a\0b", "a".repeat(262145)]) assert.equal(panel.droppedText(bad, []), null);
  for (const bad of [["file:///tmp/local"], ["javascript:alert(1)"], Array(17).fill("https://example.org")]) {
    assert.equal(panel.droppedText("title", bad), null);
  }
});

test("the popup shows only valid configured keys on supported actions", () => {
  assert.deepEqual({...panel.shortcuts(JSON.stringify({
    capture: "SUPER + CTRL + F12", search: "ALT + SHIFT + S", scratchpad: "", inbox: "SUPER + I",
  }))}, {capture: "Super+Ctrl+F12", search: "Alt+Shift+S"});
  for (const bad of ["", "null", '{"capture":"<b>Q</b>"}', '{"search":123}']) {
    assert.deepEqual({...panel.shortcuts(bad)}, {});
  }
});
