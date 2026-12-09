//! Excalidraw desktop: a Tauri shell around the bundled @excalidraw/excalidraw
//! package. Drawings are plain `.excalidraw` files in ~/Drawings; the web side
//! autosaves through the narrow, path-checked commands below.

mod instance;

use instance::Request;
use serde::Serialize;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};
use tauri::ipc::{InvokeBody, Response};
use tauri::webview::NewWindowResponse;
use tauri::window::Color;
use tauri::{
    AppHandle, Emitter, Manager, RunEvent, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};

const USAGE: &str = "\
usage: excalidraw [FILE | - | --new | --list]

  excalidraw                 open the app (or focus it if it is running)
  excalidraw FILE            open FILE: a .excalidraw drawing (created if missing),
                             a PNG/SVG with an embedded scene, or a plain image,
                             which becomes a new drawing in ~/Drawings
  excalidraw -               same as FILE, reading an image from stdin
  excalidraw --new           start a blank drawing
  excalidraw --list          print drawings, newest first

Drawings live in ~/Drawings (override with $EXCALIDRAW_DIR).";

/// Requests waiting for the web side, plus stdin images by id.
struct Shared {
    queue: Mutex<VecDeque<Request>>,
    images: Mutex<HashMap<u32, Vec<u8>>>,
    next_image: AtomicU32,
    app: OnceLock<AppHandle>,
}

static SHARED: LazyLock<Shared> = LazyLock::new(|| Shared {
    queue: Mutex::new(VecDeque::new()),
    images: Mutex::new(HashMap::new()),
    next_image: AtomicU32::new(1),
    app: OnceLock::new(),
});

/// Set once the web side has saved and asked to quit.
static QUITTING: AtomicBool = AtomicBool::new(false);

struct State {
    drawings: PathBuf,
    /// Files outside ~/Drawings the user opened from the CLI; only these may be read or written.
    allowed: Mutex<HashSet<PathBuf>>,
    close_requested_at: Mutex<Option<Instant>>,
    export_dir: Mutex<Option<PathBuf>>,
}

fn deliver(req: Request) {
    SHARED.queue.lock().unwrap().push_back(req);
    if let Some(app) = SHARED.app.get() {
        let _ = app.emit("requests", ());
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.unminimize();
            let _ = w.set_focus();
        }
    }
}

fn drawings_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("EXCALIDRAW_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    home.join("Drawings")
}

fn ensure_drawings_dir() -> io::Result<PathBuf> {
    let dir = drawings_dir();
    fs::create_dir_all(&dir)?;
    dir.canonicalize()
}

// ---------------------------------------------------------------- files

#[derive(Serialize)]
struct Entry {
    name: String,
    path: String,
    modified: f64,
    size: u64,
}

fn list_dir(dir: &Path) -> io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for item in fs::read_dir(dir)? {
        let item = item?;
        let file_name = item.file_name();
        let name = file_name.to_string_lossy();
        if name.starts_with('.') || !name.ends_with(".excalidraw") {
            continue;
        }
        let Ok(meta) = fs::metadata(item.path()) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as f64)
            .unwrap_or(0.0);
        out.push(Entry {
            name: name.trim_end_matches(".excalidraw").to_string(),
            path: item.path().to_string_lossy().into_owned(),
            modified,
            size: meta.len(),
        });
    }
    out.sort_by(|a, b| b.modified.total_cmp(&a.modified));
    Ok(out)
}

