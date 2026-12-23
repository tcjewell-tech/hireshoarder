interface Props<T extends string> {
  label: string;
  options: Record<T, string>;
  value: T;
  disabled?: boolean;
  onChange: (value: T) => void;
}

/** A switch between two or more choices, all visible. Used for source, view and format. */
export default function Segmented<T extends string>({ label, options, value, disabled, onChange }: Props<T>) {
  return (
    <div className="segmented" role="group" aria-label={label}>
      {(Object.keys(options) as T[]).map((option) => (
        <button
          key={option}
          type="button"
          className="btn btn-ghost"
          aria-pressed={value === option}
          disabled={disabled}
          onClick={() => onChange(option)}
        >
          {options[option]}
        </button>
      ))}
    </div>
  );
}
