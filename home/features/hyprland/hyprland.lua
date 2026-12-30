local home = os.getenv("HOME")
package.path = home .. "/.config/hypr/?.lua;" .. home .. "/.config/hypr/?/init.lua;" .. package.path

local profile = require("profile")
local mainMod = "SUPER"

-- A laptop's screens: its own, and those that come and go (displays.lua).
local displays = profile.panel and require("displays")
if displays then
  -- For dotshell, after something was chosen: hyprctl eval 'displays_changed()'
  function displays_changed()
    displays.apply()
  end
end

-- Whether the mouse and the keys bring dark screens back. They do, unless the
-- lid is shut on the only one there is.
-- (`gone`: one that is leaving, and may still be in the list.)
local function wakes(gone)
  return not displays or not displays.lid_shut() or #displays.others(gone) > 0
end
local function set_wakes(yes, mouse)
  hl.config({ misc = { mouse_move_enables_dpms = yes and mouse ~= false, key_press_enables_dpms = yes } })
end

-- Tuck, in the power menu: the screens go dark and all else goes on, until the
-- mouse is moved or a key is pressed. For dotshell: hyprctl eval 'tuck()'
local tucked = false
function tuck()
  tucked = true
  -- (What was said about it is read first, and the hand leaves the mouse.)
  set_wakes(wakes(), false)
  hl.timer(function()
    hl.dispatch(hl.dsp.dpms({ action = "off" }))
  end, { timeout = 1800, type = "oneshot" })
  hl.timer(function()
    set_wakes(wakes())
  end, { timeout = 3300, type = "oneshot" })
end

-- Some monitors unplug themselves when they go dark, and are back a moment
-- later, lit. That is not somebody plugging one in: dark again, a few times.
local left, again = 0, 0
local function came_back()
  if not tucked or os.time() - left > 15 or again >= 3 then
    return
  end
  again = again + 1
  hl.timer(function()
    hl.dispatch(hl.dsp.dpms({ action = "off" }))
  end, { timeout = 1500, type = "oneshot" })
end

local configuredOutputs = {}
for _, monitor in ipairs(profile.monitors) do
  if not displays then
    hl.monitor(monitor)
  end
  configuredOutputs[monitor.output] = true
end
if displays then
  displays.apply()
  hl.on("monitor.removed", function(monitor)
    if tucked and monitor.dpms_status == false then
      left = os.time()
    else
      tucked, again = false, 0
    end
    displays.apply(monitor.name)
    set_wakes(wakes(monitor.name))
    -- The last one but the laptop's, which is shut: as if it was shut now.
    if displays.lid_shut() and #displays.others(monitor.name) == 0 then
      hl.exec_cmd("dotshell-lock")
      hl.exec_cmd(home .. "/.config/hypr/fn-keys.sh lid-shut")
    end
  end)
end

hl.on("monitor.added", function(monitor)
  if displays then
    displays.apply()
  end
  set_wakes(wakes())
  came_back()

  -- Profile outputs get the wallpaper at startup. Anything else is a hotplug,
  -- and awww-daemon only restores its (empty or stale) per-output cache.
  if configuredOutputs[monitor.name] then
    return
  end
  if profile.power_aware_wallpaper then
    hl.exec_cmd("thinkpad-wallpaper-output " .. monitor.name)
  else
    hl.exec_cmd("sleep 1; awww img -o " .. monitor.name .. " " .. home .. "/.config/hypr/wallpaper.gif")
  end
end)

hl.env("HYPRCURSOR_THEME", "bibata-ice-hypr")
hl.env("HYPRCURSOR_SIZE", "24")

hl.config({
  general = {
    gaps_in = 5,
    gaps_out = 5,
    border_size = 2,
    col = {
      active_border = "rgba(cba6f7ee)",
      inactive_border = "rgba(24273aaa)",
    },
    resize_on_border = false,
    allow_tearing = false,
    layout = "dwindle",
  },
  decoration = {
    rounding = 12,
    active_opacity = 1.0,
    inactive_opacity = 1.0,
    -- Glassy behind the bar and dropdowns. Battery turns blur off altogether
    -- (thinkpad-power-monitor), so the cost is only paid on AC.
    blur = {
      enabled = true,
      size = 6,
      passes = 3,
      vibrancy = 0.22,
      noise = 0.012,
      popups = true,
    },
  },
  dwindle = {
    preserve_split = true,
  },
  misc = {
    force_default_wallpaper = 0,
    -- The boot splash hands straight to Hyprland: its first frames are plain
    -- crust like the splash, with no logo or splash text.
    disable_hyprland_logo = true,
    disable_splash_rendering = true,
    background_color = "rgb(11111b)",
    mouse_move_enables_dpms = wakes(),
    key_press_enables_dpms = wakes(),
    -- If the lock screen dies, dotshell-lock hands the lock to hyprlock.
    allow_session_lock_restore = true,
  },
  input = {
    kb_layout = "us",
    kb_options = profile.kb_options or "",
    follow_mouse = 1,
    sensitivity = 0,
    touchpad = {
      natural_scroll = false,
    },
  },
  binds = {
    -- AeroSpace-style: workspaces remember where you came from, so
    -- SUPER + Tab keeps flipping between the last two.
    allow_workspace_cycles = true,
    -- In a tabbed group, SUPER + H / L switches tabs before leaving it.
    movefocus_cycles_groupfirst = true,
  },
  -- Tabbed groups (SUPER + ,): Catppuccin tabs matching the window borders.
  group = {
    col = {
      border_active = {
        colors = { "rgba(8aadf4ee)", "rgba(91d7e3ee)" },
        angle = 45,
      },
      border_inactive = "rgba(24273aaa)",
      border_locked_active = "rgba(f5a97fee)",
      border_locked_inactive = "rgba(24273aaa)",
    },
    groupbar = {
      font_family = "CaskaydiaCove Nerd Font",
      font_size = 12,
      font_weight_active = "bold",
      height = 22,
      gradients = true,
      rounding = 6,
      gradient_rounding = 6,
      gaps_in = 4,
      gaps_out = 4,
      indicator_height = 0,
      keep_upper_gap = false,
      text_color = "rgba(1e1e2eff)",
      text_color_inactive = "rgba(cdd6f4ff)",
      col = {
        active = "rgba(8aadf4ee)",
        inactive = "rgba(313244ee)",
        locked_active = "rgba(f5a97fee)",
        locked_inactive = "rgba(313244ee)",
      },
    },
  },
})

