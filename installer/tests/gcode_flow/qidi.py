"""Stand-ins for QIDI's compiled modules (multi_color_controller.so, box_extras.so, box_stepper.so, box2base.so,
box485, ai_func_manager).

Each behaviour carries its evidence: what was run or captured, on which firmware, and when. Where that evidence
still lives in openspec/observations/, the stand-in cites it there; a stand-in that is the only record says so in
full. Harness runs mean QIDI's compiled module run against fake Klipper objects; runtime means captured on a printer.
A command or step QIDI has that no flow here has needed yet, or whose behaviour isn't recorded, fails the flow with
"has no stand-in", so a test never passes by skipping vendor code it reached.

Builds: Max 4 01.01.07.01 box_extras.so sha256 0878b5b9..., multi_color_controller.so b7e3bc21... (also the Plus 5
01.01.02.01's), box2base.so d1cd52e4...; the Smart 5's multi_color_controller.so caee552f....

The Max 4's flows run firmware 01.01.07.02 (box_extras.so e0559288..., multi_color_controller.so f87e3141...,
box_stepper.so aedb3ea8..., box485_multicolor.so e5c297a6...). Its differences from 01.01.07.01 are
static-recovered (2026-11-24): the modules' string tables, symbols, and disassembly were compared, without running
them in the harness or tracing them on a printer. Each stand-in gates them on the module build that has them, as
installer/package.yaml pins it for the printer's firmware (Vendor.controller_0702, box_extras_0702, box485_0702),
and labels them; builds without them, the Plus 5's and Smart 5's 01.01.02.01, keep the recorded behaviour.
box_stepper.so's load and unload are unchanged. The Q2 01.01.03.04 multi_color_controller.so and box485_multicolor.so
are the Max 4 01.01.07.02 builds; its box_extras.so and box_stepper.so are builds no stand-in has been recorded for,
so they run on the recorded earlier behaviour, with the Q2 box_extras.so's BUFFER_MONITORING and
INIT_SYNC_BUFFER_STATE, and TOOL_CHANGE_END's buffer reset, added. That build of
box_stepper.so has no sync_unbind_extruder (static, from its function names), which the stand-in still has.
"""
from __future__ import annotations

import configparser
import json
from dataclasses import dataclass, field
from pathlib import Path

from installer.tests.gcode_flow import hardware
from installer.tests.gcode_flow.hardware import HarnessGap
from installer.tests.helpers import REPO_ROOT
from installer.tests.klipper_fakes import BoxAutoFeed

EMPTY_SLOT = "slot16"
# Box flows QIDI's TaskQueueManager.FLOW_MAP holds on 01.01.07.01 (harness, 2026-10-28, read from the module).
FLOW_MAP = {
    0: [],
    1: ["BOX_HEAT", "BOX_LOAD", "BOX_WIPE"],
    2: ["BOX_HEAT", "BOX_CUT", "BOX_UNLOAD", "BOX_LOAD", "BOX_WIPE"],
    3: ["BOX_HEAT", "BOX_CUT", "BOX_UNLOAD"],
    4: ["BOX_EJECT"],
    5: ["BOX_HEAT", "BOX_CUT", "BOX_UNLOAD", "BOX_EJECT"],
    6: ["EXT_HEAT", "EXT_BITE", "EXT_LOAD", "EXT_WIPE"],
    7: ["EXT_HEAT", "EXT_CUT", "EXT_UNLOAD"],
    8: ["EXT_HEAT", "EXT_CUT", "EXT_UNLOAD", "BOX_HEAT", "BOX_LOAD", "BOX_WIPE"],
    9: ["BOX_HEAT", "BOX_CUT", "BOX_UNLOAD", "EXT_HEAT", "EXT_BITE", "EXT_LOAD", "EXT_WIPE"],
    10: ["BOX_HEAT", "BOX_UNLOAD", "BOX_LOAD", "BOX_WIPE"],
    11: ["BOX_HEAT", "BOX_UNLOAD", "BOX_EJECT"],
    12: ["BOX_HEAT", "BOX_UNLOAD", "EXT_HEAT", "EXT_BITE", "EXT_LOAD", "EXT_WIPE"],
    13: ["BOX_CUT", "BOX_UNLOAD", "BOX_LOAD"],
}
# The Smart 5's multi_color_controller.so caee552f... has the same flows without EXT_BITE: its EXT_LOAD waits for
# the filament instead (harness, 2026-12-09, read from the module).
SMART5_FLOW_MAP = {flow: [step for step in steps if step != "EXT_BITE"] for flow, steps in FLOW_MAP.items()}
# On 01.01.07.01 QIDI's compiled Box modules register, by gcode.commands on a two-Box Max 4 (runtime, 2026-10-19):
# T_MANAGER, EXTRUDER_LOAD, EXTRUDER_UNLOAD, SLOT_UNLOAD, UNLOAD_FILAMENT, UNLOAD_FILAMENT_CONTROL,
# LOAD_FILAMENT_CONTROL, EJECT_FILAMENT_CONTROL, TRY_RESUME_PRINT, INIT_RFID_READ, CLEAR_FLUSH, CLEAR_OOZE,
# BOX_PRINT_START, TOOL_CHANGE_START, TOOL_CHANGE_END, AUTO_RELOAD_FILAMENT, DISABLE_BOX_HEATER, FLOW_RETRY,
# FLOW_STOP, INTERNAL_BOX_UNLOAD, and QUERY_CURRENT_BOX_CHANNEL_FILAMENT, and not CUT_FILAMENT or UNLOAD_T<n>,
# which the slicer packs still send and Klipper drops. 01.01.07.02 adds, static-recovered from the constructors'
# register_command calls: EXTRUSION_AND_FLUSH and SET_BOX_BELONG_WITH_ATTR (MultiColorController), and BOX_DIAG and
# BOX_DIAG_RESET (box485's Box485Manager, loaded by [box485] whatever is attached); stock 01.01.07.02 filament.cfg
# renames its EXTRUSION_AND_FLUSH macro to CHECK_HOTEND_AND_FLUSH to make room. A macro of one of these names stops
# Klipper at start with "already registered", as on the printer. Those whose behaviour isn't recorded:
UNMODELLED_COMMANDS = (
    "EXTRUDER_LOAD", "EXTRUDER_UNLOAD", "SLOT_UNLOAD", "UNLOAD_FILAMENT", "CLEAR_FLUSH",
    "CLEAR_OOZE", "AUTO_RELOAD_FILAMENT", "INTERNAL_BOX_UNLOAD", "QUERY_CURRENT_BOX_CHANNEL_FILAMENT", "READ_RFID",
    "UPDATE_FILAMENT_INFORMATION",
)
UNMODELLED_COMMANDS_0702 = ("SET_BOX_BELONG_WITH_ATTR",)
BOX485_COMMANDS_0702 = ("BOX_DIAG", "BOX_DIAG_RESET")
# What QIDI's print_sensor_state_to_log says for each code; it sends `!! <message>` (harness, 2026-10-31).
CODES = {
    "QDE_004_005": "",
    "QDE_004_006": "Extruder loading failure.",
    "QDE_004_008": "Extruder unloading failure.",
    # box_autofeed's wrap handling (harness, 2026-12-16).
    "QDE_004_013": "Detected wrapping filament,please check the filament.",
    "QDE_004_017": "",
    "QDE_004_018": "",
    # 01.01.07.02 sends it where 01.01.07.01 responded `can not recognize the loaded filament` (static-recovered).
    "QDE_004_021": "Unable to recognize loaded filament.",
    "QDE_004_022": "",
    "QDE_004_024": "",
    "QDE_004_027": "",
    # From 01.01.07.02's RS-485 tool change with no Box attached (BoxAdapterV2.filament_printing_manager).
    "QDE_004_029": "Unable to recognize the loaded filament.",
}
# The module builds whose stand-in behaviour differs from the recorded one (the Max 4 01.01.07.02's), by path under
# klippy/; Vendor reads which the printer has from its firmware's pins in installer/package.yaml.
CONTROLLER_0702 = "f87e3141e1d4a6cc393b3fd6bc09f185490dd2cc641ac385eac74d91426d40a0"
BOX_EXTRAS_0702 = "e055928801a6958f9b42bb0d4c8f24e9e490cf7761bcb07c6899fb95ef045b25"
BOX485_0702 = "e5c297a63300a181898daad85934ee1f9bd25c7909b871f1674aaa88b326e78c"
# The Q2 01.01.03.04's box_extras.so, which registers BUFFER_MONITORING (BoxExtras.cmd_BUFFER_MONITORING).
BOX_EXTRAS_Q2 = "9246a7cd4508660bd1f137afa46835102bbb8116af4eb9f72735ffa1530883ab"
# The Smart 5 01.01.02.01's multi_color_controller.so, whose external-spool load differs (ExternalAdapter).
CONTROLLER_SMART5 = "caee552ffb7734e7ef3fd3b861ef5bad6f22e2bdacdf34a586de21fdaf316370"
# Seconds after an external-spool load finds no filament until its callback sends FLOW_RETRY (harness, 2026-12-09:
# reactor.register_callback at monotonic() + 5 on f87e3141... and caee552f...).
EXTERNAL_LOAD_RETRY = 5.
UNKNOWN_FILAMENT_TOP = 240.
# The hub sensor, a button box_extras registers; Vendor.hub_slot presses it when the hub fills or clears.
HUB_PIN = "mcu_box1:hub"
# Seconds between the turns of QIDI's drying (harness, 2026-11-16).
DRYING_INTERVAL = 300.


@dataclass
class BoxSetup:
    """The Box side of a printer: how many USB Boxes box.cfg lists, Use QIDI Box, which slot each tool maps to, which
    slot QIDI has as loaded, the tool the last change went to, and where filament physically is."""

    boxes: int = 0
    enable_box: int = 0
    tools: dict = field(default_factory=dict)
    loaded_slot: str = EMPTY_SLOT
    current_tool: int = -1
    # The slot whose filament is at the Box hub; by default the loaded slot's.
    hub: str | None = "loaded"
    # Slots with filament at their inlet; by default every slot a tool maps to and the loaded slot.
    inlets: frozenset | None = None
    # Filament held at the toolhead, so pulling back never clears the toolhead sensor (issue #348).
    caught: bool = False
    # An error a Box motor raises during an unload, such as a homing timeout.
    unload_error: str | None = None
    load_failure: str | None = None
    auto_reload_detect: int = 0
    # How far back each slot's filament moves on its own motor before its tip passes the inlet sensor, in mm; a slot
    # not listed never clears.
    inlet_ends: dict = field(default_factory=dict)

    def write_config(self, config_root: Path):
        # The touchscreen app writes "# No Box Config" with no Box, and otherwise a [box_config box<i>] per Box,
        # then [box_extras] and [box_autofeed], then [mcu mcu_box<n>] per Box (topology-and-control.md, Layout).
        if not self.boxes:
            text = "# No Box Config\n"
        else:
            text = "".join(f"[box_config box{i}]\n\n" for i in range(self.boxes))
            text += "[box_extras]\n\n[box_autofeed]\n\n"
            text += "".join(f"[mcu mcu_box{i + 1}]\n\n" for i in range(self.boxes))
        (config_root / "box.cfg").write_text(text, encoding="utf-8")

    def hub_slot(self):
        if self.hub == "loaded":
            return None if self.loaded_slot == EMPTY_SLOT else self.loaded_slot
        return self.hub

    def inlet_slots(self):
        if self.inlets is not None:
            return set(self.inlets)
        slots = set(self.tools.values())
        if self.loaded_slot != EMPTY_SLOT:
            slots.add(self.loaded_slot)
        return slots


def write_saved_variables(path: Path, box: BoxSetup, extra: dict):
    parser = configparser.ConfigParser()
    parser.read(path)
    if not parser.has_section("Variables"):
        parser.add_section("Variables")
    values = {"box_count": box.boxes, "enable_box": box.enable_box, "last_load_slot": box.loaded_slot,
              "extrude_state": box.current_tool, "slot_sync": "slot-1",
              "auto_reload_detect": box.auto_reload_detect}
    for tool in range(16):
        values[f"value_t{tool}"] = box.tools.get(tool, "")
    values.update(extra)
    for name, value in values.items():
        parser.set("Variables", name, repr(value))
    with open(path, "w", encoding="utf-8") as handle:
        parser.write(handle)


def _slot_number(slot):
    return int(slot[4:]) if isinstance(slot, str) and slot.startswith("slot") and slot[4:].isdigit() else None


class Task:
    """multi_color_controller's FlowTask: the flow, its steps left, the step running or failed, and whether it's
    paused on that step."""

    def __init__(self, flow_id, steps):
        self.flow_id = flow_id
        self.queue = list(steps)
        self.index = 0
        self.current_step = ""
        self.is_paused = False
        self.is_cancelled = False

    @property
    def current_queue(self):
        return self.queue[self.index:]

    def status(self):
        return {"flow_id": self.flow_id, "current_queue": list(self.current_queue),
                "current_step": self.current_step, "is_paused": self.is_paused}


