// Screen 2 of the Logs app: the lines of 1 source, newest at the bottom.
// Lines that say the same thing are 1 row with a count. The lines come over
// a WebSocket that is open only while this screen shows the source.
import { useVirtualizer } from '@tanstack/react-virtual'
import { ArrowDown, CircleAlert, Copy, X } from 'lucide-react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { ApiFailure } from '../../api/client'
import type { ServiceUnit } from '../../api/generated/ServiceUnit'
import { errorText, t } from '../../i18n'
import { notify } from '../../shell/notify'
import { Choice } from './Choice'
import { fold } from './fold'
import type { Group } from './fold'
import { ALL, clock, isService, LEVELS, levelKind, RANGES, sourceLabel, sourceShort, span } from './sources'
import type { Level, Range } from './sources'
import { useLogStream } from './useLogStream'

const l = t.logs
/** The server sends at most this many lines first. */
const FIRST_LINES = 1000

interface Props {
  source: string
  level: Level
  range: Range
  /** The unit of this source, if it is a service that the server lists. */
  unit: ServiceUnit | undefined
  onLevel: (level: Level) => void
  onRange: (range: Range) => void
  onOpenService: (name: string) => void
}

type Row = { kind: 'group'; group: Group } | { kind: 'line'; group: Group; index: number }

