# QIDI Box flow recovery for Valve Oil.
#
# Stopping a paused Box flow: QIDI's TaskQueueManager.stop() clears the flow,
# then sends M104 S0 with gcode.run_script(), which waits for Klipper's G-code
# lock. FLOW_STOP already holds that lock, so the command never returned and
# every later command queued behind it, with the nozzle left hot. While
# FLOW_STOP runs, the stop's scripts go through run_script_from_command
# instead; the multi_color_controller/flow_stop endpoint, which doesn't hold
# the lock, keeps run_script. Either way the nozzle is turned off after a stop
# only when no print is running or paused; a print keeps its heat for resume.
#
# A Box flow step that raises, such as a Box motor move ending with
# "Communication timeout during homing", escapes QIDI's flow runner and
# leaves the flow running, not paused, with the nozzle hot: FLOW_RETRY
# refuses it, and Fluidd shows a busy Box with no way out. Such a flow is
# paused on the failed step, as QIDI pauses a step that fails, before the
# error goes on to the command that ran it.
#
# Filament stranded between the Box hub and the toolhead: a load that reaches
# the hub but not the toolhead leaves the hub sensor occupied and the toolhead
# sensor empty. QIDI's unload then runs no steps and reports success, and its
# eject heats the nozzle and pulls back whichever slot last_load_slot names.
# For an idle printer, UNLOAD_FILAMENT_CONTROL and EJECT_FILAMENT_CONTROL of
# the hub's slot pull that slot back with vo_box_slot_jog's motion until
# the hub sensor clears, stopping if the slot's inlet sensor empties first.
# An unload then parks the filament in the Box and saves the slot state
# QIDI's own slot unload saves; an eject hands over to QIDI's eject, which now
# runs as its eject step alone. The hub's slot comes from
# vo_box_loaded_slot's record and last_load_slot, or is the only slot with
# filament at its inlet; anything else is refused with the reason. Whenever
# neither QIDI nor this module would move anything, the console says why.
#
# The external spool's unload with a Box attached: QIDI's unload decision
# reads the toolhead sensor, the Box hub sensor, and last_load_slot. With
# filament at the toolhead, the hub clear, and last_load_slot still naming a
# Box slot, as after filament from the external spool was fed by hand over a
# Box slot's load, it runs no flow and says `传感器状态错误，请先清理耗材。`
# ("sensor state error, clear the filament first"), so the external spool
# could only be pulled out by hand. Filament at the toolhead with the hub
# clear can't be the Box's, so outside a print UNLOAD_FILAMENT_CONTROL SLOT=16
# first saves last_load_slot as slot16, the external spool, and QIDI then
# runs its external-spool unload (heat, cut, pull back).
#
# The unload of a slot other than the one loaded: QIDI's Box unload pulls
# back the slot the command names, not last_load_slot (harness, 2026-12-11,
# every 01.01.07.x, 01.01.02.x and Q2 build). With slot 3's filament at the
# toolhead and the hub, UNLOAD_FILAMENT_CONTROL SLOT=16 looked up
# box_stepper slot16, which no Box has, and shut Klipper down after the cut
# (Q2 tester, 2026-12-11), and SLOT=1 would have turned slot 1's motor
# backward with slot 3's filament in the extruder. With filament at the
# toolhead and the hub and last_load_slot naming a connected Box slot, an
# unload of any other slot unloads that one and says so. The external
# spool's eject looks up the same missing stepper whatever the sensors say,
# so it's refused.
#
# Tool changes outside a print: T0-T15 call T_MANAGER, QIDI's print-time tool
# change, whose flow cuts, unloads, and loads without heating the nozzle.
# Outside a print, such as from Fluidd's tool buttons, it ran with the nozzle
# cooling and could end in QIDI's PAUSE, leaving the printer paused with no
# print. T_MANAGER now runs only while a print is running or paused; otherwise
# it says to load the slot instead.
#
# A tool change to a tool whose slot is on no connected Box, such as T4 with
# one Box, saves the tool and pauses with QDE_004_027, and the resume's
# TRY_RESUME_PRINT then looks the slot up and shuts Klipper down. Sent by the
# operator, or anything but the print file, during a print, it's refused
# before QIDI's code saves the tool.
#
# Box loads with Use QIDI Box off: QIDI's LOAD_FILAMENT_CONTROL of a Box
# slot ignores enable_box, so with the Box's tube taken off for the external
# spool a load from any client fed the slot's filament out of the hub
# (operator klippy.log, Plus 5, 2026-12-09, from Fluidd's Box card). While
# enable_box isn't 1, a Box slot's load is refused with how to turn the Box
# on; the external spool's load, and every unload and eject, run as before,
# so a slot loaded before the switch went off still comes out.
#
# The external spool's load with a Box attached: for LOAD_FILAMENT_CONTROL
# SLOT=16 into an empty toolhead, QIDI's USB adapter always runs its
# external-spool load (flow 6), whatever the hub and last_load_slot say
# (harness, 2026-12-09, every 01.01.07.x, 01.01.02.x and Q2 build). That load
# first saves last_load_slot as slot16 when it isn't, and the Max 4
# 01.01.07.01, Plus 5 01.01.02.01 and Smart 5 builds write it as
# VALUE='slot16', which save_variables can't parse, so the load fails. With
# the toolhead and hub clear, a Box slot named there isn't loaded, so outside
# a print and a running flow the external spool is recorded first, and QIDI
# skips its own save.
#
# Relative positioning left over from an earlier command, such as G91 from a
# script that stopped with an error before its G90, sent QIDI's flows'
# absolute moves off the bed: MOVE_TO_TRASH, which sets no G90, failed with "Move out
# of range" on every BOX_HEAT until Klipper restarted. A flow started or
# retried while no print is running or paused now switches to absolute
# positioning first, as G90 does; a print keeps its own.
#
# Cold unload and eject: UNLOAD_FILAMENT_CONTROL and EJECT_FILAMENT_CONTROL
# of a Box slot or the external spool, outside a print, run QIDI's flow
# without heating the nozzle. That is the default, so QIDI's touchscreen,
# which never sends COLD, unloads cold too; COLD=0 heats as QIDI does, and
# COLD=1 asks for cold and says why when it can't be. Anything run during a
# print heats as usual, and so does every unload without vo_cold_cut.
# The Max 4's cutter cuts cold filament and the extruder sits above it, so
# the cut and the extruder's pull-back move only filament that never enters
# the hotend. QIDI's flows never read the nozzle temperature: they heat with
# M109 to the filament's highest printing temperature in their heat step, in
# the unload step, and on retry, and their cut and unload pull back with
# G1 E moves that Klipper's cold-extrusion check refuses. A cold flow runs
# inside vo_cold_cut's cold_retracts(), which lets those pull-backs through
# and still refuses extrusion, with every M109 skipped and the flow's
# temperature cleared, so its completion turns the nozzle off without QIDI's
# wipe (and, before 01.01.07.02, its 5 s dwell). The external spool's unload
# still wipes, as its unload step always does. FLOW_RETRY of a paused cold
# flow retries it cold. Only flows made of heat, cut, unload, and eject steps
# run cold; any other, such as a load, heats as usual and says so.
#
# QIDI's heat steps, BOX_HEAT and EXT_HEAT, send MOVE_TO_TRASH before their
# M109 so ooze drops into the chute (QIDI's real multi_color_controller on
# the Max 4 01.01.07.02, Plus 5 01.01.02.02, Smart 5 01.01.02.01, and Q2
# 01.01.03.04, 2026-12-11). A cold flow heats nothing, so that move only sent
# the toolhead to the chute, then to the cutter, then back. When a cold flow
# starts with a heat step and its cut follows, the heat step's MOVE_TO_TRASH
# is skipped, and the cut, which homes X and Y if they need it, goes straight
# to the cutter. A flow that heats keeps QIDI's move to the chute.
#
# Homing in a flow: QIDI's external-spool heat step sends a bare G28 O, which
# homes every axis that isn't homed. PRINT_END turns the motors off, so the
# first such flow after a print homed Z, probing the middle of the bed and
# landing on a part still on the plate. Nothing in QIDI's flows moves Z, so a
# G28 inside a flow homes only X and Y.
#
# An unload between prints keeps the nozzle 10 mm off the bed. A failed print
# start can leave the nozzle on the part or the bed, and QIDI's unload then
# homes X and Y and goes to the cutter and the chute at that height, dragging
# the nozzle across them (#565). Before a flow with a cut or unload step
# starts, with no print running or paused, a homed Z below 10 mm goes to 10 mm
# (or the end of its travel). With Z not homed, nothing knows where the bed
# is, so it moves 10 mm down from wherever it is and Z stays not homed; the
# bed is very unlikely to be within 10 mm of the bottom then. A paused print's
# PAUSE has already lifted the nozzle, and a print's own tool changes don't
# start a flow here.
#
# During a print, T_MANAGER runs its steps itself and reports them as flow 13.
# A step that fails pauses that flow (box_extras._pause_print_retry_flow) and
# sends PAUSE, and RESUME's TRY_RESUME_PRINT redoes the tool change from the
# sensors. A step that raises instead, such as a Box motor move ending with
# "Communication timeout during homing", escaped T_MANAGER and the print's
# error handling cancelled the print. It now pauses the flow and the print the
# same way, unless Klipper has shut down.
#
# Filament caught at the toolhead: QIDI's unload from the toolhead
# (box_stepper's extruder_unload_single_func) pulls the cut filament back
# 30 mm and then exl_2, with the slot's motor turning with the extruder, and
# only starts the Box's pull once the toolhead sensor is clear. While the
# sensor still detects filament it pulls 10 mm more at a time, up to seven
# times, then moves or shakes the toolhead and starts again, three times in
# all, before QDE_004_008: about 450 mm and a minute and a half of pulling on
# filament that isn't moving. On any Box code, the first two extruder pulls
# of an unload are its pull-back; once pulls after them add up to
# EXTRA_PULL_MM with the sensor still detecting filament, the next pull is
# refused and the unload stops with an error that says what's wrong: either
# something holds the filament, at the toolhead or in the Box, or Klipper
# didn't move the extruder for the pulls, as inside a cancelled part. Every
# unload from the toolhead logs both sensors before and after, how far the
# extruder was asked to pull and how far it moved, and where the toolhead
# sensor cleared.
#
# The slot motor's step clock: QIDI's Box auto-feed steps a slot on the Box
# itself, saving the slot's step clock when a feed starts and putting it back
# when the feed ends. Re-arming auto-feed while a feed runs, as print start
# does when the purge has just tripped the buffer, drops the feed without
# putting the clock back, so the next feed saves a clock that is off from
# Klipper's by up to 51 s and keeps it for the rest of the print. A load
# homes the slot, which lines the clocks up again, but an unload ties the slot
# to the extruder for its pull-back first, so the slot's steps ran up to 25 s
# late, holding the filament while the extruder slipped on it, or all at once
# as fast as the Box allows. Before the pull-back, with the Box's auto-feed
# stopped and the slot idle, the slot's step clock is now reset as a homing
# move resets it.
#
# Stopping auto-feed: QIDI's unload has already called box_autofeed's
# auto_abort, which forgets the slot it armed, so a second auto_abort sends
# nothing, and MCB_AUTO_ABORT reaches only the Box of the slot last armed.
# Valve Oil stops a slot's auto-feed itself, on that slot's Box: it tells the
# Box the buffer wants no feed, then aborts twice, waiting each time for the
# Box to put a stopped feed's step clock back. QIDI's own record of the buffer
# switch is left as the switch set it, so QIDI's next arm tells the Box what
# the buffer really wants.
#
# QIDI's auto-feed arms: every time QIDI arms auto-feed (Klipper start, the
# end of each load, print start, a tool change to the loaded slot, and
# TIGHTEN_FILAMENT), the auto-feed of that slot's Box is now stopped this way
# first, so an arm can no longer land inside a feed. Between telling the Box
# the buffer wants no feed and the aborts, Klipper's queued moves are let run:
# a feed the Box starts at the arm queues its steps behind any slot move still
# queued, such as the pulls TIGHTEN_FILAMENT queues seconds ahead before it
# arms, and on QIDI's Box firmware the next feeds queue behind those until the
# Box's move queue is full.
#
# Valve Oil's own slot moves: vo_box_slot_jog's moves of a slot auto-feed is
# set up on (jogs, RFID spool turns, stranded filament pull-backs) stop it the
# same way and reset the slot's step clock first, then arm it again as QIDI
# last did when QIDI had it armed there, except after a pull-back out of the
# hub, which leaves it off as QIDI's unload does.
#
# An unload that Valve Oil stops with filament caught at the toolhead raises
# out of QIDI's unload, which skips QIDI's own cleanup and left the slot tied
# to the extruder and on in Klipper's motor tracking for the whole pause,
# while the Box switches the motor off on its own. Before the stop is
# raised, the slot is now untied from the extruder and switched off in
# Klipper, as QIDI's unload does after its pull-back and on its own failure.
#
# Cancelled parts: Klipper's exclude_object drops every move while the print
# is inside a cancelled part, extruder-only moves included. OrcaSlicer closes
# a part's EXCLUDE_OBJECT_START/END block only when the next part starts, so
# a filament change after a part's last line runs inside that part's block,
# and when that part was cancelled, the cut, the extruder's pull-backs and
# loads, and the purge and wipe were all dropped while the Box motors still
# ran. The print then paused inside the cancelled part, where every move the
# operator made was dropped too. Moves now go through a cancelled part from
# TOOL_CHANGE_START to TOOL_CHANGE_END, while T_MANAGER runs, and while the
# print is paused; the part's own lines are still dropped. A filament change
# that starts inside a cancelled part first raises the nozzle straight up to
# the height the G-code expects, since the slicer's lift before
# TOOL_CHANGE_START was dropped. The next EXCLUDE_OBJECT_START or
# EXCLUDE_OBJECT_END, or a new print, ends a filament change that never sent
# TOOL_CHANGE_END.
#
# QIDI's TOOL_CHANGE_START for a change between two tools on one Box slot
# drops every G1 until its TOOL_CHANGE_END. One that never got its end, sent
# from the console or left by a print cancelled mid-change, dropped the next
# print's moves too, and its levelling then probed from wherever the toolhead
# was, on the Plus 5 from the chute across the rear window's corner. A new
# print or a cancel now sends QIDI's TOOL_CHANGE_END for a TOOL_CHANGE_START
# that had none.
#
# The Q2's Box feed during a print: QIDI's Q2 box_extras keeps the loaded
# slot's motor synced to the extruder at a rotation distance that feeds a
# little less than the extruder takes, and while the buffer asks for filament
# it switches to one that feeds more, but only while BUFFER_MONITORING is on
# (harness, 2026-12-18, Q2 01.01.03.04). QIDI's Q2 change G-code turns it off
# after TOOL_CHANGE_START, and before TOOL_CHANGE_END sends
# INIT_SYNC_BUFFER_STATE, which resets the buffer and gears the loaded slot
# to the extruder again, and turns it on. TOOL_CHANGE_END run with monitoring
# off resets the buffer itself with slot moves that leave the slot's motor
# off the extruder for the rest of the print, so the Box fed nothing, the
# new filament stalled in the extruder (issue #795), and with monitoring on
# QIDI read the empty buffer as a tangled spool, QDE_004_013 (issue #809).
# On a printer whose _vo_printer sets box_buffer_monitoring, monitoring is
# now turned off after QIDI's TOOL_CHANGE_START, and INIT_SYNC_BUFFER_STATE
# and monitoring on are sent before QIDI's TOOL_CHANGE_END unless the change
# G-code already turned it on, as QIDI's does.
#
# Power-loss resume: QIDI's resume (SDCARD_POWER_OFF_CONTINUES_PINT_FILE)
# cancels the saved cancelled parts again and restarts the file 4 KiB before
# where power was lost, without the EXCLUDE_OBJECT_START of the part it
# restarts inside. Klipper then counted the print as outside every part, and
# a cancelled part printed again, in the air, until its EXCLUDE_OBJECT_END.
# When parts were cancelled, the resume now finds the last part label and
# filament change marker before its restart point, once QIDI has put the
# toolhead back, and starts that part again, so a cancelled one stays
# skipped; a restart inside a filament change lets its moves through as
# above.
#
# QIDI's resume also starts with SET_KINEMATIC_POSITION at the recorded G-code
# position and never homes Z. Its record is written only while printing, so
# after a pause, whose raise and park nothing records, Klipper took the raised
# head to be at the print's height and the print carried on 5 mm up, in the
# air. Valve Oil's print-state recorder also records where the toolhead is,
# while printing and as it moves during a pause (vo_toolhead_position). The
# resume now sets that Z, and lifts to at least it before homing X and Y, so
# the head never moves toward the print unhomed; QIDI's last move then puts
# it at the print's height. A record without the position resumes as QIDI's.
#
# QIDI's resume ran its restore without the G-code lock, so a command sent
# meanwhile ran in the middle of it: G28 failed the restore with "Macro G28
# called recursively", and a park or cancel moved the toolhead while the
# restore set where Klipper takes it to be. The restore now holds the lock,
# and commands wait for it, as they wait between a print's lines. A command
# that already holds the lock and waits for the print to stop, as PAUSE and
# CANCEL_PRINT do, gets the restore without the lock, as before, rather
# than waiting on it for ever.
#
# A restore that fails left the print stopped with its heaters on, since
# QIDI's error path there skips on_error_gcode. It now runs on_error_gcode
# first, as an error in a print line does.
#
# The 4 KiB restart also reran the start G-code, homing and probing over the
# part, when the record was early in the first layer. The record is ahead of
# the nozzle by the moves Klipper had queued, so the restart has to go back
# from it, but not past the first layer's start: once the record is past the
# file's first SET_PRINT_STATS_INFO CURRENT_LAYER line, which the slicer's
# layer-change G-code writes before each layer and without which nothing
# offers the resume, the restart is no earlier than that line. A record
# before it, or a file without one, restarts as QIDI's.
#
# External spool loads: QIDI's external-spool load flow ends with EXT_WIPE,
# whose ExternalAdapter.wipe runs its purge and chute wipe and then returns
# False whatever happened, in every build listed below, while a G-code error
# in it raises. Every load therefore ended with "Step EXT_WIPE failed. Pausing
# flow." after the wipe had run, and the touchscreen then stopped the flow
# instead of completing it. In those builds the step now reports success when
# its script ran; an error still raises and pauses the flow as above.
#
# Chute wipes: QIDI's Box flows turn the nozzle heater off and then wipe the
# nozzle at the waste chute, with DROP_TRASH after a load's purge and with
# WIPE_NOZZLE_DROP in the flow's completion, with the part fan as it was, off
# outside a print, so the hot nozzle oozed. The part fan now goes to full
# speed at the first wipe, so the ooze sets and breaks off on the wiper, and
# stays there until the Box flow or tool change ends, through its dwells,
# chute moves, and later wipes. Then it goes back to its speed from when the
# flow or tool change started. QIDI's scripts set the fan just before their
# wipes. The external spool's wipe turns it to full (QIDI's real
# multi_color_controller, every printer's build, 2026-12-11), and a Box
# slot's load and the auto-reload's purge turn it off, so taking the speed
# at the first wipe left the fan at full for hours after an external spool
# load (Smart 5, 2026-12-11) and turned off a fan the operator or print had
# on. A wipe run on its own puts the fan back to its speed from when the
# wipe started. Between prints, with the nozzle heater off and the nozzle
# still at FAN_OFF_BELOW or hotter, the fan stays at full until the nozzle
# cools below it, as after a cancelled print. A timer checks once a second
# and holds nothing, so print starts, Box flows, and other commands run
# meanwhile. Heating the nozzle or starting a print puts the fan back at
# once; a fan speed set by anything else stays; a Box flow started meanwhile
# takes the cooldown over and puts the fan back when it ends. The module's
# status says whether a wipe has started, so the Box card can tell the purge
# from the wipe, which QIDI reports as one BOX_WIPE step.
#
# QIDI's WIPE_NOZZLE_DROP wipes from where the toolhead is. On the Max 4
# 01.01.07.02 and Plus 5 01.01.02.02 it no longer starts with MOVE_TO_TRASH,
# and the Max 4's first move is G1 Y403 at the toolhead's X, which from the
# cutter at X15 drove into the left motor mount behind the bed. QIDI's Box
# flows and its CHECK_HOTEND_AND_FLUSH send it at the chute, after
# MOVE_TO_TRASH or a purge there. Sent from anywhere else with X and Y homed,
# the toolhead now moves to the chute first, the way Valve Oil's moves to the
# chute go. At the chute it runs as QIDI's.
#
# Park clear of the chute: a flow that finishes between prints, a load,
# unload, or eject, leaves the toolhead where QIDI's completion parked it, at
# the chute. It then runs _VO_PARK_CLEAR_OF_CHUTE, which on a printer whose
# profile sets chute_clear_y (the Smart 5) brings it straight forward out of
# the rear window, keeping X. A flow that pauses or stops, or runs in a print,
# stays where it is.

