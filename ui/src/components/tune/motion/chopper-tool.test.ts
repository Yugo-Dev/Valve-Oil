// @vitest-environment happy-dom
import { readFileSync } from 'node:fs'
import { createElement } from 'react'
import { describe, expect, it, vi } from 'vitest'
import { act, button, render } from '../../../test/dom'
import type { PrinterState } from '../../../state/printer'

// The browser asks for reduced motion when a test sets it, so the charts' animations end at once.
const motion = vi.hoisted(() => ({ reduce: false }))
vi.hoisted(() => {
  window.matchMedia = ((query: string) => ({
    matches: query.includes('reduced-motion') ? motion.reduce : false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
    addListener: () => {},
    removeListener: () => {},
  })) as unknown as typeof window.matchMedia
})
const data = vi.hoisted(() => ({ printer: null as unknown as PrinterState, listeners: new Set<() => void>() }))
const sent = vi.hoisted(() => [] as string[])
vi.mock('../../control/common', () => ({ send: (gcode: string) => sent.push(gcode), useHomedAxes: () => 'xyz' }))
vi.mock('../tune-dirs', () => ({ useFolder: () => ({ files: [], loading: false }) }))
vi.mock('../TuneCamera', () => ({ TuneCamera: () => null }))
vi.mock('../../../state/printer', async () => {
  const { useSyncExternalStore } = await vi.importActual<typeof import('react')>('react')
  const subscribe = (listener: () => void) => (data.listeners.add(listener), () => data.listeners.delete(listener))
  const usePrinter = <T,>(select: (s: PrinterState) => T) => select(useSyncExternalStore(subscribe, () => data.printer))
  return {
    usePrinter,
    useObject: (name: string) => usePrinter((s) => s.status[name] ?? {}),
    useJobActive: () => usePrinter((s) => ['printing', 'paused'].includes(s.status.print_stats?.state as string)),
    printer: { get: () => data.printer },
    client: { fileUrl: () => '', call: vi.fn() },
  }
})

const { ToolRail } = await import('./ToolRail')
const { ChopperControls } = await import('./ChopperTool')
const { ChopperReportView } = await import('../ChopperReport')
const { chopperStatus, parseChopperReport } = await import('../chopper-tuning')
const { setTheme } = await import('../../../lib/theme')

const MOTORS = {
  stepper_x: { state: 'tuned', registers: { tbl: 1, toff: 5, hstrt: 3, hend: 3, tpfd: 4 } },
  stepper_y: { state: 'kept', registers: { tbl: 2, toff: 3, hstrt: 5, hend: 2, tpfd: 4 } },
}

function printerWith(status: Record<string, unknown>) {
  data.printer = {
    conn: 'open', klippy: 'ready', objects: [], console: [], commands: [], settings: {},
    status: { print_stats: { state: 'standby' }, idle_timeout: { state: 'Ready' }, toolhead: { homed_axes: 'xyz' }, ...status },
  } as unknown as PrinterState
  act(() => data.listeners.forEach((l) => l()))
}

const toolNames = (el: Element) => [...el.querySelectorAll('.motion-tool .nm')].map((n) => n.textContent?.trim())

describe('the tool rail', () => {
  it('lists Chopper tuning just before Phase correction', () => {
    printerWith({ vo_chopper_tuning: { supported: true, available: true, motors: MOTORS } })
    const el = render(createElement(ToolRail, { tool: 'live', onSelect: () => {}, live: '', running: null, phase: true, chopper: true })).container
    const names = toolNames(el)
    expect(names.slice(-2)).toEqual(['Chopper tuning', 'Phase correction'])
    expect(el.textContent).toContain('X Tuned · Y Kept')
  })

  it('leaves Chopper tuning out where the printer has no chopper registers', () => {
    printerWith({ vo_chopper_tuning: { supported: false, available: false } })
    const el = render(createElement(ToolRail, { tool: 'live', onSelect: () => {}, live: '', running: null, phase: false, chopper: false })).container
    expect(toolNames(el)).not.toContain('Chopper tuning')
  })
})

