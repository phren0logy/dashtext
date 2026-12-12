-- Load with require("hypr.dashtext") after Omarchy's defaults.
local capture = [[^app\.dashtext\.Dashtext\.capture$]]
local drafts = [[^app\.dashtext\.Dashtext$]]
-- Setup lists keys already owned by other applications here.
local skipped = {}

o.window(capture, { float = true, center = true, focus_on_activate = true })

local function bind(keys, description, command, class)
  if skipped[keys] then return end
  local function open()
    -- Always ask Dashtext to select the inbox or focus the capture editor.
    -- Give existing windows compositor focus even without an activation token.
    local window = hl.get_window("class:" .. class)
    if window then
      if class == capture then
        local workspace = hl.get_active_workspace()
        if workspace and window.workspace and window.workspace.id ~= workspace.id then
          hl.dispatch(hl.dsp.window.move({ window = window, workspace = workspace.addressable_name, follow = false }))
        end
        hl.dispatch(hl.dsp.window.center({ window = window }))
      end
      hl.dispatch(hl.dsp.focus({ window = window }))
    end
    hl.exec_cmd(o.launch(command))
  end

  -- Let Omarchy's keybindings menu run the command too.
  o.bind_commands[open] = o.launch(command)
  o.bind(keys, description, open)
end

bind("SUPER + D", "Dashtext quick capture", "dashtext capture", capture)
bind("SUPER + ALT + D", "Dashtext inbox", "dashtext inbox", drafts)
local function shortcut(keys, description, command)
  if not skipped[keys] then o.bind(keys, description, command) end
end

shortcut("SUPER + ALT + SHIFT + D", "Find a Dashtext draft", "dashtext omarchy search")
shortcut("SUPER + SHIFT + V", "Save clipboard to Dashtext", [[
  if dashtext clipboard >/dev/null; then
    notify-send -a Dashtext "Clipboard saved to Inbox"
  else
    notify-send -a Dashtext "Could not save clipboard" "Copy some text and try again."
  fi
]])