import contextlib
import hashlib
import inspect
import json
import logging
import os
import re
import sys
import threading

import greenlet

EXTERNAL_SLOT = "slot16"
HEATER_OFF = "M104 S0"
HUB_SLOT_VARIABLE = "vo_box_hub_slot"
# Slot motion for stranded filament, mm and mm/s.
RETRACT_SPEED = 60.
RETRACT_PIECE = 40.
MAX_HUB_RETRACT = 1500.
# QIDI's slot unload retracts 260 mm once the hub sensor clears; the hub can
# clear anywhere in the last piece, so park that much less.
PARK_DISTANCE = 260. - RETRACT_PIECE
SLOT_STATE_LOADED = 1
# Steps a cold flow may run; heat steps only park once M109 is skipped.
COLD_STEPS = ("BOX_HEAT", "BOX_CUT", "BOX_UNLOAD", "BOX_EJECT",
              "EXT_HEAT", "EXT_CUT", "EXT_UNLOAD")
# A cold flow's heat step followed by its cut skips the heat step's move to
# the chute, so the toolhead goes from homing straight to the cutter.
HEAT_STEPS = ("BOX_HEAT", "EXT_HEAT")
CUT_STEPS = ("BOX_CUT", "EXT_CUT")
PARK = "MOVE_TO_TRASH"
PARK_CLEAR_OF_CHUTE = "_VO_PARK_CLEAR_OF_CHUTE"
# Steps that take filament out of the toolhead; a flow with one drops the bed
# first between prints.
UNLOAD_STEPS = ("BOX_CUT", "BOX_UNLOAD", "EXT_CUT", "EXT_UNLOAD")
# Before such a flow: the least Z with Z homed, and how far the bed drops with
# Z not homed, mm; and how fast it moves, mm/s.
UNLOAD_MIN_Z = 10.
UNLOAD_BED_DROP = 10.
BED_DROP_SPEED = 8.
# QIDI's chute wipes in its Box flows, run with the part fan at full speed.
CHUTE_WIPES = ("DROP_TRASH", "WIPE_NOZZLE_DROP")
# The wipe that starts with a move to the chute when the toolhead isn't
# there, how far from _km_globals' park position still counts as there, mm,
# and the move.
WIPE_FROM_CHUTE = "WIPE_NOZZLE_DROP"
CHUTE_TOLERANCE = .5
CHUTE_APPROACH = "_VO_CHUTE_APPROACH"
PART_FAN = "cooling_fan"
# The part fan stays at full after a Box flow between prints until the nozzle
# is below this, °C; the cancel cooldown's fan_off_below in cancel.cfg.
FAN_OFF_BELOW = 170.
COOLDOWN_CHECK = 1.
# SHA-256 of QIDI's multi_color_controller.so builds whose external wipe
# returns False after its script runs.
EXTERNAL_WIPE_FALSE_BUILDS = frozenset((
    # Max 4 01.01.07.01, Plus 5 01.01.02.01
    "b7e3bc21156fb9df9f5eea07f2c596a17c7ea5db852a36139ba9773160e43592",
    # Max 4 01.01.07.02, Plus 5 01.01.02.02: ExternalAdapter.wipe's strings
    # and calls are 01.01.07.01's
    "f87e3141e1d4a6cc393b3fd6bc09f185490dd2cc641ac385eac74d91426d40a0",
    # Smart 5 01.01.02.01
    "caee552ffb7734e7ef3fd3b861ef5bad6f22e2bdacdf34a586de21fdaf316370",
))
# The pull-back of an unload from the toolhead is its first two extruder
# pulls, 30 mm and then exl_2, in every traced build. Pulls after them may add up to
# EXTRA_PULL_MM while the toolhead sensor detects filament; QIDI's are 10 mm.
PULLBACK_MOVES = 2
EXTRA_PULL_MM = 20.
TOOLHEAD_SENSOR = "filament_switch_sensor filament_switch_sensor"
RETRACT_LINE = re.compile(r"G1 E-(\d+(?:\.\d+)?) F\d+(?:\.\d+)?$")
# The Box puts a stopped feed's saved step clock back 10 ms after an abort,
# and a feed that has just ended 10 ms after its last step; resetting or
# re-arming is only safe once that is done, in seconds.
FEED_ABORT_SETTLE = .1
# A wait for Klipper's queued moves before QIDI's arm at least this long, in
# seconds, is logged.
MOVES_WAIT_LOGGED = .5
# Below this share of the pulls asked for, the extruder counts as not moved.
MOVED_SHARE = .5
# Raising the nozzle out of a cancelled part: a relative move just above the
# G-code's height, which exclude_object makes straight up, then back down.
LIFT_STATE = "_vo_cancelled_part_lift"
LIFT_SCRIPT = ("SAVE_GCODE_STATE NAME=%s\nG91\nG1 Z0.01 F1200\nG1 Z-0.01\n"
               "RESTORE_GCODE_STATE NAME=%s" % (LIFT_STATE, LIFT_STATE))
# Up off the print, then into the chute, keeping the G-code state.
CHUTE_SCRIPT = ("SAVE_GCODE_STATE NAME=vo_resume_chute\n"
                "G91\nG1 Z3 F1200\nG90\n_VO_MOVE_TO_TRASH_MOTION\n"
                "RESTORE_GCODE_STATE NAME=vo_resume_chute")
# SHA-256 of the source, line endings removed, of QIDI's power-loss resume
# methods this was written for: Max 4 01.01.06.05 and 01.01.07.01, Plus 5
# and Smart 5 01.01.02.01.
POWER_LOSS_RESUME = {
    "_set_printer_state_internal":
        "29ac1b6742add751d9afe4ec25ac93487ae9b58d0bc3ebce0f91ef5c0c9bd6ff",
    "cmd_SDCARD_POWER_OFF_CONTINUES_PINT_FILE":
        "b3485fd88961ac598812c08f673d938594739751ff8dc155aab6a125d00fde7f",
}
# The resume record's toolhead position, which Valve Oil's print-state
# recorder writes beside QIDI's fields.
TOOLHEAD_KEY = "vo_toolhead_position"
KINEMATIC_LINE = "SET_KINEMATIC_POSITION "
# Part labels and filament change markers in a print file, and how much of
# the file is read at a time looking back for them.
MARK_LINE = re.compile(
    rb"^[ \t]*(EXCLUDE_OBJECT_START|EXCLUDE_OBJECT_END|TOOL_CHANGE_START|"
    rb"TOOL_CHANGE_END)\b[^\n]*", re.M | re.I)
SCAN_CHUNK = 64 * 1024
# The layer-change line that opens each layer, the first one ending the start
# G-code.
LAYER_LINE = re.compile(
    rb"^[ \t]*SET_PRINT_STATS_INFO\b[^\n;]*\bCURRENT_LAYER=", re.M | re.I)
# While a command holding the G-code lock runs, how often the resume looks
# again, in seconds; the print loop's own wait is 0.05 to 0.1 s.
LOCK_POLL = .05


def _slot_number(slot):
    if isinstance(slot, str) and slot.startswith("slot") \
            and slot[4:].isdigit():
        return int(slot[4:])
    return None


# Hashes by path, with the file's inode, size, and modification time:
# multi_color_controller.so is about 5 MB, about 40 ms to hash on the
# printer, and a RESTART, FIRMWARE_RESTART, or SAVE_CONFIG keeps this module
# loaded.
_HASHES = {}


def _hash_file(path):
    info = os.stat(path)
    key = (info.st_ino, info.st_size, info.st_mtime_ns)
    cached = _HASHES.get(path)
    if cached is not None and cached[0] == key:
        return cached[1]
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    _HASHES[path] = (key, digest.hexdigest())
    return digest.hexdigest()


def source_hash(func):
    try:
        source = inspect.getsource(func)
    except (OSError, TypeError):
        return None
    return hashlib.sha256(source.replace("\r", "").encode()).hexdigest()


