import { invoke } from "@tauri-apps/api/core";
import { useRef, useState } from "react";
import "./App.css";
import ImageBrowser from "./ImageBrowser";
import { plural } from "./format";
import type { ImageInfo, SaveOutcome } from "./types";

const FOLDER_KEY = "outputFolder";
const CONVERT_KEY = "convertTo";
const RECYCLE_KEY = "recycleOriginals";
type ConvertTo = "jpg" | "png";
/** Where images come from: a web page, or a folder on this PC. */
type Source = "web" | "folder";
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
  const [source, setSource] = useState<Source>("web");
  const [sourceFolder, setSourceFolder] = useState("");
  const [pageUrl, setPageUrl] = useState("");
  const [scanning, setScanning] = useState(false);
  const [progress, setProgress] = useState<{ total: number; done: number; failed: number } | null>(null);
  const [images, setImages] = useState<ImageInfo[]>([]);
  const [thumbs, setThumbs] = useState<Record<string, string>>({});
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [hideSmall, setHideSmall] = useState(true);
  /** File types picked under "Select by type". None picked means every type is shown. */
  const [pickedTypes, setPickedTypes] = useState<Set<string>>(new Set());
  const [convertTo, setConvertTo] = useState<ConvertTo>(() =>
    localStorage.getItem(CONVERT_KEY) === "png" ? "png" : "jpg",
  );
  const [recycleOriginals, setRecycleOriginals] = useState(() => localStorage.getItem(RECYCLE_KEY) === "true");
  const [saving, setSaving] = useState(false);
  const [saveResult, setSaveResult] = useState<{ text: string; failed: boolean } | null>(null);
  // Results of an older scan that finish late must not land in the current one.
  const scanId = useRef(0);

  const isSmall = (image: ImageInfo) => Math.max(image.width, image.height) < SMALL_IMAGE_PX;
  // A picked type can disappear when its originals go to the Recycle Bin.
  const typeFilterOn = images.some((image) => pickedTypes.has(image.extension));
  const ofPickedTypes = images.filter((image) => !typeFilterOn || pickedTypes.has(image.extension));
  const isShown = (image: ImageInfo) => !(hideSmall && isSmall(image));
  const visible = ofPickedTypes.filter(isShown).sort((a, b) => b.width * b.height - a.width * a.height);
  const types = [...new Set(images.map((image) => image.extension))].sort().map((type) => ({
    type,
    count: images.filter((image) => image.extension === type && isShown(image)).length,
    picked: pickedTypes.has(type),
  }));
  const toSave = visible.filter((image) => selected.has(image.url)).map((image) => image.url);
  const loading = progress !== null && progress.done < progress.total;

  async function pickFolder(onPicked: (picked: string) => void) {
    setError("");
    try {
      const picked = await invoke<string | null>("pick_folder");
      if (picked) onPicked(picked);
    } catch (err) {
      setError(String(err));
    }
  }

  /** Clears the current results. Anything still loading for them is ignored from here on. */
  function reset() {
    const id = ++scanId.current;
    Object.values(thumbs).forEach((thumb) => URL.revokeObjectURL(thumb));
    setError("");
    setSaveResult(null);
    setImages([]);
    setThumbs({});
    setSelected(new Set());
    setPickedTypes(new Set());
    setProgress(null);
    return id;
  }

  function changeSource(next: Source) {
    if (next === source) return;
    reset();
    setScanning(false);
    setSource(next);
  }

  async function scan(command: "scan_page" | "scan_folder", args: Record<string, string>) {
    const id = reset();
    const current = () => id === scanId.current;
    setScanning(true);
    try {
      const urls = await invoke<string[]>(command, args);
      if (!current()) return;
      setProgress({ total: urls.length, done: 0, failed: 0 });
      await runPool(urls, PARALLEL_DOWNLOADS, async (url) => {
        let failed = 0;
        try {
          // `url` is a web address or, for a folder, a file path. null means it was not an image
          // after all (often a web page): skipped, not an error.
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
      const outcomes = await invoke<SaveOutcome[]>("save_images", {
        urls: toSave,
        folder,
        convertTo,
        recycleOriginals: source === "folder" && recycleOriginals,
      });
      const failed = outcomes.filter((outcome) => outcome.error);
      const kept = outcomes.filter((outcome) => outcome.kept);
      const recycled = new Set(outcomes.filter((outcome) => outcome.recycled).map((outcome) => outcome.url));
      // Their files are gone from the source folder, so they cannot be saved again.
      setImages((prev) => prev.filter((image) => !recycled.has(image.url)));
      const saved = new Set(outcomes.filter((outcome) => outcome.path).map((outcome) => outcome.url));
      setSelected((prev) => new Set([...prev].filter((url) => !saved.has(url))));
      setSaveResult({
        text:
          `Saved ${plural(saved.size, "file")}.` +
          (recycled.size ? ` Moved ${plural(recycled.size, "original")} to the Recycle Bin.` : "") +
          (kept.length ? ` Kept ${plural(kept.length, "original")}: ${kept[0].kept}.` : "") +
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

  /** Picking a type shows it and ticks all its images. Unpicking it unticks them. */
  function toggleType(type: string) {
    const picked = new Set(pickedTypes);
    if (!picked.delete(type)) picked.add(type);
    setPickedTypes(picked);
    setSelected((prev) => {
      const next = new Set(prev);
      for (const image of images.filter((candidate) => candidate.extension === type)) {
        if (picked.has(type)) next.add(image.url);
        else next.delete(image.url);
      }
      return next;
    });
  }

  const web = source === "web";
  let status = web ? "Paste the address of a page to list its images." : "Choose a folder to list its images.";
  if (loading) {
    status = `Loading ${progress.done} of ${progress.total}…`;
  } else if (progress && images.length === 0 && saveResult) {
    status = "No images left to save. The originals are in the Recycle Bin.";
  } else if (progress) {
    status =
      `Found ${plural(images.length, "image")}.` +
      (progress.failed ? ` ${progress.failed} could not be loaded.` : "") +
      (images.length > 0
        ? ""
        : web
          ? " The page may need a login, or may add its images after it loads."
          : " Only image files directly in the folder are listed, not ones in its subfolders.");
  } else if (scanning) {
    status = web ? "Reading the page…" : "Reading the folder…";
  }

  return (
    <main className="shell">
      <h1>HiResHoard</h1>

      <section className="panel" aria-labelledby="source-heading">
        <div className="row toolbar">
          <h2 id="source-heading">1. Source</h2>
          <div className="segmented" role="group" aria-label="Source">
            {(["web", "folder"] as const).map((option) => (
              <button
                key={option}
                type="button"
                className="btn btn-ghost"
                aria-pressed={source === option}
                onClick={() => changeSource(option)}
              >
                {option === "web" ? "Website" : "Folder"}
              </button>
            ))}
          </div>
        </div>
        {web ? (
          <form
            className="row"
            onSubmit={(event) => {
              event.preventDefault();
              scan("scan_page", { url: pageUrl });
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
        ) : (
          <div className="row">
            <button
              type="button"
              className={`btn ${images.length ? "btn-secondary" : "btn-primary"}`}
              disabled={scanning}
              onClick={() =>
                pickFolder((picked) => {
                  setSourceFolder(picked);
                  scan("scan_folder", { folder: picked });
                })
              }
            >
              Choose source folder…
            </button>
            {sourceFolder && (
              <p className="path folder-path" title={sourceFolder}>
                {sourceFolder}
              </p>
            )}
          </div>
        )}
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

      <section className="panel folder" aria-labelledby="folder-heading">
        <h2 id="folder-heading">2. Output folder</h2>
        <p className={folder ? "path folder-path" : "muted folder-path"} title={folder}>
          {folder || "No folder chosen yet."}
        </p>
        <button
          type="button"
          className="btn btn-secondary"
          onClick={() =>
            pickFolder((picked) => {
              setFolder(picked);
              localStorage.setItem(FOLDER_KEY, picked);
            })
          }
        >
          Choose output folder…
        </button>
      </section>

      {/* The save bar outlives the last image, so the result of the save stays readable. */}
      {(images.length > 0 || saveResult) && (
        <>
          {images.length > 0 && (
            <ImageBrowser
              images={visible}
              thumbs={thumbs}
              selected={selected}
              types={types}
              // Images still loading would miss the tick, so types wait until all are in.
              typesDisabled={loading}
              onToggleType={toggleType}
              hiddenCount={ofPickedTypes.length - visible.length}
              hideSmall={hideSmall}
              onHideSmallChange={setHideSmall}
              onToggle={toggle}
              onSelectAll={() => setSelected(new Set(visible.map((image) => image.url)))}
              onSelectNone={() => setSelected(new Set())}
            />
          )}

          {/* Sticks to the bottom of the window so saving never needs a scroll past the grid. */}
          <section className="savebar" aria-label="Save">
            <label className="check">
              Save as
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
            {!web && (
              <label className="check">
                <input
                  type="checkbox"
                  checked={recycleOriginals}
                  disabled={saving}
                  onChange={(event) => {
                    setRecycleOriginals(event.currentTarget.checked);
                    localStorage.setItem(RECYCLE_KEY, String(event.currentTarget.checked));
                  }}
                />
                Move WebP and AVIF originals to Recycle Bin
              </label>
            )}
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