class TaskQueueManager:
    """multi_color_controller's TaskQueueManager (harness, 2026-10-28 to 2026-11-06).

    - start_flow runs the flow's steps in order through method_map, the adapter's bound step methods, which take no
      arguments; a truthy result goes on to the next step.
    - A step that returns False responds `Step <step> failed. Pausing flow.` and leaves the task paused on that
      step; the command that started the flow returns then. Starting another flow while one is paused replaces it.
    - A step that raises propagates out of start_flow and retry, leaving the task on that step with is_paused false.
    - After the last step it runs the completion callback, then clears current_flow_temp and the task.
    - retry sends M109 S<current_flow_temp> with run_script_from_command (nothing without a temperature), then reruns
      the paused step, or skips it when can_next is set, and carries on. On 01.01.07.02 (static-recovered,
      multi_color_controller.so f87e3141...) it first sends MOVE_TO_TRASH, whatever the temperature, and after the
      M109, with the task gone (a flow stop while it heated), responds `Flow stopped during retry, abort.` and
      returns without running a step.
    - stop clears the task, sends M104 S0 through its own gcode attribute with run_script(), which takes the G-code
      lock, when current_flow_temp is set, whatever the print state, and responds `Flow stop requested.`; with no
      flow it does nothing and says nothing. It runs no completion script.
    """

    FLOW_MAP = FLOW_MAP

    def __init__(self, gcode, controller_0702=False, flow_map=FLOW_MAP):
        self.gcode = gcode
        self.controller_0702 = controller_0702
        self.FLOW_MAP = flow_map
        self.current_task = None
        self.current_flow_temp = None
        self.method_map = {}
        self.on_complete = None

    def clear_flow_parameters(self):
        self.current_flow_temp = None

    def start_flow(self, flow_id, on_complete=None):
        self.current_task = Task(flow_id, self.FLOW_MAP[flow_id])
        self.on_complete = on_complete
        return self._run()

    def retry(self, can_next=0):
        task = self.current_task
        if task is None or not task.is_paused:
            self.gcode.respond_info("No failed step to retry.")
            return False
        if self.controller_0702:
            self.gcode.run_script_from_command("MOVE_TO_TRASH")
        if self.current_flow_temp is not None:
            self.gcode.run_script_from_command("M109 S%s" % (self.current_flow_temp,))
        if self.controller_0702 and not self.current_task:
            self.gcode.respond_info("Flow stopped during retry, abort.")
            return False
        task.is_paused = False
        if can_next:
            task.index += 1
        return self._run()

    def _run(self):
        task = self.current_task
        while task.index < len(task.queue):
            step = task.queue[task.index]
            task.current_step = step
            if not self.method_map[step]():
                task.is_paused = True
                self.gcode.respond_info("Step %s failed. Pausing flow." % (step,))
                return False
            task.index += 1
        if self.on_complete is not None:
            self.on_complete(task)
        self.clear_flow_parameters()
        self.current_task = None
        return True

    def stop(self):
        if self.current_task is None:
            return
        self.current_task = None
        if self.current_flow_temp is not None:
            self.gcode.run_script("M104 S0")
        self.clear_flow_parameters()
        self.gcode.respond_info("Flow stop requested.")


class BoxExtras:
    """box_extras.so's BoxExtras: its status, the hub sensor, the print-time tool change and resume, and the parts
    Valve Oil's modules call."""

    def __init__(self, vendor):
        self.vendor = vendor
        # Off while QIDI's RELOAD_ALL runs slots to the hub (static-recovered, 2026-12-12, box_extras.so
        # e0559288...); the inlet callback reads it.
        self.can_load_slot = True
        # The runout watch b_button_callback arms: the slot, and the extruder position to send AUTO_RELOAD_FUNC at.
        self.auto_reload_loaded_slot = EMPTY_SLOT
        self.auto_reload_execution_e_pos = None
        self.auto_reload_e_pos_timer = None
        # The Q2's buffer monitoring, which BUFFER_MONITORING sets (harness, 2026-12-18, Q2 01.01.03.04).
        self.buffer_enabled = False

    @property
    def b_endstop_state(self):
        # The hub sensor: 0 with filament, 1 clear (harness, 2026-10-30).
        return 1 if self.vendor.hub_slot is None else 0

    def get_status(self, eventtime=None):
        variables = self.vendor.variables()
        # Each Box's dry_state is 1 only while QIDI's own timed drying runs on it (runtime, 2026-11-16 and
        # 2026-11-23), which vo_box_heat never lets start.
        boxes = [{"dry_state": int(number + 1 in self.vendor.drying)} for number in range(self.vendor.setup.boxes)]
        return {"last_load_slot": variables.get("last_load_slot", EMPTY_SLOT),
                "loaded_slot": variables.get("last_load_slot", EMPTY_SLOT),
                "is_tool_change": self.vendor.is_tool_change, "boxes": boxes, "buffer": {}, "auto_refill": 0}

    def b_button_callback(self, eventtime, state):
        """The hub sensor's button callback; state 1 is clear. Only the runout watch it arms is modelled (harness,
        2026-12-14, box_extras.so on the Max 4 01.01.07.02, the real module polling a simulated print). When the hub
        clears while printing with auto_reload_detect 1 and the toolhead sensor detecting filament, it keeps
        last_load_slot as auto_reload_loaded_slot, the extruder's position plus 650 mm (550 mm on the Plus 5 and Smart
        5) as auto_reload_execution_e_pos, and starts auto_reload_e_pos_timer at once."""
        vendor = self.vendor
        variables = vendor.variables()
        printing = vendor.printer.lookup_object("print_stats").get_status(eventtime)["state"] == "printing"
        loaded = variables.get("last_load_slot", EMPTY_SLOT)
        if not (state and printing and variables.get("auto_reload_detect", 0) == 1 and vendor.toolhead_detects()
                and loaded in vendor.steppers) or self.auto_reload_e_pos_timer is not None:
            return
        distance = 550. if vendor.printer.printer_id in ("plus5", "smart5") else 650.
        self.auto_reload_loaded_slot = loaded
        self.auto_reload_execution_e_pos = self._e_position(eventtime) + distance
        reactor = vendor.printer.get_reactor()
        self.auto_reload_e_pos_timer = reactor.register_timer(self._auto_reload_e_pos_timer, reactor.NOW)

    def _e_position(self, eventtime):
        # QIDI reads the extruder's find_past_position at the print time of now.
        return self.vendor.printer.lookup_object("extruder").find_past_position(eventtime)

    def _auto_reload_e_pos_timer(self, eventtime):
        """Checks the extruder every second; at or past auto_reload_execution_e_pos it stops and
        _execute_auto_reload sends `AUTO_RELOAD_FUNC SLOT=<slot>` with run_script(), so it waits for the G-code lock
        (harness, 2026-12-14). Where else the watch stops isn't recorded; here it also stops when the print ends."""
        vendor = self.vendor
        reactor = vendor.printer.get_reactor()
        state = vendor.printer.lookup_object("print_stats").get_status(eventtime)["state"]
        reached = self._e_position(eventtime) >= self.auto_reload_execution_e_pos
        if not reached and state in ("printing", "paused"):
            return eventtime + 1.
        reactor.unregister_timer(self.auto_reload_e_pos_timer)
        self.auto_reload_e_pos_timer = None
        if reached:
            vendor.gcode.run_script("AUTO_RELOAD_FUNC SLOT=%s" % (self.auto_reload_loaded_slot,))
        return reactor.NEVER

    def _pause_print_retry_flow(self, manager, step):
        # Marks the task paused on that step and sends nothing (harness, 2026-11-03).
        if manager.current_task is not None:
            manager.current_task.is_paused = True

    def filament_printing_manager_box1(self, tool):
        """T_MANAGER's tool change on a USB Box, 01.01.07.01.

        Evidence: BoxExtras.filament_printing_manager_box1 and BoxAdapterV1 run against fake Klipper objects
        (harness, 2026-10-29; flow steps with the real TaskQueueManager 2026-11-03). On the test Max 4 (2026-10-19,
        two USB Boxes, stock QIDI Studio G-code and then Valve Oil 26.10.19.1's) each change between slots logged one
        extruder disable and the operator saw one cut, made by flow 13 (BOX_CUT, BOX_UNLOAD, BOX_LOAD) through
        CUT_FILAMENT_1, with Valve Oil's own cut skipped.

        Decisions, in order:
        - exclude_tool set, by TOOL_CHANGE_START for a change between tools on one slot: return at once.
        - the previous tool (saved extrude_state, -1 for none) mapped to the same slot: slot_sync(True) on the target
          slot, save extrude_state, and return, without reading last_load_slot or the toolhead sensor.
        - otherwise save extrude_state, then:
          - a target beyond box_count * 4, slot16, or last_load_slot missing or slot16: QDE_004_027 and PAUSE;
          - auto-reload: the target differs from last_load_slot, auto_reload_detect is 1, the loaded slot's inlet
            is empty, and the toolhead sensor detects filament, whatever the hub reads (harness, 2026-11-20, the same
            box_extras.so on all three printers): flush_all_filament() (QDE_004_017 and PAUSE if it fails), then
            loaded_stepper.loaded_stepper.switch_next_slot() raises AttributeError ('BoxExtruderStepper' object has
            no attribute 'loaded_stepper') before any flow step. On a Max 4 (operator klippy.log, 2026-11-20) the
            flush ran about 20 purge cycles at the waste chute over 11 minutes before that error. extrude_state is
            the tool saved above (harness, 2026-11-23): the "3" once recorded came from a T3 run;
          - last_load_slot is the target and the toolhead sensor detects filament: slot_sync(True) and return;
          - last_load_slot is the target with the toolhead empty: flow 13 without its cut;
          - any other target: flow 13: CUT_FILAMENT_1, MOVE_TO_TRASH, unload last_load_slot, load the target.
        The returns send no G-code, change no heater target, and write only extrude_state and slot_sync. Flow 13's steps run here, reported as flow 13 on the
        task manager: a step that returns False marks the task paused on it and the manager sends PAUSE; a step that
        raises leaves flow 13 on that step, not paused, and propagates out of T_MANAGER.
        """
        vendor = self.vendor
        variables = vendor.variables()
        if vendor.exclude_tool:
            return
        previous = variables.get("extrude_state", -1)
        target = variables.get(f"value_t{tool}") or f"slot{tool}"
        previous_slot = variables.get(f"value_t{previous}") or f"slot{previous}"
        if previous != -1 and previous_slot == target:
            vendor.stepper(target).slot_sync(True)
            vendor.save("extrude_state", tool)
            return
        vendor.save("extrude_state", tool)
        loaded = variables.get("last_load_slot", EMPTY_SLOT)
        number = _slot_number(target)
        if number is None or number >= variables.get("box_count", 0) * 4 or target == EMPTY_SLOT \
                or loaded in ("", EMPTY_SLOT):
            vendor.report("QDE_004_027")
            vendor.script("PAUSE")
            return
        detected = vendor.toolhead_detects()
        if target != loaded and variables.get("auto_reload_detect", 0) == 1 \
                and loaded not in vendor.inlets and detected:
            if not self.flush_all_filament():
                vendor.report("QDE_004_017")
                vendor.script("PAUSE")
                return
            raise AttributeError("'BoxExtruderStepper' object has no attribute 'loaded_stepper'")
        if loaded == target and detected:
            vendor.stepper(target).slot_sync(True)
            return
        manager = vendor.controller.task_queue_manager
        steps = ["BOX_UNLOAD", "BOX_LOAD"] if loaded == target else ["BOX_CUT", "BOX_UNLOAD", "BOX_LOAD"]
        manager.current_task = Task(13, steps)
        adapter = vendor.controller.box_adapter
        adapter.target_slot = target
        for step in steps:
            manager.current_task.current_step = step
            if not adapter.tool_change_step(step):
                self._pause_print_retry_flow(manager, step)
                vendor.script("PAUSE")
                return
            manager.current_task.index += 1
        manager.current_task = None

    def flush_all_filament(self):
        """BoxExtras.flush_all_filament, from T_MANAGER's auto-reload (harness, 2026-11-23): with no file printing it
        sends nothing and returns False; otherwise, while the toolhead sensor detects filament, up to 50 cycles of
        MOVE_TO_TRASH, M83, G1 E100 F300, G1 E-2 F1800, the part fan at full for 5 s, and DROP_TRASH; when the
        sensor clears, G1 E25 F300 and True; after 50 cycles, QDE_004_017 and False. Here the slot's tail passes the
        toolhead sensor in the first cycle."""
        vendor = self.vendor
        if vendor.printer.lookup_object("virtual_sdcard").current_file is None:
            return False
        for cycle in range(50):
            if not vendor.toolhead_detects():
                vendor.script("G1 E25 F300")
                return True
            vendor.script("MOVE_TO_TRASH\nM83\nG1 E100 F300\nG1 E-2 F1800\nM106 S255\nM400\nG4 P5000\nM106 S0\n"
                          "DROP_TRASH\nM400")
            vendor.printer.set_filament_detected(False)
            vendor.hub_slot = None
        return False

    def try_resume_print_box1(self):
        """QIDI's RESUME step with the Box enabled (harness, 2026-11-03 and 2026-11-23, box_extras.so 0878b5b9...;
        BoxAdapterV1.try_resume_print only calls it), with or without a paused flow, whose task it never reads:
        MOVE_TO_TRASH, then it reads extrude_state, the tool T_MANAGER saved (-2 or missing: `M118 Printer resume
        failed` and nothing else), and loads value_t<tool>, or slot<tool> without a mapping, from the sensors:
        - the target loaded, slot_sync naming it, and filament at the toolhead: slot_sync(True) and RESUME_PRINT,
          with no heating, unload, or load;
        - the hub clear: MOVE_TO_TRASH, M109 to RESUME_PRINT's saved_extruder_temp (250 without one), load;
        - filament at the hub and last_load_slot missing or slot16: "can not recognize the loaded filament" and no
          resume; on 01.01.07.02 `!! Code:QDE_004_021; Message:Unable to recognize loaded filament.` through
          print_sensor_state_to_log instead (static-recovered, box_extras.so e0559288..., the only change in it);
        - filament at the hub and the toolhead: CUT_FILAMENT_1 and MOVE_TO_TRASH, then as below;
        - filament at the hub: M109, unload last_load_slot, load the target.
        A load or unload that fails sends M104 S0 and `M118 Printer resume failed` and doesn't resume. Otherwise it
        clears the task manager's external flow and sends RESUME_PRINT. The cut runs before the M109, on the nozzle
        stock PAUSE turned off; an operator report (2026-11-03, console screenshot, Box setup and version not
        reported) of "Extrude below minimum temp" on every resume until the nozzle was heated by hand is unresolved,
        and that order accounts for it."""
        vendor = self.vendor
        variables = vendor.variables()
        vendor.script("MOVE_TO_TRASH")
        tool = variables.get("extrude_state", -2)
        if tool == -2:
            vendor.script("M118 Printer resume failed")
            return
        target = variables.get(f"value_t{tool}") or f"slot{tool}"
        loaded = variables.get("last_load_slot", EMPTY_SLOT) or EMPTY_SLOT
        temperature = vendor.printer.lookup_object("gcode_macro RESUME_PRINT").variables.get(
            "saved_extruder_temp", 250)
        detected = vendor.toolhead_detects()
        if loaded == target and variables.get("slot_sync") == target and detected:
            vendor.stepper(target).slot_sync(True)
        else:
            if vendor.hub_slot is None:
                vendor.script("MOVE_TO_TRASH\nM109 S%s" % (temperature,))
            elif loaded == EMPTY_SLOT:
                vendor.unrecognized_loaded_filament()
                return
            else:
                if detected:
                    vendor.script("CUT_FILAMENT_1\nMOVE_TO_TRASH")
                vendor.script("M109 S%s" % (temperature,))
                if not vendor.stepper(loaded).extruder_unload_single_func():
                    vendor.script("M104 S0\nM118 Printer resume failed")
                    return
            if not vendor.stepper(target).extruder_load_single_func():
                vendor.script("M104 S0\nM118 Printer resume failed")
                return
        vendor.controller.task_queue_manager.current_task = None
        vendor.script("RESUME_PRINT")


