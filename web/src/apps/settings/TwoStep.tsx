// The two-step sign-in block of Settings > Account, and its 2 dialogs.
//
// Turning it on has 4 screens: the password, the secret (as a QR code and
// as text), the first code, and the recovery codes. The server saves
// nothing before the first code is right.
import { Check, CircleAlert, Copy, Download, ShieldCheck, ShieldOff } from 'lucide-react'
import { useEffect, useState } from 'react'
import type { SubmitEvent } from 'react'
import { api, ApiFailure } from '../../api/client'
import type { TotpSetup } from '../../api/generated/TotpSetup'
import type { TotpStatus } from '../../api/generated/TotpStatus'
import { errorText, t } from '../../i18n'
import { useShell } from '../../shell/context'
import { lockQuestion, showPanel } from '../../shell/dialog'
import { notify } from '../../shell/notify'
import { CodeInput } from '../../ui/CodeInput'
import { PasswordInput } from '../../ui/PasswordInput'

const s = t.settings.twoStep
/** At or below this many recovery codes, the block says how to get new ones. */
const FEW_CODES = 3

function Problem({ text }: { text: string | null }) {
  if (!text) return null
  return (
    <div className="alert" role="alert">
      <CircleAlert size={15} aria-hidden="true" />
      <span>{text}</span>
    </div>
  )
}

async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text)
    notify('success', s.copied)
  } catch {
    notify('error', s.copyFailed)
  }
}

/** The secret as a QR code. The library is loaded when this is first drawn. */
function QrCode({ text }: { text: string }) {
  const [shape, setShape] = useState<{ size: number; path: string } | null>(null)
  const [failed, setFailed] = useState(false)

  useEffect(() => {
    let live = true
    import('qrcode-generator').then(
      (lib) => {
        if (!live) return
        const qr = lib.default(0, 'M')
        qr.addData(text)
        qr.make()
        const size = qr.getModuleCount()
        let path = ''
        for (let row = 0; row < size; row++) {
          for (let col = 0; col < size; col++) {
            if (qr.isDark(row, col)) path += `M${col} ${row}h1v1h-1z`
          }
        }
        setShape({ size, path })
      },
      () => live && setFailed(true),
    )
    return () => {
      live = false
    }
  }, [text])

  if (failed) return <p className="muted">{s.qrFailed}</p>
  if (!shape) return <div className="qr skeleton" aria-hidden="true" />
  // 4 empty modules on each side, as the QR code standard asks.
  const edge = shape.size + 8
  return (
    <svg className="qr" role="img" aria-label={s.qrLabel} viewBox={`-4 -4 ${edge} ${edge}`} shapeRendering="crispEdges">
      <path d={shape.path} />
    </svg>
  )
}

/** The clock of the server, so a wrong clock is visible. It runs only while
 * the dialog shows it. */
function ServerClock({ serverTime }: { serverTime: number }) {
  // How far the clock of the server is from the clock of this browser.
  const [offset] = useState(() => serverTime * 1000 - Date.now())
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(timer)
  }, [])
  return <>{s.codeHint(new Date(now + offset).toLocaleTimeString())}</>
}

function SetupPanel({ close, done, sessionEnded }: { close: () => void; done: () => void; sessionEnded: () => void }) {
  const shell = useShell()
  const [password, setPassword] = useState('')
  const [setup, setSetup] = useState<TotpSetup | null>(null)
  const [code, setCode] = useState('')
  const [codes, setCodes] = useState<string[] | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const run = async (work: () => Promise<void>) => {
    setBusy(true)
    setError(null)
    try {
      await work()
    } catch (err) {
      if (err instanceof ApiFailure && err.code === 'unauthorized') {
        close()
        sessionEnded()
      } else setError(errorText(err))
    } finally {
      setBusy(false)
    }
  }

  const start = (e: SubmitEvent<HTMLFormElement>) => {
    e.preventDefault()
    void run(async () => {
      const value = await api.totp.setup(password)
      setPassword('')
      setSetup(value)
    })
  }

  const enable = (e: SubmitEvent<HTMLFormElement>) => {
    e.preventDefault()
    void run(async () => {
      try {
        const value = await api.totp.enable(code.trim())
        // The codes can't be shown again, so Escape must not close this.
        lockQuestion(true)
        setCodes(value.recovery_codes)
        done()
      } catch (err) {
        setCode('')
        throw err
      }
    })
  }

  if (codes) {
    const host = window.location.hostname
    const download = () => {
      const text = `${s.downloadHead(shell.session.username, host)}\n\n${codes.join('\n')}\n`
      const url = URL.createObjectURL(new Blob([text], { type: 'text/plain' }))
      const link = document.createElement('a')
      link.href = url
      link.download = s.downloadName(host)
      link.click()
      URL.revokeObjectURL(url)
    }
    return (
      <div className="two-step-panel">
        <p className="muted">{s.codesLead}</p>
        <ul className="recovery-codes mono" aria-label={s.codesLabel}>
          {codes.map((c) => (
            <li key={c}>{c}</li>
          ))}
        </ul>
        <div className="dialog-actions">
          <button type="button" className="btn" onClick={() => void copyText(codes.join('\n'))}>
            <Copy size={15} aria-hidden="true" />
            {s.copy}
          </button>
          <button type="button" className="btn" onClick={download}>
            <Download size={15} aria-hidden="true" />
            {s.download}
          </button>
          <button type="button" className="btn btn-primary" onClick={close}>
            <Check size={15} aria-hidden="true" />
            {s.saved}
          </button>
        </div>
      </div>
    )
  }

  if (setup) {
    return (
      <form className="two-step-panel" onSubmit={enable}>
        <p className="muted">{s.scanLead}</p>
        <QrCode text={setup.uri} />
        <div className="two-step-secret">
          <span className="muted">{s.secret}</span>
          <code className="mono">{setup.secret.replace(/(.{4})/g, '$1 ').trim()}</code>
          <button type="button" className="btn" onClick={() => void copyText(setup.secret)}>
            <Copy size={15} aria-hidden="true" />
            {s.copy}
          </button>
        </div>
        <label className="field">
          <span>{s.code}</span>
          <CodeInput name="code" required autoFocus aria-describedby="two-step-code-hint" value={code} onChange={setCode} />
        </label>
        <p id="two-step-code-hint" className="muted small">
          <ServerClock serverTime={setup.server_time} />
        </p>
        <Problem text={error} />
        <div className="dialog-actions">
          <button type="button" className="btn" onClick={close}>
            {t.common.cancel}
          </button>
          <button type="submit" className="btn btn-primary" disabled={busy}>
            {busy ? s.working : s.enable}
          </button>
        </div>
      </form>
    )
  }

  return (
    <form className="two-step-panel" onSubmit={start}>
      <p className="muted">{s.passwordLead}</p>
      <label className="field">
        <span>{s.password}</span>
        <PasswordInput name="two-step-password" autoComplete="current-password" autoFocus required value={password} onChange={(e) => setPassword(e.target.value)} />
      </label>
      <Problem text={error} />
      <div className="dialog-actions">
        <button type="button" className="btn" onClick={close}>
          {t.common.cancel}
        </button>
        <button type="submit" className="btn btn-primary" disabled={busy}>
          {busy ? s.working : s.next}
        </button>
      </div>
    </form>
  )
}

