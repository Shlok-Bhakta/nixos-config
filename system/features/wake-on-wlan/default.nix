# Wake on wireless LAN: while suspended, the Wi-Fi card keeps listening and a
# magic packet from the home network wakes the laptop (crabcake has
# `wake-thinkpad`). Costs a little battery in sleep; Tailscale can't wake it,
# only a machine on the same network.
{
  # NetworkManager sets it per connection; 8 = magic packet
  # (NM_SETTING_WIRELESS_WAKE_ON_WLAN_MAGIC), here the default for all Wi-Fi.
  networking.networkmanager.settings.connection."wifi.wake-on-wlan" = 8;
}
