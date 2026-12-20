# tuning Specification

## Purpose

Calibrations that measure the printer and tune it: Shake&Tune, phase correction, the live accelerometer, resonance
sweeps, and the Tune page.

## Requirements

### Requirement: A hand-installed Shake&Tune is removed
Install and update SHALL remove Shake&Tune that the operator installed by hand into QIDI's Klipper, after the config backup, because Valve Oil's own Shake&Tune replaces it on both Klippers. The removal SHALL take only what belongs to that install, and SHALL leave earlier Shake&Tune results in place. Uninstall SHALL NOT put it back.

#### Scenario: Install finds a hand install
- **WHEN** install or update finds `klippy/extras/shaketune` in QIDI's Klipper as a link into an upstream Shake&Tune checkout
- **THEN** the link, the checkout, Moonraker's update entry for it, links in the config folder into the checkout with the `[include]` lines that load them, and the operator's `[shaketune]` section are removed
- **AND** the install's summary lists what it removed, and Shake&Tune's commands run Valve Oil's tools after Klipper restarts

#### Scenario: Upstream is loaded again later
- **WHEN** the operator installs upstream Shake&Tune again after Valve Oil
- **THEN** Klipper starts, and Valve Oil's tools leave upstream's commands alone until the next install or update removes it

#### Scenario: Something else is at that path
- **WHEN** `klippy/extras/shaketune` is a regular file or folder, or a link that doesn't lead to an upstream Shake&Tune checkout
- **THEN** the install leaves it and everything else alone and says so in its summary

### Requirement: The accelerometer streams while someone watches
While Valve Oil UI shows the Motion tab on a printer with a `[resonance_tester]` section and an accelerometer, the accelerometer SHALL stream to it. The stream SHALL stop within 10 seconds after the last viewer leaves or loses its connection, including when Valve Oil's services stop.

#### Scenario: Operator opens Motion
- **WHEN** the operator opens Motion on an idle printer
- **THEN** several times a second, with no toolhead motion, Motion updates the spectrum of each axis and their sum, a waterfall of recent spectra, each axis's signal and level, and the strongest peaks with frequency, damping ratio and axis
- **AND** it shows the chip's sample rate and overflow count

#### Scenario: Last viewer leaves
- **WHEN** the only page showing Motion closes, or its network connection drops
- **THEN** the accelerometer stops measuring within 10 seconds

### Requirement: Live view never runs during a print or unattended
The live view SHALL NOT start while a print is printing or paused, and it SHALL stop when one starts. It SHALL start again within 10 seconds after the print ends while Motion stays open. A live view with no test or hold running SHALL pause after 10 minutes until the operator resumes it. Tests and holds SHALL keep running however the viewer behaves.

#### Scenario: A print starts while Motion is open
- **WHEN** a print starts while the live view streams
- **THEN** the stream stops, and Motion says the live view waits for the print to end

#### Scenario: A print ends while Motion is open
- **WHEN** a print ends, completes, or is cancelled while Motion waits for it
- **THEN** the stream starts again within 10 seconds

#### Scenario: Left open for a long time
- **WHEN** Motion has streamed for 10 minutes with no test or hold running
- **THEN** the stream pauses, and Motion offers to resume it

### Requirement: Tap test
Motion SHALL offer a tap test that needs no motion. After the operator starts it, the next knock on the toolhead SHALL be recorded until its ringing dies away. Motion then lists the resonances it rang at, each with its frequency, damping ratio and axis. A tap test SHALL end without a result if no knock comes within 15 seconds.

#### Scenario: Operator knocks the toolhead
- **WHEN** the operator starts a tap test and knocks the toolhead once
- **THEN** Motion lists each ringing resonance's frequency, damping ratio and axis, and the waterfall shows the ringing fade

#### Scenario: No knock
- **WHEN** no knock comes within 15 seconds of starting a tap test
- **THEN** the tap test ends and says it heard no knock

### Requirement: Holding one frequency
Motion SHALL let the operator shake the toolhead on X or Y at one frequency between 5 Hz and the configured maximum, at the resonance test's acceleration per Hz. A change of frequency or axis SHALL take effect within one second without stopping the motion. A hold SHALL need a homed printer and confirmation, and SHALL start by moving to the test point.

#### Scenario: Operator sweeps by hand
- **WHEN** the operator holds X at 30 Hz and drags the frequency slider to 45 Hz
- **THEN** the toolhead keeps shaking, follows the slider within a second, and the spectrum shows the peak growing near the resonance

#### Scenario: Hold refused
- **WHEN** the printer prints, is paused, isn't homed, or runs another tool
- **THEN** Shake is disabled with the reason, and nothing moves

### Requirement: A hold always ends
A hold SHALL stop when the operator stops it, after 2 minutes, or when Motion's last viewer leaves. Acceleration and input shaping SHALL then be what they were before the hold.

#### Scenario: Hold ends
- **WHEN** the operator presses Stop, 2 minutes pass, or the page closes
- **THEN** the toolhead stops within a second, and acceleration and input shaping are what they were before the hold

### Requirement: Live stream doesn't burden Klipper
While the accelerometer streams, Klipper's process SHALL hold no sample beyond the batch it is passing on, and SHALL drop a batch rather than wait when the receiver is slow. The stream SHALL add no work to Moonraker.

#### Scenario: A slow receiver
- **WHEN** Valve Oil's services stall for several seconds while the accelerometer streams
- **THEN** Klipper's memory doesn't grow, Klipper keeps serving requests, and the live view resumes with a gap

### Requirement: A viewer connects only while the stream can run
Motion SHALL hold no connection to the live stream while a print is printing or paused, or after the stream has paused for being left unattended until the operator resumes it or a test starts. A page that is hidden SHALL close its connection within 5 seconds, and at once while it holds a frequency.

#### Scenario: Motion open through a print
- **WHEN** a print starts while Motion is shown, and runs for an hour
- **THEN** Motion says the live view waits for the print to end, and holds no connection to the live stream until the print ends, when the stream comes back

