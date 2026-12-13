-- Load the generated module with a simulated Hyprland desktop.
local handlers, keys = {}, {}
local panel, active, dispatched, launched, animation
local workspace = { id = 1, addressable_name = "1" }
local raised, moved
local previous = { address = "1", workspace = workspace, visible = true, accepts_input = true, focus_history_id = 1 }
local elsewhere = { address = "2", workspace = { id = 2 }, visible = true, accepts_input = true, focus_history_id = 0 }
o = {
  window = function() end,
  bind_commands = {},
  launch = function(cmd) return cmd end,
  bind = function(combo, _, run) keys[combo] = run end,
  rebind = function(combo, _, run)
    assert(combo == "SUPER + SHIFT + W")
    keys[combo] = run
  end,
}
hl = {
  on = function(event, fn) handlers[event] = fn end,
  get_window = function() return panel end,
  get_windows = function() return { elsewhere, previous, panel } end,
  get_active_window = function() return active end,
  get_active_workspace = function() return workspace end,
  exec_cmd = function(cmd, rules) launched, animation = cmd, rules and rules.animation end,
  dispatch = function(action) dispatched = action end,
  dsp = {
    focus = function(args) return args.window end,
    window = {
      close = function() return "close" end,
      center = function() return "center" end,
      move = function(args)
        assert(args.window == panel and args.workspace == "1" and not args.follow)
        moved = args.window
        return "move"
      end,
      alter_zorder = function(args)
        assert(args.mode == "top" and args.window == panel and dispatched == panel)
        raised = args.window
        return "raise"
      end,
    },
  },
}
dofile(arg[1])
keys["SUPER + SHIFT + W"]()
if arg[2] == "floating" then
  assert(launched == "dashtext scratchpad --floating" and not animation)
  panel = { class = "app.dashtext.Dashtext.scratchpad", address = "4", workspace = workspace }
  keys["SUPER + SHIFT + W"]()
  assert(dispatched == "raise" and raised == panel)
  active, panel.active, launched = panel, true, nil
  keys["SUPER + SHIFT + W"]()
  assert(dispatched == "close" and not launched)
  handlers["window.close"](panel)
  assert(dispatched == previous)
  panel, active = nil, nil
elseif arg[2] == "animate" then
  assert(launched == "exec dashtext scratchpad" and animation == "popin 96%")
else
  assert(launched == "dashtext scratchpad" and not animation)
end
assert(keys["SUPER + ALT + SHIFT + V"]:find("clipboard --primary", 1, true))

local toggle = keys["SUPER + D"]
toggle()
assert(launched == "dashtext capture")
panel = { class = "app.dashtext.Dashtext.capture", address = "3", workspace = elsewhere.workspace }
toggle()
assert(dispatched == "raise" and raised == panel and moved == panel)
panel.workspace = workspace
active, panel.active, launched = panel, true, nil
toggle()
assert(dispatched == "close" and not launched)
handlers["window.close"](panel)
assert(dispatched == previous)
active, dispatched = elsewhere, nil
handlers["window.close"](panel)
assert(not dispatched)

-- Exercise the generated shell command with an isolated PATH in the caller.
io.write(keys["SUPER + ALT + SHIFT + V"])
