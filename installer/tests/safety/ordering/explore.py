"""The ordering explorer: run a flow, and at each point where something could arrive, fork a child that injects one
event, finishes the flow, and checks the rank-2 properties.

A flow runs twice in the parent. The first run records the coarse state at each boundary. The second runs the same
way and, at each injection point, forks one child per event not yet tried from the same coarse state. A child checks
the properties at each boundary after it injects, and stops with a pass once its coarse state at a boundary matches the
uninjected run's at the same boundary and its event has finished, since from there it runs as the uninjected run did.
A child's verdict is its own: it doesn't stop where another child's state matches its own, so a full run judges each
case as its replay does, whatever order the children run in.
The console's waits with the G-code lock free, such as a flow's wait for a cooldown, are kept and matched as boundaries
are, so a child injected before a long wait stops there rather than running the wait out.

Points (hardware.py's Reactor.scheduler):
- "wait": a timer callback or the console is about to wait. Timers and event handlers that don't need the G-code
  lock, and failures, arrive here.
- "command" and "line": a boundary between top-level commands, the flow's or the print file's. Operator commands,
  sensors, timers that send G-code, and failures arrive here.
"""
from __future__ import annotations

import gc
import json
import os
import random
import signal
import sys
import time
import traceback
from dataclasses import dataclass, field

import greenlet

from installer.tests.gcode_flow import hardware
from installer.tests.gcode_flow.printer import close_printers
from installer.tests.safety.ordering import events as event_sources
from installer.tests.safety.ordering import flows, observe, properties

# A child's report, as JSON, must fit the pipe it writes to before the parent reads it.
MAX_REPORT = 48 * 1024
RANDOM_SEED = 0


@dataclass
class Point:
    id: tuple
    kind: str
    step: int
    waiter: str | None
    holds_lock: bool
    stack: tuple
    # The console waits with the G-code lock free.
    quiet: bool = False

    @property
    def label(self):
        return ".".join(str(part) for part in self.id)

    @property
    def boundary(self):
        return self.kind in ("command", "line")


@dataclass
class Result:
    replay: str
    printer: str
    flow: str
    start: str
    point: str
    event: str
    source: str
    status: str
    step: str = ""
    violations: list = field(default_factory=list)
    gaps: list = field(default_factory=list)
    detail: str = ""


