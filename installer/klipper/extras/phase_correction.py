# Phase correction for Valve Oil. It cancels each X/Y motor's ripple within
# an electrical cycle by shifting when its step pulses land.
#
# Adapted from klipper-phase-correction (tetsu97/klipper-phase-correction,
# commit f1fda5617af3b0f7cf6e26de6681c8fa03c2d6b7), Copyright (C) tetsu97,
# distributed under the terms of the GNU GPLv3 license, as this file is.
# The driver fingerprint and its comparison (stepper.py, profiles.py), the
# correction's speed parameters (stepper.py speed_params), the motor vector
# (measure.py motor_vector) and the stroke sequence (measure.py cruise) are
# upstream's. Upstream's model follows Prusa's Buddy firmware phase stepping.
#
# How it differs from upstream:
#
# - The correction is the step generator's position filter in Valve Oil's
#   Klipper (MCU_stepper.set_position_filter, chelper phase_shift), not a
#   wrapper compiled on the printer. QIDI's Klipper has no such filter, so
#   there every command refuses and the status says why.
# - Klipper measures and the analysis decides. Each run the analysis asks
#   for is made here and recorded to a capture file batch by batch
#   (vo_accel_capture). vo-services phase-correction, a separate
#   low-priority process waited for with reactor pauses, analyses it and
#   answers with the next run. Klipper loads no numpy and keeps no samples.
#   The analysis's README is rust/vo-services/src/phase_correction/README.md.
# - Every move a run asks for is checked against the axis limits minus the
#   margin and the printer's calibration area before it is queued.
# - The electrical angle comes from the driver's microstep counter (MSCNT)
#   read at standstill, never from Klipper's rounded phase offset, so a
#   driver resting between microsteps is corrected at its measured angle.
#   It is read after each home, when a motor is enabled, and every 5 s while
#   the printer is idle. Two reads that disagree with the steps between them
#   by more than half a microstep turn the motor's correction off until the
#   next home.
# - The Max 4's QIDI closed-loop X/Y drivers have no such counter. Their angle
#   comes from the raw encoder count and the position error at standstill
#   (ClosedLoopAngle). It only changes where the driver re-seeds it from the
#   encoder, at a motor disable, a home, RESET_MOTOR_POSITION_ERROR and a
#   driver boot. So it is read once after each of those and never at idle, as
#   each read is several frames on the drivers' shared bus.
# - Homing and probing moves are muted. Acceleration, minimum cruise ratio,
#   square corner velocity and input shaping are restored however a
#   measurement ends.
#
# Results are in the config folder's vo_phase_correction folder, which Valve
# Oil UI reads. See docs/tools.md.

import importlib.util
import json
import logging
import math
import os
import re
import shutil
import subprocess
import sys
import time


def _shared(name):
    """Valve Oil's shared module installed beside this one as vo_<name>.py:
    extras.vo_<name> in Klipper, else the source file next to this one (the
    tests load this file on its own)."""
    if __package__:
        return importlib.import_module("%s.vo_%s" % (__package__, name))
    key = "vo_" + name
    if key not in sys.modules:
        folder = os.path.dirname(os.path.abspath(__file__))
        path = os.path.join(folder, key + ".py")
        if not os.path.exists(path):
            path = os.path.join(folder, name + ".py")
        spec = importlib.util.spec_from_file_location(key, path)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        sys.modules[key] = module
    return sys.modules[key]


accel_capture = _shared("accel_capture")

ANALYZER = "/usr/local/lib/valve-oil/vo-services"
RESULTS_FOLDER = "vo_phase_correction"
# Outside the config folder, which Moonraker serves.
SESSION_FOLDER = "~/.cache/valve-oil/phase-correction"
SETUP_FORMAT = "vo-phase-correction-setup"
CAPTURE_FORMAT = "vo-phase-correction-capture"
VERSION = 1
PROFILE = "profile.json"
PREVIOUS_PROFILE = "profile.prev.json"
REPORT_PREFIXES = ("calibration-", "verify-")
REPORTS_KEPT = 10
VARIABLE = "vo_phase_correction"
FALSE_WORDS = ("0", "false", "no", "off", "disable", "disabled", "")
POLL_SECONDS = .2
IDLE_READ_SECONDS = 5.
# The corrected motors' step compression tolerance; Klipper's 25 us default
# would compress most of the correction away.
CORRECTED_MAX_ERROR = .000002
TRAVEL_SPEED = 150.
Z_SPEED = 10.
Z_HEIGHT = 20.
# A standstill recording that measures the accelerometer's sample rate.
RATE_SECONDS = 1.
RATE_MIN_SAMPLES = 50
MAX_SPEEDS = 15
# The step filter's harmonics and points per table, which Valve Oil's
# Klipper's phase_shift_limits() must allow.
MAX_HARMONIC = 8
MAX_POINTS = 16
# Upstream's speed parameters as electrical frequencies (Hz), converted with
# the motor's electrical period. The correction is full from F_FULL and
# none below F_MIN, and the directions blend over F_BAND. It fades out from
# FADE_START to FADE_END times the table's top speed.
F_MIN, F_FULL, F_BAND = .625, 3., 3.
FADE_START, FADE_END = 1.05, 1.25
# Drivers with a microstep counter Klipper reads (MSCNT; MSTEP on the 2660).
TMC_DRIVERS = ("tmc2240", "tmc5160", "tmc2209", "tmc2208", "tmc2130",
               "tmc2660")

# Upstream's fingerprint, the driver settings a calibration depends on.
FP_FIELDS = ("mres", "intpol", "toff", "hstrt", "hend", "tbl", "tpfd", "chm",
             "vhighchm", "vhighfs", "en_pwm_mode", "en_spreadcycle",
             "tpwmthrs", "shaft", "semin", "irun", "globalscaler",
             "current_range", "cur_p", "cur_i", "angle_p", "angle_i",
             "multistep_filt", "rndtf", "hdec", "sync", "vsense")
FP_STEALTH_FIELDS = ("sg4_angle_offset", "cur_p", "cur_i", "angle_p",
                     "angle_i")
FP_SKIP = {"tmc2660": ("vsense",)}
# The driver's microstep wave table, and Klipper's default one.
LUT_FIELDS = tuple("mslut%d" % i for i in range(8)) + (
    "w0", "w1", "w2", "w3", "x1", "x2", "x3", "start_sin", "start_sin90")
WAVE_FIELDS = LUT_FIELDS + ("offset_sin90",)
WAVE_DEFAULT = {
    "mslut0": 0xAAAAB554, "mslut1": 0x4A9554AA, "mslut2": 0x24492929,
    "mslut3": 0x10104222, "mslut4": 0xFBFFFFFF, "mslut5": 0xB5BB777D,
    "mslut6": 0x49295556, "mslut7": 0x00404222, "w0": 2, "w1": 1, "w2": 1,
    "w3": 1, "x1": 128, "x2": 255, "x3": 255, "start_sin": 0,
    "start_sin90": 247, "offset_sin90": 0}
STEALTH_ONLY = ("sg4_angle_offset", "cur_p", "cur_i", "angle_p", "angle_i")
NOT_COMPARED = ("dedge",)

# The Max 4's QIDI closed-loop drivers, whose angle read is known only on
# hardware 9.1 with firmware 03.01.10.15 (the version reply's 91 0a 00 0f), in
# work mode 1 with step filter index 0. Their coil angle is 8 counts a step,
# 1024 counts an electrical cycle, so 128 steps a cycle.
CL_DRIVER = "qidi-closed-loop"
CL_VERSION = bytes((0x91, 0x0a, 0x00, 0x0f))
CL_WORK_MODE = 1
CL_STEP_FILTER = 0
CL_FILTER_HZ = (1500, 250, 50, 25)
CL_PHASES = 128
# The 0x47 settings dump's length, start byte to sum.
CL_SETTINGS_LENGTH = 38
# Replies come about 60 ms after a request, behind cl_interface's queue of one
# request at a time with a 0.5 s timeout.
CL_REPLY_SECONDS = 1.
CL_QUERY_TRIES = 3
# Encoder and position-error pairs an angle read tries before it fails.
CL_READ_PAIRS = 5
# How far a pair's angle may be from a step's, in counts.
CL_GRID_SLACK = 1.5
# The drivers' check at Klipper's start is retried while they don't answer,
# as QIDI's start-up reboots them.
DRIVER_CHECK_SECONDS = 5.
DRIVER_CHECKS = 12

WHY_TEXT = {
    "not calibrated": "it isn't calibrated",
    "setup changed": "its driver setup changed since calibration",
    "off": "phase correction is off",
    "steps lost": ("its microstep counter no longer matched its steps,"
                   " until the next home"),
    "no angle": "its electrical angle isn't known yet; home the printer",
}


class SessionError(Exception):
    pass


class DriverError(Exception):
    """A closed-loop driver read that failed or a driver that is refused."""


class DriverSilent(DriverError):
    """A closed-loop driver that didn't answer, which may answer later."""


# ------------------------------------------------------------ fingerprints
def _finite(x):
    return isinstance(x, (int, float)) and not isinstance(x, bool) \
        and math.isfinite(x)


def wave_label(wave):
    """'default' for Klipper's sine table, else a short stable hash
    (upstream's stepper.wave_label)."""
    if all(WAVE_DEFAULT.get(k) == v for k, v in wave.items()):
        return "default"
    h = 0
    for k in sorted(wave):
        for ch in "%s=%d;" % (k, wave[k]):
            h = (h * 131 + ord(ch)) & 0xFFFFFFFF
    return "custom-%08x" % h


def fingerprint_diff(saved, now):
    """Upstream's profiles.fingerprint_diff: the differences that invalidate
    a calibration ([] when compatible). Keys the calibration didn't record
    are skipped."""
    diffs = []
    spread = not saved.get("en_pwm_mode") and not now.get("en_pwm_mode")
    for key in sorted(saved):
        a, b = saved.get(key), now.get(key)
        if key in NOT_COMPARED:
            continue
        if spread and key in STEALTH_ONLY:
            continue
        if key == "run_current" and _finite(a) and _finite(b):
            # The current is stored rounded to the register's resolution.
            if abs(a - b) <= 0.02 * max(abs(a), 1e-6):
                continue
        elif a == b:
            continue
        diffs.append("%s %s->%s" % (key, a, b))
    if "wavetable" not in saved and now.get("wavetable") not in (
            None, "default"):
        diffs.append("wavetable default->%s" % now["wavetable"])
    return diffs


