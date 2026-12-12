// The token and endpoint always stay in the extension page.
const endpoint = "http://127.0.0.1:38471/api/drafts";

export function pageURL(raw) {
  if (!raw || raw.length > 4096) return "";
  try {
    const url = new URL(raw);
    return /^https?:$/.test(url.protocol) && !url.username && !url.password &&
      url.href.length <= 4096 ? url.href : "";
  } catch {
    return "";
  }
}

// Executed only in the active tab after the user clicks the toolbar action.
// Avoid reading editable fields (including passwords) or the page body.
export function readSelection() {
  const element = document.activeElement;
  if (element?.matches("input, textarea") || element?.isContentEditable) return "";
  return window.getSelection()?.toString() || "";
}

export async function pageDraft(api, tab) {
  const source_url = pageURL(tab.url);
  if (!source_url) return { content: "", source_url };
  let selection = "";
  try {
    const [frame] = await api.scripting.executeScript({
      target: { tabId: tab.id },
      func: readSelection,
    });
    selection = frame?.result || "";
  } catch {
    // Some protected browser pages allow title and URL access only.
  }
  return {
    content: selection.trim() ? selection : tab.title?.trim() || source_url,
    source_url,
  };
}

export function requestBody({ content, source_url, tags, flagged }) {
  if (!content.trim()) throw new Error("Write some text first.");
  if (source_url && !pageURL(source_url)) {
    throw new Error("Use an HTTP or HTTPS URL without credentials, or clear the source.");
  }
  const body = JSON.stringify({
    content, source_url: pageURL(source_url) || undefined,
    tags: tags.split(",").map(s => s.trim()).filter(Boolean), flagged,
  });
  if (new TextEncoder().encode(body).length > 1024 * 1024) {
    throw new Error("This capture exceeds 1 MiB. Shorten it before saving.");
  }
  return body;
}

export function operation(body, previous) {
  return body === previous?.body ? previous : { body, key: crypto.randomUUID() };
}

export async function send(token, { body, key }, transport = fetch) {
  let response;
  try {
    response = await transport(endpoint, {
      method: "POST",
      headers: {
        "Authorization": "Bearer " + token,
        "Content-Type": "application/json",
        "Idempotency-Key": key,
      },
      body, credentials: "omit", redirect: "error", cache: "no-store",
      referrerPolicy: "no-referrer", signal: AbortSignal.timeout(15000),
    });
  } catch {
    throw new Error("No confirmation. Check the local capture service and browser permissions, then retry.");
  }
  const errors = {
    400: "Check the draft, source URL and tags.",
    401: "Token rejected. Update it in the connection settings.",
    409: "This request conflicts with an earlier capture. Check your inbox before starting over.",
    413: "Shorten this capture to less than 1 MiB.",
    429: "Capture limit reached. Wait one minute before retrying.",
    503: "The library is busy. Retry in a moment.",
  };
  const receipt = await response.json().catch(() => null);
  if (![200, 201].includes(response.status) || typeof receipt?.id !== "string") {
    throw new Error(errors[response.status] || "No valid confirmation. Check the service and retry.");
  }
  return receipt;
}
