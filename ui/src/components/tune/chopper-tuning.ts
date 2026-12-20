// Valve Oil's chopper tuning (vo_chopper_tuning): its commands, its status, its progress file, and its tune and
// verification reports read into what Motion's Chopper tuning tool and Full calibration draw.
//
// The files are in the config root's vo_chopper_tuning/ folder, written by `vo-services chopper-tuning`
// (rust/vo-services/src/chopper_tuning/README.md has every field): progress.json, registers.json (Klipper's),
// tune-<session>.json and verify-<session>.json. Missing or misshapen fields read as absent, so a field named
// differently costs a chart, not the tool.
import { sessionTime, type Json, type Obj } from './json'
import { isRecord, num, nums, record, strings } from '../../lib/json'

export const CHOPPER_ROOT = 'config'
export const CHOPPER_FOLDER = 'vo_chopper_tuning'
export const CHOPPER_PROGRESS_PATH = `${CHOPPER_FOLDER}/progress.json`

const str = (v: Json): string | null => (typeof v === 'string' && v ? v : null)
const dirOf = (v: Json): 1 | -1 | null => (v === 1 ? 1 : v === -1 ? -1 : null)

// ---------------------------------------------------------------- registers

/** A driver's chopper registers, in the order the module writes them. `tpfd` is absent where the driver has none. */
export type Registers = { tbl: number; toff: number; hstrt: number; hend: number; tpfd?: number }
export const REGISTER_FIELDS = ['tbl', 'toff', 'hstrt', 'hend', 'tpfd'] as const

export function parseRegisters(v: Json): Registers | null {
  const r = record(v)
  const [tbl, toff, hstrt, hend] = [num(r.tbl), num(r.toff), num(r.hstrt), num(r.hend)]
  if (tbl == null || toff == null || hstrt == null || hend == null) return null
  const tpfd = num(r.tpfd)
  return tpfd == null ? { tbl, toff, hstrt, hend } : { tbl, toff, hstrt, hend, tpfd }
}

/** Registers as the datasheet names them: TBL 2 · TOFF 3 · HSTRT 5 · HEND 2 · TPFD 4. */
export function registersText(r: Registers | null): string {
  if (!r) return '—'
  return REGISTER_FIELDS.filter((k) => r[k] != null)
    .map((k) => `${k.toUpperCase()} ${r[k]}`)
    .join(' · ')
}

export const sameRegisters = (a: Registers | null, b: Registers | null) => !!a && !!b && REGISTER_FIELDS.every((k) => a[k] === b[k])

// ---------------------------------------------------------------- status

export type MotorState = 'stock' | 'tuned' | 'kept' | 'changed'
export const MOTOR_STATES: readonly MotorState[] = ['stock', 'tuned', 'kept', 'changed']
export type ChopperMotor = { name: string; state: MotorState | null; registers: Registers | null }
export type ChopperStage = 'rest' | 'scan' | 'search' | 'validate' | 'final' | 'verify'
export const STAGES: readonly ChopperStage[] = ['rest', 'scan', 'search', 'validate', 'final', 'verify']

export type ChopperStatus = {
  /** False when the object is missing, as on a Klipper without the module. */
  present: boolean
  /** False where X or Y has no TMC driver with chopper registers, or no accelerometer. */
  supported: boolean
  available: boolean
  reason: string | null
  phase: 'moving' | 'analyzing' | null
  active: boolean
  stage: ChopperStage | null
  /** The motor being measured. Not in the design's status list, so it's read when the module sends it. */
  motor: string | null
  progress: { done: number; total: number; etaS: number | null } | null
  message: string
  motors: ChopperMotor[]
  /** Relative to the config root, such as vo_chopper_tuning/tune-20261218-141500.json */
  lastReport: string | null
  lastError: string | null
}

/** A report path from the status, which may be the printer's absolute path, as one relative to the config root. */
export function chopperReportPath(v: string | null): string | null {
  if (!v) return null
  const name = v.split('/').pop() ?? ''
  return /^(tune|verify)-.+\.json$/.test(name) ? `${CHOPPER_FOLDER}/${name}` : null
}

const stageOf = (v: Json): ChopperStage | null => (STAGES as readonly unknown[]).includes(v) ? (v as ChopperStage) : null

