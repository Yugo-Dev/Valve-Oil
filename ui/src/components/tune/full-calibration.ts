import type { PrinterState } from '../../state/printer'
import type { PhaseStatus } from './phase-correction'
import { chopperReady, type ChopperStatus } from './chopper-tuning'
import { hasCommand } from '../../state/klipper-commands'
import { record } from '../../lib/json'
import { usesShaper, type ShakeTuneResult, type ShaperInUse } from './shaketune'

/** Tune → Full calibration shows where the printer has Shake&Tune's input shaper calibration and a bed mesh. */
export function supportsCalibration({ commands }: Pick<PrinterState, 'commands'>) {
  return hasCommand(commands, 'AXES_SHAPER_CALIBRATION') && hasCommand(commands, 'BED_MESH_CALIBRATE')
}

/** These warning IDs come from Valve Oil's printer_warnings Klipper object. */
export const SHAPER_WARNINGS = ['input_shaper_after_thr_firmware', 'input_shaper_uncalibrated', 'input_shaper_off'] as const

export function shaperWarning(id: string) {
  return SHAPER_WARNINGS.some((warning) => warning === id)
}

export function shaperWarningActive(state: PrinterState) {
  const warnings: unknown = state.status.vo_printer_warnings?.warnings
  return Array.isArray(warnings) && warnings.some((item: unknown) =>
    typeof item === 'object' && item !== null && 'id' in item && typeof item.id === 'string' && shaperWarning(item.id),
  )
}

/** A saved input shaper calibration, as vo_macro_status reads it, that no warning says to run again. */
export function savedShaper(state: PrinterState) {
  return record(state.status.vo_macro_status?.input_shaper).saved === true && !shaperWarningActive(state)
}

/** A full bed mesh saved as the profile Full calibration saves, "default". */
export function savedMesh(state: Pick<PrinterState, 'status'>) {
  const profiles: unknown = state.status.bed_mesh?.profiles
  return typeof profiles === 'object' && profiles !== null && 'default' in profiles
}

/** Whether a motor still needs phase correction calibrated: never calibrated, or its driver setup changed since. */
export function phaseNeeded(status: PhaseStatus) {
  return status.motors.some((m) => m.why === 'not calibrated' || m.why === 'setup changed')
}

/** The guide's steps that run a command; the print Z offset is done on Home. */
export type CalibrationStep = 'shaper' | 'chopper' | 'phase' | 'bed'

/** What this page has seen finish since it opened. */
export type StepsDone = { shaperDone: boolean; chopperDone: boolean; phaseDone: boolean }

/**
 * A step this page ran to the end. Chopper tuning can save new registers, which phase correction was measured on, so
 * a phase correction run here before it no longer counts and phase correction shows as needing a run again.
 */
export function stepDone<T extends StepsDone>(s: T, step: CalibrationStep): T {
  if (step === 'shaper') return { ...s, shaperDone: true }
  if (step === 'chopper') return { ...s, chopperDone: true, phaseDone: false }
  if (step === 'phase') return { ...s, phaseDone: true }
  return s
}

/**
 * Whether chopper tuning and phase correction count as done: run here, or the printer's status says so (every motor's
 * chopper tuned or kept, no motor needing phase correction). A step the printer doesn't have counts as done. Chopper
 * tuning is optional, so nothing waits for it. A save it makes holds the later steps back only through phase
 * correction, whose motors then show their setup changed.
 */
export function motorSteps(o: { chopper: boolean; phase: boolean; done: StepsDone; chopperStatus: ChopperStatus; phaseStatus: PhaseStatus }) {
  return {
    chopperReady: !o.chopper || o.done.chopperDone || chopperReady(o.chopperStatus),
    phaseReady: !o.phase || o.done.phaseDone || !phaseNeeded(o.phaseStatus),
  }
}

/** Whether phase correction needs calibrating again because chopper tuning saved new registers for a motor. */
export function phaseStaleAfterChopper(phase: PhaseStatus, chopper: ChopperStatus) {
  return phase.motors.some((m) => m.why === 'setup changed') && chopper.motors.some((m) => m.state === 'tuned')
}

/** Why phase correction can't start yet: input shaper first. */
export function phaseWaitsFor(shaperReady: boolean): 'shaper_first' | null {
  return shaperReady ? null : 'shaper_first'
}

/** A pending save is not ours to silently write along with a new calibration. */
export function calibrationBlock(state: PrinterState, heaterTargetsMustBeZero: boolean): 'offline' | 'printing' | 'busy' | 'heating' | 'pending' | null {
  if (state.conn !== 'open' || state.klippy !== 'ready') return 'offline'
  const printState = state.status.print_stats?.state
  if (printState === 'printing' || printState === 'paused') return 'printing'
  if (state.status.idle_timeout?.state === 'Printing') return 'busy'
  if (state.status.configfile?.save_config_pending) return 'pending'
  if (
    heaterTargetsMustBeZero &&
    Object.entries(state.status).some(([name, value]) =>
      (name === 'extruder' || name.startsWith('extruder') || name === 'heater_bed' || name.startsWith('heater_generic ')) && Number(value.target) > 0,
    )
  ) return 'heating'
  return null
}

/** One axis of the input shaper in use: from the newest calibration where it chose that shaper, with the vibration it
 * removes in percent and its max accel, else just the shaper. */
