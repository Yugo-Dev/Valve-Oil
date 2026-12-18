# Chopper tuning analysis

`vo-services chopper-tuning` plans and scores Valve Oil's chopper tuning for the Klipper module `vo_chopper_tuning`
(`installer/klipper/extras/chopper_tuning.py`). The Rust program decides every run, and Klipper executes it. The
design is in `openspec/changes/archive/2026-12-18-add-chopper-tuning/design.md`. It works as phase correction's analysis does
(`../phase_correction/README.md`):
- Klipper writes `setup.json` into a session folder and runs `start`. Each answer is one action, a run to make or the end.
- After each run Klipper writes the run's capture into the session folder and runs `next`, which scores it and
  answers with the next action.
- Each invocation is a short process at nice 19 in the idle I/O class, on one thread, holding one capture's samples.
- Every file it writes goes through `.<name>.tmp`, `fsync` and a rename.

The method ports chopper-autotune (anton-vinogradov/chopper-autotune, MIT, pinned at
b569440cba6c5b975436d9fe27467b4ab4621a7b, v0.3.0). Constants keep upstream's names and values.

## Command line

```
vo-services chopper-tuning start <session-dir>
vo-services chopper-tuning next <session-dir> <capture>
```

Both print exactly one action, a single line of JSON, on standard output. Exit codes are phase correction's: 0 with an
action, 1 for an error outside the measurement (the reason is the last line of standard error, and the session is
over), 2 for a wrong command line. After `done` or `fail`, `next` answers `fail` again ("The session has ended.").

Every invocation reads `setup.json` again, so Klipper leaves it as it is during the session. `next` reads `<capture>`
and removes it once it has been scored. Klipper removes the session folder when the session ends. It lives outside
`config/` (`/home/qidi/.cache/valve-oil/chopper-tuning/<session>/`).

## `setup.json` (written by Klipper)

```json
{
  "format": "vo-chopper-tuning-setup", "version": 1,
  "mode": "tune",
  "session": "20261218-141500",
  "results_dir": "/home/qidi/printer_data/config/vo_chopper_tuning",
  "motors": [
    {"name": "stepper_x", "u": [0.5, 0.5, 0.0], "driver": "tmc2240",
     "registers": {"tbl": 2, "toff": 3, "hstrt": 5, "hend": 2, "tpfd": 4},
     "stock": {"tbl": 2, "toff": 3, "hstrt": 5, "hend": 2, "tpfd": 4},
     "previous": null,
     "speeds": null,
     "fingerprint": {"driver": "tmc2240", "run_current": 1.07, "microsteps": 32, "interpolate": true,
                     "slope_control": 2, "chm": 0, "rotation_distance": 39.0}}
  ],
  "max_velocity": 500.0, "max_accel": 20000.0,
  "accel_chip": "lis2dw", "accel_rate": 1598.5,
  "center": [162.0, 162.0],
  "axis_minimum": [0.0, 0.0], "axis_maximum": [326.0, 325.0],
  "area": {"min": [10.0, 10.0], "max": [316.0, 310.0]},
  "margin": 10.0,
  "meta": {"software": "v0.14.0-valve-oil-26.12.18.1", "kinematics": "corexy", "printer": "plus5"}
}
```

| Field | Meaning |
|---|---|
| `mode` | `tune` or `verify` |
| `session` | the stamp the reports are named by (`tune-<session>.json`, `verify-<session>.json`) |
| `results_dir` | where the reports and `progress.json` go. Klipper owns `registers.json` there. |
| `motors` | in the order they are measured. `u` is the toolhead's displacement (x, y, z) per mm of this motor with the other motor holding, and its z is 0. `driver` is Klipper's driver name (`tmc2240`, `tmc2209`, `tmc2130`, `tmc2208`, `tmc2660`, `tmc5160`), which sets the clock, blank times, the search space and whether `tpfd` exists. |
| `registers` | the motor's live chopper registers. Tuning compares its winner against these. `tpfd` is absent on a driver without it. |
| `stock` | the driver's stock registers (Klipper's defaults). The speed scan runs on them. |
| `previous` | verify only: the registers before the last save, which verification compares `registers` against. Null in tune mode. |
| `speeds` | verify only: the motor speeds to verify at, the last tune's speed and checkpoints, in mm/s. Null in tune mode. |
| `fingerprint` | copied into the reports, so a result is tied to the setup it was measured on |
| `max_velocity`, `max_accel` | the toolhead's limits |
| `accel_rate` | samples per second the accelerometer delivered before the session |
| `center`, `axis_minimum`, `axis_maximum`, `margin`, `area` | the box every stroke stays in, as phase correction's (`area` may be null). The box is `[max(axis_minimum + margin, area.min), min(axis_maximum − margin, area.max)]` on X and Y. |
| `meta` | anything, copied into the reports |

