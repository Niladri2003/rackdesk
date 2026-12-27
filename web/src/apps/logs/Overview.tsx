// Screen 1 of the Logs app: what went wrong in a time range. It shows
// counts, a bar chart and the sources with problems. It shows no log lines.
// The summary is read once. Nothing reads it again until the user asks.
import { CircleAlert, RefreshCw } from 'lucide-react'
import { ApiFailure } from '../../api/client'
import type { LogSummary } from '../../api/generated/LogSummary'
import { errorText, t } from '../../i18n'
import { Choice } from './Choice'
import type { Read } from './useRead'
import { clock, RANGES, sourceLabel, span, validSource } from './sources'
import type { Range } from './sources'

const l = t.logs
const CHART_HEIGHT = 70

interface Props {
  summary: Read<LogSummary>
  range: Range
  /** How many sources of the sidebar have no error and no warning. */
  quiet: number
  onRange: (range: Range) => void
  onRefresh: () => void
  onOpen: (source: string) => void
}

function Chart({ summary, range }: { summary: LogSummary; range: Range }) {
  const buckets = summary.buckets
  const most = Math.max(1, ...buckets.map((b) => b.errors + b.warnings))
  // At least 2 px, so 1 error next to 200 warnings can still be seen.
  const height = (n: number) => (n === 0 ? 0 : Math.max(2, Math.round((n / most) * CHART_HEIGHT)))
  const errors = buckets.reduce((sum, b) => sum + b.errors, 0)
  const warnings = buckets.reduce((sum, b) => sum + b.warnings, 0)
  const peak = buckets.reduce((best, b) => (b.errors > best.errors ? b : best), buckets[0])
  const label = [l.chart.label(l.per[range], l.rangeLong[range], errors, warnings), peak && peak.errors > 0 ? l.chart.peak(peak.errors, clock(peak.start_ms, false)) : '']
    .filter(Boolean)
    .join(' ')
  return (
    <div className="logs-chart">
      <div className="logs-legend">
        <span data-tone="error">{l.errors}</span>
        <span data-tone="warning">{l.warnings}</span>
        <span className="logs-per">{l.per[range]}</span>
      </div>
      <div className="logs-bars" role="img" aria-label={label} style={{ height: CHART_HEIGHT + 6 }}>
        {buckets.map((b) => (
          <div key={b.start_ms} className="logs-bar">
            {b.errors > 0 && <div data-tone="error" style={{ height: height(b.errors) }} />}
            {b.warnings > 0 && <div data-tone="warning" style={{ height: height(b.warnings) }} />}
          </div>
        ))}
      </div>
      <div className="logs-axis">
        <span>{clock(buckets[0]?.start_ms ?? summary.read_at_ms, false)}</span>
        <span>{clock(buckets[Math.floor(buckets.length / 2)]?.start_ms ?? summary.read_at_ms, false)}</span>
        <span>{l.now}</span>
      </div>
    </div>
  )
}

export function Overview({ summary, range, quiet, onRange, onRefresh, onOpen }: Props) {
  const data = summary.value
  const failure = summary.error
  const noRoot = failure instanceof ApiFailure && failure.code === 'no_root_program'
  const withErrors = data?.sources.filter((s) => s.errors > 0) ?? []
  const withWarnings = data?.sources.filter((s) => s.warnings > 0) ?? []
  const count = (list: { errors: number; warnings: number }[], field: 'errors' | 'warnings') => list.reduce((sum, s) => sum + s[field], 0)

  return (
    <main className="logs-main logs-overview">
      <div className="logs-top">
        <h1>{l.overview.heading}</h1>
        <Choice label={l.rangeLabel} values={RANGES} names={l.range} value={range} onChange={onRange} />
        {data && <span className="muted small">{l.overview.readAt(clock(data.read_at_ms, false))}</span>}
        <button type="button" className="btn" onClick={onRefresh} disabled={summary.loading}>
          <RefreshCw size={14} aria-hidden="true" />
          {l.refresh}
        </button>
      </div>

      {noRoot ? (
        <p className="logs-note">{l.noRoot}</p>
      ) : (
        failure != null && (
          <div className="alert" role="alert">
            <CircleAlert size={15} aria-hidden="true" />
            <span>{errorText(failure)}</span>
            <button type="button" className="btn" onClick={onRefresh}>
              {l.tryAgain}
            </button>
          </div>
        )
      )}

      {!data ? (
        summary.loading && (
          <p className="muted" role="status">
            {l.overview.loading}
          </p>
        )
      ) : (
        <>
          {data.partial_since_ms != null && <p className="logs-note">{l.overview.partial(clock(data.partial_since_ms, false))}</p>}
          {data.sources.length === 0 ? (
            <p className="logs-fine" role="status">
              {l.overview.fine(l.rangeLong[range])}
            </p>
          ) : (
            <>
              <div className="logs-counts">
                <div className="logs-numbers">
                  <div>
                    <div className="logs-number" data-tone="error">
                      {count(withErrors, 'errors').toLocaleString('en')}
                    </div>
                    <div className="muted">{l.overview.errorsIn(count(withErrors, 'errors'), withErrors.length)}</div>
                  </div>
                  <div>
                    <div className="logs-number">{count(withWarnings, 'warnings').toLocaleString('en')}</div>
                    <div className="muted">{l.overview.warningsIn(count(withWarnings, 'warnings'), withWarnings.length)}</div>
                  </div>
                </div>
                <Chart summary={data} range={range} />
              </div>

              <section className="logs-problems">
                <h2>{l.overview.tableHeading}</h2>
                <div className="logs-frame">
                  <table className="logs-sources">
                    <thead>
                      <tr>
                        <th scope="col">{l.overview.colSource}</th>
                        <th scope="col">{l.errors}</th>
                        <th scope="col">{l.warnings}</th>
                        <th scope="col">{l.overview.colMessage}</th>
                        <th scope="col">{l.overview.colLast}</th>
                      </tr>
                    </thead>
                    <tbody>
                      {data.sources.map((s) => {
                        const opens = validSource(s.source)
                        return (
                          <tr key={s.source} data-opens={opens} onClick={opens ? () => onOpen(s.source) : undefined}>
                            <th scope="row">
                              {opens ? (
                                <button type="button" className="logs-link" onClick={() => onOpen(s.source)}>
                                  {sourceLabel(s.source)}
                                </button>
                              ) : (
                                <span title={l.overview.noStream}>{s.source}</span>
                              )}
                            </th>
                            <td data-tone={s.errors > 0 ? 'error' : undefined}>{s.errors.toLocaleString('en')}</td>
                            <td>{s.warnings.toLocaleString('en')}</td>
                            <td>
                              <div className="logs-top-message">{s.top_message}</div>
                              <div className="muted small">{l.seen(s.top_count, span(s.top_first_ms, s.top_last_ms, false))}</div>
                            </td>
                            <td className="logs-nowrap">{clock(s.last_ms, false)}</td>
                          </tr>
                        )
                      })}
                    </tbody>
                  </table>
                </div>
              </section>
            </>
          )}
          <p className="logs-note">{l.overview.note(quiet)}</p>
        </>
      )}
    </main>
  )
}
