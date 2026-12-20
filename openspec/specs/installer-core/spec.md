# installer-core Specification

## Purpose

What an install, update, restore, and uninstall own and keep: firmware-gated ownership, supported printers, the
configuration lifecycle, Klipper readiness, the installed state, root work without the password, earlier names, and
add-ons.

## Requirements

### Requirement: Firmware-gated ownership
The installer SHALL identify the printer from its detected supported firmware, select one complete baseline for that firmware, and change only recognized stock state or state proven to be installer-owned. Each supported firmware key SHALL belong to exactly one printer in `installer/package.yaml`. A firmware key SHALL be the SOC version, prefixed with the printer's firmware key prefix when the printer declares one, and every firmware a printer with a prefix lists SHALL carry it.

#### Scenario: Supported firmware selects one baseline
- **WHEN** installation starts on firmware declared for a printer in `installer/package.yaml`
- **THEN** exactly one complete firmware-scoped variant is selected for every required target
- **AND** configuration, managed-source expectations, and stock snapshots come from that printer's baseline
- **AND** the managed macro tree is the common Valve Oil macros plus that printer's macro folder, which provides the same macro names on every printer and no file that the common macros also provide

#### Scenario: Preflight checks only what every printer has
- **WHEN** preflight checks the stock configuration
- **THEN** it requires `config/printer.cfg`, its `[save_variables]` section, and its `[include klipper-macros-qd/*.cfg]` line, however the firmware splits its macros into files
- **AND** a stock macro file that one of the firmware's guarded patches changes refuses the install when it is missing

#### Scenario: Firmware naming another printer is refused
- **WHEN** the firmware manifest's SOC file name does not carry the model prefix of a printer that lists the detected firmware under its key
- **THEN** the firmware is treated as unsupported

#### Scenario: Printers sharing a SOC version are told apart by the SOC file name
- **WHEN** two printers ship the same SOC version and the firmware manifest's SOC file name carries one printer's model prefix
- **THEN** the installer uses that printer's firmware key, baseline, and macro folder
- **AND** installed state, backups, and source-patch records carry that key

#### Scenario: A known printer on firmware the release doesn't list
- **WHEN** the firmware manifest's SOC file name carries a printer's model prefix and its version is one that printer doesn't list
- **THEN** the firmware is treated as unsupported, and the refusal names the printer, the QIDI firmware it runs, and the QIDI firmware the release supports on it
- **AND** when that firmware is older than the printer's target firmware, the refusal says to update the printer to the target firmware with QIDI's update on its touchscreen first, then install Valve Oil again, and otherwise that a newer release may support it
- **AND** an automatic update or **Update now** whose installer run stops on it reports that refusal as the reason it failed

#### Scenario: A shared SOC version without a SOC file name is refused
- **WHEN** the firmware manifest has no SOC file name and its version is declared for more than one printer
- **THEN** the firmware is treated as unsupported

#### Scenario: Invalid admission fails before unsafe work
- **WHEN** firmware is unreadable or unsupported
- **THEN** the operation fails before reading installed state, creating a backup, or writing live files
- **AND** incomplete or ambiguous baseline data or an unclassifiable managed target fails before backup or mutation
- **AND** unowned live content is preserved

#### Scenario: Legacy installation is migrated conservatively
- **WHEN** legacy Valve Oil markers exist without valid installer state
- **THEN** migration requires an idle printer and a validated stock snapshot for the detected firmware
- **AND** vendor-managed, user-specific, and sensitive configuration remains preserved

### Requirement: Community-supported printers are named at install
Each printer in `installer/package.yaml` SHALL be officially supported or community-supported, declared with `support: community`, whose releases may ship without being tested on it. A community-supported printer SHALL install, update, and uninstall with the same admission, backup, rollback, and firmware safeguards as an officially supported one. Every supported printer, of either kind, SHALL run QIDI's Python 3.9.

#### Scenario: A terminal install on a community-supported printer says so first
- **WHEN** an install or update started over SSH detects a community-supported printer
- **THEN** it says the printer is community-supported and releases may ship without being tested on it, before its first question
- **AND** its summary says the same

#### Scenario: A touchscreen install on a community-supported printer says so first
- **WHEN** the USB installer's first screen or update screen shows a community-supported printer
- **THEN** the printer's row is marked community-supported
- **AND** a new install shows a screen saying releases may ship without being tested on the printer before its first question, and Back returns to the first screen

#### Scenario: Officially supported printers show no notice
- **WHEN** an install or update detects an officially supported printer
- **THEN** neither front end shows the community notice

#### Scenario: A printer without Python 3.9 stops at once
- **WHEN** the release's `install.sh` runs on a printer whose `python3` is older than 3.9
- **THEN** it names the Python it found and that Valve Oil needs 3.9, and exits before the runtime starts

### Requirement: Runs as root match runs as the printer's user
Every installer launcher, including the release download, automatic updates, restore, and the THR and Box firmware tools, SHALL leave the same file owners and modes whether it is started as root or as the user who owns `printer_data`, and SHALL return installer-created files that an earlier run left owned by another user to that user.

#### Scenario: A root start runs as the printer's user
- **WHEN** a launcher starts as root
- **THEN** the runtime switches to the user and groups that own `printer_data` before it imports or writes anything from the bundle, and uses sudo for privileged steps as an unprivileged run does
- **AND** a bundle outside that user's home, such as one under `/root`, is first copied into the user's home, owned by the user, and run from there
- **AND** the release download unpacks into that user's home, owned by the user
- **AND** a root start refuses to run when `printer_data` is missing or owned by root

#### Scenario: Files an earlier root run left are given back
- **WHEN** any launcher run other than a dry run or Box firmware status starts, before it takes the installer lock or reads installer state
- **THEN** every path named `vo_`, `vo-`, `.vo_`, or `.vo-`, or `tltg` or `.tltg` as releases before 26.11.22.3 named them, in `printer_data`, its `config` folder, the home folder, and Klipper's `klippy/extras`, and everything below those paths, that is not owned by the `printer_data` owner is changed to that user and the user's primary group, without following symbolic links
- **AND** QIDI's files, including root-owned ones, are not changed
- **AND** nothing runs through sudo when every such path already belongs to the user
- **AND** the run stops before taking the lock when sudo can't make the change

### Requirement: Recoverable configuration lifecycle
Install, reinstall, restore, and uninstall SHALL execute as serialized, idle-printer transactions with validated inputs, recoverable preimages, atomic committed state, and drift-safe reversal.

