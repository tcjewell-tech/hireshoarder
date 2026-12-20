/** Mirrors `ImageInfo` in src-tauri/src/images.rs. */
export interface ImageInfo {
  url: string;
  fileStem: string;
  extension: string;
  width: number;
  height: number;
  byteLen: number;
}

/** Mirrors `SaveOutcome` in src-tauri/src/lib.rs. */
export interface SaveOutcome {
  url: string;
  path: string | null;
  error: string | null;
  /** The original was moved to the Recycle Bin. */
  recycled: boolean;
  /** Why an original that should have been moved is still there. */
  kept: string | null;
}

/** One entry in the "Select by type" toolbar. */
export interface TypeSummary {
  type: string;
  count: number;
  picked: boolean;
}