class BoxStepper:
    """box_stepper.so's BoxExtruderStepper for one slot: the unload, load, and slot_sync Valve Oil watches."""

    def __init__(self, vendor, slot, mcu):
        self.vendor = vendor
        self.slot = self.stepper_name = slot
        self.number = _slot_number(slot)
        self.gcode = vendor.gcode
        self.extruder_stepper = _ExtruderStepper(vendor.printer, _SlotMotor(vendor.printer, slot, mcu))
        self.stepper = self.extruder_stepper.stepper
        self.enabled = False
        # Plain attributes on the instance (runtime, 2026-10-26: slot_not_unload; the rest static-recovered,
        # 2026-12-12, box_stepper.so aedb3ea8..., from the inlet callback's attribute reads). QIDI's own drying, the
        # only thing that sets is_drying, never starts with Valve Oil's box_heat.
        self.slot_not_unload = True
        self.is_drying = False
        self.next_cmd_time = 0.
        # When each of the slot's homes started, by the reactor's clock.
        self.homes: list[float] = []

    @property
    def r_endstop_state(self):
        """The inlet sensor as QIDI keeps it: 0 with filament at the inlet, 1 clear (harness,
        openspec/observations/qidi-box/state-and-commands.md)."""
        return 0 if self.slot in self.vendor.inlets else 1

    @r_endstop_state.setter
    def r_endstop_state(self, state):
        if state:
            self.vendor.inlets.discard(self.slot)
        else:
            self.vendor.inlets.add(self.slot)

    def get_status(self, eventtime=None):
        # The slot's inlet sensor, r_endstop_state, published as runout_button: 0 with filament at the inlet
        # (harness, openspec/observations/qidi-box/state-and-commands.md). rfid_state isn't modelled.
        return {"runout_button": self.r_endstop_state}

    def runout_button_callback(self, eventtime, state):
        """The inlet sensor's callback, registered with Klipper's buttons (static-recovered, 2026-12-12, box_stepper.so
        aedb3ea8..., Max 4 01.01.07.02; the Plus 5's, Smart 5's, and Q2's builds read the same names): with is_drying
        set it returns at once. Otherwise it sets r_endstop_state to the state, and while printing with the inlet
        clear adds 1 to runout_<n>; it saves slot<n> 0 when clear and 3 with filament through box_extras' own save,
        not G-code. Then, only while box_extras.can_load_slot and slot_not_unload are both set, it sends
        `RELOAD_ALL RFID=1 FIRST=<n>` and `M400` with run_script(), in any print state. The Q2's build also resets
        the slot's rotation distance and the Box buffer's state in the printing branch, which isn't modelled."""
        vendor = self.vendor
        if self.is_drying:
            return
        self.r_endstop_state = state
        printing = vendor.printer.lookup_object("print_stats").get_status(eventtime)["state"] == "printing"
        if printing and state:
            name = "runout_%d" % (self.number,)
            vendor.save_direct(name, vendor.variables().get(name, 0) + 1)
        vendor.save_direct(self.slot, 0 if state else 3)
        if vendor.box_extras.can_load_slot and self.slot_not_unload:
            self.gcode.run_script("RELOAD_ALL RFID=1 FIRST=%d\nM400\n" % (self.number,))

    def cmd_detect_auto_reload_func(self, gcmd):
        """AUTO_RELOAD_FUNC SLOT=slot<n>, a mux command each slot registers (harness, 2026-12-14, box_stepper.so and
        box_extras.so on all four printers). box_extras starts watching the loaded slot when the hub sensor clears
        mid-print with auto_reload_detect 1 and the toolhead sensor detecting filament, and sends it after another
        650 mm of extrusion (550 mm on the Plus 5 and Smart 5), as BoxExtras.b_button_callback does here; the inlet
        emptying only saves slot<n> 0. Valve Oil's vo_box_runout_continue replaces the command and does nothing, so
        the toolhead sensor takes the runout.

        It returns at once unless the toolhead sensor detects filament, the slot's inlet is clear, the print is
        printing, and last_load_slot is the slot. Then PAUSE; MOVE_TO_TRASH and M109 to the target read before it;
        purge cycles of G1 E150 (G1 E100 on the Smart 5) until the toolhead sensor clears (here the tail passes it in the first), then G1 E25;
        after 50 cycles QDE_004_017. It then calls the slot's own switch_next_slot(), through the instance. A slot
        number sends auto_reloading_successful, MOVE_TO_TRASH, M104 S0, and RESUME, whose TRY_RESUME_PRINT loads
        value_t<extrude_state>; it loads nothing itself. -1 or a failed purge sends MOVE_TO_TRASH, M104 S0, and
        auto_reloading_failed, and the print stays paused."""
        vendor = self.vendor
        variables = vendor.variables()
        reactor = vendor.printer.get_reactor()
        printing = vendor.printer.lookup_object("print_stats").get_status(reactor.monotonic())["state"] == "printing"
        if not (vendor.toolhead_detects() and self.slot not in vendor.inlets and printing
                and variables.get("last_load_slot") == self.slot):
            return
        vendor.auto_reloads.append(self.slot)
        target = vendor.printer.lookup_object("extruder").get_status(reactor.monotonic()).get("target", 0)
        vendor.script("PAUSE")
        vendor.script("MOVE_TO_TRASH\nM109 S%s" % (target,))
        for cycle in range(50):
            if not vendor.toolhead_detects():
                vendor.script("G1 E25 F300")
                number = self.switch_next_slot()
                break
            # Each cycle ends with two CLEAR_FLUSH, which have no stand-in.
            vendor.script("G1 E150 F300\nG1 E-2 F1800\nM106 S255\nM400\nG4 P5000\nM106 S0\nM400")
            vendor.printer.set_filament_detected(False)
            vendor.hub_slot = None
        else:
            vendor.report("QDE_004_017")
            number = -1
        if number == -1:
            vendor.script("MOVE_TO_TRASH\nM104 S0")
            vendor.script("SET_PRINT_SUB_STATUS SUB_STATUS=auto_reloading_failed")
            return
        vendor.script("SET_PRINT_SUB_STATUS SUB_STATUS=auto_reloading_successful")
        vendor.script("MOVE_TO_TRASH\nM104 S0")
        # The handler runs from box_extras' timer, and the print loop stops at PAUSE while it waits for moves. Sent
        # from a print file instead, the handler runs in the print loop, so the RESUME waits until the loop has
        # stopped, as it has on the printer by then.
        reactor.register_callback(lambda eventtime: vendor.gcode.run_script("RESUME"))

    def switch_next_slot(self):
        """QIDI's pick after this slot ran out, from AUTO_RELOAD_FUNC (harness, 2026-12-14, Max 4 01.01.07.02).
        From the next slot on, wrapping round, it takes the first whose inlet has filament and whose filament_slot
        and color_slot match this slot's, vendor ignored, maps every value_t on this slot to it, and returns its
        number. With no filament_slot here, QDE_004_018 and -1; with no
        match, QDE_004_022 and -1."""
        vendor = self.vendor
        variables = vendor.variables()

        def color(number):
            value = variables.get("color_slot%d" % (number,))
            return value[0] if isinstance(value, list) and value else value

        filament = variables.get("filament_slot%d" % (self.number,))
        if filament in (None, ""):
            vendor.report("QDE_004_018")
            return -1
        count = variables.get("box_count", 0) * 4
        for step in range(1, count):
            number = (self.number + step) % count
            if "slot%d" % (number,) in vendor.inlets and variables.get("filament_slot%d" % (number,)) == filament \
                    and color(number) == color(self.number):
                for tool in range(16):
                    if variables.get("value_t%d" % (tool,)) == self.slot:
                        vendor.save_direct("value_t%d" % (tool,), "slot%d" % (number,))
                return number
        vendor.report("QDE_004_022")
        return -1

    def do_home(self, *args):
        """A slot home toward a sensor; here only when it starts, and a second of Box time."""
        reactor = self.vendor.printer.get_reactor()
        self.homes.append(reactor.monotonic())
        reactor.pause(reactor.monotonic() + 1.)

    def cmd_RUN_STEPPER(self, gcmd):
        """RUN_STEPPER STEPPER=<slot>, which QIDI's drying sends, runs do_move(-50, 80, 50), dwell(0.5), and
        disable_stepper() (harness, 2026-11-16)."""
        self.do_move(-50, 80, 50)
        self.dwell(.5)
        self.disable_stepper()

    def dwell(self, delay):
        reactor = self.vendor.printer.get_reactor()
        reactor.pause(reactor.monotonic() + delay)

    def do_move(self, distance, speed, accel, *args):
        """A slot move of DISTANCE mm, as QIDI's grab do_move(50, 80, 50), starting at the toolhead's
        get_last_move_time(), which flushes its lookahead (harness, 2026-11-16); here when it starts and how far, and
        the 2 s a 50 mm grab takes."""
        reactor = self.vendor.printer.get_reactor()
        self.vendor.printer.lookup_object("toolhead").get_last_move_time()
        self.vendor.qidi_moves.append((self.slot, reactor.monotonic(), distance))
        reactor.pause(reactor.monotonic() + 2.)

    def slot_load(self):
        """The run to the hub QIDI's RELOAD_ALL makes between prints (static-recovered, 2026-12-12, box_stepper.so
        aedb3ea8...): it refuses while printing. With filament at the hub it reports QDE_004_002 and saves the slot
        -1. Otherwise it homes on the hub (up to 3000 mm at 80 mm/s, 50 mm/s^2), backs off and feeds
        onto the hub up to 5 times, parks 260 mm back, saves the slot 1 and last_load_slot slot16, disables the
        motor, and waits for moves. A hub that never triggers reports QDE_004_001 and saves -1. Here the hub
        triggers and the filament parks behind it, leaving the hub clear."""
        vendor = self.vendor
        now = vendor.printer.get_reactor().monotonic()
        if vendor.printer.lookup_object("print_stats").get_status(now)["state"] == "printing":
            return False
        if vendor.hub_slot is not None:
            vendor.report("QDE_004_002")
            vendor.save_direct(self.slot, -1)
            return False
        vendor.slot_loads.append((self.slot, vendor.box_extras.can_load_slot))
        self.do_home()
        vendor.save_direct(self.slot, 1)
        vendor.save_direct("last_load_slot", EMPTY_SLOT)
        self.disable_stepper()
        return True

    def sync_unbind_extruder(self):
        if self.extruder_stepper.synced:
            self.extruder_stepper.sync_to_extruder("")

    def disable_stepper(self):
        self.enabled = False

    def slot_sync(self, value, sync_to_extruder=False):
        """box_stepper.so's slot_sync (harness, 2026-11-23, box_stepper.so sha256 58ee8c61..., box_autofeed.so
        03a38b45..., Max 4 01.01.07.01). With True: unbind every slot from the extruder, then box_autofeed.auto_start
        (40, 40, 18, 1, slot), 40 mm/s, 40 mm/s^2, 18 mm feeds (hub_load_v, hub_load_a, and hub_load_length, absent
        from stock saved variables), with no abort first, and save slot_sync as the slot. No slot motor is geared to
        the extruder: the Box feeds the slot whenever the buffer asks. With sync_to_extruder too, it aborts the
        auto-feed first and gears the slot to the extruder. With False: unbind every slot and abort the auto-feed."""
        vendor = self.vendor
        autofeed = vendor.printer.lookup_object("box_autofeed")
        if not value or sync_to_extruder:
            autofeed.auto_abort()
        for stepper in vendor.steppers.values():
            stepper.sync_unbind_extruder()
        if not value:
            return
        if sync_to_extruder:
            self.extruder_stepper.sync_to_extruder("extruder")
        else:
            autofeed.auto_start(40, 40, 18, 1, self)
        vendor.save("slot_sync", self.slot)

    def extruder_unload_single_func(self):
        """Unload from the toolhead to the Box (box_stepper.so, harness 2026-10-31 and 2026-11-20, all three
        printers' builds). The slot is geared to the extruder for the pull-back, and every extruder move is G-code
        through its own gcode attribute, never forward: G1 E-30 F300, then G1 E-120 F600 (E-100 F800 on the Plus 5's
        first attempt), then while the toolhead sensor still detects filament up to seven G1 E-10 F300. The two
        lengths come from box_extras.get_value_by_key (exl_1, exl_2), which Valve Oil's vo_box_feed_motion answers
        only on the QIDI builds it checks, not here. An exception from the slot's gcode during the 10 mm pulls leaves
        the function at once. With filament still at the toolhead QIDI tries twice more with toolhead moves recorded
        only for the Max 4, then reports QDE_004_008 (Extruder unloading failure); those attempts have no stand-in.
        These moves pass Klipper's extruder check, which refuses them below min_extrude_temp. With the toolhead empty
        and filament at the hub it skips the extruder. Once the hub clears it saves last_load_slot slot16, retracts
        the slot 260 mm more, disables the slot motor, and sends MOVE_TO_TRASH."""
        vendor = self.vendor
        if vendor.toolhead_detects():
            self.enabled = True
            self.extruder_stepper.sync_to_extruder("extruder")
            self.gcode.run_script_from_command("M83\nG1 E-30 F300\nM400")
            if not vendor.caught:
                vendor.printer.set_filament_detected(False)
            second = "G1 E-100 F800" if vendor.printer.printer_id == "plus5" else "G1 E-120 F600"
            self.gcode.run_script_from_command(second + "\nM400")
            for _pull in range(7):
                if not vendor.toolhead_detects():
                    break
                self.gcode.run_script_from_command("G1 E-10 F300\nM400")
            if vendor.toolhead_detects():
                raise HarnessGap("QIDI's second and third unload attempts, with filament still at the toolhead "
                                 "after seven 10 mm pulls, have no stand-in")
            self.sync_unbind_extruder()
        if vendor.unload_error:
            raise vendor.printer.command_error(vendor.unload_error)
        vendor.hub_slot = None
        vendor.save("last_load_slot", EMPTY_SLOT)
        self.enabled = False
        self.gcode.run_script_from_command("MOVE_TO_TRASH")
        return True

    def extruder_load_single_func(self):
        """Load to the toolhead (box_stepper.so, harness 2026-10-31 and 2026-11-23): after waiting for moves, an empty
        slot inlet ends it with QDE_004_005 and False. Otherwise it saves the slot state 3, homes the slot to the hub
        (3000 mm at 85 mm/s), saves last_load_slot as the slot, homes to the toolhead sensor in three stages (550,
        380, and 240 mm at 85, 65, and 10 mm/s), saves the slot state 2, aborts the auto-feed, gears the slot to the
        extruder and saves slot_sync, then detect_filament_loaded turns the part fan off and extrudes M83, G1 E25
        F300, E5 F300, E10 F600, E5 F300, E20 F900, and up to three more E5/E20 pairs (140 mm at most) where the
        toolhead is, stopping once the load cell responds. Then it saves last_load_filament_id, unbinds the slot,
        arms its auto-feed (auto_start(40, 40, 18, 1, slot)), and saves slot_sync as the slot. A hub that never
        triggers, or another slot's filament at it, saves the slot state -2, disables the slot motor, and reports
        QDE_004_006; a toolhead sensor that never triggers runs retries at X30 Y30 and X390 Y30 first. Here the
        filament reaches the hub and the toolhead, and the load cell responds after the first 40 mm, unless
        vendor.load_failure is QDE_004_006, the toolhead sensor never triggering, or QDE_004_024, the load cell never
        responding with filament at the sensor; the retries and shakes before them aren't modelled. "silent" isn't seen
        in QIDI's code: the load reports nothing and the toolhead stays empty."""
        vendor = self.vendor
        self.gcode.run_script_from_command("M400")
        if self.slot not in vendor.inlets:
            vendor.report("QDE_004_005")
            return False
        vendor.save(self.slot, 3)
        if vendor.hub_slot not in (None, self.slot):
            vendor.save(self.slot, -2)
            vendor.report("QDE_004_006")
            return False
        vendor.hub_slot = self.slot
        vendor.save("last_load_slot", self.slot)
        if vendor.load_failure == "silent":
            return True
        if vendor.load_failure == "QDE_004_006":
            vendor.report(vendor.load_failure)
            return False
        vendor.printer.set_filament_detected(True)
        if vendor.load_failure:
            vendor.report(vendor.load_failure)
            return False
        vendor.save(self.slot, 2)
        vendor.printer.lookup_object("box_autofeed").auto_abort()
        self.extruder_stepper.sync_to_extruder("extruder")
        vendor.save("slot_sync", self.slot)
        self.gcode.run_script_from_command("M106 S0\nM83\nG1 E25 F300\nG1 E5 F300\nG1 E10 F600\nM400")
        self.slot_sync(False)
        vendor.printer.lookup_object("box_autofeed").auto_start(40, 40, 18, 1, self)
        vendor.save("slot_sync", self.slot)
        return True

    def slot_unload_single_func(self):
        """The eject step's pull-back of the slot until its inlet clears (harness 2026-10-31; the rest
        static-recovered, 2026-12-12, box_stepper.so aedb3ea8...): it waits for moves, and while printing reports
        QDE_004_004 and returns False. Otherwise it sets slot_not_unload False, saves the slot 3, and homes back on
        the inlet sensor (up to 3000 mm at 100 mm/s, 50 mm/s^2), reporting QDE_004_003 and saving -1 if it never
        clears, which isn't modelled. Then it disables the motor and sets slot_not_unload True; the inlet callback
        saves the slot 0 as the sensor clears. Box motion only."""
        vendor = self.vendor
        vendor.printer.lookup_object("toolhead").wait_moves()
        now = vendor.printer.get_reactor().monotonic()
        if vendor.printer.lookup_object("print_stats").get_status(now)["state"] == "printing":
            vendor.report("QDE_004_004")
            return False
        self.slot_not_unload = False
        vendor.save_direct(self.slot, 3)
        self.do_home()
        vendor.pull(self.slot)
        self.disable_stepper()
        self.slot_not_unload = True
        return True


