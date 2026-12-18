# Chopper tuning for Valve Oil. It tunes each X/Y Trinamic driver's chopper
# registers (TBL, TOFF, HSTRT, HEND and, where the driver has it, TPFD) for
# the least toolhead vibration at the motor's resonance speed.
#
# The method is chopper-autotune's (anton-vinogradov/chopper-autotune,
# commit b569440cba6c5b975436d9fe27467b4ab4621a7b, MIT). Its planning and
# scoring run in vo-services chopper-tuning, a separate low-priority process
# waited for with reactor pauses, as phase correction's analysis does
# (rust/vo-services/src/chopper_tuning/README.md). Klipper writes the
# registers, makes each run and records it batch by batch to a capture file
# (vo_accel_capture). It loads no numpy and keeps no samples.
#
# How it differs from upstream:
#
# - Each stroke is a single-motor toolhead move through the calibration
#   centre with the other motor holding, checked against the axis limits and
#   the calibration area in [vo_phase_correction] before it is queued. The
#   printer stays homed, and nothing homes on candidate registers.
# - Registers are set in the driver's field cache and CHOPCONF is sent once
#   per change, as SET_TMC_FIELD sends it, only at a standstill and never
#   with TOFF 0. One finally puts every motor's registers back, or leaves the
#   saved ones.
# - A result is saved to printer.cfg's SAVE_CONFIG block as the drivers'
#   driver_TBL... options with SAVE_CONFIG RESTART=0, without a restart.
# - X/Y sensorless homing moves run on the driver's stock registers, and the
#   registers in use go back after each one.
#
# Results are in the config folder's vo_chopper_tuning folder, which Valve Oil
# UI reads. See docs/tools.md.
#
# This file may be distributed under the terms of the GNU GPLv3 license.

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
OWNER = "vo_chopper_tuning"
RESULTS_FOLDER = "vo_chopper_tuning"
# Outside the config folder, which Moonraker serves.
SESSION_FOLDER = "~/.cache/valve-oil/chopper-tuning"
SETUP_FORMAT = "vo-chopper-tuning-setup"
CAPTURE_FORMAT = "vo-chopper-tuning-capture"
REGISTERS_FORMAT = "vo-chopper-tuning-registers"
VERSION = 1
REGISTERS_FILE = "registers.json"
REPORT_PREFIXES = ("tune-", "verify-")
REPORTS_KEPT = 10
STEPPERS = ("stepper_x", "stepper_y")
POLL_SECONDS = .2
TRAVEL_SPEED = 150.
Z_SPEED = 10.
# A standstill recording that measures the accelerometer's sample rate.
RATE_SECONDS = 1.
RATE_MIN_SAMPLES = 50
# The longest still capture a run may ask for.
MAX_DWELL = 30.
# Drivers Klipper has chopper registers for, by their config section prefix.
TMC_DRIVERS = ("tmc2240", "tmc5160", "tmc2209", "tmc2208", "tmc2130",
               "tmc2660")
# The chopper registers, in upstream's order. They all live in CHOPCONF.
FIELDS = ("tbl", "toff", "hstrt", "hend", "tpfd")
NEEDED = ("tbl", "toff", "hstrt", "hend")
# Klipper's default for each register, as its driver module sets it from the
# config.
DEFAULT_RE = re.compile(r'set_config_field\(\s*config\s*,\s*"(%s)"\s*,\s*'
                        r'(\d+)\s*\)' % "|".join(FIELDS))
# Upstream's thermal guard: any of these flags the driver has, or a die
# temperature of 100 C or more, stops the session.
THERMAL_FLAGS = ("otpw", "ot", "t120", "t143", "t150", "t157")
HOT_C = 100.
FINGERPRINT_FIELDS = ("chm", "slope_control")
STATES = ("stock", "tuned", "kept", "changed")


class SessionError(Exception):
    pass


def _finite(x):
    return isinstance(x, (int, float)) and not isinstance(x, bool) \
        and math.isfinite(x)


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


def klipper_defaults(tmc):
    """Klipper's default chopper registers for a driver object, read from its
    driver module's source ({} when it can't be read)."""
    module = sys.modules.get(type(tmc).__module__)
    path = getattr(module, "__file__", None)
    try:
        with open(path, "r", encoding="utf-8") as f:
            text = f.read()
    except (OSError, TypeError):
        return {}
    return {name: int(value) for name, value in DEFAULT_RE.findall(text)}


def describe(registers):
    return ", ".join("%s %d" % (f.upper(), registers[f]) for f in FIELDS
                     if f in registers)


