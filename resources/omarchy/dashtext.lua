-- Load with require("hypr.dashtext") after Omarchy's defaults.
local capture = [[^app\.dashtext\.Dashtext\.capture$]]
local drafts = [[^app\.dashtext\.Dashtext$]]
-- Setup lists keys already owned by other applications here.
local skipped = {}
local use_scratchpad = false
local animate_scratchpad = false
local floating_scratchpad = false
local pad = [[^app\.dashtext\.Dashtext\.scratchpad$]]

for _, class in ipairs({ capture, pad }) do
  o.window(class, { float = true, center = true, focus_on_activate = true })
end

-- Return to the most recently focused visible window on this workspace.
-- Run only on close, including Esc and successful saves. A failed stash
-- keeps the panel open and a background close must never steal focus.
hl.on("window.close", function(window)
  if not window or (window.class ~= "app.dashtext.Dashtext.capture"
    and window.class ~= "app.dashtext.Dashtext.scratchpad") then return end
  local active = hl.get_active_window()
  if active and active.address ~= window.address then return end
  local workspace = hl.get_active_workspace()
  if not workspace then return end
  local previous
  for _, other in ipairs(hl.get_windows()) do
    if other.address ~= window.address and other.visible and other.accepts_input
      and other.workspace and other.workspace.id == workspace.id
      and other.focus_history_id >= 0
      and (not previous or other.focus_history_id < previous.focus_history_id) then
      previous = other
    end
  end
  if previous then hl.dispatch(hl.dsp.focus({ window = previous })) end
end)

local function bind(keys, description, command, class, replace)
  if keys == "" or skipped[keys] then return end
  local function open()
    -- Give existing windows compositor focus even without an activation token.
    local window = hl.get_window("class:" .. class)
    if window then
      if class == capture or class == pad then
        -- Only this keyboard shortcut toggles. Explicit capture requests
        -- from a launcher or widget continue to focus the editor.
        if window.active then
          hl.dispatch(hl.dsp.window.close())
          return
        end
        local workspace = hl.get_active_workspace()
        if workspace and window.workspace and window.workspace.id ~= workspace.id then
          hl.dispatch(hl.dsp.window.move({ window = window, workspace = workspace.addressable_name, follow = false }))
        end
        hl.dispatch(hl.dsp.window.center({ window = window }))
      end
      hl.dispatch(hl.dsp.focus({ window = window }))
      -- Match Omarchy's dock. Focus alone can leave a panel behind another float.
      if class == capture or class == pad then
        hl.dispatch(hl.dsp.window.alter_zorder({ window = window, mode = "top" }))
      end
    end
    if animate_scratchpad and (class == pad or command == "dashtext scratchpad") and not window then
      -- Hyprland matches exec rules by process ID. Avoid an intermediate
      -- launcher for this one window and respect global animation settings.
      hl.exec_cmd("exec " .. command, { animation = "popin 96%" })
    else
      hl.exec_cmd(o.launch(command))
    end
  end

  -- Let Omarchy's keybindings menu run the command too.
  o.bind_commands[open] = o.launch(command)
  if replace and keys == "SUPER + SHIFT + W" then
    o.rebind(keys, description, open)
  else
    o.bind(keys, description, open)
  end
end

bind("SUPER + D", "Dashtext quick capture", "dashtext capture", capture)
bind("SUPER + ALT + D", "Dashtext inbox", "dashtext inbox", drafts)
if use_scratchpad then
  local command = floating_scratchpad and "dashtext scratchpad --floating" or "dashtext scratchpad"
  bind("SUPER + SHIFT + W", "Dashtext scratchpad", command, floating_scratchpad and pad or drafts, true)
end

local function shortcut(keys, description, command)
  if keys ~= "" and not skipped[keys] then o.bind(keys, description, command) end
end

shortcut("SUPER + ALT + SHIFT + D", "Find a Dashtext draft", "dashtext omarchy search")

-- Keep notification fallback for users without a running widget. When
-- the widget is enabled, its own confirmation preference takes effect.
local function save_text(flag, source, retry)
  return string.format([[
    if ! dashtext clipboard %s >/dev/null; then
      notify-send -a Dashtext "Could not save %s" "%s"
    elif [ ! -f "$HOME/.config/omarchy/plugins/phren0logy.dashtext/manifest.json" ] ||
         ! omarchy plugin list --json 2>/dev/null | jq -e 'any(.[]; .id == "phren0logy.dashtext" and .enabled)' >/dev/null; then
      notify-send -a Dashtext "%s saved to Inbox"
    fi
  ]], flag, source:lower(), retry, source)
end

shortcut("SUPER + SHIFT + V", "Save clipboard to Dashtext",
  save_text("", "Clipboard", "Copy some text and try again."))
shortcut("SUPER + ALT + SHIFT + V", "Save selection to Dashtext",
  save_text("--primary", "Selection", "Select some text and try again."))
