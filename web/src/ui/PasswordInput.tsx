// A password field with a button that shows or hides the typed text.
import { Eye, EyeOff } from 'lucide-react'
import { useState } from 'react'
import type { InputHTMLAttributes } from 'react'
import { t } from '../i18n'

type Props = Omit<InputHTMLAttributes<HTMLInputElement>, 'type' | 'className'>

export function PasswordInput(props: Props) {
  const [show, setShow] = useState(false)
  return (
    <span className="input-wrap">
      <input className="input" type={show ? 'text' : 'password'} {...props} />
      <button
        type="button"
        className="icon-btn"
        aria-label={show ? t.signIn.hidePassword : t.signIn.showPassword}
        aria-pressed={show}
        disabled={props.disabled}
        onClick={() => setShow((s) => !s)}
      >
        {show ? <EyeOff size={15} aria-hidden="true" /> : <Eye size={15} aria-hidden="true" />}
      </button>
    </span>
  )
}
