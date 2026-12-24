# From the splash to the desktop without waiting for what the desktop does
# not need (measured on the ThinkPad: 7 of the 32 seconds from the button).
{ config, lib, pkgs, ... }:
let
  user = "shlok";
  generation = config.home-manager.users.${user}.home.activationPackage;
  state = "$HOME/.local/state/home-manager";
in
{
  # NixOS has greetd wait until nothing else is starting, 5 s at the most, to
  # keep its text apart from the boot's on the console. There is none, and the
  # network alone takes longer than that.
  systemd.services.greetd.serviceConfig.Type = lib.mkForce "simple";

  # The home's files are linked again on every boot, before one can log in.
  # They are where they were unless another generation was booted, or the last
  # time did not get to the end.
  systemd.services."home-manager-${user}".serviceConfig = {
    ExecCondition = pkgs.writeShellScript "home-is-another" ''
      [ "$(${pkgs.coreutils}/bin/readlink "${state}/gcroots/current-home")" != ${generation} ] ||
        [ "$(${pkgs.coreutils}/bin/cat "${state}/finished" 2> /dev/null)" != ${generation} ]
    '';
    # (Until they all are: one that broke off half way is not to be taken for
    # finished by the generation that was there before it either.)
    ExecStartPre = pkgs.writeShellScript "home-is-none" ''
      ${pkgs.coreutils}/bin/rm -f "${state}/finished"
    '';
    ExecStartPost = pkgs.writeShellScript "home-is-this" ''
      echo ${generation} > "${state}/finished"
    '';
  };
}
