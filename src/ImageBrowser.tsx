import { useState } from "react";
import { formatBytes, formatDimensions, plural } from "./format";
import type { ImageInfo } from "./types";

interface Props {
  images: ImageInfo[];
  thumbs: Record<string, string>;
  selected: Set<string>;
  hiddenCount: number;
  hideSmall: boolean;
  onHideSmallChange: (hide: boolean) => void;
  onToggle: (url: string) => void;
  onSelectAll: () => void;
  onSelectNone: () => void;
}

type View = "grid" | "list";

function ImageBrowser(props: Props) {
  const { images, thumbs, selected } = props;
  const [view, setView] = useState<View>("grid");
  const selectedCount = images.filter((image) => selected.has(image.url)).length;

  const preview = (image: ImageInfo, className: string) =>
    thumbs[image.url] ? (
      <img className={className} src={thumbs[image.url]} alt="" />
    ) : (
      <span className={className} />
    );
  const name = (image: ImageInfo) => `${image.fileStem}.${image.extension}`;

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
      </div>

      {images.length === 0 ? (
        <p className="muted">Every image on this page is small. Untick "Hide small images" to see them.</p>
      ) : view === "grid" ? (
        <ul className="grid">
          {images.map((image) => (
            <li key={image.url}>
              <label className="tile" data-selected={selected.has(image.url)}>
                {preview(image, "thumb")}
                <span className="tile-name">
                  <input
                    type="checkbox"
                    checked={selected.has(image.url)}
                    onChange={() => props.onToggle(image.url)}
                  />
                  <span className="path clamp" title={name(image)}>
                    {name(image)}
                  </span>
                </span>
                <span className="muted num">
                  {formatDimensions(image.width, image.height)} · {formatBytes(image.byteLen)}
                </span>
              </label>
            </li>
          ))}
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
            {images.map((image) => (
              <tr key={image.url} data-selected={selected.has(image.url)}>
                <td>
                  <input
                    type="checkbox"
                    aria-label={`Select ${name(image)}`}
                    checked={selected.has(image.url)}
                    onChange={() => props.onToggle(image.url)}
                  />
                </td>
                <td>{preview(image, "thumb-sm")}</td>
                <td className="path">{name(image)}</td>
                <td className="num numeric">{formatDimensions(image.width, image.height)}</td>
                <td className="num numeric">{formatBytes(image.byteLen)}</td>
                <td>{image.extension.toUpperCase()}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

export default ImageBrowser;
