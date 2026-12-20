# klipper Specification

## Purpose

Valve Oil's Klipper beside QIDI's, the fixes and extra modules it carries, and keeping Klipper's main loop and MCUs on
time.

## Requirements

### Requirement: Managed Klipper source activation
The installer SHALL deploy firmware-scoped Klipper source only from validated provenance and consider a source change active only after a replacement Klipper process is verified ready.

#### Scenario: Managed source deployment is provenance-bound
- **WHEN** a managed source target matches selected stock content or valid prior-managed state
- **THEN** its original bytes and metadata are retained before atomic deployment
- **AND** the payload is verified against the selected release before installed state commits
- **AND** unknown, escaped, symlinked, tampered, or cross-firmware provenance fails before mutation

#### Scenario: Unrecorded managed source is taken over
- **WHEN** a managed source target holds this release's payload or an earlier release's recorded payload for the detected firmware, and installed state has no entry for it, as after a power cut stopped the install that wrote it
- **THEN** the install proceeds as over recorded prior-managed source, retaining as its original QIDI's file for that firmware from the release's hash-checked copy
- **AND** uninstall restores that original

#### Scenario: Source restoration preserves drift
- **WHEN** rollback, restore, or uninstall processes managed source
- **THEN** unchanged installer-owned content may return to its retained preimage
- **AND** content already at the preimage is unchanged
- **AND** any other live content is preserved and reported as drift

#### Scenario: Activation requires a replacement process
- **WHEN** managed source changes or pending source activation exists
- **THEN** activation remains pending until Klipper becomes ready under a different valid process identity
- **AND** source-changing install and uninstall operations automatically restart Klipper after a fresh idle-state check without requesting separate confirmation
- **AND** restart verification allows at least 60 seconds for Klipper to become ready under the replacement process identity
- **AND** active, unknown, failed, or drifted activation remains pending and blocks unsafe continuation
- **AND** every installer entrypoint resolves pending activation before further release work
- **AND** a post-activation saved-variable mismatch retains its exact authorized expectations and blocks later install or automatic-update work until an exact live Moonraker verification succeeds; dry-run verification preserves the marker, and terminal uninstall removes it only after successful postflight while rollback preserves it
- **AND** while Klipper is halted on an error, install retains the expectations and verifies them after it restarts Klipper

### Requirement: Heater targets stay within the printer's limits
Valve Oil's configuration SHALL hold every heater's target, however it is set, to the lowest of the temperature QIDI advertises for that heater (`printer_profile.cfg`), its `target_max_temp`, and its `max_temp`. A higher target SHALL heat to that limit and the console SHALL say so, once for a repeated request. Klipper's `max_temp` and shutdown checks SHALL be unchanged. A macro waiting for a requested temperature above the limit SHALL wait for the limit.

#### Scenario: A print file asks for a hotter bed
- **WHEN** a print file sends `M140 S125` twice on a Q2, whose bed QIDI advertises up to 120 °C and whose bed `max_temp` is 125 °C
- **THEN** the bed heats to 120 °C, the console says once that the target is above the printer's 120 °C limit, and the print carries on
- **AND** on the Max 4, Plus 5, and Smart 5, QIDI's own `M140` holds the bed to the same limit without a message, as on stock

#### Scenario: The console sets a hotter chamber
- **WHEN** the console sends `SET_HEATER_TEMPERATURE HEATER=chamber TARGET=68` on a Max 4
- **THEN** the chamber heats to 65 °C and the console says so

#### Scenario: A Box heater above its limit
- **WHEN** any command sets a QIDI Box heater's target to 70 °C, with its `target_max_temp` of 65 °C
- **THEN** the Box heats to 65 °C and the console says so

#### Scenario: A filament change for a hotter filament
- **WHEN** the slicer's filament change sends `M104 S395` and `M109.0 S395` on a printer whose nozzle QIDI advertises up to 370 °C
- **THEN** the nozzle heats to 370 °C and the change waits for 369 °C before it carries on

#### Scenario: Targets at or below the limit
- **WHEN** a heater's target is set at or below its limit, or to 0
- **THEN** the target is set as given and the console says nothing about it

Install and update SHALL place each bundled package-owned Klipper extra module, together with Valve Oil's configuration section that loads it, and uninstall SHALL remove the module only when it still matches the bundled payload.

#### Scenario: Install places and verifies the module
- **WHEN** install or update runs, including an automatic update and an install that skips optional OS optimizations
- **THEN** each bundled extra module, including the probe diagnostic helper, is written atomically to its `klippy/extras/vo_*.py` destination and verified against the bundled payload before the configuration that loads it is written
- **AND** an identical installed module is left unchanged

#### Scenario: Changed module code needs a replacement process
- **WHEN** install or update, including a `--yes` install and an automatic update, adds an extra module or changes an installed module's code
- **THEN** the change is a managed source change under Managed Klipper source activation, because Klipper keeps an imported module until its process ends
- **AND** the install restarts the Klipper service after a fresh idle-state check without asking, and the change is active once Klipper is ready under a different process

#### Scenario: Earlier host ownership of the probe helper is retired
- **WHEN** installed state from an earlier build records the probe diagnostic helper as an OS optimization
- **THEN** loading that state drops the record, so system restoration never acts on the helper
- **AND** the helper is managed as an extra module from then on

#### Scenario: Uninstall respects modified modules
- **WHEN** uninstall runs
- **THEN** an installed extra module that matches the bundled payload is removed along with Valve Oil's configuration that loads it
- **AND** a modified module is left in place

