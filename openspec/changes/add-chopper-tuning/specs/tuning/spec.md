# Spec Delta

## ADDED Requirements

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

## MODIFIED Requirements

### Requirement: Guided full calibration follows the printer's safe sequence
Valve Oil UI and the VO touchscreen SHALL offer a full calibration path, including after installation, in the order input shaper, chopper tuning and phase correction where supported, a full bed mesh, and print Z offset. Input shaper SHALL run Shake&Tune's calibration of both axes. The bed step SHALL run Z tilt where the printer has it, then a full mesh saved as the `default` profile, and SHALL NOT run QIDI's `M4029` or change the print Z offset. Existing individual tools SHALL remain available.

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

#### Scenario: Chopper tuning comes before phase correction
- **WHEN** the printer supports both chopper tuning and phase correction, and chopper tuning hasn't run for the motors' current setup
- **THEN** phase correction can't start until chopper tuning has run, and the guide says chopper tuning comes first
- **AND** after chopper tuning saves new registers, phase correction shows as needing a run

#### Scenario: Following measurements
- **WHEN** input shaper sweeps, chopper tuning measures, or the bed mesh probes during full calibration
- **THEN** both interfaces show the axis and frequency the sweep has reached, the motor and stage chopper tuning is on, or mark each probed mesh point, counting a point probed twice once and Z tilt's probes not at all
- **AND** the touchscreen animates only while the guide shows, and time alone never adds a measurement
