-- The laptop's own screen and whatever is plugged into it.
--
-- The laptop's (profile.panel) is as its profile says, always at 0x0. Another
-- one is as it was last put with dotshell's display key, or beside the laptop
-- if it is new here. dotshell keeps what was chosen in a file, a line for each
-- monitor it has met, and has this read it again after a change; so a monitor
-- also comes back as it was when the shell is not running.
--
-- Whatever that file says, one screen is always on.
local M = {
  -- The laptop's own screen is off, for another one.
  dark = false,
}

local profile = require("profile")
local home = os.getenv("HOME")
local file = os.getenv("DOTSHELL_DISPLAYS")
  or ((os.getenv("XDG_STATE_HOME") or (home .. "/.local/state")) .. "/dotshell/displays")

-- What each output was last told, so that nothing is told twice (a screen may
-- go dark for a moment when it is).
local told = {}

local function split(line)
  local out = {}
  for part in (line .. "\t"):gmatch("([^\t]*)\t") do
    out[#out + 1] = part
  end
  return out
end

-- name of the monitor -> { how, mode, scale, x, y }
local function chosen()
  local out = {}
  local f = io.open(file, "r")
  if not f then
    return out
  end
  for line in f:lines() do
    local p = split(line)
    if #p >= 6 and p[1] ~= "" then
      out[p[1]] = { how = p[2], mode = p[3], scale = tonumber(p[4]), x = tonumber(p[5]), y = tonumber(p[6]) }
    end
  end
  f:close()
  return out
end

-- Two of the same make are told apart by their serial number, which is in the
-- description; without any it goes by where it is plugged in.
local function called(monitor)
  local d = monitor.description
  if type(d) ~= "string" or d == "" then
    return monitor.name
  end
  return (d:gsub("[\t\n]", " "))
end

local function outside(monitor)
  return monitor.name ~= profile.panel and monitor.name ~= "FALLBACK" and not monitor.name:find("^WAYLAND%-")
end

-- As many pixels as it has if it does 60 Hz with them (59.94 counts), else the
-- most it does 60 Hz with: HDMI 1.4 has 4K only at 30.
local function mode(monitor)
  local best, fast
  local better = function(a, b)
    if not b then
      return true
    end
    local pa, pb = a.width * a.height, b.width * b.height
    return pa > pb or (pa == pb and a.refresh_rate > b.refresh_rate)
  end
  for _, m in ipairs(monitor.available_modes or {}) do
    if better(m, best) then
      best = m
    end
    if m.refresh_rate >= 59.9 and better(m, fast) then
      fast = m
    end
  end
  local m = fast or best
  if not m then
    return "preferred", nil
  end
  return string.format("%dx%d@%.2f", m.width, m.height, m.refresh_rate), m
end

local function tell(rule)
  local parts = {}
  for _, k in ipairs({ "mode", "position", "scale", "mirror", "disabled" }) do
    parts[#parts + 1] = tostring(rule[k])
  end
  local now = table.concat(parts, " ")
  if told[rule.output] ~= now then
    told[rule.output] = now
    hl.monitor(rule)
  end
end

function M.lid_shut()
  local f = io.open(os.getenv("DOTSHELL_LID") or "/proc/acpi/button/lid/LID/state", "r")
  if not f then
    return false
  end
  local state = f:read("*a") or ""
  f:close()
  return state:find("closed", 1, true) ~= nil
end

-- Whether there is another screen to look at. `gone`: one that is leaving.
function M.others(gone)
  local out = {}
  for _, monitor in ipairs(hl.get_monitors({ all = true })) do
    if outside(monitor) and monitor.name ~= gone then
      out[#out + 1] = monitor
    end
  end
  return out
end

local function panel_rule()
  for _, monitor in ipairs(profile.monitors) do
    if monitor.output == profile.panel then
      return monitor
    end
  end
  return { output = profile.panel, mode = "preferred", position = "auto", scale = "1" }
end

local function apply(gone)
  local base = panel_rule()
  local plans, shut, alone, rules = chosen(), M.lid_shut(), false, {}
  local at = 0
  for _, monitor in ipairs(M.others(gone)) do
    local plan = plans[called(monitor)] or {}
    local how = plan.how or "extend"
    -- Nothing to be seen on the laptop: what was to be the same is all there is.
    if shut and (how == "mirror" or how == "laptop") then
      how = "monitor"
    end
    local auto, m = mode(monitor)
    local rule = {
      output = monitor.name,
      mode = (plan.mode and plan.mode ~= "" and plan.mode ~= "auto") and plan.mode or auto,
      scale = tostring((plan.scale and plan.scale > 0) and plan.scale or (m and m.width >= 3840 and 2 or 1)),
      position = (plan.x and plan.y) and string.format("%dx%d", plan.x, plan.y) or "auto-right",
      disabled = false,
      mirror = "",
    }
    if how == "laptop" then
      rule = { output = monitor.name, disabled = true }
    elseif how == "mirror" then
      rule.mirror = profile.panel
      rule.position = "auto"
      rule.scale = "1"
    elseif how == "monitor" or shut then
      alone = true
      if how == "monitor" then
        rule.position = at == 0 and "0x0" or "auto-right"
        at = at + 1
      end
    end
    rules[#rules + 1] = rule
  end
  local panel = {
    output = profile.panel,
    mode = base.mode,
    position = #rules > 0 and "0x0" or base.position,
    scale = base.scale,
    disabled = false,
  }
  M.dark = alone
  if alone then
    panel = { output = profile.panel, disabled = true }
  end
  -- One comes before the other goes.
  if not alone then
    tell(panel)
  end
  for _, rule in ipairs(rules) do
    tell(rule)
  end
  if alone then
    tell(panel)
  end
end

-- `gone`: one that is leaving, and may still be in the list. (A mistake in here
-- is not to leave the laptop dark, nor without the rest of its config.)
function M.apply(gone)
  local ok, why = pcall(apply, gone)
  if not ok then
    print("displays: " .. tostring(why))
    hl.monitor(panel_rule())
  end
end

return M
