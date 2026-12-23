// The pieces as ffmpeg is told them: what it reads, from where on, and what
// it makes of it. What is played on the bench and what is written are the
// same but for the size, so what one sees is what one gets.
use super::pieces::{self, Piece, RATE};
use super::reel::Reel;
use std::ffi::OsString;
use std::fmt::Write;
use std::sync::Arc;

pub struct Graph {
    /// What goes before `-filter_complex`.
    pub reads: Vec<OsString>,
    /// Its picture ends as [v].
    pub filter: String,
    /// Its sound, as [a], if there is any. (Of the same `reads`.)
    pub sound: Option<String>,
    /// So many pictures.
    pub long: u32,
}

/// So many samples a second, and to one of the pictures.
pub const HERTZ: u32 = 48_000;
pub const EACH: u32 = HERTZ / RATE;
/// Where the sound is cut it goes and comes in this many of them, 5 ms: less
/// clicks, more is heard.
const SOFT: u32 = 240;

/// The sound of the pieces, from `skip` pictures on up to `n`. Each is as
/// long as its pictures to the sample, whatever its film has there, so none
/// is ever out of step with them.
fn sound(reels: &[Arc<Reel>], p: &[Piece], skip: u32, n: u32) -> Option<String> {
    if !p.iter().any(|q| reels[q.of].sound) {
        return None;
    }
    let mut f = String::new();
    for (i, q) in p.iter().enumerate() {
        let r = &reels[q.of];
        let all = q.long() * EACH;
        let _ = if r.sound {
            // (What is before it is cut off by its time, what is missing is
            // silence.)
            let from = r.first() + q.a as f64 / RATE as f64;
            write!(f, "[{i}:a:0]atrim=start={from:.6},asetpts=PTS-{from:.6}/TB,aresample={HERTZ}:async=1:first_pts=0,aformat=sample_fmts=fltp:channel_layouts=stereo,apad=whole_len={all},atrim=end_sample={all}")
        } else {
            write!(f, "anullsrc=r={HERTZ}:cl=stereo,atrim=end_sample={all},aformat=sample_fmts=fltp:channel_layouts=stereo")
        };
        let _ = write!(f, ",asetpts=N/SR/TB");
        if q.volume() != 100 {
            let _ = write!(f, ",volume={:.2}", q.volume() as f32 / 100.0);
        }
        // (Two that go on where the other ends are one sound.)
        let goes_on = |a: &Piece, b: &Piece| !reels[a.of].coarse && (a.of, a.b, a.volume(), b.over) == (b.of, b.a, b.volume(), 0) && a.outs == 0 && b.ins == 0;
        let whole = |i: usize, j: usize| p.get(i).zip(p.get(j)).is_some_and(|(a, b)| goes_on(a, b));
        let ins = if q.ins > 0 { q.ins * EACH } else if q.over > 0 || (i > 0 && whole(i - 1, i)) || (i == 0 && q.a == 0) { 0 } else { SOFT };
        let crossed = p.get(i + 1).is_some_and(|n| n.over > 0);
        let outs = if q.outs > 0 { q.outs * EACH } else if crossed || whole(i, i + 1) || (i + 1 == p.len() && q.b >= r.long) { 0 } else { SOFT };
        if ins > 0 {
            let _ = write!(f, ",afade=t=in:ss=0:ns={ins}");
        }
        if outs > 0 {
            let _ = write!(f, ",afade=t=out:ss={}:ns={outs}", all - outs.min(all));
        }
        let _ = write!(f, "[s{i}];");
    }
    let mut had = "s0".to_string();
    for (i, q) in p.iter().enumerate().skip(1) {
        let next = format!("t{i}");
        let _ = match q.over {
            0 => write!(f, "[{had}][s{i}]concat=n=2:v=0:a=1[{next}];"),
            n => write!(f, "[{had}][s{i}]acrossfade=ns={}:c1=tri:c2=tri[{next}];", n * EACH),
        };
        had = next;
    }
    let _ = write!(f, "[{had}]atrim=start_sample={}:end_sample={},asetpts=N/SR/TB[a]", skip * EACH, n * EACH);
    Some(f)
}

/// From where on the pieces have to be made so that `n` comes out right: a
/// fade, into black as well, and what comes up over something are made from
/// their start.
pub(super) fn begin(p: &[Piece], mut n: u32) -> u32 {
    let s = pieces::starts(p);
    loop {
        let i = pieces::at(p, n);
        // (Going black, from where that begins: it goes on as dark as it is.)
        let dark = s[i] + p[i].long() - p[i].outs.min(p[i].long());
        if n > s[i] && n - s[i] < p[i].ins.max(p[i].over) {
            n = s[i];
        } else if p[i].outs > 0 && n >= dark && dark > s[i] {
            n = dark - 1;
        } else if n == s[i] && p[i].over > 0 {
            // (The one under it, which may be in a fade itself.)
            let j = n - s[i - 1];
            if j > 0 && j < p[i - 1].ins.max(p[i - 1].over) {
                n = s[i - 1];
                continue;
            }
            return n;
        } else {
            return n;
        }
    }
}

/// What is left of the pieces from `n` on.
pub(super) fn rest(p: &[Piece], n: u32) -> Vec<Piece> {
    let s = pieces::starts(p);
    let mut v = vec![];
    for (i, q) in p.iter().enumerate().filter(|(i, q)| s[*i] + q.long() > n) {
        let off = n.saturating_sub(s[i]);
        let mut q = *q;
        if off > 0 {
            (q.a, q.ins) = (q.a + off, 0);
        }
        if v.is_empty() {
            q.over = 0;
        }
        v.push(q);
    }
    v
}

