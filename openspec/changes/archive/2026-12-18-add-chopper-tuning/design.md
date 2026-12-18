# Design

## Context

Upstream is anton-vinogradov/chopper-autotune, pinned at b569440cba6c5b975436d9fe27467b4ab4621a7b (v0.3.0, 2026-12-17, MIT). It is a Python program on the host that drives Klipper over the API socket, streams accelerometer samples and scores them in numpy. The part that tunes, verifies and saves X/Y is about 1,200 lines of method (`metrics`, `peaks`, `tmc`, `search`, and about 400 lines of `collect`), plus `find_speed`, `verify`, `verification_report` and `review`. The rest is current, envelope, belts, extruder, rails, reports, and Moonraker save code.

The facts below shape this design.

- **Registers in the drivers.**
  - The Plus 5, Q2 and Q2C have TMC2240 X/Y at `run_current` 1.07 A, `interpolate`, `stealthchop_threshold: 0` and `driver_SGT: 1`.
  - Their chopper registers are Klipper's TMC2240 defaults, `TBL` 2, `TOFF` 3, `HSTRT` 5, `HEND` 2 and `TPFD` 4.
  - The Q2C uses the Q2's macros and profile.
- **What persists.**
  - `SET_TMC_FIELD` updates Klipper's register cache, and Klipper re-sends that cache at every motor enable, so a runtime value survives enables.
  - A Klipper restart rebuilds the cache from config.
  - The X/Y drivers have their own enable pins, so the virtual-enable `toff` path doesn't apply.
- **Homing.**
  - Klipper's sensorless homing (`TMCVirtualPinHelper`) changes only `en_pwm_mode`, `diag0_stall`, `tcoolthrs` and `thigh` during a homing move, and puts back what was there.
  - Valve Oil's `printers/{plus5,q2}/homing.cfg` sets QIDI's homing current around `G28.6245197` and restores `run_current` from config.
  - The Q2's `PRINTER_INIT` writes GSTAT's `reset` bit, a status flag and not CHOPCONF.
- **Phase correction.**
  - Its fingerprint (`FP_FIELDS` in `phase_correction.py`) includes `toff`, `hstrt`, `hend`, `tbl`, `tpfd` and `chm`.
  - It recomputes the fingerprint at each idle check, and holds it during a home.
  - Its strokes are single-motor toolhead moves checked against the per-printer calibration area in `[vo_phase_correction]`.
- **Shared tooling.**
  - Shake&Tune saves its shapers to printer.cfg with `SAVE_CONFIG RESTART=0` through `vo_background_save_config`.
  - `config_carry` keeps printer.cfg's SAVE_CONFIG block across a QIDI firmware update.
  - `accel_capture.py` holds the streaming recorder (`Stream`, `SpooledCapture`) and `Limits`, which saves and restores accel, cruise ratio, square corner velocity and input shaping. Both phase correction and Shake&Tune use it.

## Goals / Non-Goals

**Goals:**
- Use upstream's method for X/Y with upstream's constants and numbers on the same data. That covers the speed scan and peak picking, the search space and its datasheet rules, multi-start descent, validation, back-to-back final rounds, the save gate, and verification.
- Nothing heavy in or beside Klipper, and analysis in vo-services.
- No home on candidate registers, and nothing changed when a session doesn't save.

**Non-Goals:**
- Upstream's `CHOPPER_CURRENT`, `_ENVELOPE`, `_MAP`, `_BELTS`, `_EXTRUDER`, `_DEMO`, the AWD rail path, HTML reports and the Moonraker save path.
- A full grid search (`CHOPPER_COLLECT`). Descent is within about 1 % of it upstream.
- The Max 4, Smart 5, Z and extruder.

## Decisions

### Three parts, as phase correction

```
Klipper (vo_chopper_tuning.py)                vo-services chopper-tuning           Valve Oil UI / VO screen
writes registers, strokes, streams, ──> capture ──> plans the next run, scores ──> report JSON, status
reads temperature, saves             <── next action (registers, motor, speed, dir)
```

`vo-services chopper-tuning start <session-dir>` reads `setup.json` and writes `state.json`, which tracks the stage, candidates measured and the cache. Then it prints the first action. `setup.json` holds the mode, motors, driver type and clock, current and stock registers, the search limits, speeds, calibration area, acceleration, accelerometer rate and fingerprint. `next <session-dir> <capture>` scores the stroke just made and prints the next action. The actions are these:
- `{"action": "run", "motor", "speed", "dir", "start", "end", "accel", "cruise": [t0, t1], "registers": {...}}`
- `{"action": "done", "save": {motor: registers} | null, "report": <path>, "summary": [...]}`
- `{"action": "fail", "message"}`

The process runs at nice 19 with the idle I/O class, through `subprocess.Popen`, and is waited for with reactor pauses, as phase correction's `_invoke` does.

