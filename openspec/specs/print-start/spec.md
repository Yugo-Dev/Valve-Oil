# print-start Specification

## Purpose

How a print starts: the slicer start paths, chamber and staggered heating, the start's reported stages, the bed mesh and
leveling a print runs, and the choices made for one print.

## Requirements

### Requirement: Controlled slicer start paths
OrcaSlicer and QIDI Studio packs SHALL implement the same functional print-start branches while printer-side Klipper state selects mesh preparation and parser-specific syntax and ordered invariants remain controlled by `openspec/contracts/gcode-paths/start-print.path.json`.

#### Scenario: Slicer entrypoints satisfy the path contract
- **WHEN** either slicer pack is validated
- **THEN** its required and forbidden commands, ordering, temperature inputs, selected tool, and parser-specific placeholders satisfy the controlled path contract
- **AND** no slicer start call supplies or configures a bed-mesh profile preference
- **AND** first-layer temperature and the selected tool are established before front-bed priming

#### Scenario: Existing printer state retains adaptive meshing
- **WHEN** `vo_start_bed_mesh_profile` is absent from Klipper saved variables or contains an empty string
- **THEN** Valve Oil print start reports fresh adaptive `kamp` calibration to the Klipper console
- **AND** it performs fresh adaptive `kamp` calibration
- **AND** the behavior applies to existing sliced files and both repository slicer packs
- **AND** the behavior applies to retained Box filament, fresh Box filament, and external-spool starts

#### Scenario: Named saved profile is selected persistently
- **WHEN** `vo_start_bed_mesh_profile` contains a non-empty profile name
- **AND** the named saved profile exists
- **THEN** Valve Oil print start reports the named saved profile to the Klipper console
- **AND** it clears stale active mesh state and asks Klipper to load that exact profile name
- **AND** it skips print-start bed-mesh calibration
- **AND** the behavior applies to existing sliced files and both repository slicer packs
- **AND** the behavior applies to retained Box filament, fresh Box filament, and external-spool starts

#### Scenario: Named profile is unavailable
- **WHEN** `vo_start_bed_mesh_profile` contains a non-empty profile name
- **AND** Klipper cannot load that saved profile name
- **THEN** print preparation stops with Klipper's profile-load error
- **AND** it does not silently continue without mesh compensation or create a new mesh

#### Scenario: Saved-profile preference is operator-controlled
- **WHEN** the operator saves a non-empty string to `vo_start_bed_mesh_profile`
- **THEN** subsequent Valve Oil starts use that named profile until the saved value changes
- **AND** saving an empty string restores fresh adaptive calibration
- **AND** installation does not create or overwrite the optional preference

#### Scenario: Proven retained Box filament avoids reload
- **WHEN** Box availability, filament detection, logical mapping, synchronized physical slot, material, and vendor identity all prove retained-filament reuse
- **THEN** vendor loading and rear purge/cleanup actions are skipped
- **AND** common temperature waits, tilt, selected mesh preparation, offset, and sensor preparation still run

#### Scenario: Retained material identity compares saved filament IDs as text
- **WHEN** retained-filament reuse compares the slot's saved filament ID with the retained one
- **THEN** both compare as trimmed text, so string IDs such as `QFA94` and `QFA00` stay distinct and numeric IDs keep matching themselves
- **AND** end-print retention saves the filament ID as a string
- **AND** a retained filament ID that is not a string, such as one saved by an earlier release, does not prove reuse

#### Scenario: Fresh Box filament retains vendor ownership
- **WHEN** the Box is enabled and retained reuse is not proven
- **THEN** start delegates feeder, cutter, retry, runout, RFID, and vendor cleaning ownership to the Box stack
- **AND** Valve Oil purge cleanup runs before a full-width cable-chain orientation traverse and rear scraping across the stock Y395–Y397 footprint

#### Scenario: External spool avoids Box-only actions
- **WHEN** the Box is unavailable or disabled
- **THEN** retained Box state is invalidated and Box load or purge actions are not called
- **AND** non-extruding rear cleaning uses the same cable-chain orientation and stock Y395–Y397 scrape footprint before common print preparation