/// One of another size as large as it can be in a frame, and even.
pub fn inside((w, h): (u32, u32), to: (u32, u32)) -> (u32, u32) {
    let k = (to.0 as f64 / w as f64).min(to.1 as f64 / h as f64);
    let even = |v: u32, most: u32| ((((v as f64 * k) / 2.0).round() as u32) * 2).clamp(2, (most / 2 * 2).max(2));
    (even(w, to.0), even(h, to.1))
}

/// The light of one that has more than a screen shows brought down to that:
/// white paper a little under white, and what shines above it. As linear light
/// in a screen's colours.
pub(super) fn dimmed(r: &Reel) -> String {
    // (Paper has 203 candela, the brightest that is reckoned with 1000.)
    let how = r.bright.unwrap_or("bt709");
    let (matrix, range) = (if r.matrix == "bt2020" { "bt2020nc" } else { r.matrix }, if r.full { "full" } else { "limited" });
    format!("format=yuv420p10le,zscale=tin={how}:pin=bt2020:min={matrix}:rin={range}:t=linear:npl=203,format=gbrpf32le,zscale=p=bt709,tonemap=mobius:desat=0:peak=4.93")
}

/// All of it from `from` on. `fit`: pictures so large, whatever theirs are.
pub fn graph(reels: &[Arc<Reel>], p: &[Piece], from: u32, fit: Option<(u32, u32)>) -> Graph {
    let begin = begin(p, from);
    let p = rest(p, begin);
    let (mut reads, mut f) = (vec![], String::new());
    // (Each is read by a decoder of its own; they need not all be quick.)
    let threads = if p.len() > 4 { "2" } else { "0" };
    for (i, q) in p.iter().enumerate() {
        let r = &reels[q.of];
        let k = r.picture(q.a);
        let (at, slot) = (r.before(k), r.slot(k));
        let sec = |n: u32| n as f64 / RATE as f64;
        reads.extend(["-threads", threads, "-ss", &format!("{at:.6}"), "-t", &format!("{:.6}", r.first() - r.start + sec(q.b) - at + 0.1), "-i"].map(OsString::from));
        reads.push(r.path.clone().into());
        // Every sixtieth has a picture from here on, the one that was there;
        // and there are as many as the piece is long, exactly. (Counted from
        // when that picture came: to `fps` it is not there any more, if it is
        // the film's last one and the piece begins later.)
        let _ = write!(
            f,
            "[{i}:v:0]setpts=PTS-{:.6}/TB,fps={RATE}:start_time={:.6}:round=near,tpad=stop_mode=clone:stop=-1,trim=start_frame={}:end_frame={},setpts=round(N/{RATE}/TB)",
            r.first(),
            sec(slot),
            q.a - slot,
            q.b - slot
        );
        // Another lies in the first one's frame, as large as it can, with
        // black round it, and its colours are made as those are.
        let lead = &reels[0];
        if r.other || r.size != lead.size || r.matrix != lead.matrix {
            let ((w, h), (iw, ih)) = (lead.size, inside(r.size, lead.size));
            let (mut from, to) = (if r.full { "pc" } else { "tv" }, lead.matrix);
            let mut matrix = r.matrix;
            if r.bright.is_some() {
                // (Made small first: that is far less to reckon with.)
                let _ = write!(f, ",scale={iw}:{ih}:flags=bicubic,{},zscale=t=bt709:p=bt709:m=bt709:r=limited,format=yuv420p", dimmed(r));
                (from, matrix) = ("tv", "bt709");
            }
            let _ = write!(f, ",scale={iw}:{ih}:in_color_matrix={}:out_color_matrix={to}:in_range={from}:out_range=tv:flags=bicubic+accurate_rnd,format=yuv420p,setparams=range=tv:colorspace={to},pad={w}:{h}:{}:{}:black", matrix, (w - iw) / 4 * 2, (h - ih) / 4 * 2);
        }
        if q.ins > 0 {
            let _ = write!(f, ",fade=t=in:start_frame=0:nb_frames={}", q.ins);
        }
        if q.outs > 0 {
            let _ = write!(f, ",fade=t=out:start_frame={}:nb_frames={}", q.long() - q.outs - 1, q.outs);
        }
        let _ = write!(f, ",format=yuv420p,setsar=1,fps={RATE}[p{i}];");
    }
    let mut had = "p0".to_string();
    let mut n = p.first().map_or(0, |q| q.long());
    for (i, q) in p.iter().enumerate().skip(1) {
        let next = format!("j{i}");
        if q.over > 0 {
            n -= q.over;
            let _ = write!(f, "[{had}][p{i}]xfade=transition=fade:duration={:.6}:offset={:.6},format=yuv420p,fps={RATE}[{next}];", q.over as f64 / RATE as f64, n as f64 / RATE as f64);
        } else {
            // (Counted again: concat takes one picture alone for none at all.)
            let _ = write!(f, "[{had}][p{i}]concat=n=2:v=1:a=0,setpts=round(N/{RATE}/TB),format=yuv420p,fps={RATE}[{next}];");
        }
        n += q.long();
        had = next;
    }
    let skip = from - begin;
    // (The last `fps` also says how long each is there: without it the file
    // ends with its last one's beginning.)
    let _ = write!(f, "[{had}]trim=start_frame={skip}:end_frame={n},setpts=round(N/{RATE}/TB),format=yuv420p,fps={RATE}");
    if let Some((w, h)) = fit {
        let _ = write!(f, ",scale={w}:{h}:flags=area");
    }
    f += "[v]";
    Graph { reads, sound: sound(reels, &p, skip, n), filter: f, long: n - skip }
}
