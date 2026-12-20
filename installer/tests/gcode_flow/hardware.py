"""Stand-ins for the printer's hardware, for running macros with Klipper's own G-code, macro, and motion modules.

Each stand-in keeps the commands, status, and errors of the Klipper object it replaces (klipper/klippy, the code
Valve Oil's Klipper and QIDI's share for these), with time and temperature simulated:

- The reactor's clock moves only when something waits: a dwell or M400 for queued moves, a heater wait, the toolhead
  when its queue runs too far ahead of the clock, or a test moving it. As Klipper's toolhead does (_check_pause), a
  move or dwell that leaves the queued print time more than BUFFER_TIME_HIGH ahead of the clock waits until it isn't,
  so a print's moves move the clock and the timers that come due meanwhile run between them. Each timer callback runs in its own greenlet, as on the printer. When one waits, every other timer that
  comes due during the wait runs, and the one waiting carries on when its wait ends, in the order Klipper's reactor
  runs them (the klipper spec's "Valve Oil's Klipper keeps Klipper's timer order"):
  - A pass runs the timers due at its time in registration order, each at most once, judged by its waketime when the
    pass reaches it. A timer registered during a pass waits for the next one.
  - A running timer's waketime is NEVER until its callback returns, and update_timer() leaves it alone meanwhile.
  - A callback's first wait ends the pass. Its resume timer is registered last, so every other due timer runs before
    it carries on; a later wait keeps that timer and the pass goes on.
  - A timer that needs the G-code lock while another holds it waits for it, as Klipper's mutex does, and carries on
    from there, not from its start.
  The test's own code is the console: a command it sends that waits is a paused command, and its wait ends at its
  own resume timer's turn. At the top level, outside a command, advance() then lets work that is waiting part way
  finish, such as the print loop, so a test sees what a command it sent started.
- An exception out of a timer callback is what Klipper's main loop would stop on: it is recorded in ERRORS, as
  HarnessGap is in GAPS, and Klipper shuts down. checks.FlowTestCase fails a test with one it didn't expect.
- The toolhead queues moves with their duration at the commanded speed and keeps every move, with the commands that
  were running when it was queued. Moves are checked as Klipper's kinematics and extruder check them: "Must home axis
  first", "Move out of range", "Extrude below minimum temp", and "Extrude only move too long".
- Heaters move toward their target at a fixed rate as the clock moves; waits that could never finish fail.

Injecting events. Reactor.scheduler, None by default, is called with a SchedulePoint at each point where something
could arrive on the printer:
- "wait": a timer callback or the console is about to wait, until `waketime` (NEVER for the G-code lock or a
  completion). `timer` is the Timer whose callback waits, or None for the console. The call is made in the waiting
  greenlet, before it waits; a scheduler that wants an event to arrive during the wait registers a timer or callback
  (register_callback) rather than sending G-code there, since the waiting code may hold the G-code lock.
- "command": a top-level console command has ended (FlowPrinter.run and command), with no command running on the
  console and the timers that were due at its end run. A scheduler may send G-code here.
- "line": the print loop has sent one line of the print file and released the G-code lock (sdcard.py), inside the
  print loop's greenlet. A scheduler may send G-code here.
The scheduler isn't called again while it runs, so G-code it sends doesn't reach it.
"""
from __future__ import annotations

import math
import threading
import types
from dataclasses import dataclass, field

import greenlet

NEVER = 9999999999999999.
# How fast the stand-in heaters heat and cool, in degrees per second, and the room they cool to.
HEAT_RATE = {"extruder": 4., "heater_bed": 1., "chamber": .2, "box": .1}
COOL_RATE = {"extruder": 1.5, "heater_bed": .2, "chamber": .05, "box": .02}
AMBIENT = 25.
# The longest a heater wait may take before the harness reports it would never finish, in seconds.
LONGEST_WAIT = 3600.
# The longest the console waits for the G-code lock or a completion, or for work it started to finish, in seconds of
# the clock, before the harness reports it would never finish.
LONGEST_SETTLE = 48 * 3600.
# Passes at one clock time before the harness reports timers that make each other due for ever.
MOST_PASSES = 100000
# Klipper's toolhead (toolhead.py): how far its queued moves may run ahead of the clock, in seconds, before a move
# waits for them. The stand-in's print time is Klipper's flushed print time; its lookahead isn't modelled.
BUFFER_TIME_HIGH = 2.5
# How far Klipper's main loop has moved on when a callback asks again to run at a time already passed.
WAKE_LATENCY = 1e-9


# Every HarnessGap raised since the last FlowPrinter was built, so a test fails on one even when the code under test
# caught it (Valve Oil's recovery code catches Exception).
GAPS: list[str] = []
# Every exception out of a timer callback since checks.FlowTestCase started the test, as "<callback>: <exception>",
# with the exception; on the printer each stops Klipper's main loop and Klipper shuts down.
ERRORS: list[tuple[str, BaseException]] = []


# How many event handlers are running, here and in the printer (FlowPrinter.send_event, Buttons.press).
HANDLERS = [0]


def in_background() -> bool:
    """Whether a timer callback or an event handler is running, rather than only a command."""
    return isinstance(greenlet.getcurrent(), _TimerGreenlet) or HANDLERS[0] > 0


def handling(callback, *args):
    """Run an event handler, noting that one runs."""
    HANDLERS[0] += 1
    try:
        return callback(*args)
    finally:
        HANDLERS[0] -= 1


class HarnessGap(AssertionError):
    """Something the harness can't stand in for: an untraced vendor branch, or a call that hangs on the printer."""

    def __init__(self, message):
        super().__init__("harness: " + message)
        GAPS.append(str(self))


class _TimerGreenlet(greenlet.greenlet):
    """A timer callback's greenlet. `timer` is the Timer whose callback it runs; `resume` is the timer that carries
    it on after its first wait, registered then."""

    def __init__(self, run, timer):
        super().__init__(run)
        self.timer = timer
        self.resume = None


class Timer:
    def __init__(self, callback, waketime):
        self.callback, self.waketime = callback, waketime
        # Klipper's timer_is_running: set from the callback's start until it returns, waits included.
        self.running = False
        # For the resume timer of a waiting greenlet, the greenlet (the console's is its main greenlet).
        self.greenlet = None
        # The clock time its callback last returned at.
        self.last_run = None

    def __repr__(self):
        name = "the console" if self.callback is None else getattr(self.callback, "__qualname__", None) \
            or repr(self.callback)
        return "<Timer %s at %s>" % (name, "NEVER" if self.waketime >= NEVER else "%.3f" % self.waketime)


@dataclass
class SchedulePoint:
    """Where Reactor.scheduler is called: kind is "wait", "command", or "line" (see the module docstring)."""

    kind: str
    eventtime: float
    waketime: float | None = None
    timer: Timer | None = None


class Mutex:
    """Klipper's reactor mutex, which the G-code dispatcher takes for run_script(). A greenlet that finds it held
    waits, and the holder hands it to the first waiter when it lets go. It isn't re-entrant: a command that calls
    run_script() while it holds the lock waits on itself forever on the printer. QIDI's FLOW_STOP did, and every later
    G-code command waited behind it until Klipper was restarted (runtime, 2026-10-31)."""

    def __init__(self, reactor, is_locked=False):
        self.reactor = reactor
        self.locked = is_locked
        self.owner = None
        self.queue: list = []
        self.next_pending = False
        reactor.mutexes.append(self)

    def __enter__(self):
        current = greenlet.getcurrent()
        if not self.locked:
            self.locked, self.owner = True, current
            return self
        if self.owner is current:
            raise HarnessGap("run_script() inside a command that holds the G-code lock; on the printer "
                             "this waits forever and every later G-code command waits behind it")
        self.queue.append(current)
        while True:
            self.reactor.pause(NEVER)
            if self.next_pending and self.queue[0] is current:
                self.next_pending = False
                self.queue.pop(0)
                self.owner = current
                return self

    def __exit__(self, *exc):
        if not self.queue:
            self.locked, self.owner = False, None
            return False
        # The lock is the first waiter's now, so the greenlet letting go of it waits its turn if it takes it again.
        self.owner = self.queue[0]
        self.next_pending = True
        self.reactor.wake(self.queue[0])
        return False

    def test(self):
        return self.locked


