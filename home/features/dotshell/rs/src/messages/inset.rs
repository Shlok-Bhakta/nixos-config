// The Messages window's conversation inside something else: the settings
// panel shows one this way. Everything it does there it does here, and what
// is written stays for as long as the shell runs.
use super::album::{Album, Got};
use super::{Focus, Page};
use crate::phone::Ask;
use crate::state::State;
use crate::ui::text::Text;
use crate::ui::Ui;
use crate::view::{keys, Cx, Key, Out, Pointer, BTN_LEFT, BTN_RIGHT};
use std::cell::RefCell;
use std::sync::{Arc, Mutex, OnceLock};

thread_local! {
    static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
}

/// Pictures fetched, until the page is drawn next.
static GOT: Mutex<Vec<Got>> = Mutex::new(vec![]);
static WAKE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// `wake` has the shell draw again.
pub fn start(wake: impl Fn() + Send + Sync + 'static) {
    let _ = WAKE.set(Box::new(wake));
}

fn fetched(g: Got) {
    if let Ok(mut got) = GOT.lock() {
        got.push(g);
    }
    if let Some(wake) = WAKE.get() {
        wake();
    }
}

/// The page, up to date, with the shell's own fonts to write in.
fn with<T>(st: &State, text: &mut Text, f: impl FnOnce(&mut Page) -> T) -> Option<T> {
    let chat = st.phone.convo.as_ref()?.thread.clone();
    PAGE.with_borrow_mut(|page| {
        let p = page.get_or_insert_with(|| {
            let mut p = Page::new(true, None, Album::new(fetched));
            // (Which one is open is not for the page to say; and what did not
            // go before there was one is not its business.)
            (p.slim, p.asked, p.focus) = (true, true, Focus::Draft);
            (p.done, p.dealt) = (st.imsg.done, st.imsg.lost.iter().map(|l| l.n).max().unwrap_or(0));
            p
        });
        for g in GOT.lock().map(|mut g| std::mem::take(&mut *g)).unwrap_or_default() {
            p.album.got(g);
        }
        if p.chat != chat {
            (p.chat, p.back, p.open) = (chat, 0.0, None);
        }
        if p.seen != Some(st.imsg_rev) {
            p.seen = Some(st.imsg_rev);
            p.update(st.imsg.clone());
        }
        std::mem::swap(&mut p.text, text);
        let r = f(p);
        std::mem::swap(&mut p.text, text);
        Some(r)
    })
}

pub fn draw(ui: &mut Ui, st: &State, h: f32) {
    let (x, y, w, at) = (ui.x, ui.y, ui.w, ui.pointer);
    let Some(pm) = ui.pm.as_deref_mut() else { return };
    let hits = with(st, ui.text, |p| {
        p.size = (w as u32, h as u32);
        p.at = at.map(|(px, py)| (px - x, py - y));
        let mut layer = crate::gfx::Canvas::new(w as u32, h as u32)?;
        p.draw(&mut layer);
        crate::cards::lay(pm, &layer, x, y, 1.0);
        Some(std::mem::take(&mut p.hits).into_iter().map(|h| crate::ui::Hit { x: h.x + x, y: h.y + y, ..h }).collect::<Vec<_>>())
    });
    // (All of it, first: where the pointer is in it is told from this one.)
    ui.hit(x, y, w, h, "chat");
    ui.hits.extend(hits.flatten().unwrap_or_default());
}

/// The pointer, from the page's own corner. True: it was for the page.
pub fn pointer(ev: &Pointer, id: Option<&str>, cx: &mut Cx) -> bool {
    let own = id.is_some_and(|i| !matches!(i, "back" | "openapp"));
    let done = with(cx.st, cx.text, |p| match *ev {
        Pointer::Press { x, y, button: BTN_LEFT } if own || p.menu.is_some() => {
            p.press_on(id.unwrap_or_default(), x, y, false);
            true
        }
        Pointer::Motion(x, y) if p.drag => {
            p.pull(x, y);
            true
        }
        Pointer::Press { x, y, button: BTN_RIGHT } if own => {
            p.ask(x, y);
            true
        }
        Pointer::Release { x, y, button: BTN_LEFT } if p.drag => {
            p.let_go(x, y);
            true
        }
        Pointer::Scroll { dir, .. } if own && p.open.is_none() => {
            p.back = (p.back + dir as f32 * 54.0).max(0.0);
            true
        }
        Pointer::Pan { dy, .. } if own && p.open.is_none() => {
            p.back = (p.back + dy).max(0.0);
            true
        }
        _ => false,
    })
    .unwrap_or(false);
    let (copy, photo, url) = with(cx.st, cx.text, |p| (p.copy.take(), p.photo.take(), p.url.take())).unwrap_or_default();
    copied(cx, copy, photo);
    if let Some(url) = url {
        super::web::open(url);
        cx.out.push(Out::ClosePanel);
    }
    done
}

