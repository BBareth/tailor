import type { FormMessage as Message } from "./useUploads";

/**
 * A form's error or note. The region stays mounted, empty, so screen readers
 * announce a message when it appears instead of missing an inserted node.
 */
export default function FormMessage({ message, id }: { message: Message | null; id?: string }) {
  return (
    <div className="form-message" id={id} aria-live="polite">
      {message && <p className={message.tone === "error" ? "form-error" : "form-note"}>{message.text}</p>}
    </div>
  );
}
