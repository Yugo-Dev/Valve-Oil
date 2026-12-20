# Tasks

## 1. Analysis in vo-services

- [x] 1.1 Add `scripts/chopper_tuning_reference.py`. It runs upstream chopper-autotune's own modules at b569440cba6c5b975436d9fe27467b4ab4621a7b under `uv run --with numpy` on a seeded simulated motor and synthetic captures, and writes `rust/vo-services/src/chopper_tuning/testdata/`. Verify that it runs twice with byte-identical output.
- [x] 1.2 Port `metrics` (window slicing, median, p95, RMS, clicks) and `peaks` (smoothing, prominence, choice, checkpoints) to `rust/vo-services/src/chopper_tuning/`. Verify that the Rust tests match testdata within 1e-9.
- [x] 1.3 Port `tmc`'s search space, validity rules, chopper frequency estimate, edge penalty and nearest-valid lookup for the TMC2240 and TMC2209. Verify that the tests reproduce upstream's valid sets and frequencies, including stock 2/3/5/2 at 40.1 kHz.
- [x] 1.4 Port the session: the speed scan with its extension, seeded multi-start descent, validation rounds, back-to-back rounds, verification and the save gate, as `chopper-tuning start|next` actions. Verify that the tests replay the reference's action sequence, winner and verdicts on the simulated motor.
- [x] 1.5 Write `rust/vo-services/src/chopper_tuning/README.md` (protocol, files, upstream mapping), rebuild the committed `installer/system/vo_services/vo-services` with `scripts/build_vo_services.py`, and update `LICENSES/vo-services-crates.txt` if crates change. Verify with `scripts/check_vo_services.py`.

## 2. Klipper module

- [x] 2.1 Add `suspend(owner)`/`resume(owner)` to `vo_phase_correction`, muting its filters and holding its setup check. Verify with a test in `installer/tests/klipper/test_phase_correction.py` that a held check reports no setup change and resume restores the filters.
- [x] 2.2 Add `installer/klipper/extras/chopper_tuning.py` (installed as `vo_chopper_tuning.py`) with availability and refusal reasons (no TMC X/Y, no accelerometer, `[autotune_tmc]`, `CHOPPER_TUNE` loaded, printing or paused, unhomed, another session) and the `vo_chopper_tuning` status. Verify with `installer/tests/klipper/test_chopper_tuning.py` cases for each refusal on the Plus 5, Q2, Max 4 and Smart 5 configs.
- [x] 2.3 Add the session loop: `setup.json`, invoking vo-services as phase correction does, single-motor strokes through `manual_move` checked against `[vo_phase_correction]`'s area, register writes at standstill, capture through `accel_capture`, the DRV_STATUS thermal guard, and the one `finally` that restores registers, `Limits` and phase correction. Verify with session tests driving a fake analyzer through success, stop, a failed stroke, a thermal stop and an out-of-area action.
- [x] 2.4 Add saving through `configfile.set` and `vo_background_save_config`, `registers.json` with `previous` and `stock`, `VO_CHOPPER_TUNING_RESTORE [STOCK=1]`, report pruning, and the per-motor state (`stock`, `tuned`, `kept`, `changed`). Verify with tests that the SAVE_CONFIG block holds the registers, Klipper isn't restarted, and restore writes each set back.
- [x] 2.5 Add `installer/klipper/macros/chopper_tuning.cfg`, the extras and cfg entries in `installer/package.yaml`, `vo_chopper_tuning` in `config_carry.VALVE_OIL_RESULTS`, `# vo-actor:` lines for every timer and callback, and its entry in the safety ordering harness's `NOT_RUN`. Verify with the core-tests, actors and release-manifests checks.

## 3. Homing on stock registers

- [x] 3.1 In `vo_chopper_tuning`, write the stock registers at `homing:homing_move_begin` for a stepper homing on its TMC virtual endstop when the live ones differ, and the saved ones back at the end and on a homing error. Verify with a batch test of the Plus 5's and Q2's X/Y homes on tuned registers, including a failed home, that checks the driver writes and their order against the homing move.

## 4. Uninstall

- [x] 4.1 Make uninstall remove the X/Y `driver_TBL`, `driver_TOFF`, `driver_HSTRT`, `driver_HEND` and `driver_TPFD` options from printer.cfg's SAVE_CONFIG block, and leave the rest of the block and `config/vo_chopper_tuning/`. Verify with an installer test on a printer.cfg holding tuned registers and a saved input shaper.

## 5. Valve Oil UI

- [x] 5.1 Add the Chopper tuning tool before Phase correction in `ToolRail.tsx`, gated on the command and `supported`, with status parsing, confirmations naming strokes, area and duration, Stop, Restore, Stock, and past reports. Add `ui/dev/fake/chopper-tuning.mjs` and fixtures. Verify with UI tests for gating, ordering, hidden on the Smart 5 and Max 4, and disabled while printing.
- [x] 5.2 Add the report charts (speed scan with peak and checkpoints, descent scores, back-to-back rounds per direction, verification per speed) drawn from report JSON, applying the `dataviz` skill. Verify with tests on the fixtures, in the light and dark themes and with reduced motion.
- [x] 5.3 Add the tool's strings and help to every locale in `ui/src/i18n/locales/*/tune.json`. Verify with the UI's translation tests.

## 6. Full calibration

- [x] 6.1 Add the chopper step between input shaper and phase in `full-calibration.ts` and `FullCalibration.tsx`, with phase gated on it and done for `tuned` or `kept`. Verify with `full-calibration.test.ts` cases for a printer with and without chopper tuning, and phase showing as needing a run after a save.
- [x] 6.2 Add the same step to the VO screen's `screens/calibration.rs`, subscribe to `vo_chopper_tuning` in `data/printer.rs`, and add its strings in `data/i18n.rs`. Verify with the calibration tests and `tests/localized_controls.rs`.

## 7. Docs and notices

- [x] 7.1 Add a Chopper tuning section before Phase correction in `docs/tools.md`, and update `docs/vo-screen.md`, `docs/valve-oil-ui.md` and the Phase correction section's note on running chopper tuning first. Verify with the docs check.
- [x] 7.2 Add chopper-autotune's MIT notice to `THIRD_PARTY_NOTICES.md`. Its `CHANGELOG.md` line waits for the release that ships it. Verify with the docs check.

## 8. Plus 5 run and wrap-up

- [x] 8.1 Install the branch on the Plus 5 with `scripts/build_copy_dry_run.sh --host <printer-ip> --install`. With the maintainer starting the motion, tune and verify both motors, listen for a whine on the saved registers, home several times on them, and run phase correction after. Put the results in the PR description.
- [x] 8.2 Run `python3 scripts/check_changed.py` and fix what it reports.
- [x] 8.3 Merge the latest `origin/dev`, sync this change's specs into `openspec/specs/tuning/spec.md`, and archive the change. Verify with `openspec validate --strict` and the openspec check.
