import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { pageURL, pageDraft, operation, requestBody, send, verify, cleanURL, readPage } from "../capture.js";

const tab = { id: 27, title: "A page", url: "https://example.org/article?q=1" };
const stored = { content: "β  \n", source_url: tab.url, tags: "read, work/tools", flagged: true };

test("manifest limits access to explicit user gestures and the local receiver", () => {
  const manifest = JSON.parse(readFileSync(new URL("../manifest.json", import.meta.url)));
  assert.deepEqual(manifest.permissions, ["activeTab", "scripting", "storage"]);
  assert.deepEqual(manifest.host_permissions, ["http://127.0.0.1/*"]);
  assert.match(manifest.content_security_policy.extension_pages, /connect-src http:\/\/127\.0\.0\.1:38471$/);
  assert.equal(manifest.background, undefined);
  assert.equal(manifest.content_scripts, undefined);
});

test("selection is preferred, with a title fallback and credential-free HTTP sources", async () => {
  const scripting = { executeScript: async ({ target }) => {
    assert.deepEqual(target, { tabId: tab.id });
    return [{ result: { selection: stored.content } }];
  }};
  assert.deepEqual(await pageDraft({ scripting }, tab), { content: stored.content, source_url: tab.url, title: tab.title });
  assert.deepEqual(await pageDraft({}, tab), { content: tab.title, source_url: tab.url });
  for (const url of ["file:///tmp/test", "https://user:secret@example.org/", "about:config", "data:text/html,hello"]) {
    assert.equal(pageURL(url), "");
    assert.deepEqual(await pageDraft({ scripting }, { ...tab, url }), { content: "", source_url: "" });
  }
});

test("capture uses the exact reviewed text, source and tags", () => {
  assert.deepEqual(JSON.parse(requestBody(stored)), { ...stored, tags: ["read", "work/tools"] });
  assert.equal(JSON.parse(requestBody({ ...stored, source_url: "" })).source_url, undefined);
  assert.throws(() => requestBody({ ...stored, content: "  " }), /text/);
  assert.throws(() => requestBody({ ...stored, source_url: "file:///tmp/private" }), /HTTP/);
  assert.throws(() => requestBody({ ...stored, content: "β".repeat(524288) }), /1 MiB/);
});

test("unchanged retries use identical keys and bytes, changes create a fresh key", async () => {
  const first = operation(requestBody(stored));
  const retry = operation(requestBody(stored), first);
  assert.equal(retry, first);
  assert.notEqual(operation(requestBody({ ...stored, flagged: false }), first).key, first.key);
  const receipt = await send("token", retry, async (url, opts) => {
    assert.equal(url, "http://127.0.0.1:38471/api/drafts");
    assert.equal(opts.redirect, "error");
    assert.equal(opts.credentials, "omit");
    assert.equal(opts.headers.Authorization, "Bearer token");
    assert.equal(opts.headers["Idempotency-Key"], first.key);
    assert.equal(opts.body, first.body);
    return Response.json({ id: "draft", duplicate: true });
  });
  assert.equal(receipt.id, "draft");
});

test("failed captures never expose receiver-provided messages or token text", async () => {
  const op = operation(requestBody(stored));
  for (const [status, expected] of [[401, /Token rejected/], [409, /conflicts/], [429, /limit/], [503, /busy/]]) {
    await assert.rejects(send("secret", op, () => Response.json({ error: "secret" }, { status })), expected);
  }
  await assert.rejects(send("secret", op, () => { throw new Error("secret"); }), /No confirmation/);
  await assert.rejects(send("secret", op, () => new Response("not JSON")), /No valid confirmation/);
});