class _SlotMotor:
    """Klipper's MCU_stepper of a slot motor: resetting its step clock, as a homing end does, goes to its Box. QIDI's
    box_stepper gives it a motion queue of its own; a Valve Oil module may hand it another, and every queue it was
    on is kept, so how far it moved can be read back."""

    def __init__(self, printer, slot, mcu):
        self.printer, self.name, self.mcu = printer, slot, mcu
        self.trapq = hardware.Trapq("qidi-" + slot)
        self.sk = "qidi-sk"
        self.trapqs = [self.trapq]

    def get_name(self):
        return self.name

    def get_trapq(self):
        return self.trapq

    def set_trapq(self, trapq):
        old, self.trapq = self.trapq, trapq
        if trapq is not None and trapq not in self.trapqs:
            self.trapqs.append(trapq)
        return old

    def get_stepper_kinematics(self):
        return self.sk

    def set_stepper_kinematics(self, sk):
        old, self.sk = self.sk, sk
        return old

    def set_position(self, pos):
        pass

    def travel(self, until):
        """mm the motor moved on any queue by UNTIL, positive toward the toolhead."""
        return sum(trapq.travel(until) for trapq in self.trapqs)

    def get_mcu(self):
        return self.mcu

    def get_mcu_position(self):
        return 0

    def get_step_dist(self):
        return 1.

    def note_homing_end(self):
        self.printer.lookup_object("box_autofeed").reset_step_clock(self.name)


class _ExtruderStepper:
    """QIDI's slot extruder_stepper: gears the slot motor to the extruder, or with '' to nothing."""

    def __init__(self, printer, stepper):
        self.printer, self.stepper = printer, stepper
        self.synced = None

    def sync_to_extruder(self, name):
        self.synced = name or None


class _BoxMcu:
    def __init__(self, name):
        self.name = name

    def get_name(self):
        return self.name

    def estimated_print_time(self, eventtime):
        # The harness's print time is its clock.
        return eventtime


class _CardReader:
    """box_rfid.so's BoxRFID for two slots: start_rfid_read(stepper) takes the slot's box_stepper and polls the
    reader while the slot turns (harness, openspec/observations/qidi-box/material-metadata.md). Here the read is
    recorded and finds no tag."""

    def __init__(self, vendor):
        self.vendor = vendor

    def start_rfid_read(self, stepper):
        self.vendor.rfid_reads.append(stepper.slot)


class BoxAdapterV1:
    """multi_color_controller.so's adapter for USB Boxes: the flow decisions and step methods (harness,
    2026-10-28 to 2026-11-06)."""

    def __init__(self, vendor, box1base):
        self.vendor = vendor
        self.box1base = box1base
        self.target_slot = None
        self.targer_eject_slot = None
        self.unload_slot = None

    def init_steps_method(self, manager):
        manager.method_map.update({"BOX_HEAT": self.extruder_heating, "BOX_CUT": self.cut,
                                   "BOX_UNLOAD": self.unload_filament, "BOX_LOAD": self.load_filament,
                                   "BOX_EJECT": self.eject})
        manager.method_map["BOX_WIPE"] = self.wipe
        external = ExternalAdapter(self.vendor)
        manager.method_map.update({"EXT_HEAT": external.heat, "EXT_CUT": external.cut, "EXT_UNLOAD": external.unload,
                                   "EXT_BITE": external.bite, "EXT_LOAD": external.load, "EXT_WIPE": external.wipe})

    def flow_decision_func(self, action, slot):
        """Which flow a Load, Unload, or Eject of `slot` runs, from the toolhead sensor, the hub sensor, and
        last_load_slot (harness, 2026-10-30 and 2026-10-28). It also sets current_flow_temp: for UNLOAD the top of
        the slot filament's nozzle range (240 for an ID QIDI doesn't list), for EJECT the higher of the slot's
        filament and the last loaded filament; flows 0 and 4 leave it None. On 01.01.07.02 an EJECT with filament at
        the hub and last_load_slot slot16 still gets flow 0, after `!! Code:QDE_004_021; Message:Unable to recognize
        loaded filament.` through box1base.print_sensor_state_to_log (static-recovered, multi_color_controller.so
        f87e3141...: the one new call in the function, on that branch).

        BOX_UNLOAD unloads the slot an UNLOAD names, and last_load_slot in a load or an eject (harness, 2026-12-11,
        multi_color_controller.so f87e3141..., b7e3bc21... and caee552f..., on the Max 4, Smart 5 and Q2 trees:
        UNLOAD SLOT=1 with slot3 loaded pulled slot1 back, and SLOT=16 raised "Unknown config object 'box_stepper
        slot16'" at BoxAdapterV1.unload_filament; a Q2 tester's klippy.log shows that shutdown, 2026-12-11)."""
        vendor = self.vendor
        manager = vendor.controller.task_queue_manager
        manager.clear_flow_parameters()
        toolhead = vendor.toolhead_detects()
        hub = vendor.hub_slot is not None
        loaded = vendor.variables().get("last_load_slot", EMPTY_SLOT) or EMPTY_SLOT
        if action == "UNLOAD":
            if not toolhead:
                flow = 0
            elif loaded == EMPTY_SLOT:
                flow = 7
            else:
                flow = 3 if hub else -1
            self.target_slot = None
            self.unload_slot = slot
        elif action == "EJECT":
            if not hub:
                flow = 4
            elif loaded == EMPTY_SLOT:
                if vendor.controller_0702:
                    vendor.report("QDE_004_021")
                flow = 0
            elif loaded == slot:
                flow = 5 if toolhead else 11
            else:
                flow = 4 if toolhead else 11
            self.targer_eject_slot = slot
            self.unload_slot = loaded
        elif slot == EMPTY_SLOT:
            # The external spool's load (harness, 2026-12-09, f87e3141..., b7e3bc21..., and caee552f...): an empty
            # toolhead always gets the external load, whatever the hub and last_load_slot; filament at the toolhead
            # with last_load_slot a Box slot gets that slot's unload first with filament at the hub, and nothing
            # with the hub clear.
            if not toolhead or loaded == EMPTY_SLOT:
                flow = 6
            else:
                flow = 9 if hub else -1
            self.target_slot = EMPTY_SLOT
            self.unload_slot = loaded
        else:
            if not toolhead:
                flow = 10 if hub else 1
            elif loaded == EMPTY_SLOT:
                flow = 8
            else:
                flow = 2 if hub else -1
            self.target_slot = slot
            self.unload_slot = loaded
        if flow not in (0, 4, -1):
            manager.current_flow_temp = UNKNOWN_FILAMENT_TOP
        return flow

    def extruder_heating(self):
        # BOX_HEAT sends MOVE_TO_TRASH and M109 S<current_flow_temp>; with None it sends `M109 SNone`, which sets
        # the target to 0 without waiting.
        temperature = self.vendor.controller.task_queue_manager.current_flow_temp
        self.vendor.script("MOVE_TO_TRASH\nM109 S%s" % (temperature,))
        return True

    def cut(self):
        # BOX_CUT sends only CUT_FILAMENT_1 and waits for moves.
        self.vendor.script("CUT_FILAMENT_1\nM400")
        return True

    def unload_filament(self):
        """BOX_UNLOAD: MOVE_TO_TRASH; with the hub clear, True with nothing else; with filament at the hub and
        last_load_slot slot16 or missing, `无法识别到已进料耗材` and False; otherwise M109 to current_flow_temp (or
        RESUME_PRINT's saved temperature without one) and the unload of the slot flow_decision_func chose: the
        UNLOAD's own slot, or last_load_slot in a load or an eject."""
        vendor = self.vendor
        vendor.script("MOVE_TO_TRASH")
        if vendor.hub_slot is None:
            return True
        loaded = vendor.variables().get("last_load_slot", EMPTY_SLOT) or EMPTY_SLOT
        if loaded == EMPTY_SLOT:
            vendor.gcode.respond_info("无法识别到已进料耗材")
            return False
        temperature = vendor.controller.task_queue_manager.current_flow_temp
        if temperature is None:
            temperature = vendor.printer.lookup_object("gcode_macro RESUME_PRINT").variables["saved_extruder_temp"]
        vendor.script("M109 S%s" % (temperature,))
        return vendor.stepper(self.unload_slot or loaded).extruder_unload_single_func()

    def load_filament(self):
        """BOX_LOAD (harness, 2026-11-23): MOVE_TO_TRASH, then with the hub clear, M109 to current_flow_temp and the
        target's load. With filament at the hub, which no flow here reaches and so has no stand-in: last_load_slot
        slot16 or missing, `检测到有耗材通过HUB...` and False; beyond box_count * 4, `无法识别到已进料耗材` and False;
        any other slot: M109, CUT_FILAMENT_1 only with filament at the toolhead, unload last_load_slot
        (`退料失败，请手动退料` and False if it fails), then the load."""
        vendor = self.vendor
        vendor.script("MOVE_TO_TRASH")
        if vendor.hub_slot is not None:
            raise HarnessGap("QIDI's BOX_LOAD with filament at the hub has no stand-in")
        vendor.script("M109 S%s" % (vendor.controller.task_queue_manager.current_flow_temp,))
        return vendor.stepper(self.target_slot).extruder_load_single_func()

    def wipe(self):
        # BOX_WIPE (harness, 2026-11-23), whatever the hub reads: one script, then a wait for moves.
        self.vendor.script("MOVE_TO_TRASH\nG1 E100 F600\nG1 E-0.8 F1800\nM400\nM104 S0\nDROP_TRASH\nMOVE_TO_TRASH\nM400")
        return True

    def eject(self):
        # BOX_EJECT sends MOVE_TO_TRASH through its own gcode attribute, then pulls the slot back to its inlet.
        self.vendor.script("MOVE_TO_TRASH")
        return self.vendor.stepper(self.targer_eject_slot).slot_unload_single_func()

    def tool_change_step(self, step):
        # Flow 13's steps inside T_MANAGER: BOX_CUT then MOVE_TO_TRASH, the unload of last_load_slot, the load.
        if step == "BOX_CUT":
            self.cut()
            self.vendor.script("MOVE_TO_TRASH")
            return True
        if step == "BOX_UNLOAD":
            loaded = self.vendor.variables().get("last_load_slot", EMPTY_SLOT)
            return self.vendor.stepper(loaded).extruder_unload_single_func()
        return self.vendor.stepper(self.target_slot).extruder_load_single_func()


