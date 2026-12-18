# qidi-box-filament Specification

## Purpose

Moving filament with a QIDI Box and without one: feeding, loading, unloading, ejecting, cutting, wiping, stopping a
flow, the external spool, and the Box configuration Valve Oil writes.

## Requirements

### Requirement: Non-owning QIDI Box reconciliation
The installer SHALL keep an available QIDI Box usable without claiming ownership of vendor saved variables or silently replacing existing non-empty tool mappings. Box availability SHALL be recognized for every supported firmware's Box transport, including the legacy USB Box configuration and the RS-485 Box stack.

#### Scenario: Optional Box state is reconciled conservatively
- **WHEN** the Box stack is available
- **THEN** a new install turns Box support on without asking, and a later install or update leaves Box support as the operator set it
- **AND** missing active mappings are created as identity mappings
- **AND** existing non-empty mappings are left as they are, and no run asks about them

#### Scenario: Box availability is transport-independent
- **WHEN** a QIDI Box is attached through either the legacy USB configuration or the RS-485 Box stack
- **THEN** Box enablement and tool-mapping reconciliation treat the Box as available
- **AND** a printer with no attached Box is not treated as Box-capable solely because firmware always loads Box controller objects

#### Scenario: Automatic reconciliation preserves vendor state
- **WHEN** noninteractive install or update observes Box topology while the printer is idle
- **THEN** missing active mappings are created and existing non-empty mappings are preserved
- **AND** busy, unavailable, or not-ready Klipper state causes no reconciliation writes
- **AND** every write uses Klipper's live `SAVE_VARIABLE` command through Moonraker, verifies its live value and, when a source-patch restart occurs, verifies it again after the replacement process; it never restores a whole saved-variable file during rollback
- **AND** a write Moonraker accepted but Klipper has not answered within 10 seconds, as while QIDI's start-up Box check holds the G-code queue, is not sent again: the operator is told the installer is waiting, and the install fails only when the live value has not appeared after 10 minutes
- **AND** saved-variable changes are excluded from installer ownership and uninstall

### Requirement: QIDI Box motion release defaults
The installer SHALL save the detected printer's release Box motion profile only when no Box motion setting exists in Klipper saved variables, and SHALL move a setting group that is still at an earlier release's defaults to the current release defaults.

#### Scenario: Printers without motion settings receive the release profile
- **WHEN** install, update, or idle automatic-update repair finds none of the Box motion settings
- **THEN** it saves the detected printer's release profile through Moonraker after Klipper is ready and verifies the live values
- **AND** a Max 4 gets a 950 mm fast push, QIDI's fast and unload speeds, a 25 mm/s approach, and a 55 mm extruder pull-back, and a Plus 5 gets an 850 mm fast push with QIDI's values for the rest

#### Scenario: Operator motion settings are preserved
- **WHEN** any Box motion setting exists, including one saved as `None` to use the vendor value
- **THEN** no motion setting is written, except an earlier default moved as below
- **AND** uninstall does not remove or reset the settings

#### Scenario: Earlier faster speed defaults are lowered
- **WHEN** install, update, or idle automatic-update repair on a Max 4 finds both fast load speeds at 120 and 100 mm/s, or both unload speeds at 115 and 120 mm/s
- **THEN** it saves that pair as the release defaults, 85 and 65 mm/s or 65 and 85 mm/s, and verifies the live values
- **AND** a pair with either speed changed is left unchanged

#### Scenario: Earlier Max 4 pull-back and approach defaults are raised
- **WHEN** install, update, or idle automatic-update repair on a Max 4 finds the extruder pull-back at 50 mm or the approach speed at 15 mm/s
- **THEN** it saves that setting as the release default, 55 mm or 25 mm/s, and verifies the live value
- **AND** every other motion setting is left unchanged

### Requirement: Filament and QIDI Box state lifecycle
Valve Oil's macros SHALL keep external-spool runout policy independent from vendor Box recovery, retain filament only when the saved preference equals `1` and physical Box state is provable, and normalize tool mappings only at safe lifecycle boundaries. Box-dependent behavior SHALL use one transport-independent Box-availability definition.

#### Scenario: Box availability is transport-independent
- **WHEN** a QIDI Box is attached through either the legacy USB configuration or the RS-485 Box stack
- **THEN** Valve Oil start, retention, unload, cleanup, runout, and resume paths take their Box branches
- **AND** with no attached Box they take their non-Box branches even though firmware always loads Box controller objects

#### Scenario: External runout pause is independently switchable
- **WHEN** automatic external-spool pause is disabled
- **THEN** sensor events and exhausted status remain visible while automatic external pause is suppressed
- **AND** QIDI Box runout, reload, status, and resume remain vendor-controlled
- **AND** the setting returns enabled after Klipper restart

#### Scenario: A toolhead runout acts only while still true
- **WHEN** the toolhead sensor's runout handling runs, which Klipper delays until the command running when the sensor emptied finishes
- **AND** the sensor detects filament again, or no print is running unpaused
- **THEN** it reports the trip as ignored and sends no pause, reload, runout message, or exhausted status
- **AND** otherwise it handles the runout as for a Box or external-spool print

#### Scenario: Resume follows vendor recovery unless the operator overrides the sensor
- **WHEN** a paused print is resumed
- **THEN** an active Box print resumes through the vendor Box resume command
- **AND** before that command, the hotend is reheated in the waste chute to the temperature saved at pause, so the vendor's pre-heat cut cannot fail with `Extrude below minimum temp`
- **AND** an external-spool print with automatic external pause disabled resumes without a filament-present gate
- **AND** an external-spool print with automatic external pause enabled resumes only through a path that refuses to continue while the toolhead sensor reports no filament

#### Scenario: Absent runtime preference disables retention
- **WHEN** `vo_keep_loaded_between_prints` is absent from Klipper saved variables or does not equal `1`
- **THEN** normal Valve Oil print completion clears retained-filament state and delegates cutting and unloading to the existing QIDI Box sequence
- **AND** runout sensors are disabled before the intentional end-of-print unload so it cannot pause the remaining shutdown routine
- **AND** Valve Oil print start does not reuse retained filament

#### Scenario: Retention follows the synchronized physical slot
- **WHEN** `vo_keep_loaded_between_prints` equals `1`
- **AND** normal end-print retention runs with Box filament loaded
- **THEN** retained tool, slot, material, and vendor identity derive from the synchronized physical slot and current mapping
- **AND** unload clears retained state before vendor unload while preserving caller motion and extrusion modes

#### Scenario: Retention preference is operator-controlled
- **WHEN** the operator saves `1` or `0` to `vo_keep_loaded_between_prints`
- **THEN** subsequent Valve Oil starts and normal completions respectively enable or disable retention until the saved value changes
- **AND** installation initializes an absent preference to `1` and does not overwrite an existing value

#### Scenario: Start repairs only missing active mappings
- **WHEN** print start requires active Box mappings
- **THEN** missing or empty active mappings become identity mappings before filament preparation
- **AND** every existing non-empty mapping is preserved
- **AND** non-Box start remains available

#### Scenario: Normal completion restores predictable mappings
- **WHEN** slicer end G-code completes retention or unloading
- **THEN** cooldown begins before existing mappings are normalized to identity
- **AND** missing mappings are created only for active Box slots
- **AND** normalization completes before print-end cleanup

#### Scenario: Interrupted prints preserve operator recovery state
- **WHEN** cancellation, error, power loss, or another interruption bypasses normal slicer end G-code
- **THEN** current tool mappings are not normalized
- **AND** manual mapping reset is permitted only while the printer is idle

#### Scenario: A start tool on no connected USB Box prints from the external spool
- **WHEN** a print starts with the USB Box stack loaded and the Box enabled
- **AND** the start tool's slot is on no connected USB Box, such as T4 with one Box or a tool mapped to the external spool
- **THEN** print start turns the Box off, records that print start turned it off, and prepares the external spool without `BOX_PRINT_START`
- **AND** the start tool change and the rest of the print take their external-spool paths
- **AND** a tool mapped to a connected Box slot, or any tool on a printer without the USB Box stack, keeps the Box start

