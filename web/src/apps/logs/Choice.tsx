// A group of buttons of which 1 is chosen, for the level and the time range.

interface Props<T extends string> {
  label: string
  values: readonly T[]
  names: Record<T, string>
  value: T
  onChange: (value: T) => void
}

export function Choice<T extends string>({ label, values, names, value, onChange }: Props<T>) {
  return (
    <div className="logs-choice" role="group" aria-label={label}>
      {values.map((v) => (
        <button key={v} type="button" aria-pressed={v === value} onClick={() => onChange(v)}>
          {names[v]}
        </button>
      ))}
    </div>
  )
}