hl.curve("myBezier", {
  type = "bezier",
  points = {
    { 0.05, 0.9 },
    { 0.1, 1.05 },
  },
})

hl.animation({ leaf = "windows", enabled = true, speed = 1, bezier = "myBezier" })
hl.animation({ leaf = "windowsOut", enabled = true, speed = 0.25, bezier = "default" })
hl.animation({ leaf = "border", enabled = true, speed = 10, bezier = "default" })
hl.animation({ leaf = "borderangle", enabled = true, speed = 1.5, bezier = "default" })
hl.animation({ leaf = "workspaces", enabled = true, speed = 0.5, bezier = "default" })
hl.animation({ leaf = "fadeLayersIn", enabled = true, speed = 2, bezier = "default" })
hl.animation({ leaf = "fadeLayersOut", enabled = true, speed = 1.5, bezier = "default" })

hl.device({
  name = "epic-mouse-v1",
  sensitivity = -0.5,
})

if profile.gestures then
  for _, gesture in ipairs(profile.gestures) do
    hl.gesture(gesture)
  end
end

hl.on("hyprland.start", function()
  local commands = {
    "dbus-update-activation-environment --systemd DISPLAY HYPRLAND_INSTANCE_SIGNATURE WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE",
  }

  if profile.lock_on_start then
    table.insert(commands, "dotshell-lock")
  end

  -- graphical-session.target has RefuseManualStart, so start session
  -- services directly after the compositor env is imported.
  table.insert(commands, "sleep 1; systemctl --user start hypridle.service")
  -- graphical-session-pre.target never fires here either, so start the
  -- secret service directly. T3 Code (Electron safeStorage) needs it to
  -- save remote environments.
  table.insert(commands, "systemctl --user start gnome-keyring.service")
  table.insert(
    commands,
    "systemctl --user import-environment WAYLAND_DISPLAY DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE HYPRLAND_INSTANCE_SIGNATURE; systemctl --user restart cliphist.service cliphist-images.service; systemctl --user start app-com.mitchellh.ghostty.service"
  )
  table.insert(commands, "awww-daemon")
  -- Bar, dropdowns, notifications and launcher (home/features/dotshell).
  -- The launcher draws app icons; it needs to know the icon theme.
  table.insert(commands, "sleep 1; QS_ICON_THEME=candy-icons dotshell-keep")

  if profile.power_aware_wallpaper then
    table.insert(commands, "sleep 1; systemctl --user restart thinkpad-power-monitor.service")
  else
    table.insert(commands, "sleep 1; awww img " .. home .. "/.config/hypr/wallpaper.gif")
  end

  for _, command in ipairs(profile.autostart or {}) do
    table.insert(commands, command)
  end

  if profile.primary_monitor then
    table.insert(commands, "xrandr --output " .. profile.primary_monitor .. " --primary")
  end

  for _, command in ipairs(commands) do
    hl.exec_cmd(command)
  end
end)

-- desc is "Group: what it does"; dotshell's cheatsheet (SUPER + /) lists
-- binds by it. Options are copied, since several binds share a table.
local function bind(keys, dispatcher, desc, options)
  if type(desc) == "table" then
    desc, options = nil, desc
  end
  local o = {}
  for k, v in pairs(options or {}) do
    o[k] = v
  end
  if desc then
    o.description = desc
  end
  hl.bind(keys, dispatcher, o)
end

local function mod(keys)
  return mainMod .. " + " .. keys
end