#### Scenario: Left open after the pause
- **WHEN** the stream has paused after 10 minutes with no test
- **THEN** Motion holds no connection until the operator presses Resume, which streams again

### Requirement: Phase correction is available where it can work
Phase correction SHALL be available only under Valve Oil's Klipper, with a configured accelerometer, on printers whose X and Y motors have one of two kinds of driver:
- Trinamic drivers with a readable microstep counter.
- The Max 4's closed-loop drivers on a firmware, work mode and step filter whose angle read is known.

Elsewhere, its commands SHALL refuse without motion, and its status SHALL name the reason.

#### Scenario: Printer that can't use it
- **WHEN** the printer runs QIDI's Klipper, or its X or Y motor has neither kind of driver (Smart 5), or a Max 4 closed-loop driver reports another firmware, work mode or step filter
- **THEN** every phase correction command fails before any motion with a message naming the reason
- **AND** the status reports phase correction as unavailable with that reason

### Requirement: Calibration measures and stores a profile
`VO_PHASE_CORRECTION_CALIBRATE` SHALL measure each corrected motor at constant speeds across the calibrated range, one motor at a time, with the accelerometer. It SHALL then save a profile of correction tables with the driver setup it was measured with, keep the previous profile for restoring, and switch the correction on. A calibration that yields no usable table for a motor SHALL leave that motor's previous profile and on/off state unchanged.

#### Scenario: Calibration completes
- **WHEN** the operator calibrates a homed, idle printer
- **THEN** the toolhead runs single-motor strokes through the calibration centre inside the printer's calibration area
- **AND** the profile and a calibration report are saved, the previous profile is kept, and the correction is on for each motor with a usable table

#### Scenario: Calibration can't start
- **WHEN** a print is running or paused, the axes aren't homed, the accelerometer is missing, or a motor's electrical angle can't be read
- **THEN** the command fails with a message naming what is missing, and the toolhead doesn't move

#### Scenario: Calibration is stopped or fails
- **WHEN** the operator stops a calibration, or a measurement fails partway through
- **THEN** the toolhead stops after the current stroke, acceleration and input shaping are back to what they were, the previous profile stays in use, and no partial profile is saved

### Requirement: Calibration moves stay inside the printer's calibration area
Calibration and verification strokes, and the moves to and from them, SHALL stay inside the axis limits minus a margin and inside the printer's calibration area, which excludes regions where the printer's rear limits narrow X. A speed whose stroke doesn't fit SHALL be skipped and reported, not shortened past its minimum length.

#### Scenario: Stroke would leave the area
- **WHEN** a requested speed's stroke can't fit inside the calibration area around the calibration centre
- **THEN** that speed isn't measured, and the report names it as skipped for lack of room

### Requirement: Verification compares the correction off and on
`VO_PHASE_CORRECTION_VERIFY` SHALL measure each corrected motor at a set of speeds with the correction off and on in randomised pairs, and report each motor's change in motor-harmonic vibration and in all vibration above 20 Hz, per speed and over the range, with confidence intervals. Verification SHALL NOT change the profile or the on/off state.

#### Scenario: Verification completes
- **WHEN** the operator verifies a calibrated, homed, idle printer
- **THEN** a verification report is saved, and the console shows each motor's overall change with its confidence interval
- **AND** the correction's on/off state is what it was before

### Requirement: The correction applies only with a matching setup and a known angle
At startup and whenever the printer stands still, a motor SHALL be corrected only when its driver setup matches the profile's and its electrical angle is read from its driver at a standstill: the microstep counter on Trinamic drivers, the encoder and position error on closed-loop drivers. A mismatch SHALL switch that motor's correction off with a message, and a later match SHALL switch it back on. A driver resting between microsteps SHALL be corrected at its measured angle.

#### Scenario: Driver setup changed after calibration
- **WHEN** a motor's run current, microsteps, chopper, work mode or step filter differ from the profile's
- **THEN** that motor isn't corrected, the console and status say its setup changed since calibration, and recalibrating is suggested

#### Scenario: Homing lowers the motor current
- **WHEN** the printer's homing lowers the X/Y current or changes the drivers' chopper while it homes, and puts them back after
- **THEN** the correction doesn't switch off, and no setup change is reported
- **AND** a setup still changed once the printer is idle switches the correction off as above

#### Scenario: Driver rests between microsteps
- **WHEN** a driver's microstep counter rests between whole microsteps and Klipper's own phase tracking rounds it differently after a home
- **THEN** the motor stays corrected, using the angle its counter reports

#### Scenario: A home's read is a microstep off
- **WHEN** the counter read where an endstop stopped the motor is up to a microstep off the steps sent, and the first read after the motor moves again follows the steps
- **THEN** the motor stays corrected, at the angle from the read after the move
- **AND** if the printer homes and then probes before standing idle, that read is taken at a standstill before the probing move

#### Scenario: Closed-loop driver re-seeds its angle
- **WHEN** a closed-loop motor is disabled and enabled, homed, its position error is reset, or Klipper starts
- **THEN** its angle is read again at the next standstill before it is corrected

#### Scenario: Closed-loop angle reads don't agree
- **WHEN** a closed-loop driver's repeated angle reads at a standstill don't agree, or fall between the angles its step input can take
- **THEN** that motor isn't corrected until a later read succeeds, and the status says its angle couldn't be read
- **AND** no read is sent in a way that QIDI's closed-loop module treats as an encoder jump

### Requirement: Homing, probing and slow moves are never corrected
The correction SHALL shift no step of a homing or probing move, SHALL be zero at standstill, and SHALL fade in only above a low motor speed. With the correction off, or for a motor without a usable table, step output SHALL be identical to Valve Oil's Klipper without phase correction.

#### Scenario: Homing with the correction on
- **WHEN** the printer homes or probes while the correction is on
- **THEN** those moves' steps are the same as with the correction off

#### Scenario: Correction off
- **WHEN** the correction is off
- **THEN** the printer's step output is the same as without phase correction

