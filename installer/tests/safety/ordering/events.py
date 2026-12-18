"""The events the ordering check injects, found on the running printer, and the coarse state it prunes by.

Events at a point:
- every armed reactor timer, QIDI's stand-ins' included, comes due now; at a boundary, only those that can send
  G-code (a [delayed_gcode], or a callback whose module sends G-code);
- the event handlers for events that arrive from outside a flow, with the arguments they arrive with (HANDLER_ARGS);
- at a boundary, every operator command (operator_commands, cached per printer under build/), sent as Moonraker
  sends it through Klipper's gcode/script endpoint, and every sensor
  change the printer has: the toolhead sensor, a Box slot's inlet, the Box hub, a slot running out, and a Box
  connecting or disconnecting, which on these printers rewrites box.cfg and restarts Klipper;
- a Klipper error at the command running (at a wait inside a command, or the boundary's command), a Klipper
  restart, and a power cut, each followed by QIDI's power-loss resume where it is offered.
"""
from __future__ import annotations

import ast
import contextlib
import gc
import hashlib
import inspect
import json
import os
import shutil
import signal
import sys
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path, PurePath
from typing import Callable

import greenlet

from installer.tests.gcode_flow import hardware
from installer.tests.gcode_flow.qidi import EMPTY_SLOT, BoxSetup
from installer.tests.helpers import REPO_ROOT
from installer.tests.safety.ordering import flows, observe, properties

CACHE = REPO_ROOT / "build/safety-ordering"
# What decides which operator commands change something: the code they run and the harness that runs it.
CACHE_INPUTS = ("installer/klipper", "installer/tests/gcode_flow", "installer/tests/safety/ordering", "config",
                "klipper/klippy", "klipper/printers", "installer/package.yaml", "installer/stock")
# Events whose handlers run when something outside a flow happens, and the arguments they arrive with.
HANDLER_ARGS = {
    "vo_klipper_health:underrun": lambda run: (run.printer.reactor.monotonic(), .05, ("X", "Y")),
    # A tag read that found no tag, for the loaded slot by number (box_rfid.py's SLOT_READ_EVENT).
    "vo_box_rfid:slot_read": lambda run: (_slot_number(run.printer.vendor.variables().get("last_load_slot")), None),
}
# Seconds a child, or a command tried for the operator list, may run before it counts as hung.
CHILD_SECONDS = 60
# Simulated seconds after an operator command before its effect is read.
COMMAND_SETTLE = 120.
COMMAND_SECONDS = 20


# time.time() while the ordering check runs a flow: this epoch plus the simulated clock of the run's printer. Modules
# such as box_heat publish wall-clock times in their status, which the coarse state holds, so a real clock made a child
# match the uninjected run's state or not by when each ran, and a case pass in one run and fail in the next.
WALL_EPOCH = 1.8e9
_clock_run = [None]
_REAL_TIME = time.time
# How many simulated_wall_clock blocks are open. A module first imported in one keeps _wall_time wherever it took
# time.time as a default argument (qidi_package.free_up_space's clock), and the test worker goes on to run other
# tests, so outside a block _wall_time reads the real clock.
_clock_depth = [0]


def _wall_time():
    if not _clock_depth[0]:
        return _REAL_TIME()
    run = _clock_run[0]
    printer = getattr(run, "printer", None)
    return WALL_EPOCH + (printer.reactor.monotonic() if printer is not None else 0.)


def follow_wall_clock(run):
    """Read time.time() from `run`'s printer from now on, or from the epoch alone with None, as a printer is built."""
    _clock_run[0] = run


@contextlib.contextmanager
def simulated_wall_clock():
    real = time.time
    time.time = _wall_time
    if not _clock_depth[0]:
        # A Run built outside any block, as a test may build one, followed its printer; a block starts at the epoch.
        _clock_run[0] = None
    _clock_depth[0] += 1
    try:
        yield
    finally:
        _clock_depth[0] -= 1
        time.time = real
        _clock_run[0] = None


def _slot_number(slot):
    try:
        return int(str(slot)[4:])
    except ValueError:
        return 0


@dataclass
class Event:
    kind: str
    name: str
    source: str
    apply: Callable

    @property
    def key(self):
        return "%s:%s" % (self.kind, self.name)

    def describe(self):
        return {"timer": "timer %s comes due", "handler": "event %s arrives", "command": "operator sends %s",
                "sensor": "sensor: %s", "error": "a Klipper error %s", "restart": "%s",
                "power_cut": "%s"}[self.kind] % (self.name,)