export function chopperStatus(raw: Obj | undefined): ChopperStatus {
  const present = !!raw && Object.keys(raw).length > 0
  const phase = raw?.phase === 'moving' || raw?.phase === 'analyzing' ? raw.phase : null
  const p = record(raw?.progress)
  const done = num(p.done)
  const total = num(p.total)
  const motors: ChopperMotor[] = Object.entries(record(raw?.motors)).map(([name, m]) => {
    const state = record(m).state
    return { name, state: (MOTOR_STATES as readonly unknown[]).includes(state) ? (state as MotorState) : null, registers: parseRegisters(record(m).registers) }
  })
  motors.sort((a, b) => a.name.localeCompare(b.name))
  return {
    present,
    supported: raw?.supported !== false,
    available: !!raw?.available,
    reason: str(raw?.reason),
    phase,
    active: phase != null || !!raw?.active,
    stage: stageOf(raw?.stage),
    motor: str(raw?.motor),
    progress: done != null && total != null && total > 0 ? { done, total, etaS: num(p.eta_s) } : null,
    message: typeof raw?.message === 'string' ? raw.message : '',
    motors,
    lastReport: chopperReportPath(str(raw?.last_report)),
    lastError: str(raw?.last_error),
  }
}

/** Motion and Full calibration show chopper tuning where Klipper has its command and the printer can use it. */
export const chopperShown = (hasCommand: boolean, raw: Obj | undefined) => hasCommand && raw?.supported !== false

/** Every motor's chopper was tuned or kept for its current setup, which is what Full calibration counts as done. */
export const chopperReady = (s: ChopperStatus) => s.motors.length > 0 && s.motors.every((m) => m.state === 'tuned' || m.state === 'kept')

/** Verification compares saved registers with previous ones, so it applies only to a tuned motor. */
export const canVerify = (s: ChopperStatus) => s.motors.some((m) => m.state === 'tuned')
/** Restore puts back the registers from before the last save, so it applies once something was saved. */
export const canRestore = (s: ChopperStatus) => s.motors.some((m) => m.state === 'tuned' || m.state === 'changed')
/** Stock applies where a motor isn't on its stock registers. */
export const canStock = (s: ChopperStatus) => s.motors.some((m) => m.state != null && m.state !== 'stock')

/** About 25 minutes a motor at most for a tune, about 5 for a verification. */
export const TUNE_MINUTES_PER_MOTOR = 25
export const VERIFY_MINUTES_PER_MOTOR = 5
export const tuneMinutes = (s: ChopperStatus) => TUNE_MINUTES_PER_MOTOR * Math.max(1, s.motors.length)
export const verifyMinutes = (s: ChopperStatus) => VERIFY_MINUTES_PER_MOTOR * Math.max(1, s.motors.filter((m) => m.state === 'tuned').length)

// ---------------------------------------------------------------- commands

export const CHOPPER_COMMANDS = {
  calibrate: 'VO_CHOPPER_TUNING_CALIBRATE',
  verify: 'VO_CHOPPER_TUNING_VERIFY',
  restore: 'VO_CHOPPER_TUNING_RESTORE',
  stock: 'VO_CHOPPER_TUNING_RESTORE STOCK=1',
} as const

/**
 * Klipper's webhook vo_chopper_tuning/stop, which stops a session after its current stroke. A running session holds
 * the G-code mutex, so VO_CHOPPER_TUNING_STOP would wait for it to end; the webhook doesn't.
 */
export const CHOPPER_STOP_METHOD = 'printer.vo_chopper_tuning.stop'

// ---------------------------------------------------------------- progress.json

export type ScanCurve = { speeds: number[]; magnitude: number[]; smoothed: number[]; peak: number | null; checkpoints: number[] }
export type Candidate = { registers: Registers | null; mean: number; score: number; audible: boolean; clicks: number; chopKhz: number | null; start: number | null }
export type ChopperProgress = {
  session: string
  mode: 'tune' | 'verify'
  done: number
  total: number
  etaS: number | null
  current: { motor: string; stage: ChopperStage | null; speed: number | null; dir: 1 | -1 | null; registers: Registers | null } | null
  motors: { name: string; scan: ScanCurve | null; candidates: Candidate[]; best: { registers: Registers | null; score: number } | null }[]
}

