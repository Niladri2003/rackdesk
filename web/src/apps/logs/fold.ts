// Folds log lines that say the same thing into 1 group. The server gives
// each line a fold key. 2 lines are equal when they have the same source,
// the same level and the same key. This file only compares keys.
import type { LogLine } from '../../api/generated/LogLine'

export interface Group {
  /** Source, level and fold key. */
  key: string
  /** The lines, oldest first. The group is shown with the first one. */
  lines: LogLine[]
}

/** `lines` are oldest first. The groups are in the order of their first
 * line. Folding is across the whole list, not only for lines next to each
 * other. */
export function fold(lines: LogLine[]): Group[] {
  const groups = new Map<string, Group>()
  for (const line of lines) {
    const key = `${line.source}\n${line.level}\n${line.fold}`
    const group = groups.get(key)
    if (group) group.lines.push(line)
    else groups.set(key, { key, lines: [line] })
  }
  return [...groups.values()]
}
