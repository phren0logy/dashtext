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