### Requirement: Only the on/off switch runs during a print
`VO_PHASE_CORRECTION_RESTORE`, calibration and verification SHALL be refused while a print is running or paused. `VO_PHASE_CORRECTION_ENABLE` and `_DISABLE` SHALL also run from a print's G-code, so a test print can compare the correction off and on. Each SHALL wait for the toolhead to stop, then switch and read the drivers' counters at that standstill as it does at idle. The on/off choice SHALL persist across restarts.

#### Scenario: Operator restores or measures during a print
- **WHEN** the operator restores the previous profile, calibrates or verifies while a print is running or paused
- **THEN** the command fails with a message, and the correction stays as it was

#### Scenario: A print switches the correction
- **WHEN** a print's G-code runs `VO_PHASE_CORRECTION_DISABLE` or `VO_PHASE_CORRECTION_ENABLE` at a layer change
- **THEN** the toolhead stops, the correction switches, and the print goes on with the next move
- **AND** a counter that disagrees with the steps sent leaves that motor uncorrected until the next home

#### Scenario: Restart keeps the choice
- **WHEN** the operator switched the correction off and Klipper restarts
- **THEN** the correction stays off until the operator switches it on

### Requirement: Phase correction measurement and analysis don't burden Klipper
While calibrating or verifying, Klipper's process SHALL hold no accelerometer sample beyond the batches waiting for the disk, at most 2 seconds of them, SHALL write them outside its main loop, and SHALL load no numeric library for the analysis. The analysis SHALL run in a separate low-priority process, and Klipper SHALL keep serving other requests while it waits.

#### Scenario: Long calibration
- **WHEN** a calibration records for many minutes
- **THEN** Klipper's memory doesn't grow with the samples recorded, and its main loop isn't held by the analysis

### Requirement: Phase correction in Valve Oil UI
Tune → Motion SHALL list Phase correction as a tool when it is configured and the printer's X and Y motors have one of the two kinds of driver it can use. Selected, it SHALL show each motor's correction state and why a motor isn't corrected, switch the correction on and off, start calibration and verification after a confirmation naming the moves and duration, stop a running measurement, and restore the previous profile. Its actions SHALL be disabled while the printer prints or is busy.

#### Scenario: Operator calibrates from Motion
- **WHEN** the operator starts a calibration from Phase correction and confirms
- **THEN** Motion selects Phase correction, its row shows the progress, and Motion's main area shows live progress, the motor, speed and direction being measured, and the vibration measured so far
- **AND** when it ends, the new calibration report shows in its place, and the row says the correction is on

#### Scenario: Unavailable printer
- **WHEN** phase correction is unavailable on a printer whose X and Y drivers it can use, such as under QIDI's Klipper
- **THEN** Phase correction shows the reason and offers no action

#### Scenario: Printer without drivers it can use
- **WHEN** the printer's X or Y motor has neither kind of driver (Smart 5)
- **THEN** Tune → Motion doesn't list Phase correction

### Requirement: Past phase correction reports
Phase correction SHALL list past calibration and verification reports newest first, with open, download and delete, and SHALL show the opened report, or the newest, in Motion's main area.

#### Scenario: Operator deletes a report
- **WHEN** the operator deletes a report and confirms
- **THEN** the report is removed from the list and from `config/vo_phase_correction/`, and the profile is untouched

### Requirement: Phase correction charts are drawn from report data
Valve Oil UI SHALL draw every phase correction chart from the saved reports and profile, with no images generated on the printer. Each chart SHALL have a one-line plain-language caption, follow the light and dark themes, distinguish before and after or off and on without relying on colour alone, and skip animation when the browser asks for reduced motion.

#### Scenario: Operator opens a calibration report
- **WHEN** the operator opens a calibration report
- **THEN** Motion shows per motor the headline expected reduction, the vibration by harmonic, direction and speed before and after, each harmonic's vibration by speed before and after, and the stored correction by speed and direction

#### Scenario: Operator opens a verification report
- **WHEN** the operator opens a verification report
- **THEN** Motion shows per motor the headline vibration removed, motor-harmonic vibration by speed off and on, the change per speed with confidence intervals for motor harmonics and for all vibration above 20 Hz, the off and on spectra at a chosen speed with the motor harmonics marked, and the off/on change over speed and frequency

#### Scenario: Operator explores how the correction works
- **WHEN** the operator opens the explanation view on a calibrated printer
- **THEN** Motion shows, from the profile, the motor's ripple over one electrical cycle and the correction applied against it, at a motor speed the operator picks, without moving the printer

### Requirement: Closed-loop drivers are corrected at the harmonics that stay put
On the Max 4's closed-loop drivers, calibration, verification and the correction SHALL cover the second and fourth harmonics only. Their first harmonic changes with each driver boot and drifts as the printer warms, so a saved correction can't follow it. A profile SHALL stay valid across Klipper restarts and power cycles without a new measurement.

#### Scenario: Max 4 calibration completes
- **WHEN** the operator calibrates a homed, idle Max 4
- **THEN** each motor is measured and corrected at its second and fourth harmonics, and the profile is saved and switched on as on other printers

#### Scenario: After a power cycle
- **WHEN** the Max 4 is switched off and on after calibration
- **THEN** the correction applies after the first home, with no measurement

### Requirement: Sweeping resonance test
Valve Oil's configuration SHALL run upstream Klipper's sweeping resonance test for `SHAPER_CALIBRATE` and `TEST_RESONANCES` unless the saved variable `vo_resonance_sweep` is false or the command passes `SWEEPING_PERIOD=0`, in which case the vendor test SHALL run unchanged.

#### Scenario: Changed vendor Klipper
- **WHEN** the vendor resonance tester, junction calculation, `M204`, or calibration-data normalization differs from the original this was written for
- **THEN** the vendor test stays in place and `klippy.log` says which code differs

#### Scenario: Default calibration
- **WHEN** `SHAPER_CALIBRATE` runs with no sweeping parameters and `vo_resonance_sweep` absent or true
- **THEN** the vendor vibration sweep runs with a slow 400 mm/s² back-and-forth of 1.2 s period added, along the tested axis only
- **AND** each move starts at the speed the previous one was planned to end at, with junctions planned as upstream does, for that run only
- **AND** that run's calibration data fades out below 10 Hz instead of being zeroed below 5 Hz
- **AND** the console names the test and its `ACCEL_PER_HZ`, `SWEEPING_PERIOD`, and `SWEEPING_ACCEL`

