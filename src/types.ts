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
}