class Completion:
    """Klipper's ReactorCompletion: wait() returns the result once complete() has run, or waketime_result at
    waketime."""

    _UNSET = object()

    def __init__(self, reactor):
        self.reactor = reactor
        self.result = self._UNSET
        self.waiting: list = []

    def test(self):
        return self.result is not self._UNSET

    def complete(self, result):
        self.result = result
        for waiter in self.waiting:
            self.reactor.wake(waiter)

    def wait(self, waketime=NEVER, waketime_result=None):
        if self.result is self._UNSET:
            current = greenlet.getcurrent()
            self.waiting.append(current)
            self.reactor.pause(waketime)
            self.waiting.remove(current)
            if self.result is self._UNSET:
                return waketime_result
        return self.result


class Reactor:
    """Klipper's reactor with a simulated clock, its timer callbacks in greenlets (see the module docstring)."""

    NOW, NEVER = 0., NEVER

    def __init__(self):
        self.now = 1000.
        self.timers: list[Timer] = []
        self.listeners: list = []
        self.mutexes: list[Mutex] = []
        # Called with a SchedulePoint at each wait and boundary; see the module docstring.
        self.scheduler = None
        # Called with (timer, exception) when a timer callback raises, after it is recorded in ERRORS.
        self.on_error = None
        self.closed = False
        self._console = greenlet.getcurrent()
        # The console's resume timer while a command of its waits, kept until the command ends, as Klipper keeps a
        # paused greenlet's.
        self._console_timer = None
        # The pass in progress: [eventtime, the timers registered when it started, the index it has reached].
        self._pass = None
        self._dispatching = False
        self._scheduling = False
        # Greenlets that have waited and not finished, to end when the reactor is closed.
        self._waiting: set = set()

    # Klipper's reactor interface
    def monotonic(self):
        return self.now

    def mutex(self, is_locked=False):
        return Mutex(self, is_locked)

    def completion(self):
        return Completion(self)

    def register_timer(self, callback, waketime=NEVER):
        timer = Timer(callback, waketime)
        # A new list, as Klipper's: a pass goes on over the timers registered when it started.
        self.timers = self.timers + [timer]
        return timer

    def register_callback(self, callback, waketime=NOW):
        """Run `callback(eventtime)` once at `waketime` and return a completion of its result, as Klipper's reactor
        does."""
        completion = Completion(self)

        def invoke(eventtime):
            self.unregister_timer(timer)
            completion.complete(callback(eventtime))
            return self.NEVER
        timer = self.register_timer(invoke, waketime)
        timer.underlying_callback = callback
        return completion

    register_async_callback = register_callback

    def async_complete(self, completion, result):
        self.register_callback(lambda eventtime: completion.complete(result))

    def update_timer(self, timer, waketime):
        if timer.running:
            return
        timer.waketime = waketime

    def unregister_timer(self, timer):
        timer.waketime = NEVER
        timers = list(self.timers)
        timers.remove(timer)
        self.timers = timers

    @property
    def in_callback(self):
        return isinstance(greenlet.getcurrent(), _TimerGreenlet)

    def pause(self, waketime):
        """Wait until `waketime`, as Klipper's reactor.pause(): every other timer due before then runs."""
        current = greenlet.getcurrent()
        if self.closed:
            raise greenlet.GreenletExit()
        if isinstance(current, _TimerGreenlet):
            self._schedule("wait", waketime, timer=current.timer)
            # Back to the console's dispatch loop, which carries this greenlet on from its resume timer.
            return current.parent.switch(waketime)
        if self._dispatching:
            raise HarnessGap("a clock listener waited; it runs inside the reactor's loop")
        self._schedule("wait", waketime)
        if self._console_timer is None:
            self._console_timer = self.register_timer(None, waketime)
            self._console_timer.greenlet = current
        else:
            self._console_timer.waketime = waketime
        self._dispatch(self._console_timer, waketime >= NEVER)
        return self.now

    # The harness's interface
    def advance(self, until):
        """Move the clock to `until`, running the timers that come due. From a timer callback or a command, this is
        a wait. At the top level it then lets anything waiting part way finish, as the print loop does, while the
        clock goes on."""
        self.pause(max(until, self.now))
        if self.at_top_level():
            self.settle()

    def at_top_level(self):
        """Whether the test's own code is running, outside every timer callback and console command."""
        return not self.in_callback and not self._console_in_command()

    def settle(self):
        """At the top level: run the timers due now, then on until no timer callback is part way through with a time
        to carry on."""
        start, passes = self.now, 0
        while True:
            self._end_command()
            if any(t.waketime <= self.now for t in self.timers):
                passes += 1
                if passes > MOST_PASSES:
                    raise HarnessGap("timers keep making each other due at %.3f" % (self.now,))
                self.pause(self.now)
                continue
            wakes = [t.waketime for t in self.timers
                     if isinstance(t.greenlet, _TimerGreenlet) and t.waketime < NEVER]
            if not wakes:
                return
            if self.now - start > LONGEST_SETTLE:
                raise HarnessGap("timer callbacks still waiting after %d s: %s" % (
                    LONGEST_SETTLE, [t.greenlet.timer for t in self.timers if t.greenlet is not None]))
            self.pause(max(min(wakes), self.now))

    def end_command(self):
        """A top-level console command has ended: the pass its waits left runs on, then the scheduler is called."""
        if self.in_callback:
            return
        self._end_command()
        self._schedule("command", None)

    def note_line(self):
        """The print loop has sent one line of the print file."""
        self._schedule("line", None)

    def wake(self, waiter):
        """Carry `waiter`, a greenlet waiting on a lock or a completion, on now."""
        if waiter is self._console:
            if self._console_timer is not None:
                self._console_timer.waketime = self.NOW
        elif waiter.resume is not None:
            self.update_timer(waiter.resume, self.NOW)

    def close(self):
        """End every timer callback still waiting, so none runs again when the printer is collected."""
        self.closed = True
        for waiting in list(self._waiting):
            try:
                waiting.throw(greenlet.GreenletExit())
            except BaseException:
                pass
        self._waiting.clear()

    # Inside
    def _console_in_command(self):
        return any(m.owner is self._console for m in self.mutexes)

    def _end_command(self):
        if self._console_timer is not None:
            self.unregister_timer(self._console_timer)
            self._console_timer = None
            self._dispatch(None, False)

    def _schedule(self, kind, waketime, timer=None):
        if self.scheduler is None or self._scheduling:
            return
        self._scheduling = True
        try:
            self.scheduler(SchedulePoint(kind, self.now, waketime, timer))
        finally:
            self._scheduling = False

    def _move_clock(self, step_to):
        if step_to > self.now:
            self._dispatching = True
            try:
                for listener in self.listeners:
                    listener(self.now, step_to)
            finally:
                self._dispatching = False
            self.now = step_to

    def _dispatch(self, until, forever):
        """The console's main loop: run passes until the pass reaches `until`, the console's resume timer, or with
        None, until the pass in progress ends."""
        start, passes = self.now, 0
        while True:
            if self._pass is None:
                if until is None:
                    return
                due = [t for t in self.timers if t.waketime <= self.now]
                if not due:
                    following = min(t.waketime for t in self.timers)
                    if following >= NEVER:
                        raise HarnessGap("the console waits on the G-code lock or a completion that nothing left "
                                         "can release")
                    if forever and following - start > LONGEST_SETTLE:
                        raise HarnessGap("the console waited %d s on the G-code lock or a completion"
                                         % (LONGEST_SETTLE,))
                    self._move_clock(following)
                    passes = 0
                    continue
                passes += 1
                if passes > MOST_PASSES:
                    raise HarnessGap("timers keep making each other due at %.3f: %s" % (self.now, due[:5]))
                self._pass = [self.now, self.timers, 0]
            current = self._pass
            eventtime, timers = current[0], current[1]
            ended = False
            while current[2] < len(timers):
                timer = timers[current[2]]
                current[2] += 1
                if timer.waketime > eventtime:
                    continue
                if timer is until:
                    timer.waketime = NEVER
                    return
                if timer.greenlet is self._console:
                    continue
                if self._run(timer, eventtime):
                    ended = True
                    break
            if self._pass is current:
                self._pass = None
            if ended and until is None:
                return

    def _run(self, timer, eventtime):
        """Run one due timer; True when its callback waited for the first time, which ends the pass."""
        timer.waketime = NEVER
        timer.running = True
        if timer.greenlet is not None:
            # A waiting callback's resume timer: carry it on.
            waiting = timer.greenlet
            origin = waiting.timer
        else:
            waiting = _TimerGreenlet(timer.callback, timer)
            origin = timer
        try:
            result = waiting.switch(eventtime)
        except Exception as error:
            # On the printer the exception stops Klipper's main loop and Klipper shuts down.
            self._waiting.discard(waiting)
            timer.running = origin.running = False
            if waiting.resume is not None and waiting.resume in self.timers:
                self.unregister_timer(waiting.resume)
            name = getattr(origin.callback, "__qualname__", repr(origin.callback))
            ERRORS.append(("%s: %s: %s" % (name, type(error).__name__, error), error))
            if self.on_error is not None:
                self.on_error(origin, error)
            return True
        timer.running = False
        if waiting.dead:
            # The callback returned: its timer wakes when it says, and a resume timer goes.
            self._waiting.discard(waiting)
            origin.running = False
            if origin.last_run == eventtime and 0. < result <= eventtime:
                # A second time at one clock time, the callback asks to run again by then, as one that computes
                # its next time from the clock can when float rounding leaves it a hair early. Klipper's main loop
                # would have moved on by its next pass, so the callback doesn't see the same clock for ever.
                result = eventtime + WAKE_LATENCY
            origin.last_run = eventtime
            origin.waketime = result
            if waiting.resume is not None:
                self.unregister_timer(waiting.resume)
            return False
        if waiting.resume is None:
            # A first wait: the origin stays running, and a resume timer, last of all, carries it on.
            waiting.resume = self.register_timer(waiting.switch, result)
            waiting.resume.greenlet = waiting
            timer.running = True
            self._waiting.add(waiting)
            return True
        waiting.resume.waketime = result
        return False


