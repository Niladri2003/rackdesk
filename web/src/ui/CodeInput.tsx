// The field for a 6-digit code, drawn as 6 boxes.
//
// It is 1 real input over the boxes, not 6 inputs. So a paste, the code
// that a phone offers from a message, a password manager and a screen
// reader all work as with a plain field. The boxes only show the digits.
import type { InputHTMLAttributes } from 'react'

const DIGITS = 6

type Props = Omit<InputHTMLAttributes<HTMLInputElement>, 'type' | 'className' | 'value' | 'onChange' | 'maxLength'> & {
  value: string
  /** Gets digits only, at most 6. */
  onChange: (value: string) => void
}

export function CodeInput({ value, onChange, ...rest }: Props) {
  return (
    <span className="code-boxes" data-invalid={rest['aria-invalid'] === true || rest['aria-invalid'] === 'true'}>
      <input
        type="text"
        inputMode="numeric"
        autoComplete="one-time-code"
        autoCapitalize="none"
        spellCheck={false}
        pattern="[0-9]{6}"
        maxLength={DIGITS}
        {...rest}
        value={value}
        // Text that is not a digit is dropped, so a pasted "123 456" fits.
        onChange={(e) => onChange(e.target.value.replace(/\D/g, '').slice(0, DIGITS))}
      />
      {Array.from({ length: DIGITS }, (_, i) => (
        // The box that gets the next digit is marked while the field has the focus.
        <span key={i} aria-hidden="true" data-next={i === Math.min(value.length, DIGITS - 1)}>
          {value[i] ?? ''}
        </span>
      ))}
    </span>
  )
}
