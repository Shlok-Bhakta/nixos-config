// Excalidraw's dark mode inverts the whole canvas with CSS and un-inverts
// pictures by drawing them with ctx.filter = "invert(100%) hue-rotate(180deg)
// saturate(1.25)". WebKit's 2D canvas ignores ctx.filter, so pasted screenshots
// would show colour-inverted. If the filter doesn't work, draw a pre-inverted,
// cached copy of the picture instead.

function canvasFilterWorks(): boolean {
  try {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 1;
    const ctx = canvas.getContext("2d");
    if (!ctx) return true;
    ctx.filter = "invert(100%)";
    ctx.fillStyle = "#fff";
    ctx.fillRect(0, 0, 1, 1);
    return ctx.getImageData(0, 0, 1, 1).data[0] < 128;
  } catch {
    return true;
  }
}

// invert(100%) then hue-rotate(180deg) then saturate(1.25), as one 3x3 matrix.
const MATRIX = (() => {
  const c = -1;
  const h = [
    [0.213 + c * 0.787, 0.715 - c * 0.715, 0.072 - c * 0.072],
    [0.213 - c * 0.213, 0.715 + c * 0.285, 0.072 - c * 0.072],
    [0.213 - c * 0.213, 0.715 - c * 0.715, 0.072 + c * 0.928],
  ];
  const s = 1.25;
  const sat = [
    [0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s],
    [0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s],
    [0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s],
  ];
  return sat.map((row) => [0, 1, 2].map((j) => row.reduce((sum, v, k) => sum + v * h[k][j], 0)));
})();

type Source = HTMLImageElement | HTMLCanvasElement | ImageBitmap;
const cache = new WeakMap<object, HTMLCanvasElement>();

function inverted(source: Source): CanvasImageSource {
  const hit = cache.get(source);
  if (hit) return hit;
  const width = source instanceof HTMLImageElement ? source.naturalWidth : source.width;
  const height = source instanceof HTMLImageElement ? source.naturalHeight : source.height;
  if (!width || !height) return source;
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d", { willReadFrequently: true })!;
  ctx.drawImage(source, 0, 0);
  const image = ctx.getImageData(0, 0, width, height);
  const d = image.data;
  const [m0, m1, m2] = MATRIX;
  for (let i = 0; i < d.length; i += 4) {
    const r = 255 - d[i];
    const g = 255 - d[i + 1];
    const b = 255 - d[i + 2];
    d[i] = m0[0] * r + m0[1] * g + m0[2] * b;
    d[i + 1] = m1[0] * r + m1[1] * g + m1[2] * b;
    d[i + 2] = m2[0] * r + m2[1] * g + m2[2] * b;
  }
  ctx.putImageData(image, 0, 0);
  cache.set(source, canvas);
  return canvas;
}

export function installCanvasFilterShim() {
  if (canvasFilterWorks()) return;
  const proto = CanvasRenderingContext2D.prototype;
  const state = new WeakMap<CanvasRenderingContext2D, { filter: string; stack: string[] }>();
  const of = (ctx: CanvasRenderingContext2D) => {
    let s = state.get(ctx);
    if (!s) state.set(ctx, (s = { filter: "none", stack: [] }));
    return s;
  };
  Object.defineProperty(proto, "filter", {
    configurable: true,
    get(this: CanvasRenderingContext2D) {
      return of(this).filter;
    },
    set(this: CanvasRenderingContext2D, value: string) {
      of(this).filter = String(value);
    },
  });
  const { save, restore, drawImage } = proto;
  proto.save = function (this: CanvasRenderingContext2D) {
    const s = of(this);
    s.stack.push(s.filter);
    return save.call(this);
  };
  proto.restore = function (this: CanvasRenderingContext2D) {
    const s = of(this);
    if (s.stack.length) s.filter = s.stack.pop()!;
    return restore.call(this);
  };
  proto.drawImage = function (this: CanvasRenderingContext2D, image: CanvasImageSource, ...rest: number[]) {
    if (
      of(this).filter.startsWith("invert(100%)") &&
      (image instanceof HTMLImageElement || image instanceof HTMLCanvasElement || image instanceof ImageBitmap)
    ) {
      image = inverted(image);
    }
    return (drawImage as (...args: unknown[]) => void).call(this, image, ...rest);
  } as typeof drawImage;
  console.info("[excalidraw] canvas filter shim on");
}