describe('the chopper tuning controls', () => {
  it('shows each motor, and only the actions that apply', () => {
    printerWith({})
    const stock = chopperStatus({ available: true, motors: { stepper_x: { ...MOTORS.stepper_y, state: 'stock' }, stepper_y: { ...MOTORS.stepper_y, state: 'stock' } } })
    const el = render(createElement(ChopperControls, { status: stock, block: null })).container
    expect(button(el, 'Tune')).toBeDefined()
    expect(button(el, 'Verify')).toBeUndefined()
    expect(button(el, 'Restore previous')).toBeUndefined()
    expect(button(el, 'Stock')).toBeUndefined()
    const tuned = render(createElement(ChopperControls, { status: chopperStatus({ available: true, motors: MOTORS }), block: null })).container
    expect(tuned.textContent).toContain('TBL 1 · TOFF 5 · HSTRT 3 · HEND 3 · TPFD 4')
    for (const label of ['Tune', 'Verify', 'Restore previous', 'Stock']) expect(button(tuned, label)?.disabled).toBe(false)
  })

  it('disables every action while printing, and says why', () => {
    printerWith({ print_stats: { state: 'printing' } })
    const el = render(createElement(ChopperControls, { status: chopperStatus({ available: true, motors: MOTORS }), block: 'Available after the print ends.' })).container
    for (const label of ['Tune', 'Verify', 'Restore previous', 'Stock']) expect(button(el, label)?.disabled).toBe(true)
    expect(el.textContent).toContain('Available after the print ends.')
  })
})

const fixture = (name: string) => parseChopperReport(JSON.parse(readFileSync(`${process.cwd()}/src/components/tune/fixtures/chopper_tuning/${name}`, 'utf8')))!

describe('the report charts', () => {
  it('draw every candidate and round at once under reduced motion, and mark the lowest', () => {
    motion.reduce = true
    printerWith({})
    const report = fixture('simulated-tune-20261218-141500.json')
    const el = render(createElement(ChopperReportView, { report })).container
    const motor = report.kind === 'tune' ? report.motors[0] : null
    const chart = el.querySelector('svg[aria-label="Candidates"]')!
    // One dot a candidate, and the ring around the lowest.
    expect(chart.querySelectorAll('circle').length).toBe(motor!.candidates.length + 1)
    expect(chart.textContent).toContain('Lowest')
    expect(el.querySelector('svg[aria-label="Speed scan"]')).not.toBeNull()
    expect(el.querySelectorAll('svg[aria-label^="Forward"], svg[aria-label^="Reverse"]').length).toBe(2)
    expect(el.textContent).toContain('Calibrate phase correction again')
    motion.reduce = false
  })

  it('says why a motor kept its settings, and draws no candidates for one with no resonance', () => {
    printerWith({})
    const kept = render(createElement(ChopperReportView, { report: fixture('simulated-tune-20261218-141500.json') })).container
    act(() => button(kept, 'stepper_y')!.click())
    expect(kept.textContent).toContain('3 of 4 rounds')
    const none = render(createElement(ChopperReportView, { report: fixture('simulated-tune-20261210-093000.json') })).container
    expect(none.textContent).toContain('No resonance')
    expect(none.querySelector('svg[aria-label="Candidates"]')).toBeNull()
  })

  it('colours verification in each theme, quieter apart from louder', () => {
    motion.reduce = true
    printerWith({})
    const fills = (theme: 'light' | 'dark') => {
      act(() => setTheme(theme))
      const el = render(createElement(ChopperReportView, { report: fixture('simulated-verify-20261218-160000.json') })).container
      expect(el.querySelectorAll('tbody tr').length).toBe(4)
      return [...el.querySelectorAll('tbody rect')].map((r) => r.getAttribute('fill'))
    }
    const light = fills('light')
    const dark = fills('dark')
    expect(light).toHaveLength(4)
    expect(light).not.toEqual(dark)
    motion.reduce = false
  })
})
