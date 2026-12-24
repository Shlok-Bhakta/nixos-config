return {
  monitors = {
    {
      output = "eDP-1",
      mode = "preferred",
      position = "auto",
      scale = "1",
    },
  },
  -- Its own screen; the others are displays.lua's and the display key's.
  panel = "eDP-1",
  power_aware_wallpaper = true,
  split_workspaces = false,
  gestures = {
    {
      fingers = 3,
      direction = "horizontal",
      action = "workspace",
    },
  },
  autostart = {
    "blueman-applet",
  },
  lock_on_start = true,
  kb_options = "caps:escape",
}