class Buttons:
    """Klipper's buttons: keeps each registered button's handler for the harness to press. register_buttons keeps
    each MCU's callbacks as Klipper's MCU_buttons does, as (mask, shift, callback), so a module that swaps a callback
    there is the one pressed."""

    def __init__(self, config):
        self.handlers = {}
        self.mcu_buttons = {}

    def register_debounce_button(self, pin, callback, config):
        self.handlers[config.get_name()] = callback

    def register_buttons(self, pins, callback):
        mcu_name, _, pin = pins[0].partition(":")
        mcu = self.mcu_buttons.setdefault(mcu_name, types.SimpleNamespace(callbacks=[], pins=[]))
        mcu.callbacks.append((1 << len(mcu.pins), len(mcu.pins), callback))
        mcu.pins.append(pins[0])

    def press(self, pin, state, eventtime):
        """The button on PIN changes to STATE: its callback runs as a reactor callback runs it."""
        mcu = self.mcu_buttons[pin.partition(":")[0]]
        handling(mcu.callbacks[mcu.pins.index(pin)][2], eventtime, state)


class Trapq:
    """A C motion queue: the moves appended, with when each starts and ends and how far it goes."""

    def __init__(self, name):
        self.name = name
        self.moves: list = []

    def travel(self, until):
        """mm moved by UNTIL, partway through a move that's running."""
        return sum(move.travel(until) for move in self.moves)


class TrapqMove:
    """One trapezoidal move: accelerating from start_v to cruise_v, cruising, and decelerating back, along AXIS (+1
    or -1)."""

    def __init__(self, start, accel_t, cruise_t, decel_t, axis, start_v, cruise_v, accel):
        self.start, self.end = start, start + accel_t + cruise_t + decel_t
        self.accel_t, self.cruise_t, self.decel_t = accel_t, cruise_t, decel_t
        self.axis, self.start_v, self.peak, self.accel = axis, start_v, cruise_v, accel
        self.distance = self.travel(self.end)

    def travel(self, until):
        t = min(max(until - self.start, 0.), self.end - self.start)
        accel_t = min(t, self.accel_t)
        mm = self.start_v * accel_t + .5 * self.accel * accel_t ** 2
        cruise_t = min(max(t - self.accel_t, 0.), self.cruise_t)
        mm += self.peak * cruise_t
        decel_t = max(t - self.accel_t - self.cruise_t, 0.)
        mm += self.peak * decel_t - .5 * self.accel * decel_t ** 2
        return self.axis * mm


class StepGeneration:
    """Klipper's C helper (chelper's ffi) and v0.14's motion_queuing for motion queues a Valve Oil module appends
    to: each queue keeps its moves. Steps are taken as generated up to the reactor's clock."""

    def __init__(self, reactor):
        self.reactor = reactor
        self.count = 0
        self.trapq_append_calls = 0

    # chelper's ffi
    def gc(self, obj, free):
        return obj

    def free(self, obj):
        pass

    trapq_free = free

    def trapq_alloc(self):
        self.count += 1
        return Trapq("vo-%d" % self.count)

    def cartesian_stepper_alloc(self, axis):
        self.count += 1
        return "vo-sk-%d" % self.count

    def trapq_append(self, trapq, start, accel_t, cruise_t, decel_t, pos_x, pos_y, pos_z, axis_x, axis_y, axis_z,
                     start_v, cruise_v, accel):
        trapq.moves.append(TrapqMove(start, accel_t, cruise_t, decel_t, axis_x, start_v, cruise_v, accel))

    def trapq_finalize_moves(self, trapq, free_time, clear_history_time):
        pass

    # motion_queuing
    def allocate_trapq(self):
        return self.trapq_alloc()

    def calc_step_gen_restart(self, est_print_time):
        return est_print_time

    def note_mcu_movequeue_activity(self, mq_time, is_step_gen=True):
        pass

    def wipe_trapq(self, trapq):
        pass


class WebRequest:
    """A request to one of Klipper's endpoints, with the parameters Moonraker sends."""

    def __init__(self, params):
        self.params = dict(params)

    def get(self, item, default=None):
        return self.params.get(item, default)

    def get_str(self, item, default=None):
        value = self.params.get(item, default)
        if not isinstance(value, str):
            raise ValueError("%s isn't text" % (item,))
        return value


class Webhooks:
    def __init__(self, printer):
        self.printer = printer
        self._endpoints = {}
        # Each call_remote_method sent to Moonraker: (method, its parameters).
        self.remote_calls = []
        # Klipper's GCodeHelper: Moonraker sends the operator's G-code here, from Valve Oil UI, the VO screen, QIDI's
        # touchscreen, and Fluidd's console.
        self.register_endpoint("gcode/script",
                               lambda web_request: printer.gcode.run_script(web_request.get_str("script")))

    def register_endpoint(self, path, callback, *args, **kwargs):
        self._endpoints[path] = callback

    def call(self, path, **params):
        """An endpoint called as Klipper calls it for a request from Moonraker, raising its error."""
        return self._endpoints[path](WebRequest(params))

    # The methods QIDI's Moonraker registers with Klipper, which macros call with action_call_remote_method: its
    # timelapse component, which config/moonraker.conf's [timelapse] loads (QIDI's open-source Q2 Moonraker,
    # github.com/QIDITECH/QIDI_Q2 3f6bcc8, moonraker/components/timelapse.py, register_remote_method).
    REMOTE_METHODS = ("timelapse_newframe", "timelapse_saveFrames", "timelapse_render")

    def call_remote_method(self, method, **kwargs):
        """Klipper's webhooks.call_remote_method with Moonraker connected: sends the call on to Moonraker, which runs
        it on its own, and raises Klipper's error for a method Moonraker didn't register."""
        if method not in self.REMOTE_METHODS:
            raise self.printer.command_error("Remote method '%s' not registered" % (method,))
        self.remote_calls.append((method, kwargs))

    def get_status(self, eventtime):
        message, state = self.printer.get_state_message()
        return {"state": state, "state_message": message}


