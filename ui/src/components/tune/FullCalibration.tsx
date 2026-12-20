import { useMemo, type ReactNode } from 'react'
import { ArrowDownToLine, AudioWaveform, CircleCheck, Grid3x3, LoaderCircle, SlidersHorizontal, Waves } from 'lucide-react'
import { Card, confirm, Notice } from '../ui'
import { t } from '../../i18n'
import { href } from '../../lib/router'
import { errorText } from '../../lib/browser'
import { createStore, useStore } from '../../lib/store'
import { printer, runGcode, useObject, usePrinter } from '../../state/printer'
import { toast } from '../toast'
import { whileHoming } from '../control/common'
import { phaseStatus } from './phase-correction'
import { chopperStatus } from './chopper-tuning'
import { progressLine } from './motion/chopper-text'
import { resultRuns, shakeTuneStatus } from './shaketune'
import { useResults, useRunResults } from './motion/results'
import { consoleLines } from './calibrate'
import { meshColor } from './mesh'
import { bedScript, calibrationBlock, CHOPPER_SCRIPT, meshLayout, meshPoints, motorSteps, PHASE_SCRIPT, phaseStaleAfterChopper, phaseWaitsFor, savedMesh, savedShaper, SHAPER_SCRIPT, shaperSweep, shaperTiles, shaperWarningActive, stepDone, type CalibrationStep } from './full-calibration'

type Operation = CalibrationStep
type BedResult = 'not-run' | 'confirmed' | 'unconfirmed'
type Progress = {
  shaperDone: boolean
  chopperDone: boolean
  phaseDone: boolean
  bedResult: BedResult
  active: Operation | 'confirming' | null
  homing: boolean
  /** The last console line before this page's input shaper run started, so only its sweep shows. */
  shaperFrom: number | null
  /** The last console line before this page's bed mesh started, so only its probes draw. */
  bedFrom: number | null
  error: string | null
}

// The command survives navigating between Tune tabs. Only a browser reload loses this transient state.
const progress = createStore<Progress>({ shaperDone: false, chopperDone: false, phaseDone: false, bedResult: 'not-run', active: null, homing: false, shaperFrom: null, bedFrom: null, error: null })
let interrupted = false
printer.subscribe(() => {
  const state = printer.get()
  const active = progress.get().active
  if (active && active !== 'confirming' && (state.conn !== 'open' || state.klippy !== 'ready')) interrupted = true
})

const script = (step: Operation) => (step === 'shaper' ? SHAPER_SCRIPT : step === 'chopper' ? CHOPPER_SCRIPT : step === 'phase' ? PHASE_SCRIPT : bedScript(printer.get().commands, 'z_tilt' in printer.get().status))
const homed = () => printer.get().status.toolhead?.homed_axes === 'xyz'

async function run(step: Operation, allowed: () => boolean) {
  const blocked = () => !!calibrationBlock(printer.get(), step === 'shaper') || !allowed()
  if (progress.get().active || blocked()) return
  progress.set((s) => ({ ...s, active: 'confirming' }))
  const ok = await confirm({ title: t(`tune.full.${step}_confirm_title`), body: t(`tune.full.${step}_confirm`), confirm: t('tune.full.start') })
  if (!ok || blocked()) {
    progress.set((s) => ({ ...s, active: null }))
    return
  }
  interrupted = false
  const lastLine = printer.get().console.at(-1)?.id ?? 0
  progress.set((s) => ({ ...s, active: step, error: null, bedResult: step === 'bed' ? 'not-run' : s.bedResult, shaperFrom: step === 'shaper' ? lastLine : s.shaperFrom, bedFrom: step === 'bed' ? lastLine : s.bedFrom }))
  const lost = () => interrupted || calibrationBlock(printer.get(), false) === 'offline'
  try {
    // Each step homes here first, so Tune's header shows the home running.
    if (!homed()) {
      progress.set((s) => ({ ...s, homing: true }))
      await whileHoming(() => runGcode('G28'))
      progress.set((s) => ({ ...s, homing: false }))
      if (lost()) throw new Error(t('tune.full.not_confirmed'))
    }
    await runGcode(script(step))
    if (lost()) {
      progress.set((s) => step === 'bed' ? { ...s, bedResult: 'unconfirmed' } : { ...s, error: t('tune.full.not_confirmed') })
    } else {
      progress.set((s) => (step === 'bed' ? { ...s, bedResult: 'confirmed' } : stepDone(s, step)))
    }
  } catch (cause) {
    toast(errorText(cause), 'error')
    progress.set((s) => step === 'bed' ? { ...s, bedResult: 'unconfirmed', error: errorText(cause) } : { ...s, error: errorText(cause) })
  } finally {
    progress.set((s) => ({ ...s, active: null, homing: false }))
  }
}

