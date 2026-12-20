import { afterEach, beforeEach, expect, it, vi } from 'vitest'

type Call = { method: string; params: Record<string, unknown> }

async function page(store: Record<string, Record<string, unknown>>) {
  vi.resetModules()
  const listeners: Record<string, (() => void)[]> = {}
  const doc = { hidden: false, addEventListener: (type: string, fn: () => void) => void (listeners[type] ??= []).push(fn) }
  vi.stubGlobal('location', new URL('http://printer.test/valve-oil/'))
  vi.stubGlobal('document', doc)
  const { client } = await import('./printer')
  const { RpcError } = await import('../moonraker/client')
  const calls: Call[] = []
  // Moonraker's database, as get_item, post_item, and delete_item treat it.
  const answer = (method: string, params: Record<string, unknown>) => {
    const ns = store[params.namespace as string]
    const path = String(params.key ?? '').split('.')
    if (method === 'server.database.post_item') {
      let v = ns as Record<string, unknown>
      for (const part of path.slice(0, -1)) v = (v[part] ??= {}) as Record<string, unknown>
      v[path[path.length - 1]] = params.value
      return { value: params.value }
    }
    let v: unknown = ns
    for (const part of path) {
      if (v === null || typeof v !== 'object' || !(part in v))
        throw new RpcError(-32601, `Key '${params.key}' in namespace '${params.namespace}' not found`)
      v = (v as Record<string, unknown>)[part]
    }
    return { value: v }
  }
  let hold: Promise<void> | null = null
  vi.spyOn(client, 'call').mockImplementation(async (method: string, params?: Record<string, unknown>) => {
    calls.push({ method, params: params ?? {} })
    // A held read answers with the value as it was when Moonraker read it.
    const r = answer(method, params ?? {})
    if (hold && method === 'server.database.get_item') await hold
    return r as never
  })
  client.state = 'open'
  const db = await import('./database')
  return {
    db,
    calls,
    reads: () => calls.filter((c) => c.method === 'server.database.get_item').map((c) => `${c.params.namespace}:${c.params.key}`),
    show: () => listeners.visibilitychange?.forEach((fn) => fn()),
    holdReads: () => {
      let release!: () => void
      hold = new Promise((r) => (release = r))
      return () => ((hold = null), release())
    },
  }
}

beforeEach(() => vi.useFakeTimers())
afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

const store = () => ({
  fluidd: { uiSettings: { general: { zAdjustDistances: [0.01] }, spoolman: { remainingFilamentUnit: 'length', warnOnNotEnoughFilament: false } }, macros: { a: 1 } },
  valve_oil_ui: { vo_screen: { brightness: 80, sleep_minutes: 5 }, identity: { color: '#123456' } },
})

it('reads keys under one top-level key together, and a lone key as itself', async () => {
  const p = await page(store())
  p.db.watchDbItem('fluidd', 'uiSettings.general.zAdjustDistances')
  p.db.watchDbItem('fluidd', 'uiSettings.spoolman.remainingFilamentUnit')
  p.db.watchDbItem('fluidd', 'uiSettings.spoolman.warnOnFilamentTypeMismatch')
  p.db.watchDbItem('valve_oil_ui', 'vo_screen.brightness')
  p.db.watchDbItem('valve_oil_ui', 'vo_screen.sleep_minutes')
  p.db.watchDbItem('valve_oil_ui', 'vo_screen.screensaver')
  p.db.watchDbItem('valve_oil_ui', 'identity.color')
  await vi.advanceTimersByTimeAsync(0)
  expect(p.reads().sort()).toEqual(['fluidd:uiSettings', 'valve_oil_ui:identity.color', 'valve_oil_ui:vo_screen'])
  expect(p.db.peekDbItem('fluidd', 'uiSettings.general.zAdjustDistances')).toEqual([0.01])
  expect(p.db.peekDbItem('fluidd', 'uiSettings.spoolman.remainingFilamentUnit')).toBe('length')
  // Missing keys load as missing, so their fallback shows.
  expect(p.db.peekDbItem('fluidd', 'uiSettings.spoolman.warnOnFilamentTypeMismatch')).toBeUndefined()
  expect(p.db.peekDbItem('valve_oil_ui', 'vo_screen.brightness')).toBe(80)
  expect(p.db.peekDbItem('valve_oil_ui', 'identity.color')).toBe('#123456')
})

it('counts a key Moonraker has never stored as loaded, so it is not read again until it is stale', async () => {
  const p = await page({ valve_oil_ui: {} })
  p.db.watchDbItem('valve_oil_ui', 'vo_screen.brightness')
  p.db.watchDbItem('valve_oil_ui', 'vo_screen.sleep_minutes')
  await vi.advanceTimersByTimeAsync(0)
  expect(p.reads()).toEqual(['valve_oil_ui:vo_screen'])
  p.show()
  await vi.advanceTimersByTimeAsync(0)
  expect(p.reads()).toEqual(['valve_oil_ui:vo_screen'])
})

it('reads a value another client changed when it is shown again after a minute, and not sooner', async () => {
  const data = store()
  const p = await page(data)
  const stop = p.db.watchDbItem('valve_oil_ui', 'vo_screen.brightness')
  await vi.advanceTimersByTimeAsync(0)
  expect(p.reads()).toHaveLength(1)
  stop()

  // The VO screen changes the brightness.
  data.valve_oil_ui.vo_screen.brightness = 60
  p.db.watchDbItem('valve_oil_ui', 'vo_screen.brightness')
  await vi.advanceTimersByTimeAsync(0)
  expect(p.reads()).toHaveLength(1)
  expect(p.db.peekDbItem('valve_oil_ui', 'vo_screen.brightness')).toBe(80)

  await vi.advanceTimersByTimeAsync(p.db.REFRESH_MS)
  p.show()
  await vi.advanceTimersByTimeAsync(0)
  expect(p.reads()).toHaveLength(2)
  expect(p.db.peekDbItem('valve_oil_ui', 'vo_screen.brightness')).toBe(60)

  // Mounting again a minute later reads it again too.
  await vi.advanceTimersByTimeAsync(p.db.REFRESH_MS)
  p.db.watchDbItem('valve_oil_ui', 'vo_screen.brightness')
  await vi.advanceTimersByTimeAsync(0)
  expect(p.reads()).toHaveLength(3)
})

it('keeps a value saved while a read was on its way', async () => {
  const p = await page(store())
  const release = p.holdReads()
  p.db.watchDbItem('valve_oil_ui', 'vo_screen.brightness')
  await vi.advanceTimersByTimeAsync(0)
  await p.db.postItem('valve_oil_ui', 'vo_screen.brightness', 90)
  expect(p.db.peekDbItem('valve_oil_ui', 'vo_screen.brightness')).toBe(90)
  release()
  await vi.advanceTimersByTimeAsync(0)
  expect(p.db.peekDbItem('valve_oil_ui', 'vo_screen.brightness')).toBe(90)
})
