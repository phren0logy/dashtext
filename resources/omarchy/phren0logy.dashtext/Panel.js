// Keep draft text out of command strings, tooltips and rich text.
function shortcuts(text) {
  const result = {}
  let keys
  try { keys = JSON.parse(text) } catch (error) { return result }
  if (!keys || typeof keys !== "object") return result
  for (const name of ["capture", "scratchpad", "search"]) {
    const key = keys[name]
    if (typeof key === "string" && /^(?:(?:CTRL|ALT|SHIFT|SUPER) \+ ){1,4}(?:[A-Z0-9]|F(?:[1-9]|1[0-9]|2[0-4])|SPACE|RETURN)$/.test(key))
      result[name] = key.split(" + ").map(part => /^F\d+$/.test(part) ? part : part[0] + part.slice(1).toLowerCase()).join("+")
  }
  return result
}

function validId(id) {
  return typeof id === "string" && id.length === 36 &&
    /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(id)
}

function rows(text) {
  if (!text || text.length > 16384) return null
  let items
  try { items = JSON.parse(text) } catch (error) { return null }
  if (!Array.isArray(items) || items.length > 8) return null
  const result = []
  for (const item of items) {
    if (!item || !validId(item.id) || typeof item.title !== "string" ||
        typeof item.pinned !== "boolean") return null
    result.push({ id: item.id, pinned: item.pinned,
      title: Array.from(item.title).slice(0, 100).join("").replace(/[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/g, " ") })
  }
  return result
}

// Only local translation keys can reach the confirmation bubble.
function widgetEvent(text) {
  if (!text || text.length > 512) return null
  let event
  try { event = JSON.parse(text) } catch (error) { return null }
  if (!event || typeof event.id !== "string" || !event.id.length || event.id.length > 128 ||
      (event.pending !== null && typeof event.pending !== "boolean") ||
      ![null, "inbox", "daily", "draft", "refresh"].includes(event.saved)) return null
  return event
}

function widgetState(text) {
  if (!text || text.length > 128) return null
  let state
  try { state = JSON.parse(text) } catch (error) { return null }
  if (!state || !Number.isInteger(state.count) || state.count < 0 ||
      state.count > 999999999 || typeof state.pending !== "boolean") return null
  return state
}

// A single list drives keyboard selection and pointer activation. Section
// headings belong to the first row of a group so they're never focusable.
function menu(drafts, showHistory = true) {
  const entries = [
    { key: "capture", glyph: "󱞂", args: ["capture"] },
    { key: "scratchpad", glyph: "󰎞", args: ["scratchpad"] },
    { key: "daily", glyph: "󰃶", args: ["daily"] },
    { key: "search", glyph: "󰍉", args: ["omarchy", "search"] }
  ]
  if (showHistory) entries.push({ key: "history", glyph: "󰅌" })
  for (const pinned of [true, false]) {
    let heading = pinned ? "pinned" : "recent"
    for (const draft of drafts) {
      if (draft.pinned !== pinned || !validId(draft.id)) continue
      entries.push({ heading: heading, title: draft.title, args: ["open", draft.id] })
      heading = ""
    }
  }
  return entries
}


// Clipboard previews never become launch arguments. A token identifies
// a specific row in one snapshot of the user's on-disk clipboard history.
function clipboardRows(text) {
  if (!text || text.length > 16384) return null
  let items
  try { items = JSON.parse(text) } catch (error) { return null }
  if (!Array.isArray(items) || items.length > 10) return null
  const rows = []
  for (const item of items) {
    if (!item || typeof item.token !== "string" || item.token.length !== 64 ||
        !/^[a-f0-9]+$/.test(item.token) || typeof item.title !== "string") return null
    rows.push({ token: item.token, title: Array.from(item.title).slice(0, 100).join("")
      .replace(/[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/g, " ") })
  }
  return rows
}

// Only copy literal text and web links. File imports belong in the editor.
function droppedText(text, urls) {
  if (urls && urls.length) {
    if (urls.length > 16) return null
    const links = []
    for (let i = 0; i < urls.length; i++) {
      const link = String(urls[i])
      if (!/^https?:\/\/[^\s\x00-\x1f]+$/i.test(link)) return null
      links.push(link)
    }
    text = links.join("\n")
  }
  if (typeof text !== "string" || text.length > 262144 || !text.trim() || text.includes("\0")) return null
  return text
}