The stages follow upstream's `tune.py` for each motor in turn.
1. The speed scan runs on stock registers.
2. If no peak is found, the motor is skipped. Otherwise descent runs from the current registers plus upstream's seeds. The second motor is seeded from the first motor's best.
3. Validation re-measures the top 3 in up to 4 rounds.
4. 4 back-to-back rounds compare the winner against the current registers. This is the stock registers deduplicated, as on a first run.
5. Where the scan found checkpoints, verification runs at the tune speed and the checkpoints.

The save gate is upstream's autosave rule from `review.py` and `tune.py`:
- lower in 4 of 4 rounds in each direction,
- `round(mean_current/mean_tuned, 2) > 1`,
- a complete scan,
- and, with checkpoints, a verification whose verdict is lower.

Upstream leaves checkpoints to a separate Verify and a hand save. Running that verification inside the session keeps it one command, with upstream's own verdict deciding.

Alternatives considered:
- **Port upstream's Python and run it as a process beside Klipper.** It needs numpy and a Python venv on the printer, and the socket client duplicates what the module can do in-process.
- **Score in Klipper.** It would hold the main loop, as measured for phase correction.

### Strokes are single-motor toolhead moves, not FORCE_MOVE

Upstream switches X/Y off and uses `FORCE_MOVE` on the measured stepper. That loses the homed position, so it re-homes every 400 moves or when drift would pass half the span, and it does that on whatever candidate is loaded. Here each stroke is a CoreXY single-motor move (`dx = ±dy`) through `toolhead.manual_move`, with both motors enabled and the other one holding. That is how phase correction strokes and upstream's own rail path move. Its consequences:
- The printer stays homed, so no session ever homes.
- Each move is checked against the axis limits and the calibration area before it is queued, with the same check phase correction uses.
- Speeds are motor (belt) speeds as upstream's. The toolhead's diagonal speed and travel follow from the motor vector.
- The idle motor's holding current adds a constant small vibration. Rest is measured as upstream does, with both motors enabled.

The calibration area is read from `[vo_phase_correction]`'s `calibration_center`, `calibration_area` and `calibration_margin`, so each printer states it once.

Cruise slicing is upstream's. After `M400` and the stroke, `toolhead.print_time` gives `t_end`. The steady window is `[t_end − v/a − cruise + g, t_end − v/a − g]` with `g = 0.1·cruise`, inclusive at both ends. The cruise is 1.25 s, the scan cruise 1.0 s, and the scan accel is `max_accel/10`, with upstream's travel formula `v²/a + v·cruise`.

### Registers and the session's guarantees

The module sets the fields in the stepper's TMC field cache and sends CHOPCONF once, so a change is one SPI write and no in-between combination reaches the driver. All five fields are in CHOPCONF on the supported drivers. Each write happens only at a standstill after `M400`. Before the first write it records each motor's registers. Every way a session ends goes through one `finally`, which does these things:
- writes back the recorded registers, or the saved ones when the session saved,
- restores `Limits`,
- resumes phase correction,
- and deletes the session folder.