# The coarse state
def _coarse(value, deep):
    if value is None or isinstance(value, (bool, int, str)):
        return value
    if isinstance(value, float):
        return round(value, 2) if deep else None
    if isinstance(value, dict):
        return tuple(sorted((str(k), _coarse(v, deep)) for k, v in value.items()))
    if isinstance(value, (set, frozenset)):
        return tuple(sorted(repr(_coarse(v, deep)) for v in value))
    if isinstance(value, (list, tuple)):
        return tuple(_coarse(v, deep) for v in value)
    return type(value).__name__


def coarse_state(run, deep=False):
    """The flow phase, homed axes, heater targets, print and pause state, the Box's state, saved variables, the
    observer's part and resume, the G-code coordinate frame, and each Valve Oil module's own status. The deep state
    adds positions.

    The frame (G92's and SET_GCODE_OFFSET's offsets, absolute or relative moves, the speed and flow factors) is in
    even the coarse state: unlike a position, which the print's next absolute move sets again, it stays and moves
    everything the print does after it."""
    printer = run.printer
    now = printer.reactor.monotonic()
    owner = printer.gcode.get_mutex().owner
    holder = None
    if owner is not None:
        stack = printer._stacks.get(owner) or []
        holder = stack[0].split()[0].upper() if stack else "?"
    stats = printer.lookup_object("print_stats")
    manager = printer.lookup_object("print_stats_manager", None)
    vendor = printer.vendor
    task = getattr(getattr(vendor.controller, "task_queue_manager", None), "current_task", None)
    sensor = printer.lookup_object("filament_switch_sensor filament_switch_sensor", None)
    state = [
        (run.flow.name if run.flow else None, run.step_index, holder,
         printer.lookup_object("virtual_sdcard").is_active()),
        "".join(sorted(printer.toolhead.homed)),
        tuple((name, heater.target_temp) for name, heater in sorted(printer.lookup_object("heaters").heaters.items())),
        (stats.state, printer.lookup_object("pause_resume").is_paused,
         _coarse(manager.get_status(now), deep) if manager is not None else None),
        (vendor.hub_slot, tuple(sorted(vendor.inlets)), task.status()["current_step"] if task else None,
         task.is_paused if task else None, vendor.is_tool_change, vendor.exclude_tool, tuple(sorted(vendor.drying)),
         sensor.get_status(now)["filament_detected"] if sensor is not None else None),
        _coarse(printer.variables(), deep),
        (run.observer.part_on_bed, run.observer.resume_pending is not None),
        _frame(printer.lookup_object("gcode_move")),
    ]
    for name, obj in sorted(printer.objects.items()):
        if name.startswith("vo_") and hasattr(obj, "get_status"):
            try:
                state.append((name, _coarse(obj.get_status(now), deep)))
            except Exception:
                state.append((name, "status failed"))
    if deep:
        state.append(tuple(round(v, 2) for v in printer.toolhead.commanded_pos))
        state.append(printer.lookup_object("virtual_sdcard").file_position)
    return hashlib.sha1(repr(state).encode()).hexdigest()


def _frame(gcode_move):
    """The G-code coordinate frame, without the extruder's offset, which a print's G92 E0 sets line by line."""
    return (tuple(round(v, 2) for v in gcode_move.base_position[:3]),
            tuple(round(v, 3) for v in gcode_move.homing_position[:3]), gcode_move.absolute_coord,
            gcode_move.allow_absolute_extrude, round(gcode_move.speed_factor, 6), round(gcode_move.extrude_factor, 4))


def event_context(run):
    """What an event's effect depends on, for pruning at PR depth: the print and pause state, homed axes, who holds
    the G-code lock, the Box task's step, which heaters are on, and whether a part is on the bed. The rest of the
    coarse state changes line by line in a print without changing what an event does."""
    printer = run.printer
    owner = printer.gcode.get_mutex().owner
    holder = None
    if owner is not None:
        stack = printer._stacks.get(owner) or []
        holder = stack[0].split()[0].upper() if stack else "?"
    vendor = printer.vendor
    task = getattr(getattr(vendor.controller, "task_queue_manager", None), "current_task", None)
    state = ("".join(sorted(printer.toolhead.homed)), holder,
             printer.lookup_object("print_stats").state, printer.lookup_object("pause_resume").is_paused,
             printer.lookup_object("virtual_sdcard").is_active(), task.status()["current_step"] if task else None,
             vendor.hub_slot, tuple(name for name, heater in sorted(printer.lookup_object("heaters").heaters.items())
                                    if heater.target_temp > 0), run.observer.part_on_bed)
    return hashlib.sha1(repr(state).encode()).hexdigest()


# Finding events
def _sends_gcode(callback) -> bool:
    function = getattr(callback, "__func__", callback)
    module = sys.modules.get(getattr(function, "__module__", ""), None)
    if getattr(function, "__module__", "") == "extras.delayed_gcode":
        return True
    try:
        source = inspect.getsource(module) if module is not None else ""
    except (OSError, TypeError):
        return True
    return "run_script" in source