export function Source({ source, level, range, unit, onLevel, onRange, onOpenService }: Props) {
  // Follow is not kept: it is off after a reload and for a new source.
  const [follow, setFollow] = useState(false)
  const [find, setFind] = useState('')
  const [version, setVersion] = useState(0)
  const [open, setOpen] = useState<ReadonlySet<string>>(new Set())
  const [selectedKey, setSelectedKey] = useState('')

  const query = new URLSearchParams({ level, lines: String(FIRST_LINES), follow: String(follow), since_secs: range })
  if (source !== ALL) query.set('unit', source)
  const stream = useLogStream(query.toString(), version)

  const needle = find.trim().toLowerCase()
  const { groups, shown } = useMemo(() => {
    const lines = needle ? stream.lines.filter((line) => `${line.source} ${line.message}`.toLowerCase().includes(needle)) : stream.lines
    return { groups: fold(lines), shown: lines.length }
  }, [stream.lines, needle])
  const rows = useMemo(() => {
    const list: Row[] = []
    for (const group of groups) {
      list.push({ kind: 'group', group })
      if (open.has(group.key)) group.lines.forEach((_, index) => list.push({ kind: 'line', group, index }))
    }
    return list
  }, [groups, open])
  const selected = groups.find((g) => g.key === selectedKey)

  const scroller = useRef<HTMLDivElement | null>(null)
  const list = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scroller.current,
    // A message wraps, so each row is measured after it is drawn.
    estimateSize: () => 36,
    overscan: 12,
    getItemKey: (i) => (rows[i].kind === 'group' ? rows[i].group.key : `${rows[i].group.key}\n${(rows[i] as { index: number }).index}`),
  })
  // `away` is the number of lines at the time the user scrolled up. While it
  // is set, new lines do not move the list.
  const [away, setAway] = useState<number | null>(null)
  const lineCount = useRef(0)
  useEffect(() => {
    lineCount.current = stream.lines.length
  })
  const onScroll = useCallback(() => {
    const el = scroller.current
    if (!el) return
    const atEnd = el.scrollHeight - el.scrollTop - el.clientHeight < 40
    setAway((was) => (atEnd ? null : (was ?? lineCount.current)))
  }, [])
  const toEnd = useCallback(() => {
    if (rows.length === 0) return
    list.scrollToIndex(rows.length - 1, { align: 'end' })
    // The heights of the last rows are known only after they are drawn.
    requestAnimationFrame(() => {
      const el = scroller.current
      if (el) el.scrollTop = el.scrollHeight
    })
  }, [list, rows.length])
  const lastTime = stream.lines.at(-1)?.time_ms
  useEffect(() => {
    if (away === null) toEnd()
    // A new line, or a row that opened, moves the end.
  }, [away, toEnd, lastTime, stream.lines.length])
  const hasNew = follow && away !== null && stream.lines.length > away

  const toggle = (key: string) =>
    setOpen((was) => {
      const next = new Set(was)
      if (!next.delete(key)) next.add(key)
      return next
    })
  const copy = (text: string) => {
    navigator.clipboard.writeText(text).then(
      () => notify('success', l.copied),
      () => notify('error', l.copyFailed),
    )
  }

  const name = sourceShort(source)
  const stopped = follow && (stream.status === 'closed' || stream.status === 'ended')
  const noRoot = stream.code === 'no_root_program'

  return (
    <>
      <main
        className="logs-main logs-stream"
        onKeyDown={(e) => {
          if (e.key === 'Escape' && selected) setSelectedKey('')
        }}
      >
        <div className="logs-top">
          <h1>{sourceLabel(source)}</h1>
          {unit && (
            <span className="svc-state muted" data-state={unit.state}>
              {t.services.state[unit.state].toLowerCase()}
            </span>
          )}
          {isService(source) && (
            <button type="button" className="logs-link logs-to-services" onClick={() => onOpenService(source)}>
              {l.stream.openInServices}
            </button>
          )}
        </div>

        <div className="logs-filters">
          <Choice label={l.levelLabel} values={LEVELS} names={l.level} value={level} onChange={onLevel} />
          <Choice label={l.rangeLabel} values={RANGES} names={l.range} value={range} onChange={onRange} />
          <input
            className="input logs-find"
            type="search"
            aria-label={l.stream.find}
            placeholder={l.stream.find}
            spellCheck={false}
            value={find}
            onChange={(e) => setFind(e.target.value)}
          />
          <button type="button" className="btn logs-follow" aria-pressed={follow} onClick={() => setFollow((on) => !on)}>
            {follow && <span className="logs-live" aria-hidden="true" />}
            {follow ? l.stream.following : l.stream.follow}
          </button>
        </div>

        {stream.status === 'error' ? (
          noRoot ? (
            <p className="logs-note">{l.noRoot}</p>
          ) : (
            <div className="alert" role="alert">
              <CircleAlert size={15} aria-hidden="true" />
              <span>{stream.code === 'logs_refused' ? l.stream.refused : errorText(new ApiFailure(0, { code: stream.code, message: '' }))}</span>
              <button type="button" className="btn" onClick={() => setVersion((v) => v + 1)}>
                {l.tryAgain}
              </button>
            </div>
          )
        ) : rows.length === 0 ? (
          <p className="muted logs-empty" role="status">
            {stream.status === 'connecting' ? (
              l.stream.loading(name)
            ) : stream.lines.length > 0 ? (
              l.stream.noMatch
            ) : (
              <>
                {l.stream.empty[level](name, l.rangeLong[range])}{' '}
                {level !== 'info' && (
                  <button type="button" className="logs-link" onClick={() => onLevel('info')}>
                    {l.stream.allLevels}
                  </button>
                )}
              </>
            )}
          </p>
        ) : (
          <>
            {stream.lines.length >= FIRST_LINES && <p className="logs-note">{l.stream.limit(FIRST_LINES)}</p>}
            <div className="logs-table" role="table" aria-label={l.stream.table(name)} aria-rowcount={rows.length + 1}>
              <div role="rowgroup">
                <div className="logs-head" role="row">
                  <span role="columnheader">{l.stream.colTime}</span>
                  <span role="columnheader">{l.stream.colLevel}</span>
                  <span role="columnheader">{l.stream.colMessage}</span>
                </div>
              </div>
              <div className="logs-scroll" role="rowgroup" ref={scroller} onScroll={onScroll}>
                <div role="presentation" style={{ height: list.getTotalSize(), position: 'relative' }}>
                  {list.getVirtualItems().map((item) => {
                    const row = rows[item.index]
                    const line = row.kind === 'group' ? row.group.lines[0] : row.group.lines[row.index]
                    const kind = levelKind(line.level)
                    const times = row.group.lines.length
                    const isOpen = open.has(row.group.key)
                    return (
                      <div
                        key={item.key}
                        ref={list.measureElement}
                        data-index={item.index}
                        className="logs-row"
                        role="row"
                        aria-rowindex={item.index + 2}
                        aria-current={row.group.key === selectedKey ? 'true' : undefined}
                        data-row={row.kind}
                        tabIndex={0}
                        style={{ transform: `translateY(${item.start}px)` }}
                        onClick={() => setSelectedKey(row.group.key)}
                        onKeyDown={(e) => {
                          if (e.key === 'Enter' && e.target === e.currentTarget) setSelectedKey(row.group.key)
                        }}
                      >
                        <span className="logs-time" role="cell">
                          {clock(line.time_ms, true)}
                        </span>
                        <span className="logs-level" role="cell" data-level={kind}>
                          {l.levelWord[kind]}
                        </span>
                        <span className="logs-cell" role="cell">
                          {source === ALL && row.kind === 'group' && <span className="logs-of muted">{sourceLabel(line.source)}</span>}
                          {/* A message is untrusted text. It is drawn as a text node, never as HTML. */}
                          <span className="logs-message">{line.message}</span>
                          {row.kind === 'group' && times > 1 && (
                            <button
                              type="button"
                              className="logs-fold"
                              aria-expanded={isOpen}
                              onClick={(e) => {
                                e.stopPropagation()
                                toggle(row.group.key)
                              }}
                            >
                              {l.seen(times, span(line.time_ms, row.group.lines[times - 1].time_ms, true))} - {isOpen ? l.stream.hideEach : l.stream.showEach}
                            </button>
                          )}
                        </span>
                      </div>
                    )
                  })}
                </div>
              </div>
              {hasNew && (
                <button
                  type="button"
                  className="btn logs-new"
                  onClick={() => {
                    setAway(null)
                    toEnd()
                  }}
                >
                  <ArrowDown size={14} aria-hidden="true" />
                  {l.stream.newLines}
                </button>
              )}
            </div>
          </>
        )}

        <div className="logs-foot muted small">
          {rows.length > 0 && <span role="status">{l.stream.count(shown, groups.length)}</span>}
          {rows.length > 0 && level !== 'info' && (
            <span>
              {l.stream.lowerHidden}{' '}
              <button type="button" className="logs-link" onClick={() => onLevel('info')}>
                {l.stream.allLevels}
              </button>
            </span>
          )}
          {stopped ? (
            <span className="logs-foot-end" role="status">
              {l.stream.stopped}{' '}
              <button type="button" className="logs-link" onClick={() => setVersion((v) => v + 1)}>
                {l.stream.followAgain}
              </button>
            </span>
          ) : (
            follow && <span className="logs-foot-end">{l.stream.followNote}</span>
          )}
        </div>
      </main>

      {selected && (
        <aside className="logs-details" aria-label={l.details.label}>
          <header>
            <h2>{l.details.heading}</h2>
            <button type="button" className="icon-btn" aria-label={t.common.close} onClick={() => setSelectedKey('')}>
              <X size={16} aria-hidden="true" />
            </button>
          </header>
          <div className="logs-full">{selected.lines[0].message}</div>
          <dl>
            <div>
              <dt>{l.stream.colLevel}</dt>
              <dd className="logs-level" data-level={levelKind(selected.lines[0].level)}>
                {l.levelWord[levelKind(selected.lines[0].level)]}
              </dd>
            </div>
            <div>
              <dt>{l.details.seen}</dt>
              <dd>
                {selected.lines.length > 1
                  ? l.seen(selected.lines.length, span(selected.lines[0].time_ms, selected.lines[selected.lines.length - 1].time_ms, true))
                  : clock(selected.lines[0].time_ms, true)}
              </dd>
            </div>
            {source === ALL && (
              <div>
                <dt>{l.overview.colSource}</dt>
                <dd>{sourceLabel(selected.lines[0].source)}</dd>
              </div>
            )}
          </dl>
          <button type="button" className="btn logs-copy" onClick={() => copy(selected.lines[0].message)}>
            <Copy size={14} aria-hidden="true" />
            {l.details.copy}
          </button>
        </aside>
      )}
    </>
  )
}
