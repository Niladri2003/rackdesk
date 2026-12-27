// The Logs app. It opens on an overview of problems, not on a stream. The
// sidebar lists the sources. A source shows its own lines, and the whole
// journal is the last entry.
import { useCallback, useMemo, useState } from 'react'
import type { KeyboardEvent } from 'react'
import { api } from '../../api/client'
import type { LogSummary } from '../../api/generated/LogSummary'
import type { ServiceList } from '../../api/generated/ServiceList'
import { t } from '../../i18n'
import { useShell } from '../../shell/context'
import type { AppProps } from '../registry'
import { Overview } from './Overview'
import { Source } from './Source'
import { ALL, LEVELS, oneOf, RANGES, sourceShort, SYSTEM_ENTRIES, validSource } from './sources'
import { useRead } from './useRead'

const l = t.logs

interface Entry {
  source: string
  label: string
}

export function Logs({ params, setParams }: AppProps) {
  const shell = useShell()
  // The params come from the saved layout or from another app. Each one is
  // checked before it is used. An empty source is the overview.
  const source = validSource(params.source) ? params.source : ''
  const level = oneOf(params.level, LEVELS, 'warning')
  const range = oneOf(params.range, RANGES, '86400')
  const [version, setVersion] = useState(0)
  const refresh = useCallback(() => setVersion((v) => v + 1), [])

  // Both are read when the window opens, on Refresh and on a change of the
  // time range. Nothing repeats them.
  const summary = useRead<LogSummary>((signal) => api.logs.summary(Number(range), signal), range, version)
  const services = useRead<ServiceList>((signal) => api.services.list(signal), '', 0)

  const { mine, system } = useMemo(() => {
    const units = services.value?.units ?? []
    const names = new Set(units.map((u) => u.name))
    const system: Entry[] = []
    for (const entry of SYSTEM_ENTRIES) {
      const unit = entry.units.find((u) => entry.always || names.has(u))
      if (unit) system.push({ source: unit, label: entry.label })
    }
    const fixed = new Set(system.map((e) => e.source))
    const mine: Entry[] = units.filter((u) => !u.system && !fixed.has(u.name)).map((u) => ({ source: u.name, label: sourceShort(u.name) }))
    // A source that was opened from the table or from another app, and
    // that has no entry of its own.
    if (source && source !== ALL && !fixed.has(source) && !mine.some((e) => e.source === source)) {
      system.push({ source, label: sourceShort(source) })
    }
    return { mine, system }
  }, [services.value, source])

  const counts = new Map((summary.value?.sources ?? []).map((s) => [s.source, s]))
  const quiet = [...mine, ...system].filter((e) => !counts.has(e.source)).length
  const open = (next: string) => setParams({ source: next })

  const onKeys = (e: KeyboardEvent<HTMLElement>) => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return
    const buttons = [...e.currentTarget.querySelectorAll('button')]
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement)
    const next = buttons[at + (e.key === 'ArrowDown' ? 1 : -1)]
    if (at >= 0 && next) {
      e.preventDefault()
      next.focus()
    }
  }
  const entry = ({ source: name, label }: Entry) => {
    const count = counts.get(name)
    return (
      <button key={name} type="button" className="logs-nav" aria-current={name === source ? 'page' : undefined} onClick={() => open(name)}>
        <span className="logs-nav-name">{label}</span>
        {count &&
          (count.errors > 0 ? <span className="logs-nav-count" data-tone="error">{l.nErrors(count.errors)}</span> : <span className="logs-nav-count">{l.nWarnings(count.warnings)}</span>)}
      </button>
    )
  }

  return (
    <div className="logs">
      <nav className="logs-side" aria-label={l.sources} onKeyDown={onKeys}>
        <button type="button" className="logs-nav" aria-current={source === '' ? 'page' : undefined} onClick={() => open('')}>
          <span className="logs-nav-name">{l.overview.name}</span>
        </button>
        {mine.length > 0 && <div className="logs-group">{l.groupMine}</div>}
        {mine.map(entry)}
        <div className="logs-group">{l.groupSystem}</div>
        {system.map(entry)}
        <div className="logs-side-end">
          <button type="button" className="logs-nav muted" aria-current={source === ALL ? 'page' : undefined} onClick={() => open(ALL)}>
            <span className="logs-nav-name">{l.source.all}</span>
          </button>
        </div>
      </nav>
      {source === '' ? (
        <Overview summary={summary} range={range} quiet={quiet} onRange={(next) => setParams({ range: next })} onRefresh={refresh} onOpen={open} />
      ) : (
        <Source
          // A new source starts with its own search, selection and follow.
          key={source}
          source={source}
          level={level}
          range={range}
          unit={services.value?.units.find((u) => u.name === source)}
          onLevel={(next) => setParams({ level: next })}
          onRange={(next) => setParams({ range: next })}
          onOpenService={(name) => shell.openApp('services', { unit: name })}
        />
      )}
    </div>
  )
}
