# Safety

What must never happen, in the maintainer's order:

1. A printer that can't start or can't be recovered.
2. A print that Valve Oil fails.

Everything else, the UI included, ranks below both. When the safe choice for one property breaks another, the higher rank wins, and `properties.yaml` records the exception and why.

`scripts/check_safety.py` holds the code to these properties. The maintainer runs it by hand, now and then, and `.github/workflows/safety-deep.yml` runs the deep run when started by hand. It isn't one of `scripts/check_changed.py`'s checks, so neither a contributor's checks nor CI's run it, and it gates no release (maintainer decision, 2026-12-15). A full run at PR depth takes about 3.5 hours with `--jobs 4` and much of the machine's memory, so run one printer (`--printer`) or one part (`--only`) at a time while working. When it fails, fix the code. Never weaken a property, or add an exception or a known counterexample, to make it pass. Bring the counterexample to the maintainer instead.

## Files

- `properties.yaml`: each property with its id, rank, and plain sentence, and the exceptions with their reasons.
- `start-states.yaml`: the lifecycle operations, and the states operators reach that every operation and flow starts from, each with the builder that makes it.
- `unreached.yaml`: installer call sites that can change the printer and that no scenario reaches, each with the reason.
- `known.yaml`: counterexamples whose fixes are still landing, each with its replay id and issue. The check warns on each and fails once one stops happening, so the entry goes with its fix.

The code owner reviews every change to these files.

## What the checks do

- **Crash points.** Each lifecycle operation runs on each printer from each start state. Power is cut before each change it makes, everything not yet flushed to storage is lost, and the fake printer boots and runs the next run. Then the rank-1 properties are checked. Each operation also runs once with each command it starts failing.
- **Back to stock.** After each of those runs an uninstall runs, and S1.6 compares the printer with the start state's reference, the same printer had Valve Oil never been installed. A restore compares with the reference holding the restored backup's configuration. Uninstall may leave only what `UNINSTALL_KEEPS` in `installer/tests/safety/properties.py` lists, each entry with the documented reason, and Valve Oil's own settings in `saved_variables.cfg`.
- **Orderings.** Each print, Box, and calibration flow runs on each printer from each start state, with Klipper's background timers running. At each point where something could arrive on the printer, one event is injected and the rank-2 properties are checked. The event can be a timer or handler the printer registered, an operator command, a sensor, or a failure.
- **Regressions.** Bugs that shipped are put back one at a time from `installer/tests/safety/regressions/`, and each must fail its property. A rank-1 regression must also hold its property without its patch.
- **Coverage.** An installer call site no scenario reaches fails unless `unreached.yaml` lists it. A command with no stand-in fails. A Klipper background actor without a `# vo-actor:` line fails `scripts/check_actors.py`.

A pass holds only as far as the stand-ins match QIDI's code and the printer's hardware. Each property names the stand-ins it rests on. A pass never means safe on hardware.

## Operator commands

The maintainer's decisions on what the operator sends:

- During a print, Valve Oil guards the operator's commands that move or home the toolhead. While a print runs or is paused, `vo_print_guard` refuses G28, G29, BED_MESH_CALIBRATE, Z_TILT_ADJUST, probing, QIDI's MOVE_SCREW1 to 4, QIDI's M4029 to M4032 and M901, and the calibrations and nozzle tools that home, when they come from the operator, which is Klipper's gcode/script endpoint. While a print runs, it also refuses PARK, G27, QIDI's CLEAR_NOZZLE and CUT_FILAMENT_1, G91, and a G92 that sets X, Y, or Z. Paused, the operator may still park, clean the nozzle, cut filament, jog, and set G92, because RESUME goes back to the print and puts its frame back. While a print runs or is paused, it also refuses SDCARD_RESET_FILE, which would end the print without the cancel, QIDI's TRY_INTO_EXTRUDER and FILAMENT_IN_OUT_HOTEND, which extrude where the toolhead is, and QIDI's TOOL_CHANGE_START, which drops the print's moves until the file's TOOL_CHANGE_END. It refuses RESUME_PRINT while the toolhead's filament switch sees no filament, applying RESUME's check. `print_guard.py` holds the lists. A tool change the print file didn't send, to a tool whose slot is on no connected Box, is refused by `vo_box_flow_recovery`. The print file's own commands and those a flow sends inside a command never pass through the guard. Valve Oil's own moves to the chute, its wipes, a cancel's park, and RESUME set absolute moves and print start's frame first, so a G91 or G92 that got through can't send them out of bounds. The ordering check sends every operator command through the endpoint and judges those that move the toolhead mid-print at both depths. A counterexample from one is a defect.
- When the operator's command homes or probes Z with a part on the bed after a print has ended, removing the part first is the operator's responsibility. This covers motors turned off by the idle timeout or `vo_motors_off` followed by the operator's PARK, G27, LAZY_HOME, M604, M901, RESTORE_FACTORY_SETTINGS, PRINT_START, OPTIMIZED_PRINT_START_HOME, or PREPARE_FILAMENT_DRY, and the operator's pause or T_MANAGER that pauses after the print's PRINT_END. `properties.yaml` records it as an S2.9 exception. It holds from the print's PRINT_END, or once no print is running or paused, until the next print starts. During a running or paused print S2.9 holds as written, and a flow or background actor that homes Z onto the part after the print, such as the unload in #563, still breaks it.

## Replaying a failure

Each failure prints a replay id. `python3 scripts/check_safety.py --replay <id>` runs that case alone.

## Not covered

- Host stalls and timing, such as a slow main loop, a late MCU reply, or a full Box move queue.
- QIDI behavior the stand-ins get wrong. The real-module harness that checks them needs QIDI's binaries and stays off CI.
- QIDI's Klipper, which runs only before an install and after uninstall. The checks run Valve Oil's Klipper.
- The Rust services' own file writes, which are atomic and flushed and are reviewed in each change.
- The resonance sweep, Shake&Tune, chopper tuning, and phase correction. They measure through the accelerometer or the closed-loop drivers' encoders, which the harness has no stand-ins for, so the ordering check doesn't run them.
- These shipped rank-1 bugs, which no regression puts back:
  - `/sbin` replaced by QIDI's Format External Storage (PR #334). The state can't start before Valve Oil runs, and only an install repairs it. Uninstall, restore, and the name migration from it leave it unable to start, so S1.1 would fail on QIDI's breakage. The maintainer decides whether those runs repair `/sbin` too.
  - #390, a rollback of a host file patched under the tltg names. The tltg-era start state has this release's host patches, and an earlier release's patched files would need that release's patcher.
  - #445, unmarked earlier update-check units running beside the new ones. The tltg-era start state has those units, but the boot runs only this release's update check, so it can't see the two run together.
  - PR #527, the Klipper config committed before the system changes. A failed system change puts back the Valve Oil Klipper the printer had, and every installed start state has this release's, so the new config still loads.
  - The window in `bootstrap.copy_bundle`. The installer copies the bundle only at the printer's own paths, which no fake printer has.
- The tltg-era start state's Klipper modules, Valve Oil's Klipper, the bundle folder, and host files other than the update check's units and its enrollment under their earlier names. The Klipper load the check runs loads the macros' config sections from this checkout by their current names, and the modules must match them. The installer moves the bundle from `~/tltg-optimized-macros` only at the printer's own paths, which no fake printer has. An earlier release's host files would need that release's installer.
- QIDI's firmware update from a printer without Valve Oil's installed state (`firmware_update` from `stock`, `qidi_update`, and `earlier_usb`, scenarios.py `NOT_COVERED`). The install reads every board as a new install does, and from `stock` the update brings the THR to Valve Oil's image. The stand-ins have no board tools to read or flash a board with.