#### Scenario: Use QIDI Box on with no Box attached prints from the external spool
- **WHEN** a print starts with the Box enabled and no Box attached, by the Box-availability definition
- **THEN** print start turns the Box off, says that no Box is attached, and prepares the external spool without `BOX_PRINT_START`
- **AND** the Box stays off after the print, and any record that print start turned it off for a tool is cleared, so neither the print end nor a later print start turns it back on
- **AND** the start tool change and the rest of the print take their external-spool paths

#### Scenario: The Box returns after an external-spool tool print
- **WHEN** print start turned the Box off for a tool on no connected Box
- **THEN** normal slicer end G-code turns the Box back on
- **AND** a later print start whose tool is on a connected Box slot turns it back on when an interruption skipped the end
- **AND** any client that sets whether to use the Box in the meantime keeps its choice

### Requirement: Operator-configurable QIDI Box feed motion
Valve Oil's configuration SHALL let operators set the QIDI Box hub push and park speeds, the load fast distance, fast and approach speeds, and acceleration, and the unload speeds and acceleration, in Klipper saved variables. Where QIDI's Box code loads and unloads in stages, as on the Max 4, the fast, approach, and unload settings SHALL also be settable per slot. It SHALL keep vendor motion when settings are absent, invalid, or unsupported. Hot phases and flow control SHALL remain vendor-owned.

#### Scenario: Absent settings keep vendor motion
- **WHEN** no feed-motion settings are saved
- **THEN** Box loads and unloads move exactly as the vendor firmware does

#### Scenario: A load pushes fast, then approaches the toolhead switch
- **WHEN** a valid feed-motion profile is saved
- **AND** a Box load runs, including a tool change during a print
- **THEN** the Box pushes the filament at the configured fast stage speeds for the effective fast distance, then at the configured approach speed until the toolhead filament switch trips
- **AND** the load can reach at least as far as the vendor load before giving up
- **AND** cutting, synced extruder motion, purge, wipe, retries, error reporting, RFID, feed assist, and status are unchanged

#### Scenario: An unload uses the configured speeds
- **WHEN** a valid feed-motion profile is saved
- **AND** a Box unload runs
- **THEN** the Box-only retract to the hub sensor uses the configured unload speeds and acceleration and the vendor distances

#### Scenario: The extruder retract before the Box unload is configurable
- **WHEN** an extruder retract length is saved
- **THEN** every slot's unload retracts the extruder by that length in its second extruder retract, at the vendor speed
- **AND** the first extruder retract is unchanged
- **AND** the length cannot be overridden per slot

#### Scenario: Slot overrides take precedence
- **WHEN** a setting is saved for one slot
- **THEN** that slot's loads or unloads use it in place of the global setting or vendor value
- **AND** other slots are unaffected
- **AND** clearing the override returns the slot to the global setting

#### Scenario: An invalid profile falls back as a whole
- **WHEN** a slot's saved settings and overrides, combined with vendor values for anything unset, include an out-of-range value or form a profile the vendor planner cannot run
- **THEN** that slot's whole load or unload profile uses vendor motion
- **AND** the operator is told which check failed

#### Scenario: The fast distance applies as set
- **WHEN** a fast distance within its bounds is saved
- **THEN** the next load's fast push covers that distance, including when it is longer than the vendor's

#### Scenario: Hub push and park speeds are configurable
- **WHEN** a hub push speed or park speed is saved
- **THEN** every slot's load pushes filament from the spool to the Box hub at that hub push speed, and every slot's unload moves it from the hub back to its parked position at that park speed
- **AND** neither can be overridden per slot

#### Scenario: Plus 5 single-move loads and unloads use the configured values
- **WHEN** QIDI's Plus 5 Box code (`01.01.02.01`) loads or unloads
- **THEN** its fast push to the toolhead sensor uses the configured fast distance, speed, and acceleration, its approach after that uses the configured approach speed, and its pull back to the hub uses the configured unload speed and acceleration, with QIDI's values for anything unset
- **AND** no setting can be overridden per slot, and a setting the Plus 5's Box code does not use is refused

#### Scenario: Unexpected vendor calls keep vendor motion
- **WHEN** QIDI's staged Box code lacks the load and unload methods, or a call's arguments don't match the traced shape or plausible values
- **THEN** feed-motion settings are not applied and vendor motion is unchanged

#### Scenario: Unrecognized Box code keeps vendor motion
- **WHEN** QIDI's `box_stepper.so` is not a build the integration lists
- **THEN** the integration wraps nothing, including the extruder retract length, and reports itself inactive with the build's hash

### Requirement: Published QIDI Box feed motion
The feed-motion integration SHALL publish its effective per-slot motion as Klipper printer-object status.

#### Scenario: Effective motion is published
- **WHEN** a client queries the feed-motion printer object
- **THEN** it reports whether the integration is active, the global settings, their bounds, and for each slot its overrides, the load and unload profile its next operation would use, and why a profile falls back to vendor motion

### Requirement: QIDI Box eject without an unneeded toolhead park
Valve Oil's configuration SHALL keep the toolhead still during a QIDI Box eject that the vendor runs as its eject step alone, and SHALL leave the rest of that eject and every other vendor Box flow unchanged.

#### Scenario: A Box-only eject leaves the toolhead alone
- **WHEN** the vendor runs an eject as its eject step alone, such as with the Box hub clear
- **THEN** the toolhead neither homes nor parks
- **AND** the slot retract, hotend-off, extruder-disable, and flow completion are unchanged

#### Scenario: An eject that unloads first keeps the vendor park
- **WHEN** the vendor heats or unloads before ejecting
- **THEN** the eject parks over the waste chute as the vendor eject does

#### Scenario: Other flows and unrecognized controllers are unchanged
- **WHEN** a Box load, unload, or other vendor flow runs, or QIDI's Box controller lacks the traced flow structure
- **THEN** its G-code runs unchanged

### Requirement: Unknown QIDI Box filament IDs do not shut Klipper down
Valve Oil's configuration SHALL let a QIDI Box load, unload, or swap proceed when a saved filament ID is missing from the filament library, using QIDI PLA Basic (`QFA00`) temperatures for that ID as the vendor does for saved IDs that are not strings, and SHALL refuse an external-spool filament update whose filament and vendor the library does not know, as the vendor does for a Box slot.

#### Scenario: A saved filament ID the database doesn't know
- **WHEN** a Box operation compares the temperatures of a saved filament ID that is missing from the filament library, such as `filament_slot16 = 'None'`
- **THEN** the operation proceeds with QIDI PLA Basic temperatures for that ID instead of shutting Klipper down
- **AND** the console names the ID and says to set the slot's filament

#### Scenario: Known filament IDs are unchanged
- **WHEN** both compared filament IDs are in the filament library
- **THEN** the vendor temperature comparison runs unchanged

#### Scenario: An unknown external-spool filament is refused
- **WHEN** the external spool's filament is set to a filament and vendor missing from the filament library
- **THEN** neither its filament nor its color is saved
- **AND** the console says the external spool filament was not changed and names the filament

#### Scenario: Known external-spool filaments and Box slots are unchanged
- **WHEN** the external spool's filament is set to a known filament, or a Box slot's filament is set
- **THEN** the vendor update runs unchanged

#### Scenario: Unrecognized controllers are unchanged
- **WHEN** QIDI's Box controller lacks the traced filament database or external spool adapter
- **THEN** the corresponding vendor behavior is unchanged

### Requirement: QIDI Box unload of hub filament with no recorded slot
Valve Oil's configuration SHALL record which QIDI Box slot's own motion brought filament to the Box hub sensor, so that record survives a Box disconnect or Klipper restart. When the vendor Box unload would refuse because filament is at the hub while `last_load_slot` is `slot16` or missing, it SHALL log the Box state to `klippy.log` and SHALL name the hub's slot only from that record or from the only slot holding filament, never by guessing among several.

