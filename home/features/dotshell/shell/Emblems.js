// App icons as dots: the pixel reading behind Emblem.qml, and a cache of the
// result so an icon is only ever read once per grid size.
.pragma library

var cache = {};

// FNV-1a; seeds identicons and anything else that must be stable per name.
function hash(s) {
    var h = 2166136261;
    for (var i = 0; i < s.length; i++)
        h = Math.imul(h ^ s.charCodeAt(i), 16777619);
    return h >>> 0;
}

// `px` is RGBA for a w x h image. Each of the n*n cells averages its share
// of the image and becomes [fill, colour]: fill is the dot's share of the
// pitch (how solid and bright the icon is there), colour an index into `pal`
// (a list of [r, g, b]), or -1 where the icon is transparent. `dark` is the
// index used for near-black.
function read(px, w, h, n, pal, dark) {
    var out = [];
    for (var cy = 0; cy < n; cy++)
        for (var cx = 0; cx < n; cx++) {
            var x0 = Math.floor(cx * w / n), x1 = Math.max(x0 + 1, Math.floor((cx + 1) * w / n));
            var y0 = Math.floor(cy * h / n), y1 = Math.max(y0 + 1, Math.floor((cy + 1) * h / n));
            var r = 0, g = 0, b = 0, a = 0, k = (x1 - x0) * (y1 - y0);
            for (var y = y0; y < y1; y++)
                for (var x = x0; x < x1; x++) {
                    var i = (y * w + x) * 4, pa = px[i + 3];
                    r += px[i] * pa;
                    g += px[i + 1] * pa;
                    b += px[i + 2] * pa;
                    a += pa;
                }
            if (a < 0.25 * 255 * k) {
                out.push([0, -1]);
                continue;
            }
            r /= a;
            g /= a;
            b /= a;
            a /= 255 * k;
            var m = Math.max(r, g, b, 1), lum = m / 255;
            // Match on hue: lift saturated colours to full brightness first,
            // so a dark orange lands on peach rather than on a grey.
            if ((m - Math.min(r, g, b)) / m > 0.18) {
                r *= 255 / m;
                g *= 255 / m;
                b *= 255 / m;
            }
            var best = 0, bd = Infinity;
            for (var p = 0; p < pal.length; p++) {
                var d = (pal[p][0] - r) * (pal[p][0] - r) + (pal[p][1] - g) * (pal[p][1] - g) + (pal[p][2] - b) * (pal[p][2] - b);
                if (d < bd) {
                    bd = d;
                    best = p;
                }
            }
            out.push([(0.34 + 0.5 * Math.max(lum, 0.35)) * (0.6 + 0.4 * a), lum < 0.22 ? dark : best]);
        }
    return out;
}

// No icon: a mirrored 5x5 pattern from the name, each block `n / 5` dots.
function identicon(name, n, colours) {
    var h = hash(name), c = h % colours, b = Math.floor(n / 5), off = Math.floor((n - 5 * b) / 2), out = [];
    for (var y = 0; y < n; y++)
        for (var x = 0; x < n; x++) {
            var ix = Math.floor((x - off) / b), iy = Math.floor((y - off) / b);
            var on = ix >= 0 && ix < 5 && iy >= 0 && iy < 5 && (h >>> (8 + iy * 3 + Math.min(ix, 4 - ix))) & 1;
            out.push(on ? [0.84, c] : [0, -1]);
        }
    return out;
}
