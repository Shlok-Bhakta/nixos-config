// Moon and sun from the date alone; no network.
.pragma library

// 0 = new, 0.5 = full, counted from the new moon of 6 Jan 2000 18:14 UTC.
function moonPhase(date) {
    var p = (date.getTime() / 86400000 - 10962.76) / 29.530588853;
    return p - Math.floor(p);
}

// Hours of daylight at a latitude (degrees) on a day of the year (1-366).
function daylight(lat, day) {
    var dec = -23.44 * Math.cos(2 * Math.PI * (day + 10) / 365) * Math.PI / 180;
    var c = -Math.tan(lat * Math.PI / 180) * Math.tan(dec);
    // Beyond the polar circles the sun stays up, or down, all day.
    return 24 * Math.acos(Math.max(-1, Math.min(1, c))) / Math.PI;
}