#### Scenario: A slot motion brings filament to the hub
- **WHEN** a slot's own motion starts with the hub sensor clear and ends with filament at it, such as the automatic slot load on insertion or a load
- **THEN** that slot is saved as `vo_box_hub_slot`
- **AND** a slot motion that ends with the hub clear clears it

#### Scenario: The recorded slot still has filament
- **WHEN** the vendor Box unload would refuse with `无法识别到已进料耗材`, and the recorded slot's inlet sensor detects filament
- **THEN** that slot is saved as `last_load_slot` before the vendor unload runs, so the vendor unload retracts it and the flow continues
- **AND** the console names the slot

#### Scenario: Only one slot holds filament
- **WHEN** the vendor Box unload would refuse, nothing usable is recorded, and every slot inlet sensor reports, with exactly one detecting filament
- **THEN** that slot is saved as `last_load_slot` and the vendor unload retracts it

#### Scenario: The slot cannot be told
- **WHEN** the vendor Box unload would refuse and neither rule above names a slot
- **THEN** the vendor refusal and flow pause are unchanged
- **AND** the console explains how to save the slot as `last_load_slot` and continue with `FLOW_RETRY`, and lists the slots with filament
- **AND** when no print is running or paused, the hotend target is set to 0

#### Scenario: Other unloads and unrecognized controllers are unchanged
- **WHEN** the hub is clear, `last_load_slot` names a Box slot, the Box adapter is not the USB adapter, or QIDI's Box controller lacks the traced flow structure
- **THEN** the vendor unload runs unchanged

### Requirement: Manual QIDI Box slot jog
Valve Oil's configuration SHALL provide a console command that moves one USB QIDI Box slot's filament a requested distance toward the toolhead or back toward the spool regardless of the slot, hub, and toolhead sensors and of saved Box state, and SHALL refuse it while a print is printing or a vendor Box task is moving. It SHALL run while a print is paused and while a vendor Box task is paused at a failed step.

#### Scenario: An idle jog
- **WHEN** the printer is idle and the command names a configured slot, a distance, and optionally a speed
- **THEN** that slot's motor moves the distance, positive toward the toolhead, with the extruder still
- **AND** the motor is handed back to the vendor Box code afterwards, disabled again if it was disabled
- **AND** saved vendor Box state is unchanged and no runout pause runs

#### Scenario: A jog while the printer or Box is busy
- **WHEN** a print is printing, or a vendor Box task is running and not paused
- **THEN** the command refuses without moving the slot

#### Scenario: A jog while a print or a failed Box step is paused
- **WHEN** a print is paused, or a vendor Box task is paused at a failed step, such as an unload that stopped with filament caught
- **THEN** the slot moves as for an idle jog and the motor is handed back afterwards, so `RESUME` or `FLOW_RETRY` carries on from the sensors

#### Scenario: A jog of the slot auto-feed is set up on
- **WHEN** a slot move of this command, an RFID spool turn, or a stranded-filament pull-back moves the slot the vendor's auto-feed is set up on
- **THEN** auto-feed on that slot's Box is stopped and the slot's step clock reset before the move, so no feed steps the slot during it
- **AND** when the vendor had auto-feed armed on that slot, it is armed again afterwards with the vendor's last arguments for it, except after a stranded-filament pull-back, and saved vendor Box state is unchanged
- **AND** a move of another slot leaves auto-feed as it is

#### Scenario: A jog changes the hub sensor
- **WHEN** a jog starts with the hub sensor clear and ends with filament at it, or ends with it clear
- **THEN** the hub record updates as it does for the slot's own vendor motion

#### Scenario: The vendor takes the motor during a jog
- **WHEN** the vendor Box code takes the slot motor before the jog ends
- **THEN** the motor is left with the vendor code
- **AND** the console reports an error that says to run `FIRMWARE_RESTART` before using the Box

### Requirement: Filament cut with the nozzle cold
Valve Oil's configuration SHALL provide a console command that cuts the filament at the toolhead with Valve Oil's cutter sequence at any nozzle temperature, without changing the heater, and SHALL refuse it while a print is running or paused or a vendor Box task is running or paused. While the cut runs, Klipper's cold-extrusion check SHALL let extruder retracts through and SHALL still refuse extrusion below `min_extrude_temp`; outside the cut the check SHALL be unchanged.

#### Scenario: A cut with the nozzle cold
- **WHEN** the printer is idle and the nozzle is below `min_extrude_temp`
- **THEN** X and Y are homed first if either is not, then the cutter sequence runs, including its 4 mm extruder retract
- **AND** the acceleration and G-code state are restored afterwards, also when the cut ends with an error
- **AND** after the cut, extruder moves below `min_extrude_temp` are refused again

#### Scenario: Extrusion during a cold cut
- **WHEN** an extruder move that extrudes is queued during the cut with the nozzle below `min_extrude_temp`
- **THEN** it is refused as Klipper refuses cold extrusion

#### Scenario: A cut while the printer or Box is busy
- **WHEN** a print is running or paused, or a vendor Box task is running or paused at a failed step
- **THEN** the command refuses without moving, and the console says why

### Requirement: Cuts never stop at the cutter
Valve Oil's cut and the stock-named cutter macro SHALL let their post-cut retract through the cold-extrusion check as the cold-cut command does, wherever they run, and SHALL move the toolhead off the cutter when a cut ends with an error.

#### Scenario: Any cut with the nozzle cold
- **WHEN** Valve Oil's cut or the stock-named cutter macro runs, by hand, while a print is paused, in a filament change, or in a vendor Box flow, with the nozzle below `min_extrude_temp`
- **THEN** its post-cut retract passes the cold-extrusion check as during the cold-cut command, and extrusion below `min_extrude_temp` is still refused

#### Scenario: A cut that ends with an error
- **WHEN** a cut ends with an error after the toolhead reached the cutter, and Klipper is not shut down
- **THEN** the toolhead still moves off the cutter to the cut's normal exit position before the error is reported

### Requirement: QIDI Box unload and eject with the nozzle cold
Valve Oil's configuration SHALL run `UNLOAD_FILAMENT_CONTROL` and `EJECT_FILAMENT_CONTROL` of a Box slot or the external spool without heating the hotend while no print is running or paused, with `COLD=1` or no `COLD`, when the vendor flow has only heat, cut, unload, and eject steps of the Box or the external spool; `COLD=0` SHALL leave them unchanged. Cold extruder retracts SHALL pass as during a cold cut, and extrusion below `min_extrude_temp` SHALL still be refused.

#### Scenario: A cold unload or eject
- **WHEN** a Box slot's unload or eject runs with `COLD=1` or no `COLD`, no print is running or paused, and the nozzle is below `min_extrude_temp`
- **THEN** the vendor flow cuts, retracts, and unloads or ejects without any `M109`, and finishes at the chute with the hotend off and without the vendor's post-heat dwell and wipe
- **AND** when the flow cuts, the heat step's move to the chute is skipped, so the toolhead goes from the bed drop and any X/Y home straight to the cutter
- **AND** afterwards extruder moves below `min_extrude_temp` are refused again

#### Scenario: QIDI's touchscreen unload
- **WHEN** QIDI's touchscreen unloads (`M603`) on any printer, with no print running or paused
- **THEN** it runs `UNLOAD_FILAMENT_CONTROL` of the external spool's slot 16, as Valve Oil UI and the VO screen do, which unloads the external spool or the loaded Box slot cold, drops the bed first, homes only X and Y, and ends at the chute
- **AND** QIDI's touchscreen gets the states and messages QIDI's `M603` sends, in QIDI's order, and none of the 250 °C heating, Z home, or wipe moves of QIDI's own `M603`

