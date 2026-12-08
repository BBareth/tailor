interface Option {
  value: string;
  label: string;
}

interface Props {
  /** The radio group's name; every row of one choice shares it. */
  name: string;
  options: Option[];
  value: string;
  onChange: (value: string) => void;
  "aria-label"?: string;
  "aria-labelledby"?: string;
}

/**
 * A row of mutually exclusive choices, for the short lists a select hides.
 * They are native radios styled as chips, so the group is one Tab stop and
 * the arrow keys move the choice, across every row that shares the name.
 */
export default function Chips({ name, options, value, onChange, ...aria }: Props) {
  return (
    <div className="chips" role="group" {...aria}>
      {options.map((o) => (
        <label key={o.value} className={o.value === value ? "chip on" : "chip"}>
          <input
            type="radio"
            name={name}
            value={o.value}
            checked={o.value === value}
            onChange={() => onChange(o.value)}
          />
          {o.label}
        </label>
      ))}
    </div>
  );
}

export const upper = (values: string[]): Option[] => values.map((v) => ({ value: v, label: v.toUpperCase() }));