def marks_before(fd, pos, pause):
    """Read back from byte POS of the print file FD for the last part label
    before it. Returns that label's EXCLUDE_OBJECT_START line, or None when
    it is an EXCLUDE_OBJECT_END or there is none, and whether a filament
    change is open there. A line POS cuts counts as before it: the print
    restarts at its rest, which can't run as a command."""
    if pos <= 0:
        return None, False
    tail = os.pread(fd, SCAN_CHUNK, pos - 1)
    newline = tail.find(b"\n")
    hi = pos - 1 + (newline if newline >= 0 else len(tail))
    carry = b""
    filament_change = None
    while hi > 0:
        lo = max(0, hi - SCAN_CHUNK)
        data = os.pread(fd, hi - lo, lo) + carry
        if lo:
            # The chunk's first line may start in the one before it.
            cut = data.find(b"\n")
            if cut < 0:
                carry, hi = data, lo
                continue
            carry, data = data[:cut], data[cut + 1:]
        for match in reversed(list(MARK_LINE.finditer(data))):
            mark = match.group(1).upper()
            if filament_change is None:
                filament_change = mark == b"TOOL_CHANGE_START"
            if mark == b"EXCLUDE_OBJECT_START":
                return match.group(0).strip().decode("utf-8", "replace"), \
                    filament_change
            if mark == b"EXCLUDE_OBJECT_END":
                return None, filament_change
        hi = lo
        pause()
    return None, bool(filament_change)


def _recorded_file_position(params):
    """The file position the resume record holds, as QIDI's resume reads it,
    or None."""
    try:
        return int(float(params.get("file_position")))
    except (AttributeError, TypeError, ValueError, OverflowError):
        return None


def first_layer_after(fd, restart, recorded, pause):
    """The byte where the print file FD's first layer-change line starts,
    when that is after RESTART and at or before RECORDED, or None. Only the
    bytes from RESTART are read unless a layer-change line starts there, and
    then only up to the file's first one."""
    if recorded <= restart:
        return None
    window = os.pread(fd, recorded - restart + 1024, restart)
    # A line that starts by RECORDED, not one RESTART cuts.
    if not any(match.start() > 0 and match.start() <= recorded - restart
               and window[match.start() - 1:match.start()] == b"\n"
               for match in LAYER_LINE.finditer(window)):
        return None
    lo, carry = 0, b""
    while lo <= recorded:
        chunk = os.pread(fd, SCAN_CHUNK, lo)
        data = carry + chunk
        base = lo - len(carry)
        # Whole lines only; the last, cut one waits for the next chunk.
        end = data.rfind(b"\n") + 1 if chunk else len(data)
        match = LAYER_LINE.search(data, 0, end)
        if match is not None:
            start = base + match.start()
            return start if restart < start <= recorded else None
        if not chunk:
            return None
        carry, lo = data[end:], lo + len(chunk)
        pause()
    return None