`start` answers `fail` when the setup isn't valid (naming the field), or when no speed of the scan fits in the box.

## Actions

### `run`

```json
{"action": "run", "run": 17, "motor": "stepper_x", "stage": "search", "kind": "stroke",
 "speed": 64.0, "dir": 1, "registers": {"tbl": 1, "toff": 4, "hstrt": 3, "hend": 2, "tpfd": 4},
 "start": [131.5, 131.5], "end": [192.5, 192.5], "toolhead_speed": 45.255, "accel": 1414.214,
 "dwell": null, "settle": [0.1, 0.1, 0.05],
 "progress": {"done": 120, "total": 900, "eta_s": 1250}, "messages": []}
```

| Field | Meaning |
|---|---|
| `run` | the run's number in the session, from 1. The capture carries it. |
| `motor` | the motor measured, null for `rest` |
| `stage` | `rest`, `scan`, `search`, `validate`, `final` or `verify`, for the status |
| `kind` | `stroke`, or `rest` for a capture with the toolhead still for `dwell` seconds |
| `speed`, `dir` | the motor speed in mm/s and the direction (1 or −1). Null for `rest`. |
| `registers` | null for `rest`. Otherwise the chopper registers the motor's driver holds for this run. Klipper sets the fields that differ and sends the register that holds them once, at a standstill, so no in-between combination reaches the driver. The other motor keeps the registers it had at the session's start. |
| `start`, `end` | the stroke's toolhead X, Y. Klipper travels to `start` first (the previous stroke's `end` when they match). Equal for `rest`. |
| `toolhead_speed`, `accel` | the stroke's toolhead speed (mm/s) and acceleration (mm/s²). Klipper sets `max_accel` to `accel` and `minimum_cruise_ratio` to 0 for the stroke, with input shaping off. |
| `dwell` | `rest` only: the seconds to capture with the toolhead still |
| `settle` | seconds of dwell after the travel to `start`, of capture before the stroke, and of capture after it |
| `progress` | `done` and `total` runs (the total is the plan's estimate and may change), and `eta_s` |
| `messages` | console lines since the last action: the plan, the speed chosen, each motor's outcome, warnings |

The session starts with the rest, then measures the motors in the setup's order. In tune mode each motor gets a scan,
a register search, a recheck of the best candidates, back-to-back rounds against its own and the stock registers,
and, when its tuned registers pass the gate and the scan found other peaks, a verification there. Each motor's
strokes run on registers the session chooses, and the other motor holds the registers it had at the session's start.
In verify mode each motor gets a verification at `speeds`.

A failed run is asked for again with a new `run` number and the same fields, once. A second failure ends the session.
A verification run isn't repeated. Its failure ends that motor's verification as inconclusive.

### `done`

```json
{"action": "done", "report": "/home/qidi/printer_data/config/vo_chopper_tuning/tune-20261218-141500.json",
 "save": {"stepper_x": {"tbl": 1, "toff": 4, "hstrt": 3, "hend": 2, "tpfd": 4}},
 "kept": ["stepper_y"], "summary": ["..."], "messages": [], "progress": {...}}
```

`save` holds the motors whose tuned registers passed the save gate, or is null. Klipper saves them to printer.cfg and
leaves them in the drivers. `kept` lists the motors that keep their registers (no better candidate, no resonance found,
or a failed gate), so Klipper writes their recorded registers back. Verification always answers `save: null` and
lists every motor in `kept`.

### `fail`

`{"action": "fail", "message": "...", "messages": [...]}`. No report is written, and `progress.json` gets `ended`
`fail`. Klipper writes back every motor's
recorded registers and reports `message`.

## Capture (written by Klipper, one per run)

Shake&Tune's record format (`../shaketune/README.md`) with `format` `vo-chopper-tuning-capture`, version 1:
- first record: `{"format": "vo-chopper-tuning-capture", "version": 1, "tool": "chopper_tuning", "created": ..., "params": {...}}`
- sample records: `{"m": "run", "n": <count>}` and `count` × (time, x, y, z) as little-endian f64. Time is print time
  in seconds and x, y, z are the accelerometer's mm/s² after its `axes_map`.
- last record: `{"end": true}`. A capture without it is refused.

| `params` | Meaning |
|---|---|
| `run`, `motor`, `speed`, `dir`, `stage`, `kind` | copied from the action, null where the action's are. A capture that doesn't match the pending run fails the session. |
| `move` | `[t_start, t_end]`, the print times the stroke move starts and ends (`toolhead.print_time` after it). For `rest`, the dwell's start and end. |
| `registers` | the registers read back from the driver after the writes |
| `driver` | `{"temperature": °C or null, "flags": [names of set overtemperature flags]}` read before the run. Any of `otpw`, `ot`, `t120`, `t143`, `t150`, `t157`, or a temperature from 100 °C up to the plausible 165 °C, fails the session (upstream's thermal guard). |

The capture holds samples from `settle[1]` before the stroke to `settle[2]` after it, or the dwell. The steady window
is upstream's, from `move` and the action's speed and toolhead acceleration (motor acceleration = toolhead acceleration
/ |u|): `[t_end − v/a − cruise + g, t_end − v/a − g]`, `g = 0.1·cruise`, both ends inclusive. `cruise` is the run's
planned cruise, which `toolhead_speed`, `accel` and the stroke's length give. Clicks count over the move, from `move`'s
start to its end. A rest is scored over `move`.

A run whose capture can't be scored is a failed run, which is asked for again: fewer than 32 samples in the steady
window (or at rest), a median magnitude that isn't above 0, or registers read back that differ from the action's (`tpfd`
compared only where the action has it). A capture without the end record, of another run, or with a driver too hot,
fails the session.

## `state.json` (private)

Every run made so far, rewritten by each invocation: its stage, motor, speed, direction and registers, and its median,
95th percentile and clicks, or why it failed. Floats are stored as their bits. Each invocation replays the session
from the setup and these runs to reach the next run, so every invocation makes the same decisions.

## `progress.json` (in `results_dir`)

Rewritten by `start` and every `next`, so Valve Oil UI and the VO screen can draw the session as it runs.

```json
{"format": "vo-chopper-tuning-progress", "version": 1, "session": "20261218-141500", "mode": "tune",
 "done": 120, "total": 900, "eta_s": 1250, "ended": null,
 "current": {"motor": "stepper_x", "stage": "search", "speed": 64.0, "dir": 1,
             "registers": {"tbl": 1, "toff": 4, "hstrt": 3, "hend": 2, "tpfd": 4}},
 "scan": {"stepper_x": {"speeds": [20.0, 22.0], "magnitude": [812.0, 845.5], "peak": 64.0, "checkpoints": [104.0]}},
 "candidates": {"stepper_x": [{"registers": {...}, "score": 702.1, "mean": 651.4}]},
 "best": {"stepper_x": {"registers": {...}, "score": 640.2}}}
```

`current` is null at the end, and `ended` is then `done` or `fail`. `total` is an estimate until the end, upstream's
search budget for the first motor's search and the previous motor's candidates after that. A scan's `checkpoints` are
its other checkpoints, the peak left out, once the scan is complete. `candidates` is in measurement order, and `best`
is the lowest score so far. A verification has no `scan`, `candidates` or `best`. Magnitudes are the move medians of
the vector norm in mm/s².

## Tune report (`results_dir/tune-<session>.json`)

```json
{"format": "vo-chopper-tuning-tune", "version": 1, "session": "20261218-141500", "finished": "2026-12-18T14:52:10Z",
 "summary": ["..."], "warnings": ["..."], "meta": {...}, "rest": {"median": 41.2, "p95": 88.0},
 "accelerometer": {"chip": "lis2dw", "rate": 1598.5}, "motors": {"stepper_x": {...}}}
```

Per motor:

| Field | Meaning |
|---|---|
| `driver`, `fingerprint` | from the setup |
| `before`, `after` | the registers before the session and those the motor ends with |
| `outcome` | `saved`, `kept` (no better candidate, a failed gate, or no room for the tuning speed's cruise), or `no_peak` |
| `why` | for `kept` and `no_peak`, one line saying which check failed and by how much, else null |
| `scan` | `{"speeds", "magnitude", "forward", "reverse", "smoothed", "peaks", "peak", "checkpoints", "loudest", "extended", "skipped": [{"speed", "reason"}]}`, speeds in mm/s, `peak` the chosen tuning speed or null, `peaks` every peak of the smoothed curve, `checkpoints` `[{"speed", "reason", "uncertain"}]` with the peak, `extended` the `[from, to]` of each extension |
| `speed`, `measure_time`, `travel` | the tuning speed, the cruise of its runs in seconds, and their motor travel in mm, or null |
| `candidates` | every candidate in measurement order: `{"registers", "mean", "heard", "score", "clicks", "chop_khz", "audible", "start"}`. `start` is the descent start it was measured from, from 0. |
| `validation` | the re-measured candidates per round: `[{"round", "registers", "mean", "score"}]` |
| `winner` | the best rechecked candidate, or null |
| `final` | `{"rounds": [{"round", "current": {"fwd", "rev"}, "tuned": {"fwd", "rev"}, "stock": {...}, "clicks": {"current", "tuned"}}], "lower": {"fwd": n, "rev": n}, "ratio", "tuned", "chosen"}`, each value the round's magnitude in mm/s² for that direction, `stock` only when the stock registers are neither, `lower` the rounds in which tuned was lower, `ratio` `round(mean_current / mean_tuned, 2)`. `tuned` is the registers compared, the winner when the motor kept its own, and `chosen` upstream's pick. Null when the motor's registers weren't measured back to back. |
| `comparison` | upstream's `tune_comparison`: `{"current", "yours", "defaults", "selected", "directions", "lower_by_direction", "skipped"}`, the round magnitudes of the motor's, the stock and the chosen registers, or null |
| `reason` | upstream's `autosave_reason` for a changed motor that isn't saved, or null |
| `verify` | null, or the per-motor part of a verification report (below) when checkpoints were verified in the session |

## Verification report (`results_dir/verify-<session>.json`)

```json
{"format": "vo-chopper-tuning-verify", "version": 1, "session": "...", "finished": "...",
 "summary": ["..."], "warnings": ["..."], "meta": {...}, "rest": {"median": 41.2, "p95": 88.0},
 "motors": {"stepper_x": {"registers": {...}, "previous": {...}, "verdict": "lower", "points": [...]}}}
```

`verdict` is `lower`, `higher` or `inconclusive` (upstream's outcomes, `higher` for its `keep`), and `text` upstream's
verdict line. A motor also has `issues` (`single_speed`, `inconclusive`, `higher`, `near_noise_floor`, `clicks`, or
`incomplete` when it couldn't be compared), `lines` (upstream's report lines), `speeds`, `cruise`, `accel` and
`noise_floor_p95`, the rest's 95th percentile. A point is
`{"speed", "dir", "previous", "registers", "change_pct", "rounds": [change_pct per round], "trend", "clicks": {"previous", "registers"}}`
with `dir` 1 or −1, `previous` and `registers` the mean magnitudes and `trend` `lower`, `higher`, `inconclusive` or
`near_noise_floor`.

## Modules

| File | What it holds | Upstream |
|---|---|---|
| `mod.rs` | the command line | |
| `setup.rs` | `setup.json`, and the box every stroke stays in | |
| `session.rs` | `start` and `next`, `state.json`, the captures and the actions | `collect.measure_move`'s scoring and retry, `ThermalGuard` |
| `engine.rs` | the session's decisions, replayed from the runs so far | `find_speed.scan`, `collect.run_descent`, `validate_top`, `block_rivals`, `back_to_back`, `report_winner`, `planned_moves`, `search.seed_start`, `review.comparison`, `autosave_reason`, `tune.collect_args`, `autosave_review`, `verify._plan`, `_measure` |
| `metrics.rs` | a run's score from its samples | `metrics.py`, `collect.steady_window` |
| `peaks.rs` | the scan's peaks and checkpoints | `peaks.py` |
| `plan.rs` | stroke lengths, scan speeds and cruise times, and the stroke through the centre | `find_speed.py`, `collect.travel_for`, `fit_measure_time` |
| `search.rs` | the descent, its starts and budget, the scores, the ranking | `search.py`, `analyze.aggregate`, `rank` |
| `tmc.rs` | the drivers, the registers, the search space, chopper frequencies | `tmc.py` |
| `verify.rs` | a verification's comparison and verdict | `verification_report.py`, `check_results.comparisons`, `review.change_percent` |
| `report.rs` | the reports, the closing lines, `progress.json` | |
| `reference.rs` | the tests against `testdata/` | |

The constants keep upstream's names: `SCAN_*` and `MEASURE_TIME` are `find-speed`'s and `collect`'s defaults (20 to
120 mm/s in steps of 2 with a 1 s cruise, then 1.25 s), `VALIDATE` 3, `VALIDATE_EXTRA_ITERATIONS` 2,
`MAX_VALIDATE_ROUNDS` 4, `BACK_TO_BACK_ROUNDS` 4, `CANDIDATE_FIRST` `(F, T, T, F)`, the 30 kHz audible limit with a
0.25 weight, and `SEARCH_SPACE` (TBL 1 to 3, TOFF 1 to 8, HSTRT 0 to 7, HEND 0 to 15, TPFD 0 to 15 where the driver has
it, hysteresis up to 15). Means are `statistics.mean`'s exact ones, medians and percentiles numpy's, and rounding
Python's.

## Checking against upstream

`scripts/chopper_tuning_reference.py` runs upstream's own Python at the pinned commit and writes `testdata/`. The Rust
tests reproduce its metrics, peaks, valid register sets, chopper frequencies, descent path, validation, final rounds,
verdicts and save gate.

```
uv run --with numpy python3 -I scripts/chopper_tuning_reference.py <upstream checkout at b569440>
```

`--check` compares with the committed files instead. `scripts/chopper_tuning_simulate.py` answers each run with a
capture from the same simulated motor, for `installer/tests/interface/test_chopper_tuning.py`.

## Where it differs from upstream

| Change | Upstream | Here |
|---|---|---|
| The stroke | `FORCE_MOVE` of one stepper with the other X/Y motor off, re-homing every 400 moves or on drift | a single-motor toolhead move through the calibration centre with the other motor holding, so nothing homes. Toolhead speed and acceleration are the motor's times \|u\|. |
| Travel | 0.4 of the axis span, `--accel` or `max_accel` / 10 | what fits the box around the centre, and `max_accel` / 10. A scan speed whose stroke doesn't fit, or that is faster than `max_velocity` allows, is skipped and listed. |
| The noise floor | a rest measurement at the start of each run | one rest of 1.25 s at the session's start, used by every verification in it |
| Who decides and who moves | one host process over the API socket | this program plans each run and Klipper makes it |
| Saving | one decision for the batch of motors, refused when any motor fails the gate | each motor's own gate: its winner differs from its registers, was lower in 4/4 rounds each way, the ratio rounds above 1.00, the scan is complete, and at other checkpoints a verification in the session says `lower` |
| Checkpoints | block autosave, verified by a separate `CHOPPER_VERIFY` and saved by hand | verified in the same session right after the motor's back-to-back rounds, and the save follows upstream's verdict |
| Verification at one speed | refused | allowed, and inconclusive (`single_speed`) as upstream's report would say |
| A failed run | tried twice, then the candidate scores as failed in the search, and the scan, the rechecks or the rounds stop | tried twice, then the session fails. A verification's failed run makes that motor inconclusive, as upstream's report does. |
| A tuning speed whose cruise doesn't fit | the run stops | the motor keeps its registers and the session goes on |
| Clicks | over the streamed capture | over the move, from `move`'s start to its end |
| Resume, CSV captures, raw sample storage, the audible skip, `klipper_tmc_autotune` handling, rails | supported | not needed. Each run is scored as it arrives and nothing is skipped as audible. |