class ExternalAdapter:
    """multi_color_controller.so's external-spool steps (harness, 2026-11-23, the Max 4 and Plus 5 build b7e3bc21...;
    the Smart 5's caee552f... also sends G1 Y180 F10000 after WIPE_NOZZLE_DROP in EXT_WIPE and EXT_UNLOAD). It has no
    flow decision or resume of its own.

    The external-spool load's steps, flow 6 (harness, 2026-12-09, f87e3141... and caee552f...):
    - EXT_BITE saves last_load_slot slot16 unless it already is, then returns True with filament at the toolhead. Without, it registers a
      reactor callback EXTERNAL_LOAD_RETRY seconds on that sends FLOW_RETRY, responds `No filament detected. Please
      insert filament and try again.`, and returns False, so the step repeats until filament comes. f87e3141...
      writes `VALUE='"slot16"'`; b7e3bc21... and caee552f... write repr(), `VALUE='slot16'`, which Klipper's
      parser hands save_variables as bare slot16, and the save fails.
    - EXT_LOAD sends G92 E0, G1 E80 F400, M400, waits for moves, and returns True. The Smart 5's flows have no
      EXT_BITE, and its EXT_LOAD is EXT_BITE without the extrusion.
    - EXT_WIPE sends MOVE_TO_TRASH, M109 S<flow temperature>, G92 E0, G1 E120 F300, M400, M106 S255, G92 E0,
      G1 E-4 F1000, M104 S140, TEMPERATURE_WAIT SENSOR=extruder MAXIMUM=<flow temperature - 30>, WIPE_NOZZLE_DROP,
      M400, M106 S0, M104 S0, M118 cleaning complete. It always returns False, so flow 6 ends paused at it after a
      complete wipe (runtime, Smart 5, 2026-11-16 and 2026-11-17: every load logged `Step EXT_WIPE failed. Pausing
      flow.`), which Valve Oil's flow recovery turns into success on these builds.

    The controller keeps it as extre. Its status equals the controller's extra whatever the external spool's
    filament, with the Box on or off (harness, 2026-12-16, the Max 4's 01.01.07.01 and 01.01.07.02, the Plus 5's
    01.01.02.01 and 01.01.02.02, the Smart 5's, and the Q2's builds). The Max 4's 01.01.06.04 and 01.01.06.05
    builds have no ExternalAdapter (static, from their symbols). The resolved filament in it isn't modelled."""

    def __init__(self, vendor):
        self.vendor = vendor

    def get_status(self, eventtime=None):
        return {}

    def heat(self):
        temperature = self.vendor.controller.task_queue_manager.current_flow_temp
        self.vendor.script("DISABLE_ALL_SENSOR\nG28 O\nMOVE_TO_TRASH\nM109 S%s\nM109 S%s\nM118 Heat up complete"
                           % (temperature, temperature))
        return True

    def cut(self):
        self.vendor.script("CUT_FILAMENT_1\nMOVE_TO_TRASH\nG92 E0\nG1 E-60 F300")
        self.vendor.printer.set_filament_detected(False)
        return True

    def bite(self):
        vendor = self.vendor
        if vendor.variables().get("last_load_slot") != EMPTY_SLOT:
            value = '\'"%s"\'' % (EMPTY_SLOT,) if vendor.controller_0702 else "'%s'" % (EMPTY_SLOT,)
            vendor.script("SAVE_VARIABLE VARIABLE=last_load_slot VALUE=%s" % (value,))
        if vendor.toolhead_detects():
            return True
        reactor = vendor.printer.reactor
        reactor.register_callback(lambda eventtime: vendor.script("FLOW_RETRY"),
                                  reactor.monotonic() + EXTERNAL_LOAD_RETRY)
        vendor.gcode.respond_info("No filament detected. Please insert filament and try again.")
        return False

    def load(self):
        if self.vendor.controller_smart5:
            return self.bite()
        self.vendor.script("G92 E0\nG1 E80 F400\nM400")
        return True

    def wipe(self):
        temperature = self.vendor.controller.task_queue_manager.current_flow_temp
        after_wipe = "\nG1 Y180 F10000" if self.vendor.controller_smart5 else ""
        self.vendor.script("MOVE_TO_TRASH\nM109 S%s\nG92 E0\nG1 E120 F300\nM400\nM106 S255\nG92 E0\nG1 E-4 F1000\n"
                           "M104 S140\nTEMPERATURE_WAIT SENSOR=extruder MAXIMUM=%s\nWIPE_NOZZLE_DROP%s\nM400\n"
                           "M106 S0\nM104 S0\nM118 cleaning complete" % (temperature, temperature - 30, after_wipe))
        return False

    def unload(self):
        after_wipe = "\nG1 Y180 F10000" if self.vendor.printer.printer_id == "smart5" else ""
        self.vendor.script("M104 S0\nWIPE_NOZZLE_DROP%s\nM106 S0\nM400\n_KM_BEEP_IF_AVAILABLE BEEPS=8\n"
                           "M118 Unload finish" % (after_wipe,))
        return True


class MaterialDatabaseJosn:
    """multi_color_controller.so's filament database, the controller's fila_json, which its Box adapter and external
    spool adapter share (harness, 2026-12-14, each printer's real modules: Max 4 01.01.07.02, Plus 5 01.01.02.02,
    Smart 5 01.01.02.01, Q2 01.01.03.04).

    It reads /home/qidi/QIDI_Client/resource/filament_config/filament-0.4.json once, before klippy:ready, into
    material_data (display name to entry) and _id_to_name_map (ID to display name), and never reads it again. Every
    lookup goes through those two dicts, so replacing both, as vo_filament_library does, made every lookup and the
    Box slot status follow the replacement; an entry left out stopped resolving. Lookups, as run:
    - get_filament_info_by_id: the entry itself, or None.
    - get_filament_name_by_id: the display name without its `<vendor> ` prefix when it has one; vendor and type
      (the entry's `type`) likewise. An unknown ID gives 'Unknown' for all three.
    - get_max_temp_by_single_id: int(nozzle_temperature[1]), also from strings, and 240 for an unknown ID or an
      entry without nozzle_temperature.
    - get_max_temp_id(first, second): the higher of the two, each as above, and AttributeError ('NoneType' object
      has no attribute 'get') when either ID is unknown.
    - get_fila_id(filament, vendor): the ID whose vendor is VENDOR and whose name without that vendor's prefix is
      FILAMENT, else None. get_filament_id_by_name takes the display name.
    - The Box status's box<B>_filament_info_<I>_* fields for a slot holding a known ID: filament_id, filament_str
      (the name without the vendor), vendor_str, filament_type, and min_temp and max_temp from nozzle_temperature
      (slot_filament_info here)."""

    UNKNOWN = "Unknown"
    DEFAULT_TOP = 240

    def __init__(self, path: Path | None = None):
        data = json.loads(path.read_text(encoding="utf-8")) if path is not None and path.exists() else {}
        self.material_data = data
        self._id_to_name_map = {entry["filament_id"]: name for name, entry in data.items()}

    def get_filament_info_by_id(self, filament_id):
        name = self._id_to_name_map.get(filament_id)
        return self.material_data.get(name) if name is not None else None

    def get_filament_info_by_name(self, name):
        return self.material_data.get(name)

    def get_filament_vendor_by_id(self, filament_id):
        entry = self.get_filament_info_by_id(filament_id)
        return entry.get("filament_vendor") if entry is not None else self.UNKNOWN

    def get_filament_type_by_id(self, filament_id):
        entry = self.get_filament_info_by_id(filament_id)
        return entry.get("type") if entry is not None else self.UNKNOWN

    def get_filament_name_by_id(self, filament_id):
        entry = self.get_filament_info_by_id(filament_id)
        if entry is None:
            return self.UNKNOWN
        name, prefix = self._id_to_name_map[filament_id], "%s " % (entry.get("filament_vendor"),)
        return name[len(prefix):] if name.startswith(prefix) else name

    def _top(self, entry):
        temperatures = entry.get("nozzle_temperature")
        return int(temperatures[1]) if temperatures else self.DEFAULT_TOP

    def get_max_temp_by_single_id(self, filament_id):
        entry = self.get_filament_info_by_id(filament_id)
        return self._top(entry) if entry is not None else self.DEFAULT_TOP

    def get_max_temp_id(self, first, second):
        tops = []
        for filament_id in (first, second):
            entry = self.get_filament_info_by_id(filament_id)
            if entry is None:
                raise AttributeError("'NoneType' object has no attribute 'get'")
            tops.append(self._top(entry))
        return max(tops)

    def get_fila_id(self, filament, vendor):
        for filament_id in self._id_to_name_map:
            if self.get_filament_vendor_by_id(filament_id) == vendor \
                    and self.get_filament_name_by_id(filament_id) == filament:
                return filament_id
        return None

    def get_filament_id_by_name(self, name):
        entry = self.material_data.get(name)
        return entry.get("filament_id") if entry is not None else None

    def slot_filament_info(self, filament_id):
        entry = self.get_filament_info_by_id(filament_id)
        if entry is None:
            raise HarnessGap("the Box slot status for an ID QIDI's database lacks isn't recorded")
        low, high = entry["nozzle_temperature"]
        return {"filament_id": filament_id, "filament_str": self.get_filament_name_by_id(filament_id),
                "vendor_str": self.get_filament_vendor_by_id(filament_id),
                "filament_type": self.get_filament_type_by_id(filament_id), "min_temp": int(low),
                "max_temp": int(high)}


class BoxAdapterV2:
    """multi_color_controller.so's RS-485 adapter, which it uses with no USB Box (runtime, project Plus 5, no Box,
    2026-11-10; harness, the 01.01.02.01 build with no Box objects). Its decisions and steps aren't recorded."""

    def __init__(self, vendor):
        self.vendor = vendor
        self.box1base = None

    def init_steps_method(self, manager):
        for step in set(step for steps in FLOW_MAP.values() for step in steps):
            manager.method_map[step] = _no_stand_in(step)

    def flow_decision_func(self, action, slot):
        raise HarnessGap("QIDI's RS-485 adapter's flow decisions have no stand-in")

    def filament_printing_manager(self, tool):
        """T_MANAGER's tool change through the RS-485 adapter. On 01.01.07.02 with no Box attached it sends
        `!! Code:QDE_004_029; Message:Unable to recognize the loaded filament.` and PAUSE, then box2base logs its
        last sensor state (toolhead switch 1, the buffer sensors 0, last_load_slot slot16), which isn't modelled
        (runtime, a Max 4 on 01.01.07.02 with no Box and Use QIDI Box on, operator klippy.log, 2026-12-01: the
        print paused right after print start's bed mesh, at the start G-code's T0). Other builds, and an attached
        RS-485 Box, aren't recorded."""
        if not self.vendor.controller_0702:
            raise HarnessGap("QIDI's RS-485 tool change before 01.01.07.02 has no stand-in")
        self.vendor.report("QDE_004_029")
        self.vendor.script("PAUSE")