--------------------------------------------------------------------------------
-- AeroSpace-style layout
--
--   SUPER + 1-9, 0, A-Z (not H J K L V) focus workspace (follows it to its monitor)
--     again, once there                 the next window on it
--   SUPER + SHIFT + same key            move window to that workspace
--   SUPER + CTRL + Return               everything back in its place (`places`)
--   SUPER held alone                    the keyboard, with what is on each key
--   SUPER + H J K L / arrows            focus window in that direction
--   SUPER + SHIFT + H J K L / arrows    move window in that direction
--   SUPER + Tab                         back to previous workspace
--   ALT + Tab                           back to the last used window (hold ALT: any of them)
--   SUPER + SHIFT + Tab                 send current workspace to next monitor
--   SUPER + SHIFT + /                   flip split direction
--   SUPER + ,                           toggle tabbed group (accordion)
--   SUPER + - / =                       shrink / grow window
--   SUPER + SHIFT + ;                   service mode (Esc to leave)
--
-- Apps and actions live on SUPER + CTRL so every plain letter stays free:
--   SUPER + Space     launcher           SUPER + Return     terminal (Ghostty)
--   SUPER + CTRL + B  browser            SUPER + CTRL + E   files
--   SUPER + CTRL + Y  VS Code            SUPER + V          clipboard
--   SUPER + CTRL + R  calculator         SUPER + CTRL + Space  emoji
--   CTRL + ALT + Delete  power menu (the launcher's last list)
--   SUPER + CTRL + S  screenshot         SUPER + CTRL + C   color picker
--   SUPER + CTRL + M  draw on it         SUPER + CTRL + D   save it
--   SUPER + CTRL + SHIFT + S  record the screen; again, or a click on the bar's sign: end
--   SUPER + CTRL + W  close window       SUPER + CTRL + F   fullscreen
--   SUPER + CTRL + T  toggle floating    SUPER + CTRL + Q   lock (like macOS)
--   SUPER + CTRL + N  notifications      SUPER + CTRL + A   calendar (agenda)
--   SUPER + /         keybind cheatsheet
--   SUPER + `         scratchpad         SUPER + SHIFT + `  send to scratchpad
--------------------------------------------------------------------------------

local workspaceKeys = { "1", "2", "3", "4", "5", "6", "7", "8", "9", "0" }
-- H J K L focus windows and V is clipboard, so they are not workspaces.
for letter in ("ABCDEFGIMNOPQRSTUWXYZ"):gmatch(".") do
  table.insert(workspaceKeys, letter)
end

-- A key's workspace is its place in that list, so letters are 11 and up, only
-- shown as letters. Hyprland orders, slides and swipes numbers alone the way
-- the bar shows them: named workspaces come before 1 and wrap round.
for workspace, key in ipairs(workspaceKeys) do
  if workspace > 10 then
    hl.workspace_rule({ workspace = tostring(workspace), default_name = key })
  end
  -- Once more, on the one that is there: the next window on it.
  bind(mod(key), function()
    local here = hl.get_active_workspace()
    if here and here.id == workspace and not hl.get_active_special_workspace() then
      hl.dispatch(hl.dsp.window.cycle_next({ next = true }))
    else
      hl.dispatch(hl.dsp.focus({ workspace = workspace }))
    end
  end, "Workspaces: Go to workspace")
  bind(mod("SHIFT + " .. key), hl.dsp.window.move({ workspace = workspace }), "Workspaces: Move window there")
end

-- What is open every day, and where: SUPER + CTRL + Return opens what is not
-- there and puts back what is somewhere else, all without leaving this
-- workspace. (`own`: there are many of them, and those elsewhere stay.)
local places = {
  { name = "Terminal", key = "1", class = "com.mitchellh.ghostty", run = "ghostty +new-window || ghostty", own = true },
  { name = "Browser", key = "B", class = "ardia", run = "ardia" },
  { name = "T3 Code", key = "P", class = "com.t3tools.T3Code", run = "t3code-desktop" },
  { name = "Discord", key = "D", class = "discord", run = "discord" },
}
for _, place in ipairs(places) do
  for workspace, key in ipairs(workspaceKeys) do
    if key == place.key then
      place.workspace = workspace
    end
  end
  -- On only while it is waited for: any other of its windows opens where one is.
  place.rule = hl.window_rule({
    name = "place-" .. place.key:lower(),
    match = { initial_class = "^" .. place.class:gsub("%.", "\\.") .. "$" },
    workspace = place.workspace .. " silent",
  })
  place.rule:set_enabled(false)
end

local placesClock
hl.on("window.open", function(w)
  for _, place in ipairs(places) do
    if place.waited and w.initial_class == place.class then
      if place.own then
        place.waited = false
        place.rule:set_enabled(false)
      end
      -- (It opened silently, also if one is there already.)
      local here = hl.get_active_workspace()
      if here and here.id == place.workspace and not hl.get_active_window() then
        hl.dispatch(hl.dsp.focus({ window = w }))
      end
    end
  end
end)

local function allInPlace()
  local opened, moved = {}, 0
  for _, place in ipairs(places) do
    local there, last = false, nil
    for _, w in ipairs(hl.get_windows()) do
      if w.initial_class == place.class and w.workspace then
        there = there or w.workspace.id == place.workspace
        if not last or w.focus_history_id < last.focus_history_id then
          last = w
        end
      end
    end
    if not there and last and not place.own then
      hl.dispatch(hl.dsp.window.move({ workspace = place.workspace, window = last, follow = false }))
      moved = moved + 1
    elseif not there and not place.waited then
      place.waited = true
      place.rule:set_enabled(true)
      hl.exec_cmd(place.run)
      table.insert(opened, place.name)
    end
  end
  -- (An application may take its time, and open another window first.)
  if placesClock then
    placesClock:set_enabled(false)
  end
  placesClock = hl.timer(function()
    for _, place in ipairs(places) do
      place.waited = false
      place.rule:set_enabled(false)
    end
  end, { timeout = 45000, type = "oneshot" })
  local words = "Everything is in its place"
  if #opened > 0 then
    local final = table.remove(opened)
    words = "Opening " .. (#opened > 0 and table.concat(opened, ", ") .. " and " or "") .. final
  elseif moved > 0 then
    words = "Everything is back in its place"
  end
  hl.exec_cmd("dotshell msg say '" .. words .. "'")
end

-- SUPER held alone for 600 ms (input:repeat_delay's default): dotshell shows
-- the keyboard with the windows on each key (keybed/), until SUPER is let go.
-- It hears so on the event socket; no process starts. Any key, button or
-- scroll in between calls the long press off. Neither bind takes SUPER from
-- anything (non_consuming), and the release is told after a chord or a scroll
-- (transparent) and under the lock (locked) too, so the keyboard cannot stay.
hl.bind("SUPER_L", hl.dsp.event("keybed down"), { long_press = true, non_consuming = true, description = "Workspaces: Keyboard map" })
hl.bind("SUPER_L", hl.dsp.event("keybed up"), { release = true, non_consuming = true, transparent = true, locked = true })

-- Something is shown for as long as a modifier is held, and one key steps
-- through it:
--
--   ALT + Tab  the windows as they were last used (src/cut). Tab goes older,
--              SHIFT + Tab newer, letting go of ALT focuses the one in the gate.
--              Which windows, in which order, and which one is in the gate is
--              kept here and dotshell is told: it only shows it. So the switch
--              needs no dotshell, and takes no time to wait for it.
--
-- Escape or any other key backs out (and that other key does what it always
-- does).
--
-- There is no submap in this, so none can stay on: a hold is only the table
-- below, and what listens to the keys does so only while it is there. It ends,
-- whatever dotshell does or does not do, with the first of these:
--   * the modifier goes up (told here before any bind, submap or inhibitor,
--     and under the lock too)
--   * a key that is neither its own nor SHIFT, a click or scroll, the lid
--   * a look every second finds the modifier up (another VT or an unplugged
--     keyboard took the key up with it)
--   * nothing pressed for 30 s
--   * the config is read again: all of this starts afresh
-- dotshell hears of each step on the event socket; no process starts for a
-- tap. It has its own ways out for when it hears nothing more.
local SHIFT_KEYS = { [50] = true, [62] = true } -- xkb codes: evdev's and 8
local ESCAPE_KEYS = { [9] = true, [66] = true } -- (Caps Lock is one)
local hold, keysHeard, closeHeard, holdClock

-- On only during a hold: an application has these keys otherwise.
local holdBinds = {}

local function tell(of, what)
  hl.dispatch(hl.dsp.event(of.name .. " " .. what))
end

-- Whether its modifier is down, on either side (but for the key `but`).
local function heldDown(of, but)
  for code in pairs(of.mods) do
    if code ~= but and hl.is_key_down(code) then
      return true
    end
  end
  return false
end

local function quiet()
  for _, b in ipairs(holdBinds) do
    b:set_enabled(false)
  end
end

local function endHold()
  hold = nil
  quiet()
  if holdClock then
    holdClock:set_enabled(false)
  end
  if keysHeard then
    keysHeard:remove()
    keysHeard = nil
  end
  if closeHeard then
    closeHeard:remove()
    closeHeard = nil
  end
end

-- Backing out. What called it off may be Escape, whose bind comes after this:
-- that one is still there for it, until the next key.
local function callOff()
  if hold and not hold.over then
    hold.over = true
    tell(hold.of, "off")
  end
end

local function heldKey(code, time, state)
  local h = hold
  if not h or h.over and not h.of.after then
    return endHold()
  end
  if state ~= 0 and not ESCAPE_KEYS[code] and code ~= h.of.key and not h.of.mods[code] and not SHIFT_KEYS[code] then
    h.heard = true
  end
  if state == 0 and h.of.mods[code] and not heldDown(h.of, code) then
    endHold()
    if not h.over then
      h.of.up(h, time)
    end
    if h.of.after then
      h.of.after(h)
    end
  elseif h.over then
    quiet()
  elseif state ~= 0 then
    if code == h.of.key then
      h.at = time
    elseif not h.of.mods[code] and not SHIFT_KEYS[code] then
      callOff()
    end
  end
end

local function holdTick()
  if not hold or hold.over and not hold.of.after then
    return endHold()
  end
  if not heldDown(hold.of) then
    callOff()
    return endHold()
  end
  if hold.over then
    return
  end
  hold.ticks = hold.ticks + 1
  if hold.ticks > 30 then
    callOff()
    quiet()
    if not hold.of.after then
      endHold()
    end
    return
  end
  tell(hold.of, "held")
end

-- A tap of its key: the first begins the hold, those after it are steps.
local function heldTap(of, newer)
  if hold and not hold.over and hold.of == of then
    hold.taps = hold.taps + 1
    hold.ticks = 0
    return of.step(hold, newer)
  end
  -- (The modifier is on a key nobody knows: there will be no letting go of it.)
  if not heldDown(of) then
    return
  end
  callOff()
  endHold()
  hold = { of = of, taps = 1, ticks = 0, at = 0 }
  keysHeard = hl.on("input.keyboard.key", heldKey)
  for _, b in ipairs(holdBinds) do
    b:set_enabled(true)
  end
  if holdClock then
    holdClock:set_enabled(true)
  else
    holdClock = hl.timer(holdTick, { timeout = 1000, type = "repeat" })
  end
  of.begin(hold, newer)
end

-- The windows. Told to dotshell, by their stable ids (which are what their
-- pictures are asked for by):
--   ready <id> <id> <id> ...   ALT + Tab: the one in the gate, then all of
--                              them from the last used on
--   older|newer <id> <ms>      this one is in the gate; if it was before, that
--                              was the end of the film
--   list <id> <id> ...         one was closed: the same as ready, no tap
--   land <id> <ms>             ALT is up and this one has the focus
--   off, held                  as above
local cut = { name = "cut", mods = { [64] = true, [108] = true }, key = 23 }

-- An event is at most 1024 characters long.
local MOST = 60

local function same(a, b)
  return a and b and a.stable_id ~= nil and a.stable_id == b.stable_id
end

-- Windows from the last used on. Those one could not be taken to are left
-- out: swallowed ones, and those on a scratchpad that is put away (it has a
-- key for that). Tabs of a group are windows like any other.
local function lastUsed()
  local list = {}
  for _, w in ipairs(hl.get_windows()) do
    local space = w.workspace
    if space and w.focus_history_id >= 0 and (w.group or not w.hidden) and (space.visible or not space.special) then
      table.insert(list, { w = w, n = w.focus_history_id })
    end
  end
  table.sort(list, function(a, b)
    return a.n < b.n
  end)
  for i, e in ipairs(list) do
    list[i] = i <= MOST and e.w or nil
  end
  return list
end

-- Something has the keyboard to itself (the launcher, a prompt): no window
-- would get it. (Not the bench a screenshot is marked on: that is put away as
-- soon as `ready` is heard, long before ALT is up.)
local function keyboardTaken()
  for _, l in ipairs(hl.get_layers()) do
    if l.mapped and l.namespace ~= "dotshell-bench" and l.keyboard_interactivity == 1 and l.layer >= 2 then
      return true
    end
  end
  return false
end

local function reel(h)
  local ids = { h.list[h.gate].stable_id }
  for _, w in ipairs(h.list) do
    table.insert(ids, w.stable_id)
  end
  return table.concat(ids, " ")
end

function cut.begin(h, newer)
  h.from = hl.get_active_window()
  h.list = keyboardTaken() and {} or lastUsed()
  -- (One that has the focus may not be the first of them: the focus can be
  -- nowhere, on an empty workspace, and then the last used is what is wanted.)
  local first = same(h.list[1], h.from)
  h.gate = (first and not newer) and 2 or 1
  if #h.list < (first and 2 or 1) then
    -- Nowhere to go. (The hold is there still, for ALT: see `after`.)
    h.list = nil
    return
  end
  closeHeard = hl.on("window.close", function(w)
    cut.closed(w)
  end)
  tell(cut, "ready " .. reel(h))
end

function cut.step(h, newer)
  if not h.list then
    return
  end
  h.gate = math.max(1, math.min(#h.list, h.gate + (newer and -1 or 1)))
  tell(cut, (newer and "newer " or "older ") .. h.list[h.gate].stable_id .. " " .. h.at)
end

-- What was in the gate stays there; if that is the one, the next older.
function cut.closed(w)
  local h = hold
  if not h or h.over or not h.list then
    return
  end
  for i, one in ipairs(h.list) do
    if same(one, w) then
      table.remove(h.list, i)
      if #h.list == 0 then
        h.list = nil
        return tell(cut, "off")
      end
      if i < h.gate or h.gate > #h.list then
        h.gate = h.gate - 1
      end
      return tell(cut, "list " .. reel(h))
    end
  end
end

function cut.up(h, time)
  local to = h.list and h.list[h.gate]
  if not to then
    return
  end
  if to.mapped and not same(to, hl.get_active_window()) then
    hl.dispatch(hl.dsp.focus({ window = to }))
    -- (It can be refused: a window behind its own dialog, the lock.)
    if same(to, hl.get_active_window()) then
      return tell(cut, "land " .. to.stable_id .. " " .. time)
    end
  end
  tell(cut, "off")
end

-- The window that had the focus saw ALT go down and, if it still has it, will
-- see it come up, with nothing in between: that opens a menu bar. So it gets a
-- tap of Control first, which means nothing to anyone. Not if it was another
-- key that called it off: the window saw that one, and if it is still down,
-- Control would make another key of it.
function cut.after(h)
  if not h.heard and same(h.from, hl.get_active_window()) then
    hl.dispatch(hl.dsp.send_key_state({ mods = "ALT", key = "Control_L", state = "down" }))
    hl.dispatch(hl.dsp.send_key_state({ mods = "ALT", key = "Control_L", state = "up" }))
  end
end

bind("ALT + Tab", function()
  heldTap(cut, false)
end, "Windows: Last used, Tab for older")
bind("ALT + SHIFT + Tab", function()
  heldTap(cut, true)
end)

holdBinds = {
  -- heldKey has called it off. This only keeps the key from the window.
  hl.bind("Escape", function()
    return { pass_event = not hold }
  end, { ignore_mods = true }),
  hl.bind("switch:on:Lid Switch", callOff, { locked = true, non_consuming = true }),
}
-- Any button, whatever else is held, and the window or bind still gets it.
for _, key in ipairs({ "mouse:272", "mouse:273", "mouse:274", "mouse:275", "mouse:276", "mouse_down", "mouse_up", "mouse_left", "mouse_right" }) do
  table.insert(holdBinds, hl.bind(key, callOff, { ignore_mods = true, non_consuming = true }))
end
quiet()

-- Clicking or scrolling with SUPER puts the keyboard map away too.
for _, key in ipairs({ "mouse:272", "mouse:273", "mouse:274", "mouse_down", "mouse_up" }) do
  hl.bind(mod(key), function()
    hl.dispatch(hl.dsp.event("keybed up"))
  end, { non_consuming = true })
end

local directions = {
  { keys = { "H", "left" }, direction = "left" },
  { keys = { "J", "down" }, direction = "down" },
  { keys = { "K", "up" }, direction = "up" },
  { keys = { "L", "right" }, direction = "right" },
}
for _, entry in ipairs(directions) do
  for _, key in ipairs(entry.keys) do
    bind(mod(key), hl.dsp.focus({ direction = entry.direction }), "Windows: Focus " .. entry.direction)
    bind(mod("SHIFT + " .. key), hl.dsp.window.move({ direction = entry.direction }), "Windows: Move " .. entry.direction)
  end
end

bind(mod("Tab"), hl.dsp.focus({ workspace = "previous" }), "Workspaces: Previous workspace")
bind(mod("SHIFT + Tab"), function()
  if #hl.get_monitors() < 2 then
    hl.exec_cmd("dotshell msg say There is no other screen")
  else
    hl.dispatch(hl.dsp.workspace.move({ monitor = "+1" }))
  end
end, "Workspaces: Send to next monitor")
bind(mod("SHIFT + slash"), hl.dsp.layout("togglesplit"), "Windows: Flip split")
bind(mod("comma"), hl.dsp.group.toggle(), "Windows: Tabbed group")
bind(mod("minus"), hl.dsp.window.resize({ x = -50, y = -50, relative = true }), "Windows: Shrink", { repeating = true })
bind(mod("equal"), hl.dsp.window.resize({ x = 50, y = 50, relative = true }), "Windows: Grow", { repeating = true })
bind(mod("ALT + left"), hl.dsp.window.resize({ x = -15, y = 0, relative = true }), "Windows: Nudge size", { repeating = true })
bind(mod("ALT + right"), hl.dsp.window.resize({ x = 15, y = 0, relative = true }), "Windows: Nudge size", { repeating = true })
bind(mod("ALT + up"), hl.dsp.window.resize({ x = 0, y = -15, relative = true }), "Windows: Nudge size", { repeating = true })
bind(mod("ALT + down"), hl.dsp.window.resize({ x = 0, y = 15, relative = true }), "Windows: Nudge size", { repeating = true })
bind(mod("mouse_down"), hl.dsp.focus({ workspace = "e+1" }), "Workspaces: Next / previous")
bind(mod("mouse_up"), hl.dsp.focus({ workspace = "e-1" }), "Workspaces: Next / previous")
bind(mod("mouse:272"), hl.dsp.window.drag(), "Windows: Drag", { mouse = true })
bind(mod("mouse:273"), hl.dsp.window.resize(), "Windows: Resize", { mouse = true })

-- Service mode, like AeroSpace's: one action, then back to normal.
bind(mod("SHIFT + semicolon"), function()
  hl.dispatch(hl.dsp.submap("service"))
  hl.exec_cmd("dotshell msg mode 'F float  ·  P pseudotile  ·  R reload  ·  Backspace close'")
end, "Service mode: Enter")
hl.define_submap("service", "reset", function()
  bind("Escape", hl.dsp.submap("reset"), "Service mode: Leave")
  bind("R", function()
    hl.exec_cmd("dotshell msg say Reading the config again")
    hl.dispatch(hl.dsp.reload_config())
  end, "Service mode: Reload config")
  bind("F", hl.dsp.window.float({ action = "toggle" }), "Service mode: Float")
  bind("P", hl.dsp.window.pseudo(), "Service mode: Pseudotile")
  bind("Backspace", hl.dsp.window.close(), "Service mode: Close window")
end)

-- (The bar says that it is on its way, if it takes a while.)
local function opens(name, run)
  return hl.dsp.exec_cmd("dotshell msg opening " .. name .. " & " .. run)
end

bind(mod("Space"), hl.dsp.exec_cmd("dotshell msg launcher toggle"), "Launch: Launcher")
bind(mod("SHIFT + Space"), hl.dsp.exec_cmd("dotshell msg launcher mode apps"), "Launch: Apps")
bind(mod("Return"), hl.dsp.exec_cmd("ghostty +new-window || ghostty"), "Launch: Terminal")
bind(mod("CTRL + Return"), allInPlace, "Launch: Everything in its place")
bind(mod("CTRL + B"), opens("Browser", "ardia"), "Launch: Browser")
bind(mod("CTRL + E"), opens("Files", "nautilus"), "Launch: Files")
bind(mod("CTRL + Y"), opens("VS Code", "code"), "Launch: VS Code")
-- The launcher's other lists, opened straight to; the same keys close them.
bind(mod("CTRL + R"), hl.dsp.exec_cmd("dotshell msg launcher mode calc"), "Launch: Calculator")
bind(mod("CTRL + Space"), hl.dsp.exec_cmd("dotshell msg launcher mode emoji"), "Launch: Emoji")
bind(mod("V"), hl.dsp.exec_cmd(home .. "/.config/hypr/clipboard.sh"), "Launch: Clipboard")
-- A screenshot you can pick up (dotshell's src/contact). `dotshell msg shot`
-- answers once the screens are frozen; when the shell is not there or cannot
-- take the picture it fails, and the whole screen is copied instead. (It takes
-- the keyboard map and what is fading off the screen first.)
local screenshot = "dotshell msg shot || grim - | wl-copy"
bind(mod("CTRL + S"), hl.dsp.exec_cmd(screenshot), "Shell: Screenshot")
bind("Print", hl.dsp.exec_cmd(screenshot), "Shell: Screenshot")
-- The one just taken, while it is in its corner: drawn on, or saved. (With
-- none there the first takes one to be drawn on.)
bind(mod("CTRL + M"), hl.dsp.exec_cmd("dotshell msg mark"), "Shell: Draw on a screenshot")
bind(mod("CTRL + D"), hl.dsp.exec_cmd("dotshell msg keep"), "Shell: Save the screenshot")
-- The same, with SHIFT, and it films (src/take); while it does, the keys end it.
bind("SHIFT + Print", hl.dsp.exec_cmd("dotshell msg take"), "Shell: Record")
bind(mod("CTRL + SHIFT + S"), hl.dsp.exec_cmd("dotshell msg take"), "Shell: Record")
-- One pixel of the frozen screen, and its colour (src/contact/loupe.rs).
bind(mod("CTRL + C"), hl.dsp.exec_cmd("dotshell msg pick || hyprpicker 2>/dev/null | wl-copy"), "Shell: Color picker")
-- What you copied, as a QR code for the phone (src/pocket.rs).
bind(mod("CTRL + V"), hl.dsp.exec_cmd("dotshell msg pocket"), "Shell: Clipboard to phone")
bind(mod("CTRL + W"), hl.dsp.window.close(), "Windows: Close")
bind(mod("CTRL + F"), hl.dsp.window.fullscreen(), "Windows: Fullscreen")
bind(mod("CTRL + T"), hl.dsp.window.float({ action = "toggle" }), "Windows: Float")
bind(mod("CTRL + Q"), hl.dsp.exec_cmd("dotshell-lock"), "Shell: Lock")
bind(mod("CTRL + N"), hl.dsp.exec_cmd("dotshell msg panel toggle Notif"), "Shell: Notifications")
bind(mod("CTRL + A"), hl.dsp.exec_cmd("dotshell msg panel toggle Clock"), "Shell: Calendar")
-- The cheatsheet reads these binds from Hyprland each time it opens.
bind(mod("slash"), hl.dsp.exec_cmd("dotshell msg cheats toggle"), "Shell: Keybinds")
bind(mod("CTRL + SHIFT + E"), hl.dsp.exit(), "Shell: Log out")
-- (One with nothing on it is not to be seen, and still has the keyboard.)
bind(mod("grave"), function()
  local some = hl.get_active_special_workspace() ~= nil
  for _, w in ipairs(hl.get_windows()) do
    some = some or (w.workspace and w.workspace.name == "special:magic")
  end
  if some then
    hl.dispatch(hl.dsp.workspace.toggle_special("magic"))
  else
    hl.exec_cmd("dotshell msg say The scratchpad is empty")
  end
end, "Workspaces: Scratchpad")
bind(mod("SHIFT + grave"), hl.dsp.window.move({ workspace = "special:magic" }), "Workspaces: Send to scratchpad")
bind("CTRL + ALT + Delete", hl.dsp.exec_cmd("dotshell msg launcher mode power"), "Shell: Power menu")

-- Lid close must lock immediately. logind suspends in parallel; without this
-- bind (and hypridle inhibit_sleep) resume can come back unlocked. With a
-- monitor plugged in neither happens: the work goes on over there.
bind("switch:on:Lid Switch", function()
  set_wakes(wakes())
  if displays and #displays.others() > 0 then
    displays.apply()
    return
  end
  hl.exec_cmd("dotshell-lock")
  -- Super caffeinate (hold the Caffeinate button, plugged in) keeps the laptop
  -- on with the lid shut: then the screen goes off once it has locked.
  hl.exec_cmd(home .. "/.config/hypr/fn-keys.sh lid-shut")
end, "Media: Lock on lid close", { locked = true })
bind("switch:off:Lid Switch", function()
  if displays then
    displays.apply()
  end
  set_wakes(wakes())
  hl.dispatch(hl.dsp.dpms({ action = "on" }))
end, "Media: Screen on, lid open", { locked = true })

local fnKeys = home .. "/.config/hypr/fn-keys.sh"
local mediaRepeat = { locked = true, repeating = true }
local mediaOnce = { locked = true }

bind("XF86AudioRaiseVolume", hl.dsp.exec_cmd("wpctl set-volume -l 1.0 @DEFAULT_AUDIO_SINK@ 5%+"), "Media: Volume", mediaRepeat)
bind("XF86AudioLowerVolume", hl.dsp.exec_cmd("wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%-"), "Media: Volume", mediaRepeat)
bind("XF86AudioMute", hl.dsp.exec_cmd("wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle"), "Media: Mute", mediaOnce)
bind("XF86AudioMicMute", hl.dsp.exec_cmd("wpctl set-mute @DEFAULT_AUDIO_SOURCE@ toggle"), "Media: Mute mic", mediaOnce)
-- What played last is what these mean, also once it is paused (dotshell's
-- src/media.rs); playerctl does it when the shell is not there.
bind("XF86AudioPlay", hl.dsp.exec_cmd("dotshell msg media toggle || playerctl play-pause"), "Media: Play / pause", mediaOnce)
bind("XF86AudioPause", hl.dsp.exec_cmd("dotshell msg media toggle || playerctl play-pause"), "Media: Play / pause", mediaOnce)
-- A tap is the next one or the one before. Held, it goes through this one,
-- 5 s at a time, until it is let go.
for key, does in pairs({ XF86AudioNext = { "next", "forward", "5+" }, XF86AudioPrev = { "previous", "back", "5-" } }) do
  local clock, went, steps
  bind(key, function()
    went, steps = false, 0
    if clock then
      clock:set_enabled(false)
    end
    clock = hl.timer(function()
      went = true
      steps = steps + 1
      -- (Half a minute of it: the key's going up was not heard.)
      if steps > 100 then
        return clock:set_enabled(false)
      end
      clock:set_timeout(300)
      hl.exec_cmd("dotshell msg media " .. does[2] .. " || playerctl position " .. does[3])
    end, { timeout = 450, type = "repeat" })
  end, "Media: Previous / next, hold to go through", mediaOnce)
  hl.bind(key, function()
    if clock then
      clock:set_enabled(false)
      clock = nil
    end
    if went == false then
      hl.exec_cmd("dotshell msg media " .. does[1] .. " || playerctl " .. does[1])
    end
    went = nil
  end, { locked = true, release = true })
end
-- The laptop's own light, unless its screen is off and a monitor is all there
-- is to look at. (With both on, the monitor's is on the display key's sheet.)
local function brightness(way, by)
  return function()
    if displays and displays.dark then
      hl.exec_cmd("dotshell msg light " .. way)
    else
      hl.exec_cmd("brightnessctl --class backlight set " .. by)
    end
  end
end
bind("XF86MonBrightnessUp", brightness("up", "5%+"), "Media: Brightness", mediaRepeat)
bind("XF86MonBrightnessDown", brightness("down", "5%-"), "Media: Brightness", mediaRepeat)
bind("XF86Display", hl.dsp.exec_cmd("dotshell msg displays"), "Media: Displays", mediaOnce)
bind("XF86WLAN", hl.dsp.exec_cmd("bash " .. fnKeys .. " wifi"), "Media: Wi-Fi", mediaOnce)
bind("XF86Tools", hl.dsp.exec_cmd("dotshell msg panel toggle Settings"), "Media: Settings")
bind("XF86Bluetooth", hl.dsp.exec_cmd("bash " .. fnKeys .. " bluetooth"), "Media: Bluetooth", mediaOnce)
bind("XF86Keyboard", hl.dsp.exec_cmd("bash " .. fnKeys .. " kbd-backlight"), "Media: Keyboard light", mediaOnce)
bind("XF86Search", hl.dsp.exec_cmd("dotshell msg launcher toggle"), "Launch: Launcher", mediaOnce)
bind("XF86Favorites", hl.dsp.exec_cmd("dotshell msg launcher toggle"), "Launch: Launcher", mediaOnce)

local function borderRule(name, match, colors)
  hl.window_rule({
    name = name,
    match = match,
    border_color = {
      colors = colors,
      angle = 45,
    },
  })
end

-- dotshell's bar, launcher and pills are translucent; blur what is behind
-- them, but not behind their fully transparent parts.
hl.layer_rule({
  name = "dotshell-blur",
  -- Not the calendar blind, the dropdowns, the tip or the toasts: they are
  -- opaque (or as good as), and their surfaces keep all the room they may need (they never resize
  -- while shown), so most of it is clear. And blur would come and go in one
  -- frame behind a card that is fading, as it passes ignore_alpha.
  match = { namespace = "^dotshell-(bar|osd|launcher|cheats|idle)$" },
  blur = true,
  blur_popups = true,
  ignore_alpha = 0.3,
})

-- dotshell animates its own surfaces; Hyprland's fade and pop-in on top
-- stretched and smeared them as they opened and closed. (A name has to match
-- in full: "^dotshell" alone is none of them.) The other three get Hyprland's
-- fade, a short one, for the dimming round them to come and go with.
hl.layer_rule({
  name = "dotshell-no-anim",
  match = { namespace = "^dotshell-(bar|panel|toasts|tip|osd|blind|keybed|cut|frozen|shot|print|take|bench)$" },
  no_anim = true,
})

-- The launcher, the cheatsheet and a code are only their sheets; Hyprland dims the
-- rest of the screen.
hl.layer_rule({
  name = "dotshell-launcher-dim",
  match = { namespace = "^dotshell-(launcher|cheats|pocket)$" },
  dim_around = true,
})

-- The countdown before an idle lock: the screen dims around its pill.
hl.layer_rule({
  name = "dotshell-idle-dim",
  match = { namespace = "^dotshell-idle$" },
  dim_around = true,
})

-- dotmirror (the iPhone's screen) floats, phone-shaped, in the middle.
hl.window_rule({
  name = "dotmirror-float",
  match = { class = "^dotmirror$" },
  float = true,
  center = true,
})

-- The timer's tiny window (dotshell timer small): over everything, on every
-- workspace, in the corner until it is pulled elsewhere.
hl.window_rule({
  name = "timer-small",
  match = { class = "^dotshell-timer-small$" },
  float = true,
  pin = true,
  no_initial_focus = true,
  move = "monitor_w-228 monitor_h-88",
})

hl.window_rule({
  name = "suppress-maximize-events",
  match = { class = ".*" },
  suppress_event = "maximize",
})

borderRule("browser-border", { class = "^ardia.*" }, {
  "rgba(f9e2afee)",
  "rgba(f9e2afee)",
})
borderRule("youtube-border", { title = ".*YouTube.*" }, {
  "rgba(e78284ee)",
  "rgba(ea999cee)",
})
borderRule("catppuccin-title-border", { title = ".*[Cc]atppuccin.*" }, {
  "rgba(cba6f7ee)",
  "rgba(f38ba8ee)",
  "rgba(fab387ee)",
  "rgba(a6e3a1ee)",
  "rgba(74c7ecee)",
})
borderRule("code-border", { class = "code-url-handler" }, {
  "rgba(8bd5caee)",
  "rgba(91d7e3ee)",
})
borderRule("discord-border", { class = "discord" }, {
  "rgba(7287fdee)",
  "rgba(209fb5ee)",
})
borderRule("floating-border", { float = true }, {
  "rgba(f5e0dcee)",
  "rgba(f2cdcdee)",
})