type StepState = { tone: 'done' | 'running' | 'todo' | 'warn'; label: string }

function Step({ n, title, icon, detail, state, tag, children }: { n: number; title: string; icon: ReactNode; detail: string; state: StepState; tag?: string; children?: ReactNode }) {
  const tone = { done: 'tone-good', running: 'tone-info', todo: 'tone-muted', warn: 'tone-warn' }[state.tone]
  const badge = state.label && (
    <span role="status" aria-live="polite" className={`pill inline-flex items-center gap-1 ${tone}`}>
      {state.tone === 'done' && <CircleCheck size={13} />}
      {state.tone === 'running' && <LoaderCircle size={13} className="animate-spin" />}
      {state.label}
    </span>
  )
  const aside = tag ? <span className="inline-flex flex-wrap items-center justify-end gap-1.5"><span className="pill tone-info">{tag}</span>{badge}</span> : badge
  return (
    <Card title={`${n}. ${title}`} icon={icon} aside={aside} className={state.tone === 'done' ? 'shadow-[inset_0_0_0_1.5px_var(--green)]' : ''}>
      <div className="grid gap-3">
        <p className="m-0 text-ink-2">{detail}</p>
        {children}
      </div>
    </Card>
  )
}

/** Each axis's input shaper in use, with how much vibration it removes from the newest calibration that chose it. */
function ShaperResults() {
  const inUse = shakeTuneStatus(useObject('vo_shaketune')).shapers
  const { entries } = useResults('input_shaper')
  const run = useMemo(() => resultRuns(entries)[0], [entries])
  const state = useRunResults(run?.entries.map((e) => e.path) ?? [])
  const axes = shaperTiles(inUse, state?.results ?? [])
  if (!axes.length) return null
  return (
    <div className="grid gap-2 sm:grid-cols-2">
      {axes.map((a) => (
        <div key={a.axis} className="tile grid gap-1">
          <span className="text-[12px] font-semibold text-ink-3">{a.axis.toUpperCase()}</span>
          {a.cut != null && <span className="text-[22px] leading-tight font-bold text-ink">{t('tune.full.shaper_cut', { pct: a.cut.toFixed(1) })}</span>}
          <span className="text-[12.5px] text-ink-2">
            {t('tune.full.shaper_used', { type: a.type.toUpperCase(), freq: a.freq.toFixed(1) })}
            {a.maxAccel != null && ` ${t('tune.full.shaper_accel', { accel: Math.round(a.maxAccel / 100) * 100 })}`}
          </span>
        </div>
      ))}
    </div>
  )
}

/** The axis and frequency the input shaper sweep has reached, as the VO screen shows them. */
function Sweep({ from }: { from: number }) {
  const lines = usePrinter((state) => state.console)
  const sweep = useMemo(() => shaperSweep(consoleLines(lines.filter((l) => l.id > from && l.kind === 'response'))), [lines, from])
  return sweep ? <p className="m-0 text-lg font-bold text-accent-ink tabular-nums">{t('tune.full.sweep', sweep)}</p> : null
}

