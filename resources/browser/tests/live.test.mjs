import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtempSync, mkdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { test } from "node:test";
import { operation, requestBody, send, verify } from "../capture.js";

test("real capture API deduplicates a lost response and honors revocation", { timeout: 25000 }, async t => {
  const bin = resolve(process.env.DASHTEXT_BIN || "target/release-fast/dashtext");
  const home = mkdtempSync(join(tmpdir(), "dashtext-browser-"));
  const env = { HOME: home, XDG_RUNTIME_DIR: join(home, "run"), XDG_DATA_HOME: join(home, "data"),
    XDG_CONFIG_HOME: join(home, "config"), PATH: process.env.PATH };
  mkdirSync(env.XDG_RUNTIME_DIR, { mode: 0o700 });
  let server;
  t.after(async () => {
    if (server?.pid && server.exitCode === null && !server.signalCode) {
      const exit = once(server, "exit");
      server.kill();
      await exit;
    }
    rmSync(home, { recursive: true, force: true });
  });
  const api = (...args) => execFileSync(bin, ["api", ...args], { env, encoding: "utf8" }).trim();
  const token = api("create", "Browser");
  server = spawn(bin, ["api", "serve", "--port", "0"], { env });
  const lines = createInterface({ input: server.stderr });
  const { value: ready } = await lines[Symbol.asyncIterator]().next();
  const endpoint = ready.match(/http:\/\/127\.0\.0\.1:\d+\/api\/drafts$/)?.[0];
  assert.ok(endpoint);
  const transport = (_, opts) => fetch(endpoint, opts);
  const check = (_, opts) => fetch(new URL("/api/connection", endpoint), opts);
  assert.equal(await verify(token, check), true);
  await assert.rejects(verify("invalid", check), /Token rejected/);
  const draft = { content: "A selection  \nβ", source_url: "https://example.org/docs",
    tags: "web, reading", flagged: true };
  const op = operation(requestBody(draft));
  const first = await send(token, op, transport);
  assert.deepEqual(await send(token, op, transport), { ...first, duplicate: true });
  const db = join(env.XDG_DATA_HOME, "dashtext/library.db");
  const query = sql => JSON.parse(execFileSync("sqlite3", ["-json", "-readonly", db, sql], { env, encoding: "utf8" }));
  assert.deepEqual(query("SELECT id,content,source,source_url,flagged FROM drafts"), [
    { id: first.id, content: draft.content, source: "Browser", source_url: draft.source_url, flagged: 1 },
  ]);
  assert.deepEqual(query("SELECT tag FROM draft_tags ORDER BY tag"), [{ tag: "reading" }, { tag: "web" }]);
  const [{ id }] = query("SELECT id FROM capture_clients");
  api("revoke", String(id));
  await assert.rejects(verify(token, check), /Token rejected/);
  await assert.rejects(send(token, op, transport), /Token rejected/);
});