class Run:
    """One run of a flow on a fresh printer from a start state."""

    def __init__(self, printer_id, flow, start, explorer=None, *, slow_ready=0., setup=None):
        hardware.ERRORS.clear()
        self.printer_id, self.flow, self.start = printer_id, flow, start
        self.explorer = explorer
        # Valve Oil's Z home picks a point near the bed's centre with Jinja's random filter (kinematics.cfg), so each
        # run, and so each child and replay, draws the same points from here.
        random.seed(RANDOM_SEED)
        event_sources.follow_wall_clock(None)
        self.printer = flows.build(printer_id, start, slow_ready=slow_ready)
        event_sources.follow_wall_clock(self)
        if setup is not None:
            setup(self)
        self.observer = observe.Observer(self.printer, part_on_bed=start.part_on_bed)
        self.checker = properties.Checker(self)
        self.errors_seen = 0
        self.expect_shutdown = False
        self.step_index = -1
        self.step_label = "start state"
        self.counters: dict = {}
        self.steps = flow.steps(self) if flow is not None else []
        self.step_errors: list[str] = []
        # Set in a child: the event it injected, whether it has finished, and the uninjected run's states.
        self.injected = None
        self.injected_done = False
        self.baseline_states: dict | None = None
        self.printer.reactor.scheduler = self._on_point

    # Points
    def _point_id(self, point):
        step = self.step_index
        if point.kind == "line":
            sdcard = self.printer.lookup_object("virtual_sdcard")
            line = ("L", step, self.observer.sessions, sdcard.file_position)
            # The print loop can pass one place in the file twice, and a replay injects at the one its id names.
            self.counters[line] = self.counters.get(line, 0) + 1
            return line if self.counters[line] == 1 else line + (self.counters[line],)
        key = (point.kind, step)
        self.counters[key] = self.counters.get(key, 0) + 1
        return ("W" if point.kind == "wait" else "C", step, self.counters[key])

    def _on_point(self, schedule_point):
        if self.printer.is_shutdown():
            return
        point_id = self._point_id(schedule_point)
        observer = self.observer
        waiter = None
        if schedule_point.timer is not None:
            waiter = observe.callback_actor(schedule_point.timer.callback)
        current = greenlet.getcurrent()
        mutex = self.printer.gcode.get_mutex()
        point = Point(point_id, schedule_point.kind, self.step_index, waiter, mutex.owner is current,
                      tuple(self.printer.stack),
                      quiet=schedule_point.kind == "wait" and schedule_point.timer is None and not mutex.locked)
        if self.injected is not None:
            self._child_point(point)
        elif self.explorer is not None:
            self.explorer.at_point(self, point)

    # Driving
    def drive(self):
        for index, (label, step) in enumerate(self.steps):
            self.step_index, self.step_label = index, label
            self.observer.step = index
            try:
                step(self)
            except self.printer.command_error as error:
                self.step_errors.append("%s: %s" % (label, str(error).split("\n")[0]))
            except hardware.HarnessGap:
                pass
            except Exception as error:
                # Klipper shuts down on an internal error in a command, and S2.5 judges that.
                if not self.printer.is_shutdown():
                    raise
                self.step_errors.append("%s: %s" % (label, str(error).split("\n")[0]))
            if self.injected is not None and self.printer.is_shutdown():
                break
        self.step_index, self.step_label = len(self.steps), "the clock running on after the flow"
        self.observer.step = self.step_index
        try:
            if not self.printer.is_shutdown():
                self.printer.reactor.advance(self.printer.reactor.monotonic() + flows.SETTLE)
        except hardware.HarnessGap:
            pass
        violations = self.checker.check(final=True)
        if self.injected is not None:
            self._report("fail" if self.checker.found else ("gap" if properties.unjudged() else "pass"))
        return violations

    # In a child
    def _child_point(self, point):
        if not (point.boundary or point.quiet):
            return
        self.checker.check()
        if self.checker.found:
            self._report("fail")
        if properties.unjudged():
            self._report("gap")
        if not self.injected_done:
            return
        state = event_sources.coarse_state(self)
        baseline = self.baseline_states.get(point.id) if self.baseline_states is not None else None
        if baseline is not None and baseline == state:
            self._report("pass")

    def _report(self, status):
        self.explorer.child_report(self, status)

    # Restarts
    def restart_with_power_loss_resume(self, *, slow_ready=0., boxes=None, label="a Klipper restart"):
        """Klipper restarts with what's on disk, and QIDI's power-loss resume runs where it is offered: a print was
        printing or paused. The new printer carries on as this run's, with its own observer."""
        event_sources.restart(self, slow_ready=slow_ready, boxes=boxes, label=label)


def describe_violation(violation, run) -> dict:
    act = violation.act
    return {"property": violation.property, "sentence": properties.sentence(violation.property),
            "message": violation.message,
            "step": run.steps[act.step][0] if act is not None and act.step < len(run.steps) else run.step_label}