class Heater:
    """One heater: Klipper's Heater interface, with a temperature that follows the target as the clock moves."""

    def __init__(self, printer, name, kind, config):
        self.printer, self.name, self.kind = printer, name, kind
        self.min_temp = config.getfloat("min_temp", 0.)
        self.max_temp = config.getfloat("max_temp", 300.)
        self.target_max_temp = config.getfloat("target_max_temp", 999.)
        self.min_extrude_temp = config.getfloat("min_extrude_temp", 170.) if kind == "extruder" else 0.
        self.target_temp = 0.
        # Every target set, in order, however it was set.
        self.targets: list[float] = []
        self.smoothed_temp = AMBIENT
        self.can_extrude = self.min_extrude_temp <= 0.
        self.lock = threading.Lock()
        self.last_pwm_value = 0.
        self._update_can_extrude()

    def set_temp(self, degrees):
        if degrees and (degrees < self.min_temp or degrees > self.max_temp):
            raise self.printer.command_error("Requested temperature (%.1f) out of range (%.1f:%.1f)"
                                             % (degrees, self.min_temp, self.max_temp))
        with self.lock:
            self.target_temp = degrees
        self.targets.append(degrees)

    def get_temp(self, eventtime):
        return self.smoothed_temp, self.target_temp

    def get_status(self, eventtime):
        return {"temperature": round(self.smoothed_temp, 2), "target": self.target_temp,
                "power": self.last_pwm_value}

    def update(self, start, end):
        dt = end - start
        goal = self.target_temp if self.target_temp > 0 else AMBIENT
        if self.smoothed_temp < goal:
            self.smoothed_temp = min(goal, self.smoothed_temp + HEAT_RATE[self.kind] * dt)
            self.last_pwm_value = 1. if self.target_temp else 0.
        else:
            self.smoothed_temp = max(goal, self.smoothed_temp - COOL_RATE[self.kind] * dt)
            self.last_pwm_value = .3 if self.target_temp else 0.
        self._update_can_extrude()

    def _update_can_extrude(self):
        with self.lock:
            self.can_extrude = self.min_extrude_temp <= 0. or self.smoothed_temp >= self.min_extrude_temp

    def set_smoothed_temp(self, value):
        self.smoothed_temp = value
        self._update_can_extrude()


class Heaters:
    """Klipper's heaters object: M105, TEMPERATURE_WAIT, SET_HEATER_TEMPERATURE, TURN_OFF_HEATERS."""

    def __init__(self, printer):
        self.printer = printer
        self.heaters: dict[str, Heater] = {}
        self.sensors: dict[str, object] = {}
        self.available_heaters: list[str] = []
        self.available_sensors: list[str] = []
        self.available_monitors: list[str] = []
        gcode = printer.lookup_object("gcode")
        gcode.register_command("TURN_OFF_HEATERS", self.cmd_TURN_OFF_HEATERS)
        gcode.register_command("M105", self.cmd_M105, when_not_ready=True)
        gcode.register_command("ABORT_TEMPERATURE_WAITS", lambda gcmd: None)
        printer.get_reactor().listeners.append(self._update)

    def add_heater(self, config, name, kind):
        heater = Heater(self.printer, name, kind, config)
        self.heaters[name] = heater
        self.available_heaters.append(config.get_name())
        self.add_sensor(config.get_name(), heater)
        gcode = self.printer.lookup_object("gcode")
        short = config.get_name().split()[-1]
        gcode.register_mux_command("SET_HEATER_TEMPERATURE", "HEATER", short, self._set_heater_command(heater))
        return heater

    def add_sensor(self, full_name, sensor):
        self.sensors[full_name] = sensor
        if full_name not in self.available_sensors:
            self.available_sensors.append(full_name)
        gcode = self.printer.lookup_object("gcode")
        gcode.register_mux_command("TEMPERATURE_WAIT", "SENSOR", full_name, self.cmd_TEMPERATURE_WAIT)

    def lookup_heater(self, name):
        if name not in self.heaters:
            raise self.printer.config_error("Unknown heater '%s'" % (name,))
        return self.heaters[name]

    def get_status(self, eventtime):
        return {"available_heaters": self.available_heaters, "available_sensors": self.available_sensors,
                "available_monitors": self.available_monitors}

    def turn_off_all_heaters(self, print_time=0.):
        for heater in self.heaters.values():
            heater.set_temp(0.)

    def cmd_TURN_OFF_HEATERS(self, gcmd):
        self.turn_off_all_heaters()

    def cmd_M105(self, gcmd):
        gcmd.ack("ok")

    def set_temperature(self, heater, temp):
        heater.set_temp(temp)

    def _set_heater_command(self, heater):
        def cmd(gcmd):
            self.set_temperature(heater, gcmd.get_float("TARGET", 0.))
        return cmd

    def cmd_TEMPERATURE_WAIT(self, gcmd):
        name = gcmd.get("SENSOR")
        low = gcmd.get_float("MINIMUM", float("-inf"))
        high = gcmd.get_float("MAXIMUM", float("inf"), above=low)
        if low == float("-inf") and high == float("inf"):
            raise gcmd.error("Error on 'TEMPERATURE_WAIT': missing MINIMUM or MAXIMUM.")
        sensor = self.sensors[name]
        reactor = self.printer.get_reactor()
        start = reactor.monotonic()
        while not low <= sensor.get_temp(None)[0] <= high:
            if reactor.monotonic() - start > LONGEST_WAIT:
                raise self.printer.command_error(
                    "harness: waiting for %s to reach %s..%s would never finish" % (name, low, high))
            reactor.pause(reactor.monotonic() + 1.)

    def _update(self, start, end):
        for heater in self.heaters.values():
            heater.update(start, end)


class Extruder:
    """Klipper's extruder: M104, M109, the extruder check on every move, and its status."""

    def __init__(self, config, heaters: Heaters):
        self.printer = config.get_printer()
        self.name = config.get_name()
        self.heater = heaters.add_heater(config, "extruder", "extruder")
        self.max_e_dist = config.getfloat("max_extrude_only_distance", 50.)
        self.pressure_advance = config.getfloat("pressure_advance", 0.)
        self.pressure_advance_smooth_time = config.getfloat("pressure_advance_smooth_time", .04)
        self.last_position = 0.
        gcode = self.printer.lookup_object("gcode")
        gcode.register_command("M104", self.cmd_M104)
        gcode.register_command("M109", _waits_unreached)
        gcode.register_mux_command("ACTIVATE_EXTRUDER", "EXTRUDER", self.name, lambda gcmd: None)
        gcode.register_command("SET_PRESSURE_ADVANCE", self.cmd_SET_PRESSURE_ADVANCE)
        gcode.register_mux_command("SET_EXTRUDER_ROTATION_DISTANCE", "EXTRUDER", self.name, lambda gcmd: None)
        gcode.register_mux_command("SYNC_EXTRUDER_MOTION", "EXTRUDER", self.name, lambda gcmd: None)

    def get_name(self):
        return self.name

    def get_heater(self):
        return self.heater

    def get_axis_gcode_id(self):
        return "E"

    def get_status(self, eventtime):
        status = self.heater.get_status(eventtime)
        status.update({"can_extrude": self.heater.can_extrude, "pressure_advance": self.pressure_advance,
                       "smooth_time": self.pressure_advance_smooth_time, "motion_queue": None})
        return status

    def find_past_position(self, print_time):
        """How far the extruder had pushed filament by PRINT_TIME, in mm since Klipper started; G92 doesn't change
        it."""
        position = 0.
        for move in self.printer.lookup_object("toolhead").moves:
            start = move.print_time - move.duration
            if move.print_time <= print_time:
                position += move.extrude
            elif start < print_time:
                position += move.extrude * (print_time - start) / move.duration
        return position

    def check_move(self, move, ea_index):
        if not self.heater.can_extrude:
            raise self.printer.command_error(
                "Extrude below minimum temp\nSee the 'min_extrude_temp' config option for details")
        axis_d = move.axes_d[ea_index]
        if not move.axes_d[0] and not move.axes_d[1] and abs(axis_d) > self.max_e_dist:
            raise self.printer.command_error(
                "Extrude only move too long (%.3fmm vs %.3fmm)\n"
                "See the 'max_extrude_only_distance' config option for details" % (axis_d, self.max_e_dist))

    def cmd_M104(self, gcmd):
        self.printer.lookup_object("heaters").set_temperature(self.heater, gcmd.get_float("S", 0.))

    def cmd_SET_PRESSURE_ADVANCE(self, gcmd):
        self.pressure_advance = gcmd.get_float("ADVANCE", self.pressure_advance, minval=0.)
        self.pressure_advance_smooth_time = gcmd.get_float("SMOOTH_TIME", self.pressure_advance_smooth_time)