#### Scenario: Sweeping off
- **WHEN** `vo_resonance_sweep` is false, or the command passes `SWEEPING_PERIOD=0`
- **THEN** the vendor test runs with its own moves and calibration data, at the command's `ACCEL_PER_HZ` when given

#### Scenario: Default test beyond the acceleration limit
- **WHEN** a sweeping test needs more acceleration than `max_accel` and its command sets none of `ACCEL_PER_HZ`, `SWEEPING_ACCEL`, and `FREQ_END`
- **THEN** it runs at the largest whole `ACCEL_PER_HZ` that fits within `max_accel`
- **AND** the console says what it was lowered from and to

#### Scenario: Requested test beyond the acceleration limit
- **WHEN** a sweeping test needs more acceleration than `max_accel` and its command sets `ACCEL_PER_HZ`, `SWEEPING_ACCEL`, or `FREQ_END`
- **THEN** the command fails before any move and before the accelerometer starts measuring

#### Scenario: Failed run
- **WHEN** a move fails during a sweeping run
- **THEN** later moves are planned with the vendor junction calculation

#### Scenario: Q2 input shaper calibration
- **WHEN** `SHAPER_CALIBRATE` runs on a Q2
- **THEN** QIDI's Q2 range of 20 to 150 Hz runs at an `ACCEL_PER_HZ` of 130 instead of QIDI's 150, sweeping or not, which a sweeping run fits within `max_accel` 20000
- **AND** the command's own parameters are passed on, and its `FREQ_START`, `FREQ_END`, or `ACCEL_PER_HZ` replaces the Q2's
- **AND** uninstall puts back QIDI's Q2 `SHAPER_CALIBRATE`
- **AND** after a stopped home, `SHAPER_CALIBRATE` fails with "Home X, Y and Z first." before any move, and so does `TEST_RESONANCES` where the sweeping test is installed

### Requirement: Shake&Tune's tools run in Valve Oil
Valve Oil SHALL provide Shake&Tune's five tools on both Klippers under their upstream command names and parameters: input shaper per axis, belt comparison, vibrations profile, accelerometer axes map, and holding one excitation frequency. A tool SHALL refuse to start, before any motion, when the printer lacks what it needs. A tool SHALL never set the toolhead's acceleration to zero.

#### Scenario: A tool runs and reports
- **WHEN** the operator runs one of the tools from the console, a macro or Valve Oil UI on a homed printer
- **THEN** the toolhead makes the tool's moves while the accelerometer records
- **AND** once the analysis finishes, the console reports the result: the recommended shapers and damping ratio, the belts' similarity and mechanical health, the vibrations' best speeds, the axes map, or the end of the excitation
- **AND** the result is saved for Valve Oil UI

#### Scenario: A tool can't run
- **WHEN** a `[resonance_tester]` section, an accelerometer for the measured axes, homed axes, or supported kinematics are missing, or a parameter is outside its range
- **THEN** the command fails with a message naming what is missing, and the toolhead doesn't move

#### Scenario: A test ends or is interrupted
- **WHEN** a test ends normally, or a measurement fails or Klipper reports an error partway through
- **THEN** acceleration, minimum cruise ratio, square corner velocity and input shaping are back to what they were before it started, and the accelerometer has stopped recording
- **AND** a failed test saves no partial result

### Requirement: Shake&Tune measurement and analysis don't burden Klipper
While a tool records, Klipper's process SHALL hold no accelerometer sample beyond the batches waiting for the disk, at most 2 seconds of them, and SHALL write them outside its main loop. The analysis SHALL run in a separate low-priority process that loads nothing into Klipper. Klipper SHALL keep serving other requests while it waits, up to the configured timeout.

#### Scenario: A long recording
- **WHEN** a test records for minutes, as a vibrations profile or a belt comparison does
- **THEN** Klipper's memory doesn't grow with the samples recorded

#### Scenario: The disk fails mid-recording
- **WHEN** writing the recording fails, such as on a full disk
- **THEN** the test fails when it ends with the write's error, and the recording is deleted

#### Scenario: The analysis fails or times out
- **WHEN** the analysis exits with an error or exceeds the timeout
- **THEN** the command fails with the analysis's message, or with the timeout, and the raw recording is deleted unless the operator asked to keep raw data

### Requirement: Shake&Tune results
Each tool run SHALL save one result per measured axis or test in `config/vo_shaketune/<tool>/`, holding the test's parameters and everything Valve Oil UI draws. The analysis SHALL reproduce upstream Shake&Tune's numbers for the same recording, except where `docs/tools.md` lists a correction. Damping ratios SHALL come from the half-power points of the power spectrum. A result SHALL report a case it can't decide in words, never as an error or a guess.

#### Scenario: Results accumulate
- **WHEN** a tool has saved more results than `number_of_results_to_keep`
- **THEN** the oldest of that tool's results are deleted, and other tools' results are untouched

#### Scenario: One belt much stronger than the other
- **WHEN** a belt comparison finds one belt at least 25% stronger than the other across 30 Hz or more of the swept range
- **THEN** the mechanical health is lowered, and the result names the stronger belt, the ratio and the range

#### Scenario: Best shaper at the top of the range
- **WHEN** the recommended shaper's frequency is the highest the search tried
- **THEN** the result warns that the resonance may be higher, and the search covered the whole tested range, above 150 Hz if tested

#### Scenario: Axes map can't decide
- **WHEN** two measured directions match the same chip axis, or every move looks like noise
- **THEN** the result says it can't determine the map, or that no motion was seen, and suggests no `axes_map`

#### Scenario: Vibrations profile has no good range
- **WHEN** a vibrations profile finds no speed range to recommend
- **THEN** the result says so, and still shows the measured energy