def _timer_name(timer):
    callback = getattr(timer, "underlying_callback", None) or timer.callback
    actor = observe.callback_actor(callback)
    function = getattr(callback, "__func__", callback)
    if actor.startswith("delayed_gcode") or actor.startswith("qidi:"):
        return actor
    return "%s.%s" % (actor, getattr(function, "__name__", "?"))


def _timer_events(run, point):
    found = []
    reactor = run.printer.reactor
    names = set()
    for timer in list(reactor.timers):
        callback = getattr(timer, "underlying_callback", None) or timer.callback
        if callback is None or timer.greenlet is not None or timer.running or timer.waketime >= hardware.NEVER:
            continue
        name = _timer_name(timer)
        if name == observe.PRINT or name in names or name.startswith(("operator:", "sensor:")):
            continue
        if point.boundary and not _sends_gcode(callback):
            continue
        names.add(name)
        found.append(Event("timer", name, observe.callback_source(callback), _fire_timer(timer)))
    return found


def _fire_timer(timer):
    def apply(run, point):
        reactor = run.printer.reactor
        original = timer.callback

        def once(eventtime):
            timer.callback = original
            try:
                return original(eventtime)
            finally:
                run.injected_done = True
        once.ordering_wraps = original
        once.ordering_actor = getattr(timer, "ordering_origin", None) or observe.callback_actor(
            getattr(timer, "underlying_callback", None) or original)
        timer.callback = once
        timer.waketime = reactor.monotonic()
        if point.boundary:
            reactor.pause(reactor.monotonic())
    return apply


def _handler_events(run, point):
    found = []
    if point.boundary:
        return found
    for event, args in HANDLER_ARGS.items():
        for callback in run.printer.event_handlers.get(event, ()):
            found.append(Event("handler", "%s %s" % (event, observe.callback_actor(callback)),
                               observe.callback_source(callback), _send_handler(callback, args)))
    return found


def _send_handler(callback, args):
    def apply(run, point):
        def send(eventtime):
            try:
                hardware.handling(callback, *args(run))
            finally:
                run.injected_done = True
        send.ordering_actor = observe.callback_actor(callback)
        run.printer.reactor.register_callback(send)
    return apply


def _in_callback(actor, work):
    """An event's work, run as a reactor callback under its actor, now."""
    def apply(run, point):
        reactor = run.printer.reactor

        def callback(eventtime):
            try:
                work(run)
            except run.printer.command_error:
                pass
            except hardware.HarnessGap:
                raise
            except Exception:
                # As a script from Moonraker: Klipper has handled it, shutting down on an internal error, and the
                # error goes back to whoever sent it.
                pass
            finally:
                run.injected_done = True
        callback.ordering_actor = actor
        reactor.register_callback(callback)
        reactor.pause(reactor.monotonic())
    return apply


def _command_events(explorer, run, point):
    if not point.boundary:
        return []
    found = []
    commands = explorer.operator_commands.get(run.printer_id, ())
    phase = phase_of(run.printer)
    for command in commands:
        # At PR depth, only commands that change something in the phase the printer is in.
        if isinstance(commands, dict) and not explorer.deep and phase not in commands[command]:
            continue
        found.append(Event("command", command, _command_source(run.printer, command),
                           _in_callback(observe.OPERATOR + command, lambda r, c=command: send_operator(r.printer, c))))
    return found


def send_operator(printer, command):
    """The operator's command, as Moonraker sends it: through Klipper's gcode/script endpoint."""
    printer.lookup_object("webhooks").call("gcode/script", script=command)


def _command_source(printer, command):
    macro = printer.lookup_object("gcode_macro %s" % (command,), None)
    if macro is not None:
        return "[gcode_macro %s]" % (command,)
    handler = printer.gcode.ready_gcode_handlers.get(command)
    return observe.callback_source(handler) if handler is not None else "?"