@dataclass
class Move:
    """A move the toolhead queued: where it went, how fast, when, and the commands running when it was queued."""

    start: tuple
    end: tuple
    speed: float
    print_time: float
    duration: float
    stack: tuple
    axes_d: list = field(default_factory=list)

    @property
    def extrude(self) -> float:
        return self.end[3] - self.start[3]

    @property
    def xy_moved(self) -> bool:
        return bool(self.axes_d[0] or self.axes_d[1])


class _MoveCheck:
    """What Klipper's checks read from a move."""

    def __init__(self, toolhead, start, end):
        self.toolhead = toolhead
        self.start_pos, self.end_pos = tuple(start), tuple(end)
        self.axes_d = [e - s for s, e in zip(start, end)]
        self.move_d = math.sqrt(sum(d * d for d in self.axes_d[:3]))

    def move_error(self, msg="Move out of range"):
        ep = self.end_pos
        return self.toolhead.printer.command_error("%s: %.3f %.3f %.3f [%.3f]" % (msg, ep[0], ep[1], ep[2], ep[3]))


class KinematicStepper:
    """One of the kinematics' motors, as the modules that read them see it: its name, its step distance from the
    config, the position a toolhead coordinate puts it at, and the steps the toolhead's moves have taken it, which
    setting the toolhead's position, as a home does, doesn't change."""

    def __init__(self, config, coord):
        self.name = config.get_name()
        self.rotation_distance = config.getfloat("rotation_distance")
        steps = config.getint("full_steps_per_rotation", 200) * config.getint("microsteps")
        self.step_dist = self.rotation_distance / steps
        self.coord = coord
        self.position = 0.

    def get_name(self, short=False):
        return self.name

    def get_step_dist(self):
        return self.step_dist

    def get_rotation_distance(self):
        return self.rotation_distance, self.rotation_distance / self.step_dist

    def get_mcu_position(self, cmd_pos=None):
        return round(self.position / self.step_dist)

    def calc_position_from_coord(self, coord):
        return self.coord(coord)

    def get_commanded_position(self):
        """Where the toolhead's position puts the motor, as GET_POSITION reads it."""
        return self.coord(self.toolhead.get_position())


class Kinematics:
    def __init__(self, toolhead, config):
        self.toolhead = toolhead
        self.ranges = []
        for axis in "xyz":
            section = config.getsection("stepper_" + axis)
            self.ranges.append((section.getfloat("position_min", 0.), section.getfloat("position_max")))
        self.endstops = []
        for axis in "xyz":
            section = config.getsection("stepper_" + axis)
            if section.get("endstop_pin", "").startswith("probe:"):
                # Homing on the probe puts the axis at the probe's z_offset, as Klipper's probe endstop does.
                self.endstops.append(config.getsection("probe_air").getfloat("z_offset"))
            else:
                self.endstops.append(section.getfloat("position_endstop", None))

        # The motors, as corexy's on every printer here: stepper_x and stepper_y each move X and Y.
        self.steppers = [KinematicStepper(config.getsection(name), coord)
                         for name, coord in (("stepper_x", lambda c: c[0] + c[1]), ("stepper_y", lambda c: c[0] - c[1]),
                                             ("stepper_z", lambda c: c[2]), ("stepper_z1", lambda c: c[2]))
                         if config.has_section(name)]
        for stepper in self.steppers:
            stepper.toolhead = toolhead

    def get_steppers(self):
        return list(self.steppers)

    def calc_position(self, stepper_positions):
        """The toolhead coordinate the motors' positions put it at, as corexy's calc_position."""
        a, b = stepper_positions.get("stepper_x", 0.), stepper_positions.get("stepper_y", 0.)
        return [.5 * (a + b), .5 * (a - b), stepper_positions.get("stepper_z", 0.)]

    def note_move(self, start, end):
        for stepper in self.steppers:
            stepper.position += stepper.calc_position_from_coord(end) - stepper.calc_position_from_coord(start)

    def get_status(self, eventtime):
        gcode = self.toolhead.printer.lookup_object("gcode")
        return {"homed_axes": "".join(a for a in "xyz" if a in self.toolhead.homed),
                "axis_minimum": gcode.Coord(*[r[0] for r in self.ranges], 0.),
                "axis_maximum": gcode.Coord(*[r[1] for r in self.ranges], 0.)}

    def clear_homing_state(self, clear_axes):
        """Valve Oil's Klipper (v0.14)."""
        for axis in clear_axes:
            self.toolhead.homed.discard(axis.lower())

    def note_z_not_homed(self):
        """QIDI's Klipper."""
        self.toolhead.homed.discard("z")

    def check_move(self, move):
        for i, axis in enumerate("xyz"):
            if not move.axes_d[i]:
                continue
            if axis not in self.toolhead.homed:
                raise move.move_error("Must home axis first")
            low, high = self.ranges[i]
            if move.end_pos[i] < low or move.end_pos[i] > high:
                raise move.move_error()