export type ShaperTile = { axis: 'x' | 'y'; type: string; freq: number; cut: number | null; maxAccel: number | null }

/** Each axis's shaper in use, X before Y, with the newest Shake&Tune input shaper run's figures where it fitted it. */
export function shaperTiles(inUse: Partial<Record<'x' | 'y', ShaperInUse>>, run: (ShakeTuneResult | null)[]): ShaperTile[] {
  return (['x', 'y'] as const).flatMap((axis) => {
    const used = inUse[axis]
    if (!used || !(used.freq > 0)) return []
    const data = run.find((r) => r?.tool === 'input_shaper' && r.data.axis === axis)
    const fit = data?.tool === 'input_shaper' ? [data.data.lowVibration, data.data.performance].find((s) => usesShaper(used, s)) : undefined
    // Rounded down to a tenth, so a shaper that leaves 0.4% doesn't read as 100% less.
    const cut = fit && Number.isFinite(fit.vibrations) ? Math.floor(1000 - fit.vibrations * 1000 + 1e-9) / 10 : null
    return [{ axis, type: used.type, freq: used.freq, cut, maxAccel: fit?.maxAccel ?? null }]
  })
}

const PROBE_POINT = /^probe at (-?[\d.]+),(-?[\d.]+) is z=(-?[\d.]+)/
// Z tilt's lines that end its probing, so its points don't count as the mesh's.
const TILT_DONE = /^(Retries:|Making the following Z adjustments)/

/** One probed point: where, and the height Klipper reported (the last sample where it probed one point more than once). */
export type ProbePoint = { x: number; y: number; z: number }

/** The bed mesh's points probed so far, from console lines that came after the mesh run started. */
export function meshPoints(lines: { text: string }[]): ProbePoint[] {
  let points = new Map<string, ProbePoint>()
  for (const { text } of lines) {
    if (TILT_DONE.test(text)) {
      points = new Map()
      continue
    }
    const m = PROBE_POINT.exec(text)
    if (m) points.set(`${m[1]},${m[2]}`, { x: Number(m[1]), y: Number(m[2]), z: Number(m[3]) })
  }
  return [...points.values()]
}

const SWEEP_AXIS = /^Measuring (X|Y)\.\.\.$/
const SWEEP_FREQ = /^Testing frequency (\d+) Hz$/

/**
 * The axis Shake&Tune is shaking and the frequency it has reached, from console lines that came after the input shaper
 * run started. Null before the first sweep and once it analyses, as the VO screen shows it.
 */
export function shaperSweep(lines: { text: string }[]): { axis: 'X' | 'Y'; hz: number } | null {
  let axis: 'X' | 'Y' | null = null
  let hz: number | null = null
  for (const { text } of lines) {
    const named = SWEEP_AXIS.exec(text)
    if (named) [axis, hz] = [named[1] as 'X' | 'Y', null]
    else if (text.startsWith('Analyzing the measurements')) [axis, hz] = [null, null]
    else {
      const freq = SWEEP_FREQ.exec(text)
      if (freq && axis) hz = Number(freq[1])
    }
  }
  return axis && hz ? { axis, hz } : null
}

/** The mesh's grid from printer.cfg's [bed_mesh]: its corners and points per side, or null without them. */
export function meshLayout(settings: Record<string, unknown> | undefined): { min: [number, number]; max: [number, number]; count: [number, number] } | null {
  const pair = (v: unknown): [number, number] | null => {
    const list = Array.isArray(v) ? v : typeof v === 'string' ? v.split(',') : typeof v === 'number' ? [v, v] : []
    const nums = list.map(Number)
    return nums.length === 1 && Number.isFinite(nums[0]) ? [nums[0], nums[0]] : nums.length === 2 && nums.every(Number.isFinite) ? [nums[0], nums[1]] : null
  }
  const min = pair(settings?.mesh_min)
  const max = pair(settings?.mesh_max)
  const count = pair(settings?.probe_count)
  return min && max && count && count[0] > 1 && count[1] > 1 ? { min, max, count } : null
}

/**
 * Sent after the page's own G28, so Tune's header shows the home running. Motion's Calibrate: it uses each axis's low
 * vibrations shaper and saves it without restarting Klipper, and Motion lists the run.
 */
export const SHAPER_SCRIPT = 'AXES_SHAPER_CALIBRATION AXIS=ALL'
export const CHOPPER_SCRIPT = 'VO_CHOPPER_TUNING_CALIBRATE'
export const PHASE_SCRIPT = 'VO_PHASE_CORRECTION_CALIBRATE'
/**
 * After the page's home: Z tilt where the printer has it and Z homed again, as print start does, then a full bed mesh
 * saved as "default". Klipper's own mesh command where QIDI's adaptive BED_MESH_CALIBRATE wraps it.
 */
export function bedScript(commands: string[], zTilt: boolean) {
  const mesh = commands.includes('_BED_MESH_CALIBRATE') ? '_BED_MESH_CALIBRATE' : 'BED_MESH_CALIBRATE'
  return [...(zTilt ? ['Z_TILT_ADJUST', 'G28 Z'] : []), `${mesh} PROFILE=default`, 'SAVE_CONFIG RESTART=0'].join('\n')
}