function parseScan(v: Json): ScanCurve | null {
  if (!isRecord(v)) return null
  const speeds = nums(v.speeds)
  if (!speeds.length) return null
  return { speeds, magnitude: nums(v.magnitude), smoothed: nums(v.smoothed), peak: num(v.peak), checkpoints: nums(v.checkpoints).filter(Number.isFinite) }
}

function parseCandidates(v: Json): Candidate[] {
  if (!Array.isArray(v)) return []
  return v.flatMap((item: unknown) => {
    const c = record(item)
    const score = num(c.score)
    if (score == null) return []
    return [{ registers: parseRegisters(c.registers), mean: num(c.mean) ?? score, score, audible: c.audible === true, clicks: num(c.clicks) ?? 0, chopKhz: num(c.chop_khz), start: num(c.start) }]
  })
}

export function parseChopperProgress(raw: Json): ChopperProgress | null {
  if (!isRecord(raw) || raw.format !== 'vo-chopper-tuning-progress') return null
  const c = record(raw.current)
  const motor = str(c.motor)
  const scan = record(raw.scan)
  const cands = record(raw.candidates)
  const best = record(raw.best)
  const names = [...new Set([...Object.keys(scan), ...Object.keys(cands), ...(motor ? [motor] : [])])].sort()
  return {
    session: str(raw.session) ?? '',
    mode: raw.mode === 'verify' ? 'verify' : 'tune',
    done: num(raw.done) ?? 0,
    total: num(raw.total) ?? 0,
    etaS: num(raw.eta_s),
    current: motor ? { motor, stage: stageOf(c.stage), speed: num(c.speed), dir: dirOf(c.dir), registers: parseRegisters(c.registers) } : null,
    motors: names.map((name) => {
      const b = record(best[name])
      const score = num(b.score)
      return { name, scan: parseScan(scan[name]), candidates: parseCandidates(cands[name]), best: score != null ? { registers: parseRegisters(b.registers), score } : null }
    }),
  }
}

// ---------------------------------------------------------------- reports

export type Trend = 'lower' | 'higher' | 'inconclusive' | 'near_noise_floor'
export type VerifyPoint = { speed: number; dir: 1 | -1; previous: number; registers: number; changePct: number; rounds: number[]; trend: Trend }
export type VerifyPart = { registers: Registers | null; previous: Registers | null; verdict: 'lower' | 'higher' | 'inconclusive' | null; points: VerifyPoint[] }
export type FinalRound = { round: number; current: { fwd: number; rev: number }; tuned: { fwd: number; rev: number } }
export type Final = { rounds: FinalRound[]; lower: { fwd: number; rev: number }; ratio: number | null }
export type Outcome = 'saved' | 'kept' | 'no_peak'
export type TuneMotor = {
  name: string
  before: Registers | null
  after: Registers | null
  outcome: Outcome | null
  why: string | null
  scan: (ScanCurve & { loudest: number | null; skipped: { speed: number; reason: string }[] }) | null
  candidates: Candidate[]
  final: Final | null
  verify: VerifyPart | null
}
type ReportBase = { session: string; finished: string | null; summary: string[]; warnings: string[]; rest: { median: number; p95: number } | null }
export type TuneReport = ReportBase & { kind: 'tune'; motors: TuneMotor[] }
export type VerifyMotor = VerifyPart & { name: string }
export type VerifyReport = ReportBase & { kind: 'verify'; motors: VerifyMotor[] }
export type ChopperReport = TuneReport | VerifyReport

const TRENDS: readonly Trend[] = ['lower', 'higher', 'inconclusive', 'near_noise_floor']

function parseVerifyPart(v: Json): VerifyPart | null {
  if (!isRecord(v)) return null
  const points: VerifyPoint[] = Array.isArray(v.points)
    ? v.points.flatMap((item: unknown) => {
        const p = record(item)
        const speed = num(p.speed)
        const dir = dirOf(p.dir)
        const change = num(p.change_pct)
        if (speed == null || !dir || change == null) return []
        const trend = (TRENDS as readonly unknown[]).includes(p.trend) ? (p.trend as Trend) : 'inconclusive'
        return [{ speed, dir, previous: num(p.previous) ?? NaN, registers: num(p.registers) ?? NaN, changePct: change, rounds: nums(p.rounds).filter(Number.isFinite), trend }]
      })
    : []
  const verdict = v.verdict === 'lower' || v.verdict === 'higher' || v.verdict === 'inconclusive' ? v.verdict : null
  return { registers: parseRegisters(v.registers), previous: parseRegisters(v.previous), verdict, points }
}

