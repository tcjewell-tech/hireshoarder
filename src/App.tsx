import { invoke } from "@tauri-apps/api/core";
import { useState } from "react";
import "./App.css";

const FOLDER_KEY = "outputFolder";

function App() {
  const [folder, setFolder] = useState(() => localStorage.getItem(FOLDER_KEY) ?? "");
  const [error, setError] = useState("");
  const [pageUrl, setPageUrl] = useState("");
  const [scanning, setScanning] = useState(false);
  const [found, setFound] = useState<string[] | null>(null);

  async function scan() {
    setError("");
    setScanning(true);
    try {
      setFound(await invoke<string[]>("scan_page", { url: pageUrl }));
    } catch (err) {
      setFound(null);
      setError(String(err));
    } finally {
      setScanning(false);
    }
  }

  async function chooseFolder() {
    setError("");
    try {
      const picked = await invoke<string | null>("pick_output_folder");
      if (picked) {
        setFolder(picked);
        localStorage.setItem(FOLDER_KEY, picked);
      }
    } catch (err) {
      setError(String(err));
    }
  }

  return (
    <main className="shell">
      <h1>HiResHoard</h1>

      <section className="panel" aria-labelledby="folder-heading">
        <h2 id="folder-heading">Output folder</h2>
        <p className={folder ? "path" : "muted"}>{folder || "No folder chosen yet."}</p>
        <div className="row">
          <button type="button" className="btn btn-secondary" onClick={chooseFolder}>
            Choose folder…
          </button>
        </div>
      </section>

      <section className="panel" aria-labelledby="find-heading">
        <h2 id="find-heading">Find images</h2>
        <form
          className="row"
          onSubmit={(event) => {
            event.preventDefault();
            scan();
          }}
        >
          <input
            className="input"
            type="text"
            inputMode="url"
            aria-label="Web page address"
            placeholder="https://example.com/gallery"
            value={pageUrl}
            onChange={(event) => setPageUrl(event.currentTarget.value)}
          />
          <button type="submit" className="btn btn-primary" disabled={scanning || !pageUrl.trim()}>
            {scanning ? "Scanning…" : "Scan page"}
          </button>
        </form>
        <p className="muted" role="status">
          {found && (
            <>
              Found <span className="num">{found.length}</span> {found.length === 1 ? "image" : "images"}.
            </>
          )}
        </p>
      </section>

      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
    </main>
  );
}

export default App;
