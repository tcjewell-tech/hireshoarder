import { memo, useState } from "react";
import { PencilMark } from "./ContactSheet";
import Segmented from "./Segmented";
import { formatBytes, formatDimensions, tileShape } from "./format";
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

  return (
    <section aria-label="Images">
      <div className="row toolbar">
        <p className="num">
          {selectedCount} of {images.length} selected
          {props.hideSmall && props.hiddenCount > 0 && ` · ${props.hiddenCount} small hidden`}
        </p>
        <div className="row choices">
          <button type="button" className="btn btn-ghost" onClick={props.onSelectAll}>
            Select all
          </button>
          <button type="button" className="btn btn-ghost" onClick={props.onSelectNone} disabled={selectedCount === 0}>
            Select none
          </button>
        </div>
        <div className="row choices" role="group" aria-labelledby="types-label">
          <span id="types-label" className="muted">
            Select by type
          </span>
          {props.types.map(({ type, count, picked }) => (
            <button
              key={type}
              type="button"
              className="btn btn-ghost"
              aria-pressed={picked}
              disabled={props.typesDisabled}
              onClick={() => props.onToggleType(type)}
            >
              {type.toUpperCase()} <span className="num">{count}</span>
            </button>
          ))}
        </div>
        <div className="row toolbar-end">
          <label className="check">
            <input
              type="checkbox"
              checked={props.hideSmall}
              onChange={(event) => props.onHideSmallChange(event.currentTarget.checked)}
            />
            Hide small images
          </label>
          <Segmented label="View" options={{ grid: "Grid", list: "List" }} value={view} onChange={setView} />
        </div>
      </div>

      {images.length === 0 ? (
        <p className="muted">Only small images here. Untick "Hide small images" to see them.</p>
      ) : view === "grid" ? (
        <ul className="grid">
          {images.map((image) => {
            const isSelected = selected.has(image.url);
            const fileName = `${image.fileStem}.${image.extension}`;
            const shape = tileShape(image.width, image.height);
            return (
              <li key={image.url} data-shape={shape}>
                <label className="tile" data-selected={isSelected}>
                  <span className="frame">
                    <img className="thumb" data-shape={shape} src={thumbs[image.url]} alt="" />
                    <PencilMark />
                  </span>
                  <span className="tile-name">
                    <input
                      type="checkbox"
                      checked={isSelected}
                      onChange={() => props.onToggle(image.url)}
                    />
                    <span className="path" title={fileName}>
                      {fileName}
                    </span>
                  </span>
                  <span className="muted num tile-meta">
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
                  <td>
                    <img className="thumb-sm" src={thumbs[image.url]} alt="" />
                  </td>
                  <td className="name">{fileName}</td>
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
