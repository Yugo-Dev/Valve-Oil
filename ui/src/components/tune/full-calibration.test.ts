import { describe, expect, it } from 'vitest'
import type { PrinterState } from '../../state/printer'
import { bedScript, calibrationBlock, CHOPPER_SCRIPT, meshLayout, meshPoints, motorSteps, PHASE_SCRIPT, phaseNeeded, phaseStaleAfterChopper, phaseWaitsFor, savedMesh, savedShaper, SHAPER_SCRIPT, shaperSweep, shaperTiles, shaperWarning, stepDone } from './full-calibration'
import { parseResult } from './shaketune'
import { phaseStatus } from './phase-correction'
import { chopperStatus } from './chopper-tuning'

const ready = (status: PrinterState['status'] = {}): PrinterState => ({ conn: 'open', klippy: 'ready', status } as PrinterState)

describe('full printer calibration', () => {
  it('uses the documented order without the stock combined M4032 macro', () => {
    expect(SHAPER_SCRIPT).toBe('AXES_SHAPER_CALIBRATION AXIS=ALL')
    expect(CHOPPER_SCRIPT).toBe('VO_CHOPPER_TUNING_CALIBRATE')
    expect(PHASE_SCRIPT).toBe('VO_PHASE_CORRECTION_CALIBRATE')
    expect(bedScript(['BED_MESH_CALIBRATE', '_BED_MESH_CALIBRATE'], true)).toBe('Z_TILT_ADJUST\nG28 Z\n_BED_MESH_CALIBRATE PROFILE=default\nSAVE_CONFIG RESTART=0')
    expect(bedScript(['BED_MESH_CALIBRATE'], false)).toBe('BED_MESH_CALIBRATE PROFILE=default\nSAVE_CONFIG RESTART=0')
  })
  it('recognizes the post-THR and uncalibrated warnings but not unrelated warnings', () => {
    for (const id of ['input_shaper_after_thr_firmware', 'input_shaper_uncalibrated', 'input_shaper_off']) expect(shaperWarning(id)).toBe(true)
    expect(shaperWarning('closed_loop_driver')).toBe(false)
    expect(shaperWarning('valve_oil_update_running')).toBe(false)
  })
  it('keeps a saved shaper only while no warning says to run it again', () => {
    const saved = { vo_macro_status: { input_shaper: { saved: true } } }
    expect(savedShaper(ready(saved))).toBe(true)
    expect(savedShaper(ready({ ...saved, vo_printer_warnings: { warnings: [{ id: 'input_shaper_after_thr_firmware' }] } }))).toBe(false)
    expect(savedShaper(ready({ vo_macro_status: { input_shaper: { saved: false } } }))).toBe(false)
    expect(savedShaper(ready())).toBe(false)
  })
  it('asks for phase correction only for a motor never calibrated or whose setup changed', () => {
    const motors = (why: string | null) => phaseStatus({ available: true, motors: { stepper_x: { corrected: !why, why }, stepper_y: { corrected: true, why: null } } })
    expect(phaseNeeded(motors(null))).toBe(false)
    expect(phaseNeeded(motors('off'))).toBe(false)
    expect(phaseNeeded(motors('not calibrated'))).toBe(true)
    expect(phaseNeeded(motors('setup changed'))).toBe(true)
  })
  it('counts chopper tuning done once every motor is tuned or kept, and counts it done where the printer has none', () => {
    const chopper = (x: string, y: string) => chopperStatus({ supported: true, available: true, motors: { stepper_x: { state: x }, stepper_y: { state: y } } })
    const phaseOk = phaseStatus({ available: true, motors: { stepper_x: { corrected: true, why: null }, stepper_y: { corrected: true, why: null } } })
    const none = { shaperDone: false, chopperDone: false, phaseDone: false }
    const steps = (chopperOn: boolean, x: string, y: string) => motorSteps({ chopper: chopperOn, phase: true, done: none, chopperStatus: chopper(x, y), phaseStatus: phaseOk })
    // Existing calibrated printer: tuned or kept for the current setup, phase correction calibrated.
    expect(steps(true, 'tuned', 'kept')).toEqual({ chopperReady: true, phaseReady: true })
    expect(steps(true, 'kept', 'kept').chopperReady).toBe(true)
    expect(steps(true, 'stock', 'tuned').chopperReady).toBe(false)
    expect(steps(true, 'changed', 'tuned').chopperReady).toBe(false)
    // A Max 4 or Smart 5 has no chopper step.
    expect(steps(false, 'stock', 'stock').chopperReady).toBe(true)
  })
  it('lets phase correction start after input shaper without waiting for the optional chopper tuning', () => {
    expect(phaseWaitsFor(false)).toBe('shaper_first')
    expect(phaseWaitsFor(true)).toBeNull()
  })
  it('asks for phase correction again after chopper tuning saves new registers', () => {
    const done = stepDone(stepDone({ shaperDone: true, chopperDone: false, phaseDone: false }, 'phase'), 'chopper')
    expect(done).toEqual({ shaperDone: true, chopperDone: true, phaseDone: false })
    // The saved registers differ from those phase correction was measured on, which it reports as a setup change.
    const afterSave = phaseStatus({ available: true, motors: { stepper_x: { corrected: false, why: 'setup changed' }, stepper_y: { corrected: true, why: null } } })
    const tuned = chopperStatus({ available: true, motors: { stepper_x: { state: 'tuned' }, stepper_y: { state: 'kept' } } })
    expect(motorSteps({ chopper: true, phase: true, done, chopperStatus: tuned, phaseStatus: afterSave })).toEqual({ chopperReady: true, phaseReady: false })
    expect(stepDone(done, 'phase').phaseDone).toBe(true)
    // Only then does the page say chopper tuning is why phase correction needs calibrating again.
    expect(phaseStaleAfterChopper(afterSave, tuned)).toBe(true)
    const kept = chopperStatus({ available: true, motors: { stepper_x: { state: 'kept' }, stepper_y: { state: 'kept' } } })
    expect(phaseStaleAfterChopper(afterSave, kept)).toBe(false)
    const neverCalibrated = phaseStatus({ available: true, motors: { stepper_x: { corrected: false, why: 'not calibrated' }, stepper_y: { corrected: false, why: 'not calibrated' } } })
    expect(phaseStaleAfterChopper(neverCalibrated, tuned)).toBe(false)
  })
  it('blocks prints, other commands, offline Klipper, heating, and unsaved changes', () => {
    expect(calibrationBlock({ ...ready(), conn: 'closed' }, true)).toBe('offline')
    expect(calibrationBlock({ ...ready(), klippy: 'startup' }, true)).toBe('offline')
    expect(calibrationBlock(ready({ print_stats: { state: 'paused' } }), false)).toBe('printing')
    expect(calibrationBlock(ready({ idle_timeout: { state: 'Printing' } }), false)).toBe('busy')
    expect(calibrationBlock(ready({ 'heater_generic chamber': { target: 45 } }), true)).toBe('heating')
    expect(calibrationBlock(ready({ heater_bed: { target: 60 } }), false)).toBe(null)
    expect(calibrationBlock(ready({ configfile: { save_config_pending: true } }), false)).toBe('pending')
    expect(calibrationBlock(ready({ idle_timeout: { state: 'Ready' } }), true)).toBe(null)
  })
})

