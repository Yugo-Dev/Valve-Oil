# valve-oil-ui Specification

## Purpose

Valve Oil UI's Home, files and history, heater controls, connection to the printer, and how it is built and served.

## Requirements

### Requirement: Package-built Valve Oil UI
Normal install and update SHALL serve the package's Valve Oil UI build as the Fluidd nginx site's root page and at `/valve-oil/`, with the package Fluidd at `/fluidd/`, independently of optional OS optimization policy. The release bundle builder SHALL build it from the repository's `ui/` source for the package version and pin the archive's checksum in the bundled manifest; the installer verifies, extracts, marks, replaces, and removes it under the same rules as the package-built Fluidd.

#### Scenario: The release bundle carries a pinned build
- **WHEN** the release bundle is built
- **THEN** the builder builds Valve Oil UI from source with the package version, archives it with sorted entries and fixed timestamps and permissions, and records the archive's checksum in the bundled manifest
- **AND** the bundle build fails when Node.js or npm is unavailable or the UI build fails

#### Scenario: The build is the site's root page
- **WHEN** install or update runs with the build in the package, the build directory free or package-owned, and a recognized Fluidd nginx site that serves the package Fluidd
- **THEN** the build is extracted, verified against the pinned checksum, and marked as package-owned before the nginx site serves it, in the same guarded change as the package Fluidd and printer-screen route
- **AND** the site's root and `/valve-oil/` serve the build's files, `/valve-oil` redirects to `/valve-oil/`, and the build's page and `version.json` are served with caching disabled at both
- **AND** `/fluidd/` serves the package Fluidd with its page uncached, and `/fluidd` redirects to `/fluidd/`
- **AND** a site an earlier package version patched to serve the package Fluidd at its root, with or without Valve Oil UI at `/valve-oil/`, is updated in place to the same site an install makes

#### Scenario: Content-named files stay in browsers
- **WHEN** a browser requests a file in Valve Oil UI's `assets/` folder at the root or `/valve-oil/`, or in the package Fluidd's at `/fluidd/`
- **THEN** a file the build has is served with a one-year immutable cache
- **AND** a file the build doesn't have is answered as not found, never with a page

#### Scenario: A release that doesn't change Valve Oil UI
- **WHEN** a release's Valve Oil UI source is unchanged apart from the package version
- **THEN** its build names every file in `assets/` as the previous build did, so browsers keep them

#### Scenario: A tab left open across an update
- **WHEN** a Valve Oil UI tab loaded before an update opens a screen whose files the new build no longer has
- **THEN** the tab reloads onto the new build, at most once for each version
- **AND** when reloading can't help, that screen says it couldn't be shown and offers Reload, and the rest of the page keeps working

#### Scenario: A browser that kept Fluidd's service worker reaches Valve Oil UI
- **WHEN** a browser that registered Fluidd's service worker at the site's root opens the root after update
- **THEN** that service worker is replaced by one that unregisters itself and reloads the pages it controlled, so the tab shows Valve Oil UI without a manual reload or clearing site data

#### Scenario: Nginx never serves a directory the package does not own
- **WHEN** the package has no Valve Oil UI build, or the build directory is not the current package build
- **THEN** the nginx site serves the package Fluidd at its root and has no Valve Oil UI or `/fluidd/` routes, and routes added by an earlier run are removed in place
- **AND** an existing directory without the package marker is left unchanged and the outcome is recorded without failing other host operations

#### Scenario: Restoration removes Valve Oil UI
- **WHEN** uninstall runs
- **THEN** the unchanged nginx site is restored before the build is removed
- **AND** the build is removed only while it carries the package marker and nginx no longer serves it; otherwise it is preserved and reported

### Requirement: Valve Oil UI reads Valve Oil's status only as often as it changes
Valve Oil UI SHALL read Valve Oil's status for Settings' Valve Oil row and for About once when they open. It SHALL poll it for Settings → Touchscreen every 30 seconds and when a print starts or ends, for the Updates screen every 10 seconds, and every 2 seconds while an update or another job runs. The printer's clock SHALL come with each status answer and be read on its own only when it is a minute old and the tab is shown.

#### Scenario: Settings left open during a print
- **WHEN** an operator leaves Settings → General open in a browser tab for an hour of printing
- **THEN** the page reads Valve Oil's status once, when Settings opened, plus once for each change in Valve Oil's printer warnings

#### Scenario: A print ends with Settings → Touchscreen open
- **WHEN** a print ends while Settings → Touchscreen is shown
- **THEN** the page reads the status at once, and the switch is offered again as soon as the printer allows it

### Requirement: Settings' camera stills follow the link
Camera stills in Settings SHALL be asked for one at a time, each after the last has loaded or failed and no sooner than the camera's pace, and not while the tab is hidden. A still that failed SHALL be tried again.

#### Scenario: The camera form on a slow link
- **WHEN** an operator previews an adaptive camera in the camera form over a link slower than the camera's frame rate
- **THEN** the preview shows each still whole, as fast as the link carries them, and asks for no still while another is on its way

### Requirement: Files and history follow the printer's notices
Valve Oil UI SHALL read the G-code file list and the recent print history once while connected and keep them current from Moonraker's file and history notices, without reading them again when Home, Files, or History opens. It SHALL read a list again for a change a notice doesn't describe, at most once a second and only while a screen shows the list, and once after a reconnect.

#### Scenario: Upload
- **WHEN** a file is uploaded while Home shows recent files
- **THEN** it appears on Home, and Valve Oil UI asks Moonraker for that file's metadata only

#### Scenario: New folder
- **WHEN** a USB drive is mounted as a folder in the G-code folder while Files is open
- **THEN** Valve Oil UI reads the file list again and shows the drive's files

