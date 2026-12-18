// Chopper tuning: Valve Oil's vo_chopper_tuning on a Plus 5's TMC2240 X and Y motors (the fake's other plugins model a
// Max 4, whose closed-loop X/Y has no chopper registers, so this one stands in for a printer chopper tuning supports).
// VO_CHOPPER_TUNING_CALIBRATE and _VERIFY run for about 20 and 6 seconds, publish printer.vo_chopper_tuning with the
// motor, stage and progress, rewrite config/vo_chopper_tuning/progress.json after every run as vo-services does, and
// save a report. The reports are the UI's test fixtures (src/components/tune/fixtures/chopper_tuning/). _RESTORE
// [STOCK=1], _STOP and _STATUS answer as the module does, and the webhook printer.vo_chopper_tuning.stop stops a session
// after its current run.
//
// Pick the state with `--chopper-tuning <state>`, or switch at runtime with `VO_CHOPPER_TUNING_STATE NAME=<state>`:
//   tuned        stepper_x tuned and stepper_y kept, two tune reports and a verification there from the start (the default)
//   stock        both motors on the driver's stock registers, no reports
//   changed      stepper_x's registers match no result
//   unsupported  as on a Max 4 or Smart 5: the tool doesn't show
import { readFileSync, readdirSync } from 'node:fs'

const FOLDER = 'vo_chopper_tuning'
const STATES = ['tuned', 'stock', 'changed', 'unsupported']
const MOTORS = ['stepper_x', 'stepper_y']
const STOCK = { tbl: 2, toff: 3, hstrt: 5, hend: 2, tpfd: 4 }
const FIXTURES = new URL('../../src/components/tune/fixtures/chopper_tuning/', import.meta.url)

function fixtures() {
  let names = []
  try {
    names = readdirSync(FIXTURES).filter((n) => n.endsWith('.json'))
  } catch {
    // No fixtures: the commands fail as on a printer without data.
  }
  const all = names.map((n) => JSON.parse(readFileSync(new URL(n, FIXTURES), 'utf8')))
  const of = (format) => all.filter((j) => j?.format === format).sort((a, b) => b.session.localeCompare(a.session))
  return { tunes: of('vo-chopper-tuning-tune'), verifies: of('vo-chopper-tuning-verify') }
}

const sessionDate = (session) => {
  const m = /^(\d{4})(\d{2})(\d{2})-(\d{2})(\d{2})(\d{2})$/.exec(session ?? '')
  return m ? new Date(+m[1], +m[2] - 1, +m[3], +m[4], +m[5], +m[6]) : new Date()
}
const ageOf = (d) => Math.max(0, (Date.now() - d.getTime()) / 86400e3)