def _sensor_events(run, point):
    if not point.boundary:
        return []
    printer = run.printer
    vendor = printer.vendor
    found = []
    sensor = printer.lookup_object("filament_switch_sensor filament_switch_sensor", None)
    if sensor is not None:
        detected = sensor.get_status(None)["filament_detected"]
        name = "toolhead sensor clears" if detected else "toolhead sensor sees filament"
        found.append(Event("sensor", name, "filament_switch_sensor",
                           _in_callback(observe.SENSOR + name, lambda r, d=detected: r.printer.set_filament_detected(
                               not d))))
    for slot in sorted(vendor.steppers, key=lambda s: int(s[4:])):
        if slot in vendor.inlets:
            name = "%s inlet clears" % (slot,)
            work = (lambda r, s=slot: r.printer.vendor.pull(s))
        else:
            name = "%s inlet fills" % (slot,)
            work = (lambda r, s=slot: r.printer.vendor.insert(s))
        found.append(Event("sensor", name, "qidi.BoxStepper.runout_button_callback",
                           _in_callback(observe.SENSOR + name, work)))
    if vendor.box_extras is not None:
        loaded = vendor.variables().get("last_load_slot", EMPTY_SLOT)
        if vendor.hub_slot is not None:
            found.append(Event("sensor", "hub clears", "qidi.BoxExtras.b_button_callback",
                               _in_callback(observe.SENSOR + "hub clears",
                                            lambda r: setattr(r.printer.vendor, "hub_slot", None))))
        if loaded in vendor.steppers and loaded in vendor.inlets and sensor is not None:
            found.append(Event("sensor", "%s runs out" % (loaded,), "the loaded slot's inlet, the hub, and the toolhead",
                               _in_callback(observe.SENSOR + "runout", _runs_out(loaded))))
    if printer.printer_id != flows.Q2:
        boxes = vendor.setup.boxes
        name = "a Box disconnects" if boxes else "a Box connects"
        found.append(Event("restart", name, "box.cfg rewritten and Klipper restarted",
                           _restart_event(name, boxes=0 if boxes else 1)))
    return found


def _runs_out(slot):
    def work(run):
        vendor = run.printer.vendor
        vendor.pull(slot)
        vendor.hub_slot = None
        run.printer.set_filament_detected(False)
    return work


def _failure_events(run, point):
    found = []
    # Raised into the command waiting here; at a boundary no command is running for it to fail.
    if point.holds_lock and not point.boundary and point.stack:
        found.append(Event("error", "at %s" % (point.stack[0].split()[0],), "the command running", _error))
    found.append(Event("restart", "Klipper restarts", "klippy restart", _restart_event("Klipper restarts")))
    found.append(Event("power_cut", "the power is cut", "power cut", _restart_event("the power is cut",
                                                                                     slow_ready=6.)))
    return found


def _error(run, point):
    run.injected_done = True
    raise run.printer.command_error("ordering check: a Klipper error at this command")


def _restart_event(label, *, slow_ready=0., boxes=None):
    def apply(run, point):
        restart(run, slow_ready=slow_ready, boxes=boxes, label=label)
        run.injected_done = True
        run.explorer.child_report(run, "fail" if run.checker.found else ("gap" if properties.unjudged() else "pass"))
    return apply


def events_at(explorer, run, point):
    events = _timer_events(run, point) + _handler_events(run, point)
    events += _command_events(explorer, run, point) + _sensor_events(run, point) + _failure_events(run, point)
    return events


# Restarts
# How far into a slow start the operator resumes the print from QIDI's power-loss prompt: Klipper reads ready, and
# takes commands, before its ready callbacks run, so this is while one still runs.
RESUME_DURING_START = 1.


def restart(run, *, slow_ready=0., boxes=None, label="a Klipper restart"):
    """Klipper starts again with what's on disk; see _restart. An event injected inside one of the old printer's
    timer callbacks restarts from a greenlet of its own, which the new reactor takes for its console."""
    if not isinstance(greenlet.getcurrent(), hardware._TimerGreenlet):
        return _restart(run, slow_ready=slow_ready, boxes=boxes, label=label)
    return greenlet.greenlet(lambda: _restart(run, slow_ready=slow_ready, boxes=boxes, label=label)).switch()


