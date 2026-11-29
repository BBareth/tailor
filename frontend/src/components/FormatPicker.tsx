import Chips, { upper } from "./Chips";

interface Props {
  video: string[];
  audio: string[];
  value: string;
  onChange: (value: string) => void;
}

export default function FormatPicker({ video, audio, value, onChange }: Props) {
  return (
    <div className="format-picker">
      <div className="format-group">
        <span className="group-label">Video</span>
        <Chips label="Video formats" options={upper(video)} value={value} onChange={onChange} />
      </div>
      <div className="format-group">
        <span className="group-label">Audio</span>
        <Chips label="Audio formats" options={upper(audio)} value={value} onChange={onChange} />
      </div>
    </div>
  );
}