#### Scenario: Exhaust fan is off when printing begins
- **WHEN** print start has turned the exhaust fan on at full speed after the purge or nozzle cleaning because there is no chamber target
- **THEN** OrcaSlicer start G-code ends by turning the exhaust fan off
- **AND** OrcaSlicer's own exhaust command, written after the start G-code when a used filament has air filtration on during the print, still sets the print's exhaust speed

#### Scenario: Prime line remains first-layer aware
- **WHEN** common preparation completes
- **THEN** the prime line uses available room ahead of first-layer bounds or a fixed safe fallback
- **AND** ahead of the first-layer bounds, the line ends in front of where the print first extrudes after the start G-code, reached from the right, or from the left when there's no room on that point's right, and stays on the bed and clear of the printer's cutter
- **AND** a print whose file Klipper can't read ahead in, or that doesn't extrude within the read-ahead, gets its line ending at the first layer's left edge
- **AND** nozzle-temperature Z compensation is applied from a known absolute reference after mesh and offset application

#### Scenario: Prime line retract is put back at the first part
- **WHEN** compatible slicer start G-code finishes the prime line's tapered end
- **THEN** it calls `_VO_PRIME_RETRACT`, which retracts 0.8 mm before the nozzle lifts off and travels to the first part
- **AND** the next G0, G1, G2 or G3 that extrudes, after that travel, first extrudes the same 0.8 mm back, once, without changing the G-code E position
- **AND** a print that ends before anything extrudes puts nothing back, and G0 through G3 go straight to Klipper again either way

### Requirement: Optional minimum chamber startup temperature
Valve Oil's print start SHALL accept a chamber startup minimum independently of the chamber heating target, with compatible slicer G-code for OrcaSlicer 2.4.2 and later.

#### Scenario: Positive minimum releases startup while heating continues
- **WHEN** OrcaSlicer start G-code supplies a positive minimum from the initial tool's filament profile
- **THEN** retained Box filament, fresh Box filament, and external-spool starts wait for that exact minimum before leveling
- **AND** the minimum is capped at the requested chamber target
- **AND** chamber heating retains the requested target throughout subsequent leveling and printing without another full-target wait
- **AND** a zero chamber target or unavailable chamber heater causes no chamber wait

#### Scenario: Independent slicer and macro updates preserve startup
- **WHEN** the minimum is omitted or zero
- **THEN** updated macros preserve the existing chamber startup wait threshold of target minus 3 degrees, bounded at zero
- **AND** existing sliced files and QIDI Studio starts retain their established behavior

#### Scenario: Updated slicer G-code remains usable with older macros
- **WHEN** updated OrcaSlicer start G-code runs against older Valve Oil macros
- **THEN** the optional minimum parameter is ignored and the established chamber wait remains active

#### Scenario: Minimum applies to staggered heating
- **WHEN** staggered heating is enabled and target-bearing start G-code supplies a positive chamber minimum
- **THEN** the chamber stage waits for the minimum before its configured dwell and nozzle activation
- **AND** subsequent filament preparation uses the same minimum rather than waiting for the full target
- **AND** prior no-argument starts preserve their active-target heating behavior

### Requirement: Exhaust fan leaves the chamber heater on
`M106 P3` SHALL set the exhaust fan without changing the chamber heater target, replacing QIDI's `M106`, which set the chamber target to zero whenever P3 was set above zero. The other fan indexes SHALL keep QIDI's behavior.

#### Scenario: Exhaust turned on while the chamber heats
- **WHEN** `M106 P3` turns the exhaust fan on from off while the chamber heater has a positive target
- **THEN** the chamber heater keeps its target
- **AND** the console warns that the exhaust fan is on while the chamber heats, naming the fan speed and chamber target, and that the filament profile's exhaust fan can be turned off

#### Scenario: Exhaust turned off before the chamber heater check fails
- **WHEN** the exhaust fan is on while the chamber heater has a positive target
- **AND** the chamber either accrues half the heater check's maximum error, stays below the line 1 °C above the lower edge of the check's hysteresis band for 10 readings in a row after holding at or above it for 10 readings in a row, or goes half the check's gain time without the required gain while approaching its target
- **THEN** the exhaust fan is turned off before the check can stop the printer, and the console warns with the chamber temperature and target
- **AND** the chamber heater target and the heater check are unchanged

