import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

const directory = new URL("../resources/omarchy/phren0logy.dashtext/i18n/", import.meta.url);
const files = readdirSync(directory).filter(name => name.endsWith(".json"));
const registry = join(process.env.OMARCHY_PATH || "/usr/share/omarchy", "default/i18n/locales.json");
const read = name => readFileSync(new URL(name, directory), "utf8");
const english = JSON.parse(read("en.json"));

test("widget catalogs use Omarchy language codes", { skip: !existsSync(registry) }, () => {
  const languages = JSON.parse(readFileSync(registry, "utf8"));
  assert.deepEqual(files.sort(), Object.keys(languages).map(code => code + ".json").sort());
});

test("the plugin ships its supported languages even when tested outside Omarchy", () => {
  const supported = "ar bg bn ca cs da de el en es-MX et fa fi fil fr ga he hi hr hu id is it ja ko lt lv ms nl no pl pt pt-BR ro ru si sk sl sr sv sw ta th tr uk ur uz vi zh-CN zh-TW";
  for (const code of supported.split(" ")) {
    assert.ok(files.includes(code + ".json"), code);
  }
});

for (const name of files) {
  test(name + " has a complete plain-text catalog", () => {
    const raw = read(name);
    const messages = JSON.parse(raw);
    assert.deepEqual(Object.keys(messages).sort(), Object.keys(english).sort());
    // JSON.parse silently discards all but the last occurrence of a duplicate key.
    assert.equal([...raw.matchAll(/(?:^|[{,])\s*"[^"\\]*"\s*:/gu)].length, Object.keys(messages).length);
    for (const [key, message] of Object.entries(messages)) {
      assert.equal(typeof message, "string", key);
      assert.ok(message.trim() && message === message.trim(), key);
      assert.doesNotMatch(message.replaceAll("\n", ""), /[\p{Cc}\uFFFD<>]/u, key);
      assert.equal(message.split("\n").length, english[key].split("\n").length, key);
      assert.deepEqual(message.match(/%\d+/g)?.sort(), english[key].match(/%\d+/g)?.sort(), key);
    }
    for (const token of ["Python 3", "Dashtext", "Omarchy", "0.6.0", "dashtext", "PATH"]) {
      assert.ok(messages.install.includes(token), token);
    }
    assert.match(messages.historyBack, /Dashtext/);
    assert.match(messages.tooltip, /Dashtext/);
    assert.equal(new Set(["inbox", "daily", "draft"].map(key => messages["saved." + key])).size, 3);
    if (name !== "en.json") assert.notDeepEqual(messages, english);
  });
}
