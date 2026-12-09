// Image intake: downscale and recompress big pictures before they land in the
// scene (they are stored base64 inside the .excalidraw JSON).

/** Longest side we keep, in pixels. */
export const MAX_SIDE = 2560;
/** Below this, an image that fits MAX_SIDE is kept byte-for-byte. */
const KEEP_BYTES = 1.5 * 1024 * 1024;

export type PreparedImage = {
  dataURL: string;
  mimeType: string;
  width: number;
  height: number;
};

export function sniffMime(bytes: Uint8Array, fallback = ""): string {
  const b = bytes;
  if (b[0] === 0x89 && b[1] === 0x50 && b[2] === 0x4e && b[3] === 0x47) return "image/png";
  if (b[0] === 0xff && b[1] === 0xd8 && b[2] === 0xff) return "image/jpeg";
  if (b[0] === 0x47 && b[1] === 0x49 && b[2] === 0x46) return "image/gif";
  if (b[0] === 0x52 && b[1] === 0x49 && b[2] === 0x46 && b[3] === 0x46 && b[8] === 0x57 && b[9] === 0x45)
    return "image/webp";
  if (b[0] === 0x42 && b[1] === 0x4d) return "image/bmp";
  const head = new TextDecoder().decode(b.subarray(0, 512)).trimStart();
  if (head.startsWith("<svg") || (head.startsWith("<?xml") && head.includes("<svg"))) return "image/svg+xml";
  if (head.startsWith("{")) return "application/json";
  return fallback;
}

export const isImageType = (mime: string) => /^image\/(png|jpeg|gif|webp|bmp|svg\+xml|avif)$/.test(mime);

const readDataURL = (blob: Blob) =>
  new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result as string);
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(blob);
  });

const loadImage = (url: string) =>
  new Promise<HTMLImageElement>((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error("could not decode image"));
    img.src = url;
  });

const toBlob = (canvas: HTMLCanvasElement, type: string, quality?: number) =>
  new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, type, quality));

let webp: boolean | undefined;
function supportsWebp() {
  if (webp === undefined) {
    const c = document.createElement("canvas");
    c.width = c.height = 1;
    webp = c.toDataURL("image/webp").startsWith("data:image/webp");
  }
  return webp;
}

function hasTransparency(ctx: CanvasRenderingContext2D, w: number, h: number) {
  const data = ctx.getImageData(0, 0, w, h).data;
  for (let i = 3; i < data.length; i += 4 * 7) if (data[i] < 255) return true;
  return false;
}

export async function prepareImage(blob: Blob): Promise<PreparedImage> {
  const mimeType = blob.type || sniffMime(new Uint8Array(await blob.slice(0, 512).arrayBuffer()));
  const original = await readDataURL(new Blob([blob], { type: mimeType }));
  const img = await loadImage(original);
  const width = img.naturalWidth || 512;
  const height = img.naturalHeight || 512;
  const scale = Math.min(1, MAX_SIDE / Math.max(width, height));

  // Vectors and animations stay as they are; so do images that are already small.
  if (mimeType === "image/svg+xml" || mimeType === "image/gif") {
    return { dataURL: original, mimeType, width, height };
  }
  if (scale === 1 && blob.size <= KEEP_BYTES && /^image\/(png|jpeg|webp)$/.test(mimeType)) {
    return { dataURL: original, mimeType, width, height };
  }

  const w = Math.max(1, Math.round(width * scale));
  const h = Math.max(1, Math.round(height * scale));
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext("2d", { willReadFrequently: true })!;
  ctx.imageSmoothingEnabled = true;
  ctx.imageSmoothingQuality = "high";
  ctx.drawImage(img, 0, 0, w, h);

  // Screenshots and diagrams compress well as PNG and stay sharp; photos don't.
  // Pick one encoder up front: each canvas encode of a big picture costs seconds.
  const bytesPerPixel = blob.size / (width * height);
  let best: Blob | null = null;
  if (mimeType !== "image/jpeg" && bytesPerPixel < 1) {
    const png = await toBlob(canvas, "image/png");
    if (png && png.size <= KEEP_BYTES) best = png;
  }
  if (!best) {
    const opaque = mimeType === "image/jpeg" || !hasTransparency(ctx, w, h);
    if (opaque) best = await toBlob(canvas, "image/jpeg", 0.85);
    else if (supportsWebp()) best = await toBlob(canvas, "image/webp", 0.85);
    best ??= await toBlob(canvas, "image/png");
  }
  if (!best) return { dataURL: original, mimeType, width, height };
  // Never make things worse than the original when no resize was needed.
  if (scale === 1 && best.size >= blob.size && isImageType(mimeType)) {
    return { dataURL: original, mimeType, width, height };
  }
  return { dataURL: await readDataURL(best), mimeType: best.type, width: w, height: h };
}

/** A content id for a file, so the same picture pasted twice is stored once. */
export async function fileIdFor(dataURL: string): Promise<string> {
  try {
    const digest = await crypto.subtle.digest("SHA-1", new TextEncoder().encode(dataURL));
    return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, "0")).join("");
  } catch {
    return `${Date.now().toString(36)}${Math.random().toString(36).slice(2)}`;
  }
}