#### Scenario: Print file can't turn the exhaust back on
- **WHEN** the exhaust fan was turned off this way during a print
- **AND** `M106 P3` above zero comes from the print file, or a macro it ran, while the chamber heater has a positive target
- **THEN** the fan stays off and the console says the console, Fluidd, Valve Oil UI, or the touchscreen can still turn it on, until no print is running or paused
- **AND** `M106 P3` from anywhere else sets the fan, and the exhaust fan is turned off again if the chamber falls behind

#### Scenario: Chamber keeping up leaves the exhaust on
- **WHEN** the exhaust fan is on and the chamber stays within the band or keeps gaining at the heater check's required rate
- **AND** single readings wander across the band's edge or the line above it
- **THEN** the exhaust fan is left at its requested speed

#### Scenario: Exhaust speed changes without a repeated warning
- **WHEN** `M106 P3` sets the exhaust fan while it is already on, sets it off, or sets it while the chamber heater has no target
- **THEN** the fan speed changes and no warning is printed

### Requirement: Optional staggered print-start heating
Valve Oil's configuration SHALL provide a default-disabled print-start mode that orders requested heater warm-up as bed, chamber, then nozzle, applies a configurable non-negative dwell between active stages, and preserves the existing start entrypoint for previously installed slicer G-code.

#### Scenario: Default startup behavior remains compatible
- **WHEN** staggered heating is disabled or not configured
- **THEN** the established concurrent print-start heating behavior remains active
- **AND** target-bearing and prior no-argument start invocations both continue through homing and filament preparation without requiring a slicer profile migration

#### Scenario: Target-bearing start uses ordered heating
- **WHEN** staggered heating is enabled and the start entrypoint receives bed and chamber targets
- **THEN** the requested bed reaches its startup wait threshold and the configured dwell completes before requested chamber heating begins
- **AND** the requested chamber reaches its startup wait threshold and the configured dwell completes before nozzle heating begins
- **AND** the inter-stage dwell defaults to 10 seconds
- **AND** saved enablement and dwell overrides survive Valve Oil installer updates
- **AND** homing and subsequent print preparation retain their established probing-temperature and safety behavior

#### Scenario: Zero dwell retains ordered activation
- **WHEN** staggered heating is enabled and the inter-stage dwell is configured to zero
- **THEN** no fixed inter-stage delay is added
- **AND** each requested heater still reaches its startup wait threshold before the next heater is activated

#### Scenario: Prior slicer G-code uses active targets
- **WHEN** staggered heating is enabled and prior slicer G-code establishes bed and chamber targets before invoking the start entrypoint without temperature arguments
- **THEN** Valve Oil's start derives the requested stages from the active targets
- **AND** assumes ordered heater control without rejecting the prior invocation

#### Scenario: Unrequested heater stages are skipped
- **WHEN** staggered heating is enabled and the bed or chamber target is zero or its heater is unavailable
- **THEN** that stage is skipped without waiting
- **AND** the remaining requested stages retain bed-before-chamber-before-nozzle order

### Requirement: Print start reports its stages
Valve Oil's print start SHALL report, while it runs, every stage of that start in the order it runs them and the current one, as status any client can read, whichever UI started the print, with the start G-code Valve Oil has shipped and without new start G-code. A planned stage the start doesn't run SHALL leave the list. Reporting SHALL NOT wait, move, or copy another object's status. `openspec/contracts/gcode-paths/` holds where each start path reports its stages.

#### Scenario: Box print start
- **WHEN** a print starts on a Box slot on a Max 4 or Plus 5 without staggered heating
- **THEN** the stages are homing, loading filament, cleaning the nozzle, heating the bed, leveling, homing Z, the bed mesh, and heating the nozzle with the prime line, each current while it runs
- **AND** heating stages carry their targets, the last stage the first layer's temperature, loading the Box slot, and the bed mesh the saved mesh it uses or that it is adaptive