class Toolhead:
    """Klipper's toolhead: queued moves with their timing, G4, M400, SET_VELOCITY_LIMIT, M204, and QIDI's extruder
    enable switch."""

    def __init__(self, config, printer):
        self.printer = printer
        self.reactor = printer.get_reactor()
        printer_config = config.getsection("printer")
        self.max_velocity = printer_config.getfloat("max_velocity")
        self.max_accel = self.max_accel_cap = printer_config.getfloat("max_accel")
        self.square_corner_velocity = printer_config.getfloat("square_corner_velocity", 5.)
        self.min_cruise_ratio = printer_config.getfloat("minimum_cruise_ratio", .5)
        self.max_z_velocity = printer_config.getfloat("max_z_velocity", self.max_velocity)
        self.kin = Kinematics(self, config)
        self.commanded_pos = [0., 0., 0., 0.]
        self.homed: set[str] = set()
        self.print_time = self.reactor.monotonic()
        # What a Valve Oil slot move is placed after; steps are taken as generated up to the clock.
        self.last_flush_time = self.min_restart_time = 0.
        self.kin_flush_delay = 0.001
        self.moves: list[Move] = []
        self.extruder = None
        self.stack_source = lambda: ()
        gcode = printer.lookup_object("gcode")
        self.Coord = gcode.Coord
        gcode.register_command("G4", self.cmd_G4)
        gcode.register_command("M400", self.cmd_M400)
        gcode.register_command("SET_VELOCITY_LIMIT", self.cmd_SET_VELOCITY_LIMIT)
        gcode.register_command("M204", self.cmd_M204)
        gcode.register_command("SET_EXTRUDER_ENABLE", lambda gcmd: None)
        gcode.register_command("SET_EXTRUDER_E_ACCUMULATOR", lambda gcmd: None)

    # Position and moves
    def get_position(self):
        return list(self.commanded_pos)

    def set_position(self, newpos, homing_axes=()):
        self.commanded_pos[:] = list(newpos)[:4] + self.commanded_pos[len(newpos):4]
        for axis in homing_axes:
            self.homed.add("xyz"[axis] if isinstance(axis, int) else axis.lower())
        self.printer.send_event("toolhead:set_position")

    def _sync_print_time(self):
        """Klipper's _calc_print_time when moves start again with the queue drained: the print time catches up with
        the clock, and idle_timeout goes to Printing."""
        now = self.reactor.monotonic()
        if self.print_time <= now:
            self.print_time = now
            self.printer.send_event("toolhead:sync_print_time", now, now, self.print_time)

    def check_busy(self, eventtime):
        """(print time, estimated print time, lookahead empty), as idle_timeout reads them; moves are never held."""
        return self.print_time, eventtime, True

    def move(self, newpos, speed):
        start = list(self.commanded_pos)
        end = list(newpos)[:4]
        check = _MoveCheck(self, start, end)
        if not any(check.axes_d):
            return
        if any(check.axes_d[:3]):
            self.kin.check_move(check)
        if check.axes_d[3]:
            if self.extruder is None:
                raise check.move_error("Extrude when no extruder present")
            self.extruder.check_move(check, 3)
        distance = check.move_d if check.move_d else abs(check.axes_d[3])
        speed = min(speed, self.max_velocity) if speed > 0 else self.max_velocity
        if check.axes_d[2] and not check.axes_d[0] and not check.axes_d[1]:
            speed = min(speed, self.max_z_velocity)
        duration = distance / speed if speed else 0.
        self._sync_print_time()
        self.print_time = max(self.print_time, self.reactor.monotonic()) + duration
        self.kin.note_move(start, end)
        self.moves.append(Move(tuple(start), tuple(end), speed, self.print_time, duration, self.stack_source(),
                               check.axes_d))
        self.commanded_pos[:] = end
        self._check_pause()

    def manual_move(self, coord, speed):
        pos = self.get_position()
        for i, value in enumerate(coord):
            if value is not None:
                pos[i] = value
        self.move(pos, speed)
        self.printer.send_event("toolhead:manual_move")

    def dwell(self, delay):
        self._sync_print_time()
        self.print_time = max(self.print_time, self.reactor.monotonic()) + max(0., delay)
        self._check_pause()

    def _check_pause(self):
        """Klipper's _check_pause: while the queue runs more than BUFFER_TIME_HIGH ahead of the clock, wait for it, a
        second at most at a time. Klipper stops pausing once it has shut down."""
        while not self.printer.is_shutdown():
            pause_time = self.print_time - self.reactor.monotonic() - BUFFER_TIME_HIGH
            if pause_time <= 0.:
                return
            self.reactor.pause(self.reactor.monotonic() + max(.005, min(1., pause_time)))

    def wait_moves(self):
        self.reactor.advance(self.print_time)

    def get_last_move_time(self):
        self._sync_print_time()
        return self.print_time

    def flush_step_generation(self):
        pass

    def register_lookahead_callback(self, callback):
        callback(self.get_last_move_time())

    def note_mcu_movequeue_activity(self, mq_time, set_step_gen_time=False):
        pass

    # Parts of the toolhead others reach for
    def get_kinematics(self):
        return self.kin

    def get_extruder(self):
        return self.extruder

    def set_extruder(self, extruder, extrude_pos):
        self.extruder = extruder
        self.commanded_pos[3] = extrude_pos

    def set_max_velocities(self, max_velocity, max_accel, square_corner_velocity, min_cruise_ratio):
        if max_velocity is not None:
            self.max_velocity = max_velocity
        if max_accel is not None:
            self.max_accel = min(max_accel, self.max_accel_cap)
        if square_corner_velocity is not None:
            self.square_corner_velocity = square_corner_velocity
        if min_cruise_ratio is not None:
            self.min_cruise_ratio = min_cruise_ratio
        return self.max_velocity, self.max_accel, self.square_corner_velocity, self.min_cruise_ratio

    def get_status(self, eventtime):
        status = dict(self.kin.get_status(eventtime))
        status.update({"print_time": self.print_time, "stalls": 0,
                       "estimated_print_time": self.reactor.monotonic(),
                       "extruder": self.extruder.get_name() if self.extruder else "",
                       "position": self.Coord(*self.commanded_pos), "max_velocity": self.max_velocity,
                       "max_accel": self.max_accel, "minimum_cruise_ratio": self.min_cruise_ratio,
                       "square_corner_velocity": self.square_corner_velocity, "extra_axes": {}})
        return status

    # Commands
    def cmd_G4(self, gcmd):
        self.dwell(gcmd.get_float("P", 0., minval=0.) / 1000.)

    def cmd_M400(self, gcmd):
        self.wait_moves()

    def cmd_SET_VELOCITY_LIMIT(self, gcmd):
        max_velocity = gcmd.get_float("VELOCITY", None, above=0.)
        max_accel = gcmd.get_float("ACCEL", None, above=0.)
        square_corner_velocity = gcmd.get_float("SQUARE_CORNER_VELOCITY", None, minval=0.)
        min_cruise_ratio = gcmd.get_float("MINIMUM_CRUISE_RATIO", None, minval=0., below=1.)
        self.set_max_velocities(max_velocity, max_accel, square_corner_velocity, min_cruise_ratio)

    def cmd_M204(self, gcmd):
        accel = gcmd.get_float("S", None, above=0.)
        if accel is None:
            p = gcmd.get_float("P", None, above=0.)
            t = gcmd.get_float("T", None, above=0.)
            if p is None or t is None:
                gcmd.respond_info('Invalid M204 command "%s"' % (gcmd.get_commandline(),))
                return
            accel = min(p, t)
        self.set_max_velocities(None, accel, None, None)


class Homing:
    """Klipper's G28 under homing_override: homes the named axes to their endstops at once."""

    def __init__(self, printer, second_homing_command=False):
        self.printer = printer
        self.second_homing = True
        # Probe touches, and what a test runs at each one before it touches.
        self.probing_moves = 0
        self.on_probing_move = None
        gcode = printer.lookup_object("gcode")
        gcode.register_command("G28", self.cmd_G28)
        gcode.register_command("G99", lambda gcmd: None)
        if second_homing_command:
            # The Smart 5's homing.py adds SET_SECOND_HOMING, which turns its checked second home on or off.
            gcode.register_command("SET_SECOND_HOMING", self.cmd_SET_SECOND_HOMING)

    def cmd_SET_SECOND_HOMING(self, gcmd):
        self.second_homing = bool(gcmd.get_int("ENABLE", 1))

    def probing_move(self, mcu_probe, pos, speed, check_movement=True):
        """One probe touch, which every probe sample is on QIDI's Klipper and Valve Oil's; the bed is at Z 0."""
        self.probing_moves += 1
        if self.on_probing_move is not None:
            self.on_probing_move(self.probing_moves)
        return [pos[0], pos[1], 0.]

    def cmd_G28(self, gcmd):
        toolhead = self.printer.lookup_object("toolhead")
        axes = [i for i, axis in enumerate("XYZ") if gcmd.get(axis, None) is not None] or [0, 1, 2]
        pos = toolhead.get_position()
        for i in axes:
            endstop = toolhead.kin.endstops[i]
            pos[i] = endstop if endstop is not None else toolhead.kin.ranges[i][0]
        toolhead.set_position(pos, homing_axes=axes)
        # gcode_move takes the homed axes' G92 offsets back to its homing position, as after Klipper's G28.
        self.printer.send_event("homing:home_axes", types.SimpleNamespace(get_axes=lambda: axes))


class StepperEnable:
    def __init__(self, printer):
        self.printer = printer
        self.enabled = {"extruder": True}
        self.slot_lines: dict = {}
        gcode = printer.lookup_object("gcode")
        gcode.register_command("SET_STEPPER_ENABLE", self.cmd_SET_STEPPER_ENABLE)
        gcode.register_command("M84", self.cmd_M84)
        gcode.register_command("M18", self.cmd_M84)

    def cmd_M84(self, gcmd):
        # Motors off: the toolhead loses its homed axes.
        toolhead = self.printer.lookup_object("toolhead")
        toolhead.homed.clear()
        self.enabled = {name: False for name in self.enabled}

    def cmd_SET_STEPPER_ENABLE(self, gcmd):
        self.enabled[gcmd.get("STEPPER")] = bool(gcmd.get_int("ENABLE", 1))

    def get_status(self, eventtime):
        return {"steppers": dict(self.enabled)}

    def lookup_enable(self, name):
        if name in self.slot_lines:
            return self.slot_lines[name]
        raise self.printer.config_error("Unknown stepper '%s'" % (name,))

    def add_slot(self, name):
        """A QIDI Box slot motor's enable line, which Valve Oil's slot moves switch."""
        self.slot_lines[name] = _EnableLine()


class _EnableLine:
    def __init__(self):
        self.enabled = False
        self.events: list = []

    def is_motor_enabled(self):
        return self.enabled

    def motor_enable(self, print_time):
        self.enabled = True
        self.events.append(("on", print_time))

    def motor_disable(self, print_time):
        self.enabled = False
        self.events.append(("off", print_time))


class ForceMove:
    def __init__(self, printer):
        self.printer = printer
        gcode = printer.lookup_object("gcode")
        gcode.register_command("SET_KINEMATIC_POSITION", self.cmd_SET_KINEMATIC_POSITION)
        gcode.register_command("FORCE_MOVE", lambda gcmd: None)

    def cmd_SET_KINEMATIC_POSITION(self, gcmd):
        """force_move's: X, Y, and Z all count as homed afterwards unless SET_HOMED names fewer (QIDI's always
        sets all three), and CLEAR_HOMED unhomes."""
        toolhead = self.printer.lookup_object("toolhead")
        pos = toolhead.get_position()
        for i, axis in enumerate("XYZ"):
            pos[i] = gcmd.get_float(axis, pos[i])
        set_homed = [a for a in "xyz" if a in gcmd.get("SET_HOMED", "xyz").lower()]
        toolhead.set_position(pos, homing_axes=set_homed)
        for axis in gcmd.get("CLEAR_HOMED", gcmd.get("CLEAR", "")).lower():
            toolhead.homed.discard(axis)