### Requirement: Klipper C helper library carries upstream fixes
Normal install and update SHALL replace a reviewed build of QIDI's Klipper C helper library, `klippy/chelper/c_helper.so`, with the package's build of the same Klipper sources with upstream's later fixes for expired pressure advance entries, trsync timeout extension, step queue appends far in the future, and serial queue pipe descriptors, independently of optional OS optimization policy, with the same preservation and restoration as the other guarded host patches.

#### Scenario: A reviewed library is replaced
- **WHEN** install or update finds a C helper library whose SHA-256 is a reviewed QIDI build
- **THEN** it backs up QIDI's library, renames the package's build into place, keeps its mode and owner, and restarts the Klipper service once
- **AND** QIDI's C sources are left unchanged and the library is never older than them, so Klipper loads it without rebuilding it
- **AND** a library that is already the package's build is left unchanged

#### Scenario: Pressure advance changes are freed
- **WHEN** `SET_PRESSURE_ADVANCE` changes the value repeatedly while step generation advances
- **THEN** each pressure advance entry step generation no longer needs is freed, so Klipper's memory does not grow with the number of changes

#### Scenario: Other libraries are preserved
- **WHEN** the library is missing, is not a reviewed build, or was modified after installation
- **THEN** it is left unchanged and recorded without failing other host patches
- **AND** uninstall restores an unchanged package library to QIDI's library and restarts the Klipper service

#### Scenario: The libraries are reproducible
- **WHEN** `scripts/build_klipper_chelper.py` builds upstream Klipper at QIDI's snapshot, unpatched and with the patches in `chelper/`
- **THEN** the unpatched build is QIDI's library byte for byte and the patched build is the package's

### Requirement: Valve Oil's Klipper is the only Klipper
Normal install and update SHALL install the package's Klipper tree (`klipper/`, upstream Klipper v0.14 with QIDI's changes) as its own directory beside QIDI's untouched `~/klipper`, independently of optional OS optimization policy, and SHALL start it in place of QIDI's Klipper at every Klipper start while Valve Oil is installed. QIDI's Klipper SHALL NOT be offered as a choice, and SHALL run again only once uninstall has removed Valve Oil's.

#### Scenario: The tree is installed for supported firmware
- **WHEN** install or update runs on firmware listed under `system_optimizations.klipper_tree.qidi_modules` and QIDI's live compiled modules match that list
- **THEN** it stages the tree with the printer's overlay, every package extra module, QIDI's compiled modules (each copied from `~/klipper`, or linked from the tree it replaces when QIDI's file and that tree's copy both hold the pinned bytes), the prebuilt C helper library as the newest file in its directory, and the prebuilt Rust library `vo_klippy.so`, writes the tree's marker last, and moves it into place, keeping the replaced tree until the host transaction ends
- **AND** it compiles the tree's Python modules with Klipper's Python before moving it into place, so Klipper's first start on the tree doesn't, and a module that doesn't compile is left for Klipper to report
- **AND** it installs the launcher and the `klipper.service` drop-in that starts Klipper through it
- **AND** QIDI's `~/klipper` is left unchanged

#### Scenario: An earlier release's Klipper choice is dropped
- **WHEN** install or update finds `~/printer_data/.vo_klipper.json`, which earlier releases wrote for the operator's choice
- **THEN** it removes the file, and when the file chose QIDI's Klipper, or couldn't be read, its output says that Valve Oil's Klipper runs from the next Klipper start

#### Scenario: Compiled copies of the tree's own modules are passed over
- **WHEN** QIDI's `~/klipper/klippy` also holds an unlisted compiled module whose import name the tree has its own Python module for, such as `extras/heater_feng.cpython-39-aarch64-linux-gnu.so` beside the tree's `extras/heater_feng.py`
- **THEN** install, update, and the launcher's record of each start treat QIDI's modules as matching, whatever that file holds, and it isn't copied into the tree or named as not listed in the report
- **AND** an unlisted compiled module the tree has no module of its own for still counts as a difference

#### Scenario: Install refuses where Valve Oil's Klipper can't be installed
- **WHEN** install or update, an automatic one included, starts on firmware with no module list, with QIDI's live modules differing from the list, with `~/vo-klipper` existing without the package marker, or with `klipper.service` not starting Klipper as `~/klippy-env/bin/python $KLIPPER_ARGS`
- **THEN** it installs nothing, says why, and leaves the printer running what it ran
- **AND** it stops before it reads a board or backs up the configuration, except on an older firmware this release updates from, where the QIDI firmware update is started first as before and the install refuses only when that update doesn't start

#### Scenario: The hourly reconcile finds Valve Oil's Klipper can't be installed
- **WHEN** the reconcile of an installation finds the firmware without a module list, QIDI's live modules differing from it, or `klipper.service` changed
- **THEN** it says so in its log and leaves the installed tree, drop-in, and launcher as they are

#### Scenario: QIDI's modules that differ are reported for an issue
- **WHEN** install or update finds QIDI's live compiled modules differ from the list for a firmware that has one
- **THEN** before it refuses, it writes a report to Klipper's log folder naming the pinned modules missing or changed, the compiled modules not listed, and every compiled module found, each with its size and SHA-256
- **AND** the output names that report and gives a link to the printer-support issue form with the printer, firmware, printer details, and the differences filled in, asking the operator to attach the report
- **AND** a later install or update whose modules match, or on firmware without a list, removes the report

#### Scenario: Every Klipper start runs Valve Oil's Klipper
- **WHEN** Klipper starts through the launcher, during an install, a QIDI firmware update, or after starts that didn't reach ready included
- **THEN** it runs the package tree's `klippy.py` with QIDI's other arguments, and records the start, the starts in a row without a ready acknowledgement, and whether the tree, the firmware, or QIDI's compiled modules no longer match the tree's marker
- **AND** an error while recording still starts the package tree, and a tree whose `klippy.py` is gone fails to start rather than starting QIDI's Klipper

