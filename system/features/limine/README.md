# Limine (thinkpad bootloader)

Limine replaced systemd-boot so the generations menu can be themed
(Catppuccin Mocha over `wallpaper.png`, the boot splash's dot cluster).

## If Limine won't boot

systemd-boot's files and firmware entry are left in place when Limine is
installed, so the old menu is still one keypress away:

1. Power on and press **F12** (ThinkPad boot menu).
2. Pick **Linux Boot Manager**. That is systemd-boot, with every generation
   it had when Limine went in.
3. Once booted, go back to systemd-boot for good: in
   `hosts/thinkpad/configuration.nix` drop `../../system/features/limine`
   from `imports` and `nixos-rebuild switch`. systemd-boot reinstalls and
   puts itself first in the boot order again.

## Picking an older generation

Limine lists the newest 15 generations; arrow keys and Enter. Older ones:
`sudo nixos-rebuild switch --rollback`, or `nix-env -p
/nix/var/nix/profiles/system --list-generations` and switch to one.

## Changing the look

`default.nix` here: colours are RRGGBB (backgrounds TTRRGGBB, TT =
transparency). Regenerate `wallpaper.png` with the same dot layout as
`../boot-splash/dotshell/dotshell.script` if the splash changes.