class Fan:
    """fan_generic, heater_fan, controller_fan: a speed, and SET_FAN_SPEED for fan_generic. Klipper's fan_generic
    sets its fan (`fan`) with set_speed_from_command, which vo_part_fan calls for M106 and M107; this is both. Each
    change is noted with the trace entry running when it was made, for part_fan_at_wipes."""

    def __init__(self, config, settable):
        self.printer = config.get_printer()
        self.speed = 0.
        self.fan = self
        self.changes = []
        if settable:
            self.printer.lookup_object("gcode").register_mux_command(
                "SET_FAN_SPEED", "FAN", config.get_name().split()[-1], self.cmd_SET_FAN_SPEED)

    def cmd_SET_FAN_SPEED(self, gcmd):
        self.set_speed_from_command(gcmd.get_float("SPEED", 0.))

    def set_speed_from_command(self, value):
        self.speed = value
        trace = self.printer.trace
        self.changes.append((trace[-1] if trace else None, value))

    def get_status(self, eventtime):
        return {"speed": self.speed, "rpm": None}


class OutputPin:
    def __init__(self, config):
        self.value = config.getfloat("value", 0.)
        config.get_printer().lookup_object("gcode").register_mux_command(
            "SET_PIN", "PIN", config.get_name().split()[-1], self.cmd_SET_PIN)

    def cmd_SET_PIN(self, gcmd):
        self.value = gcmd.get_float("VALUE", 0.)

    def get_status(self, eventtime):
        return {"value": self.value}


class _HostMcu:
    """An MCU whose print time is the host's clock, as the stand-in toolhead's is."""

    def estimated_print_time(self, eventtime):
        return eventtime

    def get_mcu(self):
        return self


class PwmCyclePin(OutputPin):
    """[pwm_cycle_time beeper], which vo_beeper sets the beeper's pin up as. changes holds what vo_beeper scheduled,
    as (print time, value, cycle time)."""

    def __init__(self, config):
        super().__init__(config)
        self.mcu_pin = _HostMcu()
        self.last_cycle_time = 0.1
        self.changes = []

    def _set_pin(self, print_time, value, cycle_time):
        self.value, self.last_cycle_time = value, cycle_time
        self.changes.append((print_time, value, cycle_time))


class Led:
    """A neopixel. QIDI's module (klipper/klippy/extras/neopixel.py) adds NEOPIXEL_MODE and NEOPIXEL_ENABLE for the
    effects the main board runs; both are recorded on the printer's trace and do nothing else here."""

    def __init__(self, config):
        self.color = [[0., 0., 0., 0.]]
        gcode = config.get_printer().lookup_object("gcode")
        gcode.register_mux_command("SET_LED", "LED", config.get_name().split()[-1], lambda gcmd: None)
        for command in ("NEOPIXEL_MODE", "NEOPIXEL_ENABLE"):
            gcode.register_command(command, lambda gcmd: None)

    def get_status(self, eventtime):
        return {"color_data": self.color}


class TemperatureSensor:
    def __init__(self, temperature=AMBIENT):
        self.temperature = temperature

    def get_status(self, eventtime):
        return {"temperature": self.temperature}


class StatusOnly:
    """An object macros read only status from."""

    def __init__(self, status=None):
        self.status = dict(status or {})

    def get_status(self, eventtime):
        return dict(self.status)


def probe_points(printer, points, speed, move_z):
    """QIDI's ProbePointsHelper (probe.py): before each point, up to horizontal_move_z, at the travel speed for the
    first and the probe's lift speed after; to the point; one touch, through homing's probing_move; and up once more
    at the end. The probe's touches aren't moves here, and probe_air has no X/Y offset on these printers."""
    toolhead = printer.lookup_object("toolhead")
    lift_speed = printer.lookup_object("probe_air").lift_speed
    homing = printer.lookup_object("homing")
    for number, (x, y) in enumerate(points):
        toolhead.manual_move([None, None, move_z], speed if not number else lift_speed)
        toolhead.manual_move([x, y], speed)
        homing.probing_move(None, [x, y, 0.], lift_speed)
    toolhead.manual_move([None, None, move_z], lift_speed)


class BedMesh:
    """bed_mesh. BED_MESH_CALIBRATE probes a zigzag grid from mesh_min to mesh_max, or from the MESH_MIN, MESH_MAX,
    and PROBE_COUNT QIDI's BED_MESH_CALIBRATE macro passes for the printed area, as QIDI's bed_mesh.py does. The
    saved meshes it reports are the [bed_mesh <name>] sections SAVE_CONFIG wrote and the ones calibrated since."""

    def __init__(self, printer, config):
        self.printer = printer
        self.profile_name = ""
        self.profiles = {section.get_name().split(None, 1)[1]: {}
                         for section in config.get_prefix_sections("bed_mesh ")}
        self.speed = config.getfloat("speed", 50.)
        self.horizontal_move_z = config.getfloat("horizontal_move_z", 5.)
        self.mesh_min = config.getfloatlist("mesh_min", count=2)
        self.mesh_max = config.getfloatlist("mesh_max", count=2)
        self.probe_count = config.getintlist("probe_count", (3, 3), count=2)
        self.algorithm = config.get("algorithm", "lagrange").strip().lower()
        self.tension = config.getfloat("bicubic_tension", .2)
        self.mesh_pps = config.getintlist("mesh_pps", (2, 2), count=2)
        # The mesh in use: Klipper's ZMesh, which the toolhead's moves don't follow here.
        self.z_mesh = None
        # bed_mesh's BedMeshCalibrate, whose config mesh area vo_bed_soak reads.
        self.bmc = types.SimpleNamespace(orig_config={"mesh_min": tuple(self.mesh_min),
                                                       "mesh_max": tuple(self.mesh_max)})
        gcode = printer.lookup_object("gcode")
        gcode.register_command("BED_MESH_CLEAR", self.cmd_BED_MESH_CLEAR)
        gcode.register_command("BED_MESH_PROFILE", self.cmd_BED_MESH_PROFILE)
        gcode.register_command("BED_MESH_CALIBRATE", self.cmd_BED_MESH_CALIBRATE)
        gcode.register_command("BED_MESH_OFFSET", lambda gcmd: None)

    def cmd_BED_MESH_CLEAR(self, gcmd):
        self.profile_name = ""
        self.z_mesh = None

    def get_mesh(self):
        return self.z_mesh

    def set_mesh(self, mesh):
        self.z_mesh = mesh
        self.profile_name = mesh.get_profile_name() if mesh is not None else ""

    def cmd_BED_MESH_PROFILE(self, gcmd):
        self.profile_name = gcmd.get("LOAD", gcmd.get("PROFILE", "default"))

    @staticmethod
    def grid(mesh_min, mesh_max, probe_count):
        (min_x, min_y), (max_x, max_y), (x_count, y_count) = mesh_min, mesh_max, probe_count
        x_dist = math.floor((max_x - min_x) / (x_count - 1) * 100) / 100
        y_dist = math.floor((max_y - min_y) / (y_count - 1) * 100) / 100
        max_x = min_x + x_dist * (x_count - 1)
        return [(min_x + j * x_dist if not i % 2 else max_x - j * x_dist, min_y + i * y_dist)
                for i in range(y_count) for j in range(x_count)]

    def save_profile(self, name):
        """bed_mesh's ProfileManager.save_profile, which BED_MESH_CALIBRATE calls once the mesh is probed."""
        self.profiles[name] = {}

    def cmd_BED_MESH_CALIBRATE(self, gcmd):
        if gcmd.get_int("ADAPTIVE", 0):
            raise HarnessGap("bed_mesh's ADAPTIVE has no stand-in")

        def pair(name, default, parse):
            value = gcmd.get(name, None)
            return default if value is None else tuple(parse(v) for v in value.split(","))
        mesh_min = pair("MESH_MIN", self.mesh_min, float)
        mesh_max = pair("MESH_MAX", self.mesh_max, float)
        count = pair("PROBE_COUNT", self.probe_count, int)
        if len(count) == 1:
            count = count * 2
        points = self.grid(mesh_min, mesh_max, count)
        probe_points(self.printer, points, self.speed, gcmd.get_float("HORIZONTAL_MOVE_Z", self.horizontal_move_z))
        # bed_mesh's probe_finalize: the probed heights, row by row from the front, into Klipper's ZMesh, which
        # becomes the mesh in use before it's saved. The probe stand-in touches the bed at Z 0 everywhere.
        from extras import bed_mesh  # noqa: E402, Klipper's own, from klippy/ on sys.path
        algorithm = self.algorithm if self.algorithm != "bicubic" or min(count) > 3 else "lagrange"
        params = {"min_x": min(x for x, _ in points), "max_x": max(x for x, _ in points), "min_y": mesh_min[1],
                  "max_y": points[-1][1], "x_count": count[0], "y_count": count[1], "mesh_x_pps": self.mesh_pps[0],
                  "mesh_y_pps": self.mesh_pps[1], "algo": algorithm, "tension": self.tension}
        z = self.printer.lookup_object("probe_air").last_z_result
        mesh = bed_mesh.ZMesh(params, gcmd.get("PROFILE", "default"))
        mesh.build_mesh([[z] * count[0] for _ in range(count[1])])
        self.set_mesh(mesh)
        self.save_profile(self.profile_name)

    def get_status(self, eventtime):
        return {"profile_name": self.profile_name, "mesh_min": (0., 0.), "mesh_max": (0., 0.),
                "probed_matrix": [[]], "mesh_matrix": [[]], "profiles": dict(self.profiles)}