/** The mesh's points, filled in with their height as Klipper probes each one, X0 Y0 at the front left. */
function MeshPoints({ from }: { from: number }) {
  const lines = usePrinter((state) => state.console)
  const settings = usePrinter((state) => state.settings.bed_mesh) as Record<string, unknown> | undefined
  const layout = useMemo(() => meshLayout(settings), [settings])
  const points = useMemo(() => meshPoints(consoleLines(lines.filter((l) => l.id > from && l.kind === 'response'))), [lines, from])
  if (!layout) return null
  const [nx, ny] = layout.count
  const total = nx * ny
  const step = [(layout.max[0] - layout.min[0]) / (nx - 1), (layout.max[1] - layout.min[1]) / (ny - 1)]
  const cells = new Map<string, number>()
  for (const p of points) {
    const col = Math.round((p.x - layout.min[0]) / step[0])
    const row = Math.round((p.y - layout.min[1]) / step[1])
    if (col >= 0 && col < nx && row >= 0 && row < ny) cells.set(`${col},${row}`, p.z)
  }
  const zs = [...cells.values()]
  const zMin = Math.min(...zs)
  const zMax = Math.max(...zs)
  const gap = 28
  const w = (nx - 1) * gap + gap
  const h = (ny - 1) * gap + gap
  return (
    <div className="grid justify-items-center gap-2 rounded-lg bg-inset p-3">
      <svg viewBox={`0 0 ${w} ${h}`} className="w-full max-w-[420px]" role="img" aria-label={t('tune.full.points', { done: cells.size, total })}>
        {Array.from({ length: ny }, (_, row) =>
          Array.from({ length: nx }, (_, col) => {
            const z = cells.get(`${col},${row}`)
            const cx = gap / 2 + col * gap
            const cy = h - gap / 2 - row * gap
            return z == null ? (
              <circle key={`${col},${row}`} cx={cx} cy={cy} r={6} fill="none" stroke="var(--line)" strokeWidth={1.5} />
            ) : (
              <circle key={`${col},${row}`} cx={cx} cy={cy} r={9} fill={meshColor(z, zMin, zMax === zMin ? zMin + 0.001 : zMax)}>
                <title>{`X${(layout.min[0] + col * step[0]).toFixed(0)} Y${(layout.min[1] + row * step[1]).toFixed(0)}: ${z.toFixed(3)} mm`}</title>
              </circle>
            )
          }),
        )}
      </svg>
      <span className="text-[12.5px] text-ink-2">
        {t('tune.full.points', { done: cells.size, total })}
        {zs.length > 1 && ` · ${t('tune.full.points_range', { range: (zMax - zMin).toFixed(3) })}`}
      </span>
    </div>
  )
}

const Note = ({ text }: { text: string | null }) => (text ? <p className="m-0 text-[12.5px] text-ink-3">{text}</p> : null)

