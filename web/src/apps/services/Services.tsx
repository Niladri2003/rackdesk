// The Services app: the systemd service units of the server, failed ones
// first. The list is read when the window opens and when the user asks for a
// refresh. Nothing reloads it by itself.
import { ChevronDown, ChevronRight, CircleAlert, RefreshCw, ScrollText, X } from 'lucide-react'
import { useCallback, useEffect, useRef, useState } from 'react'
import { api, ApiFailure } from '../../api/client'
import type { ServiceAction } from '../../api/generated/ServiceAction'
import type { ServiceDetails } from '../../api/generated/ServiceDetails'
import type { ServiceList } from '../../api/generated/ServiceList'
import type { ServiceUnit } from '../../api/generated/ServiceUnit'
import { errorText, t } from '../../i18n'
import { useShell } from '../../shell/context'
import { choose } from '../../shell/dialog'
import { notify } from '../../shell/notify'
import { formatSize } from '../files/paths'
import type { AppProps } from '../registry'

const s = t.services
const timeFormat = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' })

/** Loads a value from the server again each time `version` or `key` changes. */
function useLoaded<T>(load: () => Promise<T>, key: string, version: number) {
  const { sessionEnded } = useShell()
  const [loaded, setLoaded] = useState<{ key: string; value: T } | null>(null)
  const [error, setError] = useState<string | null>(null)
  const loadRef = useRef(load)
  useEffect(() => {
    loadRef.current = load
  })
  useEffect(() => {
    let live = true
    loadRef.current().then(
      (value) => {
        if (!live) return
        setLoaded({ key, value })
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
  }, [key, version, sessionEnded])
  // A value that was loaded for another key is not shown.
  return { value: loaded?.key === key ? loaded.value : null, error }
}

export function Services({ params, setParams }: AppProps) {
  const [filter, setFilter] = useState('')
  const [onlyFailed, setOnlyFailed] = useState(false)
  const [version, setVersion] = useState(0)
  const refresh = useCallback(() => setVersion((v) => v + 1), [])
  const { value: list, error } = useLoaded<ServiceList>(api.services.list, '', version)
  // Params are merged, so an empty text means that no unit is selected.
  const selected = params.unit ?? ''

  // A unit opened from the search can be far down the list.
  const selectedRow = useRef<HTMLTableRowElement | null>(null)
  const listed = list !== null
  useEffect(() => {
    if (listed) selectedRow.current?.scrollIntoView({ block: 'nearest' })
  }, [selected, listed])

  const needle = filter.trim().toLowerCase()
  const units = list?.units ?? []
  const shown = units.filter(
    (u) => (!onlyFailed || u.state === 'failed') && (!needle || `${u.name} ${u.description}`.toLowerCase().includes(needle)),
  )
  const failed = units.filter((u) => u.state === 'failed').length
  // Parts of systemd and of the base system are listed apart and folded, so
  // the services an admin manages are seen first. The group opens for a
  // filter, and for a selected unit that is in it.
  const mine = shown.filter((u) => !u.system)
  const system = shown.filter((u) => u.system)
  const systemOpen = params.system === '1' || needle !== '' || onlyFailed || system.some((u) => u.name === selected)
  const visible = mine.length + (systemOpen ? system.length : 0)

  const row = (u: ServiceUnit) => (
    // A click anywhere on the row selects it. The name is a button, so the
    // keyboard can do the same: its click reaches the row too.
    <tr
      className="svc-row"
      key={u.name}
      data-selected={u.name === selected}
      ref={u.name === selected ? selectedRow : undefined}
      onClick={() => {
        // The end of a text selection is not a click on the row.
        if (window.getSelection()?.toString()) return
        setParams({ unit: u.name === selected ? '' : u.name })
      }}
    >
      <th scope="row">
        <button type="button" className="svc-name mono" aria-pressed={u.name === selected}>
          {u.name}
        </button>
      </th>
      <td>
        <span className="svc-state" data-state={u.state}>
          {s.state[u.state]}
        </span>
        <span className="muted"> {u.sub}</span>
      </td>
      <td>{u.enabled || s.none}</td>
      <td className="svc-description" title={u.description}>
        {u.description}
      </td>
    </tr>
  )

  return (
    <div className="svc">
      <div className="svc-main">
        <div className="svc-bar">
          <input
            className="input"
            type="search"
            aria-label={s.filter}
            placeholder={s.filter}
            spellCheck={false}
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
          />
          <label className="svc-check">
            <input type="checkbox" checked={onlyFailed} onChange={(e) => setOnlyFailed(e.target.checked)} />
            {s.onlyFailed}
          </label>
          <button type="button" className="btn" onClick={refresh}>
            <RefreshCw size={14} aria-hidden="true" />
            {s.refresh}
          </button>
        </div>
        {list?.sample && <p className="svc-note">{s.sample}</p>}
        {error && (
          <div className="alert" role="alert">
            <CircleAlert size={15} aria-hidden="true" />
            <span>{error}</span>
          </div>
        )}
        {list === null ? (
          !error && (
            <p className="muted" role="status">
              {t.common.connecting}
            </p>
          )
        ) : shown.length === 0 ? (
          <p className="muted">{units.length ? s.noMatch : s.empty}</p>
        ) : (
          <div className="svc-scroll" tabIndex={0} role="region" aria-label={s.table}>
            <table className="svc-table">
              <thead>
                <tr>
                  <th scope="col">{s.colName}</th>
                  <th scope="col">{s.colState}</th>
                  <th scope="col">{s.colEnabled}</th>
                  <th scope="col">{s.colDescription}</th>
                </tr>
              </thead>
              {mine.length > 0 && (
                <tbody>
                  <tr className="svc-group">
                    <th colSpan={4} scope="colgroup">
                      {s.groupMine(mine.length)}
                    </th>
                  </tr>
                  {mine.map(row)}
                </tbody>
              )}
              {system.length > 0 && (
                <tbody>
                  <tr className="svc-group">
                    <th colSpan={4} scope="colgroup">
                      <button
                        type="button"
                        className="svc-group-toggle"
                        aria-expanded={systemOpen}
                        onClick={() => setParams({ system: systemOpen ? '' : '1' })}
                      >
                        {systemOpen ? <ChevronDown size={14} aria-hidden="true" /> : <ChevronRight size={14} aria-hidden="true" />}
                        {s.groupSystem(system.length)}
                      </button>
                    </th>
                  </tr>
                  {systemOpen && system.map(row)}
                </tbody>
              )}
            </table>
          </div>
        )}
        {list !== null && (
          <p className="muted small" role="status">
            {s.shown(visible, units.length, failed)}
          </p>
        )}
      </div>
      {selected && (
        <Details name={selected} version={version} canAct={list?.can_act === true} onChanged={refresh} onClose={() => setParams({ unit: '' })} />
      )}
    </div>
  )
}

interface DetailsProps {
  name: string
  version: number
  /** True if this server can change a service. */
  canAct: boolean
  /** Called after an action, so the list and the details are read again. */
  onChanged: () => void
  onClose: () => void
}

/** The actions that fit the current state of a unit. */
function actionsFor(d: ServiceDetails): ServiceAction[] {
  const runs = d.unit.state === 'active' || d.unit.state === 'activating' || d.unit.state === 'reloading'
  const actions: ServiceAction[] = runs ? ['restart', 'stop'] : ['start']
  if (d.unit.enabled === 'disabled') actions.push('enable')
  if (d.unit.enabled === 'enabled' || d.unit.enabled === 'enabled-runtime') actions.push('disable')
  return actions
}

function Details({ name, version, canAct, onChanged, onClose }: DetailsProps) {
  const { sessionEnded, openApp } = useShell()
  const [busy, setBusy] = useState(false)
  const act = async (action: ServiceAction) => {
    if (action === 'stop' || action === 'disable') {
      const yes = await choose(s.actions.confirmTitle[action], s.actions.confirmBody[action](name), [
        { label: t.common.cancel, value: false },
        { label: s.actions[action], value: true, kind: 'danger' },
      ])
      if (!yes) return
    }
    setBusy(true)
    try {
      await api.services.act(name, action)
      notify('success', s.actions.done[action](name))
    } catch (e) {
      if (e instanceof ApiFailure && e.code === 'unauthorized') {
        sessionEnded()
        return
      }
      notify('error', errorText(e))
    } finally {
      setBusy(false)
    }
    // Also after a failure: a start that failed changes the state.
    onChanged()
  }

  const { value: d, error } = useLoaded<ServiceDetails>(() => api.services.unit(name), name, version)
  const d_ = s.details
  const rows: [string, string][] = d
    ? [
        [d_.description, d.unit.description || s.none],
        [d_.state, `${s.state[d.unit.state]} (${d.unit.sub})`],
        [d_.enabled, d.unit.enabled || s.none],
        [d_.since, d.active_since === null ? s.none : timeFormat.format(new Date(d.active_since * 1000))],
        [d_.pid, d.main_pid === null ? s.none : String(d.main_pid)],
        [d_.memory, d.memory_bytes === null ? s.none : formatSize(d.memory_bytes)],
        [d_.restarts, d.restarts === null ? s.none : String(d.restarts)],
        [d_.result, d.result || s.none],
        [d_.unitFile, d.unit_file ?? s.none],
      ]
    : []
  return (
    <aside className="svc-details" aria-label={d_.label(name)}>
      <header>
        <h2 className="mono">{name}</h2>
        <button type="button" className="icon-btn" aria-label={d_.close} onClick={onClose}>
          <X size={15} aria-hidden="true" />
        </button>
      </header>
      {error ? (
        <div className="alert" role="alert">
          <CircleAlert size={15} aria-hidden="true" />
          <span>{error}</span>
        </div>
      ) : d === null ? (
        <p className="muted" role="status">
          {t.common.connecting}
        </p>
      ) : (
        <>
          <div className="svc-actions" role="group" aria-label={s.actions.label}>
            {actionsFor(d).map((action) => (
              <button
                key={action}
                type="button"
                className={action === 'stop' ? 'btn btn-danger' : 'btn'}
                disabled={!canAct || busy}
                onClick={() => void act(action)}
              >
                {s.actions[action]}
              </button>
            ))}
          </div>
          {!canAct && <p className="muted small">{s.actions.noRoot}</p>}
          <button type="button" className="btn svc-logs" onClick={() => openApp('logs', { source: name })}>
            <ScrollText size={14} aria-hidden="true" />
            {s.actions.logs}
          </button>
          <dl>
            {rows.map(([label, value]) => (
              <div key={label}>
                <dt>{label}</dt>
                <dd>{value}</dd>
              </div>
            ))}
          </dl>
        </>
      )}
    </aside>
  )
}
