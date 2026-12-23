import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import "./App.css";
import ContactSheet from "./ContactSheet";
import ImageBrowser from "./ImageBrowser";
import Segmented from "./Segmented";
import { plural } from "./format";
import type { ImageInfo, SaveOutcome, TypeSummary } from "./types";

const FOLDER_KEY = "outputFolder";
const CONVERT_KEY = "convertTo";
const RECYCLE_KEY = "recycleOriginals";
type ConvertTo = "jpg" | "png";
/** Where images come from: a web page, or a folder on this PC. */
type Source = "web" | "folder";
/** Images whose longest side is below this are treated as icons and thumbnails. */
const SMALL_IMAGE_PX = 400;
const PARALLEL_DOWNLOADS = 6;
const BUDGET_PREFIX = "Memory limit reached.";
const UTF8_DECODER = new TextDecoder();

/** Unpacks the binary response from Rust `load_image` (see `encode_loaded_image` in images.rs). */
export function decodeLoadedImage(buffer: ArrayBuffer): { info: ImageInfo; preview: Blob } | null {
  if (buffer.byteLength === 0) return null;
  const view = new DataView(buffer);
  const bytes = new Uint8Array(buffer);
  let offset = 0;
  const width = view.getUint32(offset, true);
  offset += 4;
  const height = view.getUint32(offset, true);
  offset += 4;
  const byteLen = Number(view.getBigUint64(offset, true));
  offset += 8;
  const previewKind = view.getUint8(offset);
  offset += 1;
  const readStr = () => {
    const len = view.getUint32(offset, true);
    offset += 4;
    const text = UTF8_DECODER.decode(bytes.subarray(offset, offset + len));
    offset += len;
    return text;
  };
  const url = readStr();
  const fileStem = readStr();
  const extension = readStr();
  const preview = new Blob([bytes.subarray(offset)], {
    type: previewKind === 1 ? "image/png" : "image/jpeg",
  });
  return {
    info: { url, fileStem, extension, width, height, byteLen },
    preview,
  };
}

async function runPool<T>(
  items: T[],
  limit: number,
  shouldStop: () => boolean,
  worker: (item: T) => Promise<void>,
) {
  let next = 0;
  const lanes = Array.from({ length: Math.min(limit, items.length) }, async () => {
    while (!shouldStop() && next < items.length) {
      await worker(items[next++]);
    }
  });
  await Promise.all(lanes);
}

