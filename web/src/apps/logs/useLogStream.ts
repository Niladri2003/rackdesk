// Reads log lines from the server over a WebSocket (/api/v1/logs). The
// socket is open only while the Logs window that uses this hook is open.
import { useEffect, useRef, useState } from 'react'
import { api, ApiFailure } from '../../api/client'
import type { LogLine } from '../../api/generated/LogLine'
import { useShell } from '../../shell/context'

/** The window keeps this many lines. Older ones are dropped. */
export const MAX_KEPT_LINES = 5000

export type StreamStatus =
  /** The socket is being opened. */
  | 'connecting'
  /** Lines arrive. */
  | 'open'
  /** The server sent every line of a query that does not follow. */
  | 'ended'
  /** The connection closed while it was following. */
  | 'closed'
  /** The read did not start. `code` says why. */
  | 'error'

export interface LogStream {
  lines: LogLine[]
  status: StreamStatus
  /** An error code of the API, when `status` is "error". */
  code: string
}

type Message = { type: 'lines'; lines: LogLine[] } | { type: 'error'; code: string } | { type: 'end' }

/** `query` is the query string of the route. A new value, or a new
 * `version`, closes the socket and opens a new one. */
export function useLogStream(query: string, version: number): LogStream {
  const { sessionEnded } = useShell()
  const key = `${query}#${version}`
  const [state, setState] = useState<LogStream & { key: string }>({ key, lines: [], status: 'connecting', code: '' })
  const buffer = useRef<LogLine[]>([])

  useEffect(() => {
    buffer.current = []
    let live = true
    let frame = 0
    let status: StreamStatus = 'connecting'
    let code = ''
    // Many messages can arrive in 1 frame. The list is drawn once for them.
    const draw = () => {
      if (frame || !live) return
      frame = requestAnimationFrame(() => {
        frame = 0
        if (live) setState({ key, lines: buffer.current, status, code })
      })
    }
    draw()

    const scheme = window.location.protocol === 'https:' ? 'wss' : 'ws'
    const socket = new WebSocket(`${scheme}://${window.location.host}/api/v1/logs?${query}`)
    socket.onopen = () => {
      status = 'open'
      draw()
    }
    socket.onmessage = (event) => {
      let message: Message
      try {
        message = JSON.parse(String(event.data)) as Message
      } catch {
        return
      }
      if (message.type === 'lines') {
        const all = buffer.current.concat(message.lines)
        buffer.current = all.length > MAX_KEPT_LINES ? all.slice(all.length - MAX_KEPT_LINES) : all
      } else if (message.type === 'error') {
        status = 'error'
        code = message.code
      } else if (message.type === 'end') {
        status = 'ended'
      }
      draw()
    }
    socket.onclose = () => {
      if (!live) return
      if (status === 'connecting') {
        // The server refused the request before it became a WebSocket. A
        // browser does not show why. The most likely reason is a session
        // that has ended.
        status = 'error'
        code = 'logs_refused'
        api.session().catch((e: unknown) => {
          if (live && e instanceof ApiFailure && e.code === 'unauthorized') sessionEnded()
        })
      } else if (status === 'open') {
        status = 'closed'
      }
      draw()
    }
    return () => {
      live = false
      if (frame) cancelAnimationFrame(frame)
      socket.close()
    }
  }, [key, query, sessionEnded])

  // Lines of an older query are not shown for a new one.
  return state.key === key ? state : { lines: [], status: 'connecting', code: '' }
}