def _wrap(counts):
    """Microstep counter counts wrapped to -512..512."""
    return (counts + 512.) % 1024. - 512.


class TmcAngle:
    """A motor's electrical angle from its Trinamic driver's microstep
    counter."""
    closed_loop = False

    def __init__(self, stepper, tmc, driver):
        self.stepper = stepper
        self.tmc = tmc
        self.driver = driver
        self.fields = tmc.fields
        self.counter = "mscnt" if self.has("mscnt") else "mstep"
    def has(self, name):
        return self.fields.lookup_register(name, None) is not None
    def phases(self):
        return (256 >> self.fields.get_field("mres")) * 4
    def dir_sign(self):
        # As tmc.py applies the driver direction, the counter runs with the
        # steps when the direction is inverted, against them otherwise.
        return 1 if self.stepper.get_dir_inverted()[0] else -1
    def read(self):
        """(mcu_position, counter) at standstill; raises when unreadable."""
        register = self.fields.lookup_register(self.counter)
        value = self.tmc.mcu_tmc.get_register(register)
        counter = self.fields.get_field(self.counter, value)
        return self.stepper.get_mcu_position(), int(counter)
    def fingerprint(self):
        get = self.fields.get_field
        fp = {"step_dist": round(self.stepper.get_step_dist(), 9),
              "dir_inverted": bool(self.stepper.get_dir_inverted()[0]),
              "phases": self.phases(), "driver": self.driver}
        skip = FP_SKIP.get(self.driver, ())
        for field in FP_FIELDS:
            if field in FP_STEALTH_FIELDS or field in skip:
                continue
            if self.has(field):
                fp[field] = get(field)
        if fp.get("en_pwm_mode"):
            for field in FP_STEALTH_FIELDS:
                if field == "sg4_angle_offset" and not fp.get("tpwmthrs"):
                    continue
                if self.has(field):
                    fp[field] = get(field)
        if (fp.get("vhighfs") or fp.get("vhighchm")) and self.has("thigh"):
            fp["thigh"] = get("thigh")
        # Without an enable pin Klipper disables the driver with toff=0 and
        # keeps the configured value in its command helper.
        helper = getattr(getattr(self.tmc, "get_phase_offset", None),
                         "__self__", None)
        if fp.get("toff") == 0 and getattr(helper, "toff", None):
            fp["toff"] = helper.toff
        wave = {field: int(get(field)) for field in WAVE_FIELDS
                if self.has(field)}
        if wave:
            fp["wavetable"] = wave_label(wave)
        try:
            fp["run_current"] = round(
                float(self.tmc.get_status(None)["run_current"]), 3)
        except (KeyError, TypeError, ValueError):
            pass
        return fp


def _hex(data):
    return " ".join("%02x" % b for b in data)


class ClosedLoopAngle:
    """A motor's electrical angle from the Max 4's QIDI closed-loop driver,
    asked through QIDI's cl_interface. At standstill the driver drives its
    coils at (position error - 3.125 * raw encoder count) mod 1024, which is 8
    times its step count mod 128. The position error is 51200 counts a turn,
    the encoder 16384, and the encoder runs against the steps."""
    closed_loop = True

    def __init__(self, printer, stepper, axis, cl, closed):
        self.printer = printer
        self.reactor = printer.get_reactor()
        self.stepper = stepper
        self.axis = axis
        self.cl = cl
        self.closed = closed
        self.addr = None
        # The driver's part of the fingerprint, read when Klipper starts and
        # kept until it next starts, since QIDI changes the drivers' settings
        # only at its start-up and through its own commands.
        self.settings = None
        self.replies = None
        self.busy = False
        printer.register_event_handler("cl:" + axis, self._reply)

    def name(self):
        return self.stepper.get_name()

    def has(self, name):
        return False

    def phases(self):
        return CL_PHASES

    def dir_sign(self):
        return 1

    # ------------------------------------------------------------ the bus
    def _reply(self, data):
        # cl_interface sends every reply from this driver, closed_loop's
        # status polls included; only those to a request of this source's
        # are kept.
        if self.replies is not None:
            self.replies.append(bytes(data))

    def _valid(self, reply, func, length):
        return (len(reply) >= 4 and reply[0] == 0xfb and reply[1] == self.addr
                and reply[2] == func and sum(reply[:-1]) & 0xff == reply[-1]
                and (length is None or len(reply) == length))

    def _send(self, body):
        frame = [0xfa, self.addr] + list(body)
        frame.append(sum(frame) & 0xff)
        upgrading = getattr(self.cl, "is_any_upgrading", None)
        if callable(upgrading) and upgrading():
            raise DriverError("a closed-loop driver upgrade is running")
        self.cl.send_command(self.addr, bytes(frame))

    def _query(self, body, length=None, tries=1):
        """The driver's reply to FA addr BODY sum, matched by its function
        code; raises DriverSilent when none comes."""
        if self.addr is None:
            raise DriverError("%s's closed-loop driver has no address"
                              % (self.name(),))
        func = body[0] if body[0] else body[1]
        deadline = self.reactor.monotonic() + CL_REPLY_SECONDS * (tries + 1)
        while self.busy:
            # Another of this module's reads is on the bus; its replies would
            # mix with this one's.
            now = self.reactor.monotonic()
            if now >= deadline:
                raise DriverSilent("%s's closed-loop driver is busy"
                                   % (self.name(),))
            self.reactor.pause(now + .01)
        self.busy = True
        try:
            for _ in range(tries):
                self.replies = []
                self._send(body)
                end = self.reactor.monotonic() + CL_REPLY_SECONDS
                while True:
                    for reply in self.replies:
                        if self._valid(reply, func, length):
                            return reply
                    now = self.reactor.monotonic()
                    if now >= end:
                        break
                    self.reactor.pause(now + .01)
        finally:
            self.replies = None
            self.busy = False
        raise DriverSilent("%s's closed-loop driver didn't answer FA %s"
                           % (self.name(), _hex([self.addr] + list(body))))

    def _payload(self, body, tries=CL_QUERY_TRIES):
        """A read's reply data, between the function code and the sum."""
        return bytes(self._query(body, tries=tries)[3:-1])

    def arm_encoder(self):
        # QIDI's closed_loop compares every encoder reply with the one before
        # and shuts Klipper down past 1000 counts unless coder_zero is set,
        # which makes it take the next reply as a new start.
        try:
            self.closed.coder_zero = True
            armed = self.closed.coder_zero is True
        except Exception:
            armed = False
        if not armed:
            raise DriverError("closed_loop %s's coder_zero can't be set, so"
                              " its encoder isn't read" % (self.axis,))

    # ------------------------------------------------------------ checks
    def check(self):
        """Check the driver is one whose angle read is known, and read its
        part of the fingerprint. Raises DriverSilent when it doesn't answer
        and DriverError when it is refused."""
        addrs = getattr(self.cl, "name2addr", None)
        addr = addrs.get(self.axis) if isinstance(addrs, dict) else None
        if not isinstance(addr, int):
            raise DriverError("QIDI's cl_interface has no %s driver."
                              % (self.axis.upper(),))
        self.addr = addr
        name = self.name()
        version = self._payload([0x40])
        if CL_VERSION not in version:
            raise DriverError(
                "%s's closed-loop driver reports version %s. Phase correction"
                " knows only hardware 9.1 with firmware 03.01.10.15 (%s)."
                % (name, _hex(version), _hex(CL_VERSION)))
        def value(data):
            return str(data[0]) if len(data) == 1 else _hex(data)
        mode = self._payload([0x00, 0x82])
        if mode != bytes((CL_WORK_MODE,)):
            raise DriverError(
                "%s's closed-loop driver is in work mode %s. Phase correction"
                " needs work mode %d." % (name, value(mode), CL_WORK_MODE))
        step_filter = self._payload([0x00, 0x87])
        if step_filter != bytes((CL_STEP_FILTER,)):
            index = step_filter[0] if len(step_filter) == 1 else None
            hz = (" (%d Hz)" % CL_FILTER_HZ[index]
                  if index is not None and index < len(CL_FILTER_HZ) else "")
            raise DriverError(
                "%s's closed-loop driver's step filter is index %s%s. Phase"
                " correction needs index %d (%d Hz)." % (
                    name, value(step_filter), hz, CL_STEP_FILTER,
                    CL_FILTER_HZ[CL_STEP_FILTER]))
        # The driver doesn't answer 00 83 or 00 84 on the Max 4. Its 0x47
        # settings dump holds the run current (mA) in its data's bytes 2-3
        # and the microsteps in byte 4, as 05 dc and 20 for QIDI's 1500 and
        # 32.
        dump = bytes(self._query([0x47], length=CL_SETTINGS_LENGTH,
                                 tries=CL_QUERY_TRIES)[3:-1])
        self.settings = {
            "firmware": _hex(version), "work_mode": mode[0],
            "step_filter": step_filter[0],
            "run_current": int.from_bytes(dump[2:4], "big"),
            "microsteps": dump[4]}

    def fingerprint(self):
        fp = {"step_dist": round(self.stepper.get_step_dist(), 9),
              "dir_inverted": bool(self.stepper.get_dir_inverted()[0]),
              "phases": self.phases(), "driver": CL_DRIVER}
        fp.update(self.settings or {})
        return fp

    # ------------------------------------------------------------ the angle
    def _raw_read(self):
        self.arm_encoder()
        mcu_pos = self.stepper.get_mcu_position()
        enc = self._query([0x31, 0x00], length=10)
        err = self._query([0x39], length=8)
        return (mcu_pos, int.from_bytes(enc[3:9], "big", signed=True),
                int.from_bytes(err[3:7], "big", signed=True))

    def read(self):
        """(mcu_position, angle in counts of 1024) at standstill. A pair of
        encoder and position-error reads counts when its two encoder reads
        are equal and its angle is on a step; the angle two pairs agree on
        is taken. Raises DriverError when none do."""
        seen = {}
        problem = "its reads didn't agree"
        for _ in range(CL_READ_PAIRS):
            mcu_pos, enc, err = self._raw_read()
            mcu_pos2, enc2, _ = self._raw_read()
            if enc != enc2 or mcu_pos != mcu_pos2:
                problem = "its encoder moved between reads"
                continue
            theta = (err - 3.125 * enc) % 1024.
            step = int(round(theta / 8.)) * 8
            if abs(theta - step) > CL_GRID_SLACK:
                problem = "its angle %.2f fell between steps" % (theta,)
                continue
            read = (mcu_pos, step % 1024)
            seen[read] = seen.get(read, 0) + 1
            if seen[read] >= 2:
                logging.info("vo_phase_correction: %s's closed-loop angle %d"
                             " at %d", self.name(), read[1], read[0])
                return read
            problem = "its reads didn't agree"
        raise DriverError(problem)


