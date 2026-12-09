// Thin wrappers over the Rust commands in src-tauri/src/main.rs.
import { invoke } from "@tauri-apps/api/core";

export type Entry = { name: string; path: string; modified: number; size: number };

export type Request =
  | { kind: "focus" }
  | { kind: "new" }
  | { kind: "open"; path: string }
  | { kind: "image"; id: number };

const bytesOf = (data: ArrayBuffer) => new Uint8Array(data);

export const init = () => invoke<{ drawings: string }>("init");
export const takeRequests = () => invoke<Request[]>("take_requests");
export const takeImage = async (id: number) => bytesOf(await invoke<ArrayBuffer>("take_image", { id }));
export const listDrawings = () => invoke<Entry[]>("list_drawings");
export const readFile = async (path: string) => bytesOf(await invoke<ArrayBuffer>("read_file", { path }));
export const newDrawingPath = (stem: string) => invoke<string>("new_drawing_path", { stem });
export const renameDrawing = (path: string, name: string) => invoke<string>("rename_drawing", { path, name });
export const trashDrawing = (path: string) => invoke<void>("trash_drawing", { path });
export const openExternal = (url: string) => invoke<void>("open_external", { url });
export const quit = () => invoke<void>("quit");
export const cancelClose = () => invoke<void>("cancel_close");

// Binary bodies go raw; string arguments ride in (percent-encoded) headers.
export const writeFile = (path: string, data: Uint8Array) =>
  invoke<void>("write_file", data, { headers: { "x-path": encodeURIComponent(path) } });

export const saveExport = (name: string, data: Uint8Array) =>
  invoke<string | null>("save_export", data, { headers: { "x-name": encodeURIComponent(name) } });

export const copyImage = (mime: string, data: Uint8Array) =>
  invoke<void>("copy_image", data, { headers: { "x-mime": encodeURIComponent(mime) } });

export const readClipboardImage = async () => bytesOf(await invoke<ArrayBuffer>("read_clipboard_image"));
export const readClipboardText = () => invoke<string | null>("read_clipboard_text");
export const copyText = (text: string) => invoke<void>("copy_text", { text });

export const basename = (path: string) => path.slice(path.lastIndexOf("/") + 1);
export const stemOf = (path: string) =>
  basename(path).replace(/\.[^.]+$/, "").replace(/\.excalidraw$/, "");