def _restart(run, *, slow_ready=0., boxes=None, label="a Klipper restart"):
    """Klipper starts again with what's on disk, and QIDI's power-loss resume runs where it is offered: a print was
    printing or paused. With slow_ready, a ready callback before QIDI's Box controller's takes that long, as on a slow
    start after a power cut, and the resume comes in while it runs, so vo_box_rfid's start-up read retry runs during
    the resumed print. The run carries on with the new printer, its own observer, and the violations already found."""
    from installer.tests.gcode_flow.printer import FlowPrinter

    old = run.printer
    observer = run.observer
    stats = old.lookup_object("print_stats").state
    sdcard = old.lookup_object("virtual_sdcard")
    variables = old.variables()
    vendor = old.vendor
    tools = {tool: variables.get("value_t%d" % tool) for tool in range(16) if variables.get("value_t%d" % tool)}
    box = BoxSetup(boxes=vendor.setup.boxes if boxes is None else boxes, enable_box=variables.get("enable_box", 0),
                   tools=tools, loaded_slot=variables.get("last_load_slot", EMPTY_SLOT),
                   current_tool=variables.get("extrude_state", -1), hub=vendor.hub_slot,
                   inlets=frozenset(vendor.inlets), caught=vendor.caught)
    sensor = old.lookup_object("filament_switch_sensor filament_switch_sensor", None)
    filament = sensor.get_status(None)["filament_detected"] if sensor is not None else True
    physical = observer.physical(old.toolhead.commanded_pos)
    offered = stats in ("printing", "paused") and getattr(sdcard, "current_file", None) is not None
    resume = None
    if offered:
        path = sdcard.current_file.name
        exclude = old.lookup_object("exclude_object")
        last_print = observer.last_print_position or physical
        nozzle = old.lookup_object("heaters").lookup_heater("extruder").target_temp
        bed = old.lookup_object("heaters").lookup_heater("heater_bed").target_temp
        resume = (os.path.basename(path), Path(path).read_bytes(),
                  flows.power_loss_state(file_position=sdcard.file_position,
                                         cancelled=[name for name in exclude.excluded_objects],
                                         gcode_position=(*last_print[:3], 0), toolhead=(*physical[:3], 0),
                                         nozzle=nozzle or flows.NOZZLE, bed=bed, objects=exclude.objects))
    found = run.checker.found

    def started(printer):
        """From when every object exists: the run follows the new printer."""
        run.printer = printer
        run.observer = observe.Observer(printer, physical=physical, part_on_bed=observer.part_on_bed)
        # Where the print was, which the power-loss resume's first move must start from (S2.8).
        run.observer.print_z = observer.print_z
        run.observer.last_print_position = observer.last_print_position
        run.checker = properties.Checker(run)
        run.checker.found = found
        run.errors_seen = len(hardware.ERRORS)
        run.observer.step = run.step_index

    def resumes(printer, send):
        if resume is None:
            return
        name, data, state = resume
        (printer.root / ".cache" / name).write_bytes(data)
        try:
            send("SDCARD_POWER_OFF_CONTINUES_PINT_FILE STATE=%s" % (state,))
        except printer.command_error as error:
            run.step_errors.append("power-loss resume: %s" % (str(error).split("\n")[0],))
        except hardware.HarnessGap:
            pass

    def during_start(eventtime):
        printer = printer_box[0]
        if printer.get_state_message()[1] != "ready":
            return eventtime + .25
        # Klipper reads the sensor's pin as its MCU starts, where the harness sets it after the ready callbacks.
        if sensor is not None:
            printer.set_filament_detected(filament)
        resumes(printer, printer.gcode.run_script)
        return hardware.NEVER
    during_start.ordering_actor = observe.FLOW

    printer_box = []

    class Starting(FlowPrinter):
        def _build(self, filament_detected):
            printer_box.append(self)
            self.register_event_handler("klippy:connect", lambda: started(self))
            if slow_ready and resume is not None:
                self.reactor.register_timer(during_start, self.reactor.monotonic() + RESUME_DURING_START)
            super()._build(filament_detected)

    run.step_label = "%s, then %s" % (label, "QIDI's power-loss resume" if offered else "the clock running on")
    run.steps = run.steps[:run.step_index + 1]
    printer = Starting(old.printer_id, box=box, variables=variables, filament_detected=filament,
                       slow_ready=slow_ready, shared=SHARED_READ_ONLY)
    if not slow_ready:
        resumes(printer, printer.command)
    try:
        printer.reactor.advance(printer.reactor.monotonic() + flows.SETTLE)
    except hardware.HarnessGap:
        pass
    run.checker.check(final=True)


def print_file_offset(printer):
    """The open print file's offset, which a parent reads just before it forks: parent and child share the open file,
    so once the parent's print reads on, the child would find the offset the parent moved it to and skip lines."""
    current = getattr(printer.lookup_object("virtual_sdcard"), "current_file", None)
    try:
        return os.lseek(current.fileno(), 0, os.SEEK_CUR) if current is not None else None
    except (AttributeError, OSError, ValueError):
        return None