export function install(fake) {
  const { set, pushConsole, rpcError, sleep, stamp, printing, homed } = fake
  const fx = fixtures()
  const tune = fx.tunes[0] ?? null
  const verify = fx.verifies[0] ?? null
  let status = {}
  let stopping = false
  const live = {}
  const states = {}
  const publish = (changes) => {
    status = { ...status, ...changes }
    set('vo_chopper_tuning', status)
  }
  const motors = () => Object.fromEntries(MOTORS.map((m) => [m, { state: states[m], registers: { ...live[m] } }]))
  const put = (name, value, ageDays = 0) => fake.putFile('config', `${FOLDER}/${name}`, JSON.stringify(value), ageDays)
  const saveReport = (kind, report, { fixture = false, session: named = null } = {}) => {
    const when = fixture ? sessionDate(report.session) : new Date()
    const session = fixture ? report.session : (named ?? stamp(when))
    const name = `${kind}-${session}.json`
    const finished = fixture && report.finished ? report.finished : when.toISOString().slice(0, 19) + 'Z'
    put(name, { ...report, session, finished }, ageOf(when))
    return `${FOLDER}/${name}`
  }

  function apply(name) {
    if (!STATES.includes(name)) throw rpcError(`VO_CHOPPER_TUNING_STATE NAME= takes ${STATES.join(', ')}`)
    const supported = name !== 'unsupported'
    for (const m of MOTORS) {
      states[m] = 'stock'
      live[m] = { ...STOCK }
    }
    if (name === 'tuned' && tune) {
      for (const m of MOTORS) {
        const r = tune.motors[m]
        states[m] = r?.outcome === 'saved' ? 'tuned' : 'kept'
        if (r?.outcome === 'saved') live[m] = { ...r.after }
      }
    }
    if (name === 'changed') {
      states.stepper_x = 'changed'
      live.stepper_x = { tbl: 1, toff: 4, hstrt: 4, hend: 1, tpfd: 4 }
    }
    status = {
      supported,
      available: supported,
      reason: supported ? null : 'Chopper tuning needs TMC drivers with chopper registers on X and Y. This printer has none.',
      phase: null,
      stage: null,
      motor: null,
      progress: null,
      message: '',
      motors: supported ? motors() : {},
      last_report: null,
      last_error: null,
    }
    if (name === 'tuned') {
      for (const r of fx.tunes) status.last_report = status.last_report ?? saveReport('tune', r, { fixture: true })
      for (const r of fx.verifies) saveReport('verify', r, { fixture: true })
    }
    set('vo_chopper_tuning', status)
  }

  const refuse = () => {
    if (!status.available) throw rpcError(status.reason)
    if (printing()) throw rpcError('Chopper tuning is refused while a print is running or paused.')
  }

  /** A tune's runs from the fixture report: the scan, every candidate, validation, the final rounds and verification. */
  function tuneRuns(report) {
    const runs = []
    for (const [motor, m] of Object.entries(report.motors)) {
      runs.push({ motor, stage: 'rest' })
      for (const [i, speed] of (m.scan?.speeds ?? []).entries()) runs.push({ motor, stage: 'scan', speed, scan: i })
      for (const [i, c] of (m.candidates ?? []).entries()) runs.push({ motor, stage: 'search', speed: m.scan.peak, registers: c.registers, candidate: i })
      for (const v of m.validation ?? []) runs.push({ motor, stage: 'validate', speed: m.scan.peak, registers: v.registers })
      for (const r of m.final?.rounds ?? []) for (const dir of [1, -1]) runs.push({ motor, stage: 'final', speed: m.scan.peak, dir, registers: m.after, round: r.round })
      for (const p of m.verify?.points ?? []) runs.push({ motor, stage: 'verify', speed: p.speed, dir: p.dir, registers: m.after })
    }
    return runs
  }

  async function session(mode, stepper) {
    refuse()
    if (status.phase) throw rpcError('A chopper tuning session is already running.')
    if (!homed()) throw rpcError('Must home axis first: 195.000 195.000 30.000 [0.000]')
    const report = mode === 'tune' ? tune : verify
    if (!report) throw rpcError('The fake has no fixture for this report.')
    if (mode === 'verify' && !MOTORS.some((m) => states[m] === 'tuned')) throw rpcError('Verification needs a tuned motor. Run VO_CHOPPER_TUNING_CALIBRATE first.')
    stopping = false
    const session = stamp(new Date())
    const runs =
      mode === 'tune'
        ? tuneRuns(report).filter((r) => !stepper || r.motor === stepper)
        : Object.entries(report.motors).flatMap(([motor, m]) => m.points.flatMap((p) => [1, 2, 3, 4].map((round) => ({ motor, stage: 'verify', speed: p.speed, dir: p.dir, registers: m.registers, round }))))
    const total = runs.length
    const scan = {}
    const candidates = {}
    const best = {}
    const wait = mode === 'tune' ? 110 : 160
    const progress = (done, current) =>
      put('progress.json', { format: 'vo-chopper-tuning-progress', version: 1, session, mode, done, total, eta_s: Math.round(((total - done) * wait) / 1000) * 8, current, scan, candidates, best })
    set('idle_timeout', { state: 'Printing' })
    publish({ phase: 'moving', stage: runs[0]?.stage ?? null, motor: runs[0]?.motor ?? null, progress: { done: 0, total, eta_s: null }, message: '', last_error: null })
    pushConsole(`// Chopper tuning ${mode === 'tune' ? 'tune' : 'verification'} ${session}: ${total} runs`)
    try {
      for (let i = 0; i < runs.length; i++) {
        const r = runs[i]
        const current = { motor: r.motor, stage: r.stage, speed: r.speed ?? null, dir: r.dir ?? 1, registers: r.registers ?? STOCK }
        progress(i, current)
        const eta = Math.round(((total - i) * wait) / 1000) * 8
        publish({ stage: r.stage, motor: r.motor, progress: { done: i, total, eta_s: eta } })
        await sleep(wait)
        const m = report.motors[r.motor]
        if (r.scan != null) {
          const s = (scan[r.motor] ??= { speeds: [], magnitude: [], peak: null, checkpoints: [] })
          s.speeds.push(m.scan.speeds[r.scan])
          s.magnitude.push(m.scan.magnitude[r.scan])
          if (r.scan === m.scan.speeds.length - 1) {
            s.peak = m.scan.peak
            s.checkpoints = m.scan.checkpoints
            pushConsole(`// ${r.motor}: resonance at ${m.scan.peak ?? '-'} mm/s`)
          }
        }
        if (r.candidate != null) {
          const c = m.candidates[r.candidate]
          ;(candidates[r.motor] ??= []).push({ registers: c.registers, score: c.score, mean: c.mean })
          if (!best[r.motor] || c.score < best[r.motor].score) best[r.motor] = { registers: c.registers, score: c.score }
        }
        if (stopping) throw new Error('Chopper tuning stopped. Nothing was saved, and the motors are back on their registers.')
      }
      progress(total, null)
      publish({ phase: 'analyzing', progress: { done: total, total, eta_s: 0 } })
      await sleep(1000)
      const path = saveReport(mode, report, { session })
      if (mode === 'tune')
        for (const [motor, m] of Object.entries(report.motors)) {
          if (stepper && motor !== stepper) continue
          states[motor] = m.outcome === 'saved' ? 'tuned' : 'kept'
          if (m.outcome === 'saved') live[motor] = { ...m.after }
        }
      for (const line of report.summary ?? []) pushConsole(`// ${line}`)
      publish({ phase: null, stage: null, motor: null, progress: null, message: '', last_report: path, motors: motors() })
    } catch (e) {
      publish({ phase: null, stage: null, motor: null, progress: null, message: '', last_error: e.message })
      throw rpcError(e.message)
    } finally {
      set('idle_timeout', { state: 'Ready' })
    }
  }

  fake.commands({
    VO_CHOPPER_TUNING_CALIBRATE: "Tune the X and Y motors' chopper registers",
    VO_CHOPPER_TUNING_VERIFY: 'Measure the saved chopper registers against the previous ones',
    VO_CHOPPER_TUNING_RESTORE: 'Put back the chopper registers from before the last save, or the stock ones with STOCK=1',
    VO_CHOPPER_TUNING_STOP: 'Stop a chopper tuning session after the current stroke',
    VO_CHOPPER_TUNING_STATUS: "Report each motor's chopper registers",
    VO_CHOPPER_TUNING_STATE: 'Fake Moonraker: switch the chopper tuning scenario',
  })

  fake.gcode(async (C, p) => {
    switch (C) {
      case 'VO_CHOPPER_TUNING_CALIBRATE':
        await session('tune', p.STEPPER ? String(p.STEPPER).toLowerCase() : null)
        return true
      case 'VO_CHOPPER_TUNING_VERIFY':
        await session('verify', null)
        return true
      case 'VO_CHOPPER_TUNING_RESTORE': {
        refuse()
        if (status.phase) throw rpcError('A chopper tuning session is running.')
        const stock = String(p.STOCK ?? '0') === '1'
        for (const m of MOTORS) {
          live[m] = { ...STOCK }
          states[m] = 'stock'
        }
        publish({ motors: motors() })
        pushConsole(`// Chopper registers: ${stock ? 'stock' : 'previous'} registers saved`)
        return true
      }
      case 'VO_CHOPPER_TUNING_STOP':
        if (status.phase) {
          stopping = true
          pushConsole('// Chopper tuning stops after the current stroke')
        }
        return true
      case 'VO_CHOPPER_TUNING_STATUS':
        for (const [m, s] of Object.entries(status.motors ?? {})) pushConsole(`// ${m}: ${s.state}, TBL ${s.registers.tbl} TOFF ${s.registers.toff} HSTRT ${s.registers.hstrt} HEND ${s.registers.hend} TPFD ${s.registers.tpfd}`)
        return true
      case 'VO_CHOPPER_TUNING_STATE':
        apply(String(p.NAME ?? 'tuned').toLowerCase())
        return true
    }
    return false
  })

  // Klipper's webhook, as Moonraker forwards it: a running session holds the G-code mutex, so the tool stops it here.
  fake.handle({
    'printer.vo_chopper_tuning.stop': () => {
      const running = !!status.phase
      if (running) {
        stopping = true
        pushConsole('// Chopper tuning stops after the current stroke')
      }
      return { stopping: running }
    },
  })

  fake.status((s) => {
    s.vo_chopper_tuning = status
  })
  // files.mjs, which writes the reports, installs after this plugin.
  const start = () => (fake.putFile ? apply(fake.args['chopper-tuning'] ?? 'tuned') : setTimeout(start, 10))
  start()
}