class MultiColorController:
    """multi_color_controller.so's MultiColorController: its status, task queue, adapters, and commands.

    It registers INIT_RFID_READ in its constructor and sets save_vars and box_adapter, both None until then, in its
    klippy:ready handler, one of the last; INIT_RFID_READ before that raises AttributeError ('NoneType' object has
    no attribute 'allVariables'), or with only save_vars set, 'NoneType' object has no attribute 'box_count'; either
    is an internal error that shuts Klipper down (harness, 2026-11-11). Stock
    INIT_GLOBALS runs it 5 s into the ready callbacks, so a callback before the controller's that waits 5 s let it
    run first; a Max 4 start shut down that way (issue 265).

    Its status (runtime, two USB Boxes, 2026-10-26 and 2026-10-31) has box_count, enable_box, auto_reload_detect,
    load_retry_num, task (flow_id, current_queue, current_step, is_paused; flow_id None, [] and '' when idle), box
    (identity box_v1 for USB Boxes, box_count, loaded_slot, last_load_slot, is_tool_change, the hub sensor
    b_endstop_state, buffer and per-Box fields), extra (the external spool), operation.active_slot, and
    box_warning_info. With no USB Box it uses its RS-485 adapter and reports box_v2 (runtime, project Plus 5,
    2026-11-10). box_extras' own status has buffer, last_load_slot, loaded_slot, is_tool_change, and per-Box boxes,
    but no hub sensor; box485's has box_count and boxes; box2base publishes none.
    """

    def __init__(self, vendor):
        self.vendor = vendor
        self.task_queue_manager = TaskQueueManager(
            vendor.gcode, vendor.controller_0702, SMART5_FLOW_MAP if vendor.controller_smart5 else FLOW_MAP)
        self.box_adapter = None
        self.save_vars = None
        self.extre = ExternalAdapter(vendor)
        self._initialized = False
        self.rfid_reads = 0
        printer = vendor.printer
        self.fila_json = MaterialDatabaseJosn(
            REPO_ROOT / "installer/stock" / f"qidi-{printer.printer_id}-defaults" / "firmwares"
            / printer.firmware.rsplit("-", 1)[-1] / "filament_config" / "filament-0.4.json")

    def ready(self):
        self.save_vars = self.vendor.printer.lookup_object("save_variables")
        if self.vendor.setup.boxes:
            self.box_adapter = BoxAdapterV1(self.vendor, self.vendor.box_extras)
        else:
            self.box_adapter = BoxAdapterV2(self.vendor)
        self.box_adapter.init_steps_method(self.task_queue_manager)
        self._initialized = True

    def get_status(self, eventtime=None):
        variables = self.vendor.variables()
        identity = "box_v1" if self.vendor.setup.boxes else "box_v2"
        task = self.task_queue_manager.current_task
        idle = {"flow_id": None, "current_queue": [], "current_step": "", "is_paused": False}
        return {"box_count": variables.get("box_count", 0), "enable_box": variables.get("enable_box", 0),
                "auto_reload_detect": variables.get("auto_reload_detect", 0),
                "load_retry_num": variables.get("load_retry_num", 0),
                "task": task.status() if task is not None else idle,
                "box": {"identity": identity, "box_count": variables.get("box_count", 0),
                        "loaded_slot": variables.get("last_load_slot", EMPTY_SLOT),
                        "last_load_slot": variables.get("last_load_slot", EMPTY_SLOT),
                        "is_tool_change": self.vendor.is_tool_change,
                        "b_endstop_state": 1 if self.vendor.hub_slot is None else 0},
                # QIDI keeps operation.active_slot on a paused flow's target slot (harness, 2026-10-31); nothing
                # Valve Oil reads it, so it isn't modelled.
                "extra": self.extre.get_status(eventtime), "operation": {"active_slot": ""}, "box_warning_info": []}

    def normal_complete_script(self, task):
        """The completion script of a Load, Unload, or Eject (harness, 2026-10-28): MOVE_TO_TRASH, M104 S0, and the
        extruder disabled, with G4 P5000 and WIPE_NOZZLE_DROP when current_flow_temp is set, including 0, then a
        wait for moves; `Flow completed successfully.` 01.01.07.02 drops the G4 P5000 (static-recovered,
        multi_color_controller.so f87e3141...: its script is `WIPE_NOZZLE_DROP\n`). Its stock WIPE_NOZZLE_DROP no
        longer starts with MOVE_TO_TRASH, and ends with MOVE_TO_TRASH instead of G4 P2000 and G1 Y403 F3000
        (config-confirmed, stock filament.cfg); the MOVE_TO_TRASH before it here puts the nozzle at the chute."""
        script = "MOVE_TO_TRASH\nM104 S0\nSET_STEPPER_ENABLE STEPPER=extruder enable=0"
        if self.task_queue_manager.current_flow_temp is not None:
            script += "\nWIPE_NOZZLE_DROP" if self.vendor.controller_0702 else "\nG4 P5000\nWIPE_NOZZLE_DROP"
        self.vendor.script(script + "\nM400")
        self.vendor.gcode.respond_info("Flow completed successfully.")

    def cmd_INIT_RFID_READ(self, gcmd):
        if self.save_vars is None:
            raise AttributeError("'NoneType' object has no attribute 'allVariables'")
        self.rfid_reads += 1
        # The tag reads themselves, with a Box and auto_read_rfid on, take seconds per slot (issue 331); they move
        # nothing and change no state these flows read.

    def _flow_command(self, action, gcmd):
        slot = "slot%d" % (gcmd.get_int("SLOT"),)
        flow = self.box_adapter.flow_decision_func(action, slot)
        if flow == -1:
            raise HarnessGap(f"what QIDI does with flow -1 for {action} isn't recorded")
        self.task_queue_manager.start_flow(flow, self.normal_complete_script)

    def cmd_UNLOAD_FILAMENT_CONTROL(self, gcmd):
        self._flow_command("UNLOAD", gcmd)

    def cmd_EJECT_FILAMENT_CONTROL(self, gcmd):
        self._flow_command("EJECT", gcmd)

    def cmd_LOAD_FILAMENT_CONTROL(self, gcmd):
        self._flow_command("LOAD", gcmd)

    def cmd_FLOW_RETRY(self, gcmd):
        self.task_queue_manager.retry(gcmd.get_int("RETRY", 0))

    def cmd_FLOW_STOP(self, gcmd):
        # The multi_color_controller/flow_stop endpoint makes the same call; Valve Oil's code only sends FLOW_STOP.
        self.task_queue_manager.stop()

    def _box_count(self):
        """box_adapter.box_count: saved box_count for USB Boxes; the RS-485 adapter takes it from box2base, 0 with no
        RS-485 device (harness, 2026-11-23)."""
        return self.vendor.variables().get("box_count", 0) if isinstance(self.box_adapter, BoxAdapterV1) else 0

    def cmd_T_MANAGER(self, gcmd):
        """T_MANAGER returns without a flow when saved enable_box is not 1 (harness, 2026-10-29; the 01.01.07.02 build
        too, harness, 2026-12-01). On printers without a Box, and in issue #397's klippy.log (Max 4, no Box,
        2026-11-23), no Box activity was logged either. With enable_box 1 it goes to the adapter's tool change, the
        RS-485 adapter's when no USB Box is configured, whether or not a Box is attached.

        On 01.01.07.02 (static-recovered, multi_color_controller.so f87e3141...) it then looks the toolhead sensor
        up with a None default and, when its status reads enabled, sends DISABLE_ALL_SENSOR before the tool change
        and ENABLE_ALL_SENSOR after it, also when the change raises. With the sensor already off, as both slicer
        packs' filament change leaves it, it sends neither."""
        vendor = self.vendor
        if vendor.variables().get("enable_box", 0) != 1:
            return
        disabled = False
        if vendor.controller_0702:
            sensor = vendor.printer.lookup_object("filament_switch_sensor filament_switch_sensor", None)
            reactor = vendor.printer.get_reactor()
            if sensor is not None and sensor.get_status(reactor.monotonic()).get("enabled", False):
                vendor.script("DISABLE_ALL_SENSOR")
                disabled = True
        try:
            if isinstance(self.box_adapter, BoxAdapterV1):
                vendor.box_extras.filament_printing_manager_box1(gcmd.get_int("T"))
            else:
                self.box_adapter.filament_printing_manager(gcmd.get_int("T"))
        finally:
            if disabled:
                vendor.script("ENABLE_ALL_SENSOR")

    def cmd_BOX_PRINT_START(self, gcmd):
        """BOX_PRINT_START EXTRUDER=<tool> HOTENDTEMP=<temperature>, from print start (harness, 2026-11-17 and
        2026-11-23, multi_color_controller.so b7e3bc21... and box_extras.so 0878b5b9...).

        Every call saves load_retry_num 0 and retry_step None, sends CLEAR_TOOLCHANGE_STATE, saves runout_0 to
        runout_15 0, extrude_state as the tool (an earlier record of -1 was wrong), and BOX_DRYING_ROLL_ENABLE 0. With a USB Box and enable_box not 1
        it returns there. Otherwise BoxExtras.box_print_start resolves a missing value_t<tool> to slot<tool> and
        looks up `box_stepper slot<N>` with no default: a slot on no configured Box, slot16 included, raises
        "Unknown config object", an internal error that shuts Klipper down. With another Box slot loaded, QIDI cuts
        it first and looks the target up only then (box_extras.py line 1510 against 1532); here the lookup comes
        first, which differs only in a cut before that shutdown, and Valve Oil turns the Box off for such a tool. Three OrcaSlicer prints starting on T4
        with one Box shut down that way (operator klippy.log, 2026-11-17). Then MOVE_TO_TRASH and M109 to the
        temperature, and from the hub, last_load_slot, and the toolhead sensor:
        - the hub clear: load the target;
        - last_load_slot the target with filament at the toolhead: slot_sync(True) on it;
        - last_load_slot the target with the toolhead empty: load only;
        - another slot, filament at the toolhead: MOVE_TO_TRASH, CUT_FILAMENT_1, MOVE_TO_TRASH, unload, load;
        - another slot, toolhead empty: unload, load;
        - last_load_slot slot16: `can not recognize the loaded filament` and PAUSE; on 01.01.07.02
          `!! Code:QDE_004_021; Message:Unable to recognize loaded filament.` and PAUSE (static-recovered,
          box_extras.so e0559288...).
        A failed unload or load sends PAUSE.

        On 01.01.07.02 the controller calls the adapter's print start, and with it all of the above, only while
        box_adapter.box_count is above 0 (static-recovered, multi_color_controller.so f87e3141...)."""
        vendor = self.vendor
        tool = gcmd.get_int("EXTRUDER", 0)
        temperature = gcmd.get_float("HOTENDTEMP")
        if vendor.controller_0702 and not self._box_count() > 0:
            return
        vendor.save("load_retry_num", 0)
        vendor.script("SAVE_VARIABLE VARIABLE=retry_step VALUE=None")
        vendor.script("CLEAR_TOOLCHANGE_STATE")
        for slot in range(16):
            vendor.save("runout_%d" % (slot,), 0)
        vendor.save("extrude_state", tool)
        vendor.save("BOX_DRYING_ROLL_ENABLE", 0)
        variables = vendor.variables()
        if variables.get("enable_box", 0) != 1:
            return
        if not isinstance(self.box_adapter, BoxAdapterV1):
            raise HarnessGap("QIDI's RS-485 print start has no stand-in")
        target = variables.get(f"value_t{tool}") or f"slot{tool}"
        stepper = vendor.stepper(target)
        vendor.script("MOVE_TO_TRASH\nM109 S%s" % (max(0., temperature),))
        loaded = variables.get("last_load_slot", EMPTY_SLOT) or EMPTY_SLOT
        detected = vendor.toolhead_detects()
        if vendor.hub_slot is not None:
            if loaded == EMPTY_SLOT:
                vendor.unrecognized_loaded_filament()
                vendor.script("PAUSE")
                return
            if loaded == target:
                if detected:
                    stepper.slot_sync(True)
                    return
            else:
                if detected:
                    vendor.script("MOVE_TO_TRASH\nCUT_FILAMENT_1\nMOVE_TO_TRASH")
                if not vendor.stepper(loaded).extruder_unload_single_func():
                    vendor.script("PAUSE")
                    return
        if not stepper.extruder_load_single_func():
            vendor.script("PAUSE")

    def cmd_EXTRUSION_AND_FLUSH(self, gcmd):
        """EXTRUSION_AND_FLUSH HOTEND=<temperature>, compiled on 01.01.07.02, which stock print_start sends after
        BOX_PRINT_START (config-confirmed, start_end.cfg); before it, a stock macro of that name did the flush. Its
        help reads 起始打印的冲刷，根据热端中耗材设置冲刷温度 (the print-start flush, at a temperature set from the filament
        in the hotend).

        Static-recovered (2026-11-24, multi_color_controller.so f87e3141...; not run in the harness or traced): it
        returns without a word when saved enable_box (default 0) is 0 or box_adapter.box_count is below 1. Without
        HOTEND (default -1) it responds `Error: Missing parameters.`. Otherwise it reads last_load_filament_id
        through the adapter, looks up that filament's top nozzle temperature (fila_json.get_max_temp_by_single_id),
        and sends `CHECK_HOTEND_AND_FLUSH HOTEND=<the higher of the two>`, the stock macro that heats at the chute,
        flushes, and wipes. Filament IDs aren't modelled here: as the flow decisions do for an ID QIDI doesn't list,
        the top temperature is taken as 240, which for get_max_temp_by_single_id is assumed, not recorded."""
        vendor = self.vendor
        if vendor.variables().get("enable_box", 0) == 0 or self._box_count() < 1:
            return
        hotend = gcmd.get_int("HOTEND", -1)
        if hotend == -1:
            vendor.gcode.respond_info("Error: Missing parameters.")
            return
        top = int(UNKNOWN_FILAMENT_TOP)
        vendor.script("CHECK_HOTEND_AND_FLUSH HOTEND=%s" % (top if top > hotend else hotend,))

    def cmd_CLEAR_TOOLCHANGE_STATE(self, gcmd):
        # Saves is_tool_change; exclude_tool stays as it is (harness, 2026-11-23).
        self.vendor.is_tool_change = False

    def cmd_TRY_RESUME_PRINT(self, gcmd):
        """With enable_box 0, or an adapter whose box_count isn't above 0, it only reads the toolhead sensor:
        RESUME_PRINT with filament there, M118 Please load filament without (the print stays paused). It saves,
        moves, and heats nothing. Otherwise the adapter resumes. The RS-485 adapter, used with no USB Box, takes its
        box_count from box2base, 0 with no RS-485 device, so no-Box printers always take the sensor branch (harness,
        Max 4, Plus 5 and Smart 5 multi_color_controller.so, 2026-11-23)."""
        variables = self.vendor.variables()
        if variables.get("enable_box", 0) == 0 or not self._box_count() > 0:
            self.vendor.script("RESUME_PRINT" if self.vendor.toolhead_detects() else "M118 Please load filament")
            return
        if not isinstance(self.box_adapter, BoxAdapterV1):
            raise HarnessGap("QIDI's RS-485 Box resume (try_resume_print_box2) has no stand-in")
        self.vendor.box_extras.try_resume_print_box1()