function parseFinal(v: Json): Final | null {
  if (!isRecord(v) || !Array.isArray(v.rounds)) return null
  const pair = (x: Json) => {
    const r = record(x)
    const fwd = num(r.fwd)
    const rev = num(r.rev)
    return fwd != null && rev != null ? { fwd, rev } : null
  }
  const rounds: FinalRound[] = v.rounds.flatMap((item: unknown, i: number) => {
    const r = record(item)
    const current = pair(r.current)
    const tuned = pair(r.tuned)
    return current && tuned ? [{ round: num(r.round) ?? i + 1, current, tuned }] : []
  })
  const lower = record(v.lower)
  return { rounds, lower: { fwd: num(lower.fwd) ?? 0, rev: num(lower.rev) ?? 0 }, ratio: num(v.ratio) }
}

function parseTuneMotor(name: string, m: Obj): TuneMotor {
  const scan = parseScan(m.scan)
  const s = record(m.scan)
  const skipped = Array.isArray(s.skipped)
    ? s.skipped.flatMap((x: unknown) => {
        const r = record(x)
        const speed = num(r.speed)
        return speed != null ? [{ speed, reason: str(r.reason) ?? '' }] : []
      })
    : []
  const outcome = m.outcome === 'saved' || m.outcome === 'kept' || m.outcome === 'no_peak' ? m.outcome : null
  return {
    name,
    before: parseRegisters(m.before),
    after: parseRegisters(m.after),
    outcome,
    why: str(m.why),
    scan: scan ? { ...scan, loudest: num(s.loudest), skipped } : null,
    candidates: parseCandidates(m.candidates),
    final: parseFinal(m.final),
    verify: parseVerifyPart(m.verify),
  }
}

export function parseChopperReport(raw: Json): ChopperReport | null {
  if (!isRecord(raw) || !isRecord(raw.motors)) return null
  const rest = record(raw.rest)
  const median = num(rest.median)
  const p95 = num(rest.p95)
  const base: ReportBase = {
    session: str(raw.session) ?? '',
    finished: str(raw.finished),
    summary: strings(raw.summary),
    warnings: strings(raw.warnings),
    rest: median != null && p95 != null ? { median, p95 } : null,
  }
  const entries = Object.entries(raw.motors)
    .flatMap(([name, m]) => (isRecord(m) ? [[name, m] as const] : []))
    .sort(([a], [b]) => a.localeCompare(b))
  if (raw.format === 'vo-chopper-tuning-tune') return { kind: 'tune', ...base, motors: entries.map(([n, m]) => parseTuneMotor(n, m)) }
  if (raw.format === 'vo-chopper-tuning-verify')
    return { kind: 'verify', ...base, motors: entries.flatMap(([n, m]) => {
      const part = parseVerifyPart(m)
      return part ? [{ name: n, ...part }] : []
    }) }
  return null
}

/** The candidate with the lowest score, the first of equals as the search takes it; -1 for none. */
export function winnerIndex(candidates: Candidate[]): number {
  let best = -1
  for (let i = 0; i < candidates.length; i++) if (best < 0 || candidates[i].score < candidates[best].score) best = i
  return best
}

// ---------------------------------------------------------------- report files

export type ChopperReportEntry = { kind: 'tune' | 'verify'; filename: string; path: string; time: number; session: string }

/** The folder's reports, newest first; progress.json and registers.json are left out. */
export function chopperReportEntries(files: { filename: string; modified: number }[]): ChopperReportEntry[] {
  return files
    .flatMap((f) => {
      const m = /^(tune|verify)-(.+)\.json$/.exec(f.filename)
      if (!m) return []
      const session = m[2]
      return [{ kind: m[1] as 'tune' | 'verify', filename: f.filename, path: `${CHOPPER_FOLDER}/${f.filename}`, time: sessionTime(session) ?? f.modified * 1000, session }]
    })
    .sort((a, b) => b.time - a.time || b.filename.localeCompare(a.filename))
}