### Requirement: File metadata is asked for once per version
Valve Oil UI SHALL ask Moonraker for a file's metadata only when its row comes near the screen and no metadata for the file's current version is kept. A file Moonraker has no metadata for SHALL be asked for again only after the next change in the G-code folder or after 2 minutes. A failed request SHALL NOT be kept.

#### Scenario: Long folder
- **WHEN** Files opens a folder of 2000 files
- **THEN** only the rows near the screen ask for metadata, and more as the list scrolls

### Requirement: Thumbnails follow the file's version
Thumbnails and the G-code preview's download SHALL be requested so the browser keeps them until the file changes. A file uploaded again under the same name SHALL show its new thumbnail.

#### Scenario: Re-upload
- **WHEN** a file is uploaded again with a different picture
- **THEN** Home and Files show the new thumbnail without a page reload

### Requirement: Search shows every match
A search in Files SHALL list every matching file in the chosen sort order.

#### Scenario: Many matches
- **WHEN** a search matches more than 300 files and the list is sorted newest first
- **THEN** the newest matching file is first and every match can be scrolled to

### Requirement: The preview asks before loading a large file
The G-code preview screen SHALL wait for a tap before loading a file larger than 200 MB on a device with 8 GB of memory or more, 100 MB with 4 GB, and 50 MB with less or on a touch device that doesn't report its memory. Home's layer preview SHALL wait for a tap above 25 MB. For a sliced 3MF the limit SHALL apply to the G-code inside it as well as to the file, and the preview SHALL read no moves from G-code above the limit until tapped.

#### Scenario: Large file on a phone
- **WHEN** a phone opens the preview of a 120 MB file
- **THEN** the screen shows the file's size and a Load button, and loads the file when tapped

#### Scenario: A small 3MF holding large G-code
- **WHEN** Home shows the layers of a 20 MB 3MF whose G-code is 130 MB
- **THEN** Home shows the G-code's size and a Load button instead of the layers, and loads them when tapped

### Requirement: Zips made during a print are stored
A zip of several files made while a print runs or is paused SHALL store the files without compressing them, so Moonraker spends less CPU beside the print.

#### Scenario: Download during a print
- **WHEN** an operator downloads three files as a zip during a print
- **THEN** the zip holds the three files uncompressed

### Requirement: Home actions contain their complete labels

Home's action buttons SHALL display their complete localized labels within their own buttons without overlapping adjacent controls. Labels or action rows that cannot fit SHALL wrap within the card instead of being clipped, abbreviated, or reduced in font size. At a fixed card width, homing, motor-state and no-homing-toggle changes SHALL NOT move or resize the step column, jog wheel or Z controls.

#### Scenario: Unequal labels in a narrow print card

- **WHEN** a printing, paused, or resuming job is displayed in a card too narrow for all action labels on one row
- **THEN** each action and its label remain inside the card and its own button
- **AND** actions wrap in their reading order
- **AND** Pause pauses the print, Resume continues a paused print, Resume is disabled while resuming, and Tune opens the print controls
- **AND** tapping Cancel asks for confirmation, while holding it cancels the print

#### Scenario: Sufficient width for a single action row

- **WHEN** the current-print card can accommodate all action labels and spacing on one row
- **THEN** the actions occupy one row with their complete labels visible

#### Scenario: Long movement labels

- **WHEN** the operator opens Home's movement controls on a phone or touchscreen with long localized action labels
- **THEN** every label is fully readable inside its button, with words on separate lines where needed
- **AND** the buttons, jog wheel and Z controls remain inside the card without overlapping

#### Scenario: Homing or motor state changes

- **WHEN** homing completes, motors are switched off, or the operator toggles movement without homing at a fixed card width
- **THEN** the step column, jog wheel and Z controls keep their position and size
- **AND** every visible action label remains fully readable inside its button

### Requirement: Fan status updates preserve the control layout

In Home's expanded Fans and lights card, the Fans tab SHALL show the shutdown action whenever controllable fans exist, disabling it when none are running. The action SHALL sit beside the title when space permits. The tab selector SHALL sit on its own row below the switch and light power pills, directly above the panes it chooses between. Narrower layouts SHALL keep all controls and labels contained.

#### Scenario: A controllable fan starts or stops

- **WHEN** fan status changes between all controllable fans stopped and at least one running, at a fixed card width
- **THEN** only the shutdown action's enabled state changes, without moving or resizing the title, action, or tab selector
- **AND** activating the enabled action retains the existing fan shutdown commands

#### Scenario: Light controls or a folded phone card

- **WHEN** the operator selects Light control or folds the card on a phone
- **THEN** the fan shutdown action is not shown
- **AND** switching tabs does not change the title row's height
- **AND** the existing tab selection and folding behavior is preserved

### Requirement: Home's print card shows the print start's stages
While a print start runs, Home's print card SHALL list the start's stages as the printer reports them, in order, with those done ticked, the current one marked, and the ones to come plain, in place of the print's progress, and SHALL say the print is starting. Heating stages SHALL show their targets, loading filament the Box slot, and the bed mesh the saved mesh or that it is adaptive. The card SHALL keep its print actions during the start and SHALL show the progress again once the start ends.

#### Scenario: Start under way
- **WHEN** a print started from any UI is in its start
- **THEN** the card lists the stages with the current one marked, and Pause, Tune, and Cancel work as during the print

#### Scenario: Start ends
- **WHEN** the start ends and the print begins, or the print is cancelled or fails
- **THEN** the card shows no stages

### Requirement: Box slot actions fit where the filament is
VO UI's Box card SHALL show a Box slot's Unload and Eject while its filament is at the toolhead, its Load and Eject while its filament is at the slot, Cut only for the filament at the toolhead, and none of them for an empty slot. A Tangled slot SHALL show that it's Tangled, what to do, and Clear Tangled, and SHALL NOT show Load. With no Box, the external spool SHALL show Load or Unload as the toolhead's filament sensor reads, and both when the sensor reads nothing.

