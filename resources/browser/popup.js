import { operation, pageDraft, requestBody, send, verify } from "./capture.js";

const api = globalThis.browser || globalThis.chrome;
const $ = id => document.getElementById(id);
let sessionKey;
let token;
let pending;
let edited = false;
let needsAccess = false;
const loopback = { origins: ["http://127.0.0.1/*"] };

function status(message, error = false) {
  $("status").textContent = message;
  $("status").classList.toggle("error", error);
}

function connection() {
  $("settings").open = !token;
  $("connection").textContent = token ? "Connection settings" : "Connect to Dashtext";
  $("forget").hidden = !token;
  $("token").value = "";
  $("save").disabled = !token;
}

function fill(draft) {
  edited = false;
  $("content").value = draft.content;
  $("source").value = draft.source_url || "";
  $("heading").hidden = !draft.title;
  $("heading").onclick = () => {
    $("content").value = draft.title + "\n\n" + $("content").value;
    $("heading").hidden = true;
    $("capture").oninput();
  };
  for (const key of ["canonical", "original"]) {
    const button = $(key);
    button.hidden = !draft[key];
    button.textContent = key === "canonical" ? "Canonical" : "Original";
    button.onclick = () => {
      const restore = $("source").value === draft[key];
      $("source").value = restore ? draft.source_url : draft[key];
      $("original").textContent = "Original";
      $("canonical").textContent = "Canonical";
      if (!restore) button.textContent = "Undo";
      $("capture").oninput();
    };
  }
  $("tags").value = draft.tags?.join(", ") || "";
  $("flag").checked = !!draft.flagged;
  $("reset").hidden = !pending;
  $("save").textContent = pending ? "Retry" : "Save to Inbox";
}

async function load() {
  $("fields").disabled = true;
  const [tab] = await api.tabs.query({ active: true, currentWindow: true });
  sessionKey = "capture-" + tab.id;
  pending = (await api.storage.session.get(sessionKey))[sessionKey];
  fill(pending ? JSON.parse(pending.body) : await pageDraft(api, tab));
  $("fields").disabled = false;
  status(pending
    ? "No confirmation received. Retry unchanged to avoid duplicates, or discard to capture this page again."
    : "Review the text and URL before saving. Ctrl/⌘ + Enter saves.");
}

async function initialize() {
  await api.storage.local.setAccessLevel?.({ accessLevel: "TRUSTED_CONTEXTS" });
  token = (await api.storage.local.get("token")).token;
  needsAccess = api.permissions && !await api.permissions.contains(loopback);
  connection();
  await load();
  if (!token) $("token").focus();
}

$("connect").onsubmit = async event => {
  event.preventDefault();
  if ($("pair").disabled) return;
  const value = $("token").value.trim();
  if (!/^dt_[a-zA-Z0-9_-]{43}$/.test(value)) {
    status("Paste a Dashtext token from File → Capture API.", true);
    return;
  }
  $("pair").disabled = $("save").disabled = $("forget").disabled = $("token").disabled = true;
  status("Checking the local receiver…");
  let verified;
  try {
    if (needsAccess && !await api.permissions.request(loopback)) {
      throw new Error("Allow access to 127.0.0.1 to connect.");
    }
    needsAccess = false;
    verified = await verify(value);
    await api.storage.local.set({ token: value }).catch(() => {
      throw new Error("Couldn’t store this token. Check browser permissions.");
    });
    token = value;
    connection();
    status(verified ? "Connected. Review your draft before saving." :
      "Token saved locally. This older receiver verifies it on the first capture.");
    $("content").focus();
  } catch (error) {
    status(error.message, true);
  } finally {
    $("pair").disabled = $("forget").disabled = $("token").disabled = false;
    $("save").disabled = !token;
  }
};

$("forget").onclick = async () => {
  try {
    await api.storage.local.remove("token");
    token = undefined;
    connection();
    status("Token forgotten. Revoke it in Dashtext to disable access.");
  } catch {
    status("Couldn’t remove the local token.", true);
  }
};

$("clear").onclick = () => {
  $("source").value = "";
  $("original").textContent = "Original";
  $("canonical").textContent = "Canonical";
  $("capture").oninput();
};

$("reset").onclick = async () => {
  try {
    await api.storage.session.remove(sessionKey);
    await load();
  } catch {
    status("Couldn’t reload the page. Reopen the popup.", true);
  }
};

$("capture").onsubmit = async event => {
  event.preventDefault();
  if (!token || $("fields").disabled || $("save").disabled) return;
  $("fields").disabled = true;
  $("token").disabled = $("pair").disabled = true;
  $("forget").disabled = true;
  let saved = false;
  try {
    if (!pending || edited) pending = operation(requestBody({
      content: $("content").value,
      source_url: $("source").value.trim(),
      tags: $("tags").value,
      flagged: $("flag").checked,
    }), pending);
    edited = false;
    // If the popup closes before the response arrives, the next attempt
    // uses the same bytes and key. Never persist draft text across restarts.
    await api.storage.session.set({ [sessionKey]: pending });
    status("Saving…");
    await send(token, pending);
    saved = true;
    await api.storage.session.remove(sessionKey);
    pending = undefined;
    $("reset").hidden = true;
    $("save").textContent = "Saved";
    status("Saved to Inbox.");
  } catch (error) {
    $("reset").hidden = !pending;
    $("save").textContent = pending ? "Retry" : "Save to Inbox";
    status(saved ? "Saved. Couldn’t clear the browser retry." : error.message, true);
  } finally {
    $("fields").disabled = saved;
    $("token").disabled = $("pair").disabled = false;
    $("forget").disabled = false;
  }
};

$("capture").oninput = () => {
  edited = true;
  if (pending) {
    $("save").textContent = "Save to Inbox";
    status("Editing an unconfirmed capture may save a second copy.");
  }
};

$("capture").onkeydown = event => {
  if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
    event.preventDefault();
    $("capture").requestSubmit();
  }
};

initialize().catch(() => status("Couldn’t open this tab. Check extension permissions.", true));