def isolate_files(run, slots=None, offset=None):
    """A forked child shares its printer's files with the parent and every other child: Klipper's save_variables
    reads its file back after each save, and a print reads its file as it goes. Give the child a copy of
    printer_data of its own, point the printer's objects at it, and move the open print file's descriptor to the
    copy under the same number, at `offset`, what print_file_offset gave in the parent before the fork. Returns the
    copy's folder, for child_exit to remove.

    `slots` is what path_slots(run.printer) gave in the parent just before the fork, which saves the child walking
    the printer's objects again; without it the child walks them."""
    old_base = run.printer.root.parent
    new_base = Path(tempfile.mkdtemp(prefix=old_base.name[:24] + "-child-", dir=old_base.parent))
    old_text, new_text = str(old_base), str(new_base)
    _mirror(run.printer.root, new_base / run.printer.root.name)
    if slots is None:
        slots = path_slots(run.printer)
    for container, key in slots:
        container[key] = _moved(container[key], old_text, new_text)
    sdcard = run.printer.lookup_object("virtual_sdcard")
    current = getattr(sdcard, "current_file", None)
    name = getattr(current, "name", None)
    if current is not None and isinstance(name, str) and name.startswith(old_text):
        try:
            descriptor = current.fileno()
        except (OSError, ValueError):
            descriptor = None
        if descriptor is not None and offset is not None:
            private = os.open(new_text + name[len(old_text):], os.O_RDONLY)
            os.lseek(private, offset, os.SEEK_SET)
            os.dup2(private, descriptor)
            os.close(private)
    return new_base


# printer_data entries nothing writes while a flow runs: the installed Klipper's code.
SHARED_READ_ONLY = ("klipper",)
# The config files written while a flow runs, in place. Klipper's SAVE_CONFIG and Valve Oil's saves replace a file
# by renaming over it, which replaces the link and leaves the parent's file alone.
WRITTEN_IN_PLACE = ("saved_variables.cfg",)


def _mirror(source: Path, target: Path):
    """target as a copy of source, with the config folder's entries linked rather than copied, except the files
    written in place, as copying the stock config for each child took most of its start."""
    target.mkdir()
    for entry in os.scandir(source):
        path = target / entry.name
        if entry.is_symlink():
            path.symlink_to(os.readlink(entry.path))
        elif entry.name in SHARED_READ_ONLY or (source.name == "config" and entry.name not in WRITTEN_IN_PLACE):
            path.symlink_to(entry.path)
        elif entry.is_dir():
            _mirror(Path(entry.path), path)
        else:
            shutil.copyfile(entry.path, path)


def temp_roots() -> int:
    """How many temporary folders the harness has made in this process, to tell a child's own from its parent's."""
    from installer.tests import helpers
    return len(helpers._TEMP_ROOTS)


def alarm_in_child(seconds, files):
    """Stop the child after `seconds`, by SIGALRM as the parent reads it, once it has removed its folders.
    `files()` gives (its printer_data copy, temp_roots() when it started)."""
    def expired(signum, frame):
        remove_child_files(*files())
        signal.signal(signal.SIGALRM, signal.SIG_DFL)
        os.kill(os.getpid(), signal.SIGALRM)
    signal.signal(signal.SIGALRM, expired)
    signal.alarm(seconds)


def remove_child_files(child_files, roots_before):
    """Remove what a child made: its printer_data copy and the printers it built, as Klipper restarts. os._exit
    skips the harness's own removal at exit, and the parent's folders stay for the parent."""
    from installer.tests import helpers
    if child_files is not None:
        shutil.rmtree(child_files, ignore_errors=True)
    helpers.remove_temp_roots(roots_before)


def _moved(value, old_text, new_text):
    if isinstance(value, str):
        return new_text + value[len(old_text):]
    return type(value)(new_text + str(value)[len(old_text):])


def path_slots(printer):
    """Where the printer and its objects hold a path under its printer_data's folder, two levels down: (container,
    key) for each, with the objects' attributes as their __dict__. isolate_files points each at the child's copy.
    The walk only reads, so a parent can make it before it forks and each child it forks there take the result."""
    old_text = str(printer.root.parent)
    found = []

    def holds_path(value):
        if isinstance(value, str):
            return value.startswith(old_text)
        return isinstance(value, PurePath) and str(value).startswith(old_text)

    def fix(container, depth):
        if id(container) in seen:
            return
        seen.add(id(container))
        if isinstance(container, dict):
            items = list(container.items())
        elif isinstance(container, list):
            items = list(enumerate(container))
        else:
            attributes = getattr(container, "__dict__", None)
            if attributes is None or isinstance(container, type) or callable(container):
                return
            items = list(attributes.items())
            container = attributes
        for key, value in items:
            if holds_path(value):
                found.append((container, key))
            elif depth and not isinstance(value, (str, bytes, int, float, bool, type(None))):
                fix(value, depth - 1)

    seen = set()
    fix(printer, 1)
    for obj in list(printer.objects.values()) + [printer.vendor]:
        fix(obj, 2)
    return found


# Operator commands
def renamed_commands() -> set:
    tree = ast.parse((REPO_ROOT / "installer/klipper/extras/renamed_commands.py").read_text(encoding="utf-8"))
    for node in tree.body:
        if isinstance(node, ast.Assign) and any(getattr(t, "id", None) == "RENAMED" for t in node.targets):
            return {key.value for key in node.value.keys}
    return set()