#### Scenario: Staggered heating with a chamber
- **WHEN** staggered heating is on and the print has bed and chamber targets
- **THEN** heating the bed and heating the chamber come before homing and don't appear again later

#### Scenario: Printer without leveling
- **WHEN** a print starts on a Smart 5
- **THEN** the stages have no leveling or Z home

### Requirement: A failed Box load stops print start
When the Box load at print start fails, print start SHALL stop, pause the print, and turn the nozzle off before it purges, waits for the bed or chamber, levels, or probes.

#### Scenario: The filament sticks before the toolhead
- **WHEN** the first load ends with `QDE_004_006`
- **THEN** the print pauses without a purge, a leveling probe, or a mesh
- **AND** resuming with the filament free loads it, levels, meshes, primes, and prints

#### Scenario: The load cell doesn't respond
- **WHEN** the first load ends with `QDE_004_024` and filament is at the toolhead sensor
- **THEN** the print pauses and the console says to fix what the Box's error says
- **AND** resuming purges, levels, meshes, primes, and prints without another load, since QIDI takes the slot as loaded

#### Scenario: Another Box error with filament at the toolhead
- **WHEN** print start's Box step pauses for another reason with filament at the toolhead, such as `QDE_004_021` or a failed unload
- **THEN** the print pauses with the same message, which names no one cause

### Requirement: Resume retries a failed Box load
Resume, from any client, SHALL run print start's filament prep again, with the tool's slot as mapped then, and carry the print on only once filament is at the toolhead and the prep has finished. A retry that fails or ends with an error SHALL leave the print paused and able to be retried. Cancel, a print error, and a Klipper restart SHALL clear the retry, and no other file SHALL start over it.

#### Scenario: The retry fails too
- **WHEN** the operator resumes and the load fails again
- **THEN** the print stays paused with the nozzle off, and the next resume tries the load again

#### Scenario: The retry ends with an error
- **WHEN** the operator resumes and a step after the load raises an error
- **THEN** the print stays paused with the nozzle off, and the next resume runs the whole prep again

#### Scenario: QIDI's resume command
- **WHEN** `RESUME_PRINT` or `TRY_RESUME_PRINT` is sent during the pause
- **THEN** the prep runs again as for Resume, and the print doesn't carry on without it

#### Scenario: Another print started instead
- **WHEN** the operator starts another file during the pause
- **THEN** it's refused and the retry stays, and once the print is cancelled, a pause in the next print resumes without the first print's prep

#### Scenario: The tool no longer loads from the Box
- **WHEN** the operator turns Use QIDI Box off, or maps the tool to the external spool, during the pause and resumes with no filament at the toolhead
- **THEN** the print stays paused without moving and the console says to load filament

### Requirement: Print start stages end with the start
The reported stages SHALL clear when the start ends, is cancelled, or fails, and SHALL stay through a pause during the start, all without new start G-code.

#### Scenario: Start ends
- **WHEN** the prime line's retract runs, or the start G-code sets the print going without a pause during the start
- **THEN** no stage is reported afterwards

#### Scenario: Start stops
- **WHEN** the start is cancelled or a command in it fails
- **THEN** no stage is reported afterwards

#### Scenario: Pause during the start
- **WHEN** the start pauses, such as for a Box load that fails, and resumes
- **THEN** the stages stay until the prime line's retract, or the print's first layer with start G-code that has no retract

### Requirement: QIDI's start sub status gets values it takes
During a print start Valve Oil SHALL NOT pass QIDI's `print_stats_manager` a sub status its start list refuses. A refused value SHALL become QIDI's value for the same step where one exists, and SHALL be left out where none does. Outside a start, sub statuses SHALL reach QIDI unchanged.

#### Scenario: Homing and heating during a start
- **WHEN** a print start homes, waits for the bed or chamber, waits for the nozzle, or meshes
- **THEN** QIDI's sub status is its own value for that step or stays as it was, and the console has no `not valid for main status` line

#### Scenario: Homing outside a print
- **WHEN** the printer homes outside a print
- **THEN** QIDI's sub status is `homing`, as before