describe('full calibration results', () => {
  it('shows each axis of the shaper in use with the figures of the calibration that chose it', () => {
    const fit = (name: string, freq: number, vibrs: number, max_accel: number) => ({ name, freq, vibrs, smoothing: 0.05, max_accel, vals: [] })
    const result = (axis: string, low: string, perf: string, shapers: object[]) =>
      parseResult({ format: 'vo-shaketune-result', tool: 'input_shaper', params: { axis }, data: { shapers, recommended: [{ role: 'performance', type: perf }, { role: 'low_vibrations', type: low }] } })
    const run = [result('x', 'mzv', 'zv', [fit('mzv', 53.8, 0.0036777, 12000), fit('zv', 59.6, 0.091, 13300)]), result('y', 'ei', 'mzv', [fit('ei', 40.2, 0.04, 7000), fit('mzv', 41.2, 0.07, 9000)])]
    // Y was switched to its performance shaper in Motion afterwards.
    const inUse = { x: { type: 'mzv', freq: 53.8, damping: 0.1 }, y: { type: 'mzv', freq: 41.2, damping: 0.1 } }
    expect(shaperTiles(inUse, run)).toEqual([
      { axis: 'x', type: 'mzv', freq: 53.8, cut: 99.6, maxAccel: 12000 },
      { axis: 'y', type: 'mzv', freq: 41.2, cut: 93, maxAccel: 9000 },
    ])
    // A shaper no run chose shows without figures.
    expect(shaperTiles({ x: { type: 'ei', freq: 60, damping: 0.1 } }, run)).toEqual([{ axis: 'x', type: 'ei', freq: 60, cut: null, maxAccel: null }])
  })
  it('counts only the mesh probes after Z tilt, once per point', () => {
    const lines = ['probe at 10.000,195.000 is z=0.100000', 'Retries: 1/5 Probed points range: 0.004 tolerance: 0.01', 'probe at 10.000,10.000 is z=0.020000', 'probe at 10.000,10.000 is z=0.021000', 'probe at 55.000,10.000 is z=-0.010000'].map((text) => ({ text }))
    expect(meshPoints(lines)).toEqual([{ x: 10, y: 10, z: 0.021 }, { x: 55, y: 10, z: -0.01 }])
  })
  it('follows the Shake&Tune sweep until it analyses', () => {
    const sweep = (...texts: string[]) => shaperSweep(texts.map((text) => ({ text })))
    expect(sweep('Testing frequency 20 Hz')).toBeNull()
    expect(sweep('Measuring X...', 'Testing frequency 41 Hz')).toEqual({ axis: 'X', hz: 41 })
    expect(sweep('Measuring X...', 'Testing frequency 41 Hz', 'Measuring Y...')).toBeNull()
    expect(sweep('Measuring Y...', 'Testing frequency 87 Hz', 'Analyzing the measurements...')).toBeNull()
  })
  it('reads the mesh grid from printer.cfg', () => {
    expect(meshLayout({ mesh_min: [10, 10], mesh_max: [380, 380], probe_count: [9, 9] })).toEqual({ min: [10, 10], max: [380, 380], count: [9, 9] })
    expect(meshLayout({ mesh_min: '10,10', mesh_max: '380,380', probe_count: 5 })).toEqual({ min: [10, 10], max: [380, 380], count: [5, 5] })
    expect(meshLayout({})).toBeNull()
  })
  it('counts a saved default mesh profile', () => {
    expect(savedMesh({ status: { bed_mesh: { profiles: { kamp: {}, default: {} } } } })).toBe(true)
    expect(savedMesh({ status: { bed_mesh: { profiles: { kamp: {} } } } })).toBe(false)
    expect(savedMesh({ status: {} })).toBe(false)
  })
})