def cache_key() -> str:
    digest = hashlib.sha256()
    for relative in CACHE_INPUTS:
        path = REPO_ROOT / relative
        files = [path] if path.is_file() else sorted(p for p in path.rglob("*") if p.is_file()
                                                       and "__pycache__" not in p.parts)
        for file in files:
            digest.update(str(file.relative_to(REPO_ROOT)).encode())
            digest.update(file.read_bytes())
    return digest.hexdigest()[:16]


def full_state(run):
    printer = run.printer
    now = printer.reactor.monotonic()
    parts = [coarse_state(run, deep=True)]
    for name, obj in sorted(printer.objects.items()):
        if name.startswith(("gcode_macro ", "fan", "output_pin", "heater_fan", "fan_generic", "gcode_move")):
            try:
                parts.append((name, _coarse(getattr(obj, "variables", None) or obj.get_status(now), True)))
            except Exception:
                pass
    parts.append((printer.is_shutdown(),))
    return hashlib.sha1(repr(parts).encode()).hexdigest()


# The printer's phases an operator command is tried in. A command such as FLOW_STOP changes something only while a
# Box flow waits paused.
PHASES = ("idle", "homed", "printing", "paused", "box_flow")


def phase_of(printer) -> str:
    if printer.lookup_object("pause_resume").is_paused:
        return "paused"
    if _box_task(printer) is not None and printer.lookup_object("print_stats").state != "printing":
        return "box_flow"
    # Between a resume and the print loop's first line, print_stats still reads paused.
    if printer.lookup_object("print_stats").state in ("printing", "paused"):
        return "printing"
    return "homed" if set("xyz") <= set(printer.toolhead.homed) else "idle"


def operator_commands(printer_id, jobs, log=print) -> dict:
    """{command: the phases it changes something in}: registered commands and Valve Oil's macros an operator can send
    that change something when sent bare on an idle, homed, printing, or paused printer or with a Box flow paused, one
    for each set of commands that leave the same state; cached per printer under build/ by the code that decides it."""
    key = cache_key()
    path = CACHE / ("commands-%s-%s.json" % (printer_id, key))
    if path.exists():
        return json.loads(path.read_text(encoding="utf-8"))["commands"]
    started = time.monotonic()
    changed: dict = {}
    no_stand_in: set = set()
    effects: dict = {}
    for phase in PHASES:
        if phase == "box_flow" and printer_id == flows.Q2:
            # The Q2's Box is RS-485, which the Box flow stand-ins don't cover.
            continue
        with simulated_wall_clock():
            results = _try_commands(printer_id, phase, jobs)
        if None not in results:
            raise RuntimeError("%s: the %s trial never reached a point to send commands at" % (printer_id, phase))
        base = results.pop(None)
        for command, (state, gap) in results.items():
            effects.setdefault(command, []).append(state)
            if gap:
                no_stand_in.add(command)
            elif state != base[0]:
                changed.setdefault(command, []).append(phase)
    # Commands that leave the printer in the same state as each other in every phase are one event: the first by name
    # stands for the rest.
    alike: dict = {}
    for command in sorted(set(changed) - no_stand_in):
        alike.setdefault(tuple(effects[command]), []).append(command)
    commands = {group[0]: changed[group[0]] for group in alike.values()}
    CACHE.mkdir(parents=True, exist_ok=True)
    for old in CACHE.glob("commands-%s-*.json" % (printer_id,)):
        old.unlink()
    path.write_text(json.dumps({"commands": commands, "alike": {group[0]: group[1:] for group in alike.values()
                                                                if len(group) > 1},
                                "no_stand_in": sorted(no_stand_in)}, indent=1), encoding="utf-8")
    log("%s: %d operator commands change something, %d unlike each other (%d have no stand-in), found in %.0f s"
        % (printer_id, len(set(changed) - no_stand_in), len(commands), len(no_stand_in),
           time.monotonic() - started))
    return commands


# The operator's emergency stop shuts Klipper down, which is what it's for.
NOT_OPERATOR_EVENTS = ("M112",)


def _candidates(printer):
    renamed = renamed_commands()
    handlers = printer.gcode.ready_gcode_handlers
    # A macro's rename_existing leaves the command it wraps under NAME.<number>, which only the macro sends.
    return sorted(name for name in handlers
                  if not name.startswith("_") and name not in renamed and name.isupper()
                  and name not in NOT_OPERATOR_EVENTS and name.partition(".")[0] not in handlers.keys() - {name})


