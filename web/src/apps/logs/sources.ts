// The sources of the Logs app: what a source is, and how it is named.
import { t } from '../../i18n'

/** The whole journal, with no source filter. */
export const ALL = 'all'
/** The lines of the kernel. */
export const KERNEL = 'kernel'
/** The unit of systemd itself. */
export const SYSTEMD = 'init.scope'

export const RANGES = ['3600', '86400', '604800'] as const
export type Range = (typeof RANGES)[number]
export const LEVELS = ['error', 'warning', 'info'] as const
export type Level = (typeof LEVELS)[number]

export function oneOf<T extends string>(value: string | undefined, allowed: readonly T[], fallback: T): T {
  return allowed.includes(value as T) ? (value as T) : fallback
}

/** The same rule as the server: the characters and the endings of a systemd
 * unit name. The server checks the name again. */
const UNIT = /^[A-Za-z0-9:_.\\@-]+\.(service|scope|socket|timer|mount|automount|swap|target|path|slice|device)$/

/** True for a name that has a stream of its own. */
export function validSource(name: string | undefined): name is string {
  if (!name) return false
  return name === ALL || name === KERNEL || (UNIT.test(name) && !name.startsWith('-') && name.length <= 255)
}

export const isService = (name: string) => name.endsWith('.service')

/** The fixed entries of the group "System". Each is shown for the first of
 * its units that the server has. */
export const SYSTEM_ENTRIES: { label: string; units: string[]; always?: boolean }[] = [
  { label: t.logs.source.signIns, units: ['ssh.service', 'sshd.service'] },
  { label: t.logs.source.kernel, units: [KERNEL], always: true },
  { label: t.logs.source.cron, units: ['cron.service', 'crond.service'] },
  { label: t.logs.source.systemd, units: [SYSTEMD], always: true },
]

/** The name of a source in a heading and in the table. */
export function sourceLabel(name: string): string {
  if (name === ALL) return t.logs.source.all
  return SYSTEM_ENTRIES.find((entry) => entry.units.includes(name))?.label ?? name
}

/** The short name, for the sidebar and the window title. */
export function sourceShort(name: string): string {
  const label = sourceLabel(name)
  return label === name ? name.replace(/\.service$/, '') : label
}

export type LevelKind = 'error' | 'warning' | 'info'

/** Level 3 and lower numbers are errors. Level 4 is a warning. */
export function levelKind(level: number): LevelKind {
  return level <= 3 ? 'error' : level === 4 ? 'warning' : 'info'
}

const sameDay = (a: Date, b: Date) => a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate()
const seconds = new Intl.DateTimeFormat(undefined, { hour: '2-digit', minute: '2-digit', second: '2-digit', hourCycle: 'h23' })
const minutes = new Intl.DateTimeFormat(undefined, { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' })
const day = new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric' })

/** A time as "14:02:08" or "14:02", with the date before it when the time
 * is not of today. */
export function clock(ms: number, withSeconds: boolean, now = new Date()): string {
  const date = new Date(ms)
  const time = (withSeconds ? seconds : minutes).format(date)
  return sameDay(date, now) ? time : `${day.format(date)}, ${time}`
}

/** "14:02 to 14:21", or 1 time when both are the same text. */
export function span(firstMs: number, lastMs: number, withSeconds: boolean): string {
  const first = clock(firstMs, withSeconds)
  const last = clock(lastMs, withSeconds)
  return first === last ? first : t.logs.fromTo(first, last)
}