`TOFF` 0 is never written, because `TOFF` 1 needs `TBL` ≥ 2 (upstream's validity rules).

While a session runs, phase correction is suspended. A small `suspend(owner)` / `resume(owner)` on `vo_phase_correction` mutes its filters and holds its setup check, so candidate registers don't flip its motors to "setup changed" mid-session. When the session saves, phase correction's next idle check sees the new registers and reports the setup change, as its spec already says.

### Saving

A save writes `driver_TBL`, `driver_TOFF`, `driver_HSTRT`, `driver_HEND` and `driver_TPFD` for `[tmc2240 stepper_x]` and `[tmc2240 stepper_y]` with `configfile.set`, then runs `SAVE_CONFIG RESTART=0` through `vo_background_save_config`, as Shake&Tune does. The same values are already in the drivers, written at the end of the session.

`config/vo_chopper_tuning/registers.json` keeps two sets of registers. `previous` is what each motor had before the last save, and `stock` is the driver's defaults. `VO_CHOPPER_TUNING_RESTORE` saves `previous`, and `STOCK=1` saves `stock`. Reports are `tune-<stamp>.json` and `verify-<stamp>.json`, and the newest 10 of each are kept.

The status gives each motor's `state`:
- `stock`
- `tuned`: the live registers equal the last saved result.
- `kept`: the last tune for this fingerprint found nothing better, or no resonance.
- `changed`: the live registers match no result.

Full calibration uses this state to mark the chopper step done for `tuned` or `kept`.

Alternatives considered:
- **A profile JSON applied after `klippy:ready`.** Phase correction would read the config's registers for a moment at every start and report a setup change. A restart in between would also run the printer on registers the operator didn't choose.
- **Upstream's rewrite of the driver section plus restart.** A restart drops the session's state, and Valve Oil already has a background save.

### Status and commands

`printer.vo_chopper_tuning` holds these fields:
- `supported` (false where X or Y has no TMC driver or no accelerometer), `available`, `reason`
- `phase` (`moving`, `analyzing` or null), `stage`, `motor` (the one being measured, or null), `progress` (`{done, total, eta_s}`), `message`
- `motors`: per stepper `{state, registers}`, where `state` is one of `stock`, `tuned`, `kept` or `changed`, and `registers` the live chopper registers
- `last_report`, `last_error`

The commands are:
- `VO_CHOPPER_TUNING_CALIBRATE [STEPPER=]`
- `VO_CHOPPER_TUNING_VERIFY [STEPPER=]`, refused for a motor with no saved tune
- `VO_CHOPPER_TUNING_RESTORE [STOCK=1]`
- `VO_CHOPPER_TUNING_STOP`, also the webhook `vo_chopper_tuning/stop`
- `VO_CHOPPER_TUNING_STATUS`

The protocol, `setup.json`, captures, `progress.json` and the reports are in `rust/vo-services/src/chopper_tuning/README.md`.

### Homing on the stock registers

The module listens to `homing:homing_move_begin` and `homing:homing_move_end`. For a homing move of a stepper whose endstop is its TMC virtual endstop, it does three things:
- At begin, it writes the stock registers to that driver when they differ from the live ones.
- At end, it writes the saved ones back.
- On a homing error, it also writes the saved ones back through a `try`/`finally` around the same end path.

Because it's done in the module, every route to a sensorless home is covered: Valve Oil's and QIDI's macros, `G28` from a Box flow, and a print's start. No homing macro or command-order contract changes. The writes go to the driver at standstill before the homing move's steps, as Klipper's own homing writes go. Phase correction holds its fingerprint during a home already.

### Thermal guard

Before each stroke the module reads DRV_STATUS. It stops on `otpw`, `ot`, `t120`, `t143`, `t150` or `t157`, or when the TMC2240 die temperature is 100 °C or more. This is upstream's guard. A thermal stop doesn't home, and the `finally` still restores the registers.

### Parity

`scripts/chopper_tuning_reference.py` imports upstream's modules at the pinned commit under `uv run --with numpy`. It replays them on a simulated motor, with a vibration surface over registers and speed plus seeded noise, and writes the action sequence and the scores to `rust/vo-services/src/chopper_tuning/testdata/`. The Rust tests check these things:
- the same median, p95 and click counts on synthetic captures (numpy's even-count median and linear percentile, Python's half-to-even `round`)
- the same peak and checkpoints from a scan curve
- the same descent path, validation and winner, with strict `<` and first-of-equal ties
- the same verdicts

### Valve Oil UI and the VO screen

Tune → Motion gets a `chopper` pick in `ToolRail.tsx`, placed before `phase`. It is gated by `useHasCommand('VO_CHOPPER_TUNING_CALIBRATE')` and by `vo_chopper_tuning.supported !== false`. Its tool follows `PhaseTool.tsx`:
- The row shows each motor's state and registers.
- Tune and Verify each need a confirmation that names the strokes, the area and the duration. Tuning is about 25 minutes per motor at most, and verification about 5.
- It has Stop, Restore and Stock.
- Past reports are listed newest first.

The charts are drawn from report JSON in the motion charts' style:
- the speed scan with the chosen peak and checkpoints
- the descent's scores in measurement order with the winner marked
- the back-to-back rounds per direction for current against tuned
- verification's per-speed change

Full calibration adds a chopper step between input shaper and phase in both `full-calibration.ts` and the VO screen's `calibration.rs`, with `has_chopper` and `needs_chopper` from the status. The phase step's gate also needs the chopper step to be ready. The VO screen shows the motor, the stage and the progress, as it does for phase correction. The strings go in every locale, in both places.

## Risks / Trade-offs

- [Tuned registers change StallGuard and so the sensorless home] → Homing moves run on stock registers (above). A batch test drives a home with tuned registers and checks the driver writes before and after, including a failed home.
- [TMC2240 drivers overheat in long runs (upstream #133)] → Thermal guard before every stroke. At QIDI's 1.07 A the drivers carry about half upstream #133's current.
- [A winner whines (upstream #157)] → The 25 % penalty below 30 kHz estimated is kept as upstream's. The Plus 5 run checks whether the motors whine after tuning.
- [The single-motor toolhead stroke measures differently from upstream's lone `FORCE_MOVE`] → Both directions and the rest floor are measured the same way within a session. The comparison that decides a save is between registers measured with the same stroke.
- [No TMC2240 data upstream, so the gain is unknown] → The save gate keeps the current registers unless the winner is lower in every round. A tune that finds nothing better changes nothing.
- [Phase correction is off on a motor after a save until recalibrated] → Full calibration runs phase next, and Tune → Motion's Phase correction shows the motor's setup changed.
- [Runtime of up to about 50 minutes for both motors] → The confirmation names it, status shows progress and ETA, and Stop ends after the current stroke.

## Migration Plan

No existing data. A hand-installed upstream registers `CHOPPER_TUNE` through its include. When that command exists, the module refuses and names upstream's include, so the two never write the drivers at once.

Uninstall removes the module and leaves `config/vo_chopper_tuning/`. It also removes the `driver_TBL`, `driver_TOFF`, `driver_HSTRT`, `driver_HEND` and `driver_TPFD` options for X/Y from printer.cfg's SAVE_CONFIG block. Without the module, nothing would put the stock registers in place for the sensorless home, so the printer goes back to the stock registers it homed on before.