fn copied(cx: &mut Cx, text: Option<String>, photo: Option<std::sync::Arc<Vec<u8>>>) {
    if text.is_some() || photo.is_some() {
        cx.out.push(Out::Say("Copied".into()));
    }
    cx.out.extend(text.map(Out::Copy));
    cx.out.extend(photo.map(Out::Photo));
}

pub fn key(k: &Key, cx: &mut Cx) {
    let done = with(cx.st, cx.text, |p| {
        // (Escape first shuts what is open over the conversation, then it.)
        let over = p.open.is_some() || p.menu.is_some() || p.taken.is_some() || p.encl.contains_key(&p.chat) || p.errors.contains_key(&p.chat) || p.hold() && !p.line.offered().is_empty();
        if k.code == keys::ESC && !over {
            return None;
        }
        p.key(k.clone());
        Some((p.copy.take(), p.photo.take()))
    });
    match done.flatten() {
        Some((copy, photo)) => copied(cx, copy, photo),
        None => cx.out.push(Out::Phone(Ask::Open(String::new()))),
    }
}

pub fn paste(text: &str, cx: &mut Cx) {
    with(cx.st, cx.text, |p| p.type_text(text));
}

pub fn picture(data: Vec<u8>, cx: &mut Cx) {
    with(cx.st, cx.text, |p| {
        let chat = p.chat.clone();
        if !p.enclose(&chat, Arc::new(data)) {
            p.errors.insert(chat, "This picture can't be sent".into());
        }
    });
}

/// Something is held over it that it takes, or no more; true if that is news.
pub fn over(on: bool) -> bool {
    PAGE.with_borrow_mut(|p| p.as_mut().is_some_and(|p| std::mem::replace(&mut p.over, on) != on))
}

/// Dropped on it, for `chat`.
pub fn dropped(st: &State, text: &mut Text, chat: &str, mime: &str, got: Vec<u8>) {
    with(st, text, |p| {
        // (Another one may be open by now.)
        if p.chat == chat {
            p.brought(chat.into(), mime, got);
        }
    });
}

