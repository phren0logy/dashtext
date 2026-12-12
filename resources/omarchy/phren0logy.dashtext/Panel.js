// Keep draft text out of command strings, tooltips and rich text.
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
