// Reads a value from the server once for each `key` and `version`. Nothing
// repeats the read. After a failed read, the last value of the same key
// stays, so a lost connection does not empty the window.
import { useEffect, useRef, useState } from 'react'
import { ApiFailure } from '../../api/client'
import { useShell } from '../../shell/context'

export interface Read<T> {
  value: T | null
  /** The error of the last read, if it failed. */
  error: unknown
  loading: boolean
}

export function useRead<T>(load: (signal: AbortSignal) => Promise<T>, key: string, version: number): Read<T> {
  const { sessionEnded } = useShell()
  const [done, setDone] = useState<{ key: string; version: number; value: T | null; error: unknown } | null>(null)
  const loadRef = useRef(load)
  useEffect(() => {
    loadRef.current = load
  })
  useEffect(() => {
    const abort = new AbortController()
    loadRef.current(abort.signal).then(
      (value) => {
        if (!abort.signal.aborted) setDone({ key, version, value, error: null })
      },
      (error: unknown) => {
        if (abort.signal.aborted) return
        if (error instanceof ApiFailure && error.code === 'unauthorized') sessionEnded()
        setDone((last) => ({ key, version, value: last?.key === key ? last.value : null, error }))
      },
    )
    return () => abort.abort()
  }, [key, version, sessionEnded])
  const current = done?.key === key ? done : null
  return { value: current?.value ?? null, error: current?.version === version ? current.error : null, loading: current?.version !== version }
}
