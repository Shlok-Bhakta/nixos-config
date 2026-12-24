{ ... }:

{
  services.udiskie = {
    enable = true;
    automount = true;
    # dotshell says when a drive comes or goes (sticks.rs).
    notify = false;
    tray = "auto";
  };
}