#### Scenario: A cold external spool unload
- **WHEN** the external spool's unload runs with `COLD=1` or no `COLD`, and no print is running or paused
- **THEN** the vendor flow cuts, retracts, and wipes without any `M109`, and finishes at the chute with the hotend off
- **AND** the heat step's move to the chute is skipped, so the toolhead goes from the bed drop and any X/Y home straight to the cutter

#### Scenario: Retrying a cold flow
- **WHEN** a cold flow pauses at a failed step and `FLOW_RETRY` runs
- **THEN** the step reruns cold, without heating

#### Scenario: A flow with other steps
- **WHEN** the vendor chooses a flow with steps other than heat, cut, unload, and eject, such as one that loads
- **THEN** the flow runs and heats as the vendor's does, and with `COLD=1` the console says why it heats

#### Scenario: A heated unload or eject
- **WHEN** an unload or eject runs with `COLD=0`, during a print, or without `vo_cold_cut`, and gives no `COLD=1`
- **THEN** the vendor flow runs and heats as the vendor's does, moving to the chute before it heats

#### Scenario: Cold during a print
- **WHEN** `COLD=1` is given while a print is running or paused
- **THEN** the command refuses without moving, and the console says why

### Requirement: QIDI Box chute wipes cool the nozzle
Valve Oil's configuration SHALL run the part fan at full speed from the first of QIDI's Box chute wipes, `DROP_TRASH` and `WIPE_NOZZLE_DROP`, in a Box flow or tool change until that flow or tool change ends, and SHALL then put the part fan back to its speed from before the flow or tool change started, whatever QIDI's own scripts set it to before the first wipe.

#### Scenario: Wipes after a load or unload
- **WHEN** QIDI's Box code wipes the nozzle at the chute after a load's purge, including the external spool's, or at the end of an unload that heated
- **THEN** the part fan runs at full speed from the first wipe through the dwells, chute moves, and later wipes until the flow ends
- **AND** afterwards it returns to the speed it had before the flow started, off outside a print unless the operator had it on

#### Scenario: Cooling the nozzle after a flow between prints
- **WHEN** such a flow ends while no print is running or paused, with the nozzle heater off and the nozzle at 170 °C or hotter
- **THEN** the part fan stays at full speed until the nozzle is below 170 °C and then returns to its speed from before the flow, without holding up later commands, prints, or Box flows
- **AND** heating the nozzle or starting a print returns it at once, and a part fan speed set by anything else is kept

#### Scenario: A tool change during a print
- **WHEN** a print's tool change runs a chute wipe, as QIDI's purge of a slot that ran out does
- **THEN** the part fan runs at full speed from the wipe until the tool change ends and then returns to the print's speed from before the tool change

#### Scenario: Purge and wipe reported apart
- **WHEN** QIDI's Box wipe step runs
- **THEN** Valve Oil's status reports whether a chute wipe has started in the running flow, so Valve Oil UI and Fluidd show the purge before the wipe and the wipe after

#### Scenario: A wipe on its own
- **WHEN** a chute wipe runs outside a Box flow or tool change
- **THEN** the part fan runs at full speed during the wipe and returns to its speed from before the wipe when it ends

### Requirement: QIDI Box flows never home Z
Valve Oil's configuration SHALL let a `G28` that a vendor Box or external-spool flow runs home only X and Y, lazily when the vendor asked lazily, and SHALL leave `G28` outside those flows unchanged. Before a vendor flow with a cut or unload step starts with no print running or paused, and before anything else moves, it SHALL move a homed Z below 10 mm to 10 mm, or to the end of Z's travel if that's sooner, and SHALL drop the bed 10 mm with Z not homed and leave Z not homed.

#### Scenario: A flow after a print with the motors off
- **WHEN** a vendor flow's bare `G28 O` runs with no axis homed, as after print end turns the motors off with a part on the bed
- **THEN** X and Y home, Z doesn't, and the bed stays where the unload's drop left it

#### Scenario: An unload with Z not homed
- **WHEN** an unload, eject, or load that cuts first starts between prints with Z not homed, as after a failed print start
- **THEN** the bed drops 10 mm from wherever it is before the toolhead moves, and the drop leaves Z not homed

#### Scenario: An unload with the nozzle low and Z homed
- **WHEN** an unload, eject, or load that cuts first starts between prints with Z homed below 10 mm
- **THEN** the bed drops to Z 10 mm before the toolhead moves, and a Z at or above 10 mm stays where it is

#### Scenario: A flow that doesn't cut or unload, or one during a print
- **WHEN** a vendor flow without a cut or unload step runs, or a flow runs while a print is running or paused
- **THEN** the bed doesn't drop for it

### Requirement: QIDI Box flow stop
Valve Oil's configuration SHALL let a vendor Box flow stop, from `FLOW_STOP` or the vendor's flow-stop endpoint, end the flow and return without blocking later G-code, SHALL turn the hotend off after stopping a flow only when no print is running or paused, and SHALL leave `FLOW_RETRY` unchanged. A vendor Box flow step that raises an error instead of failing SHALL leave the flow paused on that step, as a failed step does, so `FLOW_RETRY` and `FLOW_STOP` apply.

#### Scenario: Stopping a paused flow while idle
- **WHEN** `FLOW_STOP` runs while a vendor Box flow is paused at a failed step and no print is running or paused
- **THEN** the flow ends, the command returns, and later commands run
- **AND** the hotend target is set to 0 and the console says the flow stopped and the heater is off

#### Scenario: Stopping a flow during a print
- **WHEN** a vendor Box flow is stopped while a print is running or paused
- **THEN** the flow ends and the command returns
- **AND** the hotend target is unchanged and the console says the nozzle stays hot for the print

#### Scenario: Stopping with no flow
- **WHEN** `FLOW_STOP` runs with no vendor Box flow running or paused
- **THEN** nothing changes and the console says there is nothing to stop

#### Scenario: Stopping from the vendor endpoint
- **WHEN** the vendor flow-stop endpoint stops a flow
- **THEN** its G-code waits for any running G-code command as the vendor stop does, and the heater rule above applies

#### Scenario: A step raises an error
- **WHEN** a vendor Box flow step raises an error, such as `Communication timeout during homing` from a Box motor move
- **THEN** the flow is paused on that step with the hotend target unchanged, the console says `Step <step> failed. Pausing flow.`, and the error still reaches the command that ran the flow
- **AND** `FLOW_RETRY` reruns the step and `FLOW_STOP` ends the flow as for any paused flow

### Requirement: QIDI Box filament stranded between the hub and the toolhead
When the USB Box hub sensor detects filament, the toolhead filament sensor does not, and no print is running or paused, Valve Oil configuration SHALL make `UNLOAD_FILAMENT_CONTROL` and `EJECT_FILAMENT_CONTROL` of the hub's slot pull that slot's filament back until the hub sensor clears, without heating the hotend and after stopping a paused vendor Box flow. Whenever neither the vendor command nor this recovery would move filament, the console SHALL say why.

#### Scenario: Naming the hub's slot
- **WHEN** an unload or eject runs in that state
- **THEN** the hub's slot is the recorded hub slot or `last_load_slot`, or else the only slot holding filament, each only while that slot's inlet detects filament, never a guess among several

#### Scenario: Unload of the stranded slot
- **WHEN** the operator unloads the hub's slot in that state
- **THEN** the slot retracts until the hub sensor clears, then far enough to park the filament in the Box, as the vendor's slot unload does
- **AND** `last_load_slot` becomes `slot16` if it named that slot, the slot's vendor state becomes loaded-in-Box, the hub record clears, and the console says the slot was unloaded

#### Scenario: Eject of the stranded slot
- **WHEN** the operator ejects the hub's slot in that state
- **THEN** the slot retracts until the hub sensor clears, then the vendor eject runs as its eject step alone

#### Scenario: The slot cannot be told, or another slot is requested
- **WHEN** the rules name no slot, name two different slots, or name a slot other than the requested one
- **THEN** nothing moves and the console gives the reason, the slots with filament or the slot to unload first, and how to proceed
- **AND** a paused vendor Box flow is stopped as `FLOW_STOP` would

