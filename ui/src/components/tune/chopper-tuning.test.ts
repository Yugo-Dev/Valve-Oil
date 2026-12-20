import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
import {
  CHOPPER_COMMANDS,
  CHOPPER_STOP_METHOD,
  canRestore,
  canStock,
  canVerify,
  chopperReady,
  chopperReportEntries,
  chopperReportPath,
  chopperShown,
  chopperStatus,
  parseChopperProgress,
  parseChopperReport,
  registersText,
  tuneMinutes,
  verifyMinutes,
  winnerIndex,
  type TuneReport,
  type VerifyReport,
} from './chopper-tuning'
import { motorTools } from './motion/motion-tools'
import { chopperRailText, progressLine } from './motion/chopper-text'

const fixture = (name: string) => JSON.parse(readFileSync(new URL(`./fixtures/chopper_tuning/${name}`, import.meta.url), 'utf8'))
const motors = (x: string, y: string) => ({ stepper_x: { state: x, registers: { tbl: 1, toff: 5, hstrt: 3, hend: 3, tpfd: 4 } }, stepper_y: { state: y, registers: { tbl: 2, toff: 3, hstrt: 5, hend: 2, tpfd: 4 } } })

describe('chopper tuning in Motion', () => {
  it('lists chopper tuning just before phase correction, and only where it is shown', () => {
    expect(motorTools({ chopper: true, phase: true })).toEqual(['chopper', 'phase'])
    expect(motorTools({ chopper: false, phase: true })).toEqual(['phase'])
    expect(motorTools({ chopper: true, phase: false })).toEqual(['chopper'])
    expect(motorTools({ chopper: false, phase: false })).toEqual([])
  })

  it('shows only with its command, and never where the status says the printer is unsupported (Max 4, Smart 5)', () => {
    expect(chopperShown(true, { supported: true })).toBe(true)
    // Before the status arrives, the command decides.
    expect(chopperShown(true, {})).toBe(true)
    expect(chopperShown(true, { supported: false, reason: 'no TMC on X/Y' })).toBe(false)
    expect(chopperShown(false, { supported: true })).toBe(false)
  })

  it('reads the status, the motors in name order, and the report path relative to the config root', () => {
    const s = chopperStatus({
      supported: true,
      available: true,
      phase: 'moving',
      stage: 'search',
      motor: 'stepper_x',
      progress: { done: 48, total: 260, eta_s: 1250 },
      motors: { stepper_y: { state: 'kept', registers: { tbl: 2, toff: 3, hstrt: 5, hend: 2, tpfd: 4 } }, stepper_x: { state: 'tuned', registers: { tbl: 1, toff: 5, hstrt: 3, hend: 3 } } },
      last_report: '/home/qidi/printer_data/config/vo_chopper_tuning/tune-20261218-141500.json',
    })
    expect(s.active).toBe(true)
    expect(s.stage).toBe('search')
    expect(s.progress).toEqual({ done: 48, total: 260, etaS: 1250 })
    expect(s.motors.map((m) => [m.name, m.state])).toEqual([['stepper_x', 'tuned'], ['stepper_y', 'kept']])
    expect(registersText(s.motors[0].registers)).toBe('TBL 1 · TOFF 5 · HSTRT 3 · HEND 3')
    expect(registersText(s.motors[1].registers)).toBe('TBL 2 · TOFF 3 · HSTRT 5 · HEND 2 · TPFD 4')
    expect(s.lastReport).toBe('vo_chopper_tuning/tune-20261218-141500.json')
    expect(chopperReportPath('registers.json')).toBeNull()
    expect(chopperStatus(undefined).present).toBe(false)
    expect(chopperStatus({ stage: 'nonsense' }).stage).toBeNull()
  })

  it('writes the progress line and the rail as the VO screen does', () => {
    const s = chopperStatus({ available: true, phase: 'moving', stage: 'scan', motor: 'stepper_x', progress: { done: 12, total: 260 }, motors: motors('stock', 'stock') })
    expect(progressLine(s)).toBe('stepper_x · Speed scan · 12 / 260')
    expect(chopperRailText(s)).toEqual({ text: 'X · Speed scan · 12 / 260', running: true })
    expect(progressLine(chopperStatus({ phase: 'analyzing', progress: { done: 260, total: 260 } }))).toBe('Analyzing · 260 / 260')
    expect(chopperRailText(chopperStatus({ available: true, motors: motors('tuned', 'kept') })).text).toBe('X Tuned · Y Kept')
    expect(chopperRailText(chopperStatus({ available: false })).text).toBe('—')
  })

  it('offers Verify only for a tuned motor, Restore once something was saved, and Stock off the stock registers', () => {
    const at = (x: string, y: string) => chopperStatus({ available: true, motors: motors(x, y) })
    expect([canVerify(at('stock', 'stock')), canRestore(at('stock', 'stock')), canStock(at('stock', 'stock'))]).toEqual([false, false, false])
    expect([canVerify(at('kept', 'kept')), canRestore(at('kept', 'kept')), canStock(at('kept', 'kept'))]).toEqual([false, false, true])
    expect([canVerify(at('tuned', 'kept')), canRestore(at('tuned', 'kept')), canStock(at('tuned', 'kept'))]).toEqual([true, true, true])
    expect([canVerify(at('changed', 'stock')), canRestore(at('changed', 'stock')), canStock(at('changed', 'stock'))]).toEqual([false, true, true])
  })

  it('names the duration: about 25 minutes a motor to tune, 5 a tuned motor to verify', () => {
    const s = chopperStatus({ available: true, motors: motors('tuned', 'kept') })
    expect(tuneMinutes(s)).toBe(50)
    expect(verifyMinutes(s)).toBe(5)
  })

  it('sends the commands and stops through the webhook', () => {
    expect(CHOPPER_COMMANDS).toEqual({ calibrate: 'VO_CHOPPER_TUNING_CALIBRATE', verify: 'VO_CHOPPER_TUNING_VERIFY', restore: 'VO_CHOPPER_TUNING_RESTORE', stock: 'VO_CHOPPER_TUNING_RESTORE STOCK=1' })
    expect(CHOPPER_STOP_METHOD).toBe('printer.vo_chopper_tuning.stop')
  })

  it('counts the step done only when every motor is tuned or kept', () => {
    const ready = (x: string, y: string) => chopperReady(chopperStatus({ available: true, motors: motors(x, y) }))
    expect(ready('tuned', 'kept')).toBe(true)
    expect(ready('kept', 'kept')).toBe(true)
    expect(ready('tuned', 'stock')).toBe(false)
    expect(ready('changed', 'tuned')).toBe(false)
    expect(chopperReady(chopperStatus({ available: true, motors: {} }))).toBe(false)
  })
})

