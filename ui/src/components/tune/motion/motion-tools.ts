// Motion's tools and what a running one reports, kept apart from the components so they can be tested.
import type { ShakeTuneTool } from '../shaketune'

export type MotionTool = 'live' | Exclude<ShakeTuneTool, 'static_freq'>

/** The rail's tools, in order. Shake in Live holds one frequency, so the excitation tool isn't listed. */
export const MOTION_TOOLS: readonly MotionTool[] = ['live', 'input_shaper', 'belts', 'vibrations', 'axes_map']

/** What the rail can pick: a Shake&Tune tool, Live, or chopper tuning and phase correction on a printer that has them. */
export type MotionPick = MotionTool | 'chopper' | 'phase'

/** The motor tools after Shake&Tune's, in order: chopper tuning comes before phase correction, which is measured on its registers. */
export const motorTools = (has: { chopper: boolean; phase: boolean }): ('chopper' | 'phase')[] => (['chopper', 'phase'] as const).filter((id) => has[id])

export const isMotionTool = (v: unknown): v is MotionTool => typeof v === 'string' && (MOTION_TOOLS as readonly string[]).includes(v)

/** Tools whose test sweeps a frequency range, which Motion draws as a response while it runs. */
export const sweeps = (tool: ShakeTuneTool | null) => tool === 'input_shaper' || tool === 'belts'

export type Measurement =
  | { kind: 'axis'; axis: string }
  | { kind: 'belt'; belt: string }
  | { kind: 'speed'; angle: number; speed: number }
  | { kind: 'move'; axis: string }
  | { kind: 'other'; name: string }
  | null

/**
 * A measurement's name as the module writes it: `X` or `Y` for an axis, `A` or `B` for a belt (`CoreXZ_X` too),
 * `vib_an45_00sp12_50` for a vibrations pass (45°, 12.5 mm/s), `axesmap_Z` for an axes map move, and `hold_x` for a hold.
 */
export function parseMeasurement(name: string, tool: ShakeTuneTool | null = null): Measurement {
  const n = name.trim()
  if (!n) return null
  const vib = /^vib_an(\d+)(?:_(\d+))?sp(\d+)(?:_(\d+))?$/i.exec(n)
  if (vib) return { kind: 'speed', angle: Number(`${vib[1]}.${vib[2] ?? 0}`), speed: Number(`${vib[3]}.${vib[4] ?? 0}`) }
  const hold = /^hold_([xy])$/i.exec(n)
  if (hold) return { kind: 'axis', axis: hold[1].toUpperCase() }
  const move = /^axesmap_([xyz])$/i.exec(n)
  if (move) return { kind: 'move', axis: move[1].toUpperCase() }
  const corexz = /^corexz_([xz])$/i.exec(n)
  if (corexz) return { kind: 'belt', belt: corexz[1].toUpperCase() }
  if (/^[ab]$/i.test(n)) return { kind: 'belt', belt: n.toUpperCase() }
  if (/^[xyz]$/i.test(n)) return tool === 'axes_map' ? { kind: 'move', axis: n.toUpperCase() } : { kind: 'axis', axis: n.toUpperCase() }
  return { kind: 'other', name: n }
}

/** Where a sweep is between its ends, 0 to 1. */
export const sweepFraction = (freq: number, from: number, to: number) => (to > from ? Math.max(0, Math.min(1, (freq - from) / (to - from))) : 0)

/**
 * The sweep's pace from the frequencies the stream reports, for the seconds left: Klipper sweeps at hz_per_sec, but
 * the analysis's own range and a faster test (or the fake's) are better read from what's measured.
 */
export class SweepPace {
  rate = 0
  private last: { f: number; t: number } | null = null

  /** A frequency at time t in seconds; a drop starts again (the next axis or belt). */
  update(freq: number, t: number) {
    const last = this.last
    if (last && freq < last.f - 1) this.rate = 0
    if (last && freq > last.f && t > last.t) {
      const r = (freq - last.f) / (t - last.t)
      this.rate = this.rate ? this.rate + (r - this.rate) * 0.15 : r
    }
    if (!last || freq !== last.f || freq < last.f) this.last = { f: freq, t }
  }

  /** Seconds until `to`, or null before the pace is known. */
  remaining(freq: number, to: number, fallbackRate = 0) {
    const rate = this.rate || fallbackRate
    return rate > 0 ? Math.max(0, (to - freq) / rate) : null
  }

  reset() {
    this.rate = 0
    this.last = null
  }
}

/** The input shaper's saved shaper for an axis, from configfile's settings. */
export function savedShaper(cfg: Record<string, unknown> | undefined, axis: 'x' | 'y'): { type: string; freq: number; damping: number | null } | null {
  if (!cfg) return null
  const type = cfg[`shaper_type_${axis}`] ?? cfg.shaper_type
  const freq = Number(cfg[`shaper_freq_${axis}`] ?? 0)
  if (typeof type !== 'string' || !(freq > 0)) return null
  const d = Number(cfg[`damping_ratio_${axis}`])
  return { type: type.toUpperCase(), freq, damping: Number.isFinite(d) && cfg[`damping_ratio_${axis}`] != null ? d : null }
}

/** The bounds of the frequency slider: 5 Hz to the resonance tester's highest. */
export function holdRange(maxFreq: unknown): { min: number; max: number } {
  const max = typeof maxFreq === 'number' && Number.isFinite(maxFreq) && maxFreq > 5 ? maxFreq : 133.33
  return { min: 5, max: Math.floor(max * 2) / 2 }
}

export type HoldBlock = 'printing' | 'paused' | 'busy' | 'running' | 'not_homed' | 'offline' | null

/** Why Shake can't start, the first that applies; null when it can. */
export function holdBlock(f: { printing: boolean; paused: boolean; busy: boolean; running: boolean; homed: boolean; streaming: boolean }): HoldBlock {
  if (f.paused) return 'paused'
  if (f.printing) return 'printing'
  if (f.running) return 'running'
  if (f.busy) return 'busy'
  if (!f.homed) return 'not_homed'
  if (!f.streaming) return 'offline'
  return null
}