#### Scenario: Valve Oil's Klipper no longer matches what was installed
- **WHEN** Valve Oil's Klipper starts and the launcher recorded that its files, the firmware, or QIDI's compiled modules changed since it was installed
- **THEN** a printer warning says which, and to install Valve Oil again, until a start finds them matching
- **AND** `VO_KLIPPER` says the same, with the running version

#### Scenario: Macros reload without a restart
- **WHEN** `RELOAD_GCODE_MACROS` runs on Valve Oil's Klipper after macro files changed
- **THEN** every loaded macro whose G-code changed runs its new G-code from then on, keeping its variables' current values, and the console names those macros and any macros added or removed, which take a restart
- **AND** when a changed macro's template doesn't compile, the command fails naming it and no macro changes

#### Scenario: Resonance tests name running fans
- **WHEN** `SHAPER_CALIBRATE` or `TEST_RESONANCES` starts on Valve Oil's Klipper with a part, generic, heater, or temperature fan running
- **THEN** the console names those fans before the test moves, leaving out controller fans, which run whenever the motors are on

#### Scenario: Modules added to QIDI's Klipper load in Valve Oil's
- **WHEN** Valve Oil's Klipper loads a config section whose module its tree doesn't have, and QIDI's `~/klipper/klippy/extras` has a Python module or package of that name, linked or copied there by the operator or a third-party installer
- **THEN** it loads that module as one of its own extras, so the section loads as it does on QIDI's Klipper, across updates that replace the tree
- **AND** the tree's own modules are always used over QIDI's, and QIDI's compiled modules are never loaded from there

#### Scenario: Uninstall returns to QIDI's Klipper
- **WHEN** uninstall runs
- **THEN** it removes the drop-in first, then the launcher, then the tree and the status and acknowledgement files, and any choice or hold file an earlier release left, so QIDI's Klipper starts

#### Scenario: The tree's C helper library is reproducible
- **WHEN** `scripts/build_klipper_chelper.py` builds `klipper/klippy/chelper` with the printers' toolchain
- **THEN** the library and the digest of its sources match the package's pinned build
- **AND** the tree's prepared C declarations are the ones cffi makes from the declarations in `klippy/chelper/__init__.py`
- **AND** `scripts/build_vo_services.py` builds the tree's `vo_klippy.so` to the package's pinned build, linked against no shared library, and the tree's prepared C declarations include its functions

#### Scenario: Klipper starts without parsing its C declarations
- **WHEN** Valve Oil's Klipper opens its C helper library
- **THEN** it uses the prepared declarations when they record a digest of its current declarations, and parses the declarations as before when they don't or can't be loaded

### Requirement: Klipper's compiled templates kept between starts
Normal install and update SHALL make Klipper keep each G-code template it compiles, in memory across `RESTART`, `FIRMWARE_RESTART`, and `SAVE_CONFIG` and in `~/printer_data/.vo_klipper_jinja_cache` across Klipper starts, for QIDI's Klipper and Valve Oil's alike, independently of optional OS optimization policy, without replacing anything in QIDI's Klipper virtualenv, and SHALL keep the change reversible. A template SHALL run the code Jinja2 compiles from its text.

#### Scenario: Install adds the cache beside QIDI's virtualenv
- **WHEN** QIDI's Python 3.9 Klipper virtualenv exists
- **THEN** the installer adds the cache module to it, and only then a path file that imports it when that Python starts, before Klipper reads its configuration, and Klipper restarts once
- **AND** an existing module or path file that is not the package's is left unchanged and reported

#### Scenario: A start reuses the templates the last one compiled
- **WHEN** Klipper becomes ready after a start that compiled any template
- **THEN** it writes the templates its configuration uses to the cache file, and the next start compiles only templates whose text, Jinja2 version, or Python version differ

#### Scenario: Macro edits and bad cache files
- **WHEN** an operator edits a macro, or the cache file is damaged, truncated, or written by another Jinja2 or Python
- **THEN** Klipper compiles the changed or unreadable templates as it would without the cache, and a template that fails to compile reports the same error and is not kept

#### Scenario: Uninstall removes the cache
- **WHEN** uninstall finds the package's path file and module
- **THEN** it removes the path file, then the module and the cache file, and restarts Klipper, leaving QIDI's virtualenv as it was

### Requirement: Valve Oil's Klipper answers status queries at once
Valve Oil's Klipper SHALL answer a status query that isn't a subscription with the objects' status when it is asked, rather than at the next pass of its subscription updates, and SHALL keep sending each subscriber every change once a second as before.

#### Scenario: A client asks for the printer's state
- **WHEN** a client, through Moonraker or Klipper's API socket, queries the status of Klipper's objects without subscribing, as Valve Oil's status service does
- **THEN** Klipper answers at once with the fields asked for, each field it doesn't have as null and an object it doesn't have as empty
- **AND** the next subscription update still carries every change since the last one, including a change the query already showed
- **AND** a Box temperature reads as the subscription last reported it while it stays within 0.1 °C of that

### Requirement: QIDI's config save without restart doesn't block Klipper
QIDI's `SAVE_CONFIG_QD`, which QIDI's calibration macros and touchscreen use, SHALL write `printer.cfg` with QIDI's own checks, file contents, errors, and system-wide `sync`, without holding Klipper's main loop while it reads, parses, writes, and syncs. The command SHALL finish only once the file is written and on storage, and an error SHALL stop the command and the macro that ran it, as before.

#### Scenario: QIDI calibration saves a value
- **WHEN** a QIDI calibration macro runs `SAVE_CONFIG_QD` with a pending value
- **THEN** Klipper's timers and heater checks keep running while it saves, and the next command runs once `printer.cfg` holds the value and is on storage

