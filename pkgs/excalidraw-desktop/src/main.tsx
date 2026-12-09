import "./boot"; // first: sets EXCALIDRAW_ASSET_PATH and the export/clipboard shims
import "@excalidraw/excalidraw/index.css";
import "./style.css";
import { createRoot } from "react-dom/client";
import App from "./App";

createRoot(document.getElementById("root")!).render(<App />);
