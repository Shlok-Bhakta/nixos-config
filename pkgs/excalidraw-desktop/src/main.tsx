import "./boot"; // first: EXCALIDRAW_ASSET_PATH/EXPORT_SOURCE and the export, clipboard and canvas shims
import "@excalidraw/excalidraw/index.css";
import "./style.css";
import { createRoot } from "react-dom/client";

// App (and with it Excalidraw) loads after boot on purpose: Excalidraw reads
// some globals when its module is evaluated, and a static import would be
// hoisted above boot's code by the bundler.
const { default: App } = await import("./App");
createRoot(document.getElementById("root")!).render(<App />);