### Requirement: Print-start mesh save does not block Klipper
When Valve Oil print start calibrates a fresh adaptive mesh, it SHALL save the pending configuration to `printer.cfg` for power-loss recovery without blocking Klipper's main thread for the read, parse, and write. The saved file SHALL match what QIDI's `SAVE_CONFIG_QD` writes for the same pending values, `printer.cfg` SHALL exist at every moment of the save, and `SAVE_CONFIG` or `SAVE_CONFIG_QD` issued during the save SHALL wait for it to finish.

#### Scenario: Fresh mesh saved in the background
- **WHEN** Valve Oil print start calibrates a fresh `kamp` mesh
- **THEN** the mesh and `profile_name` are saved for power-loss recovery
- **AND** print start continues while the file is written, with no Klipper stall from the save

#### Scenario: Background save fails
- **WHEN** the background save cannot write `printer.cfg` or a pending value conflicts with an included file
- **THEN** `printer.cfg` is left unchanged and the console reports the failure
- **AND** the print continues

#### Scenario: Config save during a background save
- **WHEN** `SAVE_CONFIG` or `SAVE_CONFIG_QD` runs while a background save is writing
- **THEN** it starts only after the background save finishes

### Requirement: Bed mesh fade
Valve Oil's configuration SHALL fade the bed mesh from 1 mm to the height in the saved variable `vo_bed_mesh_fade_end`, default `10`, converging on the mesh's average, and SHALL leave fade off when it is `0`. A height above `0` and below `5` SHALL count as `5`. A change SHALL take effect when Klipper next restarts. A `fade_start`, `fade_end`, or `fade_target` in `printer.cfg`'s `[bed_mesh]` SHALL leave the fade as configured there. Valve Oil UI SHALL show the setting in Settings → Printer.

#### Scenario: Default fade
- **WHEN** a print starts with a bed mesh and `vo_bed_mesh_fade_end` unset
- **THEN** mesh correction fades out by 10 mm, and moves above 10 mm are not split by the mesh

#### Scenario: Fade turned off
- **WHEN** `vo_bed_mesh_fade_end` is `0` and Klipper has restarted
- **THEN** the mesh applies at every height, as in QIDI's configuration

#### Scenario: Small fade height
- **WHEN** `vo_bed_mesh_fade_end` is `2` and a print start loads a mesh with a point 1.5 mm below Z0
- **THEN** the mesh fades out by 5 mm and loads, where Klipper would refuse a mesh with a point further from Z0 than the fade distance

### Requirement: Bed mesh area and probe points
Valve Oil's configuration SHALL set `[bed_mesh]`'s `mesh_min`, `mesh_max`, and `probe_count` from the saved variables `vo_bed_mesh_min`, `vo_bed_mesh_max`, and `vo_bed_mesh_probe_count`, each an X and a Y, before Klipper builds the bed mesh. An unset or `None` value SHALL leave `printer.cfg`'s. A change SHALL take effect when Klipper next restarts. Valve Oil UI and the VO screen SHALL offer them in Settings → Printer, with a way back to `printer.cfg`'s.

#### Scenario: More probe points for a warped bed
- **WHEN** `vo_bed_mesh_probe_count` is `[11,11]` on a printer whose `printer.cfg` probes 7 by 7 with `bicubic`, and Klipper has restarted
- **THEN** a full bed mesh probes 11 by 11, and print start's adaptive mesh scales its points from 11

#### Scenario: Values kept through a QIDI firmware update
- **WHEN** the bed mesh values are saved and a QIDI firmware update puts `printer.cfg` back to stock
- **THEN** Klipper's next start uses the saved values, as before the update

### Requirement: Bed mesh values Klipper can build
The bed mesh settings SHALL take only whole probe counts of 3 to 6 for `lagrange` and 4 to 11 for `bicubic`, and an area inside `printer.cfg`'s `mesh_min` and `mesh_max` at least 20 mm a side, and SHALL otherwise use `printer.cfg`'s value and log why. A round mesh, or a `zero_reference_position`, `relative_reference_index`, or `faulty_region` in `[bed_mesh]`, SHALL leave the mesh as configured, and the settings SHALL NOT be shown.