/** Input shaper, chopper tuning and phase correction where the printer has them, a full bed mesh, then the print Z offset. */
export function FullCalibration({ phase, chopper = false }: { phase: boolean; chopper?: boolean }) {
  const saved = usePrinter(savedShaper)
  const shaperBlock = usePrinter((state) => calibrationBlock(state, true))
  const block = usePrinter((state) => calibrationBlock(state, false))
  const connected = usePrinter((state) => state.conn === 'open' && state.klippy === 'ready')
  const phaseState = phaseStatus(useObject('vo_phase_correction'))
  const chopperState = chopperStatus(useObject('vo_chopper_tuning'))
  const zTilt = usePrinter((state) => 'z_tilt' in state.status)
  const { shaperDone, chopperDone, phaseDone, bedResult, active, homing, shaperFrom, bedFrom, error } = useStore(progress, (state) => state)
  const shaperReady = shaperDone || saved
  const { chopperReady, phaseReady } = motorSteps({ chopper, phase, done: { shaperDone, chopperDone, phaseDone }, chopperStatus: chopperState, phaseStatus: phaseState })
  const phaseWait = phaseWaitsFor(shaperReady)
  const phaseStale = phase && chopper && !phaseReady && phaseStaleAfterChopper(phaseState, chopperState)
  // A saved "default" mesh counts, as a saved shaper does. One this page couldn't confirm still asks for a check.
  const meshSaved = usePrinter(savedMesh)
  const bedReady = bedResult === 'confirmed' || (bedResult === 'not-run' && meshSaved)
  const busy = active !== null || phaseState.active || chopperState.active
  const blockText = (reason: ReturnType<typeof calibrationBlock>) => (!busy && reason ? t(`tune.full.block_${reason}`) : null)
  const running = (step: Operation): StepState | null => (active === step ? { tone: 'running', label: homing ? t('tune.full.homing') : t(`tune.full.${step}_running`) } : null)
  const done: StepState = { tone: 'done', label: t('tune.full.done') }
  const todo = (label: string): StepState => ({ tone: 'todo', label })
  const button = (label: string, onClick: () => void, primary = true) => (
    <button type="button" className={`btn ${primary ? 'btn-primary ' : ''}justify-self-start`} onClick={onClick}>{label}</button>
  )
  let n = 0

  return (
    <div className="grid min-w-0 content-start gap-3.5">
        <Step
          n={++n}
          title={t('tune.full.shaper')}
          icon={<Waves size={14} />}
          detail={t('tune.full.shaper_detail')}
          state={running('shaper') ?? (shaperReady ? done : todo(t('tune.full.not_calibrated')))}
        >
          {active === 'shaper' && !homing && shaperFrom != null && <Sweep from={shaperFrom} />}
          {shaperReady && active !== 'shaper' && <ShaperResults />}
          {!busy && !shaperBlock && button(shaperReady ? t('tune.full.again') : t('tune.full.shaper_start'), () => run('shaper', () => true))}
          <Note text={blockText(shaperBlock)} />
        </Step>
        {chopper && (
          <Step
            n={++n}
            title={t('tune.full.chopper')}
            icon={<SlidersHorizontal size={14} />}
            detail={`${t('tune.full.chopper_detail')} ${t('tune.full.chopper_optional')}`}
            tag={t('tune.full.optional')}
            state={running('chopper') ?? (chopperState.active ? { tone: 'running', label: t('tune.full.chopper_running') } : chopperReady ? done : todo(t('tune.full.not_tuned')))}
          >
            {chopperState.active && <p className="m-0 text-lg font-bold text-accent-ink tabular-nums">{progressLine(chopperState)}</p>}
            {!busy && shaperReady && !block && button(chopperReady ? t('tune.full.chopper_again') : t('tune.full.chopper_start'), () => run('chopper', () => savedShaper(printer.get()) || progress.get().shaperDone), false)}
            <Note text={shaperReady ? blockText(block) : t('tune.full.shaper_first')} />
          </Step>
        )}
        {phase && (
          <Step
            n={++n}
            title={t('tune.full.phase')}
            icon={<AudioWaveform size={14} />}
            detail={t('tune.full.phase_detail')}
            state={running('phase') ?? (phaseState.active ? { tone: 'running', label: t('tune.full.phase_running') } : phaseReady ? done : phaseStale ? { tone: 'warn', label: t('tune.full.again') } : todo(t('tune.full.not_calibrated')))}
          >
            {phaseStale && !phaseState.active && <p className="m-0 font-semibold text-ink">{t('tune.full.phase_after_chopper')}</p>}
            {!busy && !phaseWait && !block && button(phaseReady ? t('tune.full.again') : t('tune.full.phase_start'), () => run('phase', () => (savedShaper(printer.get()) || progress.get().shaperDone)))}
            <Note text={phaseWait ? t(`tune.full.${phaseWait}`) : blockText(block)} />
          </Step>
        )}
        <Step
          n={++n}
          title={t('tune.full.bed')}
          icon={<Grid3x3 size={14} />}
          detail={[...(zTilt ? [t('tune.full.bed_tilt')] : []), t('tune.full.bed_detail'), t(phase ? 'tune.full.bed_order_phase' : 'tune.full.bed_order')].join(' ')}
          state={running('bed') ?? (bedReady ? done : bedResult === 'unconfirmed' ? { tone: 'warn', label: t('tune.full.not_confirmed_short') } : todo(t('tune.full.not_run')))}
        >
          {bedFrom != null && <MeshPoints from={bedFrom} />}
          {bedResult === 'unconfirmed' && <p className="m-0 text-ink-2">{t('tune.full.bed_unconfirmed')}</p>}
          {bedResult === 'unconfirmed' && (
            <div className="grid justify-items-start gap-2">
              <a className="font-semibold text-accent-ink underline" href={href('tune', 'bed')}>{t('tune.full.review_mesh')}</a>
              {connected && <button type="button" className="btn btn-sm" onClick={() => progress.set((s) => ({ ...s, bedResult: 'confirmed' }))}>{t('tune.full.checked_mesh')}</button>}
            </div>
          )}
          {!busy && bedResult !== 'unconfirmed' && shaperReady && phaseReady && !block &&
            button(bedReady ? t('tune.full.bed_again') : t('tune.full.bed_start'), () => run('bed', () => !shaperWarningActive(printer.get())))}
          <Note text={shaperReady && phaseReady ? blockText(block) : null} />
        </Step>
        <Step n={++n} title={t('tune.full.offset')} icon={<ArrowDownToLine size={14} />} detail={t('tune.full.offset_detail')} state={{ tone: 'todo', label: '' }}>
          {!bedReady && <Note text={t('tune.full.bed_first')} />}
          {bedReady && <a className="btn btn-primary justify-self-start" href={href('home')}>{t('tune.full.offset_open')}</a>}
        </Step>
        {error && <Notice tone="warn" icon={false} role="alert">{error}</Notice>}
    </div>
  )
}