class Motor:
    """An X/Y stepper and its Trinamic driver."""
    def __init__(self, name, stepper, tmc, driver, stock, endstop):
        self.name = name
        self.stepper = stepper
        self.tmc = tmc
        self.driver = driver
        self.fields = tmc.fields
        self.mcu_tmc = tmc.mcu_tmc
        # Klipper's TMCCommandHelper, whose get_status the driver object
        # shares.
        self.helper = getattr(getattr(tmc, "get_status", None), "__self__",
                              None)
        self.names = tuple(f for f in FIELDS
                           if self.fields.lookup_register(f) is not None)
        self.stock = {f: stock[f] for f in self.names}
        # The TMC virtual endstop it homes on, or None.
        self.endstop = endstop

    def has(self, field):
        return self.fields.lookup_register(field, None) is not None

    def live(self):
        """The chopper registers in Klipper's register cache, which Klipper
        sends the driver at every enable."""
        regs = {f: int(self.fields.get_field(f)) for f in self.names}
        # Without an enable pin Klipper disables the driver with TOFF 0 and
        # keeps the configured value in its command helper.
        toff = getattr(self.helper, "toff", None)
        if regs.get("toff") == 0 and toff:
            regs["toff"] = int(toff)
        return regs

    def maximum(self, field):
        reg = self.fields.lookup_register(field)
        mask = self.fields.all_fields[reg][field]
        return mask >> ((mask & -mask).bit_length() - 1)

    def check(self, registers):
        """registers as this driver's full set, or a reason it isn't one."""
        if not isinstance(registers, dict) or set(registers) != set(
                self.names):
            return None, "%s's registers must be %s" % (
                self.name, ", ".join(f.upper() for f in self.names))
        out = {}
        for field in self.names:
            value = registers[field]
            if not isinstance(value, int) or isinstance(value, bool) \
                    or not 0 <= value <= self.maximum(field):
                return None, "%s's %s %r is outside the driver's range" % (
                    self.name, field.upper(), value)
            out[field] = value
        if out["toff"] == 0:
            return None, "TOFF 0 would switch %s's driver off" % (self.name,)
        return out, None

    def write(self, registers, print_time):
        """Set the fields that differ in Klipper's register cache and send
        each register that changed once, as SET_TMC_FIELD sends one. All the
        chopper fields are in CHOPCONF, so the driver goes from the old set
        to the new one in one write. Returns the fields changed."""
        if registers.get("toff") == 0:
            raise ValueError("TOFF 0 would switch %s's driver off"
                             % (self.name,))
        live = self.live()
        written = []
        changed = {}
        toff = getattr(self.helper, "toff", None)
        for field in self.names:
            value = registers[field]
            if value == live[field]:
                continue
            written.append(field)
            if field == "toff" and toff is not None:
                # Klipper's virtual enable keeps TOFF here and sets it at the
                # next enable, and a disabled driver stays off.
                self.helper.toff = value
                if not self.fields.get_field("toff"):
                    continue
            reg = self.fields.lookup_register(field)
            changed[reg] = self.fields.set_field(field, value)
        for reg, val in changed.items():
            self.mcu_tmc.set_register(reg, val, print_time)
        return written

    def read_back(self):
        """The chopper registers the driver holds: read from it where Klipper
        can read the register, else Klipper's cache."""
        readable = getattr(self.helper, "read_registers", None) or ()
        out = {}
        for field in self.names:
            reg = self.fields.lookup_register(field)
            if reg in readable:
                value = self.mcu_tmc.get_register(reg)
                out[field] = int(self.fields.get_field(field, value, reg))
            else:
                out[field] = int(self.fields.get_field(field))
        return out

    def thermal(self):
        """{"temperature": C or None, "flags": [...]} read from the driver."""
        flags = []
        for reg, names in self.fields.all_fields.items():
            have = [f for f in THERMAL_FLAGS if f in names]
            if not have or reg not in (getattr(self.helper, "read_registers",
                                               None) or (reg,)):
                continue
            value = self.mcu_tmc.get_register(reg)
            flags += [f for f in have if self.fields.get_field(f, value, reg)]
            break
        temperature = None
        reg = self.fields.lookup_register("adc_temp", None)
        convert = getattr(getattr(self.helper, "echeck_helper", None),
                          "temp_from_adc", None)
        if reg is not None and convert is not None:
            adc = self.fields.get_field("adc_temp",
                                        self.mcu_tmc.get_register(reg), reg)
            temperature = round(float(convert(adc)), 1)
        return {"temperature": temperature, "flags": flags}

    def fingerprint(self):
        """The motor's setup a tune is tied to, without the chopper
        registers."""
        get = self.fields.get_field
        fp = {"driver": self.driver}
        try:
            fp["run_current"] = round(
                float(self.tmc.get_status(None)["run_current"]), 3)
        except (KeyError, TypeError, ValueError):
            pass
        if self.has("mres"):
            fp["microsteps"] = 256 >> get("mres")
        if self.has("intpol"):
            fp["interpolate"] = bool(get("intpol"))
        for field in FINGERPRINT_FIELDS:
            if self.has(field):
                fp[field] = int(get(field))
        try:
            fp["rotation_distance"] = round(
                float(self.stepper.get_rotation_distance()[0]), 6)
        except (AttributeError, TypeError, ValueError):
            pass
        return fp