describe('chopper tuning reports', () => {
  it('lists reports newest first and leaves out progress.json and registers.json', () => {
    const entries = chopperReportEntries([
      { filename: 'tune-20261210-093000.json', modified: 1 },
      { filename: 'progress.json', modified: 9 },
      { filename: 'registers.json', modified: 9 },
      { filename: 'verify-20261218-160000.json', modified: 2 },
      { filename: 'tune-20261218-141500.json', modified: 3 },
    ])
    expect(entries.map((e) => [e.kind, e.filename])).toEqual([
      ['verify', 'verify-20261218-160000.json'],
      ['tune', 'tune-20261218-141500.json'],
      ['tune', 'tune-20261210-093000.json'],
    ])
    expect(entries[0].path).toBe('vo_chopper_tuning/verify-20261218-160000.json')
  })

  it('reads a tune with a saved and a kept motor', () => {
    const r = parseChopperReport(fixture('simulated-tune-20261218-141500.json')) as TuneReport
    expect(r.kind).toBe('tune')
    const [x, y] = r.motors
    expect([x.name, x.outcome, y.name, y.outcome]).toEqual(['stepper_x', 'saved', 'stepper_y', 'kept'])
    expect(x.scan?.peak).toBe(64)
    expect(x.scan?.checkpoints).toEqual([104])
    expect(x.scan?.skipped).toEqual([{ speed: 144, reason: 'no room' }])
    expect(x.final?.lower).toEqual({ fwd: 4, rev: 4 })
    expect(x.final?.rounds).toHaveLength(4)
    expect(x.verify?.points.length).toBeGreaterThan(0)
    expect(y.final?.lower.rev).toBe(3)
    expect(y.why).toMatch(/3 of 4/)
    const best = winnerIndex(x.candidates)
    expect(x.candidates[best].registers).toEqual(x.after)
    expect(x.candidates.some((c) => c.audible)).toBe(true)
  })

  it('reads a motor with no resonance peak, which has no candidates or rounds', () => {
    const r = parseChopperReport(fixture('simulated-tune-20261210-093000.json')) as TuneReport
    const x = r.motors.find((m) => m.name === 'stepper_x')!
    expect(x.outcome).toBe('no_peak')
    expect(x.scan?.peak).toBeNull()
    expect(x.scan?.loudest).toBe(x.scan?.speeds[x.scan.magnitude.indexOf(Math.max(...x.scan.magnitude))])
    expect([x.candidates.length, x.final, x.verify]).toEqual([0, null, null])
    expect(r.warnings).toHaveLength(1)
  })

  it('reads a verification report', () => {
    const r = parseChopperReport(fixture('simulated-verify-20261218-160000.json')) as VerifyReport
    expect(r.kind).toBe('verify')
    expect(r.motors.map((m) => [m.name, m.verdict])).toEqual([['stepper_x', 'lower']])
    const p = r.motors[0].points[0]
    expect([p.speed, p.dir, p.rounds.length]).toEqual([64, 1, 4])
    expect(['lower', 'higher', 'inconclusive', 'near_noise_floor']).toContain(p.trend)
  })

  it('reads progress.json and refuses other files', () => {
    const p = parseChopperProgress(fixture('simulated-progress-tune.json'))!
    expect([p.mode, p.done, p.total, p.etaS]).toEqual(['tune', 48, 260, 1250])
    expect(p.current?.motor).toBe('stepper_x')
    expect(p.current?.stage).toBe('search')
    const x = p.motors.find((m) => m.name === 'stepper_x')!
    expect(x.scan?.peak).toBe(64)
    expect(x.candidates.length).toBe(17)
    expect(x.best?.score).toBe(Math.min(...x.candidates.map((c) => c.score)))
    expect(parseChopperProgress(fixture('simulated-verify-20261218-160000.json'))).toBeNull()
    expect(parseChopperReport({ format: 'vo-chopper-tuning-progress', motors: {} })).toBeNull()
  })
})