#### Scenario: Filament waiting at its slot
- **WHEN** an operator selects a slot whose filament is at the slot and not loaded
- **THEN** the card shows Load and Eject, and no Unload or Cut

#### Scenario: Filament at the toolhead
- **WHEN** an operator selects the slot whose filament is loaded to the toolhead
- **THEN** the card shows Unload, Eject, and Cut, and no Load

#### Scenario: A Tangled slot
- **WHEN** an operator selects a Tangled slot whose filament is at the slot
- **THEN** the card shows Tangled, Eject, and Clear Tangled, and no Load
- **AND** Clear Tangled clears the mark, and Load shows again

### Requirement: The external spool shows as not loaded away from the toolhead
VO UI's Box card and External spool card, and the VO screen's Box tab, SHALL show the external spool as not loaded, with an empty spool and its saved filament dimmed, while the printer reports that the external spool's filament isn't at the toolhead. They SHALL show it as before while it is loaded, and while the toolhead's filament sensor reads nothing.

#### Scenario: A Box slot is loaded
- **WHEN** a Box slot feeds the toolhead
- **THEN** the external spool reads not loaded, with an empty spool and its saved filament dimmed

#### Scenario: The external spool is loaded
- **WHEN** the external spool's filament is at the toolhead
- **THEN** it shows its filament's color and name as loaded

### Requirement: Use QIDI Box is switched on the Box card
VO UI's Box card and the VO screen's Box tab SHALL show whether Use QIDI Box is on and SHALL switch it for every later print, whichever client starts it. The switch SHALL be offered only while a Box is attached and Klipper is ready, and SHALL be disabled while a print is running or paused. VO UI's Box settings dialog SHALL NOT list it.

#### Scenario: Turned off for the external spool
- **WHEN** an operator turns Use QIDI Box off on the Box card while the printer is idle
- **THEN** later prints, including prints sent from a slicer, print from the external spool until it is turned back on

#### Scenario: During a print
- **WHEN** a print is running or paused
- **THEN** the switch shows the current setting and can't be changed

#### Scenario: Box slots while Use QIDI Box is off
- **WHEN** Use QIDI Box is off
- **THEN** VO UI's Box card and the VO screen's Box tab show no Load for any Box slot, and still show Unload and Eject where the slot's filament allows them

#### Scenario: Either UI shows the same setting
- **WHEN** Use QIDI Box changes from any client
- **THEN** VO UI's Box card and the VO screen's Box tab both show the new setting

### Requirement: The camera streams only while seen
Valve Oil UI's cameras on Home and on Tune, and the camera form's preview in Settings, SHALL stream only while the browser tab is shown and the camera is on screen or about to scroll onto it, and SHALL end their stream when they leave the page or the form closes. A camera that comes back into view SHALL start streaming again on its own, asking for its stream once. Until Valve Oil UI knows the printer's cameras, Home SHALL show neither a camera nor the print's layers in the camera card's place.

#### Scenario: Tab hidden or camera scrolled away
- **WHEN** the operator switches to another tab, or scrolls the camera off screen
- **THEN** the printer stops sending that camera's stream to the page
- **AND** coming back shows the live camera again without a reload

#### Scenario: Leaving Home
- **WHEN** the operator opens another screen
- **THEN** Home's camera stream ends

#### Scenario: Closing the camera form
- **WHEN** the operator closes the camera form in Settings → Cameras
- **THEN** the printer stops sending the form's preview stream

### Requirement: Adaptive cameras show stills at their FPS target
Home and Tune SHALL show a camera whose stream type is adaptive as stills at its FPS target, or at its target when not in focus while the page doesn't have focus, as the camera form's preview does, and SHALL open no stream for it.

#### Scenario: An adaptive camera
- **WHEN** Home shows a camera whose stream type is adaptive with an FPS target of 3
- **THEN** the page asks for 3 stills a second and opens no stream

### Requirement: The light effect preview holds still during a print
Home's Fans and lights card SHALL animate its light effect previews only while the Light control tab is shown and on screen, and SHALL hold them still while a print is running or paused. Outside prints the previews SHALL move as the effects do, updating no more than 15 times a second. A preview that isn't animating SHALL draw once and then do no further animation or style work. When the browser asks for reduced motion, every preview SHALL stay still.

#### Scenario: A print starts
- **WHEN** a print starts with the Light control tab shown
- **THEN** the previews stop moving and the real light carries on with its effect

#### Scenario: Between prints
- **WHEN** no print is running or paused and the Light control tab is shown
- **THEN** the previews move at the effect's speed, color, brightness, and direction
- **AND** they update no more than 15 times a second

#### Scenario: Fans is the shown tab
- **WHEN** the operator leaves the Fans control tab shown for five seconds
- **THEN** the hidden light previews do not change their cells' styles or keep an animation loop running
- **AND** the card and the cards around it keep the same size and position

#### Scenario: Reduced motion is requested
- **WHEN** the browser reports `prefers-reduced-motion: reduce`
- **THEN** every light preview stays still on either tab
- **AND** the light controls and printer commands are unchanged

### Requirement: Quick input on steppers and sliders is kept
Valve Oil UI's − and + steppers SHALL step each click from the value the previous click asked for, show it at once, and send one change once the clicks stop. A slider SHALL keep the value being dragged, or set with arrow keys, when the printer reports a new value meanwhile, and SHALL send it when the drag or the keys end. A jog made before the printer reports the previous one SHALL be limited to the axis travel from where the previous jog went.

#### Scenario: Three quick clicks on a heater target
- **WHEN** the operator clicks + three times within a second on a nozzle target of 200 °C with 5 °C steps
- **THEN** the target shows 215 °C and the printer is set to 215 °C