#### Scenario: Save refused
- **WHEN** `SAVE_CONFIG_QD` runs with a pending value that an included file also sets
- **THEN** it stops with QIDI's error and `printer.cfg` is unchanged

#### Scenario: SAVE_CONFIG without a restart
- **WHEN** `SAVE_CONFIG RESTART=0` runs, in either Klipper
- **THEN** it saves as `SAVE_CONFIG_QD` does, Klipper doesn't restart, and the console says that values Klipper reads only at start take effect at the next restart
- **AND** with nothing pending it writes nothing and says so, and `RESTART=1` or no `RESTART` saves and restarts as `SAVE_CONFIG` does

### Requirement: Config saves reach storage before Klipper restarts
With the root filesystem mounted without `sync`, `SAVE_CONFIG` and `SAVE_CONFIG_QD` SHALL flush the `printer.cfg` they wrote, and its folder, to storage before Klipper restarts or the command finishes, so a power cut after the command leaves either the old or the new file, never an empty one.

#### Scenario: Power cut after input shaper calibration
- **WHEN** input shaper calibration from the touchscreen ends with `SAVE_CONFIG` and the printer loses power a few seconds later
- **THEN** `printer.cfg` holds the new calibration after the next boot

### Requirement: Fast variable saves
Valve Oil's configuration SHALL make `SAVE_VARIABLE` and the vendor Box modules' own variable saves leave `saved_variables.cfg` and the saved values Klipper reports exactly as the vendor code would, without rewriting an unchanged file or re-reading it after a write. A completed write SHALL replace the file whole. Names and values whose round trip through the file is not exact SHALL use the vendor code unchanged.

#### Scenario: Unchanged value
- **WHEN** `SAVE_VARIABLE` stores the value a variable already has, such as print end resetting retained-filament state that is already reset
- **THEN** the file is not rewritten and the saved values are unchanged

#### Scenario: Changed value
- **WHEN** `SAVE_VARIABLE` stores a new value
- **THEN** the file contents and the saved values Klipper reports match what QIDI's handler produces

#### Scenario: Box print start and tool changes
- **WHEN** `box_extras` or `box2base` `save_variable`, or `box485` `_save_variable`, saves retry, runout, slot, and tool-change variables, most of them unchanged
- **THEN** only saves that change the file write it, and the file and saved values match what the vendor save produces, including a mixed-case name such as `BOX_DRYING_ROLL_ENABLE`

### Requirement: Klipper main-loop health
Valve Oil's configuration SHALL unregister the vendor Box load-cell timers (`_read_wei_timer`, `_init_probe_data_advance`) once they are stopped and the vendor object no longer holds them, and SHALL leave every other timer registered. It SHALL warn when Klipper's timers pile up or its main loop stays saturated, SHALL report Klipper's recent load when an endstop sync fails, and SHALL log MCU commands that Klipper sends too late to take effect on time.

#### Scenario: Timers pile up or the main loop stays busy
- **WHEN** Klipper's timer count grows 50 or more past its count a minute after starting, or its main thread stays at least 45% busy for five minutes
- **THEN** the console and `klippy.log` say so, at most once an hour for each

#### Scenario: Many Box loads in one Klipper session
- **WHEN** a print runs hundreds of QIDI Box loads
- **THEN** Klipper's timer count stays near its count after starting

#### Scenario: Load-cell check still in use
- **WHEN** a vendor load-cell timer is running or the vendor object still holds it
- **THEN** it stays registered

#### Scenario: Endstop sync timeout
- **WHEN** a homing move fails with `Communication timeout during homing`, or a load-cell probe move fails with `WEIGHT sensor error`, QIDI's report of a failed endstop sync
- **THEN** the console and `klippy.log` name the MCUs involved, the MCUs whose sync timed out, and for each MCU the largest gap between its status reports by its own clock and by Klipper's receive time, along with Klipper's main-thread load and largest timer delay over the previous 10 seconds and the timer count
- **AND** the console also gives, for each MCU, the least time it had left before its timeout when Klipper read the report that renews it and whose report that was, the longest time a report took from the MCU to Klipper, and any retransmits, invalid bytes, or serial-port errors during the sync
- **AND** `klippy.log` lists each MCU's last status reports with their receive and send spacing, and how often Klipper's threads were preempted and the per-CPU serial and USB interrupt and softirq counts during the sync
- **AND** the error is otherwise unchanged

#### Scenario: Passing endstop syncs
- **WHEN** homing or probing moves pass their endstop syncs
- **THEN** once none has run for 3 seconds, `klippy.log` gets one line for them with the sync count and, for each MCU, the least time it had left before its timeout, whose report renewed it, the longest report delay, and any link errors
- **AND** the console gets nothing

#### Scenario: Late MCU command
- **WHEN** Klipper sends an MCU a command whose format has a `clock` or `report_clock` parameter, through Klipper's Python command wrappers, and that clock is less than 5 ms ahead of the MCU's estimated time, or of the clock of an earlier command it is held behind, or 2^31 MCU ticks or more ahead, which the MCU's 32-bit clock reads as past
- **THEN** `klippy.log` gets a warning naming the MCU, the command, how many ms late or ahead it is, for one too far ahead how far the MCU's clock reaches, and the Python calls that sent it, at most once every 10 s for each MCU and command, with a count of the ones in between
- **AND** the command is sent unchanged, and commands without a clock parameter are not checked

### Requirement: MCU command stalls are reported
Valve Oil's configuration SHALL report an MCU that leaves Klipper's commands unacknowledged, which Klipper itself reports only when the MCU sends nothing at all.

