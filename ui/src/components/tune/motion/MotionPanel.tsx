// Tune → Motion (mockup C): a dark instrument panel with the tool rail and the inspector. Its main area is the live
// accelerometer on Live and while a tool runs, and otherwise the picked tool's opened run. Tune's Motion tab renders it.
import { lazy, memo, Suspense, useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { Download, Trash2, X } from 'lucide-react'
import { confirm, Loading, Spinner, Notice, confirmDelete } from '../../ui'
import { attempt } from '../../toast'
import { send } from '../../control/common'
import { useObject, usePrinter } from '../../../state/printer'
import { fmtDateTime } from '../bed-soak-format'
import { usePrinterFlags } from '../common'
import { ShakeTuneResultView } from '../ShakeTuneResults'
import { holdCommand, parseResultFilename, resultRuns, resultTool, shakeTuneStatus, type ShakeTuneTool } from '../shaketune'
import { phaseStatus } from '../phase-correction'
import { chopperStatus } from '../chopper-tuning'
import { useLiveAccel } from './useLiveAccel'
import { FrameLoop } from './frame-loop'
import { Scope, type HudSource } from './Scope'
import { TOOL_ICONS, ToolRail, toolName } from './ToolRail'
import { defaultOptions, LiveInspector, MovesBody, ToolInspector, type HoldControl, type ToolOptions } from './Inspector'
import { holdBlock, holdRange, isMotionTool, sweeps, type MotionPick } from './motion-tools'
import { measurementText, useRunProgress, type RunPlan } from './run-progress'
import { deleteResult, resultUrl, useResult, useResults } from './results'
import { ResultScreen } from './ResultScreen'
import { TuneCamera } from '../TuneCamera'
import './motion.css'

// Phase correction's code loads only when it's picked.
const PhaseTool = lazy(() => import('./PhaseTool'))
const ChopperTool = lazy(() => import('./ChopperTool'))
import { t, type MessageKey } from '../../../i18n'

/** `phase` and `chopper`: the printer's X/Y drivers can use phase correction and chopper tuning, so the rail lists them. */
export function MotionPanel({ phase = false, chopper = false }: { phase?: boolean; chopper?: boolean }) {
  const status = shakeTuneStatus(useObject('vo_shaketune'))
  const flags = usePrinterFlags()
  // Only the state: the rest of the job (its progress, its time) changes all print long.
  const jobState = usePrinter((s) => s.status.print_stats?.state as string | undefined)
  const [starting, setStarting] = useState(false)
  const holding = !!status.hold || starting
  const [tool, setTool] = useState<MotionPick>('live')
  const running = status.active && status.tool ? status.tool : null
  // The live view shows on Live and while a tool runs or a frequency is held; otherwise its stream stays closed.
  const showScope = tool === 'live' || !!running || holding
  const live = useLiveAccel({ printing: flags.printing, holding, shown: showScope })
  const [loop] = useState(() => new FrameLoop())
  useEffect(() => {
    loop.start()
    return () => loop.stop()
  }, [loop])

  const settings = usePrinter((s) => s.settings)
  const rt = settings.resonance_tester as Record<string, unknown> | undefined
  const chip = typeof rt?.accel_chip === 'string' ? rt.accel_chip : null
  const [opened, setOpened] = useState<string | null>(null)
  const defaults = useMemo(() => defaultOptions(rt), [rt])
  const [options, setOptions] = useState<ToolOptions>(defaults)
  // Klipper's settings can arrive after the panel opens. Sweep fields still at a default then follow the printer's.
  const shownDefaults = useRef(defaults)
  useEffect(() => {
    const was = shownDefaults.current
    shownDefaults.current = defaults
    if (was === defaults) return
    setOptions((o) => ({
      ...o,
      freqStart: o.freqStart === was.freqStart ? defaults.freqStart : o.freqStart,
      freqEnd: o.freqEnd === was.freqEnd ? defaults.freqEnd : o.freqEnd,
      accelPerHz: o.accelPerHz === was.accelPerHz ? defaults.accelPerHz : o.accelPerHz,
    }))
  }, [defaults])
  const [plan, setPlan] = useState<RunPlan | null>(null)
  const progress = useRunProgress(status, live.data, plan)

  // ---- hold ----
  const range = holdRange(rt?.max_freq)
  const [holdAxis, setHoldAxis] = useState<'x' | 'y'>('x')
  const [holdFreq, setHoldFreq] = useState(42)
  const paused = jobState === 'paused'
  const block = holdBlock({ printing: flags.printing && !paused, paused, busy: flags.busy && !holding, running: !!running, homed: flags.homed, streaming: live.state === 'streaming' })
  const lastSent = useRef(0)
  const pendingSend = useRef<ReturnType<typeof setTimeout> | undefined>(undefined)
  const sendTarget = (axis: 'x' | 'y', freq: number) => {
    // The slider moves the hold at most ten times a second; the last position is always sent.
    clearTimeout(pendingSend.current)
    const wait = 100 - (Date.now() - lastSent.current)
    const go = () => {
      lastSent.current = Date.now()
      live.hold(axis, freq)
    }
    if (wait <= 0) go()
    else pendingSend.current = setTimeout(go, wait)
  }
  const hold: HoldControl = {
    axis: holdAxis,
    freq: holdFreq,
    min: range.min,
    max: range.max,
    holding,
    remaining: status.hold?.remaining ?? null,
    block,
    setAxis: (a) => {
      setHoldAxis(a)
      if (holding) sendTarget(a, holdFreq)
    },
    setFreq: (f) => {
      setHoldFreq(f)
      if (holding) sendTarget(holdAxis, f)
    },
    start: async () => {
      const axis = holdAxis.toUpperCase()
      const ok = await confirm({
        title: t('motion.live.hold_title', { axis }),
        body: (
          <MovesBody>
            <p className="m-0">{t('motion.live.hold_body', { axis, freq: holdFreq.toFixed(1) })}</p>
          </MovesBody>
        ),
        confirm: t('motion.live.hold'),
      })
      if (!ok || !live.hold(holdAxis, holdFreq)) return
      setStarting(true)
      // The command runs until the hold ends; Moonraker answers then.
      send(holdCommand(holdAxis, holdFreq)).finally(() => setStarting(false))
    },
    stop: () => {
      clearTimeout(pendingSend.current)
      live.stopHold()
    },
  }
  useEffect(() => () => clearTimeout(pendingSend.current), [])

  // ---- what the scope tracks ----
  const sweeping = !!running && sweeps(running) && status.phase !== 'analyzing'
  live.data.holdAxis = holding ? (status.hold?.axis ?? holdAxis) : null
  live.data.trackResponse = sweeping || holding
  const tracking = sweeping || holding
  const wasTracking = useRef(false)
  useEffect(() => {
    // A run or hold starts its response afresh, and its end clears it; the result replaces it.
    if (tracking !== wasTracking.current) live.data.clearResponse()
    wasTracking.current = tracking
  }, [tracking, live.data])

  // ---- a run that starts shows its tool; one that ends with a result opens it ----
  const [shownRunning, setShownRunning] = useState<typeof running | undefined>(undefined)
  if (running !== shownRunning) {
    setShownRunning(running)
    if (running && isMotionTool(running)) setTool(running)
  }
  // So does a phase correction measurement.
  const phaseActive = phaseStatus(useObject('vo_phase_correction')).active
  const [shownPhase, setShownPhase] = useState<[typeof phase, boolean] | null>(null)
  if (shownPhase?.[0] !== phase || shownPhase?.[1] !== phaseActive) {
    setShownPhase([phase, phaseActive])
    if (phase && phaseActive) setTool('phase')
  }
  // And a chopper tuning session.
  const chopperActive = chopperStatus(useObject('vo_chopper_tuning')).active
  const [shownChopper, setShownChopper] = useState<[typeof chopper, boolean] | null>(null)
  if (shownChopper?.[0] !== chopper || shownChopper?.[1] !== chopperActive) {
    setShownChopper([chopper, chopperActive])
    if (chopper && chopperActive) setTool('chopper')
  }
  // A run started while the live view was paused streams it again, as vo-status does for a viewer still connected.
  const resumeLive = live.resume
  useEffect(() => {
    if (running && live.state === 'idle') resumeLive()
  }, [running, live.state, resumeLive])
  const seen = useRef<string | null | undefined>(undefined)
  useEffect(() => {
    const last = status.lastResult
    if (seen.current === undefined) {
      seen.current = last
      return
    }
    if (last && last !== seen.current && !status.active) {
      const tl = resultTool(last)
      if (tl && isMotionTool(tl)) setTool(tl)
      setOpened(last)
    }
    seen.current = last
  }, [status.lastResult, status.active])

  // A tool's screen shows the run opened from its list, or its newest.
  const shakeTool = tool === 'live' || tool === 'phase' || tool === 'chopper' ? null : tool
  const { entries } = useResults(shakeTool ?? 'static_freq')
  const runs = useMemo(() => (shakeTool ? resultRuns(entries) : []), [shakeTool, entries])
  const shownRun = (opened && runs.find((r) => r.entries.some((e) => e.path === opened))) || runs[0] || null

  const closeResult = useCallback(() => setOpened(null), [])

  const select = (id: MotionPick) => {
    setTool(id)
    setOpened((o) => (o && resultTool(o) === id ? o : null))
  }

  // ---- labels ----
  const state = live.state
  const streaming = state === 'streaming'
  let tag = t('motion.mode.live')
  let tagMuted = false
  if (!streaming) {
    tag = t(`motion.mode.${state === 'hidden' ? 'connecting' : state}` as MessageKey)
    tagMuted = true
  } else if (running) tag = status.phase === 'analyzing' ? t('motion.mode.analyzing') : running === 'input_shaper' ? t('motion.mode.calibrating') : t('motion.mode.measuring')
  else if (holding) tag = t('motion.mode.holding')
  else if (live.tap?.state === 'armed' || live.tap?.state === 'recording') tag = t('motion.mode.tap')

  let hud: HudSource = { label: t('motion.scope.strongest'), freq: 'peak' }
  if (sweeping && progress?.freq != null) {
    const m = progress.measurement
    hud = { label: m?.kind === 'axis' || m?.kind === 'belt' ? measurementText(m) : t('motion.mode.measuring'), freq: 'excitation' }
  }
  else if (holding) hud = { label: t('motion.scope.holding', { axis: (status.hold?.axis ?? holdAxis).toUpperCase() }), freq: status.hold?.freq ?? holdFreq }

  const strongest = live.peaks.reduce<(typeof live.peaks)[number] | null>((b, p) => (!b || p.power > b.power ? p : b), null)
  const liveValue = !showScope ? '' : !streaming ? tag : holding ? t('motion.scope.holding_at', { axis: holdAxis.toUpperCase(), freq: (status.hold?.freq ?? holdFreq).toFixed(1) }) : strongest ? t('motion.rail.strongest', { freq: strongest.freq.toFixed(1), axis: strongest.axis.toUpperCase() }) : '—'
  const railRunning = running && isMotionTool(running) && progress ? { tool: running, text: [progress.what, progress.detail].filter(Boolean).join(' · ') } : null

  const veil = streaming || state === 'hidden' ? null : <Veil state={state} reason={live.reason} onResume={live.resume} />
  const runBlock = flags.printing ? t('motion.block.printing') : running ? t('motion.block.running') : flags.busy ? t('motion.block.busy') : null

  return (
    <div className="grid min-w-0 gap-3.5">
      <div className="motion dark">
        <ToolRail tool={tool} onSelect={select} live={liveValue} running={railRunning} phase={phase} chopper={chopper} />
        {tool === 'phase' || tool === 'chopper' ? (
          <Suspense fallback={<Loading className="motion-screen py-16" />}>
            {tool === 'phase' ? <PhaseTool /> : <ChopperTool />}
          </Suspense>
        ) : (
          <>
            {showScope ? (
              <Scope live={live} loop={loop} tag={tag} tagMuted={tagMuted} chip={chip} hud={hud} fmax={200} showResponse={tracking} veil={veil} />
            ) : (
              <ResultScreen tool={tool} run={shownRun} busy={flags.busy || status.active} shapers={status.shapers} onDeleted={closeResult} />
            )}
            <div className="motion-insp">
              <TuneCamera />
              {tool === 'live' ? (
                <LiveInspector live={live} loop={loop} hold={hold} tapBlock={!streaming ? t('motion.block.offline') : holding || running ? t('motion.block.running') : null} opened={opened} onOpen={setOpened} />
              ) : (
                <ToolInspector
                  tool={tool}
                  status={status}
                  progress={progress}
                  options={options}
                  defaults={defaults}
                  setOptions={setOptions}
                  block={runBlock}
                  homed={flags.homed}
                  runs={runs}
                  shown={shownRun?.key ?? null}
                  onOpen={setOpened}
                  onRun={setPlan}
                />
              )}
            </div>
          </>
        )}
      </div>
      {tool === 'live' && opened && <OpenedResult path={opened} onClose={closeResult} />}
    </div>
  )
}

function Veil({ state, reason, onResume }: { state: string; reason: string | null; onResume: () => boolean }) {
  if (state === 'connecting' || state === 'offline')
    return (
      <div>
        <Spinner size={18} />
        <span className="t">{state === 'offline' ? t('motion.veil.reconnecting') : t('motion.veil.connecting')}</span>
      </div>
    )
  if (state === 'idle')
    return (
      <div>
        <span className="t">{t('motion.veil.paused')}</span>
        <button type="button" className="btn btn-primary" onClick={onResume}>
          {t('motion.veil.resume')}
        </button>
      </div>
    )
  if (state === 'printing')
    return (
      <div>
        <span className="t">{t('motion.veil.printing')}</span>
        {reason && <span className="r">{reason}</span>}
      </div>
    )
  return (
    <div>
      <span className="t">{t('motion.veil.unavailable')}</span>
      {reason && <span className="r">{reason}</span>}
    </div>
  )
}

/** A result opened from Live (Shake's saved excitations), under the panel. It renders again only when its own props
 * change, not with every live update above it. */
const OpenedResult = memo(function OpenedResult({ path, onClose }: { path: string; onClose: () => void }) {
  const state = useResult(path)
  const tool = (state?.result?.tool ?? resultTool(path)) as ShakeTuneTool | null
  const filename = path.split('/').pop() ?? path
  const { time, label } = parseResultFilename(filename)
  const remove = async () => {
    if (await confirmDelete(t('tune.shaketune.delete_title'), t('tune.shaketune.delete_body', { name: filename }))) {
      await attempt(() => deleteResult(path))
      onClose()
    }
  }
  const title = tool ? (isMotionTool(tool) ? toolName(tool) : t(`tune.shaketune.tool.${tool}` as MessageKey)) : ''
  return (
    <section id="motion-result" className="card motion-fade scroll-mt-4">
      <div className="card-title">
        {tool && (isMotionTool(tool) ? TOOL_ICONS[tool] : tool === 'static_freq' ? TOOL_ICONS.live : null)}
        {label ? t('motion.result.title', { tool: title, label }) : title}
        <span className="aside flex items-center gap-1">
          {time != null && <span className="mr-1">{fmtDateTime(time / 1000)}</span>}
          <a className="iconbtn" href={resultUrl(path)} download={filename} title={t('common.download')} aria-label={t('tune.shaketune.download_named', { name: filename })}>
            <Download size={16} />
          </a>
          <button type="button" className="iconbtn" title={t('common.delete')} aria-label={t('common.delete_named', { name: filename })} onClick={remove}>
            <Trash2 size={16} />
          </button>
          <button type="button" className="iconbtn" title={t('common.close')} aria-label={t('common.close')} onClick={onClose}>
            <X size={16} />
          </button>
        </span>
      </div>
      {!state ? <Spinner /> : state.error ? <Notice tone="warn" className="mt-3">{state.error}</Notice> : state.result ? <ShakeTuneResultView result={state.result} /> : null}
    </section>
  )
})