### Requirement: Input shaper calibration uses and saves its shapers
After `AXES_SHAPER_CALIBRATION` analyzes, each measured axis SHALL use its low vibrations shaper, or its best one where the analysis gives no performance choice, with the measured damping ratio, saved to `printer.cfg` without restarting Klipper. `VO_SHAKETUNE_APPLY` with `SAVE=1` SHALL save the same way. `vo_shaketune`'s status SHALL name the shaper type, frequency and damping ratio each of X and Y uses now.

#### Scenario: Calibration ends
- **WHEN** an input shaper calibration of X and Y ends with a recommendation for each axis
- **THEN** each axis uses its low vibrations shaper at once, `printer.cfg` holds both, and Klipper doesn't restart

#### Scenario: No recommendation for an axis
- **WHEN** the analysis recommends no shaper for an axis
- **THEN** that axis keeps its shaper, and the console names the axis

#### Scenario: Calibration without applying
- **WHEN** `AXES_SHAPER_CALIBRATION` runs with `APPLY=0`
- **THEN** the shapers stay as they were

#### Scenario: Klipper can't save without restarting
- **WHEN** a shaper is used where Klipper has no way to save without restarting
- **THEN** the shaper is in use and left for `SAVE_CONFIG`, and the console says so

### Requirement: Shake&Tune in Valve Oil UI
Tune → Motion SHALL show Shake&Tune's tools on printers with a `[resonance_tester]` section. Each tool's row SHALL show its last result, and the input shaper's row the shapers in use. Selecting a tool SHALL show its Run, its options closed under Advanced, its saved values and its past runs newest first, with open, download and delete. Running SHALL need a confirmation naming the moves. Starting SHALL be disabled while the printer prints or is busy.

#### Scenario: Past input shaper runs
- **WHEN** an input shaper calibration measured both axes
- **THEN** its two results list as one run naming X and Y

#### Scenario: Input shaper run
- **WHEN** an input shaper run is shown
- **THEN** Motion leads with the shaper each axis uses and whether it's saved, says whether the printer uses this run's shapers, and marks for each axis which of its recommended shapers is in use

#### Scenario: Choosing the other recommended shaper
- **WHEN** the operator presses Use on an axis's recommended shaper that isn't in use
- **THEN** Klipper uses that shaper type, frequency and damping ratio for the axis at once and saves it to `printer.cfg` without restarting
- **AND** Motion shows it in use in place of its Use button

### Requirement: Motion shows a tool's result where the live view was
The live accelerometer view SHALL show on Live and while a tool runs or a frequency is held, with the tool's progress over it. A selected tool SHALL otherwise show its opened run, or its newest, in the live view's place, and say what to do when it has none.

#### Scenario: Operator runs a belt comparison from the card
- **WHEN** the operator starts a belt comparison from Motion and confirms
- **THEN** the command runs, Motion shows the live view with its progress, and when it ends the new result replaces the live view with its charts

#### Scenario: A sweep draws as it runs
- **WHEN** the input shaper or belt comparison sweeps
- **THEN** the live spectrum shows the frequency being swept and the response measured so far, and the waterfall shows the sweep

#### Scenario: A stepped test shows its step
- **WHEN** a vibrations profile or axes map runs
- **THEN** Motion shows which speed and angle, or which move, is being measured, and how many remain

#### Scenario: Opening a result
- **WHEN** the operator opens a result
- **THEN** Motion draws the tool's charts where the live view was:
  - input shaper: the spectra with each shaper's response, the peaks, the damping ratio and the recommended shapers
  - belts: both belts' spectra with paired peaks, the similarity and the mechanical health
  - vibrations: energy by speed and angle, and the motor resonance
  - axes map: the detected `axes_map` with each axis's error
  - excitation: the spectrogram
- **AND** any warning the analysis gave is shown with the result

### Requirement: Homing status does not claim printer readiness

Tune's header SHALL show, on every tab, whether coordinates are homed without claiming that the printer is ready for calibration. It SHALL retain the homing prerequisite hint when axes are not fully homed and keep homing disabled while the printer is busy.

#### Scenario: Homed printer is printing or paused

- **WHEN** all axes are homed and a print is running or paused
- **THEN** the header shows the homed status without a readiness message
- **AND** the homing action is disabled

#### Scenario: Idle printer with or without homed coordinates

- **WHEN** an idle printer's axes change from not fully homed to fully homed
- **THEN** the prerequisite hint is shown only before all axes are homed
- **AND** the existing homing action remains available without a generic readiness message

### Requirement: Russian calibration labels describe their effects

Russian labels SHALL describe the bed-soak option as completing the test when bed geometry stabilizes and the wireframe option as showing mesh lines. Relabeling SHALL preserve their settings, commands, and existing behavior.

#### Scenario: Operator reads bed-soak and mesh controls

- **WHEN** the operator opens bed-soak setup or the 3D bed mesh in Russian
- **THEN** the controls read "Завершить тест, когда геометрия стола стабилизируется" and "Показать линии сетки", respectively
- **AND** each complete label remains visible within its control area

### Requirement: Pending configuration notice separates heading and action

The pending-save notice SHALL give its heading a full-width row above the change description and save action. Its Russian heading SHALL read "Несохранённые изменения". Its description SHALL name what is not yet saved to printer.cfg, or, with nothing listed, say that the last save couldn't be confirmed. All content SHALL remain contained at narrow widths, preserving pending-item filtering, save confirmation and print-state safeguards.

#### Scenario: Pending changes during printing or pause

- **WHEN** pending configuration changes are shown while a print is running or paused
- **THEN** the heading occupies its own full-width row
- **AND** the description and disabled save button appear below without overlapping the heading or exceeding the notice

#### Scenario: Operator requests saving while idle

- **WHEN** the printer is idle and the operator activates the notice's save button
- **THEN** the existing confirmation explains the configuration write and restart
- **AND** dismissing it sends no save command

### Requirement: Tune groups calibrations by what they measure
Tune SHALL show Full calibration first where its commands exist, then Bed, Probe and Motion. Bed holds mesh, soak, Z tilt and screws; Probe holds accuracy (charting each sample against the median), the load-cell check and endstops; Motion holds accelerometer tools. Probe's factory Z offset calibration SHALL NOT appear. A tab or tool SHALL appear only where supported. Old Calibrate and bed soak links SHALL open Probe and Bed, respectively.