#### Scenario: MCU stops taking commands
- **WHEN** an MCU leaves commands Klipper sent it unacknowledged for 3 seconds, by its serial counters read once a second
- **THEN** the console and `klippy.log` name the MCU, how long it has taken no commands, and whether it still sends data
- **AND** when it acknowledges commands again, or Klipper shuts down first, the console and `klippy.log` give how long it took none, from when, and how many bytes Klipper resent to it
- **AND** Diagnostics reports each such stall with its length

### Requirement: Lossy MCU links are reported
Valve Oil's configuration SHALL report an MCU whose commands Klipper keeps resending after Klipper is ready, before the losses grow into a stall that stops a print, and SHALL keep a printer warning naming it until its link has gone an hour without a resend or Klipper restarts. It SHALL NOT pause or stop a print for it.

#### Scenario: Klipper keeps resending an MCU its commands
- **WHEN** Klipper's resends to one MCU, by its serial counters read once a second, come in 3 or more separate runs of readings within 10 minutes
- **THEN** the console and `klippy.log` name the MCU, how many runs the last 10 minutes held and how many Klipper has had since it started, and say to reseat the board's cable, loosening any screws that hold a plug and tightening them again once it's fully in, and, if it keeps happening, to replace the cable or contact QIDI support
- **AND** while the link stays that way, the report comes again at most once an hour
- **AND** Diagnostics reports each such report with the MCU and its count

#### Scenario: A lossy MCU stays warned about
- **WHEN** an MCU's link has been reported lossy
- **THEN** the printer warnings name the MCU and give the same advice at once, whether a print runs, is paused, or none runs
- **AND** the warning goes once an hour passes without a resend to that MCU, or when Klipper restarts

#### Scenario: Occasional resends or a stall
- **WHEN** an MCU's resends come in fewer than 3 runs in any 10 minutes, or all come during a reported command stall
- **THEN** no lossy link is reported and no printer warning is raised

### Requirement: Valve Oil's Klipper keeps about 2 s of steps queued
While the toolhead moves, Valve Oil's Klipper SHALL send the boards motor steps 1.95 to 2.2 s before they run, and SHALL plan moves up to 2.5 s ahead, so a lone main-loop block shorter than 1.95 s leaves motion unbroken. Work a block leaves queued, such as an accelerometer's samples during a resonance test, holds the loop again afterwards and counts toward that time. QIDI's Klipper keeps its own lead.

#### Scenario: Main-loop block during motion
- **WHEN** Klipper's main loop is held for less than 1.95 s while the toolhead moves on Valve Oil's Klipper, and nothing holds it for long in the seconds after
- **THEN** the boards run every step on time and no step underrun is reported

#### Scenario: Block during a resonance test
- **WHEN** Klipper's main loop is held for 1.5 s during a resonance test, and the accelerometer's queued samples hold it again for 0.2–0.6 s at a time afterwards
- **THEN** the boards can run out of steps, and the underrun is reported as for any other

#### Scenario: Accelerometer samples on Valve Oil's Klipper
- **WHEN** an accelerometer that sends three 16-bit axes per sample, such as an LIS2DW, streams samples on Valve Oil's Klipper
- **THEN** its samples wait outside Klipper's main loop until a batch is read and are decoded together, and every reader gets the values Klipper's own decoding gives
- **AND** Klipper makes each sample a Python value only for a reader that asks for them so, and a client of the `lis2dw/dump_lis2dw` API gets each batch as stock Klipper sends it
- **AND** where `vo_klippy.so` is missing or doesn't load, Klipper decodes them as before and says so in its log

#### Scenario: Resonance test moves on Valve Oil's Klipper
- **WHEN** a resonance test along X, Y, or a direction between them runs on Valve Oil's Klipper, and printer.cfg's `max_accel` allows the test's acceleration
- **THEN** `vo_klippy.so` makes the test's sequence, the same values Klipper's and Shake&Tune's generators give, plans the test's moves, and queues them for the boards in place of Klipper's lookahead, with the motion stock Klipper's moves give, and the console and the X/Y step-loss monitor see each whole hertz at the print time stock gives
- **AND** a test that would leave the axis limits, counting the distance a stop during it could take, is refused before the toolhead moves
- **AND** where Klipper falls so far behind that the boards would run out of the test's steps, the toolhead decelerates to a stop at the test's acceleration, and the test ends with an error saying Klipper fell behind, once the acceleration limits and input shaper are put back
- **AND** without the library, for a test with a Z component, or where printer.cfg's `max_accel` would lower the test's acceleration, the test runs through Klipper's moves as before

#### Scenario: Catching up after a block
- **WHEN** Klipper's main loop was held while the toolhead moves on Valve Oil's Klipper, or the toolhead starts moving after it was still, and steps are now less than 1.7 s ahead of the boards
- **THEN** Klipper's next step generation sends steps up to 2.2 s ahead, or to the end of the planned moves if sooner, instead of a quarter second at a time
- **AND** when steps are less than 0.7 s ahead, it sends the steps up to 0.7 s ahead to the boards before it generates the rest

#### Scenario: Pause, cancel, or speed change during a print
- **WHEN** a print is paused or cancelled, or its speed or flow is changed
- **THEN** the change takes effect after the moves already planned, up to 2.5 s of them, as with QIDI's Klipper

#### Scenario: Short lines the acceleration keeps slow
- **WHEN** a print file on Valve Oil's Klipper has many short lines that the acceleration keeps well below their commanded speed, such as infill of 0.4 mm lines at F27000
- **THEN** the toolhead keeps moving through them while Klipper has read moves past the planned ones, and stops at the end of the planned moves only when it hasn't