class Vendor:
    """QIDI's compiled modules on one printer, with where the filament physically is."""

    def __init__(self, printer, config):
        self.printer = printer
        self.gcode = printer.lookup_object("gcode")
        self.setup = printer.box_setup
        self.is_tool_change = False
        self.exclude_tool = False
        self.tool_change = None
        self.codes: list[str] = []
        # Each QIDI drying command QIDI's own handler ran.
        self.qidi_drying: list[str] = []
        # Each slot QIDI's own AUTO_RELOAD_FUNC handler purged and picked for.
        self.auto_reloads: list[str] = []
        # Each slot QIDI's RFID read started on, and each slot_load with can_load_slot as it was.
        self.rfid_reads: list[str] = []
        self.slot_loads: list[tuple] = []
        # Each do_move of QIDI's: (slot, when it started, mm).
        self.qidi_moves: list[tuple] = []
        # Each BUFFER_MONITORING setting QIDI's Q2 box_extras took, in order.
        self.buffer_monitoring: list[bool] = []
        self.box_extras = None
        self.controller = None
        self.steppers: dict[str, BoxStepper] = {}
        self.autofeed = None
        # QIDI's drying timer for each Box that dries, by Box number.
        self.drying: dict[int, hardware.Timer] = {}
        self._hub_slot = None
        self.hub_slot = self.setup.hub_slot()
        self.inlets = self.setup.inlet_slots()
        self.caught = self.setup.caught
        self.unload_error = self.setup.unload_error
        self.load_failure = self.setup.load_failure
        # Which of QIDI's modules are the builds with the 01.01.07.02 changes (see the module docstring).
        builds = printer.qidi_builds
        self.controller_0702 = builds.get("extras/multi_color_controller.so") == CONTROLLER_0702
        self.controller_smart5 = builds.get("extras/multi_color_controller.so") == CONTROLLER_SMART5
        self.box_extras_0702 = builds.get("extras/box_extras.so") == BOX_EXTRAS_0702
        self.box_extras_q2 = builds.get("extras/box_extras.so") == BOX_EXTRAS_Q2
        self.box485_0702 = builds.get("extras/box485_multicolor.so") == BOX485_0702

    @property
    def hub_slot(self):
        """The slot whose filament is at the hub, or None."""
        return self._hub_slot

    @hub_slot.setter
    def hub_slot(self, slot):
        """Filament reaching or leaving the hub presses its button, whose callback Klipper runs from the reactor."""
        changed = (self._hub_slot is None) != (slot is None)
        self._hub_slot = slot
        if changed and self.box_extras is not None:
            buttons = self.printer.lookup_object("buttons")
            self.printer.get_reactor().register_callback(
                lambda eventtime: buttons.press(HUB_PIN, int(slot is None), eventtime))

    def variables(self):
        save_variables = self.printer.lookup_object("save_variables", None)
        return dict(getattr(save_variables, "allVariables", {}) or {})

    def toolhead_detects(self):
        sensor = self.printer.lookup_object("filament_switch_sensor filament_switch_sensor")
        return sensor.get_status(None)["filament_detected"]

    def stepper(self, slot):
        if slot not in self.steppers:
            # box_extras looks the slot's stepper up with no default: a slot on no configured Box raises
            # "Unknown config object" (harness, 2026-11-17), an internal error that shuts Klipper down.
            self.printer.lookup_object("box_stepper %s" % (slot,))
        return self.steppers[slot]

    def save(self, name, value):
        text = '\'"%s"\'' % (value,) if isinstance(value, str) else repr(value)
        self.gcode.run_script_from_command("SAVE_VARIABLE VARIABLE=%s VALUE=%s" % (name, text))

    def script(self, script):
        self.gcode.run_script_from_command(script)

    def save_direct(self, name, value):
        """box_extras' own save_variable, which sends no G-code."""
        save_variables = self.printer.lookup_object("save_variables")
        text = '"%s"' % (value,) if isinstance(value, str) else repr(value)
        save_variables.cmd_SAVE_VARIABLE(self.gcode.create_gcode_command(
            "SAVE_VARIABLE", "SAVE_VARIABLE", {"VARIABLE": name, "VALUE": text}))

    def cmd_RELOAD_ALL(self, gcmd):
        """BoxExtras.cmd_RELOAD_ALL (static-recovered, 2026-12-12, box_extras.so e0559288...): it reads only FIRST,
        and does nothing while printing, checking for printing only. Otherwise, with the hub clear, it runs every slot
        saved 3 or -1 to the hub in turn, starting its tag read first with auto_read_rfid 1, with can_load_slot off.
        With filament at the hub it grabs the FIRST slot, do_move(50, 80, 50) then disable_stepper, and saves it 3.
        Valve Oil's vo_box_spare_slots hands it the command only while a print is paused."""
        now = self.printer.get_reactor().monotonic()
        if self.printer.lookup_object("print_stats").get_status(now)["state"] == "printing":
            return
        variables = self.variables()
        if self.hub_slot is None:
            self.box_extras.can_load_slot = False
            try:
                for slot, stepper in sorted(self.steppers.items(), key=lambda item: item[1].number):
                    if variables.get(slot) in (3, -1):
                        if variables.get("auto_read_rfid") == 1:
                            self.printer.lookup_object("box_rfid card_reader_%d" % (stepper.number // 2 + 1,)
                                                       ).start_rfid_read(stepper)
                        stepper.slot_load()
            finally:
                self.box_extras.can_load_slot = True
            return
        stepper = self.steppers.get("slot%s" % (gcmd.get("FIRST", ""),))
        if stepper is not None:
            stepper.do_move(50, 80, 50)
            stepper.disable_stepper()
            self.save_direct(stepper.slot, 3)

    def _press(self, slot, state):
        mcu = self.steppers[slot].stepper.get_mcu().get_name()
        self.printer.lookup_object("buttons").press("%s:inlet_%s" % (mcu, slot), state,
                                                    self.printer.get_reactor().monotonic())

    def insert(self, slot):
        """Filament pushed into the slot's inlet."""
        self.inlets.add(slot)
        self._press(slot, 0)

    def pull(self, slot):
        """The slot's filament leaves its inlet sensor."""
        if slot in self.inlets:
            self.inlets.discard(slot)
            self._press(slot, 1)

    def _clock_moved(self, now, step_to):
        # A slot moved back far enough on Valve Oil's queue clears its inlet sensor.
        for slot, length in self.setup.inlet_ends.items():
            if slot in self.inlets and slot in self.steppers \
                    and -self.steppers[slot].stepper.travel(step_to) >= length:
                self.pull(slot)

    def report(self, code):
        self.codes.append(code)
        message = CODES.get(code, "")
        self.gcode.respond_raw("!! Code:%s; Message:%s" % (code, message) if message else "!! Code:%s" % (code,))

    def unrecognized_loaded_filament(self):
        """box_extras' answer when filament is at the hub and last_load_slot is slot16: `can not recognize the
        loaded filament` (respond_info), or on box_extras.so e0559288... QDE_004_021 (static-recovered)."""
        if self.box_extras_0702:
            self.report("QDE_004_021")
        else:
            self.gcode.respond_info("can not recognize the loaded filament")

    def load(self, config, section) -> bool:
        module = section.split()[0]
        printer = self.printer
        gcode = self.gcode
        if module == "multi_color_controller":
            self.controller = controller = MultiColorController(self)
            printer.add_object(section, controller)
            for command in UNMODELLED_COMMANDS + (UNMODELLED_COMMANDS_0702 if self.controller_0702 else ()):
                gcode.register_command(command, _unmodelled(command))
            for command in ("T_MANAGER", "TRY_RESUME_PRINT", "UNLOAD_FILAMENT_CONTROL", "EJECT_FILAMENT_CONTROL",
                            "LOAD_FILAMENT_CONTROL", "FLOW_RETRY", "FLOW_STOP", "INIT_RFID_READ", "BOX_PRINT_START",
                            "CLEAR_TOOLCHANGE_STATE") + (("EXTRUSION_AND_FLUSH",) if self.controller_0702 else ()):
                gcode.register_command(command, getattr(controller, "cmd_" + command))
            gcode.register_command("TOOL_CHANGE_START", self.cmd_TOOL_CHANGE_START)
            gcode.register_command("TOOL_CHANGE_END", self.cmd_TOOL_CHANGE_END)
            # Zeroes only the Boxes a print's BOX_TEMP_SET flagged in box_print_heat_state (harness, 2026-12-08, all
            # three printers' firmware), which no flow here sets.
            gcode.register_command("DISABLE_BOX_HEATER", lambda gcmd: None)
            # On 01.01.07 and the Plus 5's and Smart 5's 01.01.02 (harness, 2026-12-08). SET_BOX_TEMP_CONTROL, the
            # touchscreen's plain Box heat, only runs SET_HEATER_TEMPERATURE.
            gcode.register_command("SET_BOX_TEMP_CONTROL", self.cmd_SET_BOX_TEMP_CONTROL)
            gcode.register_command("BOX_START_DRYING", self.cmd_BOX_START_DRYING)
            gcode.register_command("BOX_STOP_DRYING", self.cmd_BOX_STOP_DRYING)
            if printer.slow_ready:
                reactor = printer.get_reactor()
                printer.register_event_handler(
                    "klippy:ready", lambda: reactor.pause(reactor.monotonic() + printer.slow_ready))
            printer.register_event_handler("klippy:ready", controller.ready)
        elif module == "box_extras":
            self.box_extras = BoxExtras(self)
            printer.add_object(section, self.box_extras)
            if "buttons" not in printer.objects:
                printer.objects["buttons"] = hardware.Buttons(config)
            printer.lookup_object("buttons").register_buttons([HUB_PIN], self.box_extras.b_button_callback)
            gcode.register_command("INIT_BOX_STATE", self.cmd_INIT_BOX_STATE)
            gcode.register_command("RELOAD_ALL", self.cmd_RELOAD_ALL)
            if self.box_extras_q2:
                gcode.register_command("BUFFER_MONITORING", self.cmd_BUFFER_MONITORING)
                gcode.register_command("INIT_SYNC_BUFFER_STATE", self.cmd_INIT_SYNC_BUFFER_STATE)
            printer.get_reactor().listeners.append(self._clock_moved)
        elif module == "box_config":
            index = int(section.split()[-1][3:])
            mcu = _BoxMcu("mcu_box%d" % (index + 1,))
            if "buttons" not in printer.objects:
                printer.objects["buttons"] = hardware.Buttons(config)
            buttons = printer.lookup_object("buttons")
            for number in range(index * 4, index * 4 + 4):
                slot = "slot%d" % (number,)
                self.steppers[slot] = BoxStepper(self, slot, mcu)
                printer.add_object("box_stepper %s" % (slot,), self.steppers[slot])
                printer.lookup_object("stepper_enable").add_slot(slot)
                # Each slot's inlet sensor is a button on its Box's MCU (static-recovered, 2026-12-12: box_stepper.so
                # registers runout_button_callback through Klipper's buttons.register_buttons).
                buttons.register_buttons(["%s:inlet_%s" % (mcu.get_name(), slot)],
                                         self.steppers[slot].runout_button_callback)
                gcode.register_mux_command("AUTO_RELOAD_FUNC", "SLOT", slot,
                                           self.steppers[slot].cmd_detect_auto_reload_func)
                gcode.register_mux_command("RUN_STEPPER", "STEPPER", slot, self.steppers[slot].cmd_RUN_STEPPER)
            # box_config generates two RFID readers per Box, each serving two slots (topology-and-control.md).
            for reader in (index * 2 + 1, index * 2 + 2):
                printer.add_object("box_rfid card_reader_%d" % (reader,), _CardReader(self))
            printer.add_object(section, _Status({}))
            # box_config builds each Box's heater from box.cfg as heater_generic heater_box<n> (runtime, 2026-10-19).
            heater = "heater_box%d" % (index + 1,)
            printer.add_object("heater_generic " + heater, printer.lookup_object("heaters").add_heater(
                _HeaterConfig("heater_generic " + heater), heater, "box"))
        elif module == "box2base":
            printer.add_object(section, object())
        elif module == "box485":
            printer.add_object(section, _Status({"box_count": 0, "boxes": {}}))
            if self.box485_0702:
                for command in BOX485_COMMANDS_0702:
                    gcode.register_command(command, _unmodelled(command))
        elif module == "box_autofeed":
            # QIDI's box_autofeed with each Box's auto-feed as Box firmware 02.03.01.21 runs it (klipper_fakes).
            self.autofeed = BoxAutoFeed(printer.get_reactor(), self.steppers)
            self.autofeed.printer = printer
            self.autofeed.report = self.report
            printer.add_object(section, self.autofeed)
            gcode.register_command("SET_LIMIT_A", self.autofeed.cmd_SET_LIMIT_A)
        elif module == "ai_func_manager":
            printer.add_object(section, _AiFuncManager())
        else:
            return False
        return True

    def cmd_SET_BOX_TEMP_CONTROL(self, gcmd):
        self.gcode.run_script_from_command("SET_HEATER_TEMPERATURE HEATER=heater_box%d TARGET=%d"
                                           % (gcmd.get_int("BOX"), gcmd.get_int("TEMP")))

    def cmd_BOX_START_DRYING(self, gcmd):
        """QIDI's timed drying (harness, 2026-12-08 and 2026-11-16; openspec/observations/qidi-box/
        state-and-commands.md). BOX, TIME (hours), and TEMP are whole numbers with no default. It sets the heater,
        sets each of the Box's slots is_drying, and starts a timer every 300 s, replacing one already running. Which
        tick comes first isn't recorded; here it is 300 s after the start. vo_box_heat takes the command at
        klippy:ready, so on an installed printer this never runs."""
        self.qidi_drying.append(gcmd.get_commandline())
        box, hours, temp = (gcmd.get_int(name, None) for name in ("BOX", "TIME", "TEMP"))
        if None in (box, hours, temp):
            self.gcode.respond_info("Error: Missing parameters.")
            return
        if not 1 <= box <= self.setup.boxes:
            self.gcode.respond_info("!!Invalid BOX number. Available: 1-%d" % (self.setup.boxes,))
            return
        if hours <= 0 or temp <= 0:
            self.report("QDE_004_014")
            return
        self.cmd_SET_BOX_TEMP_CONTROL(gcmd)
        reactor = self.printer.get_reactor()
        start = reactor.monotonic()
        self._stop_drying(box)
        for slot in self._box_slots(box):
            self.steppers[slot].is_drying = True
        self.drying[box] = reactor.register_timer(
            lambda eventtime: self.heating_handler(eventtime, box, start, start + hours * 3600.),
            start + DRYING_INTERVAL)

    def heating_handler(self, eventtime, box, start_time, end_time):
        """box_extras' drying timer (harness, 2026-11-16). At or after the end it sets the Box heater's target to 0
        and stops. Otherwise, while box_drying_roll_enable (default 1) is truthy, it sends `RUN_STEPPER
        STEPPER=<slot>` and `G4 P5000` for each of the Box's four slots with run_script_from_command, without the
        G-code lock, then comes back 300 s later."""
        if eventtime >= end_time:
            self._stop_drying(box)
            self.gcode.run_script_from_command("SET_HEATER_TEMPERATURE HEATER=heater_box%d TARGET=0" % (box,))
            return hardware.NEVER
        if self.variables().get("box_drying_roll_enable", 1):
            for slot in self._box_slots(box):
                self.gcode.run_script_from_command("RUN_STEPPER STEPPER=%s" % (slot,))
                self.gcode.run_script_from_command("G4 P5000")
        return eventtime + DRYING_INTERVAL

    def cmd_BOX_STOP_DRYING(self, gcmd):
        """Stops QIDI's drying and sets the target to 0; with none running it responds and leaves the heater alone
        (harness, 2026-12-08)."""
        self.qidi_drying.append(gcmd.get_commandline())
        box = gcmd.get_int("BOX", -1)
        if not self._stop_drying(box):
            self.gcode.respond_info("No active heating for BOX %d" % (box,))
            return
        self.gcode.respond_info("DISABLE_BOX_DRY for BOX %d" % (box,))
        self.gcode.run_script_from_command("SET_HEATER_TEMPERATURE HEATER=heater_box%d TARGET=0" % (box,))

    def _stop_drying(self, box):
        """Stops BOX's drying timer, if one runs. Where QIDI clears is_drying isn't recorded; here it's cleared
        with the timer, so the inlet sensors work again."""
        timer = self.drying.pop(box, None)
        if timer is None:
            return False
        self.printer.get_reactor().unregister_timer(timer)
        for slot in self._box_slots(box):
            self.steppers[slot].is_drying = False
        return True

    def _box_slots(self, box):
        return ["slot%d" % (number,) for number in range((box - 1) * 4, box * 4)]

    def cmd_INIT_BOX_STATE(self, gcmd):
        """INIT_BOX_STATE, from stock INIT_GLOBALS 5 s after Klipper is ready with a Box (harness, 2026-11-23,
        box_extras.so 0878b5b9...). It reads saved slot_sync: 'slot-1' or missing, it returns; None, a number, or a
        list raises AttributeError, which shuts Klipper down 5 s after each start (harness, 2026-11-22). With the
        hub clear, or the hub occupied and the toolhead empty, it saves 'slot-1'. With both occupied: last_load_slot
        a configured slot runs slot_sync(True) on the slot slot_sync names, even when it differs from last_load_slot;
        last_load_slot slot16 saves nothing; beyond box_count * 4 saves 'slot-1'. It never changes last_load_slot."""
        variables = self.variables()
        synced = variables.get("slot_sync", "slot-1")
        if synced == "slot-1":
            return
        if not isinstance(synced, str):
            raise AttributeError("'%s' object has no attribute 'replace'" % (type(synced).__name__,))
        if self.hub_slot is None or not self.toolhead_detects():
            self.save("slot_sync", "slot-1")
            return
        loaded = variables.get("last_load_slot", EMPTY_SLOT) or EMPTY_SLOT
        if loaded == EMPTY_SLOT:
            return
        number = _slot_number(loaded)
        if number is None or number >= variables.get("box_count", 0) * 4:
            self.save("slot_sync", "slot-1")
            return
        self.stepper(synced).slot_sync(True)

    def cmd_BUFFER_MONITORING(self, gcmd):
        """BUFFER_MONITORING ENABLE=<0|1> on the Q2's box_extras.so (harness, 2026-12-18, Q2 01.01.03.04): with
        enable_box 1 it sets buffer_enabled, which is False from Klipper's start. Only while it is on does the buffer
        switch asking for filament set the loaded slot's motor, synced to the extruder, to the rotation distance that
        feeds more (low_rotation_distance 10.3 against the 13.8 TOOL_CHANGE_END sets). With enable_box 0 it changes
        nothing and says `Box disabled, cannot set buffer state.` TOOL_CHANGE_END resets the buffer only while it is
        off (cmd_TOOL_CHANGE_END)."""
        if self.variables().get("enable_box", 0) != 1:
            self.gcode.respond_info("Box disabled, cannot set buffer state.")
            return
        self.buffer_monitoring.append(bool(gcmd.get_int("ENABLE")))
        self.box_extras.buffer_enabled = self.buffer_monitoring[-1]

    def cmd_INIT_SYNC_BUFFER_STATE(self, gcmd):
        """INIT_SYNC_BUFFER_STATE on the Q2's box_extras.so, which QIDI's Q2 change G-code sends before
        TOOL_CHANGE_END (harness, 2026-12-18, Q2 01.01.03.04): for the slot saved slot_sync names, it ungears the slot
        from the extruder, resets the buffer with 1 mm and then 3 mm slot moves at 10 mm/s (buffer_init_length_1
        and _2), says `Init buffer state successful`, and slot_sync(True) gears it to the extruder again. With
        slot_sync 'slot-1' it says `No slot selected, cannot init buffer state.` and does nothing. The reset's moves
        aren't made here."""
        if self.variables().get("enable_box", 0) != 1:
            raise HarnessGap("QIDI's INIT_SYNC_BUFFER_STATE with the Box off has no stand-in")
        slot = self.variables().get("slot_sync", "slot-1")
        if slot == "slot-1":
            self.gcode.respond_info("No slot selected, cannot init buffer state.")
            return
        for stepper in self.steppers.values():
            stepper.extruder_stepper.sync_to_extruder("")
        self.gcode.respond_info("Init buffer state successful")
        self.stepper(slot).extruder_stepper.sync_to_extruder("extruder")

    def cmd_TOOL_CHANGE_START(self, gcmd):
        """TOOL_CHANGE_START F=<from> T=<to>, which both slicer packs send before a filament change (harness,
        2026-11-23, box_extras.so 0878b5b9... and multi_color_controller.so b7e3bc21..., the Max 4 01.01.07.01's).

        With enable_box 0 the controller does nothing. Otherwise box_extras' ToolChange.tool_change_start: when
        value_t<F> and value_t<T> (missing ones read as slot<n>) name the same slot and its transform isn't already
        installed, it sends MOVE_TO_TRASH, sets exclude_tool, installs itself as the G-code move transform, whose
        move() forwards nothing, so every G1 of the change, extrusion included, is dropped, and turns heater waits
        off, which only SET_HEATER_TEMPERATURE's WAIT reads (QIDI's heaters.py). T_MANAGER and box_stepper's
        EXTRUDER_LOAD and EXTRUDER_UNLOAD return at once while exclude_tool is set; CLEAR_TOOLCHANGE_STATE doesn't
        clear it. Tool changes save is_tool_change at start and end (harness, 2026-11-03). The touchscreen and
        Fluidd write value_t, so their mappings decide when two tools share a slot."""
        if self.variables().get("enable_box", 0) != 1:
            return
        self.is_tool_change = True
        variables = self.variables()
        start = gcmd.get_int("F", -1)
        end = gcmd.get_int("T", -1)
        same = (variables.get(f"value_t{start}") or f"slot{start}") == (variables.get(f"value_t{end}") or f"slot{end}")
        if same and self.tool_change is None:
            self.script("MOVE_TO_TRASH")
            self.exclude_tool = True
            self.tool_change = _ToolChange(self.printer)

    def cmd_TOOL_CHANGE_END(self, gcmd):
        """ToolChange.tool_change_end: when exclude_tool is set, puts the previous move transform back, resets
        gcode_move's position to the toolhead's, clears exclude_tool, and turns heater waits back on.

        On the Q2 (harness, 2026-12-18, Q2 01.01.03.04) it also sets the rotation distance of the slot saved
        slot_sync names to 13.8, and with buffer monitoring off resets the buffer (box_stepper.init_buffer_state):
        1 mm and then 3 mm slot moves that leave the slot's stepper on its own motion queue, off the extruder, for
        the rest of the print, and `Init buffer state successful`. The reset's moves aren't made here."""
        if self.variables().get("enable_box", 0) != 1:
            return
        slot = self.variables().get("slot_sync", "slot-1")
        if self.box_extras_q2 and not self.box_extras.buffer_enabled and slot != "slot-1":
            self.stepper(slot).extruder_stepper.sync_to_extruder("")
            self.gcode.respond_info("Init buffer state successful")
        self.is_tool_change = False
        if self.exclude_tool:
            self.tool_change.remove()
            self.tool_change = None
            self.exclude_tool = False


class _ToolChange:
    """box_extras' ToolChange as the G-code move transform: drops every move."""

    def __init__(self, printer):
        self.gcode_move = printer.lookup_object("gcode_move")
        self.next_transform = self.gcode_move.set_move_transform(self, force=True)

    def move(self, newpos, speed):
        pass

    def get_position(self):
        return self.next_transform.get_position()

    def remove(self):
        self.gcode_move.set_move_transform(self.next_transform, force=True)
        self.gcode_move.reset_last_position()


class _Status:
    def __init__(self, status):
        self.status = status

    def get_status(self, eventtime=None):
        return dict(self.status)


class _HeaterConfig:
    """What the stand-in heater reads of a Box heater's config: QIDI's box.cfg limits for it (runtime, 2026-11), with
    the target_max_temp Valve Oil's box_config caps at 65 °C (klipper/klippy/extras/box_config.py)."""

    def __init__(self, name):
        self.name = name

    def get_name(self):
        return self.name

    def getfloat(self, option, default=None):
        return {"min_temp": -100., "max_temp": 100., "target_max_temp": 65.}.get(option, default)


class _AiFuncManager:
    def m4050(self):
        pass


def _no_stand_in(step):
    def run():
        raise HarnessGap(f"QIDI's {step} step has no stand-in")
    return run


def _unmodelled(command):
    def cmd(gcmd):
        raise HarnessGap(f"QIDI's {command} has no stand-in yet ({gcmd.get_commandline()})")
    return cmd
