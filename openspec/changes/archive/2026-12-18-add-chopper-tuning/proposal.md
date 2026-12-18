# Proposal

## Why

The Plus 5, Q2 and Q2C drive X and Y with TMC2240s, and QIDI's config sets none of their chopper registers (`TBL`, `TOFF`, `HSTRT`, `HEND`, `TPFD`). So they run Klipper's datasheet defaults, 2/3/5/2/4, which are a compromise for any motor. anton-vinogradov/chopper-autotune (MIT) closes the loop on the printer. It writes candidate registers, runs the motor, and scores the toolhead accelerometer's vibration. On its reference CoreXY (TMC2209, 24 V, ADXL345), it roughly halved the vibration at the motor's resonance speed. It has no result on a TMC2240 yet, so the first Plus 5 run shows what it does here.

Phase correction (`tuning` spec) cancels the ripple each motor repeats within an electrical cycle. It is measured with the chopper registers in place, and its fingerprint includes them. Chopper tuning therefore comes first, and phase correction is run again after it.

Upstream can't simply be installed here, for three reasons:
- It runs numpy and a Python process beside Klipper and talks to it over the API socket. Valve Oil analyses in vo-services, with nothing heavy in or beside Klipper.
- It re-homes X/Y every 400 moves while the test registers are still loaded. These printers home X/Y sensorlessly, and StallGuard depends on the chopper.
- It saves by rewriting printer.cfg's driver sections through Moonraker and restarting Klipper.

## What Changes

- A new Klipper module, `vo_chopper_tuning`, tunes each X/Y motor's chopper registers:
  - It finds the motor's resonance speed on stock registers.
  - It searches the registers with upstream's multi-start descent, using upstream's datasheet limits and audible and click penalties.
  - It re-measures the best candidates, then measures the winner against the current registers in back-to-back rounds.
  - It saves only a winner that is lower in every round in both directions, and that passes verification at any other resonance the scan found.
- The strokes are single-motor moves of the toolhead inside the printer's calibration area, the same as phase correction's. Klipper keeps its homed position, and no home happens on test registers.
- A tuned result is saved in printer.cfg's SAVE_CONFIG block as the drivers' `driver_TBL`… options, without restarting Klipper. Klipper applies them from start. The previous registers are kept for restoring, and the stock registers can be put back.
- The X/Y sensorless homing moves always run on the stock chopper registers, and the tuned ones are put back after each home.
- The commands are `VO_CHOPPER_TUNING_CALIBRATE`, `_VERIFY`, `_RESTORE`, `_STOP` and `_STATUS`.
- vo-services gets a `chopper-tuning` subcommand that plans each run and does all the scoring. Klipper loads no numpy.
- It runs on printers whose X and Y motors have TMC drivers with chopper registers. Today that is the Plus 5, Q2 and Q2C. On the Max 4 (closed-loop X/Y) and the Smart 5 (no TMC on X/Y), the tool doesn't show, and its commands refuse with the reason. An `[autotune_tmc]` section for X or Y makes it refuse too, because that module rewrites the same registers at every start.
- Valve Oil UI's Tune → Motion lists Chopper tuning just before Phase correction, with its reports and charts.
- Full calibration, in Valve Oil UI and on the VO screen, gets a chopper step between input shaper and phase correction. Phase correction then shows as needing a run, because its motors' setup changed.

## What it leaves out

- Upstream's run-current tuning, torque envelope, resonance map, belt tension and extruder tuning. Each is a separate tool, and run-current tuning lowers the margin against skipped steps, which risks failing a print.
- Z and the extruder. The request is X/Y before phase correction.
- A setting to skip audible candidates. Upstream's 25 % penalty is used as it is, and the Plus 5 run checks whether a tuned printer whines.

## Capabilities

### New Capabilities

None. Chopper tuning joins the `tuning` spec beside phase correction.

### Modified Capabilities

- `tuning`: chopper tuning's requirements, and the guided full calibration's order gains the chopper step before phase correction.

## Impact

- `installer/klipper/extras/chopper_tuning.py` (new, installed as `vo_chopper_tuning.py`), `installer/klipper/macros/chopper_tuning.cfg`, and `installer/package.yaml`.
- `installer/klipper/extras/phase_correction.py` gets a suspend and resume for another tool's session. `accel_capture.py` is shared as it is.
- `installer/runtime/config_carry.py` (results folder).
- `rust/vo-services/src/chopper_tuning/` (new `chopper-tuning` subcommand) and the committed printer program. `scripts/chopper_tuning_reference.py` runs upstream's own Python at the pinned commit for parity data.
- `ui/src/components/tune/motion/` (a Chopper tuning tool, charts, fake Moonraker and translations) and `ui/src/components/tune/full-calibration*`.
- `rust/crates/vo-screen/` Settings → Calibration step, and its strings.
- `installer/tests/` (module, session, homing and safety ordering) and Rust and UI tests.
- `docs/tools.md`, `docs/vo-screen.md`, `docs/valve-oil-ui.md`, `THIRD_PARTY_NOTICES.md` (chopper-autotune's MIT notice). The `CHANGELOG.md` line waits for the release that ships it.
- Results live in `config/vo_chopper_tuning/`, which Moonraker serves.
