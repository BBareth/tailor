import { formatBytes } from "../format";
import FilePicker from "./FilePicker";
import Icon from "./Icon";
import type { Uploads } from "./useUploads";

interface Props {
  uploads: Uploads;
  accept: string;
}

/** The drop zone plus the list of files about to be sent. */
export default function FileField({ uploads, accept }: Props) {
  const { items, current } = uploads;
  return (
    <div className="field">
      <FilePicker accept={accept} count={items.length} onPick={uploads.add} />
      {items.length > 0 && (
        <ul className="file-queue" aria-label="Files to upload">
          {items.map(({ key, file, error }) => {
            const uploading = current?.key === key;
            const note = error ?? uploads.hold(file);
            return (
              <li key={key} className={error ? "failed" : note ? "held" : undefined}>
                <div className="file-queue-main">
                  <span className="file-queue-name">{file.name}</span>
                  {note && <span className="file-queue-note">{error ? `Failed: ${error}` : note}</span>}
                </div>
                <span className="muted file-queue-size">{formatBytes(file.size)}</span>
                {uploading ? (
                  <span
                    className="upload-bar"
                    role="progressbar"
                    aria-label={`Uploading ${file.name}`}
                    aria-valuemin={0}
                    aria-valuemax={100}
                    aria-valuenow={Math.round(current.fraction * 100)}
                  >
                    <span style={{ width: `${current.fraction * 100}%` }} />
                  </span>
                ) : (
                  !current && (
                    <span className="file-queue-actions">
                      {error && (
                        <button type="button" className="btn small" onClick={() => uploads.run([key])}>
                          Retry
                        </button>
                      )}
                      <button
                        type="button"
                        className="icon-btn"
                        aria-label={`Remove ${file.name}`}
                        title="Remove"
                        onClick={() => uploads.remove(key)}
                      >
                        <Icon name="close" size={14} />
                      </button>
                    </span>
                  )
                )}
              </li>
            );
          })}
        </ul>
      )}
      {items.length > 1 && !current && (
        <button type="button" className="link-btn" onClick={uploads.clear}>
          Clear the list
        </button>
      )}
    </div>
  );
}
