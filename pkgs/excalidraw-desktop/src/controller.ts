// The document model: which file is open, autosave, opening files/images,
// and the drawings list. Kept outside React so callbacks never go stale.
import {
  CaptureUpdateAction,
  convertToExcalidrawElements,
  hashElementsVersion,
  loadFromBlob,
  loadLibraryFromBlob,
  serializeAsJSON,
  serializeLibraryAsJSON,
  viewportCoordsToSceneCoords,
} from "@excalidraw/excalidraw";
import type { ExcalidrawElement, FileId } from "@excalidraw/excalidraw/element/types";
import type {
  AppState,
  BinaryFileData,
  BinaryFiles,
  ExcalidrawImperativeAPI,
  LibraryItems,
} from "@excalidraw/excalidraw/types";
import { listen } from "@tauri-apps/api/event";
import * as ipc from "./ipc";
import { fileIdFor, isImageType, prepareImage, sniffMime, type PreparedImage } from "./images";

/** Light lavender that Excalidraw's dark-mode filter renders as Catppuccin Mocha base. */
export const CANVAS_BG = "#eeeeff";
const SAVE_DELAY = 1000;
const SAVE_MAX_WAIT = 5000;
const RETRY_DELAY = 5000;
/** Excalidraw re-measures text once fonts load; that isn't a user edit. */
const SETTLE_MS = 1500;

export type Ui = {
  path: string | null;
  name: string;
  entries: ipc.Entry[];
  error: string | null;
  drawingsDir: string;
};

type Scene = {
  elements: readonly ExcalidrawElement[];
  appState?: Partial<AppState>;
  files?: BinaryFiles;
};

const encoder = new TextEncoder();

