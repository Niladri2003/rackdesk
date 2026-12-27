// The sign-in page.
import { CircleAlert, Timer } from 'lucide-react'
import { useEffect, useState } from 'react'
import type { SubmitEvent } from 'react'
import { api, ApiFailure } from '../api/client'
import type { SessionInfo } from '../api/generated/SessionInfo'
import { errorText, t } from '../i18n'
import { lastUsername, rememberUsername } from '../lib/account'
import { CodeInput } from '../ui/CodeInput'
import { LogoTile } from '../ui/Logo'
import { PasswordInput } from '../ui/PasswordInput'
import { authTheme } from '../theme/tokens'

interface Props {
  /** Shown above the form, for example after the session ended. */
  notice?: string
  /** `password` is passed on, so the first-password page need not ask again. */
  onDone: (session: SessionInfo, password: string) => void
}

export function SignIn({ notice, onDone }: Props) {
  const [username, setUsername] = useState(lastUsername)
  const [password, setPassword] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  // Seconds left while the server refuses attempts from this address.
  const [locked, setLocked] = useState(0)
  // True after the server accepted the password and asked for the code of
  // the second step. The password stays in this component until then: the
  // server keeps no half-signed-in state, so both are sent together.
  const [needsCode, setNeedsCode] = useState(false)
  const [code, setCode] = useState('')
  const [recovery, setRecovery] = useState(false)

  useEffect(() => {
    if (locked <= 0) return
    const timer = setTimeout(() => setLocked((s) => s - 1), 1000)
    return () => clearTimeout(timer)
  }, [locked])

  const submit = async (e: SubmitEvent<HTMLFormElement>) => {
    e.preventDefault()
    if (locked > 0) return
    setBusy(true)
    setError(null)
    try {
      const session = await api.signIn(needsCode ? { username, password, code: code.trim() } : { username, password })
      rememberUsername(session.username)
      onDone(session, password)
    } catch (err) {
      const failure = err instanceof ApiFailure ? err.code : ''
      setCode('')
      if (failure === 'totp_required') {
        // The password was right. Ask for the code and keep the password.
        setNeedsCode(true)
        return
      }
      if (failure === 'rate_limited' && err instanceof ApiFailure && err.retryAfter !== null) {
        setLocked(err.retryAfter)
        // In the code step the password stays, so the person can try again
        // after the wait.
        if (!needsCode) setPassword('')
        return
      }
      setError(errorText(err))
      if (failure !== 'totp_invalid') back()
    } finally {
      setBusy(false)
    }
  }

  /** Back to the password step. The password is dropped. */
  function back() {
    setNeedsCode(false)
    setRecovery(false)
    setCode('')
    setPassword('')
  }

  const isLocked = locked > 0
  const message = isLocked ? t.errors.rateLimited(locked) : (error ?? notice)
  const isError = isLocked || error !== null

  return (
    <div className="auth" style={authTheme}>
      <form className="auth-card" onSubmit={submit}>
        <div className="auth-server">
          <LogoTile size={40} />
          <span className="auth-server-name">
            <b>{t.product}</b>
            <span className="mono muted">{t.signIn.serverAt(window.location.host)}</span>
          </span>
        </div>
        <h1>{needsCode ? t.signIn.codeTitle : t.signIn.title}</h1>
        {needsCode ? (
          <>
            <p className="muted">{recovery ? t.signIn.recoveryLead : t.signIn.codeLead}</p>
            <label className="field">
              <span>{recovery ? t.signIn.recoveryCode : t.signIn.code}</span>
              {recovery ? (
                <input
                  className="input mono"
                  name="code"
                  autoComplete="off"
                  autoCapitalize="none"
                  spellCheck={false}
                  autoFocus
                  required
                  maxLength={32}
                  disabled={isLocked}
                  aria-invalid={error !== null}
                  aria-describedby={message ? 'sign-in-message' : undefined}
                  value={code}
                  onChange={(e) => setCode(e.target.value)}
                />
              ) : (
                <CodeInput
                  name="code"
                  autoFocus
                  required
                  disabled={isLocked}
                  aria-invalid={error !== null}
                  aria-describedby={message ? 'sign-in-message' : undefined}
                  value={code}
                  onChange={setCode}
                />
              )}
            </label>
          </>
        ) : (
          <>
            <label className="field">
              <span>{t.signIn.username}</span>
              <input
                className="input"
                name="username"
                autoComplete="username"
                autoCapitalize="none"
                spellCheck={false}
                required
                value={username}
                onChange={(e) => setUsername(e.target.value)}
              />
            </label>
            <label className="field">
              <span>{t.signIn.password}</span>
              <PasswordInput
                name="password"
                autoComplete="current-password"
                autoFocus
                required
                disabled={isLocked}
                aria-invalid={error !== null}
                aria-describedby={message ? 'sign-in-message' : undefined}
                value={password}
                onChange={(e) => setPassword(e.target.value)}
              />
            </label>
          </>
        )}
        {message &&
          (isError ? (
            <div id="sign-in-message" className="alert" role="alert">
              {isLocked ? <Timer size={15} aria-hidden="true" /> : <CircleAlert size={15} aria-hidden="true" />}
              <span>{message}</span>
            </div>
          ) : (
            <p id="sign-in-message" className="muted" role="status">
              {message}
            </p>
          ))}
        <button type="submit" className="btn btn-primary btn-large" disabled={busy || isLocked}>
          {busy ? t.signIn.busy : needsCode ? t.signIn.codeSubmit : t.signIn.submit}
        </button>
        {needsCode && (
          <div className="auth-links">
            <button
              type="button"
              className="btn"
              onClick={() => {
                setRecovery(!recovery)
                setCode('')
                setError(null)
              }}
            >
              {recovery ? t.signIn.useApp : t.signIn.useRecovery}
            </button>
            <button
              type="button"
              className="btn"
              onClick={() => {
                back()
                setError(null)
              }}
            >
              {t.signIn.back}
            </button>
          </div>
        )}
      </form>
    </div>
  )
}