#### Scenario: The hub filament is not the slot's
- **WHEN** the slot's inlet sensor clears before the hub sensor does, or the hub sensor still detects filament after 1500 mm
- **THEN** the retraction stops, saved slot state is unchanged, and the console reports an error that says to remove the filament by hand

#### Scenario: Unload with nothing past the hub
- **WHEN** a slot is unloaded with the hub and toolhead sensors both clear
- **THEN** nothing moves, instead of the vendor flow that runs no steps and parks the toolhead, and the console says the filament is already in the Box
- **AND** with no print running or paused, a paused vendor Box flow is stopped as `FLOW_STOP` would

#### Scenario: Prints, loaded toolheads, and unrecognized controllers are unchanged
- **WHEN** a print is running or paused, the toolhead sensor detects filament, a vendor Box flow is running, the Box adapter is not the USB adapter, or QIDI's Box controller lacks the traced flow structure
- **THEN** the vendor command runs unchanged, except that an unload with nothing past the hub does not run, as above, and an unload of stranded filament during a print does not run and the console says to resume or cancel the print first

### Requirement: External spool unload with a QIDI Box attached
With a USB Box attached, when the toolhead filament sensor detects filament, the Box hub sensor does not, no print is running or paused, and no vendor Box flow is running, Valve Oil's configuration SHALL make `UNLOAD_FILAMENT_CONTROL SLOT=16` unload the external spool through the vendor's external-spool unload, even when `last_load_slot` names a Box slot. Fluidd's and Valve Oil UI's Box cards SHALL offer the external spool's Unload in exactly that state.

#### Scenario: The vendor still records a Box slot as loaded
- **WHEN** the external spool is unloaded in that state and `last_load_slot` names a Box slot
- **THEN** `last_load_slot` becomes `slot16` before the vendor's unload decision, the console says the filament is the external spool's, and the vendor's external-spool unload heats, cuts, and pulls the filament back

#### Scenario: Other states are unchanged
- **WHEN** the hub sensor detects filament or reports nothing, the toolhead sensor detects nothing, a print is running or paused, a vendor flow is running, or the Box adapter is not the USB adapter
- **THEN** `last_load_slot` is unchanged and the vendor command runs as before, except for the loaded Box slot's unload below
- **AND** the Box cards offer no external spool Unload while a Box is attached

### Requirement: Unload of the Box slot at the toolhead
With a USB Box attached, when the toolhead and Box hub sensors both detect filament, `last_load_slot` names a Box slot, and no vendor Box flow is running, Valve Oil's configuration SHALL make `UNLOAD_FILAMENT_CONTROL` of any other slot, the external spool's slot 16 included, unload the `last_load_slot` slot instead and say so on the console. `EJECT_FILAMENT_CONTROL SLOT=16` SHALL be refused. Neither SHALL shut Klipper down.

#### Scenario: Unloading the external spool's or another slot while a Box slot is loaded
- **WHEN** `UNLOAD_FILAMENT_CONTROL SLOT=16`, as from QIDI's touchscreen, or of another Box slot runs in that state
- **THEN** the loaded Box slot is unloaded as its own unload would be, cold between prints, and the console names that slot
- **AND** no other slot's motor turns

#### Scenario: The loaded slot is on no connected Box
- **WHEN** `last_load_slot` names a slot no connected Box has
- **THEN** nothing moves and the console says to unload the filament by hand

#### Scenario: Ejecting the external spool
- **WHEN** `EJECT_FILAMENT_CONTROL SLOT=16` runs
- **THEN** nothing moves, heats, or cuts, and the console says the external spool isn't in a Box slot and to unload it instead

### Requirement: External spool load with a QIDI Box attached
With a USB Box attached, `LOAD_FILAMENT_CONTROL SLOT=16` into an empty toolhead SHALL run the vendor's external-spool load. When `last_load_slot` names a Box slot while the toolhead and hub sensors read clear, outside a print and a running vendor flow, Valve Oil's configuration SHALL first save it as `slot16`. VO UI, the VO screen, and Fluidd SHALL offer the external spool's Load in that sensor state while no print is running or paused, with Use QIDI Box on or off.

#### Scenario: The vendor still records a Box slot as loaded
- **WHEN** the external spool loads in that state and `last_load_slot` names a Box slot
- **THEN** `last_load_slot` becomes `slot16` before the vendor's load runs, no Box slot moves, and the load heats, waits for filament at the toolhead, and purges it at the chute

#### Scenario: Waiting for the filament
- **WHEN** the vendor's external-spool load is paused waiting for filament at the toolhead
- **THEN** VO UI, the VO screen, and Fluidd show that it is waiting with a Stop button instead of a failed step, and the load carries on once the toolhead sensor detects filament

#### Scenario: Other states
- **WHEN** the toolhead sensor detects filament, the hub sensor detects filament or reports nothing, or a print is running or paused
- **THEN** the Box cards offer no external spool Load

With a USB Box attached and Use QIDI Box on, when print start finds filament at the toolhead filament sensor while the Box hub sensor reads clear, Valve Oil's configuration SHALL treat that filament as the external spool's. It SHALL do so before any Box motion, whatever the start tool's mapping. A print that uses one filament SHALL print it from the external spool, and a print that uses several SHALL pause and ask.

#### Scenario: One filament prints from the external spool
- **WHEN** a print that uses one filament starts in that state
- **THEN** print start turns the Box off for this print, prepares the external spool without loading a Box slot, and the console says the toolhead holds the external spool's filament and the print uses it
- **AND** normal slicer end G-code turns the Box back on, as after a start tool on no connected Box

#### Scenario: Several filaments pause for the operator
- **WHEN** a print that uses several filaments, or a print whose start G-code doesn't say how many it uses, starts in that state
- **THEN** print start pauses the print before any Box motion, and the console says the toolhead holds the external spool's filament and asks to print every filament from it or cancel
- **AND** VO UI and the VO screen show that question with Print from the external spool and Cancel print

#### Scenario: The operator answers
- **WHEN** the operator picks Print from the external spool, or resumes the paused start from any client
- **THEN** print start turns the Box off for this print and continues from the external spool, and every later filament change keeps to it
- **AND** when the operator picks Cancel print, the print is cancelled with no Box motion

#### Scenario: Filament through the hub or an empty toolhead
- **WHEN** the hub sensor detects filament or reports nothing, the toolhead sensor detects nothing, Use QIDI Box is off, no Box is attached, or the Box adapter is not the USB adapter
- **THEN** print start prepares filament as it did before

### Requirement: QIDI Box slots load only with Use QIDI Box on
Valve Oil's configuration SHALL refuse `LOAD_FILAMENT_CONTROL` of a Box slot, from any client, while Use QIDI Box is off, moving and heating nothing and saying in the console that Use QIDI Box is off and how to turn it on. The external spool's load, and every unload and eject, SHALL run as before.

#### Scenario: A Box slot's load with Use QIDI Box off
- **WHEN** `LOAD_FILAMENT_CONTROL SLOT=<n>` names a Box slot while saved `enable_box` is not 1
- **THEN** the command fails with that message, no vendor Box flow starts, nothing moves, and no heater target changes

#### Scenario: A slot loaded before Use QIDI Box was turned off
- **WHEN** a Box slot's filament is at the toolhead and Use QIDI Box is off
- **THEN** its unload and eject run as they do with Use QIDI Box on

#### Scenario: Use QIDI Box on
- **WHEN** a Box slot's load runs with saved `enable_box` 1
- **THEN** the vendor load runs unchanged

### Requirement: QIDI Box tool change only during a print
Valve Oil's configuration SHALL run the vendor tool change, `T_MANAGER` as called by `T0`–`T15`, only while a print is running or paused, and otherwise SHALL move nothing and say how to load a slot instead. During a print, it SHALL refuse the operator's tool change to a tool on no connected Box, and a vendor tool-change step that raises an error instead of failing SHALL pause the tool-change flow on that step and pause the print, as a failed step does, unless Klipper has shut down.