/** Computes the sorted visible images, hidden small count, and per-type counts in O(N + N log N). */
export function deriveImageView(
  images: readonly ImageInfo[],
  pickedTypes: ReadonlySet<string>,
  hideSmall: boolean,
): { visible: ImageInfo[]; hiddenCount: number; types: TypeSummary[] } {
  const typeCounts = new Map<string, number>();
  // A picked type can disappear when its originals go to the Recycle Bin.
  let typeFilterOn = false;
  for (const image of images) {
    const small = Math.max(image.width, image.height) < SMALL_IMAGE_PX;
    const shown = !(hideSmall && small);
    typeCounts.set(image.extension, (typeCounts.get(image.extension) ?? 0) + (shown ? 1 : 0));
    if (!typeFilterOn && pickedTypes.has(image.extension)) {
      typeFilterOn = true;
    }
  }

  const visible: ImageInfo[] = [];
  let hiddenCount = 0;
  for (const image of images) {
    if (typeFilterOn && !pickedTypes.has(image.extension)) continue;
    if (hideSmall && Math.max(image.width, image.height) < SMALL_IMAGE_PX) {
      hiddenCount += 1;
    } else {
      visible.push(image);
    }
  }
  visible.sort((a, b) => b.width * b.height - a.width * a.height);

  const types = [...typeCounts.keys()].sort().map((type) => ({
    type,
    count: typeCounts.get(type) ?? 0,
    picked: pickedTypes.has(type),
  }));

  return { visible, hiddenCount, types };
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
  // Tracks every live preview blob URL so resets, recycles and unmount never leak them.
  const thumbsRef = useRef<Map<string, string>>(new Map());

  const revokeAllThumbs = useCallback(() => {
    for (const thumb of thumbsRef.current.values()) URL.revokeObjectURL(thumb);
    thumbsRef.current.clear();
  }, []);

  useEffect(() => revokeAllThumbs, [revokeAllThumbs]);

  const { visible, hiddenCount, types } = useMemo(
    () => deriveImageView(images, pickedTypes, hideSmall),
    [images, pickedTypes, hideSmall],
  );
  const toSave = useMemo(
    () => visible.filter((image) => selected.has(image.url)).map((image) => image.url),
    [visible, selected],
  );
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
    revokeAllThumbs();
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
    if (next === source || saving) return;
    reset();
    setScanning(false);
    setSource(next);
  }

  async function scan(command: "scan_page" | "scan_folder", args: Record<string, string>) {
    const id = reset();
    const current = () => id === scanId.current;
    let budgetHit = false;
    setScanning(true);
    try {
      const urls = await invoke<string[]>(command, args);
      if (!current()) return;
      setProgress({ total: urls.length, done: 0, failed: 0 });
      await runPool(
        urls,
        PARALLEL_DOWNLOADS,
        () => !current() || budgetHit,
        async (url) => {
          let failed = 0;
          try {
            // `url` is a web address or, for a folder, a file path. An empty response means it was
            // not an image after all (often a web page): skipped, not an error.
            const frame = await invoke<ArrayBuffer>("load_image", { url });
            if (!current()) return;
            const loaded = decodeLoadedImage(frame);
            if (loaded) {
              const thumb = URL.createObjectURL(loaded.preview);
              const previous = thumbsRef.current.get(url);
              if (previous) URL.revokeObjectURL(previous);
              thumbsRef.current.set(url, thumb);
              setImages((prev) => [...prev, loaded.info]);
              setThumbs((prev) => ({ ...prev, [url]: thumb }));
            }
          } catch (err) {
            const message = String(err);
            if (message.startsWith(BUDGET_PREFIX)) {
              budgetHit = true;
              if (current()) setError(message);
              return;
            }
            failed = 1;
          }
          if (current()) {
            setProgress((prev) => prev && { ...prev, done: prev.done + 1, failed: prev.failed + failed });
          }
        },
      );
      if (budgetHit && current()) {
        // Finish the loading state so the already-loaded images can be filtered and saved (ADR-010).
        setProgress((prev) => prev && { ...prev, total: prev.done });
      }
    } catch (err) {
      if (current()) setError(String(err));
    } finally {
      if (current()) setScanning(false);
    }
  }

  async function save() {
    const id = scanId.current;
    setSaveResult(null);
    setSaving(true);
    try {
      const outcomes = await invoke<SaveOutcome[]>("save_images", {
        urls: toSave,
        folder,
        convertTo,
        recycleOriginals: source === "folder" && recycleOriginals,
      });
      if (id !== scanId.current) return;
      const saved = new Set<string>();
      const recycled = new Set<string>();
      let keptCount = 0;
      let firstKept: string | null = null;
      let failedCount = 0;
      let firstError: string | null = null;
      for (const outcome of outcomes) {
        if (outcome.path) saved.add(outcome.url);
        if (outcome.recycled) recycled.add(outcome.url);
        if (outcome.kept) {
          keptCount += 1;
          firstKept ??= outcome.kept;
        }
        if (outcome.error) {
          failedCount += 1;
          firstError ??= outcome.error;
        }
      }
      if (recycled.size > 0) {
        // Their files are gone from the source folder, so they cannot be saved again.
        setImages((prev) => prev.filter((image) => !recycled.has(image.url)));
        for (const url of recycled) {
          const thumb = thumbsRef.current.get(url);
          if (thumb) {
            URL.revokeObjectURL(thumb);
            thumbsRef.current.delete(url);
          }
        }
        setThumbs((prev) => {
          const next = { ...prev };
          for (const url of recycled) delete next[url];
          return next;
        });
      }
      if (saved.size > 0) {
        setSelected((prev) => {
          const next = new Set(prev);
          for (const url of saved) next.delete(url);
          return next;
        });
      }
      setSaveResult({
        text:
          `Saved ${plural(saved.size, "file")}.` +
          (recycled.size ? ` Moved ${plural(recycled.size, "original")} to the Recycle Bin.` : "") +
          (keptCount ? ` Kept ${plural(keptCount, "original")}: ${firstKept}.` : "") +
          (failedCount ? ` ${failedCount} failed: ${firstError}` : ""),
        failed: failedCount > 0,
      });
    } catch (err) {
      if (id === scanId.current) setSaveResult({ text: String(err), failed: true });
    } finally {
      setSaving(false);
    }
  }

  const toggle = useCallback((url: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (!next.delete(url)) next.add(url);
      return next;
    });
  }, []);

  /** Picking a type shows it and ticks its shown images. Unpicking it unticks them. */
  const toggleType = useCallback(
    (type: string) => {
      const added = !pickedTypes.has(type);
      setPickedTypes((prev) => {
        const next = new Set(prev);
        if (added) next.add(type);
        else next.delete(type);
        return next;
      });
      setSelected((prev) => {
        const next = new Set(prev);
        for (const image of images) {
          if (image.extension !== type) continue;
          if (added) {
            if (!(hideSmall && Math.max(image.width, image.height) < SMALL_IMAGE_PX)) {
              next.add(image.url);
            }
          } else {
            next.delete(image.url);
          }
        }
        return next;
      });
    },
    [hideSmall, images, pickedTypes],
  );

  const selectAll = useCallback(() => setSelected(new Set(visible.map((image) => image.url))), [visible]);
  const selectNone = useCallback(() => setSelected(new Set()), []);

  const web = source === "web";
  let status = web ? "Paste the address of a page to list its images" : "Choose a folder to list its images";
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
      <section className="source" aria-label="Source">
        <div className="row">
          <h1>HiResHoarder</h1>
          <Segmented
            label="Source"
            options={{ web: "Website", folder: "Folder" }}
            value={source}
            disabled={saving}
            onChange={changeSource}
          />
          {web ? (
            <form
              className="source-pick"
              onSubmit={(event) => {
                event.preventDefault();
                if (scanning || saving || !pageUrl.trim()) return;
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
                disabled={scanning || saving || !pageUrl.trim()}
              >
                {scanning ? "Scanning…" : "Scan page"}
              </button>
            </form>
          ) : (
            <div className="source-pick">
              <button
                type="button"
                className={`btn ${images.length ? "btn-secondary" : "btn-primary"}`}
                disabled={scanning || saving}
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
                <p className="path" title={sourceFolder}>
                  {sourceFolder}
                </p>
              )}
            </div>
          )}
        </div>
        {error && (
          <p className="error" role="alert">
            {error}
          </p>
        )}
        {loading && (
          <progress className="progress" aria-label="Images loaded" value={progress.done} max={progress.total} />
        )}
      </section>

      <div className={images.length > 0 ? "stage" : "stage stage-empty"}>
        {images.length === 0 && <ContactSheet blank={progress !== null} />}
        <p className="muted status" role="status">
          {status}
        </p>
        {images.length > 0 && (
          <ImageBrowser
            images={visible}
            thumbs={thumbs}
            selected={selected}
            selectedCount={toSave.length}
            types={types}
            // Images still loading would miss the tick, so types wait until all are in.
            typesDisabled={loading}
            onToggleType={toggleType}
            hiddenCount={hiddenCount}
            hideSmall={hideSmall}
            onHideSmallChange={setHideSmall}
            onToggle={toggle}
            onSelectAll={selectAll}
            onSelectNone={selectNone}
          />
        )}
      </div>

      <section className="savebar" aria-label="Save">
        <p className={saveResult?.failed ? "error savebar-status" : "savebar-status"} role="status">
          {saveResult?.text}
        </p>
        <div className="row">
          <div className="output">
            <h2>Output folder</h2>
            <p className={folder ? "path" : "path muted"} title={folder}>
              {folder || "No folder chosen yet"}
            </p>
          </div>
          <button
            type="button"
            // The next step when images are ticked but have nowhere to go.
            className={`btn ${toSave.length > 0 && !folder ? "btn-primary" : "btn-secondary"}`}
            onClick={() =>
              pickFolder((picked) => {
                setFolder(picked);
                localStorage.setItem(FOLDER_KEY, picked);
              })
            }
          >
            Choose output folder…
          </button>
          {/* These outlive the last image, so the bar does not jump when a save empties the list. */}
          {(images.length > 0 || saveResult) && (
            <>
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
              <div className="row save-actions">
                <div className="check">
                  <span aria-hidden="true">Save as</span>
                  <Segmented
                    label="Save as"
                    options={{ jpg: "JPG", png: "PNG" }}
                    value={convertTo}
                    onChange={(next) => {
                      setConvertTo(next);
                      localStorage.setItem(CONVERT_KEY, next);
                    }}
                  />
                </div>
                <button
                  type="button"
                  className="btn btn-primary"
                  disabled={saving || toSave.length === 0 || !folder}
                  onClick={save}
                >
                  {saving ? "Saving…" : toSave.length ? `Save ${plural(toSave.length, "image")}` : "Save selected"}
                </button>
              </div>
            </>
          )}
        </div>
      </section>
    </main>
  );
}

export default App;
