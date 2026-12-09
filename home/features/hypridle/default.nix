{ pkgs, ... }:

{
  services.hypridle = {
    enable = true;
    package = pkgs.hypridle;
    settings = {
      "$lock_cmd" = "dotshell-lock";
      "$suspend_cmd" = "systemctl suspend || loginctl suspend";

      general = {
        lock_cmd = "dotshell-lock";
        before_sleep_cmd = "loginctl lock-session";
        # Wait until hyprlock actually holds the session lock. Auto-detect can
        # miss this and let deep S3 freeze the machine still unlocked.
        inhibit_sleep = 3;
      };

      listener = [
        # Five seconds' warning: dotshell dims the screen and counts down;
        # any input cancels it (and the lock with it).
        {
          timeout = 175;
          on-timeout = "dotshell msg idle warn 5";
          on-resume = "dotshell msg idle cancel";
        }
        {
          timeout = 180;
          on-timeout = "loginctl lock-session";
        }
        {
          timeout = 240;
          on-timeout = "hyprctl dispatch 'hl.dsp.dpms({ action = \"off\" })'";
          on-resume = "hyprctl dispatch 'hl.dsp.dpms({ action = \"on\" })'";
        }
        {
          timeout = 540;
          on-timeout = "$suspend_cmd";
        }
      ];
    };
  };
}