#### Scenario: Operator opens Tune
- **WHEN** the operator opens Tune on a printer with Shake&Tune, a probe, a bed mesh and a `[resonance_tester]` section
- **THEN** Tune shows Full calibration first, followed by Bed, Probe and Motion, and preserves each individual tool

#### Scenario: Probe accuracy result
- **WHEN** a probe accuracy run has finished and the console still holds every one of its samples
- **THEN** Probe charts each of the run's samples in order with its range, and shows the run's range, deviation, average, median, lowest and highest

#### Scenario: Printer without an accelerometer test
- **WHEN** the printer has no `[resonance_tester]` section
- **THEN** Tune shows no Motion tab

### Requirement: Motion stays dark
Motion's panel SHALL use the dark theme whichever theme the operator chose, and SHALL fit narrow screens by stacking its tool list, scope and controls.

#### Scenario: Light theme
- **WHEN** the operator uses the light theme and opens Motion
- **THEN** Motion's panel is dark, and the rest of the page and the results under it follow the light theme

### Requirement: Tune shows the camera and explains each calibration
Tune SHALL use the page's full width. Full calibration, Bed, Probe and Motion SHALL show the printer's camera beside their calibrations, the camera Home shows first or else the first camera, and none on a printer without one. Each individual tool SHALL have a help button beside its title that opens what it does and how to use what it finds, and shows nothing until opened. Full calibration SHALL explain each ordered step and its risks in place.

#### Scenario: Watching a calibration run
- **WHEN** the operator runs a calibration from Bed, Probe or Motion on a printer with a camera
- **THEN** the camera shows beside the calibration's controls while it runs

#### Scenario: Opening help
- **WHEN** the operator opens a calibration's help on any screen width
- **THEN** a panel says what the calibration does and how to use its result, fits on the screen, and closes on a click elsewhere, Escape, or scrolling

#### Scenario: Full calibration guidance
- **WHEN** the operator opens Full calibration
- **THEN** the ordered steps explain their effects and risks without requiring the operator to open a separate help panel

### Requirement: Guided full calibration follows the printer's safe sequence
Valve Oil UI and the VO screen SHALL offer a full calibration path, including after installation, in the order input shaper, optional chopper tuning and phase correction where supported, a full bed mesh, and print Z offset. Input shaper SHALL run Shake&Tune's two-axis calibration. The bed step SHALL run Z tilt where the printer has it, then a full mesh saved as the `default` profile, and SHALL NOT run QIDI's `M4029` or change the print Z offset. Existing individual tools SHALL remain available.

#### Scenario: Finding and following calibration
- **WHEN** an operator opens Settings → Calibration on the VO screen or Tune → Full calibration in the browser
- **THEN** the guide shows each step with what it does and about how long it takes, and the next action, without adding a main navigation item or showing firmware commands
- **AND** localized controls remain readable on both touchscreen sizes and narrow browsers

#### Scenario: After a toolhead firmware flash
- **WHEN** Valve Oil UI reports that input shaper needs recalibration after a toolhead firmware flash
- **THEN** its warning opens the full calibration path, where input shaper runs before the bed mesh and print Z offset is last

#### Scenario: Existing calibrated printer
- **WHEN** the printer has a saved input shaper with no recalibration warning, motors whose chopper was tuned or kept for their current setup, motors that need no phase correction, and a saved `default` mesh
- **THEN** those steps show as done, each with a way to run it again, and the path leads to print Z offset

#### Scenario: Chopper tuning is optional
- **WHEN** the printer supports chopper tuning and it hasn't run for the motors' current setup
- **THEN** the guide marks it optional and says a save means calibrating phase correction again, and phase correction and the bed mesh can run without it
- **AND** after chopper tuning saves new registers, phase correction shows as needing a run, says chopper tuning changed the motor settings, and the bed mesh waits for it

#### Scenario: Following measurements
- **WHEN** input shaper sweeps, chopper tuning measures, or the bed mesh probes during full calibration
- **THEN** both interfaces show the axis and frequency the sweep has reached, the motor and stage chopper tuning is on, or mark each probed mesh point, counting a point probed twice once and Z tilt's probes not at all
- **AND** the touchscreen animates only while the guide shows, and time alone never adds a measurement

### Requirement: Full calibration never implies a printer action finished early
The full calibration path on either interface SHALL show an action as in progress until the printer confirms its completion. A failed or interrupted action SHALL NOT advance to the next step or be retried automatically. A restart or lost connection during a save SHALL leave the result unconfirmed until the operator checks it.

#### Scenario: A calibration is still moving
- **WHEN** homing, resonance measurement, motor measurement, Z tilt, or mesh probing has not finished
- **THEN** the path shows the active step and does not send its command again

#### Scenario: Returning to the guide
- **WHEN** an operator leaves the guide and returns during a run
- **THEN** the same operation remains in progress and a late reply from an interrupted run cannot complete a later one

#### Scenario: Connection lost after a bed save
- **WHEN** the printer disconnects or restarts before it confirms the bed mesh
- **THEN** the path does not label the step done, and offers a way to inspect the saved mesh before the operator confirms it

### Requirement: Calibration actions respect printer state and preserved settings
The path on either interface SHALL refuse to start a calibration while a print is running or paused, another command runs, or Klipper is unavailable. Each step SHALL home first and start only after the operator confirms what the printer will do. A refused, failed, or interrupted calibration SHALL NOT claim saved results or silently start the next step.

#### Scenario: Printing or paused
- **WHEN** the operator opens full calibration while a print is printing or paused
- **THEN** the ordered path remains visible, but its moving actions cannot start and say why

#### Scenario: Heater still on before shaper
- **WHEN** a heater has a nonzero target before input shaper calibration
- **THEN** the action cannot start until heating is stopped

#### Scenario: A step asks first
- **WHEN** the operator starts a step on an idle printer
- **THEN** the interface names the movement and asks to clear the bed, and runs the step only after confirmation

