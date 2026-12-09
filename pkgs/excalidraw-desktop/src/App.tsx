import { Excalidraw, MainMenu, Sidebar, THEME } from "@excalidraw/excalidraw";
import type { ExcalidrawImperativeAPI } from "@excalidraw/excalidraw/types";
import { useMemo, useState, useSyncExternalStore } from "react";
import { setNotifier } from "./boot";
import { CANVAS_BG, controller } from "./controller";
import { openExternal } from "./ipc";

const ago = (ms: number) => {
  const s = Math.round((Date.now() - ms) / 1000);
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.floor(s / 60)} min ago`;
  if (s < 86400) return `${Math.floor(s / 3600)} h ago`;
  if (s < 86400 * 7) return `${Math.floor(s / 86400)} d ago`;
  return new Date(ms).toLocaleDateString();
};

const size = (bytes: number) =>
  bytes < 1024 * 1024 ? `${Math.max(1, Math.round(bytes / 1024))} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`;

const folderIcon = (
  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round">
    <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
  </svg>
);

function DrawingsSidebar() {
  const ui = useSyncExternalStore(controller.subscribe, controller.getUi);
  const [filter, setFilter] = useState("");
  const [docked, setDocked] = useState(true);
  const entries = useMemo(() => {
    const q = filter.trim().toLowerCase();
    return q ? ui.entries.filter((e) => e.name.toLowerCase().includes(q)) : ui.entries;
  }, [ui.entries, filter]);

  return (
    <Sidebar name="drawings" docked={docked} onDock={setDocked} className="drawings-sidebar">
      <Sidebar.Header>
        <div className="drawings-header">
          <span>Drawings</span>
          <button className="drawings-new" onClick={() => void controller.newDrawing()} title="New drawing (Ctrl+N)">
            + New
          </button>
        </div>
      </Sidebar.Header>
      <div className="drawings-body">
        <input
          className="drawings-filter"
          placeholder="Filter…"
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && entries[0]) void controller.open(entries[0].path);
          }}
        />
        {ui.error && <div className="drawings-error">{ui.error}</div>}
        {!ui.path && (
          <div className="drawing current unsaved">
            <div className="drawing-name">{ui.name}</div>
            <div className="drawing-meta">new — saved on first change</div>
          </div>
        )}
        <ul className="drawings-list">
          {entries.map((e) => (
            <li
              key={e.path}
              className={`drawing${e.path === ui.path ? " current" : ""}`}
              onClick={() => void controller.open(e.path)}
              title={e.path}
            >
              <div className="drawing-name">{e.name}</div>
              <div className="drawing-meta">
                {ago(e.modified)} · {size(e.size)}
              </div>
              <div className="drawing-actions">
                <button
                  title="Rename"
                  onClick={(ev) => {
                    ev.stopPropagation();
                    void controller.rename(e.path);
                  }}
                >
                  ✎
                </button>
                <button
                  title="Move to trash"
                  onClick={(ev) => {
                    ev.stopPropagation();
                    void controller.trash(e.path);
                  }}
                >
                  ✕
                </button>
              </div>
            </li>
          ))}
        </ul>
        {!ui.entries.length && <div className="drawings-empty">No drawings yet in {ui.drawingsDir}</div>}
      </div>
    </Sidebar>
  );
}

function SaveState() {
  const ui = useSyncExternalStore(controller.subscribe, controller.getUi);
  return (
    <div className="top-right">
      {ui.error && (
        <span className="save-error" title={ui.error}>
          Not saved
        </span>
      )}
      <Sidebar.Trigger name="drawings" icon={folderIcon} title="Drawings (Ctrl+O)" />
    </div>
  );
}

export default function App() {
  const initialData = useMemo(
    () => ({
      appState: { theme: THEME.DARK, viewBackgroundColor: CANVAS_BG },
      libraryItems: controller.loadLibrary(),
    }),
    [],
  );

  return (
    <Excalidraw
      theme={THEME.DARK}
      initialData={initialData}
      excalidrawAPI={(api: ExcalidrawImperativeAPI) => {
        setNotifier((m) => controller.toast(m));
        controller.attach(api).catch((e) => console.error("[excalidraw] attach failed", e));
      }}
      onChange={controller.onChange}
      onLibraryChange={controller.onLibraryChange}
      aiEnabled={false}
      handleKeyboardGlobally
      validateEmbeddable={() => false}
      onLinkOpen={(element, event) => {
        const link = element.link ?? "";
        if (/^(https?|mailto):/i.test(link)) {
          event.preventDefault();
          void openExternal(link);
        }
      }}
      UIOptions={{
        canvasActions: {
          loadScene: false,
          saveToActiveFile: false,
          export: false,
          toggleTheme: false,
          saveAsImage: true,
          changeViewBackgroundColor: true,
          clearCanvas: true,
        },
      }}
      renderTopRightUI={() => <SaveState />}
    >
      <MainMenu>
        <MainMenu.Item onSelect={() => void controller.newDrawing()} shortcut="Ctrl+N">
          New drawing
        </MainMenu.Item>
        <MainMenu.Item onSelect={() => controller.toggleDrawings()} shortcut="Ctrl+O">
          Drawings…
        </MainMenu.Item>
        <MainMenu.Item onSelect={() => void controller.rename()} shortcut="Ctrl+Shift+S">
          Rename…
        </MainMenu.Item>
        <MainMenu.Item onSelect={() => void controller.trash()}>Move to trash</MainMenu.Item>
        <MainMenu.Separator />
        <MainMenu.DefaultItems.SaveAsImage />
        <MainMenu.DefaultItems.SearchMenu />
        <MainMenu.DefaultItems.CommandPalette />
        <MainMenu.DefaultItems.Help />
        <MainMenu.DefaultItems.ClearCanvas />
        <MainMenu.Separator />
        <MainMenu.DefaultItems.ChangeCanvasBackground />
      </MainMenu>
      <DrawingsSidebar />
    </Excalidraw>
  );
}