#### Scenario: Print admission and updating cannot race
- **WHEN** an installed Valve Oil printer receives a print or Box drying start (`SDCARD_PRINT_FILE`, `M24` outside a paused print, QIDI's power-loss resume, `BOX_START_DRYING`, `ENABLE_BOX_DRY`)
- **THEN** Klipper takes the installer lock shared without waiting and holds it until the start command returns
- **AND** a start while an installer run holds the lock exclusively stops with an error before any print side effect
- **AND** an installer run that starts during the command fails to take the lock, and one that starts after it sees printing, paused, extracting, or active virtual SD work and changes nothing
- **AND** a missing or malformed virtual SD state stops an installer run rather than reading as idle
- **AND** a pending QIDI firmware update record stops a start across service restarts and reboots until the update finishes or is recovered
- **AND** commands inside a print that has started, including resumes, are not held up
- **AND** an update check fetches the latest release before it takes the lock, so the network wait does not stop a start, and on a printer not enrolled in automatic updates it holds the lock only shared

#### Scenario: Nothing Valve Oil runs ends a print
- **WHEN** the installer, an update check, a board firmware operation, or a Valve Oil service is about to stop or restart Klipper, Moonraker, or QIDI's touchscreen app, send a firmware restart, or reboot the host
- **THEN** it asks Klipper right then, whatever it checked earlier in the run, and leaves the action undone while a print is running, paused, or starting, or while a Klipper that took the request doesn't answer
- **AND** a Klipper that isn't running or isn't ready counts as no print
- **AND** a run reports what it left undone; a Klipper restart it leaves undone stays pending for a later run, and a reboot waits for a later check
- **AND** `scripts/check_print_disruption.py` fails on any such command in the installer or Valve Oil's services built without that check before it

#### Scenario: A competing update cannot replace active progress
- **WHEN** Update now races another installer or automatic update for the installer lock
- **THEN** only the lock owner creates or finishes its update run and clears its pending release
- **AND** the losing request reports the lock conflict without replacing the active run
- **AND** the status API blocks mutations while an exclusive kernel lock is held, even before a run record exists, without claiming a shared print-admission lock or an unenrolled hourly check is an update

#### Scenario: Mutation begins only after complete preflight
- **WHEN** a mutating operation starts
- **THEN** it validates printer state, prior state, targets, paths, bundle contents, and required storage before backup or writes
- **AND** printing, paused, unknown, malformed, concurrent, or recovery-blocked state fails closed
- **AND** while Klipper is ready, any nonzero heater target, including the chamber and Box heaters, fails closed even with no print running, because restarting Klipper or rebooting the host while a heater is on leaves that heater's MCU shut down until a firmware restart

#### Scenario: Any build of this package can be updated
- **WHEN** installed state was written by any build of this package, including an unreleased development build or a newer build
- **THEN** install and uninstall admit it whatever package version it records
- **AND** admission depends only on its ownership ledger, source-patch provenance, and recorded host backups validating
- **AND** installed state written by a different package fails before backup or writes

#### Scenario: Installation commits atomically
- **WHEN** installation changes validated targets
- **THEN** a configuration backup and recoverable preimages are created automatically before the first write without requesting installation confirmation
- **AND** the managed tree and guarded patches converge to the selected release
- **AND** installed state is committed only after postflight verifies the resulting files and ownership ledger, and the system changes have succeeded
- **AND** failure restores preimages or records a recovery blocker when compensation cannot complete

#### Scenario: Links in the config folder are part of the operator's config
- **WHEN** an install, update, uninstall, legacy reset, or firmware update backs up `config/` holding links an operator or an add-on's installer made, to a file or a folder, inside or outside `config/`, or to nothing
- **THEN** the backup holds each link as a link with the text it points to, never following it or archiving what it points to, and the operation goes on
- **AND** a restore makes the same links again, and a rollback puts back each link it changed as the same link, never as a copy of what it pointed to
- **AND** a backup that would write a file or a link through one of its own links is refused before anything is restored
- **AND** QIDI's vendor links and `config/qidi_filament_config` stay out of backups, as before

#### Scenario: A failed install or update leaves one release
- **WHEN** an install or update fails after it changed Klipper's configuration, the Klipper modules, or the host, including when its system changes fail or a service doesn't start after them
- **THEN** it puts back every file and host change it made, so the configuration, the Valve Oil modules in QIDI's Klipper and in Valve Oil's Klipper, the services, and an automatic update's bundle are all the earlier release's, or QIDI's on a new install
- **AND** a Klipper started during the run, or one that isn't ready, is restarted on the files put back, so Klipper starts as it did before the run
- **AND** the output says everything the run changed was put back
- **AND** a failure after the system changes succeeded, such as writing the boot logo, leaves the new release installed

#### Scenario: Guarded values above a declared maximum are lowered
- **WHEN** a guarded option patch declares a maximum and its live value is a number above it, including a value the operator set
- **THEN** install and update set it to the patch's desired value and record the live value as the value uninstall restores
- **AND** a value at or below the maximum that matches neither the stock nor a prior-managed value is preserved as user-modified

#### Scenario: A guarded option the operator removed or moved is kept
- **WHEN** a guarded option patch's option, or its whole section, isn't in the patch's file, such as a hotend fan section moved to an include or left without its tachometer lines
- **THEN** install and update go on and preserve the target as user-modified, and uninstall leaves it as it is
- **AND** a section or option found twice in the file still refuses the install

#### Scenario: A value an earlier release set is replaced
- **WHEN** a guarded option holds the desired value an earlier release recorded in the ownership ledger, such as the print error macro `OPTIMIZED_CANCEL_PRINT_ON_ERROR` that became `VO_CANCEL_PRINT_ON_ERROR` in 26.11.18.2
- **THEN** install and update set the current desired value, and uninstall restores the stock value

#### Scenario: Guarded section patches keep Klipper's SAVE_CONFIG data
- **WHEN** install deletes, or uninstall restores, a guarded section in a file with Klipper's `SAVE_CONFIG` block
- **THEN** the section never includes the block, and uninstall puts the section back above it
- **AND** the block is left unchanged, so Klipper still loads it

#### Scenario: Uninstall respects ownership
- **WHEN** uninstall processes a valid ownership ledger
- **THEN** only unchanged installer-owned state is reverted
- **AND** user-modified state is preserved and reported
- **AND** installed state is removed only after successful postflight

#### Scenario: Uninstall keeps QIDI's current values
- **WHEN** uninstall processes an option patch whose desired value is QIDI's value in the bundled stock snapshot for the detected firmware
- **THEN** uninstall leaves the option at that value instead of the value recorded before install
- **AND** an option the operator changed from that value is preserved and reported as user-modified

#### Scenario: Restore reconstructs the archived runtime
- **WHEN** restore receives explicit confirmation for a validated installer archive
- **THEN** it validates printer idleness after confirmation and before replacing live runtime state, including for config-only archives
- **AND** printing, paused, unknown, or unavailable printer state prevents live replacement
- **AND** archived configuration and eligible external members are staged before replacing live runtime state
- **AND** a running Klipper service is stopped before live runtime state is replaced and started again afterwards, also when the restore fails, so Klipper loads the restored saved variables instead of rewriting them from memory
- **AND** a Klipper service that cannot be stopped prevents live replacement
- **AND** partial failure restores the pre-restore state
- **AND** every restored root is verified before success and recovery remains blocked until incomplete compensation is resolved

#### Scenario: Non-mutating and interrupted runs remain safe
- **WHEN** dry-run, help, demo, alternate reporting, or interruption is selected
- **THEN** safety decisions remain equivalent to the normal flow
- **AND** no unapproved backup, pruning, or live mutation occurs
- **AND** interruption prevents later actions and exits without a traceback
- **AND** interruption after an uncommitted configuration write restores recoverable preimages or records a recovery blocker if compensation cannot complete
- **AND** interruption after configuration commit preserves the verified result and any outstanding activation or host-recovery obligation without reporting unfinished work as complete
- **AND** compensation does not restore a whole vendor saved-variable file over live Klipper state

#### Scenario: Preview and execution agree on file changes
- **WHEN** install or uninstall evaluates the same validated files, release, and operator policy
- **THEN** dry-run reports the same proposed file changes and preserved drift as execution
- **AND** execution rejects changed preimages before overwriting them rather than silently applying a stale decision
- **AND** live runtime interactions retain their own readiness, idleness, and authorization checks

### Requirement: Runs end with Klipper running what they committed
After install, update, or uninstall commits without a managed source change, the installer SHALL leave Klipper running the committed configuration when someone is there to agree or the run is unattended and the printer is idle.

#### Scenario: Attended run
- **WHEN** an interactive install or uninstall commits and no source activation is pending
- **THEN** it asks whether to restart Klipper and, on yes, requests the restart through Moonraker

#### Scenario: Unattended run
- **WHEN** a `--yes` install or uninstall, or the install an automatic update runs, commits and no source activation is pending
- **THEN** after a fresh idle-state check it restarts the Klipper service without asking and waits for Klipper to be ready under a different process
- **AND** when a print is active or paused, a heater is on, the printer state cannot be verified, or Klipper does not become ready, the run still succeeds and says Klipper must be restarted to apply the changes

### Requirement: A new install needs a ready Klipper
A new install SHALL change nothing unless Moonraker reports Klipper ready, since a printer without Valve Oil has nothing of Valve Oil's that could have halted it.

#### Scenario: Klipper isn't ready on a new install
- **WHEN** an SSH or USB install starts on a printer with no Valve Oil installation, as the board admission rule counts it, and Klipper reports error or shutdown, or still isn't ready after about a minute
- **THEN** the install stops before it reads a board, backs up, or writes anything, and an SSH install before it takes the touchscreen
- **AND** it tells the operator Klipper's state and the first line of Klipper's own message, and to fix the printer on QIDI's firmware first

### Requirement: Install repairs a halted Klipper
An install or update over an existing Valve Oil installation SHALL be able to repair a Klipper that isn't ready, halted on an error such as a configuration error, shut down, or failing to start, by installing Valve Oil's Klipper files and host changes, Valve Oil's Klipper included, and restarting Klipper before it commits them.

#### Scenario: Klipper files first, then restart, then everything else
- **WHEN** an install or update over an existing installation starts while Moonraker reports Klipper halted on an error or shut down, or while neither Moonraker nor Klipper's API socket can reach Klipper and Valve Oil's launcher has started it at least three times in a row without it becoming ready
- **THEN** the printer counts as idle for the install, because a Klipper in any of these states cannot be printing
- **AND** no saved variable is read or written before the files, extra modules, and patches are written
- **AND** the install then makes its system changes, Valve Oil's Klipper among them, and before it commits them restarts the Klipper service without asking, with a firmware restart when Klipper comes back on a board left shut down
- **AND** once Klipper is ready under a new process, it commits its state with the system changes, verifies pending saved-variable expectations, and initializes, enables, and maps saved variables as a normal install would
- **AND** only then does it go on to the boot logo, the automatic-update settings, and the board firmware

#### Scenario: Klipper still does not start
- **WHEN** Klipper is not ready under a new process after that restart
- **THEN** the install puts back every system change, Valve Oil's Klipper included, and every file and its state as they were before the run, requests one more Klipper restart so Klipper runs the files on disk, and fails
- **AND** it writes no boot logo, flashes no board, changes no automatic-update setting, writes no saved variable, keeps pending saved-variable expectations, and schedules no reboot
- **AND** the operator is told to fix the reported error and run the installer again

### Requirement: Default Valve Oil preferences preserve operator values
The installer SHALL initialize absent Valve Oil saved-variable preferences to release defaults without replacing operator-controlled values.

#### Scenario: Absent retention preference receives the installed default
- **WHEN** install or update finds no `vo_keep_loaded_between_prints` entry in Klipper saved variables
- **THEN** it saves `1` through Moonraker only after Klipper is ready, verifies the live value and, when a source-patch restart occurs, verifies it again after the replacement process; existing `0` is preserved as an operator choice
- **AND** install and upgrade repair missing defaults while idle; already-current automatic-update checks perform this repair only on enrolled printers
- **AND** the preference remains outside the installed-state ownership ledger

#### Scenario: Existing retention preference is preserved
- **WHEN** install or update finds an existing `vo_keep_loaded_between_prints` value, including `0`
- **THEN** it leaves that value unchanged
- **AND** uninstall does not remove or reset it

#### Scenario: A preference saved under its earlier name is preserved
- **WHEN** install or update finds a retention or Box motion setting saved only under its name from before 26.11.18.2, such as `tltg_keep_loaded_between_prints`, which Klipper copies to its `vo_` name when it next starts
- **THEN** it treats the setting as present and writes no `vo_` default over it

### Requirement: A restore leaves one release
`restore.sh` SHALL leave the configuration, Valve Oil's Klipper and the Valve Oil modules in QIDI's Klipper, and the host files on one Valve Oil release, with an installed state whose record of host changes describes the host files that are there.

#### Scenario: Restoring a backup an update made
- **WHEN** a restore on a printer with Valve Oil installed puts back a backup whose installed state records a different Valve Oil version, macro tree, patch set, or Klipper source than the installed state it replaces, or the installed state is gone
- **THEN** after putting the backup back and verifying it, the restore installs the installed release over it, as an update would, so Klipper starts with it
- **AND** the operator's own files and settings are as the backup holds them
- **AND** an install that doesn't finish leaves the restored configuration, and the restore says to run `./install.sh`

#### Scenario: Restoring a backup of the installed release
- **WHEN** the backup's installed state records the same version, macro tree, patches, and Klipper source as the installed state it replaces
- **THEN** the backup is put back as it is, with no install after it

#### Scenario: The host record stays
- **WHEN** a restore puts back a backup holding an installed state, on a printer with an installed state or a kept copy of its host record
- **THEN** the restored installed state holds that record of the host's Valve Oil changes in place of the backup's
- **AND** the next install replaces and records the host files as it would without the restore, and none is reported as modified after install

#### Scenario: Finishing a recovery
- **WHEN** a restore runs with the recovery sentinel present
- **THEN** it puts the backup back exactly, with no install after it, so the sentinel can be cleared against it

#### Scenario: Restoring without Valve Oil installed
- **WHEN** a restore runs on a printer without Valve Oil installed, as after an uninstall
- **THEN** it puts the backup back as it is, with no install after it

### Requirement: Optional add-ons
The package SHALL let the operator install, update, and remove the add-ons pinned in `installer/package.yaml` (`addons:`) from Fluidd or `addons.sh`, changing nothing on the host but each add-on's directories under `~/vo-addons/`, its systemd unit, and, for an add-on that needs a kernel module QIDI's kernel lacks, its root-owned directory under `/usr/local/lib/vo-addons/`. Add-ons MUST NOT install system packages, change `printer_data/config`, or add Moonraker update-manager sections.

#### Scenario: An add-on installs offline into its own directories
- **WHEN** the operator installs an add-on while no print is running or paused and Klipper is not running G-code such as a calibration, whether or not a heater is on
- **THEN** its source, pinned wheels, and pinned source-only packages are verified against the manifest before anything is written, and it gets its own Python environment without pip under its directory
- **AND** pinned source-only packages are pure Python and are built offline after the wheels, with the setuptools pinned among the wheels
- **AND** its settings and identity are kept in a separate data directory that updates keep
- **AND** its unit is installed, enabled, and started, and the install succeeds only when the service stays running
- **AND** a new install that does not stay running is removed again except for its data

#### Scenario: A downloaded add-on installs only the pinned file
- **WHEN** the operator installs an add-on the manifest pins as a download
- **THEN** its file is not in the bundle, and the printer fetches it from the pinned https address
- **AND** nothing is installed unless the fetched file matches the pinned sha256
- **AND** an add-on without wheels gets no Python environment
- **AND** a release whose download fails leaves the installed build running and is reported without failing the install
- **AND** from a Debian package, only the files the add-on uses are extracted, and an install fails when the package lacks one

#### Scenario: An add-on's kernel modules load only on their kernel builds
- **WHEN** the operator installs an add-on whose manifest entry pins kernel modules
- **THEN** the install is refused before anything is written unless the running kernel is one of the builds `system_optimizations.zram_swap` lists, or one the add-on's `extra_kernel_versions` in `installer/package.yaml` adds
- **AND** the modules, verified against their pinned sha256, and the script that loads them are installed owned by root, outside the `qidi` user's directories
- **AND** the add-on's service runs that script as root before the add-on starts, and the script loads nothing on any other kernel build and waits for udev to set the new devices' permissions
- **AND** a missing or changed module or script is put back without rebuilding the add-on, and removal unloads modules nothing uses and deletes them

#### Scenario: Releases bring installed add-ons to their pinned builds
- **WHEN** install or update runs with an add-on installed whose build differs from the release's
- **THEN** the new build is staged completely before it replaces the installed one, and the previous build is put back if the new one does not stay running
- **AND** an add-on that fails to update is reported without failing the install
- **AND** an installed add-on already at the release's build is not rebuilt

#### Scenario: Add-ons from the earlier add-ons folder move
- **WHEN** install, update, or an `addons.sh` action runs with a package-owned add-on or its data still under `~/tltg-addons/`, where releases up to 26.11.18.1 installed them
- **THEN** each moves into `~/vo-addons/` with its service stopped, keeping its data, and its unit is rewritten for the new folder and started, without rebuilding the add-on
- **AND** a move that was interrupted is finished by the next one
- **AND** when the same add-on was installed again under `~/vo-addons/`, that install keeps running, the earlier program directory is deleted, and the earlier data is kept until the add-on is removed
- **AND** `~/tltg-addons/` is removed once nothing is left in it

#### Scenario: Installs made outside the package are left alone
- **WHEN** an add-on's unit exists without the package marker, or the add-on's own installer left its directories
- **THEN** the add-on is listed as installed outside Valve Oil, and install and remove refuse without changing anything

#### Scenario: Uninstall removes add-ons
- **WHEN** uninstall succeeds
- **THEN** every package-owned add-on is stopped and disabled, and its unit, directories, and data are removed

#### Scenario: Only one remote-access add-on is installed
- **WHEN** the operator installs OctoEverywhere while Obico is installed, by the package or otherwise, or Obico while OctoEverywhere is
- **THEN** the install is refused before anything is written, and the list names the add-on to remove first
- **AND** an add-on already installed still updates
- **AND** Tailscale and ZeroTier install alongside either

#### Scenario: Obico leaves the printer configuration alone
- **WHEN** Obico is installed and running
- **THEN** it does not add includes to `printer.cfg` or files to `printer_data/config`, and it streams video with the Raspberry Pi Debian 11 Janus build in its source
- **AND** without an H.264 encoder it sends camera frames to Janus only while Obico's server reports someone viewing the printer, and until that has been off for a minute
- **AND** a plugin release without the entry points the package's launcher replaces fails to start, so its install or update is rolled back

#### Scenario: Obico keeps its server and link across updates
- **WHEN** an update rebuilds Obico
- **THEN** its server address and account link are kept, while its Moonraker address, log path, and remote-access target are the package's
- **AND** `addons.sh relink obico [--server URL]` forgets the account link, sets the server when one is given, and restarts Obico so it can be linked again, and refuses any server that is not an http or https address before changing anything

#### Scenario: Tailscale runs without kernel or system changes
- **WHEN** Tailscale is installed and running
- **THEN** `tailscaled` runs as the `qidi` user with userspace networking, keeping its state and control socket in its data directory
- **AND** it needs no TUN device and changes no routes, firewall rules, or DNS settings
- **AND** an update keeps the printer's tailnet identity
- **AND** removing it logs the printer out of the tailnet before its identity is deleted

#### Scenario: ZeroTier runs as the qidi user on the package's tun module
- **WHEN** ZeroTier is installed and running
- **THEN** the package's `tun` module, built from the zram modules' kernel tree and configuration, provides `/dev/net/tun`, on those kernel builds and the ones `installer/package.yaml` adds for it
- **AND** `zerotier-one` runs as the `qidi` user with only `CAP_NET_ADMIN` and `CAP_NET_RAW`, keeping its identity, networks, and local API token in its data directory
- **AND** an update keeps the printer's ZeroTier identity and networks

#### Scenario: ZeroTier's tun module is tried one boot at a time on the Q2's kernel
- **WHEN** ZeroTier starts on a Q2, whose kernel is the zram modules' tree built without swap
- **THEN** each boot that loads the `tun` module is a trial, recorded in a load-attempt file before the module loads
- **AND** the file is deleted once ZeroTier is online on a network within an hour of the load
- **AND** while a file from an earlier boot remains, ZeroTier is not started, and its service log names the file to delete to try again

### Requirement: QIDI Plus 5 support
The installer SHALL admit QIDI Plus 5 firmware `01.01.02.01` as the Plus 5, with its own stock snapshot, guarded-patch variants, source-patch expectations, and macro folder. It SHALL apply Max 4 firmware and host fixes to a Plus 5 only where that Plus 5's hardware, bootloader, or kernel is recognized for them.

#### Scenario: Plus 5 firmware selects the Plus 5 baseline
- **WHEN** installation starts on firmware `01.01.02.01` whose firmware manifest SOC file starts with `QD_PLUS5_SOC_`
- **THEN** the Plus 5 stock snapshot, the Plus 5 variant of every guarded patch, and `installer/klipper/printers/plus5/` are used
- **AND** a guarded patch with no Plus 5 variant leaves the Plus 5's value unchanged

#### Scenario: Earlier Plus 5 firmware is refused
- **WHEN** installation starts on Plus 5 firmware `01.01.01.06` or `01.01.01.07`
- **THEN** the firmware is treated as unsupported and the operator is told to update to a supported release first

#### Scenario: Max 4 hardware fixes are not applied to the Plus 5
- **WHEN** install, update, or a firmware tool runs on a Plus 5
- **THEN** the mainboard closed-loop fix is not offered
- **AND** the THR and Box firmware fixes are offered only for bootloader builds already admitted for them
- **AND** zram modules load only on a kernel build declared for them

#### Scenario: The rotated Plus 5 screen is shown upright
- **WHEN** the Printer screen card shows a Plus 5, whose landscape UI is drawn into a 480×800 framebuffer
- **THEN** the card shows the UI upright
- **AND** a tap on the card presses the touchscreen at the control shown under it

### Requirement: Earlier tltg names move to vo names
Every installer run SHALL first move what releases before 26.11.22.3 named `tltg` in `printer_data` to its `vo` name, rewriting the paths that installed state and recovery records hold, and SHALL point `printer.cfg` at `vo-macros/`. Install and uninstall SHALL remove the earlier services, units, host files, Klipper modules, and package folders, each only when it carries the package's marker, once their replacements are in place.

#### Scenario: An update from an earlier release
- **WHEN** an install runs on a printer an earlier release left under its `tltg` names
- **THEN** its state, records, backups, and settings move to their `vo` names, and the update proceeds from them as from this release's own
- **AND** `printer.cfg` includes `vo-macros/*.cfg` instead of `tltg-optimized-macros/*.cfg`, and the earlier Klipper modules are removed once the macros that load the new ones are in place, within the install's rollback
- **AND** the earlier units stop before their replacements start, except the update check's service, which may be the run that started the install, and zram swap, whose replacement keeps swap that is on
- **AND** the earlier Fluidd, Valve Oil UI, and speedups folders are removed once nothing serves or imports them
- **AND** what the package wrote into QIDI's and Moonraker's files under the earlier names is recognized as the package's and rewritten
- **AND** an update whose host changes fail, or whose rollback a later run replays, puts those files back as the earlier release wrote them
- **AND** pages loaded before the update reach `/tltg-status/`, `/tltg-addons/`, and `/tltg-screen/` at their `vo` routes

#### Scenario: An earlier release's update check runs the install
- **WHEN** an earlier release's update check or Update now starts the install, holding only the earlier installer lock and passing the earlier environment names
- **THEN** the install takes this release's lock and reads the earlier environment names
- **AND** it keeps the earlier run's status and update-check state under their earlier names for that run, records the run's result under the current names itself, and the next run takes what that run wrote

#### Scenario: A firmware update an earlier release started
- **WHEN** a QIDI firmware update an earlier release started hasn't finished
- **THEN** nothing is moved, and the run says to restart the printer so that release finishes it

### Requirement: The installer lives in ~/valve-oil
The installed bundle SHALL be the `valve-oil` folder in the printer user's home. An install SHALL replace the `tltg-optimized-macros` folder releases up to 26.11.12.2 installed with a link to it, and the next run SHALL remove that link.

#### Scenario: A release is downloaded
- **WHEN** `install-latest.sh` or an update check of this release installs a release
- **THEN** the archive has `valve-oil/` at its root and unpacks to `~/valve-oil`, and the ownership repair covers that folder as it covers the package's other paths
- **AND** a release also publishes `tltg-optimized-macros.tar.gz` with `tltg-optimized-macros/` at its root, which the update check of releases up to 26.11.12.2 downloads and accepts

#### Scenario: An install runs where an earlier release installed
- **WHEN** an install or update, automatic ones and the install a QIDI firmware update runs included, ends successfully on a printer with a `~/tltg-optimized-macros` folder
- **THEN** `~/valve-oil` holds the running bundle, and `~/tltg-optimized-macros` becomes a link to it once it does, so a process still running from the earlier folder reads the same files
- **AND** the next run removes the link, since nothing runs from the earlier folder by then
- **AND** an update check running from the earlier folder, left by an install that stopped first, still installs the release

### Requirement: QIDI Smart 5 support
The installer SHALL admit QIDI Smart 5 firmware `01.01.02.01` as the Smart 5, under firmware key `smart5-01.01.02.01`, with its own stock snapshot, guarded-patch variants, source-patch expectations, and macro folder. It SHALL apply firmware and host fixes built for other printers to a Smart 5 only where that Smart 5's hardware, firmware image, bootloader, or kernel is recognized for them.

#### Scenario: Smart 5 firmware selects the Smart 5 baseline
- **WHEN** installation starts on firmware `01.01.02.01` whose firmware manifest SOC file starts with `S5_SOC_`
- **THEN** the Smart 5 stock snapshot, the Smart 5 variant of every guarded patch, and `installer/klipper/printers/smart5/` are used
- **AND** a guarded patch with no Smart 5 variant leaves the Smart 5's value unchanged

#### Scenario: Other printers' hardware fixes are not applied to the Smart 5
- **WHEN** install, update, or a firmware tool runs on a Smart 5
- **THEN** its THR gets the FIFO fix built from its own `02.02.01.09` image, never the `02.02.01.08` build
- **AND** the mainboard closed-loop fix is not offered, and the mainboard is not read or flashed
- **AND** the Box firmware fix is offered only for bootloader builds already admitted for it
- **AND** zram modules load only on a kernel build declared for them

#### Scenario: Smart 5 Box motion keeps QIDI's values
- **WHEN** install, update, or idle automatic-update repair runs on a Smart 5
- **THEN** no Box motion release default is saved

### Requirement: Installer runs keep a log
Every install, update, and uninstall run SHALL write a log of what it detected, decided, and did to the printer's log folder, where it can be downloaded without SSH. A run started from a USB drive SHALL also save that log to the drive when it finishes or fails.

#### Scenario: Run fails
- **WHEN** an install started over SSH or from a USB drive fails
- **THEN** the failure message names the log, and the log holds the failed step and its error

### Requirement: The installed state is JSON that earlier releases still read
Valve Oil SHALL record its installed state as JSON in the file `installer/package.yaml` `state.record_file` names, `config/vo_state.json`, and SHALL write the same text to `config/vo_state.yaml` before it. That text SHALL read back as the same state through the YAML parser of every release from 26.11.11.2 on. `config/vo_state.yaml` SHALL decide whether there is an installed state and which state counts. Uninstall SHALL remove both files.

#### Scenario: An update from an earlier release
- **WHEN** an install runs over a state an earlier release wrote, in YAML in `config/vo_state.yaml` only
- **THEN** it reads that state, and leaves the same JSON text in both files
- **AND** an earlier release's install, uninstall, restore, and update check read either file as the same state

#### Scenario: A failed update leaves the earlier release's state
- **WHEN** an install over an earlier release's state fails and puts its configuration back
- **THEN** `config/vo_state.yaml` is as that release wrote it and there is no `config/vo_state.json`

#### Scenario: The two files differ
- **WHEN** `config/vo_state.yaml` differs from `config/vo_state.json`, as after an earlier release wrote it following a downgrade, or a run that stopped between the two writes
- **THEN** the state in `config/vo_state.yaml` counts, in the printer, its backups, and its snapshots, and the next write puts it in both files
- **AND** when `config/vo_state.yaml` instead holds a later release's pointer naming `config/vo_state.json`, the record counts, and without the record the state is refused as unreadable

#### Scenario: Only the record is left
- **WHEN** `config/vo_state.json` is there without `config/vo_state.yaml`, as an earlier release's uninstall leaves it
- **THEN** there is no installed state, and the next install or uninstall removes the record

#### Scenario: A state earlier releases would read differently
- **WHEN** a state holds a fractional number, or a key longer than earlier releases' parser reads
- **THEN** writing it fails before either file changes, and characters that parser refuses or changes are written as escapes
- **AND** `scripts/check_release_manifest_loads.py` fails when a published release's own code reads a state this release writes differently, by the name the new package description gives or, from 26.11.22.3 on, by its own

### Requirement: A run reads the installed state once and writes it only when it changes
An installer run, including the hourly update check, SHALL parse the installed state at most once while neither of its files changes, and SHALL NOT write either file, or the copy of the system ledger kept beside the config folder, when what it would write is already there.

#### Scenario: The hourly check on an idle printer
- **WHEN** the update check runs, and on an enrolled idle printer whose release is current goes on to reconcile the system changes, which change nothing
- **THEN** it parses the installed state once, and neither state file nor the ledger's copy is written

### Requirement: The add-ons page reads add-ons' state without repeating work
The add-ons service SHALL keep the add-on list it read across its own restarts and the printer's, while the package, the add-ons' folders and records, the unit files, and the paths of add-ons installed outside Valve Oil stay as they were and the service's program is the same. Add-ons' service states SHALL be at most 9 seconds old, Tailscale's and ZeroTier's connection state at most 25 seconds old, and both SHALL be current after an action or an add-on change.

#### Scenario: The printer starts with nothing changed
- **WHEN** the add-ons service starts and the list it kept was read by the same program from what is on disk now
- **THEN** it answers with that list at once, without running `addons.sh list`
- **AND** a changed package, add-on, or unit, a change at a path an add-on installed outside Valve Oil uses, or another program build, reads the list again as at a first start
- **AND** other changes in the home folder, such as a shell's history or an upload, don't

#### Scenario: An add-on's service stops
- **WHEN** an installed add-on's service stops or fails after the list was read
- **THEN** the list the page gets shows the service's state now within 9 seconds

#### Scenario: Several viewers or a running change
- **WHEN** the page is polled often, because a change runs or more than one page is open
- **THEN** systemd is asked for the add-ons' service states at most once in 9 seconds, and Tailscale's and ZeroTier's programs at most once in 25 seconds
- **AND** their actions (log in, log out, join, leave) and finished add-on changes are followed by a fresh answer

### Requirement: A bundle carries its manifest and runtime ready to use
A release bundle SHALL carry JSON twins of `installer/package.yaml` and `installer/supported_upgrade_sources.yaml`, each recording the SHA-256 of the YAML text it was made from, and its runtime (`installer/runtime/` and `scripts/`) compiled by the printers' Python. The installer SHALL read a twin only while that hash matches the YAML beside it, and Python SHALL use a compiled file only while its source keeps the modification time and size it was compiled from.

#### Scenario: A bundle as built
- **WHEN** an installer process starts from a release bundle on a printer
- **THEN** it reads the manifest and the upgrade envelope from their twins and imports its runtime from the compiled files, without parsing the YAML or compiling the runtime

#### Scenario: A source changed after the build
- **WHEN** a bundle's YAML or Python source is changed after the build, by a sideload or on the printer
- **THEN** the installer reads the changed YAML and runs the changed Python, as from a bundle without twins or compiled files

### Requirement: The add-ons page polls at the pace of what changes
The add-ons page SHALL poll the add-on list every 30 seconds, every 10 seconds while an add-on waits on something done away from the printer (a sign-in, a link, or a network's approval), every 2 seconds while a change runs, and at once when a print starts or ends. It SHALL NOT poll while its tab is hidden.

#### Scenario: Signing in away from the printer
- **WHEN** Tailscale on the printer waits for its sign-in, or OctoEverywhere or Obico isn't linked yet, and the operator finishes it in another tab
- **THEN** the add-ons page shows the add-on signed in or linked within about 10 seconds

### Requirement: QIDI Q2 support
The installer SHALL admit QIDI Q2 firmware `01.01.03.04` under firmware key `q2-01.01.03.04`, and the Q2C, a Q2 without the chamber heater, on firmware `01.01.03.04` under `q2c-01.01.03.04`, each with its stock snapshot, source-patch expectations, guarded-patch variants, and the Q2's macro folder. It SHALL apply firmware and host fixes built for other printers to a Q2 only where that Q2's hardware, firmware image, bootloader, or kernel is recognized for them.

#### Scenario: Q2 firmware selects the Q2 baseline
- **WHEN** installation starts on firmware `01.01.03.04` whose firmware manifest SOC file starts with `QD_Q2_SOC_`
- **THEN** the Q2 stock snapshot, the Q2 variant of every guarded patch, the Q2 `homing.py` source patch, and `installer/klipper/printers/q2/` are used
- **AND** a guarded patch with no Q2 variant leaves the Q2's value unchanged
- **AND** QIDI's Q2 `RESUME`, `PAUSE`, `CANCEL_PRINT`, `CUT_FILAMENT_1`, `MOVE_TO_TRASH`, `M106`, `M107`, `M84`, `homing_override`, `_lazy_home_inner`, `save_zoffset`, `set_zoffset`, `SHAPER_CALIBRATE`, `M603`, and `M604` are removed from `gcode_macro.cfg` by guarded deletions and provided by Valve Oil's macros and the Q2 compatibility file, its `M204` is removed by a guarded deletion so Klipper's own `M204` runs as on the other printers, its `filament_switch_sensor` is removed from `printer.cfg` as on the other printers, and uninstall puts them back

#### Scenario: Q2C firmware selects the Q2C baseline
- **WHEN** installation starts on firmware `01.01.03.04` whose firmware manifest SOC file starts with `QD_Q2C_SOC_`
- **THEN** the installer names the printer the QIDI Q2C, says it is community-supported, and uses the Q2C stock snapshot, the Q2C variant of every guarded patch, the Q2's `homing.py` source patch, and `installer/klipper/printers/q2/`
- **AND** the same QIDI macros and sensor are removed as on a Q2, and uninstall puts back the Q2C's own text
- **AND** QIDI's Q2C touchscreen app is patched for the same duties as the Q2's, its USB Boxes get `box.cfg` in the Q2's layout, and its THR and Boxes get the Q2's images
- **AND** what these specs require of the Q2 they require of the Q2C, except where it needs the chamber heater

#### Scenario: Pausing a print on a printer without a chamber heater
- **WHEN** a print pauses on a Q2C
- **THEN** it pauses as on a Q2, and saves no chamber target for resume, as QIDI's Q2C `PAUSE` does

#### Scenario: The Q2's camera entry streams
- **WHEN** Moonraker's camera entry on a Q2 is QIDI's, named `Qidi` where the other printers' is `qidi`, with QIDI's snapshot-polling viewer
- **THEN** install switches its viewer to the MJPEG stream, and uninstall puts QIDI's viewer back, as on the other printers

#### Scenario: Q2 on older firmware is refused
- **WHEN** an install over SSH or from a USB drive, or an automatic update, runs on a Q2 on firmware `01.01.03.02`, which the release doesn't list and QIDI's Q2 package mirror doesn't hold
- **THEN** nothing is installed and QIDI's firmware isn't updated
- **AND** the installer says the Q2 runs `01.01.03.02`, that the release supports `01.01.03.04` on it, and to update the printer to `01.01.03.04` with QIDI's update on its touchscreen first, then install Valve Oil again

#### Scenario: Q2 stock macro names the other printers' library provides
- **WHEN** the common macros, the project's Q2 slicer packs, or QIDI's Q2 macros call a stock macro name that the Q2's stock configuration does not define
- **THEN** the Q2 macro folder's compatibility file defines it, so no call reaches a name nothing defines

#### Scenario: Q2 tree holds every common macro file
- **WHEN** install or update builds the Q2's managed macro tree
- **THEN** every common macro file, the RFID and BOX485 modules included, is installed as on the other printers

#### Scenario: Q2 boards and host fixes
- **WHEN** install, update, or a firmware tool runs on a Q2
- **THEN** its THR gets the FIFO fix built from QIDI's `02.02.01.08` image, the image the Q2 package carries
- **AND** the mainboard is not read or flashed, and the mainboard firmware tool stops on it without touching it
- **AND** USB Boxes are not read or flashed, and `box-firmware.sh` stops on it without touching them
- **AND** zram modules load only on a kernel build declared for them

#### Scenario: Privileged steps where sudo refuses the printer user
- **WHEN** a process's first authentication finds that `sudo -v` refuses the printer user outright and QIDI's second account `mks` exists with an `sh`, `bash`, or `dash` login shell
- **THEN** every privileged step of that process runs as `su mks -c '<the same sudo -S -p "" command>'`, with `mks`'s password written to stdin twice, once for `su` and once for `sudo`, and never on a command line
- **AND** the password is QIDI's default for `mks`, and a run that can ask asks once, in a prompt that names `mks`, when the default is refused
- **AND** a run that can't ask, including the reboot units, which start as the printer user with a clean environment, uses the default and fails where it needs root when the default is refused
- **AND** when `mks`'s own `sudo` also refuses, or its login shell is another, the run fails saying so, without asking for a password
- **AND** on a printer where `sudo` accepts the printer user, or no `mks` account exists, every privileged step runs as `sudo -S -p "" <command>` with the printer user's password on stdin once, and `su` is never run

#### Scenario: Q2 Box motion keeps QIDI's values
- **WHEN** install, update, or idle automatic-update repair runs on a Q2
- **THEN** no Box motion release default is saved

#### Scenario: The Q2's Fluidd nginx site
- **WHEN** install or update runs on a Q2 whose Fluidd nginx site names `/home/mks/fluidd`
- **THEN** the site is served as on the other printers
- **AND** uninstall restores QIDI's site byte for byte

#### Scenario: Taps from the Printer screen card on the Q2
- **WHEN** a Q2's touchscreen advertises 800x480 over its 480x272 framebuffer
- **THEN** the Printer screen service writes each tap at its framebuffer pixel, so it lands where the viewer pressed

#### Scenario: The Q2's 480x272 touchscreen
- **WHEN** an install, update, or boot runs on a Q2
- **THEN** Valve Oil's boot logo and boot animation are shown shrunk, as The Q2's 480x272 boot screen describes, and QIDI's touchscreen app images are left as they are
- **AND** the installer's screens are drawn shrunk to fit it, as Install from a USB drive on the touchscreen and The touchscreen shows the install describe

### Requirement: Firmware and vendor compatibility surfaces
Valve Oil's configuration SHALL preserve firmware-scoped peripheral ownership, stock integration names, and fan-failure safety while applying guarded hardware optimizations.

#### Scenario: Polar cooler ownership remains firmware-compatible
- **WHEN** firmware uses the direct polar-cooler output
- **THEN** Valve Oil pause and resume do not change its state or recreate removed smart-pin objects
- **AND** existing direct control remains available to approved start, cooling, end, and cancellation paths

#### Scenario: Hotend fan sampling preserves protection
- **WHEN** the supported hotend-fan baseline is installed
- **THEN** the guarded polling interval declared by the package retains sampling margin above measured fan speed
- **AND** fan output, RPM reporting, and zero-RPM shutdown behavior remain unchanged
- **AND** uninstall restores the owned firmware preimage while preserving user drift

#### Scenario: Electronics temperatures are exposed without modifying Fluidd
- **WHEN** Valve Oil configuration is installed
- **THEN** Moonraker and Fluidd receive temperature sensors named `AP_Board_SOC`, `Toolhead_MCU`, and `Mainboard_MCU`
- **AND** the AP-board sensor reads the Linux SoC thermal zone
- **AND** the toolhead sensor reads the THR MCU internal sensor
- **AND** the confirmed GD32F425 mainboard uses the datasheet's uncalibrated typical conversion instead of Klipper's incompatible STM32F407 calibration path
- **AND** the approximate mainboard sensor is observational and uses broad bounds so normal readings do not trigger a machine shutdown

#### Scenario: Stock integration surfaces remain intact
- **WHEN** Valve Oil configuration is installed
- **THEN** stock-named macros required by QIDI software remain available
- **AND** the active vendor Box stack and vendor command names are not redefined
- **AND** stock tool-selection macros and Box transport sections, including `T0`–`T15`, `[box485]`, and `[box2base]` where firmware provides them, are neither redefined nor retuned
- **AND** Valve Oil filament-change and unload paths invoke only commands the detected firmware registers
- **AND** `config/fluidd.cfg` and unproven externally consumed stock globals remain unmodified

### Requirement: Earlier command names
Valve Oil's configuration SHALL answer to the `TLTG_` and `OPTIMIZED_` names its commands and print macros had before 26.11.18.2 by running the `VO_` command each became and saying the new name, unless another command already has the earlier name or the printer lacks the new command. The `OPTIMIZED_` macros the slicer packs call SHALL keep their names.

#### Scenario: Earlier command name
- **WHEN** an operator, macro button, or vendor-file patch runs `TLTG_BED_SOAK BED=60`
- **THEN** `VO_BED_SOAK BED=60` runs and the console says `TLTG_BED_SOAK is now VO_BED_SOAK.`

### Requirement: Earlier saved-variable names
When Klipper starts, Valve Oil configuration SHALL save each saved variable named `tltg_<name>` whose `vo_<name>` is not saved under `vo_<name>` with the same value, and SHALL keep the `tltg_` variable.

#### Scenario: Settings from an earlier release
- **WHEN** Klipper starts with `tltg_keep_loaded_between_prints = 0` saved and no `vo_keep_loaded_between_prints`
- **THEN** `vo_keep_loaded_between_prints = 0` is saved, the macros use it, and `tltg_keep_loaded_between_prints` stays for an earlier release

#### Scenario: Setting already saved under its new name
- **WHEN** both `tltg_<name>` and `vo_<name>` are saved
- **THEN** neither is changed

### Requirement: Unattended work needs no password
Valve Oil's automatic updates, the QIDI firmware update continuing after a restart, USB installs, the printer restart Valve Oil schedules after an install, update, or uninstall, and the actions Valve Oil UI starts (**Update now**, **Uninstall**, add-on changes, and the Wi-Fi scan) SHALL work whatever the `qidi` password is, and whether or not `sudo` accepts `qidi`. Valve Oil SHALL NOT store the password anywhere.

#### Scenario: Password changed
- **WHEN** an operator has changed the `qidi` password, from Valve Oil UI or over SSH
- **THEN** automatic updates, **Update now**, **Uninstall**, add-on changes, and the Wi-Fi scan still work, and the printer still restarts after an install or update that needs it, once it is idle

#### Scenario: Install over SSH with a changed password
- **WHEN** an operator runs an install or update over SSH as `qidi` and the password isn't QIDI's default
- **THEN** the installer asks for the password for its own steps, as before, and the restart it schedules asks for nothing

#### Scenario: A Q2 whose mks password was changed
- **WHEN** an operator runs an install or update over SSH as `qidi` on a Q2 whose `mks` password isn't QIDI's default
- **THEN** it asks for the `mks` password once for its own steps, a run that can't ask stops where it needs root, and the restart it schedules asks for nothing

### Requirement: The operator changes the password from Valve Oil UI
Valve Oil UI SHALL let the operator change the `qidi` password after entering the current one. It SHALL refuse an empty or weak new password, and the password SHALL never appear in logs, status, or support bundles.

#### Scenario: Wrong current password
- **WHEN** an operator enters a wrong current password
- **THEN** the password stays as it was and Valve Oil UI says the current password was wrong

#### Scenario: Password changed from Valve Oil UI
- **WHEN** an operator enters the current password and an acceptable new one
- **THEN** the `qidi` password is the new one, for SSH logins and, where `qidi` may use `sudo`, for sudo

### Requirement: A power cut leaves the printer able to start and update
A power cut at any point of an install, update, automatic update, Update now, USB drive install, restore, uninstall, name migration, or QIDI firmware update SHALL leave a printer that starts, keeps the operator's data, and finishes the next run or refuses it with a documented recovery. `~/valve-oil` SHALL always hold one whole release.

#### Scenario: Power is cut during a run
- **WHEN** the printer loses power at any point of a lifecycle run, including before data it wrote reached storage, and starts again
- **THEN** Klipper starts with the configuration on disk, Valve Oil's macros load wherever `printer.cfg` includes them, Moonraker starts, and the touchscreen shows the VO screen, or QIDI's app on a printer without it
- **AND** saved variables, the `SAVE_CONFIG` block, the operator's own config files and links, and Box slot data are kept
- **AND** the next install, update, uninstall, or restore finishes, or refuses naming a documented recovery that finishes

#### Scenario: Power is cut while a release is put in place
- **WHEN** an automatic update, Update now, `install-latest.sh`, the USB launcher, or an install from another folder is putting a release in `~/valve-oil` and the printer loses power
- **THEN** `~/valve-oil` holds the earlier release or the new one, whole, after the printer starts again
- **AND** the update check, Update now, install, and uninstall run from it as before

#### Scenario: A command fails partway
- **WHEN** a command a lifecycle run starts fails
- **THEN** the run ends with the printer starting as above, and reports what it left undone

### Requirement: Uninstall after a restore undoes the host changes
Before `restore.sh` puts back a backup, it SHALL keep Valve Oil's record of host changes outside the config folder. An uninstall that finds no installed Valve Oil configuration SHALL still undo every host change that record or Valve Oil's leftovers show, rather than report nothing to uninstall. Uninstall SHALL leave only what the install docs say it keeps.

#### Scenario: Uninstall after restoring a before-install backup
- **WHEN** the operator restores a `vo-before-install-...zip` backup and then runs uninstall
- **THEN** uninstall undoes Valve Oil's OS changes, services, programs, and Klipper selection, and the printer matches one Valve Oil was never installed on, except what uninstall documents it keeps

#### Scenario: Uninstall cut before it finished
- **WHEN** a power cut or a failed step stops an uninstall after it removed Valve Oil's installed state
- **THEN** the next uninstall finishes the rest