class Explorer:
    """Runs flows and their children on one printer, and collects the results."""

    def __init__(self, *, deep=False, jobs=None, budget_events=None, quiet=False):
        self.deep = deep
        self.jobs = jobs or os.cpu_count() or 1
        self.quiet = quiet
        self.seen: set = set()
        self.results: list[Result] = []
        self.children: dict = {}
        self.stats = {"flows": 0, "points": 0, "events": 0, "runs": 0, "pruned": 0}
        self.runtime_actors: dict = {}
        # Set in a child: where it reports.
        self.report_fd = None
        self.child_files = None
        self.roots_before = 0
        self.child_result = None
        self.replay_target = None
        self.replay_result = None
        self.baseline_states = None
        self.operator_commands = {}
        # (the point, path_slots there) for the children forked at the point the parent is at.
        self._slots = None
        # Pipes the children forked at this point close once they have their own files (_become_child).
        self._isolating: list = []
        # Set in a child: the pipe it closes then.
        self._isolated_fd = None

    # Running flows
    def run_flow(self, printer_id, flow, start):
        try:
            with event_sources.simulated_wall_clock():
                self._run_flow(printer_id, flow, start)
        finally:
            close_printers()

    def _run_flow(self, printer_id, flow, start):
        self.stats["flows"] += 1
        record = Run(printer_id, flow, start, None)
        record.explorer = _Recorder(record)
        record.drive()
        self._note_runtime_actors(record)
        states = record.explorer.states
        found = list(record.checker.found)
        if found or properties.unjudged():
            result = Result(replay_id(printer_id, flow.name, start.name, "-", "none"), printer_id, flow.name,
                            start.name, "-", "none (the flow as it runs)", "", "fail" if found else "gap",
                            violations=[describe_violation(v, record) for v in found], gaps=list(hardware.GAPS))
            self.results.append(result)
        self.baseline_states = states
        run = Run(printer_id, flow, start, self)
        try:
            run.drive()
        except BaseException:
            if self.report_fd is None:
                raise
            self.child_report(run, "crash", detail=traceback.format_exc()[-4000:])
        if self.report_fd is not None:
            self.child_report(run, "crash", detail="the child left its flow without a report")
        self._slots = None

    def at_point(self, run, point):
        self.stats["points"] += 1
        # At PR depth an event is injected once for each context it meets, in any flow: the print, pause, homing,
        # Box, and heater state it depends on, and the command holding the G-code lock, and for an event that runs a
        # background actor's code, the actor waiting here. The deep run injects it at every point of every flow.
        context = None if self.deep else (event_sources.event_context(run), point.boundary)
        for event in event_sources.events_at(self, run, point):
            self.stats["events"] += 1
            if self.deep:
                key = (point.id, run.flow.name, run.start.name, event.key)
            elif event.kind in ("timer", "handler"):
                key = (context, point.waiter, event.key)
            else:
                key = (context, event.key)
            if key in self.seen:
                self.stats["pruned"] += 1
                continue
            self.seen.add(key)
            self._fork(run, point, event)
            if self.report_fd is not None:
                # In the child: no more events here, and no more exploring.
                return
        self._wait_isolated()

    def _wait_isolated(self):
        """Wait until every child forked at this point has its own copy of printer_data. A child copies the parent's
        files after the fork, so a parent that went on meanwhile could hand it a variable it saved later, or a save's
        temporary file, which the child's own saves then wrote through to the parent's folder."""
        for descriptor in self._isolating:
            os.read(descriptor, 1)
            os.close(descriptor)
        self._isolating = []

    def _fork(self, run, point, event):
        self._reap(self.jobs - 1)
        # Every child forked at this point starts from the same objects, so the walk for the paths each points at its
        # own copy of printer_data is made once, here, rather than in each child, where it touched (and so copied)
        # most of the parent's memory.
        if self._slots is None or self._slots[0] is not point:
            self._slots = (point, event_sources.path_slots(run.printer))
        offset = event_sources.print_file_offset(run.printer)
        sys.stdout.flush()
        sys.stderr.flush()
        read, write = os.pipe()
        isolated_read, isolated_write = os.pipe()
        # The collector in a child would touch every object the parent made, copying the pages they sit on.
        gc.freeze()
        pid = os.fork()
        if pid:
            # The child has its own frozen copy. Left frozen here, the parent's printers are never collected, nor
            # the files they hold open.
            gc.unfreeze()
            os.close(write)
            os.close(isolated_write)
            self._isolating.append(isolated_read)
            self.children[pid] = (read, run.printer_id, run.flow.name, run.start.name, point.label, event)
            self.stats["runs"] += 1
            return
        os.close(read)
        os.close(isolated_read)
        for descriptor in self._isolating:
            os.close(descriptor)
        self._isolating = []
        self._isolated_fd = isolated_write
        self.report_fd = write
        self.children = {}
        self.roots_before = event_sources.temp_roots()
        event_sources.alarm_in_child(event_sources.CHILD_SECONDS, lambda: (self.child_files, self.roots_before))
        try:
            self._become_child(run, point, event, offset)
        except run.printer.command_error:
            # The injected Klipper error, raised into the command running.
            raise
        except BaseException:
            self.child_report(run, "crash", detail=traceback.format_exc()[-4000:])
        # The child carries the flow on from here; it reports once it stops or the flow ends.

    def _become_child(self, run, point, event, offset):
        self.child_files = event_sources.isolate_files(run, self._slots[1], offset)
        os.close(self._isolated_fd)
        run.injected = event
        run.baseline_states = self.baseline_states
        run.point_label = point.label
        event.apply(run, point)

    def child_report(self, run, status, detail=""):
        result = Result(replay_id(run.printer_id, run.flow.name, run.start.name, getattr(run, "point_label", "-"),
                                  run.injected.key if run.injected else "none"),
                        run.printer_id, run.flow.name, run.start.name, getattr(run, "point_label", "-"),
                        run.injected.describe() if run.injected else "none",
                        run.injected.source if run.injected else "", status,
                        violations=[describe_violation(v, run) for v in run.checker.found],
                        gaps=list(hardware.GAPS)[:3], detail=detail)
        if self.report_fd is None:
            self.replay_result = result
            raise _ReplayDone()
        text = json.dumps(result.__dict__)
        if len(text) > MAX_REPORT:
            result.detail = result.detail[:2000]
            result.violations = result.violations[:5]
            text = json.dumps(result.__dict__)[:MAX_REPORT]
        os.write(self.report_fd, text.encode())
        os.close(self.report_fd)
        event_sources.remove_child_files(self.child_files, self.roots_before)
        os._exit(0)

    def _reap(self, keep):
        while len(self.children) > keep:
            pid, status = os.waitpid(-1, 0)
            entry = self.children.pop(pid, None)
            if entry is None:
                continue
            read, printer_id, flow, start, point, event = entry
            chunks = []
            while True:
                chunk = os.read(read, 65536)
                if not chunk:
                    break
                chunks.append(chunk)
            os.close(read)
            try:
                data = json.loads(b"".join(chunks).decode())
                self.results.append(Result(**data))
            except ValueError:
                hung = os.WIFSIGNALED(status) and os.WTERMSIG(status) == signal.SIGALRM
                self.results.append(Result(replay_id(printer_id, flow, start, point, event.key), printer_id, flow,
                                           start, point, event.describe(), event.source,
                                           "timeout" if hung else "crash",
                                           detail="the child ran more than %d s" % (event_sources.CHILD_SECONDS,)
                                           if hung else "the child exited without a report (status %d)" % (status,)))

    def _note_runtime_actors(self, run):
        for timer in run.printer.reactor.timers:
            callback = getattr(timer, "underlying_callback", None) or timer.callback
            if callback is not None:
                self.runtime_actors.setdefault(id(getattr(callback, "__func__", callback)), callback)
        for handlers in run.printer.event_handlers.values():
            for callback in handlers:
                self.runtime_actors.setdefault(id(getattr(callback, "__func__", callback)), callback)


