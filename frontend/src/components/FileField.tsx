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
  const { files, current } = uploads;
  return (
    <div className="field">
      <FilePicker multiple accept={accept} fileNames={files.map((f) => f.name)} onPick={uploads.pick} />
      {files.length > 0 && (
        <ul className="file-queue">
          {files.map((f, i) => (
            <li key={`${f.name}-${i}`}>
              <span className="file-queue-name">{f.name}</span>
              <span className="muted">{formatBytes(f.size)}</span>
              {current?.index === i ? (
                <span className="upload-bar" aria-label="Upload progress">
                  <span style={{ width: `${current.fraction * 100}%` }} />
                </span>
              ) : (
                !current && (
                  <button type="button" className="icon-btn" title="Remove" onClick={() => uploads.remove(i)}>
                    <Icon name="close" size={14} />
                  </button>
                )
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