### Requirement: Long main-loop blocks are logged
On Valve Oil's Klipper, Valve Oil's configuration SHALL log each block of Klipper's main loop by one task lasting 0.4 s or more, with its length and the calls the main thread was running during it.

#### Scenario: A long block
- **WHEN** Klipper's main loop is held by one task for 0.4 s or more
- **THEN** `klippy.log` gives the block's length and the three call stacks sampled most often during it, each with its share of the samples, innermost call first
- **AND** a block within 10 s of the last report is not reported itself and is counted in the next report

#### Scenario: QIDI's Klipper
- **WHEN** QIDI's Klipper runs
- **THEN** no block is logged this way

### Requirement: Step underruns are reported
On Valve Oil's Klipper, Valve Oil's configuration SHALL say in `klippy.log` and the console when the boards run out of steps while the toolhead has moves to make, and SHALL raise no printer warning for it.

#### Scenario: Block longer than the step lead during motion
- **WHEN** Klipper's main loop is held longer than the steps already sent while the toolhead moves, so steps are generated after their time has passed
- **THEN** `klippy.log` and the console say the boards ran out of steps, how late the first late steps were in milliseconds, and which of X, Y, Z, and the extruder were moving then
- **AND** an underrun within 10 s of the last report is not reported itself and is counted in the next report

#### Scenario: Motion after the toolhead was still
- **WHEN** the toolhead starts moving after it was still, or after the main loop was held while it was still
- **THEN** no underrun is reported

### Requirement: Macros read cheap printer facts
Valve Oil's macros SHALL NOT read `printer.configfile`, `printer.gcode`, `printer.multi_color_controller`, or `printer.box_extras`, whose whole status Klipper copies on its main loop. They SHALL read Box availability, whether `T_MANAGER` is registered, the loaded slot, and the configured `max_accel` from `vo_macro_status`, which SHALL report the values those objects gave.

#### Scenario: Filament change with a USB Box
- **WHEN** a print's filament change and its temperature wait run
- **THEN** the macros reach the same branches as before without copying the Box or configuration status

#### Scenario: RS-485 Box
- **WHEN** no `box_extras` exists and `T_MANAGER` is registered with a Box counted by `box485` or `multi_color_controller`
- **THEN** the Box is available and the loaded slot is `multi_color_controller`'s `box.loaded_slot`

#### Scenario: No Box
- **WHEN** no `box_extras` exists and neither `box485` nor `multi_color_controller` counts a Box, or `T_MANAGER` is not registered
- **THEN** no Box is available, and without `multi_color_controller` the loaded slot is empty

### Requirement: Light status copies
Valve Oil's configuration SHALL copy `multi_color_controller`'s status, and each printer object's status a macro reads, without `copy.deepcopy` when it holds only plain dicts, lists, tuples, and values, and SHALL leave anything else to `copy.deepcopy`.

#### Scenario: Box status for clients
- **WHEN** Moonraker or a macro reads `multi_color_controller`'s status
- **THEN** it receives the same values and types as with the vendor deep copy, unaffected by later vendor changes

#### Scenario: Macro reads a printer object
- **WHEN** a stock or Valve Oil macro reads an object such as `printer.configfile` or `printer.toolhead`
- **THEN** it receives the same values and types as with Klipper's deep copy, and changing them does not change the object

### Requirement: Upstream Klipper fixes
Valve Oil's configuration SHALL apply upstream Klipper's fixes for homing endstop sync timing, MCU restart shutdowns, command waits on lost MCUs, TMC enable order, heater main-loop and stale-temperature checks, and concurrent timer runs, each only when the function it replaces matches the vendor original it was written for, and SHALL log which were applied and which were skipped.

#### Scenario: Matching vendor Klipper
- **WHEN** Klipper starts with the vendor functions these fixes were written for
- **THEN** every fix is applied and `klippy.log` lists them

#### Scenario: Changed vendor Klipper
- **WHEN** a function a fix replaces differs from that original
- **THEN** that fix is skipped, the function is unchanged, and `klippy.log` says so

#### Scenario: Lost MCU
- **WHEN** Klipper declares communication with an MCU lost while a command waits for that MCU's acknowledgement
- **THEN** the waiting command and later ones fail with `No communication with MCU` as a G-code error

#### Scenario: Main loop stops
- **WHEN** Klipper's main loop stops for 5 s while a heater's readings keep arriving
- **THEN** that heater's output is set to 0

#### Scenario: Timer rescheduled while its run is paused
- **WHEN** a timer's callback pauses and another task calls `update_timer` for it
- **THEN** the callback is not started again until the paused run returns

### Requirement: Fan and pin requests stay within their MCU's reach
When the vendor fan and output pin functions match their originals, Valve Oil configuration SHALL queue `M106`, `M107`, `SET_FAN_SPEED`, and `SET_PIN` requests in upstream Klipper's G-code request queue and send each no earlier than 3 s before it takes effect, with the vendor fan and pin code still setting the pin. The fix is listed and skipped as the other upstream Klipper fixes are.

#### Scenario: Fan or pin request after a long move
- **WHEN** `M106`, `M107`, `SET_FAN_SPEED`, or `SET_PIN` follows a move that ends more than 3 s ahead of the MCU
- **THEN** its MCU command is sent 3 s before the move ends, for the move's end
- **AND** requests for the same time collapse to the last, and a request that changes nothing sends nothing

#### Scenario: Fan or pin request already due
- **WHEN** a queued fan or pin request's time has passed by the time it is sent
- **THEN** it is scheduled 0.1 s ahead of the MCU instead

#### Scenario: Shutdown with requests queued
- **WHEN** Klipper shuts down while fan or pin requests are queued
- **THEN** they are dropped unsent