#### Scenario: An area or count the mesh can't take
- **WHEN** a saved area reaches outside `printer.cfg`'s, is under 20 mm a side, or a saved count is outside the algorithm's limits
- **THEN** Klipper starts with `printer.cfg`'s value for it, and the log says why

### Requirement: Bed mesh and polar cooler chosen for one print
VO UI's print dialog SHALL let the operator choose, for the print it starts, an adaptive bed mesh or any mesh saved in Klipper by name, and, where the polar cooler is offered, whether to run it. The dialog SHALL start from the printer's settings. The choice SHALL apply to that print only and SHALL NOT change the printer's settings. The dialog SHALL NOT offer a full-bed mesh.

#### Scenario: Saved mesh chosen for one print
- **WHEN** an operator picks a saved mesh in the print dialog and starts the file
- **THEN** that print loads the chosen mesh and calibrates no other, the printer's mesh setting is unchanged, and the next print started from a slicer uses the setting

#### Scenario: Polar cooler turned off for one print
- **WHEN** an operator turns the polar cooler off in the print dialog on a printer that has one and starts the file
- **THEN** that print runs without the polar cooler, and the next print uses the printer's polar cooler setting

#### Scenario: Polar cooler with no choice
- **WHEN** a file sliced with Valve Oil's OrcaSlicer or QIDI Studio start G-code starts with no choice made for it
- **THEN** the polar cooler runs only if the printer's polar cooler setting is on, on every printer, and the print dialog opens on that setting

#### Scenario: A choice that isn't used
- **WHEN** a choice is made but that file's print doesn't start, or another file starts first
- **THEN** no print uses the choice, and the print that starts uses the printer's settings

### Requirement: Polar cooler offered where one may be attached
Valve Oil SHALL offer the polar cooler, as a print choice and as a switch with the fans, on printers whose configuration defines its pin while the saved setting `vo_polar_cooler_attached` is on, as it is until the operator turns it off, since the printer can't tell whether one is plugged in. VO UI's Fans and lights and Output pins SHALL show its switch only where it is offered.

#### Scenario: Polar cooler offered by default
- **WHEN** the print dialog opens on a Max 4 or Plus 5 where Polar cooler attached was never saved
- **THEN** the dialog offers the polar cooler choice, and Fans and lights shows its switch

#### Scenario: No polar cooler attached
- **WHEN** the print dialog opens on a printer whose configuration has no polar cooler pin, or with Polar cooler attached turned off
- **THEN** the dialog offers no polar cooler choice, and neither Fans and lights nor Output pins shows its switch

### Requirement: Filament source chosen for one print
VO UI's print dialog SHALL offer each Box slot that suits a filament and the external spool as that filament's source, for the print it starts. With Use QIDI Box on, choosing the external spool for any filament SHALL choose it for every filament, and the print SHALL run from the external spool with the Box back on at its end. With Use QIDI Box off, the dialog SHALL show every filament on the external spool and say the Box is off.

#### Scenario: External spool chosen with the Box on
- **WHEN** an operator chooses the external spool for a filament and starts the print
- **THEN** every filament in the dialog shows the external spool, print start prints from the external spool without loading a Box slot, and Use QIDI Box is on again after the print ends normally

#### Scenario: Box slots chosen
- **WHEN** an operator chooses a Box slot for every filament and starts the print
- **THEN** each tool's slot is saved before the print starts and Use QIDI Box is unchanged

#### Scenario: Use QIDI Box is off
- **WHEN** the print dialog opens with Use QIDI Box off and a Box attached
- **THEN** every filament shows the external spool, the dialog says the Box is off and where to turn it on, and starting the print saves no tool's slot and leaves Use QIDI Box off

### Requirement: Leveling steps run only on printers that have them
Valve Oil's macros SHALL run `Z_TILT_ADJUST` only when Klipper has a `z_tilt` object, and the bed screw check only when screw positions are configured.

#### Scenario: Print start without Z tilt
- **WHEN** a Valve Oil print start or bed soak test runs on a printer without `[z_tilt]`
- **THEN** it skips the Z tilt step and its sub-status and continues to the bed mesh

