import { invoke } from "@tauri-apps/api/core";
import { useState } from "react";
import "./App.css";

const FOLDER_KEY = "outputFolder";

function App() {
  const [folder, setFolder] = useState(() => localStorage.getItem(FOLDER_KEY) ?? "");
  const [error, setError] = useState("");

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

      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
    </main>
  );
}

export default App;