#### Scenario: Tool change outside a print
- **WHEN** `T<n>` or `T_MANAGER T=<n>` runs with no print running or paused
- **THEN** no vendor Box flow starts, no heater target changes, and the console names the tool and says to use the QIDI Box card's Load or `LOAD_FILAMENT_CONTROL SLOT=<n>`

#### Scenario: Tool change during a print
- **WHEN** `T<n>` runs while a print is running or paused, and its slot is on a connected Box or the print file sent it
- **THEN** the vendor tool change runs unchanged

#### Scenario: The operator's tool change to a slot on no Box
- **WHEN** the operator sends `T<n>` or `T_MANAGER T=<n>` while a print is running or paused, with Use QIDI Box on, and the tool's slot is on no connected USB Box, such as `T4` with one Box
- **THEN** it's refused with an error that names the tool and its slot, before QIDI's code saves the tool, so the saved tool stays as it was and the print resumes on its own tool instead of Klipper shutting down

#### Scenario: The operator's TOOL_CHANGE_START during a print
- **WHEN** the operator sends QIDI's `TOOL_CHANGE_START` while a print is running or paused
- **THEN** it's refused with `TOOL_CHANGE_START can't run while a print is running or paused. Cancel the print first.`, and the print goes on with all its moves

#### Scenario: A tool change left without its end
- **WHEN** QIDI's `TOOL_CHANGE_START` for two tools on one Box slot got no `TOOL_CHANGE_END`, sent between prints or left by a print that ended or was cancelled inside the change
- **THEN** the next print's start, or the cancel, sends QIDI's `TOOL_CHANGE_END`, so the next print's moves and levelling run where its G-code puts them

#### Scenario: A tool-change step raises during a print
- **WHEN** a step of the vendor tool change raises an error during a print, such as `Communication timeout during homing` from a Box motor move, and Klipper has not shut down
- **THEN** the print pauses instead of ending, the tool-change flow is paused on that step, and the console names the tool, the step, and the error
- **AND** `RESUME` runs the vendor's resume, which finishes the tool change before printing continues

#### Scenario: The vendor tool change fails after a slot runs out
- **WHEN** the vendor tool change raises its `'loaded_stepper'` `AttributeError` after the loaded slot ran out, with `last_load_slot` naming a Box slot
- **THEN** the print pauses as above, every tool on the slot that ran out moves to the slot its backup order or `vo_box_runout` picks, and the console names the slot that ran out and says `RESUME` loads the new tool's slot
- **AND** it names the slot the tools moved to, or with none picked says to put filament in the slot that ran out before the print needs it again

### Requirement: QIDI Box unload with filament caught at the toolhead
Valve Oil's configuration SHALL let the extruder pull at most 20 mm past a vendor unload's pull-back, its first two extruder pulls, while the toolhead sensor detects filament. When the vendor asks for another pull with the sensor still detecting filament, the unload SHALL stop before the Box pulls, with an error that names the slot, says how far the extruder pulled, and says why it stopped.

#### Scenario: The sensor clears within two pulls
- **WHEN** the toolhead sensor clears during the pull-back or within 20 mm past it
- **THEN** the vendor unload carries on unchanged, and the Box pulls the filament back

#### Scenario: Filament caught at the toolhead outside a tool change
- **WHEN** the sensor still detects filament 20 mm past the pull-back, in an unload that is not a print's tool change
- **THEN** no further extruder pull or Box pull runs, a vendor Box flow is paused on its unload step, and the console reports the error and says that `FLOW_RETRY` retries the unload and `FLOW_STOP` ends it
- **AND** before the error, the slot is untied from the extruder and its motor switched off in Klipper with the vendor's own methods, as the vendor's unload does after its pull-back and on its own failure
- **AND** when the extruder moved for the pulls, the error says something at the toolhead or in the Box holds the filament and to free it
- **AND** once the filament is free, `FLOW_RETRY` unloads it

#### Scenario: Filament caught at the toolhead in a tool change
- **WHEN** the same happens during a print's tool change
- **THEN** the print pauses as for a tool-change step that raises, and the console says `RESUME` tries the tool change again

#### Scenario: Klipper did not move the extruder
- **WHEN** the unload stops this way and the toolhead's extruder position moved less than half of the pulls asked for
- **THEN** the error says Klipper didn't move the extruder for the pull-back, and names the cancelled part when the print is inside one, instead of saying something holds the filament

#### Scenario: Every unload from the toolhead is logged
- **WHEN** a vendor unload from the toolhead ends, however it ends
- **THEN** `klippy.log` records the toolhead and hub sensors before and after it, how far the extruder was asked to pull and how far it moved, how far Klipper moved the slot's motor during the pulls, the feeds the Boxes started since the last unload from the toolhead and during this one, the buffer switch's last state, and where the toolhead sensor cleared

#### Scenario: Box code with other pulls
- **WHEN** the vendor Box code pulls past the pull-back in steps other than 10 mm, or at another speed
- **THEN** the unload stops once those pulls reach 20 mm with the sensor still detecting filament, the same as with 10 mm pulls

### Requirement: QIDI Box slot step clock before an unload's pull-back
Valve Oil's configuration SHALL reset a Box slot motor's step clock, as a homing move does, after the vendor unload from the toolhead has stopped auto-feed and before it ties the slot to the extruder for the pull-back, with all moves finished and auto-feed stopped on the Box that drives that slot, wherever the vendor Box code has auto-feed and that unload path.

#### Scenario: Auto-feed left the slot's step clock off
- **WHEN** print start re-armed auto-feed while a feed was running, so the Box kept a step clock for the slot that is off from Klipper's
- **THEN** the next unload from the toolhead moves the slot motor with the extruder from its first pull-back step, and the toolhead sensor clears as it does after a fresh load

#### Scenario: Every unload from the toolhead
- **WHEN** a vendor unload from the toolhead ties a slot to the extruder
- **THEN** the reset happens once, before the first pull-back, and `klippy.log` says so, and the vendor's tie to the extruder and pull-backs then run unchanged

#### Scenario: A feed running or just ended when the unload starts
- **WHEN** the slot's Box is feeding it, is in the moments after a feed with the buffer still asking for one, or has auto-feed set up on the other Box's slot by the vendor code last
- **THEN** that Box is told the buffer wants no feed and its auto-feed is aborted twice, waiting after each abort for a stopped feed's step clock to be put back, so no feed steps the slot when it is tied to the extruder and its step clock is Klipper's
- **AND** the vendor's record of the buffer switch is left as the switch set it, so the vendor's next arm of auto-feed sends that state

### Requirement: QIDI Box auto-feed arms stop a running feed first
Valve Oil's configuration SHALL stop auto-feed on the Box that drives a slot, as for an unload's step clock reset, and let Klipper's queued moves run, before each vendor arm of auto-feed on that slot (`box_autofeed.auto_start`), then run the vendor's arm unchanged, calling whatever was installed on that method before it. Where Klipper cannot wait, such as outside Klipper's main thread, the vendor's arm SHALL run unchanged and `klippy.log` SHALL say so.

#### Scenario: Print start re-arms auto-feed during a feed
- **WHEN** the vendor arms auto-feed on a slot while its Box is feeding it, or in the moments after a feed
- **THEN** the feed is stopped and the slot's step clock put back first, the slot's step clock stays Klipper's, and auto-feed is armed on the slot with the buffer switch's state
- **AND** when Valve Oil's Box watcher had a feed running, `klippy.log` says the feed was stopped first

#### Scenario: Arm with slot moves still queued
- **WHEN** the vendor arms auto-feed on a slot while Klipper still has moves queued, as `TIGHTEN_FILAMENT` does after queuing its pulls
- **THEN** the Box is told the buffer wants no feed, the arm waits until those moves have run, so no feed queues behind them, and then auto-feed is stopped and armed as above
- **AND** a wait of 0.5 s or more is logged in `klippy.log` with how long it took and the slot

### Requirement: Every printer changes filament the same way up to and through the cut
Valve Oil's slicer filament change, every cut, by hand, in a filament change, or in a vendor Box flow, and every move to the waste chute SHALL run the same commands on every supported printer. Only the cutter's and the chute's positions SHALL differ by printer. Travel to the cutter and to the chute SHALL run at the printer's top speed, its configured `max_velocity`. The command order is `openspec/contracts/gcode-paths/filament-change.path.json`'s.

#### Scenario: Slicer filament change before the cut
- **WHEN** a print sliced with any of the project's slicer packs reaches a filament change
- **THEN** the nozzle rises 3 mm above the highest layer printed, or to the printer's maximum print height where that is lower, retracts the slicer's cut retraction length, or 2 mm with long retractions off, and turns the part fan off after the tool change, the same on every printer

#### Scenario: The cut goes diagonally to the cutter and presses once
- **WHEN** any cut runs, on any supported printer
- **THEN** the toolhead moves in one diagonal move at the printer's top speed to the printer's cutter approach point, presses the cutter once along X to the printer's cut position at 83 mm/s, pulls the filament back 4 mm at 30 mm/s, and backs out along X to the printer's exit position at 83 mm/s
- **AND** the extruder is never released, and no dwell or wait runs from the start of the cut to the press, at the cutter, or between the pull-back and the move back out
- **AND** from behind the bed the toolhead first leaves straight forward to the bed's rear edge, and from the cutter's side of the frame it first moves along X off it, both at the printer's top speed
- **AND** the approach point is clear of the cutter's lever, so the diagonal to it never passes the printer's guard X, and the press reaches the lever only along X

#### Scenario: Every move to the chute goes diagonally to its entrance
- **WHEN** QIDI's or Valve Oil's move to the waste chute runs from the bed, on any supported printer
- **THEN** the toolhead moves in one diagonal move at the printer's top speed and the package's chute travel acceleration to the printer's chute entrance, then pushes into the chute at 58 mm/s, and where the chute position is to the side of the entrance, as on the Max 4, slides along X to it at 58 mm/s
- **AND** from behind the bed outside the chute's window the toolhead first leaves straight forward at the printer's top speed, and inside the window it moves straight to the chute position at 58 mm/s

### Requirement: The Q2's Box feeds what the print takes
On the Q2 and Q2C, whose Box feeds faster when its buffer runs low only while QIDI's `BUFFER_MONITORING` is on, Valve Oil SHALL have it on whenever a print with Use QIDI Box on extrudes from a Box slot, and off while QIDI's Box loads. The loaded slot's motor SHALL follow the extruder whenever such a print extrudes. No other printer, and no print with Use QIDI Box off, SHALL send `BUFFER_MONITORING`.

#### Scenario: A Box filament change on a Q2
- **WHEN** a Q2 print with Use QIDI Box on changes to another Box slot, from any slicer G-code
- **THEN** buffer monitoring is off from QIDI's `TOOL_CHANGE_START` while the tool change cuts, unloads, and loads
- **AND** before QIDI's `TOOL_CHANGE_END`, QIDI's `INIT_SYNC_BUFFER_STATE` resets the buffer with the new slot following the extruder and monitoring is on, as QIDI's change G-code does, so `TOOL_CHANGE_END` leaves the slot following the extruder
- **AND** change G-code that already did both, as QIDI's does, gets neither again

#### Scenario: Print start on a Q2
- **WHEN** a Q2 print starts with Use QIDI Box on, from QIDI's Box load or from filament kept loaded since the last print, including after a Klipper restart, which starts with buffer monitoring off
- **THEN** buffer monitoring is off for QIDI's Box load and on before the prime line draws

#### Scenario: A pause on a Q2
- **WHEN** a Q2 print with Use QIDI Box on pauses and resumes
- **THEN** QIDI's pause turns buffer monitoring off and QIDI's resume turns it on again, as on stock

### Requirement: Valve Oil writes box.cfg for USB Boxes
Valve Oil SHALL stop the touchscreen app from writing `box.cfg` or `MCU_ID.cfg` or restarting Klipper for the Boxes, and SHALL write `box.cfg` itself in the layout the printer's own touchscreen app writes for the USB Boxes connected and `MCU_ID.cfg` in the app's form for the mainboard connected.

#### Scenario: The touchscreen app starts or sees a Box
- **WHEN** the patched app starts, or a USB Box connects or disconnects
- **THEN** the app writes no `box.cfg` or `MCU_ID.cfg`, saves no `box_count`, and restarts no Klipper for the Boxes
- **AND** it still shows the Boxes' firmware versions and notices

#### Scenario: Mainboard name changes
- **WHEN** the mainboard's `/dev/serial/by-id` name differs from `MCU_ID.cfg`, as after a mainboard flash
- **THEN** Valve Oil rewrites `MCU_ID.cfg` in the app's form and removes `SAVE_CONFIG`'s `printer-*.cfg` backups, as the app does, and leaves Klipper running; Klipper reads the new name at its next start

#### Scenario: The set of Boxes changes
- **WHEN** a USB Box connects or disconnects and the Box list then stays the same for 5 seconds
- **THEN** Valve Oil writes `box.cfg` atomically in QIDI's layout, with `# No Box Config` for no Box, only when the file would change
- **AND** a list that returns to what the file already holds, as after a Box board reset, writes nothing and restarts nothing