#### Scenario: A print changes the fan mid-drag
- **WHEN** the operator drags the part fan's slider and the print changes the fan's speed before the release
- **THEN** the thumb stays where it is dragged and the release sets the fan to it

#### Scenario: Two quick jogs at the end of travel
- **WHEN** the operator jogs X by 25 mm twice within a second, ending past the axis maximum
- **THEN** the second jog stops at the axis maximum, or says the toolhead is at the end of travel, instead of failing as out of range

### Requirement: Home says why the print paused
While `vo_load_alert` reports a pause reason other than `box_runout` or `spool_choice`, Valve Oil UI's Home SHALL show, on the print card above the progress, why the print paused and what to do, with Resume.

#### Scenario: External spool runout
- **WHEN** the reason is `external_runout`
- **THEN** the card says the external spool ran out at the toolhead and to load filament before resuming

#### Scenario: A Box step failed
- **WHEN** the reason is `box_step`
- **THEN** the card names the Box step and shows the Box's last error when there is one

#### Scenario: The operator's own pause
- **WHEN** no reason is reported
- **THEN** no card shows

### Requirement: Home marks a print the step-loss monitor cancelled
Between prints, Valve Oil UI's Home SHALL say the last print was auto-cancelled when the step-loss monitor cancelled it at its start, as the VO screen's Home does, until another print starts.

#### Scenario: Last print cancelled for lost steps
- **WHEN** a motor loses steps during preparation, the printer cancels the job, and Valve Oil UI's Home shows it as the last print
- **THEN** Home says the last print was auto-cancelled

#### Scenario: Operator's cancel
- **WHEN** the last print was cancelled by the operator
- **THEN** Home says it was cancelled

### Requirement: Runout choices on Home
Valve Oil UI's Home SHALL list the sources a runout can continue from, as `VO_RUNOUT_CONTINUE` accepts them: the matching Box slots, the one the runout setting would pick first and marked Suggested, and the external spool after a Box slot runout. It SHALL show for an external spool runout when a Box is connected, and say before a Box slot is chosen that it loads through the hub.

#### Scenario: External runout with a Box
- **WHEN** the external spool runs out with a Box connected
- **THEN** the runout screen lists the matching Box slots instead of the pause card

#### Scenario: Resume after a Box slot runout
- **WHEN** a Box slot runs out
- **THEN** the job card's Resume, which tries that slot again, shows only while the slot has filament at its inlet and isn't already offered as a new spool
- **AND** each choice's text wraps inside its button

### Requirement: Every brand and filament of a type is shown
VO UI's filament and spool tag dialogs SHALL show every brand making the chosen type, Generic first and the rest A to Z, and every filament that brand makes of the type. Each filament SHALL be named without the brand and type already chosen. Neither row SHALL hide choices behind More.

#### Scenario: Brands for PLA
- **WHEN** PLA is the chosen type
- **THEN** the brands read Generic, then Anycubic, Bambu, Creality, Elegoo, HATCHBOX, Overture, Polymaker, and QIDI

#### Scenario: Filaments named by what sets them apart
- **WHEN** QIDI and PLA are chosen
- **THEN** every QIDI PLA filament is offered, as Basic, Matte Basic, Rapido, and so on, and the dialog's heading names the whole filament, QIDI PLA Matte Basic

### Requirement: Same as copies another slot
VO UI's filament dialog SHALL offer Same as, listing every other Box slot holding filament and the external spool when it has a saved filament, each with its slot, filament, and color. Picking one SHALL set the edited slot's filament and color to that slot's, saved only when the operator saves. The list SHALL scroll sideways when it doesn't fit.

#### Scenario: Running one spool into the next
- **WHEN** an operator edits slot 1B, picks 1A under Same as, and saves
- **THEN** 1B holds 1A's filament and color, and on firmware without the database also 1A's vendor

#### Scenario: Four Boxes
- **WHEN** four Boxes and the external spool hold filament
- **THEN** Same as lists all of them except the edited slot, and the operator can scroll to each

### Requirement: Colors in use are shown first
VO UI's filament dialog SHALL show the colors of every slot holding filament, including the edited slot and the external spool, ahead of the palette, each color once with the slots holding it. Picking one SHALL set that exact color.

#### Scenario: Two slots share a color
- **WHEN** slots 2B and 3B both hold black filament
- **THEN** In use shows one black swatch labeled 2B and 3B

#### Scenario: A color not in the palette
- **WHEN** a slot holds a color outside the palette, such as one read from a spool tag
- **THEN** that color is offered under In use and picking it sets it unchanged

### Requirement: Named filament colors
With QIDI's filament database, VO UI SHALL offer 36 filament colors, each with a name in the interface language, and a custom color. The dialog SHALL name the chosen color, or give its hex code when it is custom. A saved color that isn't one of the 36 SHALL stay saved until the operator picks another.

#### Scenario: A palette color is chosen
- **WHEN** an operator picks the palette's dark gray
- **THEN** the dialog names it Charcoal

#### Scenario: A slot saved with a removed color
- **WHEN** a slot holds a color the palette no longer has, such as the earlier palette's off-white
- **THEN** the dialog shows it as a custom color with its hex code, and saving without changing the color leaves it as it was

### Requirement: A Box step heating the nozzle shows the nozzle's temperature
While a QIDI Box step heats the nozzle for a load, unload, or eject, VO UI's Box card and External spool card and the VO screen's Box tab SHALL show the nozzle's live temperature and target beside the step's text, and the step's text SHALL then leave the target out. With no target set, they SHALL show the temperature alone. A failed heat step SHALL show its text with the target and no reading.

#### Scenario: Heating for a load
- **WHEN** an operator loads a Box slot or the external spool and the Box heats the nozzle to 240 °C
- **THEN** the step reads `Heating nozzle for 1C`, or `for the external spool`, beside the nozzle's temperature and target, such as `187 / 240 °C`, which rises as the nozzle heats