def register_bed_commands(printer, heater):
    """heater_bed's M140 and M190."""
    heaters = printer.lookup_object("heaters")
    gcode = printer.lookup_object("gcode")
    gcode.register_command("M140", lambda gcmd: heaters.set_temperature(heater, gcmd.get_float("S", 0.)))
    gcode.register_command("M190", _waits_unreached)


def _waits_unreached(gcmd):
    # QIDI's M109 and M190 macros wait with TEMPERATURE_WAIT, so Klipper's own waits behind them have no stand-in.
    raise HarnessGap("Klipper's own %s wait has no stand-in" % (gcmd.get_command(),))


class ZTilt:
    """z_tilt. Z_TILT_ADJUST probes its configured points as QIDI's z_tilt.py does; the levelling itself isn't a
    move here."""

    def __init__(self, printer, config):
        self.printer = printer
        self.applied = False
        self.points = config.getlists("points", seps=(",", "\n"), parser=float, count=2)
        self.speed = config.getfloat("speed", 50.)
        self.horizontal_move_z = config.getfloat("horizontal_move_z", 5.)
        printer.lookup_object("gcode").register_command("Z_TILT_ADJUST", self.cmd_Z_TILT_ADJUST)

    def cmd_Z_TILT_ADJUST(self, gcmd):
        probe_points(self.printer, self.points, self.speed,
                     gcmd.get_float("HORIZONTAL_MOVE_Z", self.horizontal_move_z))
        self.applied = True

    def get_status(self, eventtime):
        return {"applied": self.applied}


class InputShaper:
    """input_shaper: SET_INPUT_SHAPER, with the shapers from the config."""

    def __init__(self, config):
        self.shapers = []
        config.get_printer().lookup_object("gcode").register_command("SET_INPUT_SHAPER", lambda gcmd: None)

    def get_shapers(self):
        return self.shapers

    def get_status(self, eventtime):
        return {}


class ClosedLoop:
    """The Max 4's closed-loop X/Y drivers: their settings commands, which move nothing, and the status QIDI's
    closed_loop module publishes for each as `closed_loop x` and `closed_loop y`, here of a driver that answers with
    its firmware version, as installer/runtime/closed_loop_firmware.py reads it."""

    # SET_HOMING_STATE and SET_HOMING_MODE are what QIDI's homing.py sends them around a home.
    COMMANDS = ("SET_MOTOR_TEMP_PROTECT", "EXIT_ENFORCE_MODE", "SET_HOMING_MODE", "SET_HOMING_STATE")

    def __init__(self, printer):
        gcode = printer.lookup_object("gcode")
        for command in self.COMMANDS:
            if command not in gcode.ready_gcode_handlers:
                gcode.register_command(command, lambda gcmd: None)
        self.status = {"stepper_version": "03.01.10.13", "stepper_hd_version": "9.1", "version_ok": True,
                       "stepper_state": "idle",
                       "upgrade_status": {"is_upgrading": False, "percentage": 0., "status": ""}}

    def get_status(self, eventtime=None):
        return dict(self.status)


class StepperDriver:
    """A TMC stepper driver: SET_TMC_FIELD, SET_TMC_CURRENT, and DUMP_TMC for its stepper, which move nothing."""

    def __init__(self, config):
        stepper = config.get_name().split()[-1]
        gcode = config.get_printer().lookup_object("gcode")
        for command in ("SET_TMC_FIELD", "SET_TMC_CURRENT", "DUMP_TMC", "INIT_TMC"):
            gcode.register_mux_command(command, "STEPPER", stepper, lambda gcmd: None)

    def get_status(self, eventtime):
        return {}


class BoardControl:
    """The Smart 5's cuc.so for one motor: SET_CUC_CURRENT and its other settings commands, which move nothing
    (qidi-platform.md, Smart 5 Klipper and stock configuration)."""

    COMMANDS = ("SET_CUC_CURRENT", "CUC_READ", "CUC_LOG", "CUC_SET_THRESH", "CUC_TEST_EN", "CUC_TEST_CLOSE")

    def __init__(self, printer):
        gcode = printer.lookup_object("gcode")
        for command in self.COMMANDS:
            if command not in gcode.ready_gcode_handlers:
                gcode.register_command(command, lambda gcmd: None)


class Probe:
    """The load-cell probe (QIDI's probe_air): PROBE and its relatives touch the bed at Z 0 where the toolhead is."""

    def __init__(self, printer, config):
        self.printer = printer
        self.lift_speed = config.getfloat("lift_speed", config.getfloat("speed", 5.))
        self.last_z_result = 0.
        self.gcode = gcode = printer.lookup_object("gcode")
        for command in ("PROBE", "PROBE_ACCURACY", "QUERY_PROBE", "PROBE_CALIBRATE"):
            gcode.register_command(command, self.cmd_PROBE)
        gcode.register_command("WEIGHTING_DEBUG_QUERY", self.cmd_WEIGHTING_DEBUG_QUERY)

    # The load cell's raw reading with nothing touching the nozzle, counts: a Max 4 01.01.07.01's sat near it
    # (observations/qidi-platform.md, cs1237).
    UNLOADED_COUNTS = -939000

    def cmd_WEIGHTING_DEBUG_QUERY(self, gcmd):
        """cs1237.so's WEIGHTING_DEBUG_QUERY, which [probe_air]'s c_sensor loads: it reads the CS1237 once and reports
        one respond_info line, `传感器数据(-): <unsigned> / <signed> / <mV>(mV)`, or `(+)` for a reading that isn't
        negative, and moves and heats nothing (cs1237.so 7beb5641..., the same on the Max 4, Plus 5 and Smart 5, and
        6463ca7e... in QIDI's Q2 source github.com/QIDITECH/QIDI_Q2 3f6bcc8, static-recovered; one line per query,
        runtime-confirmed on a Max 4 01.01.07.01). The unsigned count is the 24-bit reading, and the millivolts are
        as installer/tests/klipper/test_probe_signal_test.py's vendor_line has them, which gives the Max 4's
        `16091627 / -685589 / -1.596261(mV)`."""
        signed = self.UNLOADED_COUNTS
        self.gcode.respond_info("传感器数据(%s): %d / %d / %.6f(mV)" % (
            "-" if signed < 0 else "+", signed % (1 << 24), signed, signed * 2.5 / 128 / ((1 << 23) - 1) * 1000))

    def cmd_PROBE(self, gcmd):
        toolhead = self.printer.lookup_object("toolhead")
        if "z" not in toolhead.homed:
            raise gcmd.error("Must home before probe")
        self.last_z_result = 0.

    def get_status(self, eventtime):
        return {"last_z_result": self.last_z_result, "last_query": False, "name": "probe"}