#### Scenario: The Q2's layout
- **WHEN** Valve Oil writes `box.cfg` for one or more USB Boxes on a printer whose QIDI firmware manifest names a Q2 SOC file, or, without a manifest naming a printer, whose Valve Oil install state records a Q2 firmware
- **THEN** `[box_extras]` holds `b_button_pin`, `b_endstop_pin`, `e_endstop_pin` and, after a blank line, `buffer_pin : ^mcu_box<N>:PB0`, as the Q2's app writes it, and there is no `[box_autofeed]`
- **AND** on a printer the manifest or the install state names as another, `box.cfg` keeps the other printers' layout, with `[box_autofeed]`

#### Scenario: Nothing names the printer
- **WHEN** neither QIDI's firmware manifest nor Valve Oil's install state can be read to name the printer, as while QIDI's Offline Update has emptied the update folder on a printer without Valve Oil's state
- **THEN** Valve Oil writes the Q2's layout on a 480x272 touchscreen and the other printers' layout on any other, or when the screen's size can't be read
- **AND** on a Q2, a `box.cfg` written in the other printers' layout meanwhile is written again in the Q2's once the printer can be told

#### Scenario: box.cfg in another layout
- **WHEN** `box.cfg` is neither in the layout the patched app writes nor lists no Box, such as a file edited by hand
- **THEN** Valve Oil leaves it as it is and restarts nothing

#### Scenario: Unreviewed touchscreen app
- **WHEN** Valve Oil is installed and the touchscreen app on disk isn't a reviewed build, or isn't running, as with the VO screen on the touchscreen
- **THEN** Valve Oil's monitor still writes `box.cfg` and `MCU_ID.cfg`

### Requirement: Box numbers stay with each Box
Each USB Box SHALL keep its number, and so its slots, wherever it is plugged in and whatever its firmware names it over USB, from a record Valve Oil keeps on the printer. A Box SHALL be told by the USB serial number in its `/dev/serial/by-id` name.

#### Scenario: Existing printer
- **WHEN** the monitor first runs on a printer
- **THEN** its record takes each Box's number from the current `box.cfg`, and nothing is rewritten or restarted

#### Scenario: A Box moves to another port
- **WHEN** a recorded Box is connected to another USB port
- **THEN** it keeps its number

