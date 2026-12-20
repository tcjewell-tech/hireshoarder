import { memo, useState } from "react";
import { formatBytes, formatDimensions, plural } from "./format";
import type { ImageInfo, TypeSummary } from "./types";

interface Props {
  images: ImageInfo[];
  thumbs: Record<string, string>;
  selected: Set<string>;
  selectedCount: number;
  types: TypeSummary[];
  typesDisabled: boolean;
  onToggleType: (type: string) => void;
  hiddenCount: number;
  hideSmall: boolean;
  onHideSmallChange: (hide: boolean) => void;
  onToggle: (url: string) => void;
  onSelectAll: () => void;
  onSelectNone: () => void;
}

type View = "grid" | "list";

const ImageBrowser = memo(function ImageBrowser(props: Props) {
  const { images, thumbs, selected, selectedCount } = props;
  const [view, setView] = useState<View>("grid");

  const preview = (image: ImageInfo, className: string) => {
    const src = thumbs[image.url];
    return src ? <img className={className} src={src} alt="" /> : <span className={className} />;
  };

  return (
    <section className="panel" aria-labelledby="images-heading">
      <div className="row toolbar">
        <h2 id="images-heading">Images</h2>
        <p className="muted num toolbar-count">
          {selectedCount} of {plural(images.length, "image")} selected
          {props.hideSmall && props.hiddenCount > 0 && ` · ${props.hiddenCount} small hidden`}
        </p>
        <label className="check">
          <input
            type="checkbox"
            checked={props.hideSmall}
            onChange={(event) => props.onHideSmallChange(event.currentTarget.checked)}
          />
          Hide small images
        </label>
      </div>

      <div className="row toolbar">
        <div className="segmented" role="group" aria-label="View">
          {(["grid", "list"] as const).map((option) => (
            <button
              key={option}
              type="button"
              className="btn btn-ghost"
              aria-pressed={view === option}
              onClick={() => setView(option)}
            >
              {option === "grid" ? "Grid" : "List"}
            </button>
          ))}
        </div>
        <button type="button" className="btn btn-ghost" onClick={props.onSelectAll}>
          Select all
        </button>
        <button type="button" className="btn btn-ghost" onClick={props.onSelectNone} disabled={selectedCount === 0}>
          Select none
        </button>
        <div className="row" role="group" aria-labelledby="types-label">
          <span id="types-label">Select by type</span>
          <div className="segmented">
            {props.types.map(({ type, count, picked }) => (
              <button
                key={type}
                type="button"
                className="btn btn-ghost num"
                aria-pressed={picked}
                disabled={props.typesDisabled}
                onClick={() => props.onToggleType(type)}
              >
                {type.toUpperCase()} ({count})
              </button>
            ))}
          </div>
        </div>
      </div>

      {images.length === 0 ? (
        <p className="muted">Only small images here. Untick "Hide small images" to see them.</p>
      ) : view === "grid" ? (
        <ul className="grid">
          {images.map((image) => {
            const isSelected = selected.has(image.url);
            const fileName = `${image.fileStem}.${image.extension}`;
            return (
              <li key={image.url}>
                <label className="tile" data-selected={isSelected}>
                  {preview(image, "thumb")}
                  <span className="tile-name">
                    <input
                      type="checkbox"
                      checked={isSelected}
                      onChange={() => props.onToggle(image.url)}
                    />
                    <span className="path clamp" title={fileName}>
                      {fileName}
                    </span>
                  </span>
                  <span className="muted num">
                    {formatDimensions(image.width, image.height)} · {formatBytes(image.byteLen)}
                  </span>
                </label>
              </li>
            );
          })}
        </ul>
      ) : (
        <table className="list">
          <thead>
            <tr>
              <th scope="col">Select</th>
              <th scope="col">Preview</th>
              <th scope="col">Name</th>
              <th scope="col" className="numeric">
                Dimensions
              </th>
              <th scope="col" className="numeric">
                Size
              </th>
              <th scope="col">Format</th>
            </tr>
          </thead>
          <tbody>
            {images.map((image) => {
              const isSelected = selected.has(image.url);
              const fileName = `${image.fileStem}.${image.extension}`;
              return (
                <tr key={image.url} data-selected={isSelected}>
                  <td>
                    <input
                      type="checkbox"
                      aria-label={`Select ${fileName}`}
                      checked={isSelected}
                      onChange={() => props.onToggle(image.url)}
                    />
                  </td>
                  <td>{preview(image, "thumb-sm")}</td>
                  <td className="path">{fileName}</td>
                  <td className="num numeric">{formatDimensions(image.width, image.height)}</td>
                  <td className="num numeric">{formatBytes(image.byteLen)}</td>
                  <td>{image.extension.toUpperCase()}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
    </section>
  );
});

export default ImageBrowser;
