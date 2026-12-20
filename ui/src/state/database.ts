import { useEffect } from 'react'
import { client } from './printer'
import { RpcError } from '../moonraker/client'
import { createStore, useStore } from '../lib/store'

// Moonraker's database. Valve Oil UI reads and writes Fluidd's own `fluidd` namespace for anything Fluidd also shows
// (macro categories, temperature presets, console history, camera choices), using Fluidd's key names and value
// shapes, so the two never disagree. Settings only Valve Oil UI has go in the `valve_oil_ui` namespace.

export const FLUIDD = 'fluidd'
export const VALVE_OIL_UI = 'valve_oil_ui'

/** What Moonraker answers over JSON-RPC for a key that isn't there. It turns its HTTP 404 into this code. */
const KEY_NOT_FOUND = -32601

export async function getItem<T>(namespace: string, key?: string): Promise<T | undefined> {
  try {
    const r = await client.call<{ value: T }>('server.database.get_item', key ? { namespace, key } : { namespace })
    return r.value
  } catch {
    return undefined
  }
}

export async function postItem<T>(namespace: string, key: string, value: T): Promise<void> {
  const id = `${namespace}:${key}`
  wrote(id)
  await client.call('server.database.post_item', { namespace, key, value })
  wrote(id)
  readAt.set(id, Date.now())
  cache.set((c) => ({ ...c, [id]: value }))
}

export async function deleteItem(namespace: string, key: string): Promise<void> {
  const id = `${namespace}:${key}`
  wrote(id)
  await client.call('server.database.delete_item', { namespace, key })
  wrote(id)
  readAt.set(id, Date.now())
  cache.set(({ [id]: _gone, ...rest }) => rest)
}

const cache = createStore<Record<string, unknown>>({})
const loaded = createStore<Record<string, true>>({})

// ---- reading ----
// Keys asked for in the same moment are read together: keys under one top-level key (`uiSettings.general.x` and
// `uiSettings.fileSystem.y`) with one read of that key, which is also what Moonraker reads from its store for either.
// A key read on its own is read as itself.
//
// Moonraker says nothing when a value changes, so a value another browser or the VO screen changed is read again when
// a component that shows it mounts, when the tab is shown again, and when Moonraker reconnects, once it is older than
// REFRESH_MS. A write made while a read was on its way wins over what that read brings back.

/** How old a value may be before it's read again on mount, on showing the tab, or on reconnecting. */
export const REFRESH_MS = 60_000

const readAt = new Map<string, number>()
/** Components showing each key now. */
const mounted = new Map<string, number>()
/** Keys waiting for the next batch, and keys whose read is on its way. */
const queued = new Set<string>()
const reading = new Set<string>()
let flushTimer: ReturnType<typeof setTimeout> | undefined
// Each write takes the next number; a read sent before a key's last write started is not applied to that key.
let writeCount = 0
const lastWrite = new Map<string, number>()
function wrote(id: string) {
  lastWrite.set(id, ++writeCount)
}

const split = (id: string) => {
  const at = id.indexOf(':')
  return { namespace: id.slice(0, at), key: id.slice(at + 1) }
}

function queue(id: string) {
  if (reading.has(id)) return
  queued.add(id)
  flushTimer ??= setTimeout(flush, 0)
}

/** A value inside one read: `path` is the key below the one that was read. Undefined when it isn't there. */
function pick(value: unknown, path: string[]): { found: boolean; value?: unknown } {
  let v = value
  for (const part of path) {
    if (v === null || typeof v !== 'object' || Array.isArray(v) || !(part in v)) return { found: false }
    v = (v as Record<string, unknown>)[part]
  }
  return { found: true, value: v }
}

