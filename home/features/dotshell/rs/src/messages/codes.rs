// ":skull" while one writes: the emoji called so, by the names chats use and
// by their own.
use crate::launcher::emoji::LIST;

/// What the usual chats call them, where that is not (the start of) the name.
const CALLED: &str = "\
+1 👍 thumbsup 👍 like 👍 -1 👎 thumbsdown 👎 dislike 👎 heart ❤️ red_heart ❤️ love ❤️ joy 😂 lol 😂 lmao 😂 sob 😭 rofl 🤣 \
smile 😄 smiley 😃 grin 😁 happy 😊 blush 😊 laughing 😆 xd 😆 sweat_smile 😅 slight_smile 🙂 upside_down 🙃 wink 😉 \
heart_eyes 😍 kissing_heart 😘 kiss 😘 star_struck 🤩 yum 😋 stuck_out_tongue 😛 zany 🤪 hugging 🤗 hug 🤗 \
thinking 🤔 hmm 🤔 shush 🤫 raised_eyebrow 🤨 sus 🤨 neutral 😐 expressionless 😑 smirk 😏 unamused 😒 rolling_eyes 🙄 eye_roll 🙄 \
grimacing 😬 relieved 😌 pensive 😔 sad 😢 cry 😢 sleeping 😴 tired 😫 mask 😷 sick 🤒 vomiting 🤮 puke 🤮 hot 🥵 cold 🥶 \
dizzy 😵 mind_blown 🤯 exploding_head 🤯 cowboy 🤠 partying 🥳 cool 😎 sunglasses 😎 nerd 🤓 confused 😕 worried 😟 \
open_mouth 😮 wow 😮 flushed 😳 pleading 🥺 fearful 😨 scream 😱 disappointed 😞 weary 😩 yawning 🥱 triumph 😤 \
rage 😡 angry 😠 mad 😠 cursing 🤬 smiling_imp 😈 devil 😈 skull 💀 dead 💀 poop 💩 clown 🤡 ghost 👻 alien 👽 robot 🤖 salute 🫡 melting 🫠 \
100 💯 boom 💥 sweat_drops 💦 dash 💨 zzz 💤 wave 👋 ok_hand 👌 pinching 🤌 v ✌️ peace ✌️ fingers_crossed 🤞 metal 🤘 call_me 🤙 \
point_left 👈 point_right 👉 point_up 👆 point_down 👇 middle_finger 🖕 fist ✊ punch 👊 clap 👏 raised_hands 🙌 pray 🙏 please 🙏 thanks 🙏 \
handshake 🤝 muscle 💪 flex 💪 eyes 👀 eye 👁️ brain 🧠 shrug 🤷 facepalm 🤦 bow 🙇 running 🏃 dancer 💃 \
fire 🔥 lit 🔥 star ⭐ sparkles ✨ tada 🎉 party 🎉 confetti 🎊 gift 🎁 cake 🎂 birthday 🎂 trophy 🏆 crown 👑 gem 💎 rocket 🚀 \
check ✅ white_check_mark ✅ x ❌ no ❌ cross ❌ warning ⚠️ question ❓ exclamation ❗ bangbang ‼️ bulb 💡 idea 💡 \
money 💰 moneybag 💰 phone 📱 computer 💻 camera 📷 car 🚗 plane ✈️ airplane ✈️ house 🏠 home 🏠 sun ☀️ sunny ☀️ moon 🌙 rainbow 🌈 snowflake ❄️ snowman ⛄ \
christmas_tree 🎄 xmas 🎄 santa 🎅 dog 🐶 cat 🐱 monkey 🐒 see_no_evil 🙈 hear_no_evil 🙉 speak_no_evil 🙊 goat 🐐 snake 🐍 rose 🌹 \
beer 🍺 beers 🍻 coffee ☕ tea 🍵 pizza 🍕 burger 🍔 taco 🌮 moyai 🗿 moai 🗿 broken_heart 💔 blue_heart 💙 green_heart 💚 yellow_heart 💛 purple_heart 💜 black_heart 🖤";

/// What is being called for at the caret: where its colon is, and the name so
/// far. A colon in "3:30" or "note:this" calls nothing.
pub fn call(text: &str, at: usize) -> Option<(usize, &str)> {
    let colon = text[..at].rfind(':')?;
    let name = &text[colon + 1..at];
    let fits = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-');
    let begins = text[..colon].chars().next_back().map_or(true, |c| !c.is_alphanumeric() && c != ':' && c != '/');
    (begins && name.len() >= 2 && name.chars().all(fits)).then_some((colon, name))
}