test("popup saves a local token, resumes an interrupted capture and handles a duplicate receipt", async () => {
  const elements = new Map();
  globalThis.document = { getElementById(id) {
    if (!elements.has(id)) elements.set(id, { classList: { toggle() {} }, focus() {} });
    return elements.get(id);
  }};
  const $ = id => document.getElementById(id);
  const area = () => {
    const data = {};
    return {
      get: async key => ({ [key]: data[key] }),
      set: async values => Object.assign(data, values),
      remove: async key => delete data[key],
    };
  };
  const storage = { local: area(), session: area() };
  globalThis.browser = { storage, tabs: { query: async () => [tab] } };
  const requests = [];
  globalThis.fetch = async (_, options) => {
    if (options.method === "GET") {
      if (options.headers.Authorization.endsWith("b")) return new Response(null, { status: 401 });
      return Response.json({ connected: true });
    }
    requests.push(options);
    if (requests.length === 1) throw new Error("connection interrupted");
    return Response.json({ id: "draft", duplicate: true });
  };
  const init = async iteration => {
    elements.clear();
    await import("../popup.js?open=" + iteration);
    await new Promise(resolve => setImmediate(resolve));
  };
  const event = { preventDefault() {} };
  await init(1);
  assert.equal($("save").disabled, true);
  $("token").value = "dt_" + "a".repeat(43);
  await $("connect").onsubmit(event);
  assert.equal($("save").disabled, false);
  $("token").value = "dt_" + "b".repeat(43);
  await $("connect").onsubmit(event);
  assert.match($("status").textContent, /Token rejected/);
  assert.equal((await storage.local.get("token")).token, "dt_" + "a".repeat(43));
  assert.equal(requests.length, 0);
  $("content").value = "Review this text";
  await $("capture").onsubmit(event);
  assert.equal($("save").textContent, "Retry");
  await init(2);
  assert.equal($("content").value, "Review this text");
  await $("capture").onsubmit(event);
  assert.equal($("status").textContent, "Saved to Inbox.");
  assert.equal(requests[0].body, requests[1].body);
  assert.deepEqual(requests[0].headers, requests[1].headers);
  await init(3);
  assert.equal($("content").value, tab.title);
  await $("forget").onclick();
  assert.equal((await storage.local.get("token")).token, undefined);
});

test("article metadata and original links stay editable, with same-origin canonicals only", async () => {
  const url = "https://example.org/article?id=1%20A&utm_campaign=z&ID=2&fbclid=99#start";
  const clean = "https://example.org/article?id=1%20A&ID=2#start";
  const canonical = "https://example.org/article";
  assert.equal(cleanURL(url), clean);
  const read = async page => pageDraft({ scripting: {
    executeScript: async () => [{ result: page }],
  } }, { ...tab, url });
  assert.deepEqual(await read({ title: "  Article\n heading ", canonical }), {
    content: "Article heading", source_url: clean, original: url, canonical,
  });
  for (const bad of ["https://other.org/page", "https://evil@example.org/", "javascript:alert()"]) {
    const draft = await read({ selection: "β", title: "Heading", canonical: bad });
    assert.deepEqual(draft, { content: "β", title: "Heading", original: url, source_url: clean });
  }
});

test("editable field contents are excluded", () => {
  globalThis.document = { activeElement: { matches: () => true }, querySelector: () => null };
  globalThis.window = { getSelection() { throw new Error("must not read"); } };
  assert.equal(readPage().selection, "");
});

test("checking the token sends no article data, handles old receivers and rejects invalid responses", async () => {
  const transport = async (url, options) => {
    assert.equal(url, "http://127.0.0.1:38471/api/connection");
    assert.equal(options.method, "GET");
    assert.equal(options.body, undefined);
    assert.equal(options.redirect, "error");
    assert.equal(options.credentials, "omit");
    assert.equal(options.headers.Authorization, "Bearer test");
    return Response.json({ connected: true });
  };
  assert.equal(await verify("test", transport), true);
  assert.equal(await verify("test", () => new Response(null, { status: 404 })), false);
  await assert.rejects(verify("test", () => new Response(null, { status: 401 })), /Token rejected/);
  await assert.rejects(verify("test", () => Response.json({})), /confirm/);
  await assert.rejects(verify("test", () => { throw new Error("private"); }), /Start the local/);
});