/// Write via a temp file in the same directory, fsync, then rename, so readers
/// (and Syncthing) only ever see the old or the new file.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("path has no parent"))?;
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("path has no file name"))?;
    let tmp = dir.join(format!(
        ".{}.tmp-{}",
        name.to_string_lossy(),
        std::process::id()
    ));
    let result = (|| {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result?;
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

impl State {
    /// Only files directly in ~/Drawings, or ones opened explicitly from the CLI.
    fn check(&self, path: &str) -> Result<PathBuf, String> {
        let path = PathBuf::from(path);
        if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(format!("refusing path {}", path.display()));
        }
        if path.parent() == Some(self.drawings.as_path())
            || self.allowed.lock().unwrap().contains(&path)
        {
            Ok(path)
        } else {
            Err(format!(
                "{} is outside {}",
                path.display(),
                self.drawings.display()
            ))
        }
    }

    fn in_drawings(&self, path: &str) -> Result<PathBuf, String> {
        let path = self.check(path)?;
        if path.parent() == Some(self.drawings.as_path()) {
            Ok(path)
        } else {
            Err(format!(
                "{} is not in {}",
                path.display(),
                self.drawings.display()
            ))
        }
    }
}

/// A file name without separators or leading dots, with the .excalidraw extension.
fn sanitize_name(name: &str) -> Result<String, String> {
    let name = name.trim().trim_end_matches(".excalidraw").trim();
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c == '/' || c == '\0' || c.is_control() {
                '-'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim_start_matches('.').trim().to_string();
    if cleaned.is_empty() {
        return Err("name is empty".into());
    }
    Ok(format!("{cleaned}.excalidraw"))
}

fn header(request: &tauri::ipc::Request<'_>, key: &str) -> Option<String> {
    let raw = request.headers().get(key)?.to_str().ok()?;
    Some(percent_decode(raw))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn raw_body<'a>(request: &'a tauri::ipc::Request<'_>) -> Result<&'a [u8], String> {
    match request.body() {
        InvokeBody::Raw(bytes) => Ok(bytes),
        _ => Err("expected a binary body".into()),
    }
}

// ---------------------------------------------------------------- commands

#[derive(Serialize)]
struct Init {
    drawings: String,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum JsRequest {
    Focus,
    New,
    Open { path: String },
    Image { id: u32 },
}

#[tauri::command]
fn init(state: tauri::State<'_, State>) -> Init {
    Init {
        drawings: state.drawings.to_string_lossy().into_owned(),
    }
}

#[tauri::command]
fn take_requests(state: tauri::State<'_, State>) -> Vec<JsRequest> {
    let drained: Vec<Request> = SHARED.queue.lock().unwrap().drain(..).collect();
    drained
        .into_iter()
        .map(|req| match req {
            Request::Focus => JsRequest::Focus,
            Request::New => JsRequest::New,
            Request::Open(path) => {
                state.allowed.lock().unwrap().insert(path.clone());
                JsRequest::Open {
                    path: path.to_string_lossy().into_owned(),
                }
            }
            Request::Image(bytes) => {
                let id = SHARED.next_image.fetch_add(1, Ordering::Relaxed);
                SHARED.images.lock().unwrap().insert(id, bytes);
                JsRequest::Image { id }
            }
        })
        .collect()
}

#[tauri::command]
fn take_image(id: u32) -> Response {
    Response::new(
        SHARED
            .images
            .lock()
            .unwrap()
            .remove(&id)
            .unwrap_or_default(),
    )
}

#[tauri::command(async)]
fn list_drawings(state: tauri::State<'_, State>) -> Result<Vec<Entry>, String> {
    list_dir(&state.drawings).map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn read_file(state: tauri::State<'_, State>, path: String) -> Result<Response, String> {
    let path = state.check(&path)?;
    match fs::read(&path) {
        Ok(bytes) => Ok(Response::new(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err("ENOENT".into()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

#[tauri::command(async)]
fn write_file(
    state: tauri::State<'_, State>,
    request: tauri::ipc::Request<'_>,
) -> Result<(), String> {
    let path = header(&request, "x-path").ok_or("missing x-path")?;
    let path = state.check(&path)?;
    write_atomic(&path, raw_body(&request)?).map_err(|e| format!("{}: {e}", path.display()))
}

/// Reserve a fresh `<stem>.excalidraw` (or `<stem>-2…`) in ~/Drawings.
#[tauri::command(async)]
fn new_drawing_path(state: tauri::State<'_, State>, stem: String) -> Result<String, String> {
    let base = sanitize_name(&stem)?;
    let base = base.trim_end_matches(".excalidraw");
    for n in 1..1000 {
        let name = if n == 1 {
            format!("{base}.excalidraw")
        } else {
            format!("{base}-{n}.excalidraw")
        };
        let path = state.drawings.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_) => return Ok(path.to_string_lossy().into_owned()),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    Err("could not find a free file name".into())
}

#[tauri::command(async)]
fn rename_drawing(
    state: tauri::State<'_, State>,
    path: String,
    name: String,
) -> Result<String, String> {
    let from = state.check(&path)?;
    let dir = from.parent().ok_or("no parent")?.to_path_buf();
    let to = dir.join(sanitize_name(&name)?);
    if to == from {
        return Ok(path);
    }
    if to.exists() {
        return Err(format!(
            "{} already exists",
            to.file_name().unwrap().to_string_lossy()
        ));
    }
    fs::rename(&from, &to).map_err(|e| e.to_string())?;
    let mut allowed = state.allowed.lock().unwrap();
    if allowed.remove(&from) {
        allowed.insert(to.clone());
    }
    Ok(to.to_string_lossy().into_owned())
}

#[tauri::command(async)]
fn trash_drawing(state: tauri::State<'_, State>, path: String) -> Result<(), String> {
    use gtk::gio::prelude::*;
    let path = state.in_drawings(&path)?;
    gtk::gio::File::for_path(&path)
        .trash(gtk::gio::Cancellable::NONE)
        .map_err(|e| e.to_string())
}

/// Excalidraw's "Export image" hands us the bytes; ask where to put them.
/// Synchronous on purpose: Tauri runs sync commands on the GTK main thread.
#[tauri::command]
fn save_export(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, State>,
    request: tauri::ipc::Request<'_>,
) -> Result<Option<String>, String> {
    use gtk::prelude::*;
    let name = header(&request, "x-name").unwrap_or_else(|| "drawing.png".into());
    let bytes = raw_body(&request)?;
    let parent = window.gtk_window().map_err(|e| e.to_string())?;
    let dialog = gtk::FileChooserNative::new(
        Some("Export drawing"),
        Some(&parent),
        gtk::FileChooserAction::Save,
        Some("_Save"),
        Some("_Cancel"),
    );
    dialog.set_do_overwrite_confirmation(true);
    let dir = state.export_dir.lock().unwrap().clone().unwrap_or_else(|| {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let pictures = home.join("Pictures");
        if pictures.is_dir() {
            pictures
        } else {
            home
        }
    });
    dialog.set_current_folder(&dir);
    dialog.set_current_name(&name);
    let response = dialog.run();
    let file = dialog.filename();
    dialog.destroy();
    if response != gtk::ResponseType::Accept {
        return Ok(None);
    }
    let path = file.ok_or("no file chosen")?;
    write_atomic(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    *state.export_dir.lock().unwrap() = path.parent().map(Path::to_path_buf);
    Ok(Some(path.to_string_lossy().into_owned()))
}

/// Image clipboard writes through wl-copy; WebKitGTK's async clipboard
/// doesn't reliably hand images to other Wayland clients.
#[tauri::command(async)]
fn copy_image(request: tauri::ipc::Request<'_>) -> Result<(), String> {
    let mime = header(&request, "x-mime").unwrap_or_else(|| "image/png".into());
    if !mime.starts_with("image/") {
        return Err("not an image".into());
    }
    let bytes = raw_body(&request)?;
    let mut child = Command::new("wl-copy")
        .args(["--type", &mime])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|e| format!("wl-copy: {e}"))?;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(bytes)
        .map_err(|e| e.to_string())?;
    let status = child.wait().map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("wl-copy exited with {status}"))
    }
}

fn clipboard_types() -> Result<Vec<String>, String> {
    let out = Command::new("wl-paste")
        .arg("--list-types")
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("wl-paste: {e}"))?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .collect())
}

fn clipboard_read(mime: &str) -> Result<Vec<u8>, String> {
    let out = Command::new("wl-paste")
        .args(["--no-newline", "--type", mime])
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("wl-paste: {e}"))?;
    Ok(out.stdout)
}

/// The image on the Wayland clipboard, if any (empty response otherwise).
#[tauri::command(async)]
fn read_clipboard_image() -> Result<Response, String> {
    let types = clipboard_types()?;
    let pick = [
        "image/png",
        "image/webp",
        "image/jpeg",
        "image/gif",
        "image/svg+xml",
    ]
    .into_iter()
    .find(|t| types.iter().any(|x| x == t))
    .map(str::to_string)
    .or_else(|| types.iter().find(|t| t.starts_with("image/")).cloned());
    match pick {
        Some(mime) => Ok(Response::new(clipboard_read(&mime)?)),
        None => Ok(Response::new(Vec::new())),
    }
}

/// The text on the Wayland clipboard, or None.
#[tauri::command(async)]
fn read_clipboard_text() -> Result<Option<String>, String> {
    let types = clipboard_types()?;
    let pick = [
        "text/plain;charset=utf-8",
        "UTF8_STRING",
        "text/plain",
        "STRING",
        "TEXT",
    ]
    .into_iter()
    .find(|t| types.iter().any(|x| x == t));
    match pick {
        Some(mime) => Ok(Some(
            String::from_utf8_lossy(&clipboard_read(mime)?).into_owned(),
        )),
        None => Ok(None),
    }
}

#[tauri::command(async)]
fn copy_text(text: String) -> Result<(), String> {
    let mut child = Command::new("wl-copy")
        .args(["--type", "text/plain;charset=utf-8"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|e| format!("wl-copy: {e}"))?;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .map_err(|e| e.to_string())?;
    let status = child.wait().map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("wl-copy exited with {status}"))
    }
}

#[tauri::command]
fn open_external(url: String) {
    if let Ok(url) = Url::parse(&url) {
        open_url(&url);
    }
}

#[tauri::command]
fn quit(app: AppHandle) {
    QUITTING.store(true, Ordering::SeqCst);
    app.exit(0);
}

#[tauri::command]
fn cancel_close(state: tauri::State<'_, State>) {
    *state.close_requested_at.lock().unwrap() = None;
}

// ---------------------------------------------------------------- window

fn is_app_url(url: &Url) -> bool {
    match url.scheme() {
        "tauri" => url.host_str() == Some("localhost"),
        "http" | "https" => url.host_str() == Some("tauri.localhost"),
        "about" => true,
        _ => false,
    }
}

fn open_url(url: &Url) {
    if matches!(url.scheme(), "http" | "https" | "mailto") {
        let _ = Command::new("xdg-open")
            .arg(url.as_str())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

fn on_window_event(window: &tauri::Window, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    if QUITTING.load(Ordering::SeqCst) {
        return;
    }
    let state = window.state::<State>();
    let mut asked = state.close_requested_at.lock().unwrap();
    // If the page hasn't answered a close in 4 s it's wedged; let a second close through.
    if asked.is_some_and(|t| t.elapsed() > Duration::from_secs(4)) {
        return;
    }
    asked.get_or_insert_with(Instant::now);
    api.prevent_close();
    let _ = window.emit("close-requested", false);
}

/// SIGTERM/SIGINT/SIGHUP (logout, `kill`): flush the open drawing, then exit.
fn watch_signals(app: AppHandle) {
    use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
    let Ok(mut signals) = signal_hook::iterator::Signals::new([SIGTERM, SIGINT, SIGHUP]) else {
        return;
    };
    std::thread::spawn(move || {
        if signals.forever().next().is_some() {
            let _ = app.emit("close-requested", true);
            std::thread::sleep(Duration::from_secs(5));
            instance::remove_socket();
            std::process::exit(0);
        }
    });
}

// ---------------------------------------------------------------- cli

fn parse_args() -> Result<Option<Request>, String> {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let arg = match args.as_slice() {
        [] => return Ok(Some(Request::Focus)),
        [a] => a,
        _ => return Err("expected at most one argument".into()),
    };
    match arg.to_str() {
        Some("-h" | "--help") => {
            println!("{USAGE}");
            Ok(None)
        }
        Some("--version") => {
            println!("excalidraw {}", env!("CARGO_PKG_VERSION"));
            Ok(None)
        }
        Some("--new") => Ok(Some(Request::New)),
        Some("--list") => {
            let dir = drawings_dir();
            for e in list_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
                println!("{}", e.path);
            }
            Ok(None)
        }
        Some("-") => {
            let mut bytes = Vec::new();
            io::stdin()
                .read_to_end(&mut bytes)
                .map_err(|e| format!("stdin: {e}"))?;
            if bytes.is_empty() {
                return Err("nothing on stdin".into());
            }
            Ok(Some(Request::Image(bytes)))
        }
        Some(s) if s.starts_with('-') && s.len() > 1 => Err(format!("unknown option {s}")),
        _ => Ok(Some(Request::Open(absolute(Path::new(arg))?))),
    }
}

fn absolute(path: &Path) -> Result<PathBuf, String> {
    if let Ok(p) = path.canonicalize() {
        if p.is_file() {
            return Ok(p);
        }
        return Err(format!("{} is not a file", path.display()));
    }
    // A missing .excalidraw file is created on first save.
    if path.extension().is_some_and(|e| e == "excalidraw") {
        let parent = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        if let (Ok(dir), Some(name)) = (parent.canonicalize(), path.file_name()) {
            return Ok(dir.join(name));
        }
    }
    Err(format!("{}: no such file", path.display()))
}

// ---------------------------------------------------------------- main

fn main() {
    // The Wayland app id / Hyprland class, whatever the binary is called.
    gtk::glib::set_prgname(Some(instance::APP_ID));
    gtk::glib::set_application_name("Excalidraw");
    let req = match parse_args() {
        Ok(Some(req)) => req,
        Ok(None) => return,
        Err(msg) => {
            let usage_error = msg.starts_with("unknown option") || msg.starts_with("expected");
            if usage_error {
                eprintln!("excalidraw: {msg}\n\n{USAGE}");
            } else {
                eprintln!("excalidraw: {msg}");
            }
            std::process::exit(2);
        }
    };

    let mut listener = None;
    for _ in 0..5 {
        match instance::send_to_running(&req) {
            Ok(true) => return,
            Ok(false) => {}
            Err(e) => {
                eprintln!("excalidraw: the running instance did not answer: {e}");
                std::process::exit(1);
            }
        }
        match instance::bind() {
            Ok(Some(l)) => {
                listener = Some(l);
                break;
            }
            Ok(None) => continue, // lost a startup race; hand over to the winner
            Err(e) => {
                eprintln!(
                    "excalidraw: {}: {e}; running without single-instance",
                    instance::socket_path().display()
                );
                break;
            }
        }
    }

    let drawings = match ensure_drawings_dir() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("excalidraw: {}: {e}", drawings_dir().display());
            std::process::exit(1);
        }
    };

    SHARED.queue.lock().unwrap().push_back(req);
    let has_socket = listener.is_some();
    if let Some(l) = listener {
        instance::serve(l, deliver);
    }

    let app = tauri::Builder::default()
        .manage(State {
            drawings,
            allowed: Mutex::new(HashSet::new()),
            close_requested_at: Mutex::new(None),
            export_dir: Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            init,
            take_requests,
            take_image,
            list_drawings,
            read_file,
            write_file,
            new_drawing_path,
            rename_drawing,
            trash_drawing,
            save_export,
            copy_image,
            read_clipboard_image,
            read_clipboard_text,
            copy_text,
            open_external,
            quit,
            cancel_close,
        ])
        .on_window_event(on_window_event)
        .setup(|app| {
            let _ = SHARED.app.set(app.handle().clone());
            // Without GSettings (e.g. started outside the session) GTK leaves the
            // DPI at -1 and WebKit reports a negative devicePixelRatio.
            if let Some(settings) = gtk::Settings::default() {
                use gtk::prelude::*;
                if settings.gtk_xft_dpi() <= 0 {
                    settings.set_gtk_xft_dpi(96 * 1024);
                }
            }
            watch_signals(app.handle().clone());
            let window =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .title("Excalidraw")
                    .inner_size(1280.0, 820.0)
                    .min_inner_size(480.0, 360.0)
                    .background_color(Color(30, 30, 46, 255))
                    .disable_drag_drop_handler()
                    .on_navigation(|url| {
                        if is_app_url(url) {
                            return true;
                        }
                        open_url(url);
                        false
                    })
                    .on_new_window(|url, _features| {
                        open_url(&url);
                        NewWindowResponse::Deny
                    })
                    .on_document_title_changed(|window, title| {
                        let _ = window.set_title(&title);
                    })
                    .build()?;
            if std::env::var_os("EXCALIDRAW_DEBUG").is_some() {
                // Page console on stdout, and the inspector on right-click.
                let _ = window.with_webview(|webview| {
                    use webkit2gtk::{SettingsExt, WebViewExt};
                    if let Some(settings) = webview.inner().settings() {
                        settings.set_enable_write_console_messages_to_stdout(true);
                        settings.set_enable_developer_extras(true);
                    }
                });
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to start the app");

    app.run(move |_, event| {
        if let RunEvent::Exit = event {
            if has_socket {
                instance::remove_socket();
            }
        }
    });
}
