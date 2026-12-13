import { invoke } from "@tauri-apps/api/core";
import { useRef, useState } from "react";
import "./App.css";
import ImageBrowser from "./ImageBrowser";
import { plural } from "./format";
import type { ImageInfo, SaveOutcome } from "./types";

const FOLDER_KEY = "outputFolder";
const CONVERT_KEY = "convertTo";
type ConvertTo = "jpg" | "png";
/** Images whose longest side is below this are treated as icons and thumbnails. */
const SMALL_IMAGE_PX = 400;
const PARALLEL_DOWNLOADS = 6;

async function runPool<T>(items: T[], limit: number, worker: (item: T) => Promise<void>) {
  let next = 0;
  const lanes = Array.from({ length: Math.min(limit, items.length) }, async () => {
    while (next < items.length) {
      await worker(items[next++]);
    }
  });
  await Promise.all(lanes);
}

function App() {
  const [folder, setFolder] = useState(() => localStorage.getItem(FOLDER_KEY) ?? "");
  const [error, setError] = useState("");
  const [pageUrl, setPageUrl] = useState("");
  const [scanning, setScanning] = useState(false);
  const [progress, setProgress] = useState<{ total: number; done: number; failed: number } | null>(null);
  const [images, setImages] = useState<ImageInfo[]>([]);
  const [thumbs, setThumbs] = useState<Record<string, string>>({});
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [hideSmall, setHideSmall] = useState(true);
  const [convertTo, setConvertTo] = useState<ConvertTo>(() =>
    localStorage.getItem(CONVERT_KEY) === "png" ? "png" : "jpg",
  );
  const [saving, setSaving] = useState(false);
  const [saveResult, setSaveResult] = useState<{ text: string; failed: boolean } | null>(null);
  // Results of an older scan that finish late must not land in the current one.
  const scanId = useRef(0);

  const isSmall = (image: ImageInfo) => Math.max(image.width, image.height) < SMALL_IMAGE_PX;
  const visible = images
    .filter((image) => !(hideSmall && isSmall(image)))
    .sort((a, b) => b.width * b.height - a.width * a.height);
  const toSave = visible.filter((image) => selected.has(image.url)).map((image) => image.url);
  const loading = progress !== null && progress.done < progress.total;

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

  async function scan() {
    const id = ++scanId.current;
    const current = () => id === scanId.current;
    Object.values(thumbs).forEach((thumb) => URL.revokeObjectURL(thumb));
    setError("");
    setSaveResult(null);
    setImages([]);
    setThumbs({});
    setSelected(new Set());
    setProgress(null);
    setScanning(true);
    try {
      const urls = await invoke<string[]>("scan_page", { url: pageUrl });
      if (!current()) return;
      setProgress({ total: urls.length, done: 0, failed: 0 });
      await runPool(urls, PARALLEL_DOWNLOADS, async (url) => {
        let failed = 0;
        try {
          // null means the link was not an image after all (often a web page): skipped, not an error.
          const info = await invoke<ImageInfo | null>("load_image", { url });
          if (info) {
            const png = await invoke<ArrayBuffer>("thumbnail", { url });
            if (!current()) return;
            const thumb = URL.createObjectURL(new Blob([png], { type: "image/png" }));
            setImages((prev) => [...prev, info]);
            setThumbs((prev) => ({ ...prev, [url]: thumb }));
          }
        } catch {
          failed = 1;
        }
        if (current()) {
          setProgress((prev) => prev && { ...prev, done: prev.done + 1, failed: prev.failed + failed });
        }
      });
    } catch (err) {
      if (current()) setError(String(err));
    } finally {
      if (current()) setScanning(false);
    }
  }

  async function save() {
    setSaveResult(null);
    setSaving(true);
    try {
      const outcomes = await invoke<SaveOutcome[]>("save_images", { urls: toSave, folder, convertTo });
      const failed = outcomes.filter((outcome) => outcome.error);
      const saved = new Set(outcomes.filter((outcome) => outcome.path).map((outcome) => outcome.url));
      setSelected((prev) => new Set([...prev].filter((url) => !saved.has(url))));
      setSaveResult({
        text:
          `Saved ${plural(saved.size, "file")}.` +
          (failed.length ? ` ${failed.length} failed: ${failed[0].error}` : ""),
        failed: failed.length > 0,
      });
    } catch (err) {
      setSaveResult({ text: String(err), failed: true });
    } finally {
      setSaving(false);
    }
  }

  function toggle(url: string) {
    setSelected((prev) => {
      const next = new Set(prev);
      if (!next.delete(url)) next.add(url);
      return next;
    });
  }

  let status = "Paste the address of a page to list its images.";
  if (loading) {
    status = `Loading ${progress.done} of ${progress.total}…`;
  } else if (progress) {
    status =
      `Found ${plural(images.length, "image")}.` +
      (progress.failed ? ` ${progress.failed} could not be loaded.` : "") +
      (images.length === 0 ? " The page may need a login, or may add its images after it loads." : "");
  } else if (scanning) {
    status = "Reading the page…";
  }

  return (
    <main className="shell">
      <h1>HiResHoard</h1>

      <section className="panel folder" aria-labelledby="folder-heading">
        <h2 id="folder-heading">Output folder</h2>
        <p className={folder ? "path folder-path" : "muted folder-path"} title={folder}>
          {folder || "No folder chosen yet."}
        </p>
        <button type="button" className="btn btn-secondary" onClick={chooseFolder}>
          Choose folder…
        </button>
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
            autoFocus
            spellCheck={false}
            aria-label="Web page address"
            placeholder="https://example.com/gallery"
            value={pageUrl}
            onChange={(event) => setPageUrl(event.currentTarget.value)}
          />
          <button
            type="submit"
            className={`btn ${images.length ? "btn-secondary" : "btn-primary"}`}
            disabled={scanning || !pageUrl.trim()}
          >
            {scanning ? "Scanning…" : "Scan page"}
          </button>
        </form>
        {loading && <progress className="progress" value={progress.done} max={progress.total} />}
        <p className="muted num" role="status">
          {status}
        </p>
        {error && (
          <p className="error" role="alert">
            {error}
          </p>
        )}
      </section>

      {images.length > 0 && (
        <>
          <ImageBrowser
            images={visible}
            thumbs={thumbs}
            selected={selected}
            hiddenCount={images.length - visible.length}
            hideSmall={hideSmall}
            onHideSmallChange={setHideSmall}
            onToggle={toggle}
            onSelectAll={() => setSelected(new Set(visible.map((image) => image.url)))}
            onSelectNone={() => setSelected(new Set())}
          />

          {/* Sticks to the bottom of the window so saving never needs a scroll past the grid. */}
          <section className="savebar" aria-label="Save">
            <label className="check">
              Convert WebP and AVIF to
              <select
                className="input select"
                value={convertTo}
                onChange={(event) => {
                  const next: ConvertTo = event.currentTarget.value === "png" ? "png" : "jpg";
                  setConvertTo(next);
                  localStorage.setItem(CONVERT_KEY, next);
                }}
              >
                <option value="jpg">JPG</option>
                <option value="png">PNG</option>
              </select>
            </label>
            <p className={saveResult?.failed ? "error savebar-status" : "muted savebar-status"} role="status">
              {saveResult?.text || (!folder && "Choose an output folder first.")}
            </p>
            <button
              type="button"
              className="btn btn-primary"
              disabled={saving || toSave.length === 0 || !folder}
              onClick={save}
            >
              {saving ? "Saving…" : toSave.length ? `Save ${plural(toSave.length, "image")}` : "Save selected"}
            </button>
          </section>
        </>
      )}
    </main>
  );
}

export default App;