### Requirement: Early stepper enables stay schedulable
When the vendor stepper enable function matches the original that enables `ENABLE_DELAY_TIME` before a stepper's first step, Valve Oil configuration SHALL schedule the enable at that time but no earlier than 20 ms after the later of the stepper MCU's estimated time and the enable pin's previous change, and no later than the first step. The enable callbacks, the pin, and the vendor `ENABLE delay` log line SHALL use that same time.

#### Scenario: Klipper that enables at the first step
- **WHEN** the vendor stepper enable has no `ENABLE_DELAY_TIME`, as on the Plus 5
- **THEN** it is left unchanged and not listed as skipped

#### Scenario: First X/Y homing move after a disable
- **WHEN** X and Y are disabled for homing and the first homing move starts less than `ENABLE_DELAY_TIME` plus 20 ms ahead of the MCU
- **THEN** each enable is scheduled 20 ms ahead of the MCU, before the move starts, instead of in the past

#### Scenario: Enough lead
- **WHEN** the time `ENABLE_DELAY_TIME` before the first step is at least 20 ms ahead of the MCU and of the pin's previous change
- **THEN** the enable is scheduled at that time, as in the vendor code

#### Scenario: Disable still pending on the pin
- **WHEN** the enable pin's disable is scheduled later than the vendor enable time
- **THEN** the enable is scheduled 20 ms after that disable, unless the first step comes sooner

#### Scenario: Shared or absent enable pin
- **WHEN** a stepper has no enable pin, or shares one another stepper already enabled
- **THEN** it is marked enabled and its callbacks receive the same scheduled time, and no pin change is sent

### Requirement: Cheaper status updates
Valve Oil's configuration SHALL replace the vendor once-a-second status update pass, only when it matches the vendor original, with one that sends each subscriber the same updates while skipping objects whose status is the same object as in the previous pass and comparing `multi_color_controller` values natively before the vendor nested comparison. When Klipper can import `msgspec` and the vendor client send matches its original, Klipper SHALL encode what it sends Moonraker with `msgspec`.

#### Scenario: Subscriber updates
- **WHEN** Moonraker is subscribed and printer objects change between passes
- **THEN** each update carries only the changed fields, and only the changed nested values of `multi_color_controller`, as with the vendor pass

#### Scenario: Data msgspec cannot encode
- **WHEN** an update holds data `msgspec` rejects, such as a dict key that is not a string
- **THEN** that update is encoded with `json` as the vendor send does, and Klipper keeps running

### Requirement: Print moves share the main loop
When the vendor toolhead move queuing and the vendor timer scan match their originals, a toolhead move queued in normal printing SHALL let Klipper's due timers run before the next move once the main loop has worked 20 ms since it last turned to its timers. Homing and probing (drip) moves and moves while the toolhead is priming SHALL keep the vendor timing.

#### Scenario: Long run of print moves
- **WHEN** queuing moves keeps the main loop busy past 20 ms
- **THEN** the next move pauses until the timers that are due have run, and the moves are queued unchanged

#### Scenario: Homing move
- **WHEN** a move is queued in drip mode for homing or probing
- **THEN** it does not pause for other timers

### Requirement: Long moves queued in pieces
When the same fix is in place, a toolhead move in normal printing that does not extrude and would take longer than 0.5 s, counting the Z velocity limit, SHALL be queued as equal pieces of at most 0.5 s along the same line at the requested speed, ending exactly at the requested position. Extruding moves and drip moves SHALL be queued whole.

#### Scenario: End-of-print bed drop
- **WHEN** the end G-code lowers the bed 178 mm at 10 mm/s
- **THEN** the move is queued as 36 pieces along Z ending at the requested Z, with due timers run between pieces

#### Scenario: Extruding move
- **WHEN** a move extrudes, however long it takes
- **THEN** it is queued as one move

### Requirement: Extended parameters parsed cheaply
Klipper SHALL parse an extended command's parameters without Python's `shlex` when its parameter text holds no quote, backslash, `#`, or `;`, giving the parameters `shlex` gives, and SHALL parse a command a wrapper passes on only once. On QIDI's Klipper this SHALL apply only when the vendor function matches its original, listed as applied or skipped as the upstream Klipper fixes are.

#### Scenario: Plain parameters
- **WHEN** a macro sends `SET_FAN_SPEED FAN=cooling_fan SPEED=0.5`
- **THEN** the command gets the same parameters as with `shlex`

#### Scenario: Quoted or commented parameters
- **WHEN** a command's parameter text holds a quote, backslash, `#`, or `;`
- **THEN** it is parsed with `shlex` as before, including its errors

### Requirement: Blank script lines skipped
Klipper SHALL skip blank lines from macros and scripts while the printer is ready, with the result its default handler gives them today. On QIDI's Klipper this SHALL apply only when the vendor function matches its original, listed as the upstream Klipper fixes are. Valve Oil's Klipper SHALL skip comment lines the same way, logging each at debug level as its default handler does.

#### Scenario: Macro with blank lines
- **WHEN** a macro renders blank lines between its commands while the printer is ready
- **THEN** its commands run as before and the blank lines produce no reply or error

#### Scenario: Blank line while Klipper is not ready
- **WHEN** a blank line arrives while the printer is not ready, or from a source that needs an acknowledgement
- **THEN** it is handled as before

#### Scenario: Comment lines in a print file
- **WHEN** a print file or macro sends a line starting with `;` to Valve Oil's Klipper while the printer is ready
- **THEN** the line produces no reply or error, as before, and is logged at debug level
- **AND** from the console, which needs an acknowledgement, or while the printer is not ready, it is handled as before