fn called() -> impl Iterator<Item = (&'static str, &'static str)> {
    let mut words = CALLED.split_whitespace();
    std::iter::from_fn(move || Some((words.next()?, words.next()?)))
}

/// Its name as one would type it.
fn code(name: &str) -> String {
    let s: String = name.chars().filter(|c| !matches!(c, '’' | '\'' | '.' | ',' | '(' | ')' | '“' | '”')).map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
    s.replace("__", "_")
}

/// The best few: (the emoji, what it is called). Called exactly so, then
/// those whose name begins so, then those with a word that does, then those
/// it has to do with.
pub fn find(name: &str, most: usize) -> Vec<(&'static str, String)> {
    let q = name.to_ascii_lowercase();
    let mut hits: Vec<(usize, usize, &'static str, String)> = vec![];
    for (i, (n, e)) in called().enumerate() {
        if n.starts_with(&q) {
            hits.push((if n == q { 0 } else { 2 }, i, e, n.to_string()));
        }
    }
    let word = format!("_{q}");
    let about = q.replace('_', " ");
    for (i, e) in LIST.iter().enumerate() {
        let n = code(e.1);
        let rank = if n == q { 1 } else if n.starts_with(&q) { 3 } else if n.contains(&word) { 4 } else if q.len() > 2 && e.2.split(' ').any(|w| w.starts_with(&about)) { 5 } else { continue };
        hits.push((rank, i, e.0, n));
    }
    hits.sort_by_key(|h| (h.0, h.1));
    let mut out: Vec<(&'static str, String)> = vec![];
    for (_, _, e, n) in hits {
        // (With the sign that says "in colour", or without: the same one.)
        let same = |a: &str| a.trim_end_matches('\u{fe0f}') == e.trim_end_matches('\u{fe0f}');
        if out.len() < most && !out.iter().any(|o| same(o.0)) {
            out.push((e, n));
        }
    }
    out
}

/// The one called exactly this, for when the second colon is typed.
pub fn exact(name: &str) -> Option<&'static str> {
    let q = name.to_ascii_lowercase();
    called().find(|c| c.0 == q).map(|c| c.1).or_else(|| LIST.iter().find(|e| code(e.1) == q).map(|e| e.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_called_by_a_colon_before_a_word() {
        let at_end = |s: &'static str| call(s, s.len());
        assert_eq!(at_end(":skull"), Some((0, "skull")));
        assert_eq!(at_end("dead :sk"), Some((5, "sk")));
        assert_eq!(at_end("(:+1"), Some((1, "+1")));
        assert_eq!(at_end("💀:skull"), Some((4, "skull")));
        assert_eq!(call(":skull and more", 4), Some((0, "sku")));
        for no in ["", ":", ":s", "at 3:30", "note:this", "http://a", ":)", ":skull ", "a::skull", "x: yes"] {
            assert_eq!(at_end(no), None, "{no}");
        }
    }

    #[test]
    fn the_one_meant_comes_first() {
        for (q, e) in [("skull", "💀"), ("sob", "😭"), ("joy", "😂"), ("heart", "❤️"), ("thumbsup", "👍"), ("+1", "👍"), ("fire", "🔥"), ("pray", "🙏"), ("100", "💯"), ("tada", "🎉"), ("SKU", "💀"), ("pizz", "🍕"), ("waterm", "🍉"), ("ok_hand", "👌")] {
            assert_eq!(find(q, 6).first().map(|f| f.0), Some(e), "{q}");
        }
        assert_eq!(exact("skull"), Some("💀"));
        assert_eq!(exact("Watermelon"), Some("🍉"));
        assert_eq!(exact("sku"), None);
        assert!(find("qqqq", 6).is_empty());
        // Each once, and no more than asked for.
        let f = find("he", 6);
        assert!(f.len() == 6 && (1..6).all(|i| f[..i].iter().all(|o| o.0 != f[i].0)));
        // Every one there is can be shown.
        for (n, e) in called() {
            assert!(LIST.iter().any(|l| l.0.trim_end_matches('\u{fe0f}') == e.trim_end_matches('\u{fe0f}')), "{n} {e}");
        }
    }
}
