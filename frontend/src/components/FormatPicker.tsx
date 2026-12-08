import { useId } from "react";
import Chips, { upper } from "./Chips";

interface Props {
  legend: string;
  video: string[];
  audio: string[];
  value: string;
  onChange: (value: string) => void;
}

/** One choice of format, laid out as a Video row and an Audio row. */
export default function FormatPicker({ legend, video, audio, value, onChange }: Props) {
  const id = useId();
  const rows: [string, string[]][] = [
    ["Video", video],
    ["Audio", audio],
  ];
  return (
    <fieldset className="field">
      <legend className="label">{legend}</legend>
      <div className="format-picker">
        {rows.map(([label, values]) => (
          <div className="format-group" key={label}>
            <span className="group-label" id={`${id}-${label}`}>
              {label}
            </span>
            <Chips
              name={`${id}-format`}
              aria-labelledby={`${id}-${label}`}
              options={upper(values)}
              value={value}
              onChange={onChange}
            />
          </div>
        ))}
      </div>
    </fieldset>
  );
}
