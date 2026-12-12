import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { test } from "node:test";

const directory = new URL("../resources/omarchy/phren0logy.dashtext/", import.meta.url);
const read = name => readFileSync(new URL(name, directory), "utf8");
const panel = vm.createContext({});
vm.runInContext(read("Panel.js"), panel);
const draft = { id: "01900000-0000-7000-8000-000000000001", pinned: true, title: '<img src="https://invalid/"> 📝' };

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
  assert.deepEqual(Array.from(entries, item => item.args.join(" ")), [
    "capture", "scratchpad", "daily", "omarchy search", "open " + draft.id, "open " + recent.id,
  ]);
  assert.equal(entries[4].heading, "pinned");
  assert.equal(entries[5].heading, "recent");
  assert.equal(entries[4].title, draft.title);
  assert.equal(panel.menu([]).length, 4);
});