#### Scenario: Heat step fails
- **WHEN** the heat step fails and waits for Retry or Stop
- **THEN** the step reads `Heating nozzle to 240 °C for 1C failed` with no reading

### Requirement: A Box's heat limit follows every slot with filament
Valve Oil UI and the VO screen SHALL limit a QIDI Box's heater target to the lowest Box maximum among that Box's slots with filament present, and to no more than the heater's own configured limit. A slot counts whether or not its filament is loaded to the toolhead. A slot with a Box maximum of 0 SHALL hold the limit at 0. The heater's dialog SHALL name the slots that set the limit.

#### Scenario: An unloaded spool limits the Box
- **WHEN** a Box holds a loaded PETG spool with a Box maximum of 65 °C and an unloaded PLA spool with a Box maximum of 45 °C
- **THEN** the Box's heater can be set to at most 45 °C, and its dialog names the PLA spool's slot

#### Scenario: A Box maximum of 0 locks the heater
- **WHEN** a slot with filament present has a Box maximum of 0
- **THEN** the Box's heater can't be set above 0, and its dialog names that slot

#### Scenario: Empty slots don't limit the Box
- **WHEN** the only slots with a lower Box maximum have no filament present
- **THEN** the limit comes from the slots with filament present, or from the heater's configured limit when none has a Box maximum

