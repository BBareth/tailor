import type { JobKind } from "../api";

const PATHS: Record<JobKind | "close", string> = {
  download: "M12 4v11m0 0-4-4m4 4 4-4M5 20h14",
  transcode: "M4 8h13m0 0-3-3m3 3-3 3M20 16H7m0 0 3-3m-3 3 3 3",
  compress: "M9 4v5H4m11-5v5h5M9 20v-5H4m11 5v-5h5",
  close: "M6 6l12 12M18 6 6 18",
};

export default function Icon({ name, size = 18 }: { name: keyof typeof PATHS; size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d={PATHS[name]} />
    </svg>
  );
}