function TurnOffPanel({ close, done, sessionEnded }: { close: () => void; done: () => void; sessionEnded: () => void }) {
  const [password, setPassword] = useState('')
  const [code, setCode] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const submit = async (e: SubmitEvent<HTMLFormElement>) => {
    e.preventDefault()
    setBusy(true)
    setError(null)
    try {
      await api.totp.disable(password, code.trim())
      notify('success', s.turnedOff)
      done()
      close()
    } catch (err) {
      setCode('')
      if (err instanceof ApiFailure && err.code === 'unauthorized') {
        close()
        sessionEnded()
      } else setError(errorText(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <form className="two-step-panel" onSubmit={submit}>
      <p className="muted">{s.offLeadDialog}</p>
      <label className="field">
        <span>{s.password}</span>
        <PasswordInput name="two-step-password" autoComplete="current-password" autoFocus required value={password} onChange={(e) => setPassword(e.target.value)} />
      </label>
      <label className="field">
        <span>{s.offCode}</span>
        <input className="input mono" name="code" autoComplete="off" autoCapitalize="none" spellCheck={false} required maxLength={32} value={code} onChange={(e) => setCode(e.target.value)} />
      </label>
      <Problem text={error} />
      <div className="dialog-actions">
        <button type="button" className="btn" onClick={close}>
          {t.common.cancel}
        </button>
        <button type="submit" className="btn btn-danger" disabled={busy}>
          {busy ? s.working : s.disable}
        </button>
      </div>
    </form>
  )
}

/** The block in Settings > Account. */
export function TwoStep() {
  const { sessionEnded } = useShell()
  const [status, setStatus] = useState<TotpStatus | null>(null)
  const [error, setError] = useState<string | null>(null)
  // Raised after a change, so the state is read again.
  const [version, setVersion] = useState(0)

  // Read when this section opens and after a change. Nothing polls.
  useEffect(() => {
    let live = true
    api.totp.status().then(
      (value) => {
        if (!live) return
        setStatus(value)
        setError(null)
      },
      (e: unknown) => {
        if (!live) return
        if (e instanceof ApiFailure && e.code === 'unauthorized') sessionEnded()
        else setError(errorText(e))
      },
    )
    return () => {
      live = false
    }
  }, [sessionEnded, version])

  const done = () => setVersion((v) => v + 1)
  const on = status?.enabled === true
  const Icon = on ? ShieldCheck : ShieldOff

  return (
    <div className="settings-row settings-two-step" data-on={on}>
      <Icon size={18} aria-hidden="true" />
      <span>
        <b>{s.title}</b>
        <span className="muted" role="status">
          {error ?? (status ? (on ? s.onLead(status.recovery_codes_left) : s.offLead) : s.loading)}
        </span>
        {on && status.recovery_codes_left <= FEW_CODES && <span className="muted">{s.fewCodes}</span>}
      </span>
      {status &&
        (on ? (
          <button type="button" className="btn" onClick={() => showPanel(s.offTitle, (close) => <TurnOffPanel close={close} done={done} sessionEnded={sessionEnded} />)}>
            {s.turnOff}
          </button>
        ) : (
          <button type="button" className="btn btn-primary" onClick={() => showPanel(s.setupTitle, (close) => <SetupPanel close={close} done={done} sessionEnded={sessionEnded} />)}>
            {s.turnOn}
          </button>
        ))}
    </div>
  )
}