function flush() {
  flushTimer = undefined
  if (client.state !== 'open') return // read again once Moonraker connects
  const groups = new Map<string, string[]>()
  for (const id of queued) {
    const { namespace, key } = split(id)
    const group = `${namespace}:${key.split('.')[0]}`
    groups.set(group, [...(groups.get(group) ?? []), id])
  }
  queued.clear()
  for (const [group, ids] of groups) {
    const { namespace, key: top } = split(group)
    // One key is read as itself, so a small value inside a big one doesn't bring the big one along.
    const key = ids.length === 1 ? split(ids[0]).key : top
    const sent = writeCount
    for (const id of ids) reading.add(id)
    client
      .call<{ value: unknown }>('server.database.get_item', { namespace, key })
      .then(
        (r) => ({ ok: true as const, value: r.value }),
        (e) => ({ ok: false as const, missing: e instanceof RpcError && e.code === KEY_NOT_FOUND }),
      )
      .then((r) => {
        const now = Date.now()
        const values: Record<string, unknown> = {}
        const gone: string[] = []
        const done: string[] = []
        for (const id of ids) {
          reading.delete(id)
          // A failure such as the socket dropping first leaves the key to be read on the next connect.
          if (!r.ok && !r.missing) continue
          done.push(id)
          if ((lastWrite.get(id) ?? -1) > sent) continue
          readAt.set(id, now)
          const below = split(id).key.split('.').slice(key.split('.').length)
          const found = r.ok ? pick(r.value, below) : { found: false }
          if (found.found) values[id] = found.value
          else gone.push(id)
        }
        if (Object.keys(values).length || gone.some((id) => id in cache.get()))
          cache.set((c) => {
            const next = { ...c, ...values }
            for (const id of gone) delete next[id]
            return next
          })
        if (done.some((id) => !loaded.get()[id])) loaded.set((l) => ({ ...l, ...Object.fromEntries(done.map((id) => [id, true as const])) }))
      })
  }
}

const stale = (id: string, now = Date.now()) => now - (readAt.get(id) ?? -Infinity) >= REFRESH_MS

/** Reads every shown key that hasn't loaded or is older than REFRESH_MS. */
function refreshShown() {
  const now = Date.now()
  for (const id of mounted.keys()) if (!loaded.get()[id] || stale(id, now)) queue(id)
}

client.onState((st) => {
  // Keys that failed while the socket was down load now, and shown ones another client may have changed meanwhile.
  if (st === 'open') refreshShown()
})
if (typeof document !== 'undefined')
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden) refreshShown()
  })

/** Follows a key for as long as something shows it: loads it, and reads it again as above. Returns the stop. */
export function watchDbItem(namespace: string, key: string): () => void {
  return show(`${namespace}:${key}`)
}

/** The value this page holds for a key, undefined while it hasn't one. */
export const peekDbItem = (namespace: string, key: string): unknown => cache.get()[`${namespace}:${key}`]

function show(id: string) {
  mounted.set(id, (mounted.get(id) ?? 0) + 1)
  if (!loaded.get()[id] || stale(id)) queue(id)
  return () => {
    const n = (mounted.get(id) ?? 1) - 1
    if (n > 0) mounted.set(id, n)
    else mounted.delete(id)
  }
}

/**
 * One database value, shared by every component that asks for it. It loads once Moonraker is connected and is read
 * again as described above. The setter saves it to Moonraker. `fallback` is used until it loads and when the key
 * doesn't exist.
 */
export function useDbItem<T>(namespace: string, key: string, fallback: T): [T, (v: T) => Promise<void>, boolean] {
  const id = `${namespace}:${key}`
  const value = useStore(cache, (c) => c[id]) as T | undefined
  const isLoaded = useStore(loaded, (l) => !!l[id]) || value !== undefined
  useEffect(() => show(id), [id])
  return [value ?? fallback, (v: T) => postItem(namespace, key, v), isLoaded]
}

/** A value in Valve Oil UI's namespace, read and saved through `read`, which makes anything stored a valid value. */
export function useCheckedItem<T>(key: string, read: (value: unknown) => T): [T, (v: T) => Promise<void>, boolean] {
  const [stored, save, loaded] = useDbItem<unknown>(VALVE_OIL_UI, key, undefined)
  return [read(stored), (v: T) => save(read(v)), loaded]
}