### Requirement: Speed-only moves
A `G1` or `G0` with `F` and no axis word SHALL set the G-code speed without queuing a move when the toolhead is where G-code last moved it. When something else has moved the toolhead since, when G-code's position has been read back from the move transforms since, or once a part of the print has been cancelled, it SHALL move as before. On QIDI's Klipper this SHALL apply only when the vendor `G1` handler matches its original.

#### Scenario: Speed change in a print
- **WHEN** a print sends `G1 F3000` between moves
- **THEN** the next move runs at that speed, and no move is queued for the `G1 F3000` itself

#### Scenario: Toolhead moved outside G-code
- **WHEN** a module moved the toolhead without updating G-code's position and the next line is `G1 F3000`
- **THEN** the toolhead moves back to G-code's position, as before

#### Scenario: Cancelled part
- **WHEN** a part of the print has been cancelled and `G1 F3000` follows `EXCLUDE_OBJECT_END`
- **THEN** the travels and retracts around the cancelled part are the same as before

### Requirement: Part-fan commands skip the macro
When Valve Oil's `M106` and `M107` macros are the ones installed, unchanged, Valve Oil's configuration SHALL run a part-fan `M106` (no `P` or `P0`, with a numeric `S`) and a plain `M107` without rendering the macros, with the same fan speed, cancel-cooldown state, and console output as the macros. Every other `M106` or `M107` SHALL run the macro.

#### Scenario: Slicer part-fan commands
- **WHEN** a print sends `M106 S<n>` and `M107` for the part fan
- **THEN** the part fan is set as the macro would set it, and no macro is rendered

#### Scenario: Other fans and unusual parameters
- **WHEN** `M106` names `P2`, `P3`, or `P4`, has no `S`, or has an `S` that is not a number
- **THEN** the `M106` macro runs, including the exhaust guard and its warnings

#### Scenario: Operator's own macro
- **WHEN** the installed `M106` or `M107` macro differs from Valve Oil's
- **THEN** every `M106` and `M107` runs that macro, and `klippy.log` says the fast path is off and why

### Requirement: Quiet per-layer commands
`SET_PRESSURE_ADVANCE` SHALL apply every call but write its `klippy.log` line and console reply only when it changes the pressure advance or smoothing time, or is sent with neither. A disabled timelapse SHALL NOT post a console message for each frame unless an operator turned its verbose setting on.

#### Scenario: Slicer repeats the same pressure advance each layer
- **WHEN** a print sends `SET_PRESSURE_ADVANCE ADVANCE=0.034` at every layer with an unchanged value
- **THEN** only the first changes the log and console

#### Scenario: Operator asks for the values
- **WHEN** an operator sends `SET_PRESSURE_ADVANCE` with no parameters
- **THEN** the console shows the current values

#### Scenario: Timelapse off
- **WHEN** a print runs `TIMELAPSE_TAKE_FRAME` at each layer with timelapse disabled and verbose not turned on by the operator
- **THEN** the console gets no timelapse message

### Requirement: The print file shares the main loop
On Valve Oil's Klipper, the print file's reader SHALL let Klipper's due timers and requests run once it has run lines for 25 ms since it last did, as well as at each read of the file, and the print SHALL make the same moves and steps at the same times.

#### Scenario: Restart after a standstill
- **WHEN** the toolhead primes its moves after an `M400`, a dwell, a heater wait or a tool change, and the reader runs lines without the toolhead pausing it
- **THEN** heaters, MCU traffic and Moonraker requests run at least every 25 ms plus one line, instead of once per 8 KB of the file

#### Scenario: Same print
- **WHEN** a print file runs through Valve Oil's Klipper in batch mode
- **THEN** every planned move and every step sent to the boards is the same as without the timed yield

### Requirement: Valve Oil's Klipper keeps Klipper's timer order
On Valve Oil's Klipper, the reactor SHALL run the timers due at each wake in the order they were registered, each at most once a wake and judged by its due time when its turn comes, and SHALL wake at the times Klipper's scan of every timer would, however it stores the timers.

#### Scenario: A timer yields until now
- **WHEN** a timer's callback pauses until now, as the toolhead does when it may be falling behind and the print file's reader does every 25 ms
- **THEN** every other timer already due runs before the callback carries on

#### Scenario: A callback changes timers
- **WHEN** a timer's callback reschedules, registers, or unregisters timers
- **THEN** a timer registered after it runs in the same wake if it is due by its turn, and one registered before it, or during the wake, waits for the next wake

#### Scenario: Same print
- **WHEN** a print file runs through Valve Oil's Klipper in batch mode on a fixed clock
- **THEN** every timer runs in the same order and at the same times, and every planned move and step is the same, as with Klipper's scan

### Requirement: Background actions wait for what the printer is doing
A Valve Oil timer, delayed command, or event handler that moves, heats, sets a fan, or acts on a print SHALL check the printer's state when it runs, not when it was scheduled. It SHALL leave a print, a probe, a home, and another flow's motors alone, except the listed safety stops.

#### Scenario: Background work comes due during homing or probing
- **WHEN** a background action comes due while the printer homes or probes
- **THEN** it doesn't move the toolhead or a motor the probe uses, and Klipper doesn't shut down

#### Scenario: Background work comes due during a print
- **WHEN** a background action comes due while a print is running, paused, or ending, or during a Box flow
- **THEN** it doesn't start, pause, resume, or end the print, or move what the print or flow is using, except the step-loss monitor's stops, the pause timeout's cancel, Box flow safety stops, and `box_spool_roll` turning empty slots on their own queue

#### Scenario: Between prints and after a restart
- **WHEN** a background action comes due after a print ends with the part on the bed, or after Klipper restarts with a print paused
- **THEN** it doesn't home or probe Z, and a resume starts at the print's height with filament at the toolhead