### Requirement: Heater targets stay within the printer's advertised maximums
Valve Oil UI, its temperature presets, and the VO screen SHALL keep the nozzle's, bed's, and chamber's targets within the temperatures QIDI advertises for the printer (`installer/klipper/printers/<printer>/printer_profile.cfg`) and the heater's Klipper limits. Klipper holds targets from G-code and the console to the same maximums (klipper spec, Heater targets stay within the printer's limits).

#### Scenario: Highest bed and chamber targets
- **WHEN** an operator raises the bed's and chamber's targets on a Max 4, whose Klipper limits are 125 °C and 68 °C
- **THEN** the bed goes no higher than 120 °C and the chamber no higher than 65 °C

#### Scenario: A preset above the limit
- **WHEN** an operator enters a 125 °C bed in a preset on a Max 4
- **THEN** the preset can't be saved until the bed is at most 120 °C
- **AND** a preset saved before with a 125 °C bed heats the bed to 120 °C, applied from Valve Oil UI or heated unchanged from the VO screen's Preheat

### Requirement: Heater target − and + step through fixed stops

Every − and + for a heater's target in Valve Oil UI SHALL step through off, the lowest target the heater accepts, every multiple of the step above that and below the highest target, and the highest target. A target between stops SHALL go to the next stop each way. + from off SHALL go to the heater's usual first target, kept within its range. − SHALL be disabled at off and + at the highest target. A Box heater's highest target SHALL be its loaded-filament limit.

#### Scenario: At the highest target

- **WHEN** a heater's lowest target is 30 °C and its highest is 68 °C, the step is 5, its target is 65 °C, and an operator touches + and then −
- **THEN** the target becomes 68 °C and then 65 °C
- **AND** + is disabled at 68 °C

#### Scenario: A target between stops

- **WHEN** a macro set the same heater's target to 66 °C
- **THEN** − sets 65 °C and + sets 68 °C

#### Scenario: Off and the lowest target

- **WHEN** the heater's target is 30 °C, or it is off
- **THEN** − from 30 °C turns it off, and − is disabled while it is off
- **AND** + from off sets the heater's usual first target, raised to 30 °C or lowered to 68 °C when it is outside the range

#### Scenario: A heater its Box filaments lock

- **WHEN** a Box heater's loaded filaments allow no heating
- **THEN** + is disabled, and − is disabled while the heater is off and turns it off while it heats

### Requirement: Hidden tabs follow the printer with a slim subscription
A Valve Oil UI tab hidden for 60 s SHALL subscribe only to what a hidden tab shows or reacts to: the print's state, file and progress, Valve Oil's printer warnings and update state, and the pause, runout, external spool question, Box failure, and probe offset notices. It SHALL keep its websocket open, with console lines and Moonraker's notifications.

#### Scenario: Tab left in the background during a print
- **WHEN** a tab showing Home is hidden for more than a minute while a print runs and the print pauses
- **THEN** the pause's notice shows when the tab is shown

### Requirement: Hidden tabs come back without reloading
When a tab with the slim subscription is shown again, it SHALL subscribe to everything at once and show the full answer, without reconnecting and without leaving the screen it was on.

#### Scenario: Back to the tab
- **WHEN** the tab is shown again
- **THEN** it shows the printer's current state within one answer from Moonraker, on the same screen, with Klipper shown as ready throughout

### Requirement: The tab title follows the print in the background
While a tab is hidden, its title's print state and percentage SHALL keep following the print.

#### Scenario: Title of a hidden tab
- **WHEN** a print moves from 40% to 41% while the tab is hidden
- **THEN** the tab's title shows 41%

### Requirement: Temperature history covers hidden time
Valve Oil UI's temperature charts SHALL NOT draw readings it didn't take. When a tab is shown after it missed samples, it SHALL replace its temperature history with Moonraker's.

#### Scenario: Heating while hidden
- **WHEN** the bed heats from 25 °C to 60 °C while the tab is hidden for five minutes
- **THEN** the chart shows the rise once the tab is shown, not a flat line

### Requirement: A dead connection is noticed and replaced
Valve Oil UI SHALL treat a websocket that has carried nothing for 10 s and doesn't answer within 5 s more as lost, and connect again. Attempts after a loss SHALL be spread so tabs don't reconnect in step, and a page shown again or a browser back online SHALL try at once.

#### Scenario: Printer loses power without closing the connection
- **WHEN** the printer stops answering without closing the websocket
- **THEN** within 20 s the top bar shows Offline

#### Scenario: Phone unlocked
- **WHEN** a phone is unlocked with the page open after its connection dropped while locked
- **THEN** the page connects again at once

### Requirement: Screens stay through a dropped connection
After a connection that was open drops, the screens SHALL keep the printer's last state under a notice that the printer can't be reached, until the connection is back.

#### Scenario: Wi-Fi blip
- **WHEN** the connection drops for a few seconds while Home shows the camera and a dialog is open
- **THEN** Home, the camera and the dialog stay, the notice shows until the connection is back, and then the values update

### Requirement: Box slot actions for slots a print doesn't use
While a print is printing, VO UI's Box card SHALL offer editing the filament and Eject for a Box slot with filament that isn't among the slots Valve Oil reports the print uses or may switch to, isn't loaded, and isn't at the hub. Eject SHALL send `VO_BOX_SLOT_EJECT`, and SHALL be unavailable while that slot moves, a vendor Box task runs, or a tool change is under way.

#### Scenario: A slot the print doesn't use, while printing
- **WHEN** an operator selects, while a print is printing, a slot with filament the print doesn't use or switch to
- **THEN** the card offers editing its filament and Eject, and Eject ejects it while the print runs on

#### Scenario: A slot the print uses, while printing
- **WHEN** an operator selects, while a print is printing, a slot the print uses or may switch to
- **THEN** the card offers no Eject and no filament editing

### Requirement: Only Home offers two independently editable views
Valve Oil UI SHALL offer layout editing only on Home. Normal SHALL start with the familiar arrangement. Switching between Normal and Compact or resetting one SHALL NOT erase changes in the other or change any other page.

#### Scenario: Visit another page after editing Home
- **WHEN** an operator saves a different Home, then visits Files, Filaments with a Box, Control, Console, Tune, History, System, Settings or Updates
- **THEN** each page still offers its own tools without Home's layout controls, shortcuts or display limits
- **AND** returning to Home shows the saved view

#### Scenario: Follow a link into a tool
- **WHEN** an operator follows a direct link to a file preview, configuration editor, settings section or available tool tab and uses Back and Forward
- **THEN** each destination opens the requested item or section and the operator can return without losing the selected Home view

#### Scenario: Check an update during reconnection
- **WHEN** an operator opens Updates while the printer connection is down
- **THEN** the operator can see the available update progress or reconnection status without waiting for Home or opening its editor

#### Scenario: An operator chooses a starting point
- **WHEN** an operator opens Home for the first time and then chooses Compact
- **THEN** Home starts with the familiar arrangement for that screen size, then puts the job and temperatures first and offers Macros and Console as tabs

#### Scenario: Choose a view or start editing
- **WHEN** an operator opens Home outside Edit
- **THEN** the top bar offers a Home view menu with Normal, Compact and, when editing can start, Edit Home
- **AND** Home's cards start directly below the top bar, with no row of layout controls above them

#### Scenario: Leave the first edit without making a change
- **WHEN** an operator enters and exits Edit on a fresh or reset Normal view
- **THEN** the cards keep their order, folds and proportions at that screen size without restarting a visible camera

#### Scenario: Restore one view
- **WHEN** an operator customizes both views, resets Compact, saves and reloads
- **THEN** Compact opens with its original widgets and placement, and switching to Normal restores the operator's changes there

### Requirement: Home panels can be arranged and fitted
Home SHALL let operators move and resize panels, and fit a panel to its contents without overlapping or losing controls. Operators SHALL be able to do this with a pointer, by touch without dragging and with the keyboard. Home SHALL choose the grid automatically in both views and SHALL NOT offer controls for column count or spacing.

#### Scenario: The available width changes
- **WHEN** the Home container reaches 600px or 1100px, or shrinks below either threshold
- **THEN** Home uses one track below 600px, six from 600px and twelve from 1100px, with equal track widths, 16px gaps and 64px edit rows
- **AND** resizing alone does not save a layout

#### Scenario: Normal on a wide screen
- **WHEN** Home shows Normal at twelve tracks
- **THEN** the last open card in each lane reaches the bottom of the tallest lane
- **AND** Macros and Console sit at the bottom of the fourth lane and Recent files takes the rows between Print and Macros, scrolling its list when the files don't fit

#### Scenario: Resize only Console
- **WHEN** an operator enters Edit with Console folded or expanded
- **THEN** the panel frames retain their current sizes and positions relative to the grid
- **WHEN** the operator resizes only Console into free space
- **THEN** only Console changes size and every other visible panel keeps its rectangle through Preview, Save, reload and the next Edit
- **AND** undo restores the starting arrangement and redo restores the resize without changing the fold choice

#### Scenario: Change one panel while another is folded
- **WHEN** an operator folds QIDI Box, resizes Recent files or changes its row count, saves, reloads and expands QIDI Box
- **THEN** QIDI Box grows to fit its contents and shrinks again when the contents get shorter
- **AND** a manual height on another card and gaps left by the operator survive these changes

#### Scenario: Change Console's display options, then fold it
- **WHEN** an operator changes Console's timestamps or line count, saves and later folds Console
- **THEN** Console's panel shrinks to its heading, because only a manual resize or an explicit fit fixes a panel's height
- **AND** a widget added in Edit grows and shrinks with its contents in the same way

#### Scenario: A placed widget becomes unavailable
- **WHEN** a saved layout places the camera or Spoolman above other cards and that widget becomes unavailable
- **THEN** the cards below it move up into its rows instead of leaving an empty gap
- **AND** the widget returns to its saved place when it is available again

#### Scenario: A camera frame arrives during editing
- **WHEN** the first frame changes the camera aspect ratio after Edit opens
- **THEN** the panel frames and resize handles stay where they were in Edit and Preview, even before the first gesture
- **AND** the frame does not create an edit or a saved size

#### Scenario: Rearrange several panels
- **WHEN** an operator selects several panels and moves them over another panel
- **THEN** Home previews the result, keeps the selected panels together and makes room for them, or leaves the whole arrangement unchanged if the move cannot fit
- **AND** one undo reverses the whole move and one redo restores it

#### Scenario: Change screen size
- **WHEN** an operator narrows Home, reorders panels on a phone and returns to a wide screen
- **THEN** the phone shows one column in the chosen order, the wide placement is preserved and neither view needs sideways page scrolling

#### Scenario: Fit a panel after a manual resize
- **WHEN** an operator chooses Fit to content
- **THEN** the panel grows or shrinks in height to fit its current content at the chosen width, including its title and tabs
- **AND** a long list stays scrollable at the height limit, and later readings do not undo a manual resize

### Requirement: Home widgets can be added, grouped and configured
Home SHALL let operators add missing widgets, remove optional ones individually or together, combine eligible panels into tabs and separate them again. A widget SHALL offer only its applicable display settings, with a reset that affects only that widget. Home's Console SHALL have the Console screen's controls, which are search, filters, Flip, Copy, Clear, and the command list, acting on the lines it shows.

#### Scenario: Remove and restore widgets
- **WHEN** an operator removes several optional panels and adds a missing widget back
- **THEN** it appears once in free space, is no longer offered for addition and has not lost its display choices
- **AND** removing a panel does not delete files, camera definitions, presets or printer configuration

#### Scenario: A selection contains a required widget
- **WHEN** an operator selects Print or Filament together with optional widgets
- **THEN** the operator can move them together but cannot remove them or combine them into tabs, and no part of the selection is silently changed

#### Scenario: Edit a widget within a panel
- **WHEN** an operator combines two panels, reorders the tabs, changes the number of recent files shown and splits the panel again
- **THEN** the new limit follows Recent files, the other widget keeps its settings and all files remain accessible in Files

#### Scenario: Settings depend on the widget
- **WHEN** an operator selects Console in a group and opens its settings
- **THEN** the operator can limit the messages shown on Home without changing the full Console
- **AND** a widget without display choices offers no empty settings form

#### Scenario: Home's Console has the Console screen's controls
- **WHEN** an operator flips Home's Console so the newest line is on top, searches it, and copies its lines
- **THEN** the Console screen is flipped too, and the copy holds only the matching lines Home shows

#### Scenario: Equipment changes
- **WHEN** an integration becomes unavailable and later returns
- **THEN** Home restores its widget in the chosen place unless the operator removed it, without creating a duplicate or offering commands for unavailable equipment

### Requirement: Home edits are reversible and local
Home SHALL keep edits in a draft until Save. Cancel SHALL restore the last saved view. A save SHALL affect only this browser at this printer address and SHALL report a failure rather than claim success.

#### Scenario: Abandon a change
- **WHEN** an operator moves a panel, removes a widget and cancels editing
- **THEN** the previous positions, widgets, groups and display choices return together

#### Scenario: Arrange a card without changing another card's settings
- **WHEN** an operator enters Edit, drags a card or resizes it from its bottom-right corner
- **THEN** the panels and dashed empty cells share the same grid, the proposed bounds snap to it and only the inert content behind the controls is blurred
- **AND** opening a widget's settings affects only that widget, even with multiple panels selected
- **AND** the toolbar offers view reset directly, outside selection-wide actions

#### Scenario: Browser storage fails
- **WHEN** the browser refuses a save
- **THEN** the operator can retry or cancel without losing the previous saved view

#### Scenario: Another tab saves first
- **WHEN** a draft is based on a view that another tab has since changed
- **THEN** saving offers a choice between loading the newer change and explicitly replacing it

#### Scenario: Stored layout cannot be used
- **WHEN** Home cannot recognize a stored arrangement
- **THEN** Home opens the affected view with its built-in arrangement, or Normal if the choice is unreadable, and the operator can reset it without losing a valid other view or unrelated preferences

### Requirement: Arranging Home cannot operate the printer or hide recovery
Home SHALL keep the job and applicable filament controls reachable outside tab groups. Editing gestures SHALL NOT send commands or start uploads. Warnings, connection status and emergency stop SHALL remain independent of the editor.

#### Scenario: Interact with a control during editing
- **WHEN** an operator selects, drags or resizes a panel over a heater, jog control, macro, upload target or print action
- **THEN** only the arrangement can change, and leaving edit mode restores the existing controls, restrictions and confirmations

#### Scenario: Edit or preview the layout
- **WHEN** an operator edits or previews Home while the printer is idle or printing
- **THEN** the toolbar offers no shortcut to print controls

#### Scenario: A print needs attention
- **WHEN** a print starts or pauses, filament runs out, a spool choice is needed or power-loss recovery is offered during editing
- **THEN** Home suspends editing without saving, shows the current job or recovery offer and gives access to the applicable actions without requiring a layout decision
- **AND** the operator can resume the draft after the interruption or discard it

#### Scenario: Connection drops or a service restarts
- **WHEN** Klipper or Moonraker becomes unavailable during a print, a pause or between jobs and later reconnects
- **THEN** Home retains the arrangement, identifies stale status and keeps printer actions gated until ready
- **AND** the current state returns without replaying an action, losing the draft or resetting the view

### Requirement: The filament library on the Filaments page
VO UI's Filaments page SHALL open on every printer, with or without a Box, and SHALL list the filament library with each entry's origin: Valve Oil's, edited, or the operator's own. It SHALL edit every value of an entry, including Box and bed drying, add and delete the operator's own entries, and reset an edited entry. Deleting an entry a saved slot or the external spool uses SHALL be refused, naming them.

#### Scenario: Edited entry
- **WHEN** an operator opens an entry they edited
- **THEN** the page shows each value that differs from Valve Oil's beside Valve Oil's, and offers Reset

#### Scenario: New filament
- **WHEN** an operator adds a filament
- **THEN** it gets a free ID in QIDI's shape that no shipped entry uses, and every picker offers it at once

#### Scenario: Entry in use
- **WHEN** an operator deletes their own entry while Box slot 3 holds it
- **THEN** the entry stays, and the page says slot 3 uses it

#### Scenario: Migration report
- **WHEN** VO UI opens after the install that migrated QIDI's filament files
- **THEN** the Filaments page says how many filaments were imported and lists any clash or file it couldn't import, until the operator dismisses it

### Requirement: Box slot materials come from the filament library by family
VO UI's filament and spool tag dialogs SHALL offer the filament library's materials as families, and SHALL show the chosen family's types under it when it has more than one. Each support filament SHALL sit in the family it supports, and every nylon type in PA.

#### Scenario: A family with several types
- **WHEN** an operator picks PLA as the material
- **THEN** the dialog shows PLA's types, PLA, PLA-CF, PLA Aero, and Support, with PLA itself first, and picking one offers that type's brands
- **AND** picking a type keeps the brand when it makes that type, or else picks Generic, then QIDI, then the first brand that does

#### Scenario: A family with one type
- **WHEN** an operator picks a family with a single type, such as PVA
- **THEN** no types are shown and the dialog offers that type's brands

#### Scenario: The operator's own filament
- **WHEN** an operator has added a PETG filament under their own brand name
- **THEN** PETG's brands include that brand, and picking it offers the operator's filament

### Requirement: Drying filament on the bed from Home
Between prints, VO UI's Home and the VO screen's Home SHALL offer Dry. Dry SHALL let the operator pick a filament from the filament library, fill in its drying temperature and time, let either be changed, and ask for an empty bed before starting. Once the bed has moved, both SHALL say to put the spools on the bed. While the bed dries, both SHALL show the time left and Stop in place of Dry, Preheat, and Move.

#### Scenario: Filament picked
- **WHEN** an operator opens Dry and picks QIDI PLA Basic, whose drying values are 50 °C and 12 hours
- **THEN** Dry shows 50 °C and 12 hours, and starting it dries the bed at 50 °C for 12 hours

#### Scenario: Values changed before starting
- **WHEN** an operator picks a filament, then raises the time to 18 hours and starts
- **THEN** the dry runs for 18 hours at the filament's temperature

#### Scenario: Dry running
- **WHEN** the bed dries, whichever client started it
- **THEN** VO UI's Home and the VO screen's Home both show the time left and Stop, and neither offers Dry, Preheat, Move, or a print start

#### Scenario: Connection lost during a dry
- **WHEN** VO UI or the VO screen loses its connection to Moonraker or Klipper while the bed dries, then gets it back
- **THEN** the dry has carried on in Klipper, and Home shows its time left and Stop again

#### Scenario: During a print
- **WHEN** a print is printing or paused
- **THEN** neither Home offers Dry

### Requirement: A tangled spool on Home
After QIDI's Box code pauses a print for a tangled spool, Valve Oil UI's runout choices SHALL say the Box couldn't feed the slot and that continuing unloads it first. The job card's Resume SHALL name the slot the print resumes from: the tangled slot once its filament is freed, or a slot loaded during the pause.

#### Scenario: A tangled spool
- **WHEN** QIDI's Box code pauses the print because 1A's spool won't turn
- **THEN** the runout screen says the Box couldn't feed 1A, lists the matching slots without 1A or the external spool, and says continuing unloads 1A first
- **AND** Resume says to free 1A's filament and that the print then carries on from it

#### Scenario: Another slot loaded during the pause
- **WHEN** the operator loads 1B from the Box card during the pause
- **THEN** Resume says the print carries on from 1B

### Requirement: Operators add their own macros
Valve Oil UI SHALL let the operator add, edit, and delete their own Klipper macros, built from steps that show the G-code they send, or written as G-code with Jinja as in a `[gcode_macro]` section. A pasted `[gcode_macro]` section SHALL become the macro with its name, description, variables, and G-code. Leaving the editor with unsaved changes SHALL ask first.

#### Scenario: A macro built from steps
- **WHEN** an operator builds a macro from steps that runs each axis end to end and saves it
- **THEN** it can be run from Control and Home at once, and opening it again shows the same steps

#### Scenario: A macro the operator already has
- **WHEN** an operator pastes a `[gcode_macro]` section with variables and parameters into a new macro and saves it
- **THEN** it runs as it did in printer.cfg, and its parameters are offered on its button

#### Scenario: Leaving with unsaved changes
- **WHEN** an operator leaves the editor with changes not saved
- **THEN** Valve Oil UI asks first, and staying keeps the changes

### Requirement: The operator's macros load live and stay out of prints
The operator's macros SHALL be kept in `vo-user-macros.cfg` in the config folder, in Klipper config syntax, which installs and updates keep, and SHALL load without a Klipper restart. A macro Klipper can't load SHALL be left out with its error shown, and SHALL NOT stop Klipper or the other macros from loading. A name that is already a printer command SHALL NOT be taken. The macros SHALL be left out of Control and Home while a print runs or is paused.

#### Scenario: A macro with an error
- **WHEN** an operator saves a macro whose Jinja doesn't compile, or Klipper restarts with one in the file
- **THEN** Klipper starts and loads the other macros, and Control and the editor show the macro's error until it's fixed

#### Scenario: During a print
- **WHEN** a print is running or paused
- **THEN** the operator's macros, New macro, and saving are not offered

### Requirement: The print says when quiet hours slow it
While quiet hours slow a running print, Valve Oil UI's in-print Tune panel SHALL say so with the share of speed they run it at, and its Speed SHALL stay the operator's own M220 factor.

#### Scenario: A print at night
- **WHEN** quiet hours at 75% slow a print
- **THEN** the Tune panel says quiet hours slow this print to 75%, and Speed shows 100%