### Requirement: Bed-soak history loads when it is needed
Tune's Bed tab SHALL load the newest matching bed-soak run needed by Setup and SHALL keep an active run current. It SHALL load older runs only after the operator opens Past runs, in bounded batches that preserve the existing order, open, and delete behavior.

#### Scenario: Operator opens Bed setup
- **WHEN** the Bed tab opens while Past runs is closed
- **THEN** Setup loads only the newest run for each bed and chamber target pair needed for its guidance
- **AND** older runs for the same pair are not downloaded

#### Scenario: Operator opens Past runs
- **WHEN** the operator opens Past runs
- **THEN** the remaining archive loads in bounded batches rather than one unbounded group
- **AND** runs keep the same newest-first order and can be opened or deleted as before

#### Scenario: A bed-soak test is active
- **WHEN** the current run receives new temperatures, meshes, or results
- **THEN** Tune refreshes that run with priority whether or not Past runs is open
- **AND** closing Past runs does not stop live progress or Setup's latest-run guidance

### Requirement: Bed screw check in both UIs
Between prints, on printers with `[screws_tilt_adjust]`, Valve Oil UI's Tune → Bed and the VO screen's Settings → Calibration SHALL offer the bed screw check: home only when the printer isn't homed, Z tilt where it isn't applied, then `SCREWS_TILT_CALCULATE`. Both SHALL show the bed from above, the stage running, and the screw being probed. Results SHALL show each screw's turn and direction, its height against the base screw, and whether it is level, within 6 minutes of a turn.

#### Scenario: Screws to turn
- **WHEN** the check finishes with screws more than 6 minutes of a turn from the base screw
- **THEN** both UIs show how many screws to turn, a dial at each one with its turn and direction, and the largest height difference from the base screw

#### Scenario: Level bed
- **WHEN** every screw is within 6 minutes of a turn
- **THEN** both UIs say the bed is level

#### Scenario: Checking again after turning screws
- **WHEN** the operator starts the check while the printer is still homed and Z tilt is still applied
- **THEN** both UIs run only `SCREWS_TILT_CALCULATE`, without homing or Z tilt
- **AND** neither UI offers a check that homes a homed printer

#### Scenario: Homed without Z tilt
- **WHEN** the operator starts the check on a homed printer with Z tilt that Klipper doesn't report applied
- **THEN** both UIs run Z tilt, then `SCREWS_TILT_CALCULATE`, without homing

#### Scenario: A command fails or the connection drops
- **WHEN** Klipper refuses one of the check's commands, or the connection drops while one runs
- **THEN** the check stops there, the next command isn't sent, and both UIs say why rather than showing it done

#### Scenario: During a print
- **WHEN** a print runs or is paused
- **THEN** neither UI offers the check

### Requirement: Klipper's by-hand helper in both UIs
Neither UI SHALL offer a button that starts `BED_SCREWS_ADJUST`, since the bed screw check measures the screws with the probe. While Klipper's helper waits at a screw, started from the console, a macro, or another client, both SHALL show the bed from above with that screw, the screws accepted, and Accept, Adjusted, and Abort. A printer without `[screws_tilt_adjust]` SHALL show no bed screws.

#### Scenario: Helper started from the console
- **WHEN** `BED_SCREWS_ADJUST` starts from the console, a macro, or another client
- **THEN** the VO screen opens its Bed screws page at the screw the nozzle waits at, and Valve Oil UI opens its helper dialog where its setting asks it to

#### Scenario: Printer without the check
- **WHEN** the printer has no `[screws_tilt_adjust]`
- **THEN** Valve Oil UI's Tune → Bed and the VO screen's Settings → Calibration show no bed screws

### Requirement: Chopper tuning is available where it can work
Chopper tuning SHALL be available on printers whose X and Y motors have Trinamic drivers with chopper registers and a configured accelerometer, with no other tool setting their chopper registers. Elsewhere its commands SHALL refuse without motion, and its status SHALL name the reason.

#### Scenario: Printer that can't use it
- **WHEN** the printer's X or Y motor has no Trinamic driver (Max 4, Smart 5), or the accelerometer is missing
- **THEN** every chopper tuning command fails before any motion with a message naming the reason
- **AND** the status reports chopper tuning as unsupported with that reason

#### Scenario: Another tuner is installed
- **WHEN** printer.cfg has an `[autotune_tmc stepper_x]` or `[autotune_tmc stepper_y]` section, or a hand-installed chopper-autotune's commands are loaded
- **THEN** chopper tuning refuses with a message naming the other tool, which sets the same registers

### Requirement: Chopper tuning searches each motor's registers at its resonance speed
`VO_CHOPPER_TUNING_CALIBRATE` SHALL tune X/Y motors one at a time. It first finds the motor's resonance speed on the stock chopper registers. It then searches `TBL`, `TOFF`, `HSTRT`, `HEND` and, where the driver has it, `TPFD` within the drivers' datasheet limits, scoring toolhead vibration with penalties for an estimated chopper frequency below 30 kHz and for clicks.

#### Scenario: Tuning runs
- **WHEN** the operator tunes a homed, idle printer
- **THEN** the toolhead runs single-motor strokes through the calibration centre, first across a range of speeds and then at the motor's resonance speed with candidate registers
- **AND** the console and status show the motor, the stage and the progress

#### Scenario: No clear resonance
- **WHEN** a motor's speed scan finds no clear resonance peak within the speeds that fit
- **THEN** that motor's registers are left as they are, and the report says no resonance was found and names the loudest speed

#### Scenario: Tuning can't start
- **WHEN** a print is running or paused, X, Y or Z isn't homed, or another measurement is running
- **THEN** the command fails with a message naming what is missing, and the toolhead doesn't move

### Requirement: A tuned result is saved only when it beats the current registers
A motor's tuned registers SHALL replace its current ones only when they measure lower than the current registers in every back-to-back round, in each direction. Where the speed scan found further resonances, they SHALL also measure no higher at any of them. A saved result SHALL go to printer.cfg without restarting Klipper and apply at once. The registers it replaced SHALL be kept for restoring.