class _ReplayDone(BaseException):
    """Ends a replay from wherever its case ends, through the timer greenlets, which pass only exceptions on."""


class _Recorder:
    """The first run's explorer: keeps the coarse state at each boundary."""

    def __init__(self, run):
        self.states = {}
        self.run = run

    def at_point(self, run, point):
        if point.boundary or point.quiet:
            self.states[point.id] = event_sources.coarse_state(run)


def replay_id(printer_id, flow, start, point, event_key) -> str:
    return "%s/%s/%s/%s/%s" % (printer_id, flow, start, point, event_key)


class Replayer(Explorer):
    """Runs one case in this process: the flow, and the one event at the one point the replay id names."""

    def __init__(self, replay):
        # Every event a point offers, as the deep run tries them, so an id from either depth replays.
        super().__init__(deep=True, jobs=1)
        self.printer_id, self.flow_name, self.start_name, self.point, self.event_key = replay.split("/", 4)

    def replay(self):
        try:
            with event_sources.simulated_wall_clock():
                return self._replay()
        finally:
            close_printers()

    def _replay(self):
        flow, start = flows.FLOWS[self.flow_name], flows.START_STATES[self.start_name]
        record = Run(self.printer_id, flow, start, None)
        record.explorer = _Recorder(record)
        record.drive()
        if self.point == "-":
            found = record.checker.found
            return Result(replay_id(self.printer_id, flow.name, start.name, "-", "none"), self.printer_id, flow.name,
                          start.name, "-", "none (the flow as it runs)", "", "fail" if found else "pass",
                          violations=[describe_violation(v, record) for v in found], gaps=list(hardware.GAPS))
        self.baseline_states = record.explorer.states
        run = Run(self.printer_id, flow, start, self)
        try:
            run.drive()
        except _ReplayDone:
            return self.replay_result
        return Result(replay_id(self.printer_id, flow.name, start.name, self.point, self.event_key),
                      self.printer_id, flow.name, start.name, self.point, self.event_key, "", "missing",
                      detail="the flow never reached that point with that event")

    def at_point(self, run, point):
        if point.label != self.point or run.injected is not None:
            return
        for event in event_sources.events_at(self, run, point):
            if event.key == self.event_key:
                run.injected = event
                run.baseline_states = self.baseline_states
                run.point_label = point.label
                event.apply(run, point)
                return


def clock():
    return time.monotonic()