class ChopperTuning:
    def __init__(self, config):
        self.printer = printer = config.get_printer()
        self.reactor = printer.get_reactor()
        self.gcode = printer.lookup_object('gcode')
        self.analyzer = config.get('analyzer', ANALYZER)
        self.timeout = config.getfloat('timeout', 300., above=0.)
        self.session_root = os.path.expanduser(
            config.get('session_folder', SESSION_FOLDER))
        config_file = printer.get_start_args().get('config_file', '')
        self.config_dir = os.path.dirname(os.path.abspath(config_file))
        self.results_dir = os.path.join(self.config_dir, RESULTS_FOLDER)
        self.popen = subprocess.Popen
        self.toolhead = None
        self.phase = None
        self.motors = []
        # The X/Y motors homes put on the stock registers, found even where
        # there's no accelerometer, since registers saved earlier stay in
        # printer.cfg.
        self.home_motors = []
        self.chip_name = self.chip = None
        self.ready = False
        # False where X or Y has no Trinamic driver or there's no
        # accelerometer. Valve Oil UI then shows no Chopper tuning.
        self.supported = True
        self.reason = "Klipper hasn't started yet."
        self.results = {}
        self.session = None
        self.stop_requested = False
        # Each motor's registers from before the sensorless homing move now
        # running put the stock ones in, by name.
        self.homing = {}
        self.run_state = {"phase": None, "stage": None, "motor": None,
                          "progress": None, "message": ""}
        self.last_report = None
        self.last_error = None
        printer.register_event_handler("klippy:connect", self._connect)
        printer.register_event_handler("klippy:ready", self._ready)
        # vo-actor: a sensorless X/Y homing move, which homing.py runs with
        # the toolhead's moves flushed; writes the stock registers only to a
        # motor whose registers differ from them, timed after the moves queued
        # before the home.
        printer.register_event_handler("homing:homing_move_begin",
                                       self._homing_move_begin)
        # vo-actor: the end of that homing move, after homing.py's closing
        # flush, failed or not; writes back only what the begin replaced.
        printer.register_event_handler("homing:homing_move_end",
                                       self._homing_move_end)
        # vo-actor: a command that failed; writes back only registers a
        # homing move that never reached its end left on stock.
        printer.register_event_handler("gcode:command_error",
                                       self._command_error)
        printer.lookup_object('webhooks').register_endpoint(
            "vo_chopper_tuning/stop", self._handle_stop)
        for name, handler, desc in (
                ("VO_CHOPPER_TUNING_CALIBRATE", self.cmd_CALIBRATE,
                 "Tune the X/Y drivers' chopper registers and save a better"
                 " set"),
                ("VO_CHOPPER_TUNING_VERIFY", self.cmd_VERIFY,
                 "Measure the saved chopper registers against the previous"
                 " ones"),
                ("VO_CHOPPER_TUNING_RESTORE", self.cmd_RESTORE,
                 "Put back the chopper registers from before the last save,"
                 " or with STOCK=1 the stock ones"),
                ("VO_CHOPPER_TUNING_STOP", self.cmd_STOP,
                 "Stop chopper tuning after the current run"),
                ("VO_CHOPPER_TUNING_STATUS", self.cmd_STATUS,
                 "Report each X/Y motor's chopper registers")):
            self.gcode.register_command(name, handler, desc=desc)

    # ------------------------------------------------------------ status
    def get_status(self, eventtime):
        progress = self.run_state["progress"]
        available = self._available()
        return {
            "supported": self.supported,
            "available": available,
            "reason": None if available else self._reason(),
            "phase": self.run_state["phase"],
            "stage": self.run_state["stage"],
            "motor": self.run_state["motor"],
            "progress": dict(progress) if progress else None,
            "message": self.run_state["message"],
            "motors": {m.name: {"state": self._state(m),
                                "registers": m.live()}
                       for m in self.motors},
            "last_report": self.last_report,
            "last_error": self.last_error,
        }

    def _state(self, motor, live=None):
        live = motor.live() if live is None else live
        entry = self.results.get(motor.name) or {}
        saved = entry.get("saved") or {}
        if saved.get("registers") == live:
            return "tuned"
        kept = entry.get("kept") or {}
        if kept.get("registers") == live \
                and kept.get("fingerprint") == motor.fingerprint():
            return "kept"
        if live == motor.stock:
            return "stock"
        return "changed"

    def _respond(self, text):
        try:
            self.gcode.respond_info(text)
        except Exception:
            logging.exception("vo_chopper_tuning: respond failed")

    # ------------------------------------------------------------- setup
    def _connect(self):
        self.toolhead = self.printer.lookup_object('toolhead')
        self.phase = self.printer.lookup_object('vo_phase_correction', None)
        try:
            self._find_hardware()
        except SessionError as e:
            self.supported = False
            self.reason = str(e)
            self.motors = []
            logging.info("vo_chopper_tuning: unsupported, %s", self.reason)
        else:
            self.reason = None

    def _find_hardware(self):
        kin = self.toolhead.get_kinematics()
        steppers = {s.get_name(): s for s in kin.get_steppers()}
        pins = self.printer.lookup_object('pins', None)
        chips = getattr(pins, 'chips', None) or {}
        motors = []
        for name in STEPPERS:
            stepper = steppers.get(name)
            found = None
            for driver in TMC_DRIVERS:
                tmc = self.printer.lookup_object("%s %s" % (driver, name),
                                                 None)
                if tmc is not None:
                    found = (driver, tmc)
                    break
            fields = getattr(found[1], "fields", None) if found else None
            if stepper is None or fields is None \
                    or not hasattr(found[1], "mcu_tmc") or any(
                        fields.lookup_register(f, None) is None
                        for f in NEEDED):
                raise SessionError(
                    "%s has no Trinamic driver with chopper registers, so"
                    " chopper tuning can't run on this printer." % (name,))
            driver, tmc = found
            stock = klipper_defaults(tmc)
            if any(f not in stock for f in FIELDS
                   if fields.lookup_register(f, None) is not None):
                raise SessionError(
                    "Klipper's stock chopper registers for %s's %s couldn't be"
                    " read." % (name, driver.upper()))
            chip = chips.get("%s_%s" % (driver, name))
            motors.append(Motor(name, stepper, tmc, driver, stock,
                                getattr(chip, "mcu_endstop", None)))
        self.home_motors = motors
        self.chip_name, self.chip = self._find_chip()
        if self.chip is None:
            raise SessionError("Chopper tuning needs a toolhead accelerometer"
                               " in [resonance_tester].")
        self.motors = motors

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
        self._load_results()

    def _load_results(self):
        path = os.path.join(self.results_dir, REGISTERS_FILE)
        self.results = {}
        if not os.path.exists(path):
            return
        try:
            data = _read_json(path)
            motors = data.get("motors") if isinstance(data, dict) else None
            if not isinstance(motors, dict):
                raise ValueError("it has no motors")
            self.results = {name: entry for name, entry in motors.items()
                            if isinstance(entry, dict)}
        except (OSError, ValueError) as e:
            self.last_error = "%s wasn't read (%s)." % (REGISTERS_FILE, e)
            logging.warning("vo_chopper_tuning: %s", self.last_error)

    def _save_results(self):
        os.makedirs(self.results_dir, exist_ok=True)
        data = {"format": REGISTERS_FORMAT, "version": VERSION,
                "motors": self.results}
        _write_atomic(os.path.join(self.results_dir, REGISTERS_FILE),
                      json.dumps(data, indent=1, sort_keys=True).encode())

    # ------------------------------------------------------ availability
    def _conflict(self):
        """Why another tool rules chopper tuning out, or None."""
        configfile = self.printer.lookup_object('configfile', None)
        raw = getattr(configfile, 'status_raw_config', None) or {}
        for name in STEPPERS:
            section = "autotune_tmc " + name
            if section in raw or self.printer.lookup_object(
                    section, None) is not None:
                return ("[%s] sets %s's chopper registers at every start, so"
                        " chopper tuning can't run beside it. Remove that"
                        " section to use chopper tuning." % (section, name))
        handlers = getattr(self.gcode, "ready_gcode_handlers", None) or {}
        if "CHOPPER_TUNE" in handlers or self.printer.lookup_object(
                "gcode_macro CHOPPER_TUNE", None) is not None:
            return ("chopper-autotune's CHOPPER_TUNE is loaded from its"
                    " include, and it sets the same registers. Remove its"
                    " include from printer.cfg to use chopper tuning.")
        if self.printer.lookup_object('vo_phase_correction', None) is None:
            return ("Chopper tuning needs [vo_phase_correction], whose"
                    " calibration area its moves stay in.")
        if self.printer.lookup_object('vo_background_save_config',
                                      None) is None:
            return ("Chopper tuning needs Valve Oil's SAVE_CONFIG RESTART=0"
                    " to save without restarting Klipper.")
        return None

    def _reason(self):
        if not self.supported:
            return self.reason
        if not self.ready:
            return "Klipper hasn't started yet."
        return self._conflict()

    def _available(self):
        return self._reason() is None

    def _require_available(self, gcmd):
        reason = self._reason()
        if reason is not None:
            raise gcmd.error(reason)

    def _printing(self):
        stats = self.printer.lookup_object('print_stats', None)
        # print_stats' state, not its status, which also works out the
        # filament used.
        if stats is not None and stats.state in ('printing', 'paused'):
            return True
        pause = self.printer.lookup_object('pause_resume', None)
        return bool(pause is not None and pause.get_status(
            self.reactor.monotonic()).get('is_paused'))

    def _require_idle(self, gcmd):
        if self._printing():
            raise gcmd.error("Chopper tuning can't run while a print is"
                             " running or paused.")
        if self.session is not None:
            raise gcmd.error("A chopper tuning session is running.")
        if getattr(self.phase, "session", None) is not None:
            raise gcmd.error("A phase correction measurement is running.")
        shaketune = self.printer.lookup_object('vo_shaketune', None)
        status = getattr(shaketune, "status", None) or {}
        if status.get("active") or getattr(shaketune, "hold",
                                           None) is not None:
            raise gcmd.error("A Shake&Tune test is running.")

    def _require_homed(self, gcmd, status):
        macro = self.printer.lookup_object("gcode_macro _vo_printer", None)
        # A stopped home leaves made-up positions that Klipper still counts
        # as homed.
        unknown = getattr(macro, "variables", {}).get(
            "homing_positions_unknown")
        if not all(axis in status.get('homed_axes', '') for axis in 'xyz') \
                or unknown:
            raise gcmd.error("Home X, Y and Z first.")

    # ------------------------------------------------- homing on stock
    def _sensorless(self, hmove):
        """The motors a homing move drives on a TMC virtual endstop."""
        get = getattr(hmove, "get_mcu_endstops", None)
        if get is None or not self.home_motors:
            return []
        endstops = [m.endstop for m in self.home_motors
                    if m.endstop is not None]
        names = set()
        for endstop in get():
            if any(endstop is e for e in endstops):
                names.update(s.get_name() for s in endstop.get_steppers())
        return [m for m in self.home_motors if m.name in names]

    def _homing_move_begin(self, hmove):
        motors = [m for m in self._sensorless(hmove)
                  if m.name not in self.homing and m.live() != m.stock]
        if not motors:
            return
        # Timed after the moves queued before the home, so the driver
        # changes at a standstill and before the homing move's steps.
        print_time = self.toolhead.get_last_move_time()
        for motor in motors:
            self.homing[motor.name] = motor.live()
            try:
                motor.write(motor.stock, print_time)
            except Exception:
                self._restore_after_home()
                raise
        logging.info("vo_chopper_tuning: homing %s on the stock registers",
                     ", ".join(m.name for m in motors))

    def _homing_move_end(self, hmove):
        self._restore_after_home()

    def _command_error(self, *args):
        if self.homing:
            try:
                self._restore_after_home()
            except Exception:
                logging.exception("vo_chopper_tuning: restoring the"
                                  " registers after a failed home")

    def _restore_after_home(self):
        held, self.homing = self.homing, {}
        if not held:
            return
        print_time = self.toolhead.get_last_move_time()
        errors = []
        for motor in self.home_motors:
            if motor.name in held:
                try:
                    motor.write(held[motor.name], print_time)
                except Exception as e:
                    errors.append(e)
        if errors:
            raise errors[0]

    # ------------------------------------------------------------ commands
    def _motors_param(self, gcmd):
        name = gcmd.get('STEPPER', None)
        if name is None or not name.strip():
            return list(self.motors)
        for motor in self.motors:
            if motor.name == name.strip().lower():
                return [motor]
        raise gcmd.error("STEPPER must be one of %s."
                         % ", ".join(m.name for m in self.motors))

    def _motor_lines(self):
        lines = []
        for motor in self.motors:
            live = motor.live()
            lines.append("%s (%s): %s, %s" % (
                motor.name, motor.driver.upper(), self._state(motor, live),
                describe(live)))
        return lines

    def cmd_STATUS(self, gcmd):
        self._require_available(gcmd)
        lines = self._motor_lines()
        if self.session is not None:
            lines.append("Running: %s." % (self.run_state["message"]
                                           or self.session["mode"],))
        gcmd.respond_info("\n".join(lines))

    def cmd_STOP(self, gcmd):
        if self.session is None:
            gcmd.respond_info("No chopper tuning is running.")
            return
        self.stop_requested = True
        gcmd.respond_info("Chopper tuning stops after the current run.")

    def _handle_stop(self, web_request):
        running = self.session is not None
        if running:
            self.stop_requested = True
        web_request.send({"stopping": running})

    def cmd_CALIBRATE(self, gcmd):
        self._measure(gcmd, "tune")

    def cmd_VERIFY(self, gcmd):
        self._measure(gcmd, "verify")

    def cmd_RESTORE(self, gcmd):
        self._require_available(gcmd)
        self._require_idle(gcmd)
        stock = gcmd.get_int('STOCK', 0, minval=0, maxval=1)
        targets = {}
        for motor in self.motors:
            if stock:
                targets[motor.name] = dict(motor.stock)
                continue
            previous, _ = motor.check(
                (self.results.get(motor.name) or {}).get("previous"))
            if previous is not None:
                targets[motor.name] = previous
        if not targets:
            raise gcmd.error("There are no registers from before the last"
                             " save to restore.")
        self.toolhead.wait_moves()
        before = {m.name: m.live() for m in self.motors}
        self._save_config(gcmd, targets, before)
        print_time = self.toolhead.get_last_move_time()
        for motor in self.motors:
            if motor.name in targets:
                motor.write(targets[motor.name], print_time)
                entry = self.results.setdefault(motor.name, {})
                entry["stock"] = dict(motor.stock)
                entry["previous"] = before[motor.name]
        try:
            self._save_results()
        except OSError as e:
            self.last_error = "%s wasn't written (%s)." % (REGISTERS_FILE, e)
            gcmd.respond_info(self.last_error)
        gcmd.respond_info("Restored the %s chopper registers and saved them to"
                          " printer.cfg.\n%s" % (
                              "stock" if stock else "previous",
                              "\n".join(self._motor_lines())))

    # ------------------------------------------------------------ sessions
    @staticmethod
    def _inside(box, point):
        lo, hi = box
        return all(lo[i] - 1e-9 <= point[i] <= hi[i] + 1e-9 for i in (0, 1))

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

    def _verify_motors(self, gcmd, motors):
        """Each motor to verify with its previous registers and speeds."""
        named = gcmd.get('STEPPER', None)
        out = []
        for motor in motors:
            entry = self.results.get(motor.name) or {}
            saved = entry.get("saved") or {}
            previous, _ = motor.check(entry.get("previous"))
            speeds = saved.get("speeds")
            usable = (self._state(motor) == "tuned" and previous is not None
                      and isinstance(speeds, list) and speeds
                      and all(_finite(v) and v > 0. for v in speeds))
            if usable:
                out.append((motor, previous, [float(v) for v in speeds]))
            elif named:
                raise gcmd.error(
                    "%s has no saved chopper tune in use to verify. Run"
                    " VO_CHOPPER_TUNING_CALIBRATE first." % (motor.name,))
        if not out:
            raise gcmd.error("No motor has a saved chopper tune in use to"
                             " verify. Run VO_CHOPPER_TUNING_CALIBRATE"
                             " first.")
        return out

    def _measure(self, gcmd, mode):
        self._require_available(gcmd)
        self._require_idle(gcmd)
        motors = self._motors_param(gcmd)
        status = self.toolhead.get_status(self.reactor.monotonic())
        self._require_homed(gcmd, status)
        if mode == "verify":
            plan = self._verify_motors(gcmd, motors)
        else:
            plan = [(m, None, None) for m in motors]
        try:
            box, center, z = self.phase.calibration_place(status)
            vectors = {m.name: self.phase.motor_vector(m.name, center, z)
                       for m, _, _ in plan}
        except Exception as e:
            raise gcmd.error(str(e))
        self.toolhead.wait_moves()
        accel_rate = self._accel_rate(gcmd)
        area = getattr(self.phase, "area", None)
        stamp = time.strftime("%Y%m%d-%H%M%S")
        setup = {
            "format": SETUP_FORMAT, "version": VERSION, "mode": mode,
            "session": stamp, "results_dir": self.results_dir,
            "motors": [{"name": m.name, "u": vectors[m.name],
                        "driver": m.driver, "registers": m.live(),
                        "stock": dict(m.stock), "previous": previous,
                        "speeds": speeds, "fingerprint": m.fingerprint()}
                       for m, previous, speeds in plan],
            "max_velocity": status['max_velocity'],
            "max_accel": status['max_accel'],
            "accel_chip": self.chip_name, "accel_rate": accel_rate,
            "center": [float(center[0]), float(center[1])],
            "axis_minimum": list(status['axis_minimum'][:2]),
            "axis_maximum": list(status['axis_maximum'][:2]),
            "area": None if area is None else {
                "min": list(area[:2]), "max": list(area[2:])},
            "margin": getattr(self.phase, "margin", 0.),
            "meta": {"software": self.printer.get_start_args().get(
                         'software_version'),
                     "kinematics": self._kinematics()},
        }
        self._run_session(gcmd, setup, [m for m, _, _ in plan], box,
                          center, z)

    def _kinematics(self):
        configfile = self.printer.lookup_object('configfile')
        raw = getattr(configfile, 'status_raw_config', None) or {}
        return str(raw.get('printer', {}).get('kinematics', ''))

    def _run_session(self, gcmd, setup, motors, box, center, z):
        folder = os.path.join(self.session_root, setup["session"])
        self.stop_requested = False
        self.last_error = None
        self.session = {
            "mode": setup["mode"], "folder": folder, "box": box,
            "center": center, "z": z, "run": 0,
            "motors": {m.name: m for m in motors},
            "fingerprints": {m["name"]: m["fingerprint"]
                             for m in setup["motors"]},
            # Every X/Y motor's registers before the session, which the
            # session ends with unless it saves.
            "recorded": {m.name: m.live() for m in self.motors},
            "saved": {}, "max_velocity": setup["max_velocity"],
            "max_accel": setup["max_accel"], "placed": False,
            "limits": None}
        self.run_state = {"phase": "analyzing", "stage": None,
                          "motor": None, "progress": None,
                          "message": "Starting"}
        finished = False
        try:
            if self.phase is not None:
                self.phase.suspend(OWNER)
            os.makedirs(self.results_dir, exist_ok=True)
            shutil.rmtree(folder, ignore_errors=True)
            os.makedirs(folder)
            _write_atomic(os.path.join(folder, "setup.json"),
                          json.dumps(setup).encode())
            action = self._invoke(gcmd, ["start", folder])
            while True:
                self._take_progress(gcmd, action)
                if action["action"] == "fail":
                    raise gcmd.error("Chopper tuning failed. %s" % (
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
                gcmd.respond_info("Chopper tuning stopped. The registers are"
                                  " as they were.")
        except Exception as e:
            self.last_error = str(e)
            if isinstance(e, OSError):
                raise gcmd.error("Chopper tuning couldn't write its files"
                                 " (%s)." % (e,))
            raise
        finally:
            self._end_session()

    def _end_session(self):
        session = self.session
        try:
            self.toolhead.wait_moves()
        except Exception:
            logging.exception("vo_chopper_tuning: waiting for the moves")
        problems = []
        try:
            print_time = self.toolhead.get_last_move_time()
            for motor in self.motors:
                target = session["saved"].get(
                    motor.name, session["recorded"][motor.name])
                try:
                    motor.write(target, print_time)
                except Exception as e:
                    logging.exception("vo_chopper_tuning: restoring %s's"
                                      " registers", motor.name)
                    problems.append("%s (%s)" % (motor.name, e))
        except Exception as e:
            logging.exception("vo_chopper_tuning: restoring the registers")
            problems.append(str(e))
        self.session = None
        if session["limits"] is not None:
            session["limits"].restore()
        if self.phase is not None:
            try:
                self.phase.resume(OWNER)
            except Exception:
                logging.exception("vo_chopper_tuning: resuming phase"
                                  " correction")
        shutil.rmtree(session["folder"], ignore_errors=True)
        self.stop_requested = False
        self.run_state = {"phase": None, "stage": None, "motor": None,
                          "progress": None, "message": ""}
        if problems:
            self.last_error = ("The chopper registers of %s couldn't be put"
                               " back. Restart Klipper to load the saved"
                               " ones." % ", ".join(problems))
            self._respond(self.last_error)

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
            eta = progress.get("eta_s")
            self.run_state["progress"] = {
                "done": progress["done"], "total": progress["total"],
                "eta_s": eta if _finite(eta) else None}
        if isinstance(action.get("stage"), str):
            self.run_state["stage"] = action["stage"]
        if action.get("action") == "run" and isinstance(
                action.get("motor"), str):
            self.run_state["motor"] = action["motor"]

    def _done(self, gcmd, action):
        session = self.session
        save = action.get("save") if session["mode"] == "tune" else None
        checked = {}
        if save:
            if not isinstance(save, dict):
                raise gcmd.error("The analysis asked to save bad registers.")
            for name, registers in save.items():
                motor = session["motors"].get(name)
                if motor is None:
                    raise gcmd.error("The analysis asked to save registers"
                                     " for a motor not being tuned.")
                checked[name], problem = motor.check(registers)
                if problem:
                    raise gcmd.error("The analysis asked to save registers"
                                     " that can't be used (%s)." % (problem,))
        report = action.get("report")
        speeds, outcomes = {}, {}
        if report:
            self.last_report = os.path.relpath(
                report, self.config_dir).replace(os.sep, "/")
            speeds, outcomes = self._report_motors(report)
        if checked:
            self._save_config(gcmd, checked, session["recorded"])
            session["saved"] = checked
        for name, registers in checked.items():
            entry = self.results.setdefault(name, {})
            entry["previous"] = session["recorded"][name]
            entry["saved"] = {"registers": registers,
                              "fingerprint": session["fingerprints"][name],
                              "session": os.path.basename(
                                  session["folder"]),
                              "speeds": speeds.get(name)}
        if session["mode"] == "tune":
            # A motor with no better candidate, a failed gate or no
            # resonance keeps its registers, and its tune is done for this
            # setup.
            kept = set(action.get("kept") or ()) | {
                name for name, outcome in outcomes.items()
                if outcome in ("kept", "no_peak")}
            for name in sorted(kept):
                if name in session["motors"] and name not in checked:
                    self.results.setdefault(name, {})["kept"] = {
                        "registers": session["recorded"][name],
                        "fingerprint": session["fingerprints"][name],
                        "session": os.path.basename(session["folder"])}
        for name in session["motors"]:
            self.results.setdefault(name, {})["stock"] = dict(
                session["motors"][name].stock)
        try:
            self._save_results()
        except OSError as e:
            self.last_error = "%s wasn't written (%s)." % (REGISTERS_FILE, e)
            gcmd.respond_info(self.last_error)
        lines = [str(line) for line in action.get("summary") or ()]
        for name, registers in checked.items():
            lines.append("%s: saved %s to printer.cfg." % (
                name, describe(registers)))
        if lines:
            gcmd.respond_info("\n".join(lines))
        self._prune()

    def _report_motors(self, path):
        """Each motor's tune speed and checkpoints, and its outcome, from a
        report."""
        speeds, outcomes = {}, {}
        try:
            report = _read_json(path)
            for name, motor in (report.get("motors") or {}).items():
                if isinstance(motor.get("outcome"), str):
                    outcomes[name] = motor["outcome"]
                scan = motor.get("scan") or {}
                peak = scan.get("peak")
                if not _finite(peak):
                    continue
                speeds[name] = [float(peak)] + [
                    float(v) for v in scan.get("checkpoints") or ()
                    if _finite(v)]
        except (OSError, ValueError, AttributeError, TypeError) as e:
            logging.warning("vo_chopper_tuning: reading %s: %s", path, e)
        return speeds, outcomes

    def _save_config(self, gcmd, values, fallback):
        """Save each motor's registers to printer.cfg's SAVE_CONFIG block
        without restarting Klipper. When the save fails, the pending values
        go back to fallback's, which stay in the drivers."""
        configfile = self.printer.lookup_object('configfile')

        def set_all(by_motor):
            for motor in self.motors:
                registers = by_motor.get(motor.name)
                if registers is None:
                    continue
                section = "%s %s" % (motor.driver, motor.name)
                for field in motor.names:
                    configfile.set(section, "driver_" + field.upper(),
                                   "%d" % (registers[field],))
        set_all(values)
        try:
            self.gcode.run_script_from_command("SAVE_CONFIG RESTART=0")
        except self.printer.command_error as e:
            set_all({name: fallback[name] for name in values})
            raise gcmd.error("The chopper registers weren't saved to"
                             " printer.cfg (%s). The drivers keep the ones"
                             " they had." % (e,))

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
        """Run vo-services chopper-tuning ARGS and return its action."""
        folder = self.session["folder"]
        out_path = os.path.join(folder, ".out")
        err_path = os.path.join(folder, ".err")
        argv = [self.analyzer, "chopper-tuning"] + args
        self.run_state.update(phase="analyzing", message="Analyzing")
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

    # ---------------------------------------------------------- one run
    def _point(self, gcmd, value, name):
        if not (isinstance(value, list) and len(value) == 2
                and all(_finite(v) for v in value)):
            raise gcmd.error("The analysis asked for a run with a bad %s."
                             % (name,))
        return [float(v) for v in value]

    def _number(self, gcmd, action, name, high=None):
        value = action.get(name)
        if not _finite(value) or value <= 0. or (
                high is not None and value > high):
            raise gcmd.error("The analysis asked for a run with a bad %s."
                             % (name,))
        return float(value)

    def _check_run(self, gcmd, action):
        """The run the analysis asked for, checked before anything moves or
        any register changes."""
        session = self.session
        kind = action.get("kind")
        if kind not in ("stroke", "rest"):
            raise gcmd.error("The analysis asked for a run of an unknown"
                             " kind.")
        # A rest measures with every motor on its starting registers, so it
        # names no motor and no registers.
        motor = session["motors"].get(action.get("motor"))
        if motor is None and not (kind == "rest"
                                  and action.get("motor") is None
                                  and action.get("registers") is None):
            raise gcmd.error("The analysis asked for a run of a motor not"
                             " being measured.")
        run = action.get("run")
        if not isinstance(run, int) or isinstance(run, bool) \
                or run <= session["run"]:
            raise gcmd.error("The analysis asked for a run out of order.")
        registers, problem = (None, None) if motor is None \
            else motor.check(action.get("registers"))
        if problem:
            raise gcmd.error("The analysis asked for registers that can't be"
                             " used (%s)." % (problem,))
        start = self._point(gcmd, action.get("start"), "start")
        end = self._point(gcmd, action.get("end"), "end")
        accel = None
        if kind == "stroke" or action.get("accel") is not None:
            accel = self._number(gcmd, action, "accel",
                                 high=session["max_accel"])
        settle = action.get("settle")
        if kind == "rest" and settle is None:
            settle = [0., 0., 0.]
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
        speed = head_speed = dwell = None
        if kind == "rest":
            dwell = self._number(gcmd, action, "dwell", high=MAX_DWELL)
            if start != end:
                raise gcmd.error("The analysis asked for a rest that"
                                 " moves.")
        else:
            if action.get("dir") not in (1, -1):
                raise gcmd.error("The analysis asked for a run with a bad"
                                 " dir.")
            speed = self._number(gcmd, action, "speed")
            head_speed = self._number(gcmd, action, "toolhead_speed",
                                      high=session["max_velocity"])
            z = session["z"]
            moved = (motor.stepper.calc_position_from_coord(end + [z])
                     - motor.stepper.calc_position_from_coord(start + [z]))
            length = math.hypot(end[0] - start[0], end[1] - start[1])
            if not length or (moved > 0.) != (action["dir"] > 0) or abs(
                    head_speed * abs(moved) / length - speed) > 1e-3 * speed:
                raise gcmd.error("The analysis asked for a stroke that"
                                 " doesn't move %s at %g mm/s."
                                 % (motor.name, speed))
        return (motor, kind, registers, start, end, speed, head_speed, accel,
                dwell, settle)

    def _thermal_guard(self, gcmd):
        """Each measured driver's temperature and overtemperature flags;
        stops the session when one runs hot."""
        readings = {}
        for motor in self.session["motors"].values():
            reading = motor.thermal()
            readings[motor.name] = reading
            temperature = reading["temperature"]
            hot = temperature is not None and temperature >= HOT_C
            if reading["flags"] or hot:
                what = ", ".join(
                    (["%.0f \u00b0C" % (temperature,)] if temperature is not None
                     else []) + reading["flags"])
                raise gcmd.error(
                    "%s's %s driver ran hot (%s). Chopper tuning stopped"
                    " before the next run and put the registers back. Let the"
                    " driver cool before running it again." % (
                        motor.name, motor.driver.upper(), what))
        return readings

    def _run(self, gcmd, action):
        """Make one run: check it, write its registers, travel, record it.
        Returns the capture's path."""
        (motor, kind, registers, start, end, speed, head_speed, accel, dwell,
         settle) = self._check_run(gcmd, action)
        session = self.session
        toolhead = self.toolhead
        session["run"] = action["run"]
        if kind == "rest":
            message = "At rest"
        else:
            message = "%s at %g mm/s, %s" % (
                motor.name, speed, "+" if action["dir"] > 0 else "-")
        self.run_state.update(phase="moving", message=message)
        toolhead.wait_moves()
        driver = self._thermal_guard(gcmd)
        if session["limits"] is None:
            session["limits"] = accel_capture.Limits(self.printer, True,
                                                     OWNER)
        # At a standstill: the run's registers on its motor, and the
        # session's starting ones on every other.
        print_time = toolhead.get_last_move_time()
        for other in self.motors:
            if other is not motor:
                other.write(session["recorded"][other.name], print_time)
        read = None
        if motor is not None:
            motor.write(registers, print_time)
            read = motor.read_back()
            if read != registers:
                raise gcmd.error("%s's driver holds %s, not the %s written."
                                 % (motor.name, describe(read),
                                    describe(registers)))
        if accel is not None:
            session["limits"].set(accel)
        if not session["placed"]:
            # To the calibration height, then to the centre, which is inside
            # the area, before any run. From behind the area the toolhead
            # first moves straight forward into it.
            toolhead.manual_move([None, None, session["z"]], Z_SPEED)
            rear = session["box"][1][1]
            if toolhead.get_position()[1] > rear:
                toolhead.manual_move([None, rear, None], min(
                    TRAVEL_SPEED, session["max_velocity"]))
            toolhead.manual_move(list(session["center"]) + [None],
                                 min(TRAVEL_SPEED, session["max_velocity"]))
            session["placed"] = True
        position = toolhead.get_position()
        if math.hypot(position[0] - start[0],
                      position[1] - start[1]) > 1e-6:
            toolhead.manual_move(start + [None],
                                 min(TRAVEL_SPEED, session["max_velocity"]))
        toolhead.dwell(settle[0])
        toolhead.wait_moves()
        path = os.path.join(session["folder"],
                            "run-%d.vocc" % (action["run"],))
        capture = accel_capture.SpooledCapture(
            path, "chopper_tuning", CAPTURE_FORMAT, VERSION)
        stream = accel_capture.Stream(self.printer, self.chip, capture)
        stream.start()
        try:
            stream.begin("run")
            if kind == "rest":
                t_start = toolhead.get_last_move_time()
                toolhead.dwell(dwell)
                t_end = toolhead.get_last_move_time()
            else:
                toolhead.dwell(settle[1])
                t_start = toolhead.get_last_move_time()
                toolhead.manual_move(end + [None], head_speed)
                t_end = toolhead.get_last_move_time()
                toolhead.dwell(settle[2])
            stream.end()
            stream.finish(gcmd)
        except BaseException:
            stream.stop()
            capture.discard()
            raise
        capture.finish({
            "run": action["run"],
            "motor": motor.name if motor is not None else None,
            "speed": speed,
            "dir": action.get("dir") if kind == "stroke" else None,
            "stage": action.get("stage"), "kind": kind,
            "move": [t_start, t_end], "registers": read,
            "driver": driver[motor.name] if motor is not None
            else {"temperature": None, "flags": []}})
        return path


def load_config(config):
    return ChopperTuning(config)