class Motor:
    """One corrected stepper: its angle reference, its filter and what was
    last pushed to it."""
    def __init__(self, name, stepper, source):
        self.name = name
        self.stepper = stepper
        self.source = source
        self.ref = None          # (mcu_position, counter) the angle is from
        self.lost = False        # reads disagreed; off until the next home
        # Why a closed-loop driver's last angle read failed, until one works.
        self.angle_error = None
        # The ref is a home's read. On the Plus 5 a read taken where an
        # endstop stopped the motor is at times a microstep off the steps
        # sent, until the motor next moves; the first read after it moves
        # settles it.
        self.unconfirmed = False
        # The setup check's last answer outside a home, kept while homing
        # lowers the motor's current; None before the first check.
        self.setup_diffs = None
        self.filter = None
        self.installed = False
        self.pushed_tables = None
        self.pushed_params = None
        self.pushed_mute = None
        self.reported = None     # the why last told on the console
    def period(self):
        """Electrical period in mm of this motor's travel."""
        return self.source.phases() * self.stepper.get_step_dist()
    def position(self):
        """The motor position the filter sees: mcu_position * step_dist,
        continuous."""
        return (self.stepper.get_commanded_position()
                - self.stepper.mcu_to_commanded_position(0))
    def angle_at(self, pos):
        """The electrical angle (rad) at filter position pos, from ref."""
        mcu_pos, counter = self.ref
        k = self.source.dir_sign() * 2. * math.pi / self.period()
        return (2. * math.pi * counter / 1024.
                + k * (pos - mcu_pos * self.stepper.get_step_dist()))
    def microsteps_off(self, read):
        """How far a read is from the steps since ref, in microsteps."""
        q = 1024. / self.source.phases()
        expected = self.source.dir_sign() * q * (read[0] - self.ref[0])
        return abs(_wrap(read[1] - self.ref[1] - expected)) / q

    def agrees(self, read):
        """Whether a read follows the steps since ref within half a
        microstep."""
        return self.microsteps_off(read) <= .5


# ------------------------------------------------------------------ tables
def _check_tables(tables, where):
    """A profile's or a run's tables, {"pos"|"neg": {"h": [[v, mag, pha]]}},
    as ({h: (neg points, pos points)}); raises ValueError."""
    if not isinstance(tables, dict):
        raise ValueError("%s's tables aren't an object" % (where,))
    out = {}
    for d in ("neg", "pos"):
        harmonics = tables.get(d, {})
        if not isinstance(harmonics, dict):
            raise ValueError("%s's %s tables aren't an object" % (where, d))
        for key, points in harmonics.items():
            try:
                h = int(key)
            except (TypeError, ValueError):
                raise ValueError("%s has a bad harmonic %r" % (where, key))
            if not 1 <= h <= MAX_HARMONIC or not isinstance(points, list) \
                    or len(points) > MAX_POINTS:
                raise ValueError("%s has a bad H%s table" % (where, key))
            checked = []
            for point in points:
                if not (isinstance(point, list) and len(point) == 3
                        and all(_finite(x) for x in point)):
                    raise ValueError("%s has a bad %s H%d point %r"
                                     % (where, d, h, point))
                if checked and point[0] <= checked[-1][0]:
                    raise ValueError("%s's %s H%d speeds don't ascend"
                                     % (where, d, h))
                checked.append(tuple(float(x) for x in point))
            entry = out.setdefault(h, [(), ()])
            entry[0 if d == "neg" else 1] = tuple(checked)
    return {h: tuple(v) for h, v in sorted(out.items())}


def _read_json(path):
    with open(path, "r", encoding="utf-8") as f:
        return json.load(f)


def _write_atomic(path, data):
    tmp = os.path.join(os.path.dirname(path),
                       "." + os.path.basename(path) + ".tmp")
    with open(tmp, "wb") as f:
        f.write(data)
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp, path)


def _check_profile(profile):
    """{stepper: (fingerprint, tables)} from a profile; raises ValueError."""
    if not isinstance(profile, dict) or profile.get("version") != 2:
        raise ValueError("not a version 2 profile")
    steppers = profile.get("steppers")
    if not isinstance(steppers, dict):
        raise ValueError("no steppers")
    out = {}
    for name, entry in steppers.items():
        if not isinstance(entry, dict):
            raise ValueError("%s isn't an object" % (name,))
        fp = entry.get("fingerprint") or {}
        if not isinstance(fp, dict):
            raise ValueError("%s's fingerprint isn't an object" % (name,))
        tables = _check_tables(entry.get("tables") or {}, name)
        if any(points for pair in tables.values() for points in pair):
            out[name] = (fp, tables)
    return out


