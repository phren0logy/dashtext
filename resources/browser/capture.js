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

// Executed in the active tab only after a click. Keep this function self-contained.
export function readPage() {
  const element = document.activeElement;
  const editable = element?.matches("input, textarea") || element?.isContentEditable;
  const selection = editable ? "" : window.getSelection()?.toString() || "";
  const heading = document.querySelector("article h1, main h1");
  return {
    selection: selection.slice(0, 1024 * 1024 + 1),
    title: (document.querySelector('meta[property="og:title" i]')?.content ||
      heading?.innerText || "").slice(0, 512),
    canonical: document.querySelector('link[rel~="canonical" i]')?.href?.slice(0, 4097),
  };
}

// Remove known tracking keys without rewriting other parameters (including
// repeated keys, signatures and escapes). Keep deep links and hash routes.
export function cleanURL(raw) {
  const url = new URL(raw);
  const keep = url.search.slice(1).split("&").filter(field => {
    const key = new URLSearchParams(field).keys().next().value || "";
    return !/^(utm_.+|fbclid|gclid|dclid|msclkid|mc_cid|mc_eid)$/i.test(key);
  });
  url.search = keep.join("&");
  return url.href;
}

export async function pageDraft(api, tab) {
  const original = pageURL(tab.url);
  if (!original) return { content: "", source_url: "" };
  let page;
  try {
    const [frame] = await api.scripting.executeScript({
      target: { tabId: tab.id },
      func: readPage,
    });
    page = frame?.result;
  } catch {
    // Some protected browser pages allow title and URL access only.
  }
  const source_url = cleanURL(original);
  const canonical = pageURL(page?.canonical);
  const title = page?.title?.replace(/\s+/g, " ").trim() || tab.title?.trim();
  const selection = page?.selection?.trim() && page.selection;
  const draft = { content: selection || title || source_url, source_url };
  if (selection && title) draft.title = title;
  if (original !== source_url) draft.original = original;
  // An article may point to another path. Offer this as an explicit choice.
  if (canonical && new URL(canonical).origin === new URL(original).origin &&
      cleanURL(canonical) !== source_url) {
    draft.canonical = cleanURL(canonical);
  }
  return draft;
}

export async function verify(token, transport = fetch) {
  let response;
  try {
    response = await transport("http://127.0.0.1:38471/api/connection", {
      method: "GET", headers: { Authorization: "Bearer " + token },
      credentials: "omit", redirect: "error", cache: "no-store",
      referrerPolicy: "no-referrer", signal: AbortSignal.timeout(5000),
    });
  } catch {
    throw new Error("Start the local capture service and allow browser access to 127.0.0.1, then reconnect.");
  }
  // Receivers before 0.7 have no connection check.
  if (response.status === 404) return false;
  if (response.status === 401) throw new Error("Token rejected. Copy a current token from File → Capture API.");
  if (response.status !== 200 || (await response.json().catch(() => null))?.connected !== true) {
    throw new Error("Dashtext didn’t confirm the connection. Check the receiver and retry.");
  }
  return true;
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