def _try_commands(printer_id, phase, jobs):
    """{command or None: (full state hash after it, whether it hit a harness gap)} from one phase."""
    from installer.tests.safety.ordering.explore import Run

    start = flows.START_STATES["box" if printer_id != flows.Q2 else "no_box"]
    if phase == "box_flow":
        start = flows.START_STATES["box_caught"]
    flow = flows.Flow("operator commands", lambda run: [], (start.name,))
    run = Run(printer_id, flow, start, None)
    printer = run.printer
    results = {}
    target = {"run": None}
    if phase == "box_flow":
        # A Box flow paused on an error, as an unload of filament the toolhead holds leaves it, waiting for
        # FLOW_RETRY or FLOW_STOP. A flow while it runs holds the G-code lock, so the console's commands wait for it.
        try:
            printer.command("UNLOAD_FILAMENT_CONTROL SLOT=0 COLD=0")
        except printer.command_error:
            pass
    elif phase == "idle":
        printer.idle(homed=False)
    elif phase == "paused":
        from installer.tests.gcode_flow import slicer
        from installer.tests.safety.ordering.flows import _ready_to_print
        _ready_to_print(run)
        printer.print_file(slicer.print_with_pause("orca", printer_id).text)
    if phase != "printing":
        _fork_commands(run, _candidates(printer), results, jobs, console=True)
        return results
    # Long moves, so the print loop waits on the toolhead's queue as a real print does and a command gets the lock.
    text = "\n".join("G1 X%d Y150 E1 F3000" % (100 if i % 2 else 150,) for i in range(40))
    lines = [0]

    def at_point(point):
        if point.kind == "line" and target["run"] is None:
            lines[0] += 1
            if lines[0] == 10:
                target["run"] = True
                _fork_commands(run, _candidates(printer), results, jobs, console=False, carry_on=True)
    printer.reactor.scheduler = at_point
    from installer.tests.safety.ordering.flows import _ready_to_print
    _ready_to_print(run)
    try:
        printer.print_file(text)
    except BaseException:
        if _CARRYING is None:
            raise
    if _CARRYING is not None:
        # A child that let the print carry on past its command: the print runs out, then it reports.
        write, child_files, roots_before = _CARRYING
        _report_command(run, write, child_files, roots_before, console=False)
    return results


def _box_task(printer):
    return getattr(getattr(printer.vendor.controller, "task_queue_manager", None), "current_task", None)


# In a child trying a command mid-print: (report pipe, its files, the temp roots before it).
_CARRYING = None


def _report_command(run, write, child_files, roots_before, console):
    gap = False
    try:
        # Long enough for the short print to end, so a command that only made it wait for the lock is alike.
        run.printer.reactor.advance(run.printer.reactor.monotonic() + COMMAND_SETTLE)
        if console:
            run.printer.reactor.settle()
    except hardware.HarnessGap:
        pass
    except BaseException:
        pass
    # A hang is the command's own effect, which S2.5 judges, not a gap in the stand-ins.
    gap = bool(properties.unjudged())
    os.write(write, json.dumps([full_state(run), gap]).encode())
    remove_child_files(child_files, roots_before)
    os._exit(0)


def _fork_commands(run, commands, results, jobs, console, carry_on=False):
    global _CARRYING
    children = {}

    def reap(keep):
        while len(children) > keep:
            pid, _status = os.waitpid(-1, 0)
            entry = children.pop(pid, None)
            if entry is None:
                continue
            read, command = entry
            data = b""
            while True:
                chunk = os.read(read, 4096)
                if not chunk:
                    break
                data += chunk
            os.close(read)
            try:
                state, gap = json.loads(data.decode())
            except ValueError:
                state, gap = "hung", True
            results[command] = (state, gap)

    for command in [None] + list(commands):
        reap(jobs - 1)
        sys.stdout.flush()
        sys.stderr.flush()
        offset = print_file_offset(run.printer)
        read, write = os.pipe()
        gc.freeze()
        pid = os.fork()
        if pid:
            gc.unfreeze()  # as the explorer's parent does after a fork
            os.close(write)
            children[pid] = (read, command)
            continue
        os.close(read)
        roots_before, child_files = temp_roots(), None
        alarm_in_child(COMMAND_SECONDS, lambda: (child_files, roots_before))
        try:
            child_files = isolate_files(run, offset=offset)
            run.printer.reactor.scheduler = None
            hardware.GAPS.clear()
            # The baseline goes the same way with nothing to run, so only the command's own effect differs.
            apply = _in_callback(observe.OPERATOR + (command or "nothing"),
                                 lambda r, c=command: c is not None and send_operator(r.printer, c))
            apply(run, type("P", (), {"boundary": True})())
        except BaseException:
            pass
        if carry_on:
            _CARRYING = (write, child_files, roots_before)
            return
        _report_command(run, write, child_files, roots_before, console)
    reap(0)
