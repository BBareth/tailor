import { submitLabel, type Uploads } from "./useUploads";

/** The submit button, plus a way to stop the upload while one is running. */
export default function SubmitButtons({ uploads, verb }: { uploads: Uploads; verb: string }) {
  return (
    <div className="submit-row">
      {uploads.current && (
        <button type="button" className="btn" onClick={uploads.cancel}>
          Cancel upload
        </button>
      )}
      <button className="btn primary" type="submit" disabled={uploads.current !== null}>
        {submitLabel(uploads, verb)}
      </button>
    </div>
  );
}