#### Scenario: A Box's firmware changes its USB name
- **WHEN** a recorded Box comes back under another `/dev/serial/by-id` name with the same USB serial number, as when a flash takes it between QIDI's `02.03.01.13` (`QIDI_BOX_V2_1.1.3`) and an image built from `02.03.01.21` (`QIDI_BOX_V2_1.2.1`), whoever flashed it
- **THEN** it keeps its number, and `box.cfg` names it by its new path
- **AND** after a Box flash, restore, or rescue by Valve Oil, `box.cfg` names every flashed Box that is back on USB within 15 seconds by its new path before Klipper is started again, and the monitor writes it for a Box that comes back later

#### Scenario: A new Box
- **WHEN** a Box the record doesn't hold connects
- **THEN** it gets the lowest number no connected Box uses, and `box.cfg` numbers the Boxes without gaps

### Requirement: Klipper restarts for the Boxes only when idle
Valve Oil SHALL restart Klipper for a Box change only while no print runs or is paused and every heater target is 0, and SHALL never change a heater target to do so.

#### Scenario: The printer is idle
- **WHEN** `box.cfg` changed and the printer is idle
- **THEN** the Klipper service is restarted once

#### Scenario: A print runs or a heater is on
- **WHEN** a Box change waits while a print runs or a heater is on
- **THEN** `box.cfg` and Klipper are left as they are and a printer warning says the Box change applies once the printer is idle
- **AND** the change is written and Klipper restarted once the printer is idle
- **AND** a print that starts after `box.cfg` was written holds Klipper's restart until no print is running

#### Scenario: A board operation runs
- **WHEN** Valve Oil holds the installer lock or a board recovery record exists
- **THEN** the monitor changes nothing, and it runs once after the operation ends

### Requirement: Uninstall gives box.cfg back to QIDI
Uninstall SHALL remove the monitor and its record and restore the touchscreen app's original bytes.

#### Scenario: Uninstall
- **WHEN** Valve Oil is uninstalled
- **THEN** the app is QIDI's original build again, the monitor's rule and service are gone, and the app rebuilds `box.cfg` at its next start

### Requirement: QIDI Box slot inserts grab at once
When filament is inserted at a USB QIDI Box slot's inlet while a print is printing or between prints, Valve Oil's configuration SHALL grab it 50 mm into the slot at QIDI's grab speed and acceleration without holding back Klipper's G-code queue or the toolhead, keeping saved vendor Box state as QIDI does. Between prints, with tag reads on insertion on and the hub sensor clear, each slot inserted SHALL then run to the hub and park, one at a time in slot order, reading its tag.

#### Scenario: Filament inserted while printing
- **WHEN** filament is inserted at a slot while a print is printing
- **THEN** the print runs on without waiting, and the slot grabs its filament and stays saved with filament at its inlet, its tag unread
- **AND** no runout is counted for the slot

#### Scenario: Filament inserted between prints
- **WHEN** filament is inserted at one or more slots between prints, with tag reads on insertion on and the hub sensor clear
- **THEN** every slot grabs at once, starts a moment apart, and once all have grabbed each runs to the hub and parks, in slot order, reading its tag
- **AND** a run that fails leaves the slots after it grabbed

#### Scenario: Tag reads off or filament at the hub
- **WHEN** filament is inserted between prints with tag reads on insertion off, or with filament at the hub
- **THEN** the slot grabs its filament and stays saved with filament at its inlet

#### Scenario: Filament inserted while a print is paused
- **WHEN** filament is inserted at a slot while a print is paused, as during a runout
- **THEN** the vendor Box code grabs or loads it as on stock firmware, after any Valve Oil slot move under way has ended

#### Scenario: Klipper restarts
- **WHEN** Klipper restarts or shuts down before a queued grab or hub run starts
- **THEN** it is dropped, and the slot stays saved with filament at its inlet for the vendor load to take from there

### Requirement: Valve Oil QIDI Box slot moves take turns
Valve Oil's slot grabs and ejects SHALL wait while a print is paused, a vendor Box task runs or is paused, a tool change is under way, the Box's button is in use, or the vendor Box code moves a slot, and SHALL never move a slot whose filament the vendor Box code holds. While a print is printing, only one Valve Oil slot motor SHALL move at a time, in the order the moves were asked for. Every vendor Box slot motion SHALL wait until Valve Oil's slot moves have ended.

#### Scenario: The Box is busy
- **WHEN** a grab or eject is waiting while the vendor Box code is busy or a print is paused
- **THEN** it starts once that ends, and a grab whose slot's filament was pulled out by then is dropped

#### Scenario: Several slots while printing
- **WHEN** several slots are inserted or ejected while a print is printing
- **THEN** their moves run one after another in the order asked, and none runs while a spool is turned on its rollers
- **AND** between prints the grabs run together, a moment apart

#### Scenario: A vendor slot motion during a Valve Oil move
- **WHEN** the vendor Box code starts a slot motion while a Valve Oil slot move runs
- **THEN** the vendor motion waits until the Valve Oil move ends, about 2 s for a grab
- **AND** after 30 s it takes the slot motors back and goes ahead

### Requirement: Eject of a QIDI Box slot the print doesn't use
While a print is printing, `VO_BOX_SLOT_EJECT SLOT=<n>` SHALL eject a USB QIDI Box slot with filament at its inlet that the print doesn't use and can't switch to, without holding back the print, by moving its filament back until the inlet sensor clears and then 50 mm further. It SHALL refuse with a console error, moving nothing, outside printing, for a slot the print uses or may switch to, for a slot moving or without filament at its inlet, and while the vendor Box code is busy.

#### Scenario: Ejecting an unused slot
- **WHEN** `VO_BOX_SLOT_EJECT` names a slot the printing print doesn't use, with filament at its inlet
- **THEN** the command returns at once and the print runs on
- **AND** the slot's filament moves back until the inlet sensor clears and 50 mm further, the slot is saved empty with no runout counted, and the console says it was ejected

#### Scenario: A slot the print uses, or no print printing
- **WHEN** `VO_BOX_SLOT_EJECT` names a slot the print uses or may switch to, or no print is printing
- **THEN** the command refuses with a console error and nothing moves
- **AND** outside printing the error names QIDI's eject command

#### Scenario: A pause or a vendor Box motion during an eject
- **WHEN** the print pauses, or the vendor Box code starts a task, a tool change, or a slot motion, while an eject runs
- **THEN** the eject queues no further move until that ends and then carries on, including the 50 mm move when the inlet had already cleared

#### Scenario: The inlet never clears
- **WHEN** the inlet sensor still detects filament once 3000 mm have run
- **THEN** the eject stops, the slot is saved as failed, and the console reports an error
- **AND** an inlet that clears during the last of those moves ends the eject as one that cleared

#### Scenario: Klipper restarts during an eject
- **WHEN** Klipper restarts or shuts down while an eject runs
- **THEN** the eject is dropped, and the slot stays saved with filament at its inlet for the vendor eject to take from there

### Requirement: The QIDI Box slots a print uses are published
While a print is printing or paused, Valve Oil's configuration SHALL publish the Box slots it uses or may switch to: the slots its file's tools map to, or every tool's slot until those are read or when the file names none, the slots at the hub, toolhead, or auto-feed, and any slot `vo_box_runout` could switch to, including the remaining backups in a saved order. It SHALL also publish the slots it is moving and has queued.

#### Scenario: Tools the file names
- **WHEN** a print file names its tools as QIDI Studio, OrcaSlicer, or PrusaSlicer write them
- **THEN** each tool's mapped slot is published, an unmapped tool counting as its own slot number with QIDI's Box controller

#### Scenario: Before the file's tools are read
- **WHEN** a print has just started, or its file names no tools
- **THEN** every tool's slot is published, so an eject can't empty a slot an unmapped tool prints from

#### Scenario: Outside a print
- **WHEN** no print is printing or paused
- **THEN** no slots are published as in use

#### Scenario: Ordered backups during a print
- **WHEN** a tool switches from 1A to its first backup 1D with 1B still to come
- **THEN** 1B stays in use and cannot be ejected as a spare, even while paused