def slot_label(slot):
    """Name a slot the way the QIDI Box card does: slot5 is 2B."""
    number = _slot_number(slot)
    if number is None or number >= 16:
        return "the external spool" if slot == EXTERNAL_SLOT else str(slot)
    return "%d%s" % (number // 4 + 1, "ABCD"[number % 4])


class _StopScripts:
    """QIDI's G-code object for the duration of a flow stop: the heater-off
    line is held back for the caller to decide, and the rest runs without
    taking the G-code lock when the caller already holds it."""

    def __init__(self, gcode, holds_lock):
        self._gcode = gcode
        self.holds_lock = holds_lock

    def _filter(self, script):
        if not isinstance(script, str):
            return script
        lines = [line for line in script.split("\n")
                 if line.strip().upper() != HEATER_OFF]
        return "\n".join(lines)

    def run_script(self, script):
        script = self._filter(script)
        if isinstance(script, str) and not script.strip():
            return None
        if self.holds_lock:
            return self._gcode.run_script_from_command(script)
        return self._gcode.run_script(script)

    def run_script_from_command(self, script):
        script = self._filter(script)
        if isinstance(script, str) and not script.strip():
            return None
        return self._gcode.run_script_from_command(script)

    def __getattr__(self, name):
        return getattr(self._gcode, name)


def _mm(value):
    return "%d" % value if value == int(value) else "%.1f" % value


def _add(total, start, end):
    """TOTAL plus START - END, or None once any of them is unknown."""
    if total is None or start is None or end is None:
        return None
    return total + start - end


class _UnloadWatch:
    """A Box slot's G-code object for one unload from the toolhead: it adds
    up the extruder's pulls, notes where the toolhead sensor cleared, and
    raises stop(watch) instead of a pull once the pulls after the pull-back
    reach EXTRA_PULL_MM with the sensor still detecting filament."""

    def __init__(self, gcode, toolhead_filament, extruder_position,
                 slot_position, stop):
        self._gcode = gcode
        self._toolhead_filament = toolhead_filament
        self._extruder_position = extruder_position
        self._slot_position = slot_position
        self._stop = stop
        self.moves = 0
        self.pullback = 0.
        self.extra = 0.
        # How far the extruder moved back for the pulls; None if unknown.
        self.moved = 0.
        # Where Klipper had the slot's motor at the first pull and after the
        # last script before the toolhead sensor cleared: its steps are made
        # when QIDI's M400 after a pull runs, not with the pull.
        self._slot_start = None
        self._slot_end = None
        self.cleared_at = None
        # The unload was stopped here instead of pulling again.
        self.stopped = False

    @property
    def pulled(self):
        return self.pullback + self.extra

    def _lines(self, script):
        if not isinstance(script, str):
            return []
        return [line.strip() for line in script.split("\n")]

    def _before(self, script):
        if self.moves < PULLBACK_MOVES or self.extra < EXTRA_PULL_MM:
            return
        if any(RETRACT_LINE.match(line) for line in self._lines(script)) \
                and self._toolhead_filament() is True:
            self.stopped = True
            raise self._stop(self)

    def _run(self, run, script):
        self._before(script)
        retract = any(RETRACT_LINE.match(line)
                      for line in self._lines(script))
        start = self._extruder_position()
        if retract and self.moves == 0:
            self._slot_start = self._slot_position()
        result = run(script)
        if retract:
            self.moved = _add(self.moved, start, self._extruder_position())
        if self.moves and self.cleared_at is None:
            self._slot_end = self._slot_position()
        self._after(script)
        return result

    @property
    def slot_moved(self):
        """How far Klipper moved the slot's motor during the pulls, in mm
        as the slot counts them; None if unknown."""
        return _add(0., self._slot_end, self._slot_start)

    @property
    def skipped(self):
        """Whether Klipper didn't move the extruder for the pulls."""
        return self.moved is not None and self.pulled > 0. \
            and self.moved < self.pulled * MOVED_SHARE

    def _after(self, script):
        for line in self._lines(script):
            retract = RETRACT_LINE.match(line)
            if retract:
                if self.moves < PULLBACK_MOVES:
                    self.pullback += float(retract.group(1))
                else:
                    self.extra += float(retract.group(1))
                self.moves += 1
            elif line == "M400" and self.cleared_at is None \
                    and self._toolhead_filament() is False:
                self.cleared_at = self.pulled

    def run_script_from_command(self, script):
        return self._run(self._gcode.run_script_from_command, script)

    def run_script(self, script):
        return self._run(self._gcode.run_script, script)

    def __getattr__(self, name):
        return getattr(self._gcode, name)


class _ChuteExit:
    """A move transform from Klipper's ready, so below exclude_object and
    QIDI's tool-change transform: a travel from behind the bed to the bed
    goes straight forward to the bed's rear edge first, as each printer's
    move to the chute arrives, then on. Behind the bed the Plus 5's and
    Smart 5's toolheads fit only around the chute, and toward the right the
    Max 4's cable meets the cable chain's mount; the slicer's straight exit
    from the chute is dropped with the rest of a change between two tools on
    one Box slot, and a travel after a pause or a cancelled part comes from
    wherever the toolhead was. Moves a cancelled part drops never get here.

    Asking the next transform for its position costs Klipper's bed mesh a Z
    lookup, so when only the bed mesh, which changes Z alone, is below, the
    toolhead's Y is checked first and most moves never ask."""

    def __init__(self, gcode_move, rear_y, toolhead=None):
        self.rear_y = rear_y
        self.next_transform = gcode_move.set_move_transform(self, force=True)
        # The toolhead, when its Y is the next transform's.
        self.toolhead = None
        if toolhead is not None and (
                self.next_transform is toolhead
                or type(self.next_transform).__name__ == "BedMesh"):
            self.toolhead = toolhead

    @classmethod
    def install(cls, printer):
        gcode_move = printer.lookup_object("gcode_move", None)
        km = printer.lookup_object("gcode_macro _km_globals", None)
        try:
            rear_y = float(km.variables["print_max"][1])
        except (AttributeError, KeyError, IndexError, TypeError, ValueError):
            logging.info("vo_box_flow_recovery: chute exit not watched: "
                         "_km_globals has no print_max")
            return None
        if gcode_move is None:
            return None
        return cls(gcode_move, rear_y,
                   printer.lookup_object("toolhead", None))

    def get_position(self):
        return self.next_transform.get_position()

    def move(self, newpos, speed):
        toolhead = self.toolhead
        if toolhead is not None \
                and not toolhead.commanded_pos[1] > self.rear_y >= newpos[1]:
            self.next_transform.move(newpos, speed)
            return
        pos = self.next_transform.get_position()
        if pos[1] > self.rear_y >= newpos[1] and newpos[0] != pos[0]:
            # The exit pushes no filament; the move keeps all of its own,
            # such as exclude_object's catch-up after a cancelled part.
            self.next_transform.move(
                [pos[0], self.rear_y] + list(pos[2:]), speed)
        self.next_transform.move(newpos, speed)


class BoxFlowRecovery:
    def __init__(self, config):
        self.printer = config.get_printer()
        self.reactor = self.printer.get_reactor()
        self.gcode = self.printer.lookup_object("gcode")
        self.controller = None
        self.manager = None
        self.originals = {}
        # Greenlets running FLOW_STOP, which hold Klipper's G-code lock.
        self._locked = set()
        # An unload or eject starting its flow cold: "asked" for COLD=1,
        # "default" for a command that didn't say, else None.
        self._cold_requested = None
        # The flow a cold unload or eject left paused, for FLOW_RETRY.
        self._cold_task = None
        # QIDI's external wipe was checked, and wrapped if its build needs it.
        self._external_wipe_fixed = False
        # T_MANAGER is running a print's tool change.
        self._tool_change = False
        # Box flows and tool changes running, the part fan speed when the
        # first of them started, and the speed to put back when the last
        # ends, once a wipe has turned the fan up.
        self._fan_scopes = 0
        self._fan_before = None
        self._fan_restore = None
        # After a flow between prints, the fan speed to put back once the
        # nozzle has cooled, and the timer that checks.
        self._cooldown_restore = None
        self._cooldown_timer = None
        # A chute wipe has started in the running Box flow or tool change.
        self._wiping = False
        # QIDI flows running, whose G28 homes only X and Y.
        self._flows = 0
        # Klipper's exclude_object and its own test for a cancelled part.
        self._exclude = None
        self._in_cancelled_part = None
        # Between TOOL_CHANGE_START and TOOL_CHANGE_END of a print.
        self._filament_change = False
        # The Boxes' feeds counted at the last unload from the toolhead.
        self._feeds_at_unload = 0
        # QIDI's box_autofeed, once its arms are guarded, and the arguments
        # of QIDI's last arm of each slot.
        self._autofeed = None
        self._arms = {}
        self.printer.register_event_handler("klippy:ready", self._handle_ready)
        # A TOOL_CHANGE_START with no TOOL_CHANGE_END since.
        self._qidi_tool_change = False
        self.printer.register_event_handler("virtual_sdcard:reset_file",
                                            self._handle_reset_file)

    # ----------------------------------------------------------------- setup
    def _handle_ready(self):
        try:
            _ChuteExit.install(self.printer)
        except Exception:
            logging.exception("vo_box_flow_recovery: watching the chute exit "
                              "failed")
        try:
            self._guard_auto_feed_arms()
        except Exception:
            logging.exception("vo_box_flow_recovery: guarding QIDI's "
                              "auto-feed arms failed")
        try:
            self._watch_toolhead_unloads()
        except Exception:
            logging.exception("vo_box_flow_recovery: watching unloads from "
                              "the toolhead failed")
        try:
            self._watch_cancelled_parts()
        except Exception:
            logging.exception("vo_box_flow_recovery: watching cancelled "
                              "parts failed")
        controller = self.printer.lookup_object("multi_color_controller", None)
        manager = getattr(controller, "task_queue_manager", None)
        if not callable(getattr(manager, "stop", None)) \
                or not hasattr(manager, "gcode") \
                or not hasattr(manager, "current_task"):
            logging.info("vo_box_flow_recovery: inactive: QIDI Box flow "
                         "controller not found")
            return
        self.controller = controller
        self.manager = manager
        manager.stop = self._wrap_stop(manager.stop)
        for name in ("start_flow", "retry"):
            if callable(getattr(manager, name, None)):
                setattr(manager, name,
                        self._wrap_flow_runner(getattr(manager, name), name))
        self._fix_external_wipe()
        for name, handler in (
                ("FLOW_STOP", self.cmd_FLOW_STOP),
                ("LOAD_FILAMENT_CONTROL", self.cmd_LOAD_FILAMENT_CONTROL),
                ("UNLOAD_FILAMENT_CONTROL", self.cmd_UNLOAD_FILAMENT_CONTROL),
                ("EJECT_FILAMENT_CONTROL", self.cmd_EJECT_FILAMENT_CONTROL),
                ("T_MANAGER", self.cmd_T_MANAGER),
                ("G28", self.cmd_G28)):
            self._wrap_command(name, handler)
        for name in CHUTE_WIPES:
            self._wrap_command(name, self._chute_wipe(name))
        # vo-actor: a chute wipe's part fan cooldown; puts the fan back only
        # while it is still at full speed, once the nozzle is cool or has a
        # target or a print is printing or paused.
        self._cooldown_timer = self.reactor.register_timer(self._check_cooldown)
        self.gcode.register_command("_VO_CHUTE_FAN_COOLDOWN_END",
                                    self.cmd_CHUTE_FAN_COOLDOWN_END)
        logging.info("vo_box_flow_recovery: active")

    def _wrap_command(self, name, handler):
        original = self.gcode.register_command(name, None)
        if original is None:
            logging.info("vo_box_flow_recovery: %s not found", name)
            return False
        self.originals[name] = original
        self.gcode.register_command(name, handler,
                                    desc=self.gcode.gcode_help.get(name))
        return True

    # ------------------------------------------------------------------ state
    def get_status(self, eventtime=None):
        return {"wiping": self._wiping}

    def _print_state(self):
        print_stats = self.printer.lookup_object("print_stats", None)
        if print_stats is None:
            return None
        # The state get_status reports, without building the rest of the
        # status. This runs for each move dropped in a cancelled part.
        state = getattr(print_stats, "state", None)
        if isinstance(state, str):
            return state
        return print_stats.get_status(self.reactor.monotonic()).get("state")

    def _task(self):
        return getattr(self.manager, "current_task", None)

    def _flow_paused(self):
        task = self._task()
        return task is not None and bool(getattr(task, "is_paused", False))

    def _tracker(self):
        tracker = self.printer.lookup_object("vo_box_loaded_slot", None)
        return tracker if getattr(tracker, "slots", None) else None

    # ------------------------------------------------------- failed steps
    def _controller_build(self):
        module = sys.modules.get(type(self.controller).__module__)
        path = getattr(module, "__file__", None)
        if not path:
            return None
        return _hash_file(path)

    def _fix_external_wipe(self):
        # QIDI's adapters fill method_map when Klipper is ready, possibly after
        # this module, so a flow start tries again.
        method_map = getattr(self.manager, "method_map", None)
        wipe = method_map.get("EXT_WIPE") if isinstance(method_map, dict) \
            else None
        if self._external_wipe_fixed or not callable(wipe):
            return
        self._external_wipe_fixed = True
        try:
            build = self._controller_build()
        except OSError:
            logging.exception("vo_box_flow_recovery: reading QIDI's flow "
                              "controller failed")
            return
        if build not in EXTERNAL_WIPE_FALSE_BUILDS:
            logging.info("vo_box_flow_recovery: external wipe left as "
                         "QIDI's (build %s)", build)
            return

        def external_wipe(*args, **kwargs):
            result = wipe(*args, **kwargs)
            return True if result is False else result
        method_map["EXT_WIPE"] = external_wipe
        logging.info("vo_box_flow_recovery: external wipe reports success "
                     "after its script runs")

    def _wrap_flow_runner(self, original, name):
        def run(*args, **kwargs):
            try:
                self._fix_external_wipe()
            except Exception:
                logging.exception("vo_box_flow_recovery: fixing the "
                                  "external wipe failed")
            try:
                self._absolute_positioning()
            except Exception:
                logging.exception("vo_box_flow_recovery: switching to "
                                  "absolute positioning failed")
            if name == "start_flow":
                flow_id = args[0] if args else kwargs.get("flow_id")
                cold = self._cold_requested is not None and self._cold_flow(
                    flow_id, self._cold_requested == "asked")
                self._cold_task = None
                self._drop_bed_before_unload(flow_id)
            else:
                cold = self._cold_task is not None \
                    and self._task() is self._cold_task
            self._flows += 1
            try:
                with self._fan_scope():
                    if not cold:
                        result = original(*args, **kwargs)
                    else:
                        self.manager.current_flow_temp = None
                        with self._cold(), self._straight_to_cut(
                                flow_id if name == "start_flow" else None):
                            result = original(*args, **kwargs)
                    self._park_clear_of_chute()
                    return result
            except Exception as e:
                try:
                    self._pause_after_error(e)
                except Exception:
                    logging.exception("vo_box_flow_recovery: pausing the "
                                      "flow after a step error failed")
                raise
            finally:
                self._flows -= 1
                # After a step error is paused, so its retry stays cold too.
                if cold:
                    task = self._task()
                    self._cold_task = task if getattr(
                        task, "is_paused", False) else None
        return run

    def _park_clear_of_chute(self):
        """After a flow that finished between prints, the toolhead leaves
        the chute where the printer's profile says to."""
        if self._flows > 1 or self._task() is not None \
                or self._print_state() in ("printing", "paused"):
            return
        self.gcode.run_script_from_command(PARK_CLEAR_OF_CHUTE)

    # ------------------------------------------------- bed drop on unload
    def _drop_bed_before_unload(self, flow_id):
        """Drops the bed before flow FLOW_ID when it cuts or unloads and no
        print is running or paused."""
        steps = (getattr(self.manager, "FLOW_MAP", None) or {}).get(flow_id)
        if not steps or not any(step in UNLOAD_STEPS for step in steps):
            return
        if self._print_state() in ("printing", "paused"):
            return
        self._drop_bed(UNLOAD_MIN_Z, UNLOAD_BED_DROP)

    def _drop_bed(self, min_z, distance):
        """With Z homed, moves the bed down to MIN_Z, or the end of Z's
        travel, when it is higher. With Z not homed, moves it DISTANCE mm
        down from wherever it is, leaving Z not homed."""
        toolhead = self.printer.lookup_object("toolhead")
        kin = toolhead.get_kinematics()
        status = toolhead.get_status(self.reactor.monotonic())
        pos = toolhead.get_position()
        if "z" in status["homed_axes"]:
            target = min(min_z, status["axis_maximum"][2])
            if pos[2] < target:
                toolhead.manual_move([None, None, target], BED_DROP_SPEED)
                logging.info("vo_box_flow_recovery: bed dropped from Z%.2f "
                             "to Z%.2f before the unload", pos[2], target)
            return
        # Z counts as homed for the move only, where Klipper last had it when
        # that leaves room for the move inside the range Klipper checks.
        if callable(getattr(kin, "clear_homing_state", None)):
            clear = lambda: kin.clear_homing_state("z")
        elif callable(getattr(kin, "note_z_not_homed", None)):
            clear = kin.note_z_not_homed
        else:
            raise self.printer.command_error(
                "Unload not run: Z isn't homed and this Klipper can't move "
                "the bed down without homing it. Home Z first.")
        low, high = status["axis_minimum"][2], status["axis_maximum"][2]
        start = max(low, min(pos[2], high - distance))
        toolhead.set_position(pos[:2] + [start] + pos[3:], homing_axes=(2,))
        try:
            toolhead.manual_move([None, None, start + distance],
                                 BED_DROP_SPEED)
        finally:
            clear()
        logging.info("vo_box_flow_recovery: bed dropped %.1f mm before the "
                     "unload, Z not homed", distance)

    def cmd_G28(self, gcmd):
        """G28, which homes only X and Y while a QIDI flow runs."""
        original = self.originals["G28"]
        params = gcmd.get_command_parameters()
        if not self._flows or "Z" not in params and any(
                axis in params for axis in "XY"):
            return original(gcmd)
        params = dict((key, value) for key, value in params.items()
                      if key != "Z")
        if not any(axis in params for axis in "XY"):
            params.update(X="", Y="")
        line = " ".join(["G28"] + ["%s%s" % (key, value)
                                   for key, value in params.items()])
        logging.info("vo_box_flow_recovery: %s in a Box flow runs as %s",
                     gcmd.get_commandline(), line)
        return original(self.gcode.create_gcode_command("G28", line, params))

    # ------------------------------------------- unload from the toolhead
    def _watch_toolhead_unloads(self):
        lookup_objects = getattr(self.printer, "lookup_objects", None)
        if not callable(lookup_objects):
            return
        self._feeds_at_unload = self._feeds() or 0
        watched = []
        for name, stepper in lookup_objects("box_stepper"):
            original = getattr(stepper, "extruder_unload_single_func", None)
            if not callable(original) or not hasattr(stepper, "gcode"):
                continue
            slot = name.split()[-1]
            stepper.extruder_unload_single_func = self._wrap_toolhead_unload(
                slot, stepper, original)
            watched.append(slot)
        if watched:
            logging.info("vo_box_flow_recovery: watching unloads from the "
                         "toolhead on %s", ", ".join(watched))

    def _extruder_position(self):
        """The toolhead's extruder position, which moves only with the
        extruder; None if unknown."""
        toolhead = self.printer.lookup_object("toolhead", None)
        get_position = getattr(toolhead, "get_position", None)
        if not callable(get_position):
            return None
        position = get_position()
        return position[3] if len(position) > 3 else None

    def _slot_position(self, box_stepper):
        """Where Klipper has moved the slot's motor to, in mm; None if
        unknown."""
        stepper = getattr(box_stepper, "stepper", None)
        try:
            return stepper.get_mcu_position() * stepper.get_step_dist()
        except Exception:
            return None

    def _feeds(self):
        """How many feeds the Boxes have started, as vo_box_watch counts
        their `MCB_STATE` 2; None without it."""
        watch = self.printer.lookup_object("vo_box_watch", None)
        boxes = getattr(watch, "boxes", None)
        if not isinstance(boxes, dict):
            return None
        try:
            return sum(box.feeds for box in boxes.values())
        except Exception:
            return None

    def _buffer_switch(self):
        """What QIDI last read from the Box buffer switch: 1 asks for a
        feed."""
        autofeed = self.printer.lookup_object("box_autofeed", None)
        return {1: "pressed", 0: "released"}.get(
            getattr(autofeed, "limit_a_state", None), "unknown")

    def _toolhead_filament(self):
        """The toolhead sensor: True with filament, None if unknown."""
        sensor = self.printer.lookup_object(TOOLHEAD_SENSOR, None)
        # QIDI's runout helper starts at False but stores the sensor's 0 or 1
        # once it changes.
        present = getattr(getattr(sensor, "runout_helper", None),
                          "filament_present", None)
        return None if present is None else bool(present)

    def _hub_filament(self):
        """The Box hub sensor: True with filament, None if unknown."""
        extras = self.printer.lookup_object("box_extras", None)
        state = getattr(extras, "b_endstop_state", None)
        return None if state is None else not state

    def _wrap_toolhead_unload(self, slot, stepper, original):
        def extruder_unload_single_func(*args, **kwargs):
            real = stepper.gcode
            if isinstance(real, _UnloadWatch):
                return original(*args, **kwargs)
            watch = _UnloadWatch(
                real, self._toolhead_filament, self._extruder_position,
                lambda: self._slot_position(stepper),
                lambda watch: self._toolhead_stuck(slot, watch))
            before = (self._toolhead_filament(), self._hub_filament(),
                      self._feeds())
            stepper.gcode = watch
            unhook = self._reset_clock_before_sync(slot, stepper)
            outcome = "raised"
            try:
                result = original(*args, **kwargs)
                outcome = "returned %r" % (result,)
                return result
            except Exception as e:
                outcome = "raised %s: %s" % (type(e).__name__, e)
                if watch.stopped:
                    self._release_slot(slot, stepper)
                raise
            finally:
                if stepper.gcode is watch:
                    stepper.gcode = real
                unhook()
                try:
                    self._log_unload(slot, before, watch, outcome)
                except Exception:
                    logging.exception("vo_box_flow_recovery: logging the "
                                      "unload failed")
        return extruder_unload_single_func

    def _release_slot(self, slot, box_stepper):
        """After Valve Oil stopped QIDI's unload, which skips QIDI's own
        cleanup: untie the slot from the extruder and switch its motor off
        in Klipper, as QIDI's unload does after its pull-back and when it
        fails itself."""
        for name in ("sync_unbind_extruder", "disable_stepper"):
            method = getattr(box_stepper, name, None)
            if name == "sync_unbind_extruder" and not callable(method):
                method = self._unbind_slot(box_stepper)
            if not callable(method):
                continue
            try:
                method()
            except Exception:
                logging.exception("vo_box_flow_recovery: %s of %s after the "
                                  "stopped unload failed", name,
                                  slot_label(slot))

    @staticmethod
    def _unbind_slot(box_stepper):
        """The Q2's box_stepper build has no sync_unbind_extruder, so the
        slot's extruder stepper is untied from the extruder directly, as that
        method does on the other printers' builds; None without one."""
        sync = getattr(getattr(box_stepper, "extruder_stepper", None),
                       "sync_to_extruder", None)
        return (lambda: sync("")) if callable(sync) else None

    def _reset_clock_before_sync(self, slot, box_stepper):
        """Reset the slot's step clock right before QIDI's unload ties the
        slot to the extruder; returns what undoes the hook."""
        extruder_stepper = getattr(box_stepper, "extruder_stepper", None)
        sync = getattr(extruder_stepper, "sync_to_extruder", None)
        mcu_stepper = getattr(extruder_stepper, "stepper", None)
        if not callable(sync) or self._feed_device(mcu_stepper) is None \
                or not callable(getattr(mcu_stepper, "note_homing_end", None)):
            return lambda: None
        own = "sync_to_extruder" in vars(extruder_stepper)
        done = []

        def sync_to_extruder(extruder_name, *args, **kwargs):
            if extruder_name and not done:
                done.append(True)
                try:
                    self._reset_slot_clock(slot, mcu_stepper,
                                           "before the unload's pull-back")
                except Exception:
                    logging.exception("vo_box_flow_recovery: resetting %s's "
                                      "step clock failed", slot_label(slot))
            return sync(extruder_name, *args, **kwargs)
        extruder_stepper.sync_to_extruder = sync_to_extruder

        def unhook():
            if vars(extruder_stepper).get("sync_to_extruder") \
                    is not sync_to_extruder:
                return
            if own:
                extruder_stepper.sync_to_extruder = sync
            else:
                del extruder_stepper.sync_to_extruder
        return unhook

    def _reset_slot_clock(self, slot, mcu_stepper, when):
        """Stop auto-feed on the slot's Box and reset the slot's step clock,
        once Klipper's moves are done; False if auto-feed can't be stopped,
        which leaves the clock as it is."""
        toolhead = self.printer.lookup_object("toolhead")
        toolhead.wait_moves()
        if not self._stop_feeds(mcu_stepper):
            logging.info("vo_box_flow_recovery: %s step clock not reset %s: "
                         "its Box's auto-feed can't be stopped here",
                         slot_label(slot), when)
            return False
        toolhead.flush_step_generation()
        mcu_stepper.note_homing_end()
        logging.info("vo_box_flow_recovery: %s step clock reset %s",
                     slot_label(slot), when)
        return True

    # ---------------------------------------------------- QIDI's auto-feed
    def _feed_device(self, mcu_stepper):
        """QIDI's auto-feed device on the Box that drives MCU_STEPPER, as
        box_autofeed keeps one per Box MCU, or None."""
        autofeed = self.printer.lookup_object("box_autofeed", None)
        devices = getattr(autofeed, "_dev_by_mcu", None)
        get_mcu = getattr(mcu_stepper, "get_mcu", None)
        if not isinstance(devices, dict) or not callable(get_mcu):
            return None
        device = devices.get(get_mcu())
        if not isinstance(device, dict) \
                or not isinstance(device.get("oid"), int) \
                or not all(callable(getattr(device.get(name), "send", None))
                           for name in ("cmd_mcb_abort", "cmd_set_limit_a")):
            return None
        return device

    def _can_wait(self):
        # Klipper's reactor can pause anywhere on its own thread, but not in
        # the serial reader's thread that runs MCU reply handlers.
        return threading.current_thread() is threading.main_thread()

    def _stop_feeds(self, mcu_stepper, slot=None):
        """Stop auto-feed on the Box that drives MCU_STEPPER, whatever slot
        it is set up on, and wait until a feed it stopped has put its slot's
        step clock back; False if it can't be done here. With SLOT, the slot
        QIDI is about to arm, first wait for Klipper's queued moves."""
        device = self._feed_device(mcu_stepper)
        if device is None or not self._can_wait():
            return False
        oid = device["oid"]
        # An abort that lands in the 10 ms after a feed's last step only
        # switches the motor off, and the Box then starts the next feed
        # itself while the buffer signal says to. So the Box is told first
        # that the buffer wants no feed, then aborted twice, each time
        # waiting for it to put a stopped feed's clock back. QIDI's record
        # of the buffer switch is left alone: its next arm sends it again.
        device["cmd_set_limit_a"].send([oid, 0])
        if slot is not None:
            self._wait_for_moves(slot)
        for _ in range(2):
            device["cmd_mcb_abort"].send([oid])
            self.reactor.pause(self.reactor.monotonic() + FEED_ABORT_SETTLE)
        return True

    def _wait_for_moves(self, slot):
        """Before QIDI arms auto-feed on SLOT: wait until Klipper's queued
        moves have run. A feed the Box starts at the arm queues its steps
        behind any slot move still queued, such as the pulls TIGHTEN_FILAMENT
        queues seconds ahead before it arms, and on QIDI's Box firmware the
        next feeds then queue behind those until the Box's move queue is
        full."""
        start = self.reactor.monotonic()
        self.printer.lookup_object("toolhead").wait_moves()
        waited = self.reactor.monotonic() - start
        if waited >= MOVES_WAIT_LOGGED:
            logging.info("vo_box_flow_recovery: waited %.1f s for Klipper's "
                         "queued moves before QIDI armed auto-feed on %s",
                         waited, slot_label(slot))

    def _watched_box(self, mcu_stepper):
        """vo_box_watch's record of the Box that drives MCU_STEPPER, or
        None."""
        watch = self.printer.lookup_object("vo_box_watch", None)
        boxes = getattr(watch, "boxes", None)
        try:
            return boxes.get(mcu_stepper.get_mcu().get_name())
        except Exception:
            return None

    def _aborted_feeds(self, mcu_stepper):
        """How many feeds an abort has stopped on the Box of MCU_STEPPER, as
        vo_box_watch counts the Box's MCB_ABORT replies, which the Box sends
        only for an abort that finds a feed running."""
        counts = getattr(self._watched_box(mcu_stepper), "unhandled", None)
        return counts.get("MCB_ABORT", 0) if isinstance(counts, dict) else 0

    def _feeding(self, mcu_stepper, stopped=False):
        """The slot vo_box_watch has the Box of MCU_STEPPER feeding, or that
        a feed was just STOPPED on, and the Box's number; None if no feed is
        known to be running."""
        box = self._watched_box(mcu_stepper)
        if box is None or not (stopped or getattr(box, "feeding", False)):
            return None
        slot = (getattr(box, "slots", None) or {}).get(
            getattr(box, "active", None))
        return getattr(slot, "label", "unknown"), getattr(box, "number", "?")

    def _guard_auto_feed_arms(self):
        autofeed = self.printer.lookup_object("box_autofeed", None)
        original = getattr(autofeed, "auto_start", None)
        devices = getattr(autofeed, "_dev_by_mcu", None)
        if not callable(original) or not isinstance(devices, dict):
            logging.info("vo_box_flow_recovery: QIDI's Box auto-feed not "
                         "found; its arms are left as QIDI's")
            return
        self._autofeed = autofeed

        # Another module may wrap auto_start too; this calls whatever was
        # there before it.
        def auto_start(*args, **kwargs):
            try:
                self._before_arm(args, kwargs)
            except Exception:
                logging.exception("vo_box_flow_recovery: stopping auto-feed "
                                  "before QIDI's arm failed")
            return original(*args, **kwargs)
        autofeed.auto_start = auto_start
        logging.info("vo_box_flow_recovery: QIDI's auto-feed arms stop a "
                     "running feed first")

    def _before_arm(self, args, kwargs):
        """QIDI's box_autofeed.auto_start(v, a, lmax, dir, sync_stepper) is
        about to set auto-feed up on a slot, dropping any feed running on
        that slot's Box without putting its step clock back: stop the feed
        first."""
        box_stepper = args[4] if len(args) > 4 else kwargs.get("sync_stepper")
        slot = getattr(box_stepper, "stepper_name", None)
        mcu_stepper = getattr(box_stepper, "stepper", None)
        if not isinstance(slot, str):
            return
        self._arms[slot] = (tuple(args), dict(kwargs))
        feeding = self._feeding(mcu_stepper)
        aborted = self._aborted_feeds(mcu_stepper)
        if not self._stop_feeds(mcu_stepper, slot=slot):
            logging.info("vo_box_flow_recovery: QIDI armed auto-feed on %s "
                         "without a running feed stopped first: %s",
                         slot_label(slot),
                         "its Box's auto-feed wasn't found"
                         if self._can_wait() else "Klipper can't wait here")
            return
        # A feed that started just before the stop is known only from the
        # Box's answer to the abort, which comes while the stop waits.
        if feeding is None and self._aborted_feeds(mcu_stepper) > aborted:
            feeding = self._feeding(mcu_stepper, stopped=True)
        if feeding is not None:
            logging.info("vo_box_flow_recovery: auto-feed was feeding slot %s "
                         "(Box %s) when QIDI armed it on %s; the feed was "
                         "stopped first and the Box put the slot's step clock "
                         "back", feeding[0], feeding[1], slot_label(slot))

    def hold_auto_feed(self, slot, mcu_stepper):
        """Before Valve Oil moves SLOT's motor (vo_box_slot_jog): when QIDI's
        auto-feed is set up on that slot, stop it and reset the slot's step
        clock. Returns whether QIDI had it armed there, for
        rearm_auto_feed()."""
        autofeed = self._autofeed
        if autofeed is None or slot not in (
                getattr(autofeed, "bind_stepper", None),
                getattr(autofeed, "active_slot", None)):
            return False
        armed = getattr(autofeed, "bind_stepper", None) == slot
        return self._reset_slot_clock(
            slot, mcu_stepper, "before Valve Oil moves it") and armed

    def rearm_auto_feed(self, slot):
        """After Valve Oil moved SLOT's motor: arm auto-feed on it again as
        QIDI last did, when QIDI still has it armed there."""
        autofeed = self._autofeed
        arm = self._arms.get(slot)
        if autofeed is None or getattr(autofeed, "bind_stepper", None) != slot:
            return
        if arm is None:
            logging.info("vo_box_flow_recovery: auto-feed on %s left off "
                         "after Valve Oil moved it: QIDI's arm wasn't seen; "
                         "QIDI arms it again at its next load, print start, "
                         "or tool change", slot_label(slot))
            return
        autofeed.auto_start(*arm[0], **arm[1])
        logging.info("vo_box_flow_recovery: auto-feed on %s armed again after "
                     "Valve Oil moved it", slot_label(slot))

    def _log_unload(self, slot, before, watch, outcome):
        def state(value):
            return {True: "filament", False: "clear"}.get(value, "unknown")
        after = (self._toolhead_filament(), self._hub_filament())
        cleared = "" if watch.cleared_at is None else \
            ", cleared after %s mm" % (_mm(watch.cleared_at),)
        def mm(value):
            return "unknown" if value is None \
                else "%s mm" % (_mm(round(value, 1)),)
        feeds = self._feeds()
        if feeds is None or before[2] is None:
            buffer = "unknown"
        else:
            buffer = ("%d feeds before it since the last unload from the "
                      "toolhead, %d during it"
                      % (before[2] - self._feeds_at_unload,
                         feeds - before[2]))
            self._feeds_at_unload = feeds
        logging.info(
            "vo_box_flow_recovery: %s unload from the toolhead: toolhead "
            "sensor %s -> %s%s; hub sensor %s -> %s; extruder pulled back %s "
            "mm, %s of them after its pull-back, and moved %s; slot motor "
            "moved %s during the pulls; Box auto-feed %s, buffer switch %s; %s",
            slot_label(slot), state(before[0]), state(after[0]), cleared,
            state(before[1]), state(after[1]), _mm(watch.pulled), _mm(watch.extra),
            mm(watch.moved), mm(watch.slot_moved), buffer,
            self._buffer_switch(), outcome)

    def _toolhead_stuck(self, slot, watch):
        if watch.skipped:
            part = self._cancelled_part()
            message = (
                "Box unload of %s stopped: Klipper didn't move the extruder "
                "for the %s mm of pull-back QIDI's unload asked for%s, so the "
                "toolhead filament sensor still detects filament and the Box "
                "hasn't pulled it. Check that the extruder turns"
                % (slot_label(slot), _mm(watch.pulled),
                   "" if part is None else
                   " because the print is inside %s, a cancelled part, where "
                   "Klipper drops every move" % (part,)))
        else:
            message = (
                "Box unload of %s stopped: the toolhead filament sensor still "
                "detects filament after the extruder pulled it back %s mm, %s "
                "mm more than its %s mm pull-back. Something is holding the "
                "filament, at the toolhead, such as a cutter blade that hasn't "
                "sprung back or a swollen cut end, or in the Box, such as a "
                "slot feeder that won't turn, so the Box hasn't pulled it, and "
                "QIDI's further pulls would only grind it. Free the filament"
                % (slot_label(slot), _mm(watch.pulled), _mm(watch.extra),
                   _mm(watch.pullback)))
        # A print's tool change says how to resume after the message.
        if not self._tool_change:
            if self._task() is not None:
                message += (", then FLOW_RETRY tries the unload again, or "
                            "FLOW_STOP ends it.")
            else:
                message += ", then unload again."
        logging.warning("vo_box_flow_recovery: %s", message)
        return self.printer.command_error(message)

    # ------------------------------------------------------ cancelled parts
    def _watch_cancelled_parts(self):
        exclude = self.printer.lookup_object("exclude_object", None)
        in_cancelled_part = getattr(exclude, "_test_in_excluded_region", None)
        if not callable(in_cancelled_part):
            logging.info("vo_box_flow_recovery: cancelled parts not "
                         "watched: Klipper's exclude_object not found")
            return
        self._exclude = exclude
        self._in_cancelled_part = in_cancelled_part

        def drops_moves():
            return in_cancelled_part() \
                and not self._moves_through_cancelled_parts()
        exclude._test_in_excluded_region = drops_moves
        for name, handler in (
                ("EXCLUDE_OBJECT_START", self.cmd_EXCLUDE_OBJECT_START),
                ("EXCLUDE_OBJECT_END", self.cmd_EXCLUDE_OBJECT_END),
                ("TOOL_CHANGE_START", self.cmd_TOOL_CHANGE_START),
                ("TOOL_CHANGE_END", self.cmd_TOOL_CHANGE_END)):
            self._wrap_command(name, handler)
        logging.info("vo_box_flow_recovery: moves go through cancelled "
                     "parts during filament changes and pauses")
        self._watch_power_loss_resume()

    def _watch_power_loss_resume(self):
        sdcard = self.printer.lookup_object("virtual_sdcard", None)
        set_state = getattr(sdcard, "_set_printer_state_internal", None)
        if not callable(set_state):
            return
        for name, expected in POWER_LOSS_RESUME.items():
            if source_hash(getattr(type(sdcard), name, None)) != expected:
                logging.info("vo_box_flow_recovery: power-loss resume left "
                             "as QIDI's: its %s differs from the version "
                             "this was written for", name)
                return

        def set_printer_state(*args, **kwargs):
            set_state(*args, **kwargs)
            restore = getattr(sdcard, "_printer_off_power_resume", None)
            if callable(restore) and args:
                self._resume_from_toolhead(restore, args[0])
            if callable(restore):
                recorded = _recorded_file_position(args[0] if args else None)
                sdcard._printer_off_power_resume = \
                    lambda: self._resume_after_power_loss(sdcard, restore,
                                                          recorded)
        set_printer_state.__wrapped__ = set_state
        sdcard._set_printer_state_internal = set_printer_state
        logging.info("vo_box_flow_recovery: power-loss resume keeps "
                     "cancelled parts skipped, holds the G-code lock, ends a "
                     "failed restore with on_error_gcode, and doesn't run "
                     "the start G-code again after the first layer starts")

    def _recorded_toolhead_z(self, params):
        """The toolhead Z the resume record holds, or None without a usable
        one."""
        raw = params.get(TOOLHEAD_KEY) if isinstance(params, dict) else None
        try:
            if isinstance(raw, str):
                raw = json.loads(raw)
            z = float(raw[2])
        except (TypeError, ValueError, IndexError, KeyError):
            return None
        toolhead = self.printer.lookup_object("toolhead")
        status = toolhead.get_status(self.reactor.monotonic())
        low, high = status["axis_minimum"][2], status["axis_maximum"][2]
        if not low <= z <= high:
            logging.info("vo_box_flow_recovery: power-loss resume left as "
                         "QIDI's: the recorded toolhead Z %.3f is outside "
                         "%.3f to %.3f", z, low, high)
            return None
        return z

    def _resume_from_toolhead(self, restore, params):
        """Make QIDI's resume script take the toolhead to be where the record
        says it is, and lift to at least there before homing X and Y."""
        z = self._recorded_toolhead_z(params)
        if z is None:
            return
        lines = next((cell.cell_contents
                      for cell in getattr(restore, "__closure__", None) or ()
                      if isinstance(cell.cell_contents, list)
                      and any(isinstance(line, str)
                              and line.startswith(KINEMATIC_LINE)
                              for line in cell.cell_contents)), None)
        if lines is None:
            return
        at = next(i for i, line in enumerate(lines)
                  if isinstance(line, str) and line.startswith(KINEMATIC_LINE))
        homing = next((i for i, line in enumerate(lines)
                       if line == "G28 X Y"), None)
        lift = next((i for i in range(at + 1, homing or at + 1)
                     if lines[i].startswith("G1 Z")), None)
        words = lines[at].split()
        z_word = next((i for i, word in enumerate(words)
                       if word.startswith("Z=")), None)
        if homing is None or lift is None or z_word is None:
            return
        try:
            lifted = float(lines[lift].split()[1][1:])
        except (IndexError, ValueError):
            return
        words[z_word] = "Z=%.3f" % (z,)
        lines[at] = " ".join(words)
        lines[lift] = "G1 Z%.3f F300" % (max(lifted, z),)
        logging.info("vo_box_flow_recovery: power-loss resume starts from "
                     "the recorded toolhead Z %.3f: %s; %s", z, lines[at],
                     lines[lift])

    def _resume_after_power_loss(self, sdcard, restore, recorded=None):
        """Run QIDI's restore under the G-code lock, from the first layer's
        start at the earliest once the record is past it, then put the print
        back inside the part and filament change its file restarts in. A
        restore that fails runs on_error_gcode before QIDI's error path."""
        mutex = self.gcode.get_mutex()
        # As the print loop does between lines: wait while a command holds
        # the lock, unless that command waits for the print to stop.
        while mutex.test() and not sdcard.must_pause_work:
            self.reactor.pause(self.reactor.monotonic() + LOCK_POLL)
        lock = mutex if not mutex.test() else contextlib.nullcontext()
        if lock is not mutex:
            logging.info("vo_box_flow_recovery: power-loss resume runs "
                         "without the G-code lock: the command holding it "
                         "waits for the print to stop")
        with lock:
            try:
                self._restart_after_start_gcode(sdcard, recorded)
                restore()
                self._restore_cancelled_part(sdcard)
            except Exception:
                self._end_failed_resume(sdcard)
                raise

    def _end_failed_resume(self, sdcard):
        """Run on_error_gcode, as QIDI's print loop does for a line that
        fails, which QIDI's restore error path skips."""
        logging.exception("vo_box_flow_recovery: power-loss resume failed; "
                          "running on_error_gcode")
        template = getattr(sdcard, "on_error_gcode", None)
        if not hasattr(template, "render"):
            return
        # As for a print line, so a cancel in it doesn't wait for this
        # handler to stop.
        from_sd, sdcard.cmd_from_sd = sdcard.cmd_from_sd, True
        try:
            self.gcode.run_script_from_command(template.render())
        except Exception:
            logging.exception("vo_box_flow_recovery: on_error_gcode after a "
                              "failed power-loss resume")
        finally:
            sdcard.cmd_from_sd = from_sd

    def _restart_after_start_gcode(self, sdcard, recorded):
        """Move QIDI's restart point up to the first layer's start when it is
        inside the start G-code and the record is past it."""
        restart = sdcard.file_position
        if recorded is None or recorded <= restart:
            return
        try:
            start = first_layer_after(
                sdcard.current_file.fileno(), restart, recorded,
                lambda: self.reactor.pause(self.reactor.monotonic()))
        except (AttributeError, OSError, ValueError):
            logging.exception("vo_box_flow_recovery: finding where a "
                              "power-loss resume's first layer starts failed")
            return
        if start is None:
            return
        logging.info("vo_box_flow_recovery: power-loss resume restarts at "
                     "byte %d, where the first layer starts, not at byte %d "
                     "in the start G-code; recorded at byte %d", start,
                     restart, recorded)
        sdcard.current_file.seek(start)
        sdcard.file_position = start

    def _restore_cancelled_part(self, sdcard):
        """Put the print back inside the part and filament change its file
        restarts in, when parts were cancelled."""
        cancelled = self._exclude.get_status().get("excluded_objects")
        if not cancelled:
            return
        pos = sdcard.file_position
        try:
            part, filament_change = marks_before(
                sdcard.current_file.fileno(), pos,
                lambda: self.reactor.pause(self.reactor.monotonic()))
        except (AttributeError, OSError, ValueError):
            logging.exception("vo_box_flow_recovery: finding the part a "
                              "power-loss resume restarts in failed")
            return
        logging.info("vo_box_flow_recovery: power-loss resume restarts at "
                     "byte %d %s%s; cancelled: %s", pos,
                     "after %s" % (part,) if part else "outside every part",
                     ", inside a filament change" if filament_change else "",
                     ", ".join(cancelled))
        if part is not None:
            self._learn_extruder_position()
            self.gcode.run_script_from_command(part)
        if filament_change:
            self._filament_change = True
            # The change's lines before the restart, its lift and move to
            # the chute among them, don't run again, and a change longer than
            # QIDI's 4 KiB restarts after them: go to the chute before the
            # rest of the change pushes filament out where QIDI put the
            # toolhead back.
            logging.info("vo_box_flow_recovery: power-loss resume restarts "
                         "inside a filament change; to the chute first")
            self.gcode.run_script_from_command(CHUTE_SCRIPT)

    def _learn_extruder_position(self):
        """exclude_object lets the first 5 extrusions through once it starts
        watching, to learn where the extruder is, and QIDI's resume starts it
        again. The resume has put the extruder back, so take it as learned
        before a cancelled part's moves would print."""
        exclude = self._exclude
        if getattr(exclude, "initial_extrusion_moves", 0) > 0 \
                and getattr(exclude, "next_transform", None) is not None:
            exclude.max_position_extruded = max(
                exclude.max_position_extruded,
                exclude.last_position_extruded[3])
            exclude.initial_extrusion_moves = 0

    def _moves_through_cancelled_parts(self):
        # pause_resume is paused from the start of PAUSE, so the pause's own
        # retract, lift, and park go through; print_stats says paused only
        # once the PAUSE line has finished.
        pause_resume = self.printer.lookup_object("pause_resume", None)
        return self._filament_change or self._tool_change \
            or bool(getattr(pause_resume, "is_paused", False)) \
            or self._print_state() == "paused"

    def _drops_moves(self):
        """Whether a move now would be dropped in a cancelled part."""
        return self._exclude is not None \
            and bool(self._exclude._test_in_excluded_region())

    def _cancelled_part(self):
        """The cancelled part the print is inside, or None."""
        status = getattr(self._exclude, "get_status", None)
        if not callable(status):
            return None
        status = status()
        current = status.get("current_object")
        return current if current is not None \
            and current in (status.get("excluded_objects") or ()) else None

    def _leave_cancelled_part(self):
        """Raise the nozzle straight up to the G-code's height, from where
        the moves dropped in a cancelled part left it."""
        try:
            self.gcode.run_script_from_command(LIFT_SCRIPT)
        except Exception:
            logging.exception("vo_box_flow_recovery: raising the nozzle "
                              "out of a cancelled part failed")
            try:
                self.gcode.run_script_from_command(
                    "RESTORE_GCODE_STATE NAME=%s" % (LIFT_STATE,))
            except Exception:
                logging.exception("vo_box_flow_recovery: restoring the "
                                  "G-code state failed")

    def _start_moving(self, flag):
        """Set FLAG so moves go through cancelled parts, raising the nozzle
        first if moves were being dropped."""
        part = self._cancelled_part() if self._drops_moves() else None
        setattr(self, flag, True)
        if part is not None:
            logging.info("vo_box_flow_recovery: filament change inside "
                         "cancelled part %s; its moves go through until it "
                         "ends", part)
            self._leave_cancelled_part()

    def _end_filament_change(self):
        self._filament_change = False

    def cmd_EXCLUDE_OBJECT_START(self, gcmd):
        self._end_filament_change()
        return self.originals["EXCLUDE_OBJECT_START"](gcmd)

    def cmd_EXCLUDE_OBJECT_END(self, gcmd):
        self._end_filament_change()
        return self.originals["EXCLUDE_OBJECT_END"](gcmd)

    def cmd_TOOL_CHANGE_START(self, gcmd):
        if self._print_state() in ("printing", "paused"):
            self._start_moving("_filament_change")
        self._qidi_tool_change = True
        result = self.originals["TOOL_CHANGE_START"](gcmd)
        self._buffer_monitoring(False)
        return result

    def cmd_TOOL_CHANGE_END(self, gcmd):
        self._qidi_tool_change = False
        try:
            if self._print_state() == "printing":
                self._buffer_feed_after_change()
        finally:
            # QIDI's end always runs, so its move transform never outlives
            # the change.
            try:
                result = self.originals["TOOL_CHANGE_END"](gcmd)
            finally:
                self._end_filament_change()
        return result

    def _buffer_monitored(self):
        """Whether this printer's Box feeds through QIDI's buffer monitoring
        (_vo_printer's box_buffer_monitoring) and the Box is on; QIDI's
        commands refuse with it off."""
        profile = self.printer.lookup_object("gcode_macro _vo_printer", None)
        if not getattr(profile, "variables", {}).get("box_buffer_monitoring"):
            return False
        save_variables = self.printer.lookup_object("save_variables", None)
        variables = getattr(save_variables, "allVariables", None) or {}
        handlers = getattr(self.gcode, "ready_gcode_handlers", {})
        return variables.get("enable_box") == 1 \
            and bool(variables.get("box_count", 0)) \
            and "BUFFER_MONITORING" in handlers \
            and "INIT_SYNC_BUFFER_STATE" in handlers

    def _buffer_monitoring(self, on):
        """Turns QIDI's buffer monitoring ON or off where the Box feeds
        through it."""
        if self._buffer_monitored():
            self.gcode.run_script_from_command(
                "BUFFER_MONITORING ENABLE=%d" % (int(on),))

    def _buffer_feed_after_change(self):
        """Before QIDI's TOOL_CHANGE_END, as QIDI's Q2 change G-code does:
        reset the buffer with the loaded slot geared to the extruder again,
        and turn monitoring on, which keeps TOOL_CHANGE_END's own reset from
        ungearing it. Change G-code that already did, QIDI's, is left alone."""
        if not self._buffer_monitored():
            return
        box_extras = self.printer.lookup_object("box_extras", None)
        if getattr(box_extras, "buffer_enabled", False):
            return
        self.gcode.run_script_from_command(
            "INIT_SYNC_BUFFER_STATE\nBUFFER_MONITORING ENABLE=1")

    def _handle_reset_file(self):
        """A print starting or a cancel ends a QIDI tool change that never
        got its TOOL_CHANGE_END, with QIDI's own TOOL_CHANGE_END."""
        self._end_filament_change()
        if not self._qidi_tool_change \
                or "TOOL_CHANGE_END" not in self.originals:
            return
        self._qidi_tool_change = False
        logging.info("vo_box_flow_recovery: ending a tool change that had "
                     "no TOOL_CHANGE_END")
        try:
            self.originals["TOOL_CHANGE_END"](self.gcode.create_gcode_command(
                "TOOL_CHANGE_END", "TOOL_CHANGE_END", {}))
        except Exception:
            logging.exception("vo_box_flow_recovery: ending the tool change "
                              "failed")

    # ------------------------------------------------------------- cold flows
    def _cold_flow(self, flow_id, asked=True):
        """Whether flow FLOW_ID can run cold; says why not when ASKED."""
        steps = (getattr(self.manager, "FLOW_MAP", None) or {}).get(flow_id)
        if steps is None:
            if not asked:
                logging.info("vo_box_flow_recovery: flow %s heats: not "
                             "recognized", flow_id)
                return False
            raise self.printer.command_error(
                "Box flow %s not run: COLD=1 doesn't recognize it. Run the "
                "command without COLD=1 to heat the nozzle." % (flow_id,))
        others = [step for step in steps if step not in COLD_STEPS]
        if others:
            message = ("Box flow %s heats the nozzle: COLD=1 covers only "
                       "unload and eject steps, not %s."
                       % (flow_id, ", ".join(others)))
            logging.info("vo_box_flow_recovery: %s", message)
            if asked:
                self.gcode.respond_info(message)
            return False
        logging.info("vo_box_flow_recovery: flow %s runs cold: %s",
                     flow_id, ", ".join(steps) or "no steps")
        return True

    @contextlib.contextmanager
    def _cold(self):
        """Cold retracts allowed and M109 skipped."""
        cold_cut = self.printer.lookup_object("vo_cold_cut", None)
        with cold_cut.cold_retracts():
            heat = self.gcode.register_command("M109", None)

            def skip_heat(gcmd):
                logging.info("vo_box_flow_recovery: cold Box flow skipped "
                             "%s", gcmd.get_commandline())

            if heat is not None:
                self.gcode.register_command("M109", skip_heat)
            resume = self.printer.lookup_object("gcode_macro RESUME_PRINT",
                                                None)
            # With the flow's temperature cleared, QIDI's unload step heats
            # to RESUME_PRINT's saved_extruder_temp. The Q2's RESUME_PRINT
            # has none, so a cold flow lends it the 0 the other printers'
            # RESUME_PRINT starts with, for the M109 skipped here.
            lent = resume is not None and \
                "saved_extruder_temp" not in resume.variables
            if lent:
                resume.variables = dict(resume.variables,
                                        saved_extruder_temp=0)
            try:
                yield
            finally:
                if lent:
                    variables = dict(resume.variables)
                    variables.pop("saved_extruder_temp", None)
                    resume.variables = variables
                if heat is not None:
                    self.gcode.register_command("M109", None)
                    self.gcode.register_command(
                        "M109", heat, desc=self.gcode.gcode_help.get("M109"))

    @contextlib.contextmanager
    def _straight_to_cut(self, flow_id):
        """For a cold flow FLOW_ID that starts with a heat step and then its
        cut, the heat step runs without its MOVE_TO_TRASH."""
        steps = (getattr(self.manager, "FLOW_MAP", None) or {}).get(flow_id) \
            if flow_id is not None else None
        method_map = getattr(self.manager, "method_map", None)
        if not steps or len(steps) < 2 or steps[0] not in HEAT_STEPS \
                or steps[1] not in CUT_STEPS \
                or not isinstance(method_map, dict) \
                or method_map.get(steps[0]) is None:
            yield
            return
        heat_step = method_map[steps[0]]

        def heat_without_park(*args, **kwargs):
            park = self.gcode.register_command(PARK, None)

            def skip_park(gcmd):
                logging.info("vo_box_flow_recovery: cold Box flow skipped "
                             "%s before its cut", PARK)

            if park is not None:
                self.gcode.register_command(PARK, skip_park)
            try:
                return heat_step(*args, **kwargs)
            finally:
                if park is not None:
                    self.gcode.register_command(PARK, None)
                    self.gcode.register_command(
                        PARK, park, desc=self.gcode.gcode_help.get(PARK))

        method_map[steps[0]] = heat_without_park
        try:
            yield
        finally:
            if method_map.get(steps[0]) is heat_without_park:
                method_map[steps[0]] = heat_step

    def _absolute_positioning(self):
        if self._print_state() in ("printing", "paused"):
            return
        gcode_move = self.printer.lookup_object("gcode_move", None)
        if gcode_move is None or getattr(gcode_move, "absolute_coord", True):
            return
        gcode_move.absolute_coord = True
        logging.info("vo_box_flow_recovery: relative positioning was on; "
                     "switched to absolute for the Box flow")

    def _pause_after_error(self, error):
        task = self._task()
        step = getattr(task, "current_step", None)
        if task is None or not step or self.printer.is_shutdown() \
                or getattr(task, "is_paused", False) \
                or getattr(task, "is_cancelled", False):
            return
        task.is_paused = True
        logging.info("vo_box_flow_recovery: step %s raised %s: %s; flow "
                     "paused", step, type(error).__name__, error)
        # QIDI's own words for a failed step, which Fluidd's Box card reads.
        self.gcode.respond_info("Step %s failed. Pausing flow." % (step,))

    # -------------------------------------------------------------- flow stop
    def _wrap_stop(self, original):
        def stop(*args, **kwargs):
            had_task = self._task() is not None
            state = self._print_state()
            holds_lock = greenlet.getcurrent() in self._locked
            real = self.manager.gcode
            scripts = _StopScripts(real, holds_lock)
            self.manager.gcode = scripts
            try:
                result = original(*args, **kwargs)
            finally:
                if self.manager.gcode is scripts:
                    self.manager.gcode = real
            if had_task:
                try:
                    self._after_stop(scripts, state)
                except Exception:
                    logging.exception("vo_box_flow_recovery: heater "
                                      "handling after a flow stop failed")
            return result
        return stop

    def _after_stop(self, scripts, state):
        if state in ("printing", "paused"):
            message = ("Box flow stopped. The nozzle stays hot because a "
                       "print is %s." % (state,))
        else:
            if scripts.holds_lock:
                self.gcode.run_script_from_command(HEATER_OFF)
            else:
                self.gcode.run_script(HEATER_OFF)
            message = "Box flow stopped. Nozzle heater off."
        logging.info("vo_box_flow_recovery: %s", message)
        self.gcode.respond_info(message)

    def _stop_from_command(self):
        """Stop QIDI's current flow from inside a G-code command."""
        current = greenlet.getcurrent()
        self._locked.add(current)
        try:
            self.manager.stop()
        finally:
            self._locked.discard(current)

    def cmd_FLOW_STOP(self, gcmd):
        if self._task() is None:
            gcmd.respond_info("No Box flow is running or paused, so there's "
                              "nothing to stop.")
        current = greenlet.getcurrent()
        self._locked.add(current)
        try:
            return self.originals["FLOW_STOP"](gcmd)
        finally:
            self._locked.discard(current)

    # ------------------------------------------------------------ tool change
    def cmd_T_MANAGER(self, gcmd):
        if self._print_state() in ("printing", "paused"):
            refused = self._tool_on_no_box(gcmd)
            if refused is not None:
                logging.info("vo_box_flow_recovery: %s", refused)
                raise gcmd.error(refused)
            try:
                self._start_moving("_tool_change")
                with self._fan_scope():
                    return self.originals["T_MANAGER"](gcmd)
            except Exception as e:
                if not self._pause_print_after_error(gcmd, e):
                    raise
                return None
            finally:
                self._tool_change = False
        message = ("T%s not run: QIDI's tool change runs only during a print. "
                   "To load a slot, use Load on the QIDI Box card or "
                   "LOAD_FILAMENT_CONTROL SLOT=<n>."
                   % (gcmd.get("T", ""),))
        logging.info("vo_box_flow_recovery: %s", message)
        gcmd.respond_info(message)
        return None

    def _tool_on_no_box(self, gcmd):
        """The refusal of a tool change to a tool whose slot is on no
        connected Box, unless the print file sent it; else None."""
        adapter = getattr(self.controller, "box_adapter", None)
        tracker = self._tracker()
        if type(adapter).__name__ != "BoxAdapterV1" or tracker is None:
            return None
        variables = tracker.variables()
        if str(variables.get("enable_box", 0)) != "1":
            return None
        sdcard = self.printer.lookup_object("virtual_sdcard", None)
        from_file = getattr(sdcard, "is_cmd_from_sd", None)
        if callable(from_file) and from_file():
            return None
        tool = gcmd.get_int("T")
        slot = str(variables.get("value_t%d" % (tool,)) or "slot%d" % (tool,))
        if slot in tracker.slots:
            return None
        if slot == EXTERNAL_SLOT:
            return ("T%d not run: it uses the external spool, which QIDI's "
                    "tool change can't load." % (tool,))
        return ("T%d not run: it uses %s, which is on no connected QIDI Box."
                % (tool, slot_label(slot)))

    # ------------------------------------------------------------ chute wipes
    @contextlib.contextmanager
    def _fan_scope(self):
        """A Box flow or tool change, after which the part fan goes back to
        its speed from when the flow or change started, once a wipe in it
        has turned the fan up."""
        self._take_over_cooldown()
        if not self._fan_scopes and self._fan_restore is None:
            self._fan_before = self._part_fan_speed()
        self._fan_scopes += 1
        try:
            yield
        finally:
            self._fan_scopes -= 1
            if not self._fan_scopes:
                self._wiping = False
                self._fan_before = None
                self._restore_fan()

    def _set_part_fan(self, speed):
        # A cancel's nozzle cooldown, which any other part fan command ends
        # (vo_part_fan), goes on through a wipe and the fan put back after.
        part_fan = self.printer.lookup_object("vo_part_fan", None)
        keep = getattr(part_fan, "keep_cooldown", contextlib.nullcontext)
        with keep():
            self.gcode.run_script_from_command(
                "SET_FAN_SPEED FAN=%s SPEED=%.3f" % (PART_FAN, speed))

    def _part_fan_speed(self):
        fan = self.printer.lookup_object("fan_generic " + PART_FAN, None)
        if fan is None:
            return None
        return fan.get_status(self.reactor.monotonic()).get("speed", 0.) or 0.

    def _nozzle(self):
        """The nozzle's temperature and target, or None."""
        extruder = self.printer.lookup_object("extruder", None)
        if extruder is None:
            return None
        status = extruder.get_status(self.reactor.monotonic())
        return status.get("temperature", 0.), status.get("target", 0.)

    def _restore_fan(self):
        before, self._fan_restore = self._fan_restore, None
        if before is None or self.printer.is_shutdown():
            return
        nozzle = self._nozzle()
        if self._cooldown_timer is not None and nozzle is not None \
                and nozzle[0] >= FAN_OFF_BELOW and not nozzle[1] \
                and self._print_state() not in ("printing", "paused"):
            # Full until the nozzle has cooled, also where QIDI's own wipe
            # turned it off (its external-spool flows do).
            if abs((self._part_fan_speed() or 0.) - 1.) > .005:
                self._set_part_fan(1.)
            self._cooldown_restore = before
            self.reactor.update_timer(
                self._cooldown_timer,
                self.reactor.monotonic() + COOLDOWN_CHECK)
            return
        self._set_part_fan(before)

    def _take_over_cooldown(self):
        """A Box flow starting during a cooldown puts the fan back itself."""
        if self._cooldown_restore is None:
            return
        if self._fan_restore is None:
            self._fan_restore = self._cooldown_restore
        self._cooldown_restore = None
        self.reactor.update_timer(self._cooldown_timer, self.reactor.NEVER)

    def _cooldown_over(self):
        """None while the cooldown goes on, else whether to put the fan
        back."""
        if self._cooldown_restore is None or self.printer.is_shutdown():
            return False
        speed = self._part_fan_speed()
        if speed is None or abs(speed - 1.) > .005:
            # Something else set the fan; its speed stays.
            return False
        nozzle = self._nozzle()
        if nozzle is None or nozzle[0] < FAN_OFF_BELOW or nozzle[1] \
                or self._print_state() in ("printing", "paused"):
            return True
        return None

    def _check_cooldown(self, eventtime):
        over = self._cooldown_over()
        if over is None:
            return eventtime + COOLDOWN_CHECK
        if not over:
            self._cooldown_restore = None
            return self.reactor.NEVER
        # Set the fan in G-code order, checking again once it's this turn.
        try:
            self.gcode.run_script("_VO_CHUTE_FAN_COOLDOWN_END")
        except Exception:
            logging.exception("vo_box_flow_recovery: ending the part fan "
                              "cooldown failed")
            self._cooldown_restore = None
        return self.reactor.NEVER

    def cmd_CHUTE_FAN_COOLDOWN_END(self, gcmd):
        over = self._cooldown_over()
        if over is None:
            # Heating stopped again while this waited; keep checking.
            self.reactor.update_timer(
                self._cooldown_timer,
                self.reactor.monotonic() + COOLDOWN_CHECK)
            return
        before, self._cooldown_restore = self._cooldown_restore, None
        if over:
            self._set_part_fan(before)

    def _chute_wipe(self, name):
        def wipe(gcmd):
            fan = self.printer.lookup_object("fan_generic " + PART_FAN, None)
            if fan is None:
                if name == WIPE_FROM_CHUTE:
                    self._to_chute_first()
                return self.originals[name](gcmd)
            self._take_over_cooldown()
            if self._fan_restore is None:
                if self._fan_scopes and self._fan_before is not None:
                    self._fan_restore = self._fan_before
                else:
                    status = fan.get_status(self.reactor.monotonic())
                    self._fan_restore = status.get("speed", 0.) or 0.
            self._wiping = True
            self._set_part_fan(1.)
            try:
                if name == WIPE_FROM_CHUTE:
                    self._to_chute_first()
                return self.originals[name](gcmd)
            finally:
                if not self._fan_scopes:
                    self._wiping = False
                    self._restore_fan()
        return wipe

    def _to_chute_first(self):
        """Moves a homed toolhead that isn't at the chute there before
        QIDI's WIPE_NOZZLE_DROP, which wipes from where the toolhead is."""
        toolhead = self.printer.lookup_object("toolhead")
        homed = toolhead.get_status(self.reactor.monotonic())["homed_axes"]
        km = self.printer.lookup_object("gcode_macro _km_globals", None)
        if "x" not in homed or "y" not in homed or km is None:
            return
        try:
            park = (float(km.variables["park_x"]),
                    float(km.variables["park_y"]))
        except (KeyError, TypeError, ValueError):
            return
        x, y = toolhead.get_position()[:2]
        if abs(x - park[0]) <= CHUTE_TOLERANCE \
                and abs(y - park[1]) <= CHUTE_TOLERANCE:
            return
        logging.info("vo_box_flow_recovery: WIPE_NOZZLE_DROP from X%.1f "
                     "Y%.1f, moving to the chute first", x, y)
        self.gcode.run_script_from_command(CHUTE_APPROACH)

    def _ran_out_slot(self, error):
        """The slot that ran out when QIDI's tool change hit its auto-reload
        bug, or None for any other error.

        When the loaded slot's inlet is empty and the toolhead sensor still
        detects filament, QIDI's T_MANAGER (box_extras
        filament_printing_manager_box1 on the Max 4 01.01.07.01 and the Plus 5
        and Smart 5 01.01.02.01) purges the rest and then
        calls loaded_stepper.loaded_stepper.switch_next_slot() on the slot
        itself, which raises AttributeError before any flow step runs.
        """
        if not isinstance(error, AttributeError) \
                or "'loaded_stepper'" not in str(error):
            return None
        save_vars = self.printer.lookup_object("save_variables", None)
        variables = getattr(save_vars, "allVariables", None) or {}
        slot = variables.get("last_load_slot")
        return slot if _slot_number(slot) is not None \
            and slot != EXTERNAL_SLOT else None

    def _pause_print_after_error(self, gcmd, error):
        """Pause the print after QIDI's print-time tool change raised, as
        QIDI does after a step that fails; False to let the error end it."""
        if self.printer.is_shutdown():
            return False
        task = self._task()
        step = getattr(task, "current_step", None)
        if task is not None and step \
                and not getattr(task, "is_paused", False) \
                and not getattr(task, "is_cancelled", False):
            extras = self.printer.lookup_object("box_extras", None)
            pause_flow = getattr(extras, "_pause_print_retry_flow", None)
            try:
                if callable(pause_flow):
                    pause_flow(self.manager, step)
                else:
                    task.is_paused = True
            except Exception:
                logging.exception("vo_box_flow_recovery: pausing the tool "
                                  "change flow failed")
        ran_out = self._ran_out_slot(error)
        moved = None
        if ran_out is not None:
            # QIDI never got to its pick, so the runout setting picks here,
            # for when the print next needs the slot that ran out.
            runout = self.printer.lookup_object("vo_box_runout_continue",
                                                None)
            try:
                if hasattr(runout, "move_tools"):
                    moved = runout.move_tools(_slot_number(ran_out))[0]
            except Exception:
                logging.exception("vo_box_flow_recovery: picking the slot "
                                  "after %s ran out failed", ran_out)
        if ran_out is not None:
            if moved is not None:
                after = ("Its tools now use %s, so the print continues from "
                         "it when it needs them."
                         % (slot_label("slot%d" % (moved,)),))
            else:
                after = ("Put filament in %s before the print needs it "
                         "again, or the print pauses there."
                         % (slot_label(ran_out),))
            message = (
                "T%s paused the print: %s ran out of filament. QIDI purged "
                "what was left of it at the waste chute, then a bug in "
                "QIDI's Box code stopped the tool change before it could "
                "switch to another slot. RESUME loads T%s's slot and carries "
                "on printing. %s"
                % (gcmd.get("T", ""), slot_label(ran_out), gcmd.get("T", ""),
                   after))
        else:
            message = ("T%s failed%s: %s. The print is paused; RESUME tries "
                       "the tool change again."
                       % (gcmd.get("T", ""),
                          " at %s" % (step,) if step else "",
                          str(error).rstrip(".")))
        logging.warning("vo_box_flow_recovery: %s (%s: %s)", message,
                        type(error).__name__, error)
        self.gcode.respond_raw("!! " + message)
        if self._print_state() == "printing":
            self.gcode.run_script_from_command("PAUSE")
        return True

    # ------------------------------------------------------------ Box loads
    def _box_enabled(self):
        save_vars = self.printer.lookup_object("save_variables", None)
        variables = getattr(save_vars, "allVariables", None) or {}
        try:
            return int(str(variables.get("enable_box", 0)).strip()) == 1
        except ValueError:
            return False

    def cmd_LOAD_FILAMENT_CONTROL(self, gcmd):
        number = gcmd.get_int("SLOT", None)
        if number is not None and 0 <= number < 16 \
                and not self._box_enabled():
            message = ("Box load of %s not run: Use QIDI Box is off, so the "
                       "Box loads nothing. Turn Use QIDI Box on to load "
                       "from the Box. Unload and eject still work."
                       % slot_label("slot%d" % number))
            logging.info("vo_box_flow_recovery: %s", message)
            raise gcmd.error(message)
        if number == 16:
            try:
                self._record_external_load()
            except Exception:
                logging.exception("vo_box_flow_recovery: external spool "
                                  "load check failed")
        return self.originals["LOAD_FILAMENT_CONTROL"](gcmd)

    def _record_external_load(self):
        """Before the external spool's load into an empty toolhead with the
        Box hub clear, outside a print and a running flow, saves
        last_load_slot as the external spool when it names a Box slot, so
        QIDI's own save of it, which some builds can't parse, is skipped."""
        adapter = getattr(self.controller, "box_adapter", None)
        if type(adapter).__name__ != "BoxAdapterV1":
            return
        tracker = self._tracker()
        if tracker is None or self._print_state() in ("printing", "paused"):
            return
        if self._task() is not None and not self._flow_paused():
            return
        if tracker.toolhead_filament() is not False \
                or tracker.hub_occupied() is not False:
            return
        last = tracker.variables().get("last_load_slot", EXTERNAL_SLOT)
        if not last or last == EXTERNAL_SLOT:
            return
        logging.info("vo_box_flow_recovery: the toolhead and the Box hub are "
                     "clear, so %s isn't loaded; recording the external "
                     "spool before its load", slot_label(last))
        self.gcode.run_script_from_command(
            "SAVE_VARIABLE VARIABLE=last_load_slot VALUE='\"%s\"'"
            % EXTERNAL_SLOT)

    # --------------------------------------------------- unload and eject
    def cmd_UNLOAD_FILAMENT_CONTROL(self, gcmd):
        self._filament_command("UNLOAD", gcmd)

    def cmd_EJECT_FILAMENT_CONTROL(self, gcmd):
        self._filament_command("EJECT", gcmd)

    def _filament_command(self, action, gcmd):
        original = self.originals[action + "_FILAMENT_CONTROL"]
        try:
            self._record_external_spool(action, gcmd)
        except Exception:
            logging.exception("vo_box_flow_recovery: external spool check "
                              "failed")
        try:
            target = self._loaded_target(action, gcmd)
        except Exception:
            logging.exception("vo_box_flow_recovery: loaded slot check "
                              "failed")
            target = None
        if target is not None:
            kind, slot, detail = target
            if kind == "refuse":
                self._refuse(action, slot, detail)
                return None
            gcmd = self._with_slot(gcmd, slot)
        cold = self._cold_request(action, gcmd)
        try:
            plan = self._plan(action, gcmd)
        except Exception:
            logging.exception("vo_box_flow_recovery: %s check failed",
                              action.lower())
            plan = None
        if plan is None:
            if cold is None:
                return original(gcmd)
            self._cold_requested = cold
            try:
                return original(gcmd)
            finally:
                self._cold_requested = None
        kind, slot, detail = plan
        if kind == "refuse":
            self._refuse(action, slot, detail)
            # QIDI's command would have replaced a paused flow; end it so
            # the nozzle cools and the slot can be jogged.
            if self._flow_paused() \
                    and self._print_state() not in ("printing", "paused"):
                self._stop_from_command()
            return None
        self._retract(action, slot, detail, gcmd, original)
        return None

    def _record_external_spool(self, action, gcmd):
        """Before an unload of the external spool whose filament is at the
        toolhead with the Box hub clear, outside a print and a running flow,
        saves last_load_slot as the external spool when it names a Box
        slot, so QIDI unloads the external spool instead of refusing."""
        if action != "UNLOAD" or gcmd.get_int("SLOT", None) != 16:
            return
        # Recorded for QIDI's USB Box adapter only.
        adapter = getattr(self.controller, "box_adapter", None)
        if type(adapter).__name__ != "BoxAdapterV1":
            return
        tracker = self._tracker()
        if tracker is None or self._print_state() in ("printing", "paused"):
            return
        if self._task() is not None and not self._flow_paused():
            return
        if tracker.toolhead_filament() is not True \
                or tracker.hub_occupied() is not False:
            return
        last = tracker.variables().get("last_load_slot", EXTERNAL_SLOT)
        if not last or last == EXTERNAL_SLOT:
            return
        message = ("Box: filament is at the toolhead and the Box hub is "
                   "clear, so it's the external spool's, not %s's. Unloading "
                   "the external spool." % slot_label(last))
        logging.info("vo_box_flow_recovery: %s", message)
        self.gcode.run_script_from_command(
            "SAVE_VARIABLE VARIABLE=last_load_slot VALUE='\"%s\"'"
            % EXTERNAL_SLOT)
        gcmd.respond_info(message)

    def _loaded_target(self, action, gcmd):
        """None to run the command for its own slot, ("refuse", slot,
        reason), or ("slot", slot, None) to run it for the slot loaded at
        the toolhead instead."""
        adapter = getattr(self.controller, "box_adapter", None)
        if type(adapter).__name__ != "BoxAdapterV1":
            return None
        number = gcmd.get_int("SLOT", None)
        if number is None:
            return None
        slot = "slot%d" % number
        if action == "EJECT" and slot == EXTERNAL_SLOT:
            return ("refuse", slot,
                    "the external spool isn't in a Box slot. Unload it "
                    "instead")
        tracker = self._tracker()
        if action != "UNLOAD" or tracker is None:
            return None
        if self._task() is not None and not self._flow_paused():
            return None
        if tracker.toolhead_filament() is not True \
                or tracker.hub_occupied() is not True:
            return None
        last = tracker.variables().get("last_load_slot", EXTERNAL_SLOT)
        if not last or last == EXTERNAL_SLOT or last == slot:
            return None
        if last not in tracker.slots:
            return ("refuse", slot,
                    "QIDI records %s as loaded, which is on no connected "
                    "Box. Unload it by hand" % slot_label(last))
        message = ("Box: unloading %s, whose filament is at the "
                   "toolhead." % slot_label(last))
        logging.info("vo_box_flow_recovery: %s %s asked for %s",
                     message, gcmd.get_commandline(), slot_label(slot))
        gcmd.respond_info(message)
        return ("slot", last, None)

    def _with_slot(self, gcmd, slot):
        params = dict(gcmd.get_command_parameters())
        params["SLOT"] = str(_slot_number(slot))
        command = gcmd.get_command()
        line = " ".join([command] + ["%s=%s" % (key, value)
                                     for key, value in params.items()])
        return self.gcode.create_gcode_command(command, line, params)

    def _cold_request(self, action, gcmd):
        """The cold request: "asked" for COLD=1, "default" for a slot's unload or eject
        with no COLD outside a print, None to heat as QIDI does."""
        asked = gcmd.get_int("COLD", None, minval=0, maxval=1)
        if asked == 0:
            return None
        state = self._print_state()
        printing = state in ("printing", "paused")
        cold_cut = self.printer.lookup_object("vo_cold_cut", None) is not None
        if asked is None:
            slot = gcmd.get_int("SLOT", None)
            return None if printing or not cold_cut or slot is None \
                else "default"
        if printing:
            raise gcmd.error("Box %s not run: COLD=1 runs only while no "
                             "print is running or paused, and a print is "
                             "%s." % (action.lower(), state))
        if not cold_cut:
            raise gcmd.error("Box %s not run: COLD=1 needs "
                             "vo_cold_cut." % (action.lower(),))
        return "asked"

    def _plan(self, action, gcmd):
        """None to run QIDI's command, ("refuse", slot, reason), or
        ("retract", slot, reason)."""
        adapter = getattr(self.controller, "box_adapter", None)
        tracker = self._tracker()
        if type(adapter).__name__ != "BoxAdapterV1" or tracker is None:
            return None
        number = gcmd.get_int("SLOT", None)
        slot = "slot%d" % number if number is not None else None
        if slot not in tracker.slots:
            return None
        task = self._task()
        if task is not None and not self._flow_paused():
            return None
        toolhead = tracker.toolhead_filament()
        hub = tracker.hub_occupied()
        if toolhead is not False or hub is None:
            return None
        state = self._print_state()
        if not hub:
            if action != "UNLOAD":
                return None
            # QIDI runs no steps here, then parks and reports success.
            return ("refuse", slot,
                    "%s's filament isn't fed past the Box hub, so there's "
                    "nothing to unload. It's already in the Box; Eject "
                    "removes it." % slot_label(slot))
        if state in ("printing", "paused"):
            if action != "UNLOAD":
                return None
            return ("refuse", slot,
                    "filament is stopped between the Box hub and the "
                    "toolhead, but a print is %s. RESUME tries the load "
                    "again, or cancel the print and then unload." % state)
        hub_slot, reason = self._hub_slot(tracker)
        if hub_slot is None:
            return ("refuse", slot, reason)
        if hub_slot != slot:
            return ("refuse", slot,
                    "the filament stopped between the Box hub and the "
                    "toolhead is %s's (%s). %s %s first."
                    % (slot_label(hub_slot), reason,
                       "Unload" if action == "UNLOAD" else "Unload or eject",
                       slot_label(hub_slot)))
        return ("retract", slot, reason)

    def _hub_slot(self, tracker):
        """The slot whose filament is at the hub, and why; or None and why
        it can't be told."""
        variables = tracker.variables()
        inlets = tracker.inlets()
        with_filament = sorted((s for s, present in inlets.items()
                                if present), key=_slot_number)
        recorded = variables.get(HUB_SLOT_VARIABLE, "")
        last = variables.get("last_load_slot", EXTERNAL_SLOT)
        named = []
        for slot, why in ((recorded, "the last slot to feed filament to "
                                     "the hub"),
                          (last, "the slot QIDI last loaded")):
            if inlets.get(slot) and slot not in [s for s, _ in named]:
                named.append((slot, why))
        if len(named) == 1:
            return named[0]
        listed = ", ".join(slot_label(s) for s in with_filament) or "none"
        if len(named) > 1:
            return (None, "the filament at the Box hub could be %s's or "
                          "%s's. Pull the wrong one back with "
                          "VO_BOX_SLOT_JOG, or remove the filament by hand"
                    % (slot_label(named[0][0]), slot_label(named[1][0])))
        if len(with_filament) == 1 and None not in inlets.values():
            return with_filament[0], "the only slot with filament"
        return (None, "no slot is recorded as feeding the filament at the "
                      "Box hub. Slots with filament: %s. Follow the "
                      "filament back to its slot and pull it back with "
                      "VO_BOX_SLOT_JOG SLOT=<n> DISTANCE=-100" % listed)

    def _refuse(self, action, slot, reason):
        verb = "unload" if action == "UNLOAD" else "eject"
        message = "Box %s of %s not run: %s" % (verb, slot_label(slot),
                                                reason)
        if not message.endswith("."):
            message += "."
        logging.info("vo_box_flow_recovery: %s", message)
        self.gcode.respond_info(message)

    def _retract(self, action, slot, reason, gcmd, original):
        tracker = self._tracker()
        jog = self.printer.lookup_object("vo_box_slot_jog", None)
        number = _slot_number(slot)
        label = slot_label(slot)
        if jog is None:
            raise gcmd.error("Box %s of %s not run: vo_box_slot_jog is "
                             "missing." % (action.lower(), label))
        if self._flow_paused():
            self._stop_from_command()
        blocker = jog.blocker()
        if blocker is not None:
            raise gcmd.error("Box %s of %s not run: %s."
                             % (action.lower(), label, blocker))
        message = ("Box: %s's filament is stopped between the Box hub and "
                   "the toolhead (%s). Pulling it back out of the hub."
                   % (label, reason))
        logging.info("vo_box_flow_recovery: %s", message)
        gcmd.respond_info(message)

        def hub_clear_or_inlet_empty():
            return tracker.hub_occupied() is False \
                or tracker.inlets().get(slot) is False

        # Like QIDI's unload, these pull-backs leave auto-feed off.
        moved, _ = jog.move(number, -MAX_HUB_RETRACT, RETRACT_SPEED,
                            until=hub_clear_or_inlet_empty,
                            piece=RETRACT_PIECE, rearm=False)
        hub = tracker.hub_occupied()
        inlet = tracker.inlets().get(slot)
        logging.info("vo_box_flow_recovery: %s retracted %.0f mm, hub "
                     "filament=%r inlet filament=%r", slot, moved, hub, inlet)
        if hub is not False:
            if inlet is False:
                raise gcmd.error(
                    "%s's filament left its inlet sensor after %.0f mm while "
                    "the Box hub still detects filament, so the filament at "
                    "the hub isn't %s's, or it broke. Remove it by hand. "
                    "%s's filament is out of its feeder; push it back into "
                    "the inlet to load it again."
                    % (label, abs(moved), label, label))
            raise gcmd.error(
                "Pulled %s back %.0f mm, but the Box hub still detects "
                "filament. Check the tube between the hub and the toolhead "
                "and remove the filament by hand." % (label, abs(moved)))
        variables = tracker.variables()
        if variables.get("last_load_slot") == slot:
            tracker.save("last_load_slot", EXTERNAL_SLOT)
        if action == "EJECT":
            gcmd.respond_info("Box: %s's filament is clear of the hub. "
                              "Ejecting it." % (label,))
            return original(gcmd)
        parked, _ = jog.move(number, -PARK_DISTANCE, RETRACT_SPEED,
                             until=lambda: tracker.inlets().get(slot)
                             is False,
                             piece=RETRACT_PIECE, rearm=False)
        if tracker.inlets().get(slot) is False:
            raise gcmd.error(
                "%s's filament left its inlet sensor %.0f mm after the Box "
                "hub cleared, so it's out of the feeder. Push it back into "
                "the inlet to load it again." % (label, abs(parked)))
        tracker.save(slot, SLOT_STATE_LOADED)
        message = ("Box: unloaded %s. Its filament is parked in the Box."
                   % (label,))
        logging.info("vo_box_flow_recovery: %s", message)
        gcmd.respond_info(message)
        return None


def load_config(config):
    return BoxFlowRecovery(config)
