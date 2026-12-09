// Runs before Excalidraw is imported (it is main.tsx's first import).
import { installCanvasFilterShim } from "./canvas-filter";
import { copyImage, copyText, readClipboardText, saveExport } from "./ipc";

declare global {
  interface Window {
    EXCALIDRAW_ASSET_PATH?: string | string[];
    EXCALIDRAW_EXPORT_SOURCE?: string;
  }
}

// Fonts load from our own bundle (dist/fonts), never from esm.sh.
window.EXCALIDRAW_ASSET_PATH = "/";
window.EXCALIDRAW_EXPORT_SOURCE = "excalidraw-desktop";

installCanvasFilterShim();

let notify: (message: string) => void = (message) => console.info(message);
export const setNotifier = (fn: (message: string) => void) => {
  notify = fn;
};

// Excalidraw's "Export image" saves via browser-fs-access, which in WebKitGTK
// falls back to clicking an <a download href="blob:...">. Catch that click and
// ask Rust for a native save dialog instead.
const nativeClick = HTMLAnchorElement.prototype.click;
HTMLAnchorElement.prototype.click = function (this: HTMLAnchorElement) {
  if (this.download && /^(blob|data):/.test(this.href)) {
    const { href, download } = this;
    void (async () => {
      try {
        const bytes = new Uint8Array(await (await fetch(href)).arrayBuffer());
        const saved = await saveExport(download, bytes);
        if (saved) notify(`Exported to ${saved}`);
      } catch (error) {
        notify(`Export failed: ${error}`);
      } finally {
        if (href.startsWith("blob:")) URL.revokeObjectURL(href);
      }
    })();
    return;
  }
  return nativeClick.call(this);
};

// "Copy to clipboard as PNG" uses navigator.clipboard.write([ClipboardItem]).
// Route images through wl-copy so other Wayland clients reliably get them.
if (!("ClipboardItem" in window)) {
  class ClipboardItemShim {
    private items: Record<string, Blob | Promise<Blob>>;
    constructor(items: Record<string, Blob | Promise<Blob>>) {
      this.items = items;
    }
    get types() {
      return Object.keys(this.items);
    }
    async getType(type: string) {
      return await this.items[type];
    }
  }
  (window as any).ClipboardItem = ClipboardItemShim;
}

const clipboard: any = navigator.clipboard ?? {};
if (!navigator.clipboard) {
  Object.defineProperty(navigator, "clipboard", { value: clipboard, configurable: true });
}
const nativeWrite = clipboard.write?.bind(clipboard);
clipboard.write = async (items: ClipboardItem[]) => {
  for (const item of items) {
    const type = item.types.find((t) => t.startsWith("image/"));
    if (type) {
      const blob = await item.getType(type);
      await copyImage(type, new Uint8Array(await blob.arrayBuffer()));
      return;
    }
  }
  if (nativeWrite) return nativeWrite(items);
  throw new Error("clipboard writes are not supported");
};

// Text goes through wl-copy / wl-paste too, so copying shapes always reaches
// the Wayland clipboard (and comes back on paste).
clipboard.writeText = (text: string) => copyText(text);
clipboard.readText = async () => (await readClipboardText()) ?? "";