const pad = (n: number) => String(n).padStart(2, "0");
export function timestampStem(d = new Date()) {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}-${pad(d.getHours())}${pad(d.getMinutes())}`;
}

const sceneSignature = (elements: readonly ExcalidrawElement[], files: BinaryFiles, background: string) =>
  `${hashElementsVersion(elements)}:${elements.length}:${Object.keys(files).length}:${background}`;

/** Printed to stdout only when EXCALIDRAW_DEBUG is set (WebKit console forwarding). */
const debug = (...args: unknown[]) => console.info("[excalidraw]", ...args);

const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e));

class Controller {
  private api: ExcalidrawImperativeAPI | null = null;
  ui: Ui = { path: null, name: "Untitled", entries: [], error: null, drawingsDir: "" };
  private listeners = new Set<() => void>();

  // Autosave state. `gen` counts real scene changes, `savedGen` the last one on disk.
  private stem = "";
  private sig = "";
  private gen = 0;
  private savedGen = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private firstUnsaved = 0;
  private saving: Promise<void> | null = null;
  private suspended = true;
  private settleUntil = 0;
  private userActedAt = 0;
  private loadedAt = 0;

  private queue: Promise<unknown> = Promise.resolve();
  private closing = false;
  private libraryReady = false;
  private pointer = { x: 0, y: 0 };
  private clipboardEventSeen = false;

  subscribe = (fn: () => void) => {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  };
  getUi = () => this.ui;

  private setUi(patch: Partial<Ui>) {
    this.ui = { ...this.ui, ...patch };
    document.title = `${this.ui.name} — Excalidraw`;
    this.listeners.forEach((fn) => fn());
  }

  toast(message: string, duration = 4000) {
    this.api?.setToast({ message, closable: true, duration });
  }

  /** Run document operations one at a time. */
  private enqueue<T>(fn: () => Promise<T>): Promise<T> {
    const next = this.queue.then(fn, fn);
    this.queue = next.catch((e) => {
      debug("error", errorText(e));
      this.toast(errorText(e), 8000);
    });
    return next;
  }

  get dirty() {
    return this.gen !== this.savedGen;
  }

  // ------------------------------------------------------------ startup

  async attach(api: ExcalidrawImperativeAPI) {
    if (this.api) return;
    this.api = api;
    debug("attach", innerWidth, innerHeight, devicePixelRatio, matchMedia("(pointer: coarse)").matches);
    const { drawings } = await ipc.init();
    this.setUi({ drawingsDir: drawings });
    void this.refresh();
    await listen("requests", () => void this.enqueue(() => this.handleRequests(false)));
    await listen<boolean>("close-requested", (e) => void this.close(e.payload));
    window.addEventListener("focus", () => void this.refresh());
    for (const type of ["pointerdown", "keydown", "wheel"] as const) {
      window.addEventListener(type, () => (this.userActedAt = performance.now()), { capture: true, passive: true });
    }
    window.addEventListener("pointermove", (e) => (this.pointer = { x: e.clientX, y: e.clientY }), { passive: true });
    window.addEventListener("paste", this.onPaste, { capture: true });
    window.addEventListener("drop", this.onDrop, { capture: true });
    window.addEventListener("keydown", this.onKeyDown, { capture: true });
    for (const type of ["paste", "copy", "cut"] as const) {
      document.addEventListener(type, () => (this.clipboardEventSeen = true), { capture: true });
    }
    debug("listeners ready");
    void this.enqueue(() => this.handleRequests(true));
  }

  private async handleRequests(startup: boolean) {
    const requests = await ipc.takeRequests();
    debug("requests", JSON.stringify(requests));
    for (const req of requests) {
      if (req.kind === "focus") {
        if (startup) await this.openLatest();
      } else if (req.kind === "new") {
        await this.startNew();
      } else if (req.kind === "open") {
        await this.openPath(req.path);
      } else if (req.kind === "image") {
        await this.openBytes(await ipc.takeImage(req.id), "", timestampStem());
      }
    }
  }

  async refresh() {
    try {
      this.setUi({ entries: await ipc.listDrawings() });
    } catch (e) {
      this.toast(`Couldn't list drawings: ${errorText(e)}`);
    }
  }

  // ------------------------------------------------------------ autosave

  onChange = (elements: readonly ExcalidrawElement[], appState: AppState, files: BinaryFiles) => {
    if (this.suspended) return;
    const sig = sceneSignature(elements, files, appState.viewBackgroundColor);
    if (sig === this.sig) return; // scroll, zoom, selection, hover...
    this.sig = sig;
    const now = performance.now();
    if (now < this.settleUntil && this.userActedAt < this.loadedAt) return;
    this.gen++;
    this.schedule(SAVE_DELAY);
  };

  private schedule(delay: number) {
    clearTimeout(this.timer);
    const now = Date.now();
    if (!this.firstUnsaved) this.firstUnsaved = now;
    const wait = Math.max(0, Math.min(delay, this.firstUnsaved + SAVE_MAX_WAIT - now));
    this.timer = setTimeout(() => {
      this.flush().catch(() => {});
    }, wait);
  }

  /** Write the open drawing if it has unsaved changes. Throws if saving fails. */
  async flush(): Promise<void> {
    clearTimeout(this.timer);
    while (this.saving) await this.saving.catch(() => {});
    if (!this.dirty || !this.api) return;
    this.saving = this.write();
    try {
      await this.saving;
    } finally {
      this.saving = null;
    }
  }

  private async write() {
    const api = this.api!;
    const gen = this.gen;
    try {
      if (!this.ui.path) {
        const path = await ipc.newDrawingPath(this.stem || timestampStem());
        this.setUi({ path, name: ipc.stemOf(path) });
      }
      const json = serializeAsJSON(api.getSceneElements(), api.getAppState(), api.getFiles(), "local");
      await ipc.writeFile(this.ui.path!, encoder.encode(json));
      debug("saved", this.ui.path, json.length);
      this.savedGen = Math.max(this.savedGen, gen);
      if (this.ui.error) this.setUi({ error: null });
      if (this.dirty) {
        this.firstUnsaved = 0;
        this.schedule(SAVE_DELAY);
      } else {
        this.firstUnsaved = 0;
      }
      void this.refresh();
    } catch (e) {
      const message = `Not saved: ${errorText(e)}`;
      this.setUi({ error: message });
      this.schedule(RETRY_DELAY);
      throw new Error(message);
    }
  }

  // ------------------------------------------------------------ documents

  /** Save the current drawing before switching away; asks if that fails. */
  private async leave(): Promise<boolean> {
    try {
      await this.flush();
      return true;
    } catch (e) {
      return window.confirm(`${errorText(e)}\n\nSwitch anyway and lose the unsaved changes to “${this.ui.name}”?`);
    }
  }

  private load(scene: Scene, doc: { path: string | null; stem: string; dirty: boolean }) {
    const api = this.api!;
    this.suspended = true;
    clearTimeout(this.timer);
    const openSidebar = api.getAppState().openSidebar;
    const background = scene.appState?.viewBackgroundColor ?? CANVAS_BG;
    const name = doc.path ? ipc.stemOf(doc.path) : doc.stem || "Untitled";

    api.resetScene(); // also clears undo history
    if (scene.files) api.addFiles(Object.values(scene.files));
    api.updateScene({
      elements: scene.elements,
      appState: {
        viewBackgroundColor: background,
        gridSize: scene.appState?.gridSize ?? 20,
        gridStep: scene.appState?.gridStep ?? 5,
        gridModeEnabled: scene.appState?.gridModeEnabled ?? false,
        name,
        openSidebar,
      },
      captureUpdate: CaptureUpdateAction.NEVER,
    });
    api.history.clear();

    this.stem = doc.stem;
    this.sig = sceneSignature(api.getSceneElementsIncludingDeleted(), api.getFiles(), background);
    this.gen = this.savedGen = 0;
    this.firstUnsaved = 0;
    this.loadedAt = performance.now();
    this.settleUntil = this.loadedAt + SETTLE_MS;
    this.suspended = false;
    this.setUi({ path: doc.path, name, error: null });
    if (doc.dirty) {
      this.gen = 1;
      this.schedule(0);
    }
    if (scene.elements.length) {
      requestAnimationFrame(() =>
        api.scrollToContent(undefined, { fitToViewport: true, viewportZoomFactor: 0.9, maxZoom: 1, animate: false }),
      );
    }
  }

  newDrawing = () => this.enqueue(() => this.startNew());

  private async startNew(stem = "") {
    if (!(await this.leave())) return;
    this.load({ elements: [] }, { path: null, stem, dirty: false });
  }

  open = (path: string) => this.enqueue(() => this.openPath(path));

  private async openLatest() {
    const entries = await ipc.listDrawings().catch(() => [] as ipc.Entry[]);
    this.setUi({ entries });
    if (entries.length) await this.openPath(entries[0].path);
    else await this.startNew();
    this.api!.toggleSidebar({ name: "drawings", force: true });
  }

  private async openPath(path: string) {
    if (path === this.ui.path) return;
    let bytes: Uint8Array;
    try {
      bytes = await ipc.readFile(path);
    } catch (e) {
      if (String(e) === "ENOENT" && path.endsWith(".excalidraw")) {
        // `excalidraw new.excalidraw`: start empty, create the file on first change.
        if (!(await this.leave())) return;
        this.load({ elements: [] }, { path, stem: ipc.stemOf(path), dirty: false });
        return;
      }
      throw new Error(`Couldn't open ${ipc.basename(path)}: ${errorText(e)}`);
    }
    await this.openBytes(bytes, path, ipc.stemOf(path));
  }

  /**
   * One path for every input: drawings, PNG/SVG with an embedded scene, and
   * plain images (which become a new drawing). Only real drawings are saved
   * back in place; anything else gets a new file in ~/Drawings.
   */
  private async openBytes(bytes: Uint8Array, path: string, stem: string) {
    const isDrawing = /\.(excalidraw|json)$/i.test(path);
    if (isDrawing && bytes.length === 0) {
      if (!(await this.leave())) return;
      this.load({ elements: [] }, { path, stem, dirty: false });
      return;
    }
    if (/\.excalidrawlib$/i.test(path)) {
      await this.api!.updateLibrary({
        libraryItems: new Blob([bytes as BlobPart], { type: "application/vnd.excalidrawlib+json" }),
        merge: true,
        openLibraryMenu: true,
      });
      return;
    }
    const mime = isDrawing ? "application/json" : sniffMime(bytes, "application/octet-stream");
    const blob = new Blob([bytes as BlobPart], { type: mime });
    if (isDrawing || mime === "application/json" || mime === "image/png" || mime === "image/svg+xml") {
      try {
        const scene = await loadFromBlob(blob, null, null);
        if (!(await this.leave())) return;
        this.load(scene, isDrawing ? { path, stem, dirty: false } : { path: null, stem, dirty: true });
        return;
      } catch (e) {
        if (isDrawing || mime === "application/json") {
          // Never adopt a file we couldn't read: autosave would overwrite it.
          throw new Error(`Couldn't read ${ipc.basename(path)}: ${errorText(e)}`);
        }
      }
    }
    if (!isImageType(mime)) throw new Error(`${ipc.basename(path) || "Input"} is not a drawing or an image`);
    const image = await prepareImage(blob);
    if (!(await this.leave())) return;
    this.load({ elements: [] }, { path: null, stem, dirty: false });
    await this.insertImages([image], { x: 0, y: 0 }, false);
    this.api!.scrollToContent(undefined, { fitToViewport: true, viewportZoomFactor: 0.9, maxZoom: 1, animate: false });
  }

  /** Add pictures centred on a scene point, as one undoable step. */
  private async insertImages(images: PreparedImage[], at: { x: number; y: number }, fitViewport: boolean) {
    const api = this.api!;
    const st = api.getAppState();
    const files: BinaryFileData[] = [];
    const skeletons: Parameters<typeof convertToExcalidrawElements>[0] = [];
    let x = at.x;
    for (const image of images) {
      const id = (await fileIdFor(image.dataURL)) as FileId;
      files.push({
        id,
        dataURL: image.dataURL as BinaryFileData["dataURL"],
        mimeType: image.mimeType as BinaryFileData["mimeType"],
        created: Date.now(),
        lastRetrieved: Date.now(),
      });
      let { width, height } = image;
      if (fitViewport) {
        const k = Math.min(1, (st.width * 0.6) / st.zoom.value / width, (st.height * 0.6) / st.zoom.value / height);
        width *= k;
        height *= k;
      }
      skeletons.push({ type: "image", fileId: id, x: x - width / 2, y: at.y - height / 2, width, height, status: "saved" });
      x += width + 20;
    }
    api.addFiles(files);
    const added = convertToExcalidrawElements(skeletons);
    api.updateScene({
      elements: [...api.getSceneElementsIncludingDeleted(), ...added],
      appState: { selectedElementIds: Object.fromEntries(added.map((e) => [e.id, true])) },
      captureUpdate: CaptureUpdateAction.IMMEDIATELY,
    });
    // Count it even inside the post-load settle window.
    this.userActedAt = performance.now();
    this.sig = "";
    this.onChange(api.getSceneElementsIncludingDeleted(), api.getAppState(), api.getFiles());
  }

  private pointerScenePoint() {
    const st = this.api!.getAppState();
    const inside =
      this.pointer.x > st.offsetLeft &&
      this.pointer.y > st.offsetTop &&
      this.pointer.x < st.offsetLeft + st.width &&
      this.pointer.y < st.offsetTop + st.height;
    const client = inside
      ? { clientX: this.pointer.x, clientY: this.pointer.y }
      : { clientX: st.offsetLeft + st.width / 2, clientY: st.offsetTop + st.height / 2 };
    return viewportCoordsToSceneCoords(client, st);
  }

  // ------------------------------------------------------------ paste & drop

  private onPaste = (event: ClipboardEvent) => {
    const target = event.target as HTMLElement | null;
    if (target?.closest("input, textarea, [contenteditable=true]")) return;
    const data = event.clipboardData;
    const images = [...(data?.files ?? [])].filter((f) => isImageType(f.type));
    const hasOther = !!data && data.types.some((t) => t === "text/plain" || t === "text/html" || t === "text/uri-list");
    debug("paste", JSON.stringify(data ? [...data.types] : null), images.length);
    if (images.length) {
      event.preventDefault();
      event.stopImmediatePropagation();
      void this.enqueue(() => this.pasteBlobs(images));
    } else if (!hasOther) {
      // WebKitGTK may not expose a Wayland image selection to the page; ask wl-paste.
      event.preventDefault();
      event.stopImmediatePropagation();
      void this.enqueue(async () => {
        const bytes = await ipc.readClipboardImage();
        if (!bytes.length) return;
        const mime = sniffMime(bytes);
        if (!isImageType(mime)) return;
        await this.pasteBlobs([new Blob([bytes as BlobPart], { type: mime })]);
      });
    }
  };

  /**
   * WebKitGTK doesn't reliably fire copy/cut/paste for Ctrl+C/X/V when no
   * editable element has focus. If the shortcut produced no event, make one,
   * reading the system clipboard through wl-paste for pastes.
   */
  private clipboardShortcut(key: "c" | "x" | "v", plain: boolean) {
    this.clipboardEventSeen = false;
    setTimeout(() => {
      if (this.clipboardEventSeen) return;
      debug("synthesizing", key);
      if (key !== "v") {
        document.dispatchEvent(
          new ClipboardEvent(key === "c" ? "copy" : "cut", { clipboardData: new DataTransfer(), bubbles: true }),
        );
        return;
      }
      void this.enqueue(async () => {
        const bytes = await ipc.readClipboardImage();
        const mime = bytes.length ? sniffMime(bytes) : "";
        if (isImageType(mime)) return this.pasteBlobs([new Blob([bytes as BlobPart], { type: mime })]);
        const text = await ipc.readClipboardText();
        if (!text) return;
        const data = new DataTransfer();
        data.setData("text/plain", text);
        const event = new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true });
        if (!event.clipboardData) Object.defineProperty(event, "clipboardData", { value: data });
        if (plain) debug("plain paste");
        document.dispatchEvent(event);
      });
    }, 40);
  }

  private async pasteBlobs(blobs: Blob[]) {
    const started = performance.now();
    const images = await Promise.all(blobs.map(prepareImage));
    debug("prepared", Math.round(performance.now() - started), "ms", images.map((i) => `${i.mimeType} ${i.width}x${i.height}`));
    await this.insertImages(images, this.pointerScenePoint(), true);
  }

  private onDrop = (event: DragEvent) => {
    const files = [...(event.dataTransfer?.files ?? [])];
    if (!files.length) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    const st = this.api!.getAppState();
    const at = viewportCoordsToSceneCoords({ clientX: event.clientX, clientY: event.clientY }, st);
    void this.enqueue(async () => {
      const images: Blob[] = [];
      for (const file of files) {
        const bytes = new Uint8Array(await file.arrayBuffer());
        const mime = file.type || sniffMime(bytes);
        const isScene = /\.(excalidraw|excalidrawlib)$/i.test(file.name) || mime === "application/json";
        if (!isScene && isImageType(mime) && !(await hasEmbeddedScene(file, mime))) {
          images.push(new Blob([bytes as BlobPart], { type: mime }));
          continue;
        }
        // A dropped drawing has no path in the webview: open it as a copy in ~/Drawings.
        if (/\.excalidrawlib$/i.test(file.name)) await this.openBytes(bytes, file.name, ipc.stemOf(file.name));
        else await this.openBytes(bytes, "", ipc.stemOf(file.name) || timestampStem());
        return;
      }
      if (images.length) {
        const prepared = await Promise.all(images.map(prepareImage));
        await this.insertImages(prepared, at, true);
      }
    });
  };

  // ------------------------------------------------------------ keys & menu actions

  private onKeyDown = (event: KeyboardEvent) => {
    if (!(event.ctrlKey || event.metaKey) || event.altKey) return;
    const key = event.key.toLowerCase();
    if (key === "c" || key === "x" || key === "v") {
      const target = event.target as HTMLElement | null;
      if (!target?.closest("input, textarea, [contenteditable=true]")) this.clipboardShortcut(key, event.shiftKey);
      return;
    }
    const run = (fn: () => void) => {
      event.preventDefault();
      event.stopImmediatePropagation();
      fn();
    };
    if (key === "s" && !event.shiftKey) run(() => void this.saveNow());
    else if (key === "s" && event.shiftKey) run(() => void this.rename());
    else if (key === "o" && !event.shiftKey) run(() => this.toggleDrawings());
    else if (key === "n" && !event.shiftKey) run(() => void this.newDrawing());
    else if (key === "q" && !event.shiftKey) run(() => void this.close(false));
  };

  toggleDrawings = () => this.api?.toggleSidebar({ name: "drawings" });

  saveNow = async () => {
    if (!this.dirty && this.ui.path) return this.toast("Saved", 1200);
    if (!this.ui.path && !this.dirty) return this.toast("Nothing to save yet", 1500);
    try {
      await this.flush();
      this.toast("Saved", 1200);
    } catch (e) {
      this.toast(errorText(e), 8000);
    }
  };

  rename = (path = this.ui.path) =>
    this.enqueue(async () => {
      const current = path === this.ui.path;
      const oldName = path ? ipc.stemOf(path) : this.stem || this.ui.name;
      const name = window.prompt("Rename drawing", oldName)?.trim();
      if (!name || name === oldName) return;
      if (!path) {
        // Not on disk yet: it'll be created with this name.
        this.stem = name;
        this.setUi({ name });
        if (this.dirty) await this.flush();
        return;
      }
      if (current) await this.flush();
      const renamed = await ipc.renameDrawing(path, name);
      if (current) {
        this.setUi({ path: renamed, name: ipc.stemOf(renamed) });
        this.api!.updateScene({ appState: { name: ipc.stemOf(renamed) }, captureUpdate: CaptureUpdateAction.NEVER });
      }
      await this.refresh();
    });

  trash = (path = this.ui.path) =>
    this.enqueue(async () => {
      if (!path) {
        // An unsaved new drawing: just start over.
        this.load({ elements: [] }, { path: null, stem: "", dirty: false });
        return;
      }
      if (!window.confirm(`Move “${ipc.stemOf(path)}” to the trash?`)) return;
      if (path === this.ui.path) {
        clearTimeout(this.timer);
        this.savedGen = this.gen; // nothing left to save
        while (this.saving) await this.saving.catch(() => {});
        await ipc.trashDrawing(path);
        const entries = (await ipc.listDrawings()).filter((e) => e.path !== path);
        this.setUi({ path: null }); // so openPath doesn't skip
        if (entries.length) await this.openPath(entries[0].path);
        else this.load({ elements: [] }, { path: null, stem: "", dirty: false });
      } else {
        await ipc.trashDrawing(path);
      }
      await this.refresh();
      this.toast(`Moved ${ipc.stemOf(path)} to the trash`, 2500);
    });

  // ------------------------------------------------------------ library

  async loadLibrary(): Promise<LibraryItems> {
    const { drawings } = await ipc.init();
    try {
      const bytes = await ipc.readFile(`${drawings}/.library.excalidrawlib`);
      const items = await loadLibraryFromBlob(new Blob([bytes as BlobPart], { type: "application/json" }));
      this.libraryReady = true;
      return items;
    } catch (e) {
      // Missing is fine; anything else must not be overwritten by an empty library.
      if (String(e) === "ENOENT") this.libraryReady = true;
      else this.toast(`Couldn't read the library: ${errorText(e)}`);
      return [];
    }
  }

  onLibraryChange = (items: LibraryItems) => {
    if (!this.libraryReady || !this.ui.drawingsDir) return;
    const path = `${this.ui.drawingsDir}/.library.excalidrawlib`;
    ipc.writeFile(path, encoder.encode(serializeLibraryAsJSON(items))).catch((e) =>
      this.toast(`Couldn't save the library: ${errorText(e)}`),
    );
  };

  // ------------------------------------------------------------ closing

  /** Save, then quit. `force` (SIGTERM) skips questions. */
  async close(force: boolean) {
    if (this.closing) return;
    this.closing = true;
    try {
      await this.queue.catch(() => {});
      await this.flush();
    } catch (e) {
      if (!force && !window.confirm(`${errorText(e)}\n\nQuit anyway and lose the unsaved changes?`)) {
        this.closing = false;
        await ipc.cancelClose();
        return;
      }
    }
    await ipc.quit();
  }
}

async function hasEmbeddedScene(blob: Blob, mime: string) {
  if (mime !== "image/png" && mime !== "image/svg+xml") return false;
  try {
    await loadFromBlob(blob, null, null);
    return true;
  } catch {
    return false;
  }
}

export const controller = new Controller();
