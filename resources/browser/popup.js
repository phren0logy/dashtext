import { operation, pageDraft, requestBody, send } from "./capture.js";

const api = globalThis.browser || globalThis.chrome;
const $ = id => document.getElementById(id);
let sessionKey;
let token;
let pending;
let edited = false;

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
  connection();
  await load();
  if (!token) $("token").focus();
}

$("connect").onsubmit = async event => {
  event.preventDefault();
  const value = $("token").value.trim();
  if (!/^dt_[a-zA-Z0-9_-]{43}$/.test(value)) {
    status("Paste a Dashtext token from File → Capture API.", true);
    return;
  }
  try {
    await api.storage.local.set({ token: value });
    token = value;
    connection();
    status("Token saved locally. The next capture will verify it.");
  } catch {
    status("Couldn’t store this token. Check browser permissions.", true);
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
  if (!token || $("fields").disabled) return;
  $("fields").disabled = true;
  $("token").disabled = true;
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
    $("token").disabled = false;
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