#### Scenario: Bed screw check without screw positions
- **WHEN** `VO_CORNER_BED_SCREW_CHECK` runs on a printer without `[screws_tilt_adjust]`
- **THEN** it stops before homing and says the printer has no bed screw positions set up

### Requirement: Chamber heating stays within the printer's cap
Where a printer profile sets `chamber_max_temp`, Valve Oil's chamber wait, the staggered start, the bed soak test, and a bed dry SHALL lower a higher chamber target to it, and the chamber wait SHALL wait for at most 3 °C below it. A bed dry on a printer without the value SHALL hold the chamber at least 3 °C below the chamber heater's `max_temp`. Printers without the value SHALL otherwise behave as before.

#### Scenario: A chamber target above the Q2's cap
- **WHEN** a print start, bed soak test, or bed dry asks a Q2 for a chamber above 65 °C
- **THEN** the chamber heats to 65 °C, as QIDI's Q2 `M141` does, and print start waits for no more than 62 °C

#### Scenario: A bed dry hotter than the chamber heater allows
- **WHEN** a 90 °C bed dry runs on a Max 4 or Plus 5, whose chamber heater's `max_temp` is 68 °C
- **THEN** the bed heats to 90 °C and the chamber to 65 °C

### Requirement: Auxiliary fan while the chamber heats
While Valve Oil's print start waits for the chamber, on a printer with a chamber heater and an auxiliary fan, it SHALL run the auxiliary fan at the saved variable `vo_chamber_heat_aux_fan`, in % from `0` to `100`, default `50`, and SHALL put back the fan's earlier speed when the wait ends. It SHALL NOT slow a faster fan. Valve Oil UI SHALL show the setting in Settings → Printer as Off, 25, 50, 75, and 100%.

#### Scenario: A cold chamber at print start
- **WHEN** a print starts with a chamber target on a Max 4, Plus 5, or Q2, with or without staggered heating, and the setting unsaved
- **THEN** the auxiliary fan runs at 50% until the chamber reaches its start threshold, then goes back to its earlier speed

#### Scenario: A fan already running faster
- **WHEN** the auxiliary fan runs at 100% when print start begins waiting for the chamber
- **THEN** the fan stays at 100% through the wait

#### Scenario: Turned off, or nothing to wait for
- **WHEN** `vo_chamber_heat_aux_fan` is `0`, or the chamber is already at its start threshold
- **THEN** print start leaves the auxiliary fan as it is

#### Scenario: Outside print start
- **WHEN** QIDI's `M191` waits for the chamber, or a print is printing
- **THEN** Valve Oil leaves the auxiliary fan to whatever sets it

#### Scenario: A start that stops during the wait
- **WHEN** a print is cancelled or Klipper restarts while print start waits for the chamber
- **THEN** the cancel turns the auxiliary fan off as it does for any cancel, a restart leaves it off, and the next print start runs the fan again from its current speed

### Requirement: Filament drying on the bed
Between prints, Valve Oil configuration SHALL dry filament on the bed at a temperature from 40 to 100 °C for 1 to 24 hours. It SHALL home what isn't homed, lower the bed, move the toolhead just in front of the waste chute, then heat the bed and, where the printer has one, the chamber to the drying temperature. It SHALL hold the bed at least 3 °C below the bed heater's `max_temp`. The printer's status SHALL report the dry's temperature and when it ends.

#### Scenario: A dry started
- **WHEN** an operator starts a 70 °C dry for 12 hours on a Max 4 with X and Y homed and Z unhomed
- **THEN** the printer homes Z, lowers the bed to Z 302, just above the chamber heater's outlet, parks the toolhead just in front of the waste chute, heats the bed to 70 °C and the chamber to 65 °C, and reports that the dry ends 12 hours later

#### Scenario: Asked for more than 24 hours or outside 40 to 100 °C
- **WHEN** a dry is asked for 30 hours, or at 120 °C
- **THEN** the dry doesn't start, nothing moves or heats, and the console says the allowed range

#### Scenario: During a print
- **WHEN** a dry is asked for while a print is printing or paused, or while Valve Oil's installer runs
- **THEN** the dry doesn't start, nothing moves or heats, and the console says why

