# Tools

[← Back to the README](../README.md)

Run these from Fluidd's console or macro controls after installing and restarting Klipper.

| Command | What it does |
|---|---|
| [`VO_TEST_PROBE CONFIRM=1`](#nozzle-load-cell-check) | Checks that the nozzle load cell responds to light pressure. No motion. |
| `VO_PROBE_ACCURACY_CENTER [SAMPLES=20]` | Homes, moves to the bed center (`X195 Y195` on the Max 4) at `Z10`, and runs Klipper's `PROBE_ACCURACY`. |
| [`VO_CORNER_BED_SCREW_CHECK`](#bed-screws) | Homes, runs `Z_TILT_ADJUST`, then `SCREWS_TILT_CALCULATE`. |
| [`SCREWS_TILT_CALCULATE`](#bed-screws) | Klipper's bed screw adjustment helper. |
| [`BED_SCREWS_ADJUST`](#bed-screws) | Klipper's by-hand bed screw helper, with a sheet of paper at each screw. |
| `VO_RESET_TOOL_MAPPINGS` | Restores QIDI Box tool-to-slot mappings to T0 → 1A, T1 → 1B, and so on. Idle only. |
| [`VO_FILAMENT_SENSOR ENABLE=0`](#external-spool-runout-sensor) | Stops the external spool's runout sensor from pausing prints. |
| [`VO_BOX_MOTION`](qidi-box.md#load-and-unload-speed) | Shows or sets QIDI Box load and unload speeds. |
| [`VO_BED_SOAK BED=100 CHAMBER=60`](#bed-soak-test) | Measures how long the bed and chamber take to reach temperature and the bed to stop moving. |
| [`VO_BED_DRY TEMP=50 HOURS=12`](#drying-filament-on-the-bed) | Dries filament on the bed between prints. `VO_BED_DRY_STOP` stops it. |
| [`SHAPER_CALIBRATE SWEEPING_PERIOD=0`](#input-shaper-calibration) | Input shaper calibration with QIDI's resonance test instead of the newer sweeping one, for one run. |
| [`SAVE_CONFIG RESTART=0`](#saving-without-a-restart) | Saves calibration results to `printer.cfg` without restarting Klipper. |
| [`RELOAD_GCODE_MACROS`](#reloading-macros) | Puts macros you edited into use without restarting Klipper. Valve Oil's Klipper only. |
| [`M300 S<Hz> P<ms>`](#beeper-songs) | Plays a note on the beeper. |
| [`COMPARE_BELTS_RESPONSES`, `AXES_SHAPER_CALIBRATION`, `CREATE_VIBRATIONS_PROFILE`, `AXES_MAP_CALIBRATION`, `EXCITATE_AXIS_AT_FREQ`, `VO_SHAKETUNE_HOLD`](#shaketune) | Shake&Tune's tools, and Valve Oil UI's live accelerometer view. |

## Bed screws

On the Max 4, Plus 5, and Q2, the VO screen's **Settings → Calibration → Bed screws** and Valve Oil UI's **Tune → Bed** check the bed screws. **Check bed screws** homes if the printer isn't homed, levels the bed with Z tilt unless it's still leveled, then probes beside each screw, and shows the bed from above with a dial at each screw. The dial reads like a clock face. Its arc shows how far to turn the screw, from 12 o'clock, and its arrow shows which way. `01:15` is one full turn and a quarter. The front left screw is the base the others are measured against, so leave it as it is. A screw within 6 minutes of a turn shows **Level**. Turn the others, then choose **Check again**. While the printer is still homed, it probes the screws again without homing or leveling.

Klipper's `BED_SCREWS_ADJUST` still runs from the console or Valve Oil UI's **Tools** menu on the Max 4, Plus 5, and Q2. It lowers the nozzle to each screw in turn. Slide a sheet of paper under the nozzle and turn the screw until the paper drags slightly. Choose **Adjusted** if you turned it a lot, or **Accept** to go on to the next screw, and **Abort** to stop. While it runs, the VO screen opens its Bed screws page by itself and wakes up for it.

Neither shows during a print. The Smart 5 has no bed screw positions set up, so it has neither.

## Nozzle load-cell check

`VO_TEST_PROBE CONFIRM=1` checks that the nozzle load cell responds to light pressure. It does not move, home, heat, or change calibration. In Fluidd's macro controls, enter `1` in the `CONFIRM` field.

**Before you start:** the printer must be idle with all heaters off, and the nozzle and bed below 40 °C. Make sure you can reach the nozzle and it's clear of the bed. **Do not home to prepare for this test.**

Follow the console prompts. It takes about 40 seconds:

1. Leave the nozzle alone through `DO NOT TOUCH` and `Measuring...`.
2. At `GET READY TO PRESS`, get ready. At `PRESS`, press lightly upward on the nozzle and hold.
3. When told to stop pressing, let go and leave the nozzle alone through `DO NOT TOUCH` and `Measuring...`.

The result is one of:

- `RESPONSE_DETECTED`: the readings look correct.
- `NO_RELIABLE_RESPONSE`: the sensor did not respond as expected.
- `INCONCLUSIVE`: there was not enough difference between pressing and not pressing to tell, or the test stopped early.

> [!WARNING]
> **A detected response does not verify the homing trigger or certify safe homing.** For any other result, do not press harder, and do not home or probe until the cause is understood. `QUERY_PROBE` cannot check this sensor. `VO_PROBE_ACCURACY_CENTER` and `VO_CORNER_BED_SCREW_CHECK` both home, so they are not safe tests for a suspected failed sensor.

## External spool runout sensor

```gcode
VO_FILAMENT_SENSOR ENABLE=0
VO_FILAMENT_SENSOR ENABLE=1
```

`ENABLE=0` stops the external spool from pausing the print when its runout sensor trips. The toolhead sensor still reports its events and the external spool's runout status. `ENABLE=1` turns automatic pausing back on. The setting goes back to enabled when Klipper restarts. QIDI Box runout handling stays on either way.

> [!WARNING]
> With `ENABLE=0`, ignore filament-runout warnings on the printer screen. Don't interact with them; the print continues, and the warning only reports the sensor event.

The console shows when the toolhead sensor trips and whether it will pause.

![Filament sensor console output](../.github/images/vo-filament-sensor-console.png)

## X/Y step-loss monitor

On the Max 4, X and Y are driven by QIDI's closed-loop motors. When one slips, for example when the toolhead hits a curled part or a belt binds, the rest of the print is shifted and QIDI's software doesn't notice. The step-loss monitor checks both motors about twice a second while X and Y are homed and pauses the print when one slips. Printers without closed-loop X/Y motors, such as the Plus 5 and Smart 5, aren't affected.

It's **on by default**. To turn it off, run this in Fluidd's console with [recovery](#correcting-the-position-after-a-slip) off, or set it back to `1` to turn it on again. Neither needs a restart.

```gcode
SAVE_VARIABLE VARIABLE=vo_step_loss_monitor VALUE=0
```

**When a motor slips:**

- During a print, the print pauses. The console shows a message such as `!! The stepper_x motor slipped 14 step cycles (10.9 mm of belt), so the toolhead is no longer where Klipper thinks it is. Home X and Y before moving it again. The print is paused.`, and Fluidd's warning banner shows how far each motor has slipped since X and Y were homed.
- During print start, before the first layer, the printer cancels the print instead. The VO screen keeps the filename and the motor that slipped on screen. **Details** shows when it happened and the equivalent belt travel, not how far the toolhead moved. Check that the toolhead path is clear and home X and Y together before moving it. After you return to **Home**, the last print shows **Auto-cancelled** there and on Home in Valve Oil UI.
- With no print running, the console shows the same message without pausing.
- During input shaper calibration (`SHAPER_CALIBRATE` or `TEST_RESONANCES`), the message also says where the test was, for example `It happened during the resonance test on X, between 98 and 104 Hz, so the test's results above 98 Hz may be wrong.` The test carries on with the toolhead off position. Home X and Y and run the calibration again.
- On Valve Oil's Klipper, the message ends by saying whether Klipper was held up just before the slip, for example `In the 5 s before it, Klipper's main loop was held for 2.41 s and the boards ran out of steps, the next ones 460 ms late, which can slip the motors.` A slip with `the boards didn't run out of steps` came from the printer itself, such as the toolhead catching on the part or a belt binding. Include the message when you report a slip.
- The warning stays until X and Y are homed again. Homing X and Y keeps the print's bed mesh.
- **Resume** after a slip homes X and Y first, from the chute where the pause parked. The layers after it can sit up to about a millimetre off the ones before. To avoid that, run `VO_STEP_LOSS_CORRECT` (below) before **Resume**, and the resume won't home.

The monitor catches a slip of one step cycle (0.78 mm of belt) or more, within about 0.7 seconds of it happening. The pause waits for the G-code line that's running to finish, so a long command, such as a QIDI Box filament change, runs to its end first. Filament cuts aren't checked, since pressing the cutter can make the motors report a slip that didn't move the toolhead.

### Correcting the position after a slip

A slipped motor reports exactly how far it fell behind, so Klipper's position can be moved to where the toolhead really is without homing. That's more exact than homing again, which can land up to about 1 mm off on the Max 4.

Recovery is **off by default**. Turning it on keeps the step-loss monitor on as well:

```gcode
SAVE_VARIABLE VARIABLE=vo_step_loss_recovery VALUE=1
```

With it on, the first slip in a print doesn't pause it. The nozzle retracts and lifts, Klipper's X/Y position is corrected by the slip, and the print carries on from where it was. The console says what it corrected.

What it can't fix:

- **What printed before it stopped.** About 1 to 3 seconds of printing lands out of place and stays in the part as a scar.
- **Whatever made the motor slip.** It will likely happen again, so recovery runs once per print. A second slip, a slip during the recovery, or motors that don't answer pause the print as without recovery.

During print start, a slip still cancels the print.

Outside a print, run `VO_STEP_LOSS_CORRECT` to correct the position after a slip instead of homing. It doesn't move the toolhead.

## Input shaper calibration

Input shaper calibration, from `SHAPER_CALIBRATE` in the console or the printer's screen, runs the newer resonance test from upstream Klipper. It adds a slow back-and-forth on top of QIDI's shaking, which gives steadier results on a printer with some friction in its rails or belts. On a printer in good shape both tests give about the same answer. Valve Oil UI runs input shaper calibration from [Shake&Tune](#shaketune)'s input shaper on Tune → Motion, which uses and saves the low vibrations shaper for each axis and draws each shaper's effect.

**What's different:**

- The toolhead wanders up to about 20 mm either side of the test point along the axis being tested. The test takes as long as before, about two minutes per axis.
- The console says which test ran.
- With [Valve Oil's Klipper](klipper.md), a test along X or Y that would take the toolhead past the axis limits stops before it moves. If Klipper falls so far behind during the test that the motors would run out of steps, the toolhead slows to a stop and the console says `Klipper fell behind during the resonance test, so it stopped the toolhead. The test can be run again.` Run it again.
- With [Valve Oil's Klipper](klipper.md), the console names the fans running when the test starts, for example `Fans running: cooling_fan, hotend_fan.` Their vibration can show up in the result. Turn them off, or let the nozzle cool for the hotend fan, and run the test again. Fans that run whenever the motors are on, such as the mainboard fan, aren't named.
- On the Plus 5 and Smart 5 the newer test shakes a little less hard, to stay within what the printer's motors can do. The console says `ACCEL_PER_HZ lowered from 150 to 147` on the Plus 5 or `ACCEL_PER_HZ lowered from 150 to 94` on the Smart 5.
- On the Q2, `SHAPER_CALIBRATE` keeps QIDI's 20 to 150 Hz range and shakes at 130 mm/s² per Hz instead of QIDI's 150, with either test, so the newer test stays within the Q2's `max_accel` of 20000: at 150 it would need 22900 mm/s². A `FREQ_END=` or `ACCEL_PER_HZ=` you add applies instead, and a newer test it takes above `max_accel` stops before the toolhead moves, as on the other printers. `TEST_RESONANCES` lowers it to 147, as on the Plus 5.

To run QIDI's test instead, for example to compare the two:

```gcode
SAVE_VARIABLE VARIABLE=vo_resonance_sweep VALUE=0
```

Set it back to `1` for the newer test. It applies from the next calibration, including the one on the printer's screen, without a restart.

For a single run, add these to `SHAPER_CALIBRATE` or `TEST_RESONANCES`:

| Parameter | Default | What it does |
|---|---|---|
| `SWEEPING_PERIOD=` | `1.2`, or `0` while `vo_resonance_sweep` is `0` | Seconds for each slow back-and-forth. `0` runs QIDI's test. |
| `SWEEPING_ACCEL=` | `400` | Acceleration of the slow back-and-forth, in mm/s². |
| `ACCEL_PER_HZ=` | `accel_per_hz` in `printer.cfg`, `150` on the Max 4, Plus 5, and Q2, lowered for the newer test on the Plus 5, Smart 5, and Q2; the Q2's `SHAPER_CALIBRATE` uses `130` with either test | How hard the toolhead shakes, in mm/s² per Hz tested. Applies to both tests. |

If you set `ACCEL_PER_HZ`, `SWEEPING_ACCEL`, or `FREQ_END` so high that the test would go over the printer's `max_accel`, it stops before the toolhead moves and says so. Lower one of them.

## Shake&Tune

Valve Oil includes [Shake&Tune](https://github.com/Frix-x/klippain-shaketune)'s tools, on QIDI's Klipper and [Valve Oil's](klipper.md). Run them from Valve Oil UI's Tune → **Motion** tab, which also lists past results and draws them, or from the console under Shake&Tune's own command names. From the console, home the printer first. Motion homes it for you. Each tool moves the toolhead, then analyzes for up to a minute or two while the console waits. Motion shows on printers with a `[resonance_tester]` section.

| Command | What it measures | Takes about |
|---|---|---|
| `COMPARE_BELTS_RESPONSES` | Shakes the toolhead along each belt's direction and compares the two belts' resonances. Similar curves mean similar tension. | 5 minutes |
| `AXES_SHAPER_CALIBRATION [AXIS=x\|y\|all] [APPLY=1]` | Input shaper calibration per axis, with the spectrum, each shaper's effect, and a damping ratio. Then each measured axis uses its low vibrations shaper, and the shapers are saved to `printer.cfg` without restarting Klipper. `APPLY=0` leaves the shapers as they were. | 2 minutes per axis |
| `CREATE_VIBRATIONS_PROFILE [MAX_SPEED=200] [SPEED_INCREMENT=2] [ACCEL=3000] [SIZE=100]` | Moves at a range of speeds and angles and shows where the printer vibrates most, to choose print speeds. Needs input shaping set up. | 15 to 30 minutes |
| `AXES_MAP_CALIBRATION` | Moves X, Y, then Z up and works out how the accelerometer is mounted, as an `axes_map`. | 1 minute |
| `EXCITATE_AXIS_AT_FREQ FREQUENCY= [AXIS=x\|y\|a\|b] [DURATION=30]` | Shakes at one frequency, to find what rattles. | as long as `DURATION` |
| `VO_SHAKETUNE_HOLD AXIS=x\|y FREQUENCY= [DURATION=120]` | Shakes X or Y at one frequency from 5 Hz up to the resonance test's highest, at its acceleration per Hz. Valve Oil UI's Motion tab starts it as **Shake** and changes the frequency while it runs. It refuses during a print, and stops at `DURATION`, 2 minutes at most. | as long as `DURATION` |

They take Shake&Tune's other parameters too, such as `FREQ_START`, `FREQ_END`, `HZ_PER_SEC`, `ACCEL_PER_HZ`, `Z_HEIGHT`, `TRAVEL_SPEED`, `MAX_SMOOTHING`, `SCV`, `MIN_SPEED` for the vibrations profile, and `X_POS` and `Y_POS` for `EXCITATE_AXIS_AT_FREQ`. The belt comparison and input shaper tests shake with [the same resonance test as input shaper calibration](#input-shaper-calibration), and lower `ACCEL_PER_HZ` the same way on the Plus 5, Smart 5, and Q2, to 147 on the Q2 as on the Plus 5.

**Results** are saved in `config/vo_shaketune/`, in a folder per tool, as data Valve Oil UI draws rather than images. The newest 10 of each tool are kept. Picking a tool on Motion shows its newest result where the live view was, with any warning the analysis gave, and its past runs to open. One input shaper calibration of both axes is one run.

**Input shaper** shows at the top which shaper each axis uses and whether it's saved, then each axis's two recommendations. **For low vibrations** gives the cleanest walls, and a calibration uses it. **For performance** allows higher accelerations with a little more ringing. **Use** switches an axis to the other one and saves it to `printer.cfg` at once, without restarting Klipper. Saving writes any other calibration waiting for `SAVE_CONFIG` too.

### The live view

While Motion's **Live** is open on an idle printer, it shows the toolhead's accelerometer live: the spectrum of X and Y, with **Sum** and Z a tap away, a waterfall of the last few seconds, each axis's signal and level, and the strongest resonances marked on the spectrum. The live view also shows while a test runs. Then Motion draws the response as the sweep passes each frequency, or shows which speed, angle, or move is being measured. The test's own result replaces it when the analysis ends.

- **Tap test** needs no motion. Start it and knock the toolhead once, and Motion lists the resonances it rang at. It gives up after 15 seconds without a knock.
- **Shake** holds X or Y at one frequency, and follows the slider while it runs, to find what rattles at a given frequency. It needs the printer homed, moves to the test point first, and stops when you press **Stop**, after 2 minutes, or when you close the page.

The live view is off during a print, paused or running, and stops when one starts. The accelerometer stops measuring within 10 seconds of the last page showing Motion closing. After 10 minutes with no test or Shake running, the live view pauses until you resume it, since the toolhead board is much busier while its accelerometer measures.

### What's different from installing Shake&Tune yourself

- The analysis runs as its own program at low priority, not inside Klipper. Klipper doesn't load Shake&Tune's graphing libraries or keep every accelerometer reading in memory, which stalled Klipper on long tests (`Timer too close` during the belt comparison).
- Damping ratios are measured where the resonance's power halves. Shake&Tune measures them higher up the peak and reads them about a third low, so expect higher damping ratios than Shake&Tune gives for the same printer.
- It takes [WobbleScope](https://github.com/mjonuschat/wobblescope)'s corrections to Shake&Tune's analysis:
  - **Belt comparison.** One belt much stronger than the other over 30 Hz or more lowers the mechanical health, and the result names the belt and the range. Peaks and the similarity count only the tested range. Peaks at the ends of the range are found, pairs are limited to 10 Hz apart and listed by frequency, and each belt's difference is read from its own curve. A flat curve, such as from a dead accelerometer, reads 0% and **Mechanical issue detected**.
  - **Input shaper.** The analysis and the shaper search reach the end of the tested range, and the result warns when the best shaper is at the top of it, since the resonance may be higher. A shaper that can't handle the measured damping is listed with a warning instead of stopping the analysis. The damping ratio is no longer widened by a second peak beside the first. An all-zero recording is reported as flat.
  - **Axes map.** It says when it can't determine the map, or saw no motion, instead of suggesting a wrong `axes_map`. Z comes from gravity when the X and Y moves agree with it, and a mirrored reading is warned about.
  - **Vibrations profile.** Only the part of each pass at constant speed is analyzed, and from 100 mm/s the passes are longer where the bed allows. Speeds still too short to measure fully are listed in the result. The speeds always include `MAX_SPEED`. A good angle range across 0° is one range, and a profile with no good range says so.
- Its own fixes, for the belt comparison's peak table, a perfect mechanical health score reading `Unknown`, and tests that could set the acceleration to 0.
- No PNG graphs, and the `dpi` option does nothing.

If you installed Shake&Tune yourself, the installer removes it and says so. That covers its folder, its link in QIDI's Klipper, its entry in Moonraker's update manager, its links and `[include]` lines in the config folder, and your `[shaketune]` section. Your earlier results in `config/ShakeTune_results/` stay. Uninstalling Valve Oil doesn't put Shake&Tune back.

## Chopper tuning

A motor's driver holds the current in each coil by switching it on and off many thousand times a second. Five driver settings (`TBL`, `TOFF`, `HSTRT`, `HEND`, and `TPFD`) shape that switching, and they change how much the motor shakes, how much torque it has, and how it sounds. QIDI leaves them at the driver's defaults, which suit no motor in particular. Chopper tuning tries settings on each X and Y motor at the speed where it shakes most, measures the toolhead's vibration with the accelerometer, and keeps the quietest settings that beat the ones you have.

It runs on the Plus 5, the Q2, and the Q2C, whose X and Y motors have TMC2240 drivers. The Max 4's closed-loop motors and the Smart 5's motors have no settings it can change, so their Tune → Motion has no Chopper tuning, and the commands say why they can't run. It also refuses while [TMC autotune](klipper.md#modules-you-added-to-klipper) sets the same settings for X or Y.

Run it from **Chopper tuning** in the list on Valve Oil UI's Tune → Motion screen, or from the console:

| Command | What it does | Takes about |
|---|---|---|
| `VO_CHOPPER_TUNING_CALIBRATE [STEPPER=]` | Finds each motor's loudest speed, tries settings there, and saves the winner when it shakes less than your settings every time in both directions. | up to 25 minutes per motor |
| `VO_CHOPPER_TUNING_VERIFY [STEPPER=]` | Measures the saved and the previous settings in turns and reports whether the saved ones shake less. It changes nothing. | 5 minutes |
| `VO_CHOPPER_TUNING_RESTORE [STOCK=1]` | Goes back to the settings before the last save, or with `STOCK=1` to the driver's defaults. | |
| `VO_CHOPPER_TUNING_STOP` | Stops tuning or verification after the current stroke. **Stop** in Tune → Motion does the same. | |
| `VO_CHOPPER_TUNING_STATUS` | Says whether each motor is on its default, tuned, or kept settings. | |

Home the printer first, from the console. The card homes it for you. The strokes run along each motor's diagonal through the bed centre, in the same area as [phase correction](#phase-correction), so clear the whole bed. Both commands are refused during a print. Tuning stops if a driver runs hot, and says which one.

**What it saves.** The new settings go into the drivers at once and into `printer.cfg`'s saved settings, without restarting Klipper. When tuning finds nothing better for a motor, or finds no clear loud speed, the motor keeps its settings and the report says why. Homing still runs on the driver's defaults, so X and Y home as they did before tuning.

**Run phase correction again after a save.** Phase correction is measured with the driver settings in place, so a motor with new settings shows as setup changed and isn't corrected until you calibrate it again. In Full calibration, chopper tuning is optional, and after a save phase correction asks to be calibrated again before the bed mesh.

**Listen after tuning.** Settings that switch slowly can whine. Tuning prefers settings above about 30 kHz but can still choose a slower one that shakes much less. If the motors whine afterwards, run `VO_CHOPPER_TUNING_RESTORE`.

**Results** are in `config/vo_chopper_tuning/`. `registers.json` holds the previous and default settings, and the newest 10 tuning and verification reports are kept. A QIDI firmware update keeps them. Uninstall leaves the reports and takes the saved settings out of `printer.cfg`, so the drivers go back to their defaults.

**What's different from installing chopper-autotune yourself.** This is [chopper-autotune](https://github.com/anton-vinogradov/chopper-autotune)'s method, built into Valve Oil. The strokes move the toolhead with both motors on, so the printer stays homed and never homes on settings being tried. A second loud speed found in the scan is checked in the same run instead of a separate verify. It doesn't tune the run current, the extruder, or belts.

## Phase correction

A stepper motor doesn't turn perfectly evenly. Within every 4 full steps (0.78 mm of belt on these printers) it runs a little ahead and a little behind, the same way each time. The toolhead picks that up as vibration at the motor's own frequencies, one cause of fine vertical lines on walls. Phase correction measures each X and Y motor's ripple with the toolhead accelerometer, then lands each step a few microseconds earlier or later to cancel it. Nothing is flashed, and the motors' current and drivers stay as they are. On the Plus 5, the Q2, and the Q2C, run [chopper tuning](#chopper-tuning) first, since phase correction is measured with the drivers' settings in place.

It runs on [Valve Oil's Klipper](klipper.md) on the Plus 5, the Max 4, and the Q2. The Smart 5's motors have no driver it can use, so its Tune → Motion has no Phase correction, and the commands say why they can't run. On the Plus 5, with the correction on, motor vibration measured 89% lower on X and 83% lower on Y, and all toolhead vibration above 20 Hz 59% and 46% lower. In a test tower, walls printed at 40 mm/s came out clearly smoother with it on. At 80 mm/s and faster the difference was small.

**On the Max 4** phase correction removes the motors' second and fourth harmonics, at 2 and 4 times their electrical frequency. Their first harmonic changes each time the closed-loop drivers power on and as the printer warms, so a saved correction can't follow it, and it stays as it is. On the test Max 4 the second and fourth harmonics measured 90% lower on X and 82% lower on Y. How much motor vibration is left overall depends on each power-on's first harmonic. The Max 4 is corrected from the first home after Klipper starts, and again after each time the motors turn on.

Run it from **Phase correction** in the list on Valve Oil UI's Tune → Motion screen, or from the console:

| Command | What it does | Takes about |
|---|---|---|
| `VO_PHASE_CORRECTION_CALIBRATE [STEPPER=] [SPEEDS=] [MAX_SPEED=250] [ACCEL=4000]` | Measures each motor at speeds from about 20 to 270 mm/s, saves the correction, and switches it on. | 12 minutes |
| `VO_PHASE_CORRECTION_VERIFY [STEPPER=] [SPEEDS=] [REPEATS=3]` | Measures with the correction off and on in random pairs and reports how much vibration it removes. It changes nothing. | 8 minutes |
| `VO_PHASE_CORRECTION_ENABLE`, `VO_PHASE_CORRECTION_DISABLE` | Switches the correction on or off. The choice holds through restarts. They also work in a print's G-code, for a test print that compares the two. Each one stops the toolhead for a moment, so put it at a layer change. | |
| `VO_PHASE_CORRECTION_RESTORE` | Goes back to the calibration before the last one. | |
| `VO_PHASE_CORRECTION_STOP` | Stops a calibration or verification after the current stroke. **Stop** in Tune → Motion does the same. | |
| `VO_PHASE_CORRECTION_STATUS` | Says whether each motor is corrected, and why not. | |

Home the printer first, from the console. The card homes it for you. Calibration and verification move the toolhead fast along each motor's diagonal through the bed centre, so clear the whole bed. They're loud at the top speeds. Both are refused during a print. On the Plus 5 the strokes stay in front of Y310, clear of the waste chute, on the Max 4 in front of Y370, and on the Q2 in front of Y260.

**What the card shows.** It lists each motor as corrected or not, with the reason, and switches the correction on and off. After Klipper starts and before X and Y are homed, it shows each motor's setting and says the steppers must be homed first. A report opens with each motor's headline reduction, the ripple before and after, and the vibration by speed. A verification also shows the change at each speed with its uncertainty, and the vibration over speed and frequency in 3D. **How it works** draws what the saved correction does to one motor, at a speed you pick.

**Results** are in `config/vo_phase_correction/`. `profile.json` is the correction in use, `profile.prev.json` the one before it, and the newest 10 calibration and verification reports are kept. A QIDI firmware update keeps them. Uninstall leaves them.

**When a motor isn't corrected:**

- **Setup changed since calibration.** A motor's run current, microsteps, or driver settings differ from when it was calibrated. Calibrate again. It switches back on by itself if the settings go back.
- **No angle.** The driver's position counter couldn't be read. Home the printer, and if it stays, restart Klipper. On the Max 4 the angle is read again after each home and each time the motors turn on.
- **Steps lost.** The driver's counter no longer matches the steps Klipper sent, so the motor may have skipped. Home the printer. It's corrected again after the home.

Homing and probing moves are never corrected, and nothing changes below about 2 mm/s.

**What's different from installing klipper-phase-correction yourself.** This is [klipper-phase-correction](https://github.com/tetsu97/klipper-phase-correction)'s method, built into Valve Oil. The analysis runs as its own program at low priority instead of inside Klipper, so measuring doesn't hold Klipper up. Nothing is compiled on the printer. The driver's own position counter sets the motor's angle, so the Plus 5's drivers, which rest between microsteps, are corrected instead of refused. It has no web panel or KlipperScreen menu of its own, and none of its experimental modes, such as writing the driver's microstep table, two-motor axes, or IDEX.

## Max 4 fans

On the Max 4, the **Fans** card in Valve Oil UI's [Settings → Printer](valve-oil-ui.md#printer-settings) has two settings that QIDI firmware updates and Valve Oil updates keep.

**Hotend fan pin.** Some Max 4s have the hotend fan wired to the toolhead board's `PB10` instead of `PA15`, the pin in QIDI's `printer.cfg`. With the fan on the other pin it never spins, and once the nozzle passes 50 °C Klipper shuts down with `Code:QDE_002_002` for the hotend fan's speed check. Each QIDI firmware update puts `printer.cfg` back to `PA15`. Choose **THR:PB10** if your fan is wired there, then restart Klipper. The fan's speed is still checked as before. With the setting left alone, the pin in `printer.cfg` is used. A `PB10` you edited into `printer.cfg` by hand is saved as the setting when Klipper next starts, so the next QIDI update doesn't undo it.

**Mainboard fan speed.** The mainboard fan runs while the Z motors are on or the nozzle is heating, and for 30 seconds after, at 60% in QIDI's configuration. Set it from 60 to 100%. A change applies within a second, with no restart.

To set them from the console:

```gcode
SAVE_VARIABLE VARIABLE=vo_hotend_fan_pin VALUE='"thr:pb10"'
SAVE_VARIABLE VARIABLE=vo_board_fan_speed VALUE=80
```

Any other value is ignored and `klippy.log` says so.

## Saving without a restart

`SAVE_CONFIG RESTART=0` saves calibration results to `printer.cfg`, as `SAVE_CONFIG` does, without restarting Klipper. It works with either Klipper. Input shaper and bed mesh results are already in use. Values Klipper reads only when it starts, such as PID values from `PID_CALIBRATE`, take effect at the next restart, and the console says so. With nothing to save, it says `Nothing to save.`

## Reloading macros

After you edit a macro in the config folder, `RELOAD_GCODE_MACROS` puts its new G-code into use without restarting Klipper, even during a print. It needs [Valve Oil's Klipper](klipper.md). The console names the macros it reloaded.

- It reloads only a macro's G-code. A changed variable, description, or `rename_existing` takes a restart, and variables keep the values they have now.
- A macro you added or removed takes a restart. The console names them.
- If one of the changed macros has an error, the console says which and where, and no macro changes.

## Beeper songs

The beeper plays notes. `M300 S<Hz> P<ms>` plays a note of `S` hertz for `P` milliseconds, as Marlin's `M300` does, and `S0` is a rest. With no `S` it plays 1000 Hz, and with no `P` it plays for 100 ms. A run of `M300` lines, in a macro or a print file, plays as a tune, and a print waits for its notes as it does for `G4`:

```
M300 S392 P400
M300 S311 P300
M300 S0 P100
M300 S466 P150
```

- The beeper plays one note at a time, so a song is a single melody line. A song that jumps between octaves sounds like two parts taking turns.
- Notes sound clearest from about 300 Hz to 800 Hz. Higher notes get shrill.
- Notes play from 20 Hz to 5000 Hz. A note outside that range plays at the nearest end, and one shorter than 100 ms plays for 100 ms.
- The same note twice in a row plays as two notes, with a short gap between them.
- On a Max 4 with firmware `01.01.06.03` or `01.01.06.04`, the beeper stays on QIDI's on/off setup, and every note plays at the beeper's own pitch. So does a beeper whose `[output_pin beeper]` section you changed in `printer.cfg`. If you set it up as `[pwm_cycle_time beeper]` yourself, Valve Oil uses yours.

## Drying filament on the bed

Between prints, the printer can dry spools on the heated bed. Start it with **Dry** on Valve Oil UI's or the VO screen's Home, or from the console:

```gcode
VO_BED_DRY TEMP=50 HOURS=12
```

| Parameter | What it does |
|---|---|
| `TEMP=` | Drying temperature, 40 to 100 °C. |
| `HOURS=` | How long to dry, 1 to 24 hours. `HOURS=1.5` dries for an hour and a half. |

**Dry** fills in the filament's bed drying temperature and time from the [filament library](qidi-box.md#the-filament-library), and you can change either before you start. Valve Oil's filaments dry at 50 °C for PLA, PVA, TPU, and PEBA, 65 °C for PETG, 80 °C for ABS and ASA, and 90 °C for nylons, PC, PET, and PPS. Change a filament's values on Valve Oil UI's **Filaments** page.

Clear the bed before you start. The printer homes any axis that isn't homed, lowers the bed, and parks the toolhead just in front of the waste chute. Once everything has stopped, it heats the bed, and you can put the spools on it. The bed stops just above the chamber heater's outlet, which a lower bed would block. That's Z 302 on the Max 4, Z 142 on the Plus 5, and Z 217 on the Q2. The Smart 5's bed goes almost to the bottom.

On the Max 4, Plus 5, and Q2 the chamber heats to the same temperature, up to 65 °C. The auxiliary fan runs at the speed set for [heating the chamber at print start](print-start.md#auxiliary-fan-while-heating-the-chamber), and the exhaust fan stays off. The Smart 5 has no chamber heater, so only its bed heats, and a temperature above 80 °C heats its bed to 80 °C. The Q2C has no chamber, so it has no **Dry** and no `VO_BED_DRY`.

The dry ends when its time runs out, when you stop it with **Stop** on Home or `VO_BED_DRY_STOP`, or when anything turns the bed off, such as a cool down or `M140 S0`. The bed and chamber turn off, the auxiliary fan goes back to its earlier speed, and nothing moves. Setting the bed to another temperature keeps the dry running. Klipper's 12-hour idle timeout doesn't end it. A Klipper restart or a power cut does, and nothing heats again until you start another dry.

While filament dries, homing and print starts stop with `Filament is drying on the bed. Stop the dry first, from Home or with VO_BED_DRY_STOP.` That includes the power-loss resume, the bed soak test, QIDI Box loads and unloads, and the probe and calibration commands that home first. Moves from the console still run, so don't raise the bed into the spools.

## Bed soak test

The bed and frame keep moving for a while after the bed reaches temperature. If the bed is still moving after print start's mesh, the first layer changes. The bed soak test measures how long your printer takes at the temperatures you print at, so you know how long to let it heat before printing. It only reports. Print start doesn't change.

Run it from the **Bed soak** card under **Bed mesh** on Fluidd's Tune page, Valve Oil UI's Tune screen, or the console:

```gcode
VO_BED_SOAK BED=100 CHAMBER=60
```

| Parameter | Default | What it does |
|---|---|---|
| `BED=` | required | Bed temperature. |
| `CHAMBER=` | off | Chamber temperature, on a printer with a chamber heater. On the Q2, a value above 65 °C heats to 65 °C, QIDI's Q2 chamber limit. |
| `PROBE_COUNT=` | `5` | Mesh size, 3 to 11 points a side. A 5×5 mesh takes about 2 minutes on the Max 4, a 9×9 about 6½. |
| `TIME_LIMIT=` | `90` | Minutes after the heaters turn on before the test ends, at most 240. |
| `STOP_WHEN_SETTLED=` | `1` | `1` ends the test once the bed has stopped moving and the chamber is at temperature or stopped warming. `0` runs to the time limit. |
| `KEEP_HEATING=` | `0` | `1` leaves the bed and chamber heating when the test ends, so you can print straight after. |

Start it with the bed and chamber cool, since the first mesh is the reference. The printer heats the nozzle to 140 °C, homes, wipes the nozzle, levels, and measures a mesh of the whole bed. Then it turns on the bed and chamber heaters and measures mesh after mesh until the end.

The results count from when the heaters turned on:

- **Bed at temperature** is when print start would stop waiting for the bed.
- **Chamber at temperature** is when print start would stop waiting for the chamber, or the highest temperature it reached if it stopped warming first.
- **Bed stopped moving** is when the bed stopped moving more than 2 µm a minute.
- **Ready to print** is the later of the chamber reaching temperature and the bed stopping moving.

Each mesh also shows how far the bed has moved up or down since the first mesh, how much its shape has changed, and how fast it was still moving. Points the probe had to retry, or that jump out of line with their neighbours, are marked and left out. If that happens in more than one mesh, the results show a warning. Check the build plate for debris and run the test again.

Stop the test with **Stop** on the card, which turns the heaters off at once, or `VO_BED_SOAK_STOP`, which waits for the mesh in progress. It also ends if a print starts, a heater's target is changed, or homing or probing fails. When it ends, the heaters turn off unless you asked to keep them on, and the mesh you had loaded before is loaded again. It saves no mesh profile.

Each run is saved in `vo_bed_soak/` in Fluidd's configuration files. The card's **Past runs** tab lists, compares, and deletes them.

Fluidd's Bed mesh card also marks the points that needed a retry in the last mesh measured, including print start's, while that mesh is loaded.