/// It is not to be seen any more: the pictures go, the words stay.
pub fn away() {
    PAGE.with_borrow_mut(|p| {
        if let Some(p) = p {
            p.album.empty();
            (p.open, p.drag, p.over) = (None, false, false);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::super::tests::{page, talk};
    use super::*;
    use crate::panels::{phone::Phone, Panel};

    #[test]
    fn a_conversation_in_the_panel_is_a_whole_one() {
        // (Its pictures are there already.)
        let mut there = page();
        there.slim = true;
        there.asked = true;
        talk(&mut there, "any;+;chat77");
        let mut st = State { imsg: there.st.clone(), ..Default::default() };
        st.phone.convo = st.imsg.convo.clone();
        there.seen = Some(0);
        PAGE.set(Some(there));
        let mut text = Text::default();
        let mut panel = Phone::new(&mut st);
        let see = |st: &State, text: &mut Text, panel: &mut Phone, name: &str| {
            let mut pm = crate::gfx::Canvas::Cpu(tiny_skia::Pixmap::new(380, 571).unwrap());
            crate::ui::fill(&mut pm, 0.0, 0.0, 380.0, 571.0, crate::ui::draw::Rgba::hex(0x12111c));
            let mut ui = Ui::new(Some(&mut pm), text, 0.0, 0.0, 380.0, None);
            panel.ui(&mut ui, st);
            assert_eq!(ui.y, 571.0);
            let hits = std::mem::take(&mut ui.hits);
            drop(ui);
            if let Some(d) = std::env::var_os("DOTSHELL_LOOK") {
                pm.pixmap().unwrap().save_png(std::path::PathBuf::from(d).join(format!("inset {name}.png"))).unwrap();
            }
            assert!(hits.iter().all(|h| h.x >= 0.0 && h.x + h.w <= 380.0 && h.y + h.h <= 571.0), "{name}");
            hits
        };
        let hits = see(&st, &mut text, &mut panel, "still");
        for id in ["chat", "back", "openapp", "msgs", "draft"] {
            assert!(hits.iter().any(|h| h.id == id), "{id}");
        }
        assert!(hits[0].id == "chat");
        let mut out = vec![];
        let key = |st: &mut State, text: &mut Text, out: &mut Vec<Out>, panel: &mut Phone, k: Key| {
            let mut cx = Cx { st, text, out, now: std::time::Instant::now(), screen_w: 1920.0, screen_h: 1080.0 };
            panel.key(&k, &mut cx)
        };
        for c in "see you there, I will bring the good camera :skul".chars() {
            assert!(key(&mut st, &mut text, &mut out, &mut panel, Key { ch: Some(c), ..Default::default() }));
        }
        let hits = see(&st, &mut text, &mut panel, "offered");
        // One of them by the mouse; a picture from the clipboard.
        let h = hits.iter().find(|h| h.id == "code0").unwrap();
        let mut cx = Cx { st: &mut st, text: &mut text, out: &mut out, now: std::time::Instant::now(), screen_w: 1920.0, screen_h: 1080.0 };
        assert!(panel.within(&Pointer::Press { x: h.x + 5.0, y: h.y + 5.0, button: BTN_LEFT }, Some("code0"), &mut cx));
        let mut pm = tiny_skia::Pixmap::new(300, 200).unwrap();
        pm.fill(tiny_skia::Color::from_rgba8(120, 90, 170, 255));
        panel.picture(pm.encode_png().unwrap(), &mut cx);
        PAGE.with_borrow(|p| {
            let p = p.as_ref().unwrap();
            assert!(p.drafts[&p.chat].ends_with("camera 💀 ") && p.encl.len() == 1);
        });
        see(&st, &mut text, &mut panel, "picture");
        // Another is dropped on it: held over it first, and only for the one it was held over.
        let chat = crate::panels::phone::writes(&st).unwrap();
        assert!(over(true) && !over(true));
        see(&st, &mut text, &mut panel, "held over");
        assert!(over(false));
        let there = || PAGE.with_borrow(|p| p.as_ref().unwrap().encl[&chat].0.clone());
        let was = there();
        let other = tiny_skia::Pixmap::new(200, 300).unwrap().encode_png().unwrap();
        dropped(&st, &mut text, "someone else", "image/png", other.clone());
        assert_eq!(there(), was);
        dropped(&st, &mut text, &chat, "image/png", other.clone());
        assert_eq!(*there(), other);
        // Copied from it; and the way out: first what is over it, then it.
        out.clear();
        key(&mut st, &mut text, &mut out, &mut panel, Key { code: keys::A, ctrl: true, ..Default::default() });
        key(&mut st, &mut text, &mut out, &mut panel, Key { code: keys::C, ctrl: true, ..Default::default() });
        assert!(out.iter().any(|o| matches!(o, Out::Copy(t) if t.starts_with("see you there"))));
        out.clear();
        key(&mut st, &mut text, &mut out, &mut panel, Key { code: keys::ESC, ..Default::default() });
        assert!(!out.iter().any(|o| matches!(o, Out::Phone(_))) && PAGE.with_borrow(|p| p.as_ref().unwrap().encl.is_empty()));
        key(&mut st, &mut text, &mut out, &mut panel, Key { code: keys::ESC, ..Default::default() });
        assert!(out.iter().any(|o| matches!(o, Out::Phone(Ask::Open(c)) if c.is_empty())));
        // Closed and opened again: what was written is still there.
        drop(panel);
        PAGE.with_borrow(|p| {
            let p = p.as_ref().unwrap();
            assert!(!p.drafts[&p.chat].is_empty() && p.album.shots.is_empty());
        });
    }
}