#### Scenario: A printer without a chamber heater
- **WHEN** a dry starts on a Smart 5
- **THEN** only the bed heats, and the exhaust fan stays off

#### Scenario: A dry hotter than the bed allows
- **WHEN** a 90 °C dry starts on a Smart 5, whose bed QIDI advertises up to 80 °C
- **THEN** the bed heats to 80 °C, and the console says the bed holds at most 80 °C for a dry

### Requirement: Where the bed waits during a bed dry
During a bed dry the bed SHALL wait as low as it can without blocking the chamber heater's outlet. That's Z 302 on the Max 4, Z 142 on the Plus 5, Z 217 on the Q2, and 10 mm above the bottom of Z's travel on the Smart 5.

#### Scenario: Where the bed waits
- **WHEN** a dry starts on a Plus 5, a Q2, or a Smart 5
- **THEN** the bed goes to Z 142 on the Plus 5 and Z 217 on the Q2, just above the chamber heater's outlet, and 10 mm above the bottom of Z's travel on the Smart 5

### Requirement: No bed dry without a chamber
A printer without an enclosed chamber SHALL NOT offer a bed dry.

#### Scenario: A printer without a chamber
- **WHEN** Klipper starts on a Q2C, which has no chamber
- **THEN** it has no `VO_BED_DRY` command and no bed dry status, and Valve Oil UI and the VO screen offer no Dry

### Requirement: A bed dry ends on its own schedule
A bed dry SHALL turn the bed and the chamber off when its time runs out, when the operator stops it, or when any command turns the bed off. Klipper's idle timeout SHALL NOT end it. A bed target changed to another nonzero value SHALL keep the dry running. Nothing SHALL move when a dry ends. After a Klipper restart or a power cut, nothing SHALL heat until an operator starts it.

#### Scenario: The time runs out
- **WHEN** a dry's time runs out
- **THEN** the bed and the chamber turn off, the auxiliary fan goes back to its earlier speed, the bed and toolhead stay where they are, and the status reports no dry

#### Scenario: Stopped, or the bed turned off
- **WHEN** the operator stops the dry, or a cool down or `M140 S0` turns the bed off during it
- **THEN** the dry ends as when its time runs out

#### Scenario: Longer than the idle timeout
- **WHEN** a 24-hour dry passes Klipper's 12-hour idle timeout
- **THEN** the bed and the chamber keep their targets, and the dry ends after 24 hours

#### Scenario: Klipper restart or power cut
- **WHEN** Klipper starts again after a restart or a power cut during a dry
- **THEN** no heater has a target, and the status reports no dry

### Requirement: Fans during a bed dry
While a bed dry heats the chamber, it SHALL run the auxiliary fan at the saved chamber-heat speed `vo_chamber_heat_aux_fan` without slowing a faster fan, and SHALL keep the exhaust fan off. The dry SHALL put back the auxiliary fan's earlier speed when it ends.

#### Scenario: Default speed
- **WHEN** a dry starts on a Max 4, Plus 5, or Q2 with `vo_chamber_heat_aux_fan` unsaved
- **THEN** the auxiliary fan runs at 50% and the exhaust fan stays off until the dry ends

#### Scenario: Auxiliary fan turned off
- **WHEN** `vo_chamber_heat_aux_fan` is `0`
- **THEN** the dry leaves the auxiliary fan as it is

### Requirement: No print start or homing during a bed dry
While a bed dry runs, Valve Oil configuration SHALL refuse a print start, a power-loss resume, and homing, and SHALL say that filament is drying on the bed and the dry must be stopped first. The refusal SHALL leave the dry, the heaters, and the fans as they were.

#### Scenario: Print started during a dry
- **WHEN** a print is started from Valve Oil UI, the VO screen, the slicer, or QIDI's touchscreen while the bed dries
- **THEN** the print doesn't start, nothing moves, and the operator is told to stop the dry first

#### Scenario: Homing during a dry
- **WHEN** `G28`, or a command that homes before probing, runs while the bed dries
- **THEN** nothing moves, the command stops with the same message, and the dry carries on

#### Scenario: After the dry
- **WHEN** a print is started after the dry has ended or been stopped
- **THEN** the print starts as it would have without the dry
