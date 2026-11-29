interface Option {
  value: string;
  label: string;
}

interface Props {
  label: string;
  options: Option[];
  value: string;
  onChange: (value: string) => void;
}

/** A row of mutually exclusive choices, for the short lists a select hides. */
export default function Chips({ label, options, value, onChange }: Props) {
  return (
    <div className="chips" role="radiogroup" aria-label={label}>
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={o.value === value}
          className={o.value === value ? "chip on" : "chip"}
          onClick={() => onChange(o.value)}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

export const upper = (values: string[]): Option[] => values.map((v) => ({ value: v, label: v.toUpperCase() }));