# --------------------------------------------------------------- the module
class PhaseCorrection:
    def __init__(self, config):
        self.printer = printer = config.get_printer()
        self.reactor = printer.get_reactor()
        self.gcode = printer.lookup_object('gcode')
        self.names = [n.strip() for n in config.get(
            'steppers', 'stepper_x, stepper_y').split(',') if n.strip()]
        if not self.names or len(set(self.names)) != len(self.names):
            raise config.error("[%s] steppers must name different steppers."
                               % (config.get_name(),))
        self.center = self._floats(config, 'calibration_center', 2)
        area = self._floats(config, 'calibration_area', 4)
        if area is not None and not (area[0] < area[2] and area[1] < area[3]):
            raise config.error("[%s] calibration_area must be min_x, min_y,"
                               " max_x, max_y." % (config.get_name(),))
        self.area = area
        self.margin = config.getfloat('calibration_margin', 10., minval=0.)
        self.max_speed = config.getfloat('calibration_max_speed', 250.,
                                         above=0.)
        self.accel = config.getfloat('calibration_accel', 4000., above=0.)
        harmonics = config.get('harmonics', '1, 2, 4')
        try:
            self.harmonics = [int(h) for h in harmonics.split(',')
                              if h.strip()]
        except ValueError:
            self.harmonics = []
        if not self.harmonics or self.harmonics != sorted(
                set(self.harmonics)) or not all(
                1 <= h <= 8 for h in self.harmonics):
            raise config.error("[%s] harmonics must be ascending integers 1-8."
                               % (config.get_name(),))
        self.analyzer = config.get('analyzer', ANALYZER)
        self.timeout = config.getfloat('timeout', 300., above=0.)
        self.session_root = os.path.expanduser(
            config.get('session_folder', SESSION_FOLDER))
        config_file = printer.get_start_args().get('config_file', '')
        self.config_dir = os.path.dirname(os.path.abspath(config_file))
        self.results_dir = os.path.join(self.config_dir, RESULTS_FOLDER)
        self.popen = subprocess.Popen
        self.ffi = self.lib = None
        self.toolhead = None
        self.motors = []
        self.chip_name = self.chip = None
        self.available = False
        self.reason = "Klipper hasn't started yet."
        # False when the printer's X/Y motors can never be corrected, as on
        # the Smart 5, whose drivers have no angle to read. Valve Oil UI then
        # shows no Phase correction card.
        self.supported = True
        self.ready = False
        self.enabled = False
        self.profile = None
        self.profile_tables = {}
        self.profile_error = None
        self.homing_moves = 0
        # QIDI's sensorless homing lowers the X/Y current and switches the
        # drivers' chopper while it homes. From a home's first move until
        # the printer is next idle, the setup check keeps its answer from
        # before the home, rather than switching the correction off and on.
        self.setup_held = False
        # The tools whose measurement holds phase correction (suspend). While
        # any does, the filters stay muted and the setup check keeps its
        # answer from before, since the tool changes the drivers' setup.
        self.suspended = set()
        # The motors whose setup one _settle has checked. Nothing else runs
        # from _apply's last pause to the end of its status, so one check
        # each does.
        self.settle_checked = None
        self.session = None
        self.stop_requested = False
        self.idle_timer = None
        # The closed-loop drivers' check at Klipper's start.
        self.check_timer = None
        self.driver_checks = 0
        self.recheck_drivers = False
        # Closed-loop reads waiting for the G-code running now to end.
        self.reads_queued = False
        self.run_state = {"phase": None, "progress": None, "message": ""}
        self.last_report = None
        self.last_error = None
        self.status = {}
        self._update_status()
        printer.register_event_handler("klippy:connect", self._connect)
        printer.register_event_handler("klippy:ready", self._ready)
        printer.register_event_handler("stepper:sync_mcu_position",
                                       self._sync_mcu_position)
        printer.register_event_handler("stepper:set_dir_inverted",
                                       self._dir_changed)
        printer.register_event_handler("homing:homing_move_begin",
                                       self._homing_move_begin)
        printer.register_event_handler("homing:homing_move_end",
                                       self._homing_move_end)
        printer.register_event_handler("gcode:command_error",
                                       self._command_error)
        printer.register_event_handler(
            "vo_step_loss_monitor:position_error_reset",
            self._position_error_reset)
        printer.lookup_object('webhooks').register_endpoint(
            "vo_phase_correction/stop", self._handle_stop)
        for name, handler, desc in (
                ("VO_PHASE_CORRECTION_CALIBRATE", self.cmd_CALIBRATE,
                 "Measure the X/Y motors' ripple and save a correction"
                 " for it"),
                ("VO_PHASE_CORRECTION_VERIFY", self.cmd_VERIFY,
                 "Measure the X/Y motors with the correction off and on"),
                ("VO_PHASE_CORRECTION_ENABLE", self.cmd_ENABLE,
                 "Switch phase correction on"),
                ("VO_PHASE_CORRECTION_DISABLE", self.cmd_DISABLE,
                 "Switch phase correction off"),
                ("VO_PHASE_CORRECTION_RESTORE", self.cmd_RESTORE,
                 "Swap the phase correction profile with the previous one"),
                ("VO_PHASE_CORRECTION_STOP", self.cmd_STOP,
                 "Stop a phase correction measurement after the current"
                 " run"),
                ("VO_PHASE_CORRECTION_STATUS", self.cmd_STATUS,
                 "Report each motor's phase correction")):
            self.gcode.register_command(name, handler, desc=desc)

    @staticmethod
    def _floats(config, option, count):
        value = config.get(option, None)
        if value is None or not value.strip():
            return None
        try:
            values = [float(v) for v in value.split(',')]
        except ValueError:
            values = []
        if len(values) != count or not all(map(math.isfinite, values)):
            raise config.error("[%s] %s must be %d numbers." % (
                config.get_name(), option, count))
        return values

    # ------------------------------------------------------------ status
    def get_status(self, eventtime):
        return self.status

    def _update_status(self):
        motors = {}
        if self.available:
            for motor in self.motors:
                why = self._why(motor)
                motors[motor.name] = {"corrected": why is None, "why": why}
                if motor.source.closed_loop:
                    motors[motor.name]["angle_error"] = motor.angle_error
        progress = self.run_state["progress"]
        self.status = {
            "available": self.available,
            "supported": self.supported,
            "reason": None if self.available else self.reason,
            "enabled": self.enabled,
            "phase": self.run_state["phase"],
            "progress": dict(progress) if progress else None,
            "message": self.run_state["message"],
            "motors": motors,
            "last_report": self.last_report,
            "last_error": self.last_error,
        }

    def _closed_loop(self):
        return any(m.source.closed_loop for m in self.motors)

    def _respond(self, text):
        try:
            self.gcode.respond_info(text)
        except Exception:
            logging.exception("vo_phase_correction: respond failed")

    # ------------------------------------------------------------- setup
    def _connect(self):
        self.toolhead = self.printer.lookup_object('toolhead')
        try:
            self._find_hardware()
        except SessionError as e:
            self.available = False
            self.reason = str(e)
            self.motors = []
            logging.info("vo_phase_correction: unavailable, %s", self.reason)
        else:
            # Closed-loop drivers are checked once Klipper is ready, when
            # their bus is.
            self.available = not self._closed_loop()
            self.reason = (None if self.available else
                           "The X/Y closed-loop drivers haven't been checked"
                           " yet.")
        self._update_status()

    def _closed_loop_source(self, name, stepper):
        """The closed-loop angle source of a stepper QIDI's cl_interface
        drives, or None."""
        cl = self.printer.lookup_object("cl_interface", None)
        if cl is None or not callable(getattr(cl, "send_command", None)) \
                or not name.startswith("stepper_"):
            return None
        axis = name[len("stepper_"):]
        closed = self.printer.lookup_object("closed_loop " + axis, None)
        if closed is None:
            return None
        return ClosedLoopAngle(self.printer, stepper, axis, cl, closed)

    def _find_hardware(self):
        kin = self.toolhead.get_kinematics()
        steppers = {s.get_name(): s for s in kin.get_steppers()}
        for name in self.names:
            if name not in steppers:
                self.supported = False
                raise SessionError("This printer has no %s." % (name,))
        motors = []
        for name in self.names:
            source = None
            for driver in TMC_DRIVERS:
                tmc = self.printer.lookup_object(
                    "%s %s" % (driver, name), None)
                if tmc is None:
                    continue
                fields = getattr(tmc, "fields", None)
                if fields is not None and hasattr(tmc, "mcu_tmc") and (
                        fields.lookup_register("mscnt", None) is not None
                        or fields.lookup_register("mstep", None)
                        is not None):
                    source = TmcAngle(steppers[name], tmc, driver)
                break
            if source is None:
                source = self._closed_loop_source(name, steppers[name])
            if source is None:
                self.supported = False
                raise SessionError(
                    "%s's driver has no microstep counter Klipper can read;"
                    " phase correction needs Trinamic drivers, or the Max 4's"
                    " closed-loop drivers, on X and Y." % (name,))
            motors.append(Motor(name, steppers[name], source))
        if not all(hasattr(steppers[name], "set_position_filter")
                   and hasattr(steppers[name], "set_max_error")
                   for name in self.names):
            raise SessionError(
                "Phase correction needs Valve Oil's Klipper, whose step"
                " generator can shift steps.")
        try:
            self.ffi, self.lib = self._get_ffi()
            maxh, nspd = self.ffi.new("int *"), self.ffi.new("int *")
            self.lib.phase_shift_limits(maxh, nspd)
            if maxh[0] < MAX_HARMONIC or nspd[0] < MAX_POINTS:
                raise SessionError("Valve Oil's Klipper's step correction is"
                                   " older than this module.")
        except (AttributeError, ImportError, OSError):
            raise SessionError("Valve Oil's Klipper's step generator has no"
                               " phase correction.")
        self.chip_name, self.chip = self._find_chip()
        if self.chip is None:
            raise SessionError("Phase correction needs a toolhead"
                               " accelerometer in [resonance_tester].")
        self.motors = motors
        enable = self.printer.lookup_object('stepper_enable', None)
        for motor in motors:
            try:
                line = enable.lookup_enable(motor.name)
            except Exception:
                continue
            line.register_state_callback(
                lambda print_time, is_enable, m=motor:
                self._motor_enable(m, is_enable))

    def _get_ffi(self):
        import chelper
        ffi, lib = chelper.get_ffi()
        lib.phase_shift_alloc
        return ffi, lib

    def _find_chip(self):
        tester = self.printer.lookup_object('resonance_tester', None)
        for axis, name in getattr(tester, 'accel_chip_names', ()) or ():
            if name and axis in ('xy', 'x'):
                chip = self.printer.lookup_object(name, None)
                if chip is not None and hasattr(chip,
                                                'start_internal_client'):
                    return name, chip
        return None, None

    def _ready(self):
        self.ready = True
        self._load_profile()
        self.enabled = self._saved_choice()
        if self.available:
            self._start_idle_timer()
        elif self.motors and self._closed_loop():
            self.check_timer = self.reactor.register_timer(
                self._check_tick, self.reactor.NOW)
        self._update_status()

    def _start_idle_timer(self):
        if self.idle_timer is None:
            # vo-actor: idle only; skips while a calibration session runs, a
            # home is under way, a print is printing or paused, idle_timeout is
            # Printing, or the toolhead moves.
            self.idle_timer = self.reactor.register_timer(
                self._idle_tick, self.reactor.monotonic() + IDLE_READ_SECONDS)

    # ------------------------------------------------ closed-loop drivers
    def _check_drivers(self):
        """Check the closed-loop drivers and read their settings; makes phase
        correction available when they pass. Returns whether to ask again,
        as when a driver didn't answer."""
        try:
            for motor in self.motors:
                if motor.source.closed_loop:
                    motor.source.check()
        except DriverSilent as e:
            self.driver_checks += 1
            again = self.driver_checks < DRIVER_CHECKS
            self.recheck_drivers = not again
            self.reason = ("%s, so phase correction can't check it.%s" % (
                e, "" if again else " It is checked again at the next phase"
                " correction command."))
            logging.info("vo_phase_correction: %s", self.reason)
            self._update_status()
            return again
        except DriverError as e:
            self.recheck_drivers = False
            self.reason = str(e)
            logging.info("vo_phase_correction: unavailable, %s", self.reason)
            self._update_status()
            return False
        except Exception as e:
            # From a timer an error would stop Klipper.
            logging.exception("vo_phase_correction: checking the drivers")
            self.recheck_drivers = False
            self.reason = ("The X/Y closed-loop drivers couldn't be checked"
                           " (%s)." % (e,))
            self._update_status()
            return False
        self.recheck_drivers = False
        self.available = True
        self.reason = None
        for motor in self.motors:
            if motor.source.closed_loop:
                logging.info("vo_phase_correction: %s's closed-loop driver %s",
                             motor.name, motor.source.settings)
        self._start_idle_timer()
        self._update_status()
        # Klipper's start re-seeds the angle; motors already on are read once
        # the G-code running now ends.
        self._queue_closed_loop_reads()
        return False

    def _check_tick(self, eventtime):
        if self._check_drivers():
            return self.reactor.monotonic() + DRIVER_CHECK_SECONDS
        return self.reactor.NEVER

    def _powered(self, motor):
        enable = self.printer.lookup_object('stepper_enable', None)
        try:
            return bool(enable.lookup_enable(motor.name).is_motor_enabled())
        except Exception:
            return False

    def _needs_read(self, motor):
        """Whether a closed-loop motor that would be corrected has no angle
        since its driver last re-seeded it."""
        return (motor.source.closed_loop and motor.ref is None
                and self.enabled and motor.name in self.profile_tables
                and self._powered(motor) and not self._diffs(motor))

    def _queue_closed_loop_reads(self):
        """Read the closed-loop motors that need it, and take off the filters
        of those whose angle was lost, once the G-code running now ends."""
        if self.reads_queued or not self.ready \
                or not self._closed_loop():
            return
        self.reads_queued = True
        # vo-actor: a closed-loop driver re-seeding its angle; takes the G-code
        # lock, skips during a calibration session, waits for moves, and
        # changes the correction only while nothing homes or moves.
        self.reactor.register_callback(
            lambda eventtime: self._closed_loop_reads())

    def _closed_loop_reads(self):
        # As _enable_read, but also in a print, which re-seeds the angle only
        # where it homes, as at its start, and stands still there.
        self.reads_queued = False
        if not self.available:
            return
        with self.gcode.get_mutex():
            if self.session is not None:
                return
            self.toolhead.wait_moves()
            if self.settle_checked is not None:
                self.settle_checked.clear()
            for motor in self.motors:
                if self._needs_read(motor):
                    self._read(motor, home=False)
            if not self.homing_moves \
                    and not self._moving(self.reactor.monotonic()):
                self._settle_quietly()

    def _closed_loop_reseeded(self, motor):
        """The driver re-seeded the motor's angle from its encoder."""
        motor.ref = None
        motor.angle_error = None
        self._queue_closed_loop_reads()

    def _position_error_reset(self):
        # RESET_MOTOR_POSITION_ERROR (0x57) turns the drivers' current off
        # briefly, which re-seeds their angles.
        for motor in self.motors:
            if motor.source.closed_loop:
                self._closed_loop_reseeded(motor)
        self._update_status()

    def _saved_choice(self):
        variables = getattr(self.printer.lookup_object('save_variables',
                                                       None),
                            'allVariables', None) or {}
        value = variables.get(VARIABLE)
        if isinstance(value, str):
            return value.strip().lower() not in FALSE_WORDS
        return bool(value)

    def _save_choice(self, on):
        self.enabled = on
        if self.printer.lookup_object('save_variables', None) is None:
            return
        self.gcode.run_script_from_command(
            "SAVE_VARIABLE VARIABLE=%s VALUE=%d" % (VARIABLE, int(on)))

    def _load_profile(self):
        path = os.path.join(self.results_dir, PROFILE)
        self.profile, self.profile_tables, self.profile_error = None, {}, None
        if not os.path.exists(path):
            return
        try:
            profile = _read_json(path)
            self.profile_tables = _check_profile(profile)
            self.profile = profile
        except (OSError, ValueError) as e:
            self.profile_error = "The profile wasn't loaded (%s)." % (e,)
            self.last_error = self.profile_error
            logging.warning("vo_phase_correction: %s", self.profile_error)

    # ------------------------------------------------- what each motor gets
    def _diffs(self, motor):
        entry = self.profile_tables.get(motor.name)
        if entry is None:
            return None
        if (self.setup_held or self.suspended) \
                and motor.setup_diffs is not None:
            return motor.setup_diffs
        checked = self.settle_checked
        if checked is not None and motor.name in checked:
            return motor.setup_diffs
        motor.setup_diffs = fingerprint_diff(entry[0],
                                             motor.source.fingerprint())
        if checked is not None:
            checked.add(motor.name)
        return motor.setup_diffs

    def _check_setup(self):
        """Check driver setups afresh from here on: the printer is idle, or
        runs a command, outside any home."""
        self.setup_held = False

    def _why(self, motor):
        """Why the motor isn't corrected in normal use, or None."""
        if motor.name not in self.profile_tables:
            return "not calibrated"
        if self._diffs(motor):
            return "setup changed"
        if not self.enabled:
            return "off"
        if motor.lost:
            return "steps lost"
        if motor.ref is None:
            return "no angle"
        return None

    def _wanted(self, motor):
        """The tables the motor's filter should carry now, or None for no
        filter."""
        if self.session is not None:
            return self.session["tables"].get(motor.name)
        if self._why(motor) is not None:
            return None
        # As upstream, the configured harmonics' tables only.
        tables = self.profile_tables[motor.name][1]
        return {h: pair for h, pair in tables.items() if h in self.harmonics}

    def _speed_params(self, motor, tables):
        """Upstream's speed_params: (vmin, vfull, fade0, fade1, band) in
        motor mm/s."""
        period = motor.period()
        top = max([p[0] for pair in tables.values() for points in pair
                   for p in points] or [0.])
        return (F_MIN * period, F_FULL * period, FADE_START * top,
                FADE_END * top, F_BAND * period)

    # ------------------------------------------------- the step filters
    def _apply(self):
        """Bring each motor's filter in line with what it should carry. Call
        only with the toolhead idle; a change to an installed filter is made
        after flushing step generation."""
        if not self.available:
            return
        flushed = []

        def flush():
            if not flushed:
                self.toolhead.flush_step_generation()
                flushed.append(True)
        for motor in self.motors:
            tables = self._wanted(motor)
            if tables is None or motor.ref is None:
                if motor.installed:
                    motor.stepper.set_position_filter(None)
                    motor.stepper.set_max_error(None)
                    motor.installed = False
                continue
            if motor.filter is None:
                raw = self.lib.phase_shift_alloc()
                if raw == self.ffi.NULL:
                    raise self.printer.command_error(
                        "Phase correction ran out of memory.")
                motor.filter = self.ffi.gc(raw, self.lib.phase_shift_free)
                motor.pushed_tables = motor.pushed_params = None
                motor.pushed_mute = None
            period = motor.period()
            k = 2. * math.pi / period
            if motor.pushed_tables != (tables, k):
                if motor.installed:
                    flush()
                self._push_tables(motor, tables, k)
                motor.pushed_tables = (tables, k)
            mcu_pos, counter = motor.ref
            params = ((mcu_pos * motor.stepper.get_step_dist(),
                       2. * math.pi * counter / 1024.,
                       motor.source.dir_sign() * k)
                      + self._speed_params(motor, tables))
            if motor.pushed_params != params:
                if motor.installed:
                    flush()
                self.lib.phase_shift_set_params(motor.filter, *params)
                motor.pushed_params = params
            mute = 1 if self.homing_moves or self.suspended else 0
            if motor.pushed_mute != mute:
                if motor.installed:
                    flush()
                self._set_mute(motor, mute)
            if not motor.installed:
                motor.stepper.set_position_filter(motor.filter)
                motor.installed = True
                self._set_mute(motor, mute)

    def _set_mute(self, motor, mute):
        """Mute or unmute a filter, at a flushed standstill. A muted motor
        also gets Klipper's own step compression back, so its homing and
        probing steps are the ones it makes without phase correction."""
        self.lib.phase_shift_set_mute(motor.filter, mute)
        motor.pushed_mute = mute
        if motor.installed:
            motor.stepper.set_max_error(None if mute else CORRECTED_MAX_ERROR)

    def _push_tables(self, motor, tables, k):
        ffi, lib = self.ffi, self.lib
        harmonics = sorted(tables)
        ok = lib.phase_shift_set_harmonics(
            motor.filter, len(harmonics), ffi.new("int[]", harmonics)) == 0
        for slot, h in enumerate(harmonics):
            for d in (0, 1):
                points = tables[h][d]
                ok &= lib.phase_shift_set_table(
                    motor.filter, d, slot, len(points),
                    ffi.new("double[]", [p[0] for p in points] or [0.]),
                    ffi.new("double[]", [p[1] / k for p in points] or [0.]),
                    ffi.new("double[]", [p[2] for p in points] or [0.])) == 0
        if not ok:
            raise self.printer.command_error(
                "%s's correction is larger than Valve Oil's Klipper takes."
                % (motor.name,))

    def _announce(self):
        """Tell the console when a motor's correction stops for a reason
        the operator acts on."""
        for motor in self.motors:
            why = self._why(motor)
            unreadable = why == "no angle" and motor.angle_error is not None
            if (why, unreadable) == motor.reported:
                continue
            motor.reported = (why, unreadable)
            if unreadable:
                self._respond(
                    "Phase correction is off for %s because its angle"
                    " couldn't be read from its closed-loop driver (%s). It is"
                    " read again at the next home or motor enable."
                    % (motor.name, motor.angle_error))
            elif why == "setup changed":
                self._respond(
                    "Phase correction is off for %s because its driver setup"
                    " changed since calibration (%s). Recalibrate with"
                    " VO_PHASE_CORRECTION_CALIBRATE." % (
                        motor.name, ", ".join(self._diffs(motor))))
            elif why == "steps lost":
                self._respond(
                    "Phase correction is off for %s until the next home, since"
                    " its microstep counter no longer matches its steps."
                    % (motor.name,))

    def _settle(self):
        """Apply, announce and publish, at a safe point."""
        outer = self.settle_checked
        self.settle_checked = set()
        try:
            try:
                self._apply()
            finally:
                self._announce()
                self._update_status()
        finally:
            self.settle_checked = outer

    def _settle_quietly(self):
        """_settle from an event or timer, where an error would stop
        Klipper, so it is logged and shown in the status instead."""
        try:
            self._settle()
        except Exception as e:
            logging.exception("vo_phase_correction: applying the correction")
            self.last_error = str(e)
            self._update_status()

    # ------------------------------------------------- angle reads
    def _read(self, motor, home):
        """Read the motor's counter at standstill. A home starts its angle
        afresh; any other read is checked against the steps since the last
        one. Returns the read's problem or None."""
        if motor.source.closed_loop:
            return self._read_closed_loop(motor)
        try:
            read = motor.source.read()
        except Exception as e:
            logging.info("vo_phase_correction: reading %s's microstep counter"
                         " failed: %s", motor.name, e)
            motor.ref = None
            return "%s's microstep counter can't be read (%s)" % (
                motor.name, e)
        if home:
            if motor.ref is not None and not motor.lost \
                    and not motor.unconfirmed and not motor.agrees(read):
                logging.info("vo_phase_correction: %s's counter %d at %d"
                             " disagreed with its steps before this home",
                             motor.name, read[1], read[0])
            motor.lost = False
            motor.ref = read
            motor.unconfirmed = True
            return None
        if motor.lost:
            return "%s lost steps; home the printer" % (motor.name,)
        if motor.ref is None:
            motor.ref = read
            motor.unconfirmed = False
        elif motor.unconfirmed and motor.microsteps_off(read) <= 1.5:
            if read[0] == motor.ref[0]:
                # Not moved since its home: the read can't settle it yet.
                return None
            if not motor.agrees(read):
                logging.info("vo_phase_correction: %s's counter %d at %d"
                             " settles its home's %d at %d", motor.name,
                             read[1], read[0], motor.ref[1], motor.ref[0])
                motor.ref = read
            motor.unconfirmed = False
        elif not motor.agrees(read):
            logging.warning("vo_phase_correction: %s's counter %d at %d"
                            " disagrees with %d at %d; correction off"
                            " until the next home", motor.name, read[1],
                            read[0], motor.ref[1], motor.ref[0])
            motor.lost = True
            motor.ref = None
            motor.unconfirmed = False
            return "%s lost steps; home the printer" % (motor.name,)
        return None

    def _read_closed_loop(self, motor):
        """A closed-loop driver's angle replaces the last, as it only changes
        where the driver re-seeds it. Nothing between reads is checked against
        the steps."""
        if not self._powered(motor):
            # Off, the driver keeps re-seeding its angle; it is read once
            # the motor is on.
            motor.ref = None
            return "%s's motor is off" % (motor.name,)
        try:
            read = motor.source.read()
        except Exception as e:
            logging.info("vo_phase_correction: reading %s's closed-loop angle"
                         " failed: %s", motor.name, e)
            motor.ref = None
            motor.angle_error = str(e)
            return ("%s's angle can't be read from its closed-loop driver (%s)"
                    % (motor.name, e))
        motor.ref = read
        motor.angle_error = None
        motor.lost = motor.unconfirmed = False
        return None

    def _sync_mcu_position(self, stepper):
        # After a home. On a printer this comes from the endstop's home_wait,
        # before homing.py flushes step generation and before the other
        # motors of the move are synced, so only the counter is read here.
        # The filters change at homing:homing_move_end, after that flush.
        for motor in self.motors:
            if motor.stepper is stepper and motor.source.closed_loop:
                # A closed-loop driver re-seeds its angle as it homes, and
                # QIDI's homing switches its modes after this; it is read
                # once the G-code that homes ends.
                self._closed_loop_reseeded(motor)
                return
        if not self.ready or not self.available or self.session is not None:
            return
        for motor in self.motors:
            if motor.stepper is stepper:
                self._read(motor, home=True)
                if self.homing_moves:
                    self._update_status()
                else:
                    self._settle_quietly()
                return

    def _dir_changed(self, stepper):
        for motor in self.motors:
            if motor.stepper is stepper:
                motor.ref = None

    def _motor_enable(self, motor, is_enable):
        if motor.source.closed_loop:
            # Off, the driver re-seeds its angle from its encoder, so the
            # angle is lost at a disable and read after the enable. This can
            # run during step generation, so the filter comes off and the
            # read happens once the G-code running now ends.
            if not is_enable:
                motor.ref = None
                motor.angle_error = None
            self._queue_closed_loop_reads()
            return
        if not is_enable or not self.ready or self.session is not None:
            return
        # vo-actor: a motor enable; skips while print_stats is printing or
        # paused or a calibration session runs, takes the G-code lock, and
        # waits for moves.
        self.reactor.register_callback(
            lambda eventtime: self._enable_read(motor))

    def _enable_read(self, motor):
        # As tmc.py reads its phase at enable, this reads once the G-code
        # running now is done and the moves it queued have run.
        if self._printing():
            return
        with self.gcode.get_mutex():
            if self._printing() or self.session is not None:
                return
            self.toolhead.wait_moves()
            if self.settle_checked is not None:
                # A setup changed while this waited is checked afresh.
                self.settle_checked.clear()
            self._read(motor, home=False)
            if not self._busy(self.reactor.monotonic()):
                self._settle_quietly()

    def _idle_tick(self, eventtime):
        if self.session is not None or self.suspended \
                or self._busy(eventtime):
            return eventtime + IDLE_READ_SECONDS
        enable = self.printer.lookup_object('stepper_enable', None)
        read = False
        for motor in self.motors:
            # A closed-loop angle can't change at idle, and each read is
            # several frames on the drivers' bus.
            if motor.lost or not self.enabled or motor.source.closed_loop \
                    or motor.name not in self.profile_tables:
                continue
            try:
                powered = enable.lookup_enable(motor.name).is_motor_enabled()
            except Exception:
                powered = False
            if powered:
                self._read(motor, home=False)
                read = True
        # The reads let other code run; apply only if still idle.
        now = self.reactor.monotonic() if read else eventtime
        if not self._busy(now):
            self._check_setup()
            self._settle_quietly()
        return now + IDLE_READ_SECONDS

    def _printing(self):
        now = self.reactor.monotonic()
        stats = self.printer.lookup_object('print_stats', None)
        # print_stats' state, not its status, which also works out the
        # filament used.
        if stats is not None and stats.state in ('printing', 'paused'):
            return True
        pause = self.printer.lookup_object('pause_resume', None)
        return bool(pause is not None
                    and pause.get_status(now).get('is_paused'))

    def _busy(self, eventtime):
        if self.homing_moves or self._printing():
            return True
        idle = self.printer.lookup_object('idle_timeout', None)
        if idle is not None and idle.get_status(eventtime).get(
                'state') == 'Printing':
            return True
        return self._moving(eventtime)

    def _moving(self, eventtime):
        print_time, est_print_time, lookahead_empty = \
            self.toolhead.check_busy(eventtime)
        return not lookahead_empty or est_print_time < print_time

    # ------------------------------------------------- homing mute
    def _confirm_home_reads(self):
        """Before a homing or probing move, settle the home reads of
        corrected motors that have moved since, so a print that homes,
        then probes, starts from a settled angle. Once per home."""
        if not self.ready or not self.available or self.session is not None \
                or not self.enabled:
            return
        motors = [m for m in self.motors
                  if m.unconfirmed and m.ref is not None and not m.lost
                  and m.name in self.profile_tables
                  and m.stepper.get_mcu_position() != m.ref[0]]
        if not motors:
            return
        self.toolhead.wait_moves()
        for motor in motors:
            self._read(motor, home=False)

    def _homing_move_begin(self, hmove):
        if not self.homing_moves:
            self._confirm_home_reads()
            self.setup_held = True
        installed = [m for m in self.motors if m.installed]
        if installed and not self.homing_moves:
            # homing.py flushes after this event; the mute must start at a
            # flushed standstill.
            self.toolhead.flush_step_generation()
            for motor in installed:
                self._set_mute(motor, 1)
        self.homing_moves += 1

    def _homing_move_end(self, hmove):
        # Sent after homing.py's closing flush and set_position, so here the
        # filters take the angles the move's sync read, unmuted.
        self.homing_moves = max(0, self.homing_moves - 1)
        if not self.homing_moves:
            self._unmute()
            self._settle_quietly()

    def _command_error(self, *args):
        if self.homing_moves:
            self.homing_moves = 0
            self._unmute()

    def _unmute(self):
        muted = [m for m in self.motors if m.installed and m.pushed_mute]
        if not muted or self.suspended:
            return
        self.toolhead.flush_step_generation()
        for motor in muted:
            self._set_mute(motor, 0)

    # ------------------------------------------------ another tool's hold
    def suspend(self, owner):
        """Hold phase correction for another tool's measurement, such as
        vo_chopper_tuning's, which changes the drivers' setup while it runs.
        The filters are muted and the setup check keeps its answer from
        before until resume. Call at a standstill."""
        first = not self.suspended
        self.suspended.add(owner)
        if not first or not self.available:
            return
        for motor in self.motors:
            # The answer to keep, taken while the setup is still the
            # operator's.
            self._diffs(motor)
        unmuted = [m for m in self.motors if m.installed and not m.pushed_mute]
        if unmuted:
            self.toolhead.flush_step_generation()
            for motor in unmuted:
                self._set_mute(motor, 1)
        self._update_status()

    def resume(self, owner):
        """End owner's hold. The setup is checked afresh, and the filters go
        back on where it still matches, now if the toolhead stands still,
        else at the next idle check."""
        if owner not in self.suspended:
            return
        self.suspended.discard(owner)
        if self.suspended or not self.available:
            return
        self._check_setup()
        if self.settle_checked is not None:
            self.settle_checked.clear()
        if self._busy(self.reactor.monotonic()):
            return
        self._settle_quietly()

    # ------------------------------------------------------------ commands
    def _require_available(self, gcmd):
        if not self.available and self.recheck_drivers:
            self.driver_checks = DRIVER_CHECKS - 1
            self._check_drivers()
        if not self.available:
            raise gcmd.error(self.reason)

    def _require_idle(self, gcmd):
        if self._printing():
            raise gcmd.error("Phase correction can't change while a print is"
                             " running or paused.")
        self._require_no_session(gcmd)
        self._check_setup()

    def _require_no_session(self, gcmd):
        if self.session is not None:
            raise gcmd.error("A phase correction measurement is running.")

    def _fresh_reads(self, motors):
        """Read each motor's counter at a standstill; the problems found."""
        self.toolhead.wait_moves()
        problems = []
        for motor in motors:
            problem = self._read(motor, home=False)
            if problem is not None:
                problems.append(problem)
        return problems

    def _motor_lines(self):
        lines = []
        for motor in self.motors:
            why = self._why(motor)
            if why is None:
                lines.append("%s: corrected" % (motor.name,))
            elif why == "setup changed":
                lines.append("%s: not corrected, %s (%s); recalibrate" % (
                    motor.name, WHY_TEXT[why],
                    ", ".join(self._diffs(motor))))
            elif why == "no angle" and motor.angle_error is not None:
                lines.append("%s: not corrected, its angle couldn't be read"
                             " from its closed-loop driver (%s)" % (
                                 motor.name, motor.angle_error))
            else:
                lines.append("%s: not corrected, %s" % (motor.name,
                                                       WHY_TEXT[why]))
        return lines

    # ENABLE and DISABLE also run from a print's G-code, for a test print
    # that compares the two. Each waits for the toolhead to stop, so the
    # switch and the counter reads happen at a standstill, as at idle.
    def cmd_ENABLE(self, gcmd):
        self._require_available(gcmd)
        self._require_no_session(gcmd)
        if not self.profile_tables:
            raise gcmd.error("There's no calibration to switch on. Run"
                             " VO_PHASE_CORRECTION_CALIBRATE first.")
        self._fresh_reads([m for m in self.motors
                           if m.name in self.profile_tables and not m.lost])
        self._save_choice(True)
        self._settle()
        gcmd.respond_info("Phase correction is on.\n"
                          + "\n".join(self._motor_lines()))

    def cmd_DISABLE(self, gcmd):
        self._require_available(gcmd)
        self._require_no_session(gcmd)
        self.toolhead.wait_moves()
        self._save_choice(False)
        self._settle()
        gcmd.respond_info("Phase correction is off.")

    def cmd_RESTORE(self, gcmd):
        self._require_available(gcmd)
        self._require_idle(gcmd)
        path = os.path.join(self.results_dir, PROFILE)
        previous = os.path.join(self.results_dir, PREVIOUS_PROFILE)
        if not os.path.exists(previous):
            raise gcmd.error("There's no previous profile to restore.")
        try:
            with open(previous, "rb") as f:
                new = f.read()
            _check_profile(json.loads(new.decode("utf-8")))
            current = None
            if os.path.exists(path):
                with open(path, "rb") as f:
                    current = f.read()
            _write_atomic(path, new)
            if current is not None:
                _write_atomic(previous, current)
            else:
                os.remove(previous)
        except (OSError, ValueError) as e:
            raise gcmd.error("The previous profile wasn't restored (%s)."
                             % (e,))
        self._load_profile()
        self.toolhead.wait_moves()
        self._settle()
        gcmd.respond_info(
            "Restored the profile saved %s. VO_PHASE_CORRECTION_RESTORE again"
            " swaps back.\n%s" % ((self.profile or {}).get("saved") or "?",
                                  "\n".join(self._motor_lines())))

    def cmd_STOP(self, gcmd):
        if self.session is None:
            gcmd.respond_info("No phase correction measurement is running.")
            return
        self.stop_requested = True
        gcmd.respond_info("Phase correction stops after the current run.")

    def _handle_stop(self, web_request):
        running = self.session is not None
        if running:
            self.stop_requested = True
        web_request.send({"stopping": running})

    def cmd_STATUS(self, gcmd):
        self._require_available(gcmd)
        lines = ["Phase correction is %s." % ("on" if self.enabled
                                              else "off")]
        if self.profile is not None:
            lines.append("Profile saved %s." % (
                self.profile.get("saved") or "?",))
        elif self.profile_error:
            lines.append(self.profile_error)
        lines += self._motor_lines()
        gcmd.respond_info("\n".join(lines))

    def cmd_CALIBRATE(self, gcmd):
        self._measure(gcmd, "calibrate")

    def cmd_VERIFY(self, gcmd):
        self._measure(gcmd, "verify")

    # ------------------------------------------------------------ sessions
    def calibration_place(self, status):
        """(box, centre, height) of the printer's calibration area for the
        toolhead's status: the box every move stays in, the X/Y centre the
        strokes run through, and the Z they run at. vo_chopper_tuning's
        strokes use it too, so each printer states its area once. Raises
        SessionError."""
        box = self._box(status)
        center = self.center
        point = self._probe_point()
        if center is None:
            center = point[:2] if point is not None else [
                (status['axis_minimum'][i] + status['axis_maximum'][i]) / 2.
                for i in (0, 1)]
        if not self._inside(box, center):
            raise SessionError(
                "The calibration centre X%.1f Y%.1f is outside the"
                " calibration area X%.1f-%.1f Y%.1f-%.1f." % (
                    center[0], center[1], box[0][0], box[1][0], box[0][1],
                    box[1][1]))
        z = point[2] if point is not None else Z_HEIGHT
        if not status['axis_minimum'][2] <= z <= status['axis_maximum'][2]:
            raise SessionError("The calibration height Z%.1f is outside Z's"
                               " limits." % (z,))
        return box, [float(center[0]), float(center[1])], z

    def _box(self, status):
        lo = [status['axis_minimum'][i] + self.margin for i in (0, 1)]
        hi = [status['axis_maximum'][i] - self.margin for i in (0, 1)]
        if self.area is not None:
            lo = [max(lo[0], self.area[0]), max(lo[1], self.area[1])]
            hi = [min(hi[0], self.area[2]), min(hi[1], self.area[3])]
        return lo, hi

    @staticmethod
    def _inside(box, point):
        lo, hi = box
        return all(lo[i] - 1e-9 <= point[i] <= hi[i] + 1e-9 for i in (0, 1))

    def _speeds_param(self, gcmd):
        value = gcmd.get('SPEEDS', None)
        if value is None or not value.strip():
            return None
        try:
            speeds = [float(v) for v in value.split(',') if v.strip()]
        except ValueError:
            speeds = []
        if not speeds or len(speeds) > MAX_SPEEDS or not all(
                math.isfinite(v) and v > 0. for v in speeds):
            raise gcmd.error("SPEEDS must be up to %d motor speeds in mm/s,"
                             " separated by commas." % (MAX_SPEEDS,))
        return speeds

    def _motors_param(self, gcmd):
        name = gcmd.get('STEPPER', None)
        if name is None or not name.strip():
            return list(self.motors)
        for motor in self.motors:
            if motor.name == name.strip().lower():
                return [motor]
        raise gcmd.error("STEPPER must be one of %s."
                         % ", ".join(m.name for m in self.motors))

    def motor_vector(self, name, center, z):
        """Upstream's motor_vector: the toolhead's (x, y, z) displacement per
        mm of the stepper name with the kinematics' other motors still.
        vo_chopper_tuning's strokes use it too. Raises SessionError."""
        steppers = self.toolhead.get_kinematics().get_steppers()
        at = [center[0], center[1], z]
        rows, targets = [], []
        for s in steppers:
            p0 = s.calc_position_from_coord(at)
            row = []
            for i in range(3):
                q = list(at)
                q[i] += 1.
                row.append(s.calc_position_from_coord(q) - p0)
            if max(abs(r) for r in row) < 1e-12:
                continue
            rows.append(row)
            targets.append(1. if s.get_name() == name else 0.)
        # Least squares over the columns any motor moves, by the normal
        # equations; the check below refuses an inexact solution.
        cols = [i for i in range(3) if any(abs(r[i]) > 1e-12 for r in rows)]
        n = len(cols)
        a = [[sum(r[i] * r[j] for r in rows) for j in cols]
             + [sum(r[i] * t for r, t in zip(rows, targets))] for i in cols]
        for c in range(n):
            pivot = max(range(c, n), key=lambda r: abs(a[r][c]))
            if abs(a[pivot][c]) < 1e-12:
                raise SessionError("%s can't move on its own." % (name,))
            a[c], a[pivot] = a[pivot], a[c]
            for r in range(n):
                if r != c:
                    f = a[r][c] / a[c][c]
                    a[r] = [x - f * y for x, y in zip(a[r], a[c])]
        u = [0., 0., 0.]
        for c, i in enumerate(cols):
            u[i] = a[c][n] / a[c][c]
        for row, t in zip(rows, targets):
            if abs(sum(r * x for r, x in zip(row, u)) - t) > 1e-6:
                raise SessionError("%s can't move on its own with this"
                                   " kinematics." % (name,))
        if abs(u[2]) > 1e-6:
            raise SessionError("%s moves Z." % (name,))
        return [u[0], u[1], 0.]

    def _probe_point(self):
        tester = self.printer.lookup_object('resonance_tester', None)
        points = list(getattr(tester, 'probe_points', None) or [])
        if points and not all(v == -1 for v in points[0]):
            return list(points[0])
        return None

    def _accel_rate(self, gcmd):
        """The accelerometer's sample rate, recorded at standstill."""
        class Counter:
            n, first, last = 0, None, None

            def samples(self, name, values):
                count = len(values) // 4
                if count:
                    if self.first is None:
                        self.first = values[0]
                    self.last = values[4 * (count - 1)]
                    self.n += count
        counter = Counter()
        stream = accel_capture.Stream(self.printer, self.chip, counter)
        stream.start()
        try:
            stream.begin("rate")
            self.toolhead.dwell(RATE_SECONDS)
            stream.end()
            stream.finish(gcmd)
        except BaseException:
            stream.stop()
            raise
        if counter.n < RATE_MIN_SAMPLES or counter.last <= counter.first:
            raise gcmd.error("The accelerometer '%s' delivered too few"
                             " samples." % (self.chip_name,))
        return (counter.n - 1) / (counter.last - counter.first)

    def _measure(self, gcmd, mode):
        self._require_available(gcmd)
        self._require_idle(gcmd)
        motors = self._motors_param(gcmd)
        speeds = self._speeds_param(gcmd)
        repeats = 3
        max_speed, accel = self.max_speed, self.accel
        if mode == "calibrate":
            max_speed = gcmd.get_float('MAX_SPEED', self.max_speed, above=0.)
            accel = gcmd.get_float('ACCEL', self.accel, above=0.)
        else:
            repeats = gcmd.get_int('REPEATS', 3, minval=2, maxval=10)
        status = self.toolhead.get_status(self.reactor.monotonic())
        if not all(axis in status.get('homed_axes', '') for axis in 'xyz'):
            raise gcmd.error("Home X, Y and Z first.")
        if mode == "verify":
            for motor in motors:
                if motor.name not in self.profile_tables:
                    raise gcmd.error("%s isn't calibrated. Run"
                                     " VO_PHASE_CORRECTION_CALIBRATE first."
                                     % (motor.name,))
                diffs = self._diffs(motor)
                if diffs:
                    raise gcmd.error(
                        "%s's driver setup changed since calibration (%s)."
                        " Recalibrate first." % (motor.name,
                                                 ", ".join(diffs)))
        try:
            box, center, z = self.calibration_place(status)
            vectors = {m.name: self.motor_vector(m.name, center, z)
                       for m in motors}
        except SessionError as e:
            raise gcmd.error(str(e))
        problems = self._fresh_reads(motors)
        self._settle()
        if problems:
            raise gcmd.error("Phase correction can't measure because %s."
                             % "; ".join(problems))
        accel_rate = self._accel_rate(gcmd)
        stamp = time.strftime("%Y%m%d-%H%M%S")
        setup = {
            "format": SETUP_FORMAT, "version": VERSION, "mode": mode,
            "session": stamp, "results_dir": self.results_dir,
            "harmonics": list(self.harmonics),
            "motors": [{"name": m.name, "period_mm": m.period(),
                        "u": vectors[m.name],
                        "mcu": m.stepper.get_mcu().get_name(),
                        "fingerprint": m.source.fingerprint()}
                       for m in motors],
            "speeds": speeds, "max_speed": max_speed, "accel": accel,
            "max_velocity": status['max_velocity'],
            "max_accel": status['max_accel'],
            "accel_chip": self.chip_name, "accel_rate": accel_rate,
            "center": [float(center[0]), float(center[1])],
            "axis_minimum": list(status['axis_minimum'][:2]),
            "axis_maximum": list(status['axis_maximum'][:2]),
            "area": None if self.area is None else {
                "min": self.area[:2], "max": self.area[2:]},
            "margin": self.margin, "repeats": repeats, "seed": None,
            "profile": self.profile,
            "meta": {"software": self.printer.get_start_args().get(
                         'software_version'),
                     "kinematics": self._kinematics()},
        }
        self._run_session(gcmd, mode, setup, motors, box, center, z)

    def _kinematics(self):
        configfile = self.printer.lookup_object('configfile')
        raw = getattr(configfile, 'status_raw_config', None) or {}
        return str(raw.get('printer', {}).get('kinematics', ''))

    def _run_session(self, gcmd, mode, setup, motors, box, center, z):
        folder = os.path.join(self.session_root, setup["session"])
        self.stop_requested = False
        self.last_error = None
        self.session = {"mode": mode, "folder": folder, "box": box,
                        "center": center, "z": z, "run": 0, "tables": {},
                        "motors": {m.name: m for m in motors},
                        "max_velocity": setup["max_velocity"],
                        "max_accel": setup["max_accel"], "placed": False,
                        "limits": None}
        self.run_state = {"phase": "analyzing", "progress": None,
                          "message": "Starting"}
        self._update_status()
        finished = False
        try:
            os.makedirs(self.results_dir, exist_ok=True)
            shutil.rmtree(folder, ignore_errors=True)
            os.makedirs(folder)
            _write_atomic(os.path.join(folder, "setup.json"),
                          json.dumps(setup).encode())
            action = self._invoke(gcmd, ["start", folder])
            while True:
                self._take_progress(gcmd, action)
                if action["action"] == "fail":
                    raise gcmd.error("Phase correction failed. %s" % (
                        action.get("message") or "The analysis gave no"
                        " reason.",))
                if action["action"] == "done":
                    self._done(gcmd, action)
                    finished = True
                    break
                if self.stop_requested:
                    break
                capture = self._run(gcmd, action)
                if self.stop_requested:
                    break
                action = self._invoke(gcmd, ["next", folder, capture])
            if not finished:
                gcmd.respond_info("Phase correction stopped. The profile is"
                                  " unchanged.")
        except Exception as e:
            self.last_error = str(e)
            if isinstance(e, OSError):
                raise gcmd.error("Phase correction couldn't write its files"
                                 " (%s)." % (e,))
            raise
        finally:
            self._end_session()

    def _end_session(self):
        session = self.session
        try:
            self.toolhead.wait_moves()
        except Exception:
            logging.exception("vo_phase_correction: waiting for the moves")
        self.session = None
        try:
            self._apply()
        except Exception as e:
            logging.exception("vo_phase_correction: restoring the filters")
            self.last_error = self.last_error or str(e)
        if session["limits"] is not None:
            session["limits"].restore()
        shutil.rmtree(session["folder"], ignore_errors=True)
        self.stop_requested = False
        self.run_state = {"phase": None, "progress": None, "message": ""}
        self._announce()
        self._update_status()

    def _take_progress(self, gcmd, action):
        if not isinstance(action, dict) or action.get("action") not in (
                "run", "done", "fail"):
            raise gcmd.error("The analysis answered with no action.")
        messages = [str(m) for m in action.get("messages") or ()]
        if messages:
            gcmd.respond_info("\n".join(messages))
        progress = action.get("progress")
        if isinstance(progress, dict) and all(
                isinstance(progress.get(k), int) for k in ("done", "total")):
            self.run_state["progress"] = {"done": progress["done"],
                                          "total": progress["total"]}
        self._update_status()

    def _done(self, gcmd, action):
        if action.get("profile"):
            self._load_profile()
            if self.profile_error:
                raise gcmd.error(self.profile_error)
            self._save_choice(True)
        report = action.get("report")
        if report:
            self.last_report = os.path.relpath(
                report, self.config_dir).replace(os.sep, "/")
        lines = [str(line) for line in action.get("summary") or ()]
        if lines:
            gcmd.respond_info("\n".join(lines))
        self._prune()

    def _prune(self):
        try:
            names = os.listdir(self.results_dir)
        except OSError:
            return
        for prefix in REPORT_PREFIXES:
            reports = sorted(n for n in names if n.startswith(prefix)
                             and n.endswith(".json"))
            for name in reports[:-REPORTS_KEPT]:
                accel_capture.remove(os.path.join(self.results_dir, name))

    def _invoke(self, gcmd, args):
        """Run vo-services phase-correction ARGS and return its action."""
        folder = self.session["folder"]
        out_path = os.path.join(folder, ".out")
        err_path = os.path.join(folder, ".err")
        argv = [self.analyzer, "phase-correction"] + args
        self.run_state.update(phase="analyzing", message="Analyzing")
        self._update_status()
        try:
            with open(out_path, "wb") as out, open(err_path, "wb") as err:
                proc = self.popen(argv, stdin=subprocess.DEVNULL, stdout=out,
                                  stderr=err, close_fds=True)
        except OSError as e:
            raise gcmd.error("Valve Oil's analysis program couldn't start"
                             " (%s)." % (e,))
        deadline = self.reactor.monotonic() + self.timeout
        while proc.poll() is None:
            now = self.reactor.monotonic()
            if now >= deadline:
                proc.kill()
                proc.wait()
                raise gcmd.error("The analysis didn't finish within %.0f s."
                                 % (self.timeout,))
            self.reactor.pause(now + POLL_SECONDS)

        def last_line(path):
            try:
                with open(path, "rb") as f:
                    lines = [line.strip() for line in f.read().decode(
                        "utf-8", "replace").splitlines() if line.strip()]
            except OSError:
                return ""
            return lines[-1] if lines else ""
        if proc.returncode != 0:
            message = last_line(err_path)
            raise gcmd.error("The analysis failed%s" % (
                ". " + message if message else "."))
        try:
            action = json.loads(last_line(out_path))
        except ValueError:
            action = None
        if not isinstance(action, dict):
            raise gcmd.error("The analysis answered with no action.")
        return action

    def _point(self, gcmd, value, name):
        if not (isinstance(value, list) and len(value) == 2
                and all(_finite(v) for v in value)):
            raise gcmd.error("The analysis asked for a run with a bad %s."
                             % (name,))
        return [float(v) for v in value]

    def _number(self, gcmd, action, name, low=0., high=None):
        value = action.get(name)
        if not _finite(value) or value <= low or (
                high is not None and value > high):
            raise gcmd.error("The analysis asked for a run with a bad %s."
                             % (name,))
        return float(value)

    def _check_run(self, gcmd, action):
        """The run the analysis asked for, checked before anything moves."""
        session = self.session
        motor = session["motors"].get(action.get("motor"))
        if motor is None:
            raise gcmd.error("The analysis asked for a run of a motor not"
                             " being measured.")
        run = action.get("run")
        if not isinstance(run, int) or run <= session["run"]:
            raise gcmd.error("The analysis asked for a run out of order.")
        if action.get("dir") not in (1, -1):
            raise gcmd.error("The analysis asked for a run with a bad dir.")
        speed = self._number(gcmd, action, "speed")
        head_speed = self._number(gcmd, action, "toolhead_speed",
                                  high=session["max_velocity"])
        accel = self._number(gcmd, action, "accel",
                             high=session["max_accel"])
        start = self._point(gcmd, action.get("start"), "start")
        end = self._point(gcmd, action.get("end"), "end")
        cruise = action.get("cruise")
        settle = action.get("settle")
        if not (isinstance(cruise, list) and len(cruise) == 2
                and all(_finite(c) for c in cruise)
                and 0. <= cruise[0] < cruise[1]):
            raise gcmd.error("The analysis asked for a run with a bad"
                             " cruise.")
        if not (isinstance(settle, list) and len(settle) == 3
                and all(_finite(s) and 0. <= s <= 5. for s in settle)):
            raise gcmd.error("The analysis asked for a run with a bad"
                             " settle.")
        for point in (start, end):
            if not self._inside(session["box"], point):
                lo, hi = session["box"]
                raise gcmd.error(
                    "The analysis asked for a move to X%.2f Y%.2f, outside"
                    " the calibration area X%.1f-%.1f Y%.1f-%.1f." % (
                        point[0], point[1], lo[0], hi[0], lo[1], hi[1]))
        z = session["z"]
        moved = (motor.stepper.calc_position_from_coord(end + [z])
                 - motor.stepper.calc_position_from_coord(start + [z]))
        length = math.hypot(end[0] - start[0], end[1] - start[1])
        if not length or (moved > 0.) != (action["dir"] > 0) or abs(
                head_speed * abs(moved) / length - speed) > 1e-3 * speed:
            raise gcmd.error("The analysis asked for a stroke that doesn't"
                             " move %s at %g mm/s." % (motor.name, speed))
        tables = action.get("tables")
        wanted = {}
        if tables is not None:
            if not isinstance(tables, dict):
                raise gcmd.error("The analysis asked for bad tables.")
            for name, layout in tables.items():
                if name not in session["motors"]:
                    raise gcmd.error("The analysis asked for tables on a"
                                     " motor not being measured.")
                try:
                    wanted[name] = _check_tables(layout, name)
                except ValueError as e:
                    raise gcmd.error("The analysis asked for bad tables (%s)."
                                     % (e,))
        return motor, start, end, speed, head_speed, accel, cruise, settle, \
            wanted

    def _tx_bytes(self, motor):
        try:
            _, text = motor.stepper.get_mcu().stats(self.reactor.monotonic())
            match = re.search(r"\bbytes_write=(\d+)", text)
            return int(match.group(1)) if match else None
        except Exception:
            return None

    def _run(self, gcmd, action):
        """Make one run: check it, apply its tables, travel, record the
        stroke. Returns the capture's path."""
        (motor, start, end, speed, head_speed, accel, cruise, settle,
         tables) = self._check_run(gcmd, action)
        session = self.session
        toolhead = self.toolhead
        session["run"] = action["run"]
        self.run_state.update(phase="moving", message="%s at %g mm/s, %s" % (
            motor.name, speed, "+" if action["dir"] > 0 else "-"))
        self._update_status()
        toolhead.wait_moves()
        if session["limits"] is None:
            session["limits"] = accel_capture.Limits(
                self.printer, True, "vo_phase_correction")
        session["tables"] = tables
        self._apply()
        session["limits"].set(accel)
        if not session["placed"]:
            # To the calibration height, then to the centre, which is inside
            # the area, before any stroke. From behind the area the toolhead
            # first moves straight forward into it, so a printer whose rear
            # windows narrow X keeps it inside the window it is in.
            toolhead.manual_move([None, None, session["z"]], Z_SPEED)
            rear = session["box"][1][1]
            if toolhead.get_position()[1] > rear:
                toolhead.manual_move([None, rear, None], min(
                    TRAVEL_SPEED, session["max_velocity"]))
            toolhead.manual_move(list(session["center"]) + [None],
                                 TRAVEL_SPEED)
            session["placed"] = True
        position = toolhead.get_position()
        if math.hypot(position[0] - start[0],
                      position[1] - start[1]) > 1e-6:
            toolhead.manual_move(start + [None],
                                 min(TRAVEL_SPEED, session["max_velocity"]))
        toolhead.dwell(settle[0])
        toolhead.wait_moves()
        start_pos = motor.position()
        path = os.path.join(session["folder"],
                            "run-%d.vopc" % (action["run"],))
        capture = accel_capture.SpooledCapture(
            path, "phase_correction", CAPTURE_FORMAT, VERSION)
        stream = accel_capture.Stream(self.printer, self.chip, capture)
        stream.start()
        try:
            stream.begin("run")
            toolhead.dwell(settle[1])
            stroke_time = toolhead.get_last_move_time()
            tx_before = self._tx_bytes(motor)
            toolhead.manual_move(end + [None], head_speed)
            toolhead.dwell(settle[2])
            stream.end()
            stream.finish(gcmd)
        except BaseException:
            stream.stop()
            capture.discard()
            raise
        tx_after = self._tx_bytes(motor)
        # The commanded trajectory runs from rest at the stroke's start to
        # the cruise speed at cruise[0], with input shaping off.
        k = motor.source.dir_sign() * 2. * math.pi / motor.period()
        angle0 = motor.angle_at(start_pos + action["dir"] * speed
                                * cruise[0] / 2.)
        capture.finish({
            "run": action["run"], "motor": motor.name, "speed": speed,
            "dir": action["dir"],
            "cruise": [stroke_time + cruise[0], stroke_time + cruise[1]],
            "angle0": angle0, "angle_rate": k * action["dir"] * speed,
            "tx_bytes": (tx_after - tx_before
                         if tx_before is not None and tx_after is not None
                         else None)})
        return path


def load_config(config):
    return PhaseCorrection(config)