#### Scenario: Tuning finds better registers
- **WHEN** a motor's winner is lower in every round in both directions, and lower or within noise at every other resonance
- **THEN** printer.cfg holds the motor's new registers, the driver uses them at once, Klipper doesn't restart, and a report is saved

#### Scenario: Tuning finds nothing better
- **WHEN** the winner isn't lower in every round in one direction, or measures higher at another resonance
- **THEN** the motor keeps its registers, and the report says which check failed and by how much

#### Scenario: Phase correction after tuning
- **WHEN** tuning saves new registers for a motor with a phase correction profile
- **THEN** phase correction reports that motor's setup changed and suggests recalibrating

### Requirement: Chopper tuning never homes on test registers and always puts them back
Tuning and verification SHALL keep the printer homed and SHALL NOT home X or Y while candidate registers are loaded. When a session ends, is stopped, or fails, each motor's registers, acceleration, input shaping and phase correction SHALL be back to what they were, unless the session saved new registers. A Klipper restart SHALL load the saved registers.

#### Scenario: Operator stops tuning
- **WHEN** the operator stops tuning, or a measurement fails partway through
- **THEN** the toolhead stops after the current stroke, the motors' registers are what they were before the session, and nothing is saved
- **AND** phase correction is back on wherever it was on before

#### Scenario: Klipper restarts mid-session
- **WHEN** Klipper restarts or loses its MCU during tuning
- **THEN** the drivers start on the registers saved in printer.cfg, and no partial result is saved

### Requirement: Driver temperature stops chopper tuning
Before every stroke, tuning and verification SHALL read each measured driver's overtemperature flags and die temperature where the driver reports it, and stop the session at an overtemperature warning or at 100 °C.

#### Scenario: Driver runs hot
- **WHEN** a driver reports an overtemperature warning or 100 °C or more during tuning
- **THEN** the session stops before the next stroke, the registers are put back, and the console says which driver ran hot and to let it cool

### Requirement: Chopper tuning moves stay inside the printer's calibration area
Tuning and verification strokes, and the moves to and from them, SHALL stay inside the axis limits minus a margin and inside the printer's calibration area, the same area phase correction uses. A speed whose stroke doesn't fit SHALL be skipped and reported.

#### Scenario: Stroke would leave the area
- **WHEN** a speed's stroke can't fit inside the calibration area around the calibration centre
- **THEN** that speed isn't measured, and the report names it as skipped for lack of room

### Requirement: Chopper tuning verification compares the saved and previous registers
`VO_CHOPPER_TUNING_VERIFY` SHALL measure each tuned motor at its resonance speed and its further resonances, with the saved and the previous registers in alternating rounds, and report each speed and direction as lower, higher, unclear or near the noise floor. Verification SHALL NOT change the saved registers.

#### Scenario: Verification completes
- **WHEN** the operator verifies a tuned, homed, idle printer
- **THEN** a verification report is saved, the console names each motor's result, and the drivers are on their saved registers

### Requirement: Chopper registers can be restored
`VO_CHOPPER_TUNING_RESTORE` SHALL put back each motor's registers from before the last save. With `STOCK=1` it SHALL put back the stock registers. Either SHALL save to printer.cfg without restarting Klipper, and SHALL be refused while a print is running or paused.

#### Scenario: Operator restores
- **WHEN** the operator restores on an idle printer
- **THEN** the drivers use the previous registers at once, and printer.cfg holds them

#### Scenario: Valve Oil is uninstalled
- **WHEN** Valve Oil is uninstalled from a printer with tuned chopper registers
- **THEN** printer.cfg no longer sets the X/Y chopper registers, and the drivers start on the stock registers, which the sensorless home was set up on

#### Scenario: Operator restores during a print
- **WHEN** the operator restores, tunes or verifies while a print is running or paused
- **THEN** the command fails with a message, and the registers stay as they are

### Requirement: Sensorless homing uses the stock chopper registers
On a printer whose X/Y motors home sensorlessly, each X or Y homing move SHALL run on the stock chopper registers, and the saved registers SHALL be back in the drivers once the move ends, whether it succeeded or failed.

#### Scenario: Homing a tuned printer
- **WHEN** X or Y homes on a printer with tuned chopper registers, between prints or in a print's start
- **THEN** the homing move runs on the stock registers and homes as it did before tuning
- **AND** after the move the drivers are on the tuned registers again

#### Scenario: Homing fails
- **WHEN** an X or Y homing move fails
- **THEN** the drivers are on the tuned registers again once the failed home has ended, before any later move

### Requirement: Chopper tuning measurement and analysis don't burden Klipper
While tuning or verifying, Klipper's process SHALL hold no accelerometer sample beyond the batches waiting for the disk, at most 2 seconds of them, SHALL write them outside its main loop, and SHALL load no numeric library. The planning and scoring SHALL run in a separate low-priority process, and Klipper SHALL keep serving other requests while it waits.

#### Scenario: Long tuning
- **WHEN** tuning records for many minutes
- **THEN** Klipper's memory doesn't grow with the samples recorded, and its main loop isn't held by the analysis

### Requirement: Chopper tuning in Valve Oil UI
Tune → Motion SHALL list Chopper tuning just before Phase correction where chopper tuning is supported. Selected, it SHALL show each motor's registers and whether they are stock, tuned or kept, start tuning and verification after a confirmation naming the moves and duration, stop a running session, restore, and list past reports newest first with open, download and delete.

#### Scenario: Operator tunes from Motion
- **WHEN** the operator starts tuning from Chopper tuning and confirms
- **THEN** Motion shows the motor, stage and progress, and the vibration measured so far
- **AND** when it ends, its report shows in Motion's main area, and the row shows the registers in use

#### Scenario: Operator opens a tuning report
- **WHEN** the operator opens a tuning report
- **THEN** Motion shows per motor the speed scan with the resonance chosen, the candidates' scores, and each back-to-back round's vibration for the current and tuned registers in each direction, drawn from the report

#### Scenario: Printer it can't run on
- **WHEN** the printer's X or Y motor has no Trinamic driver
- **THEN** Tune → Motion doesn't list Chopper tuning
