# Filament drying on the bed for Valve Oil.
#
#   VO_BED_DRY TEMP=<40-100> HOURS=<1-24, decimals allowed>
#   VO_BED_DRY_STOP
#
# Between prints, VO_BED_DRY homes the axes Klipper reports unhomed (X and Y
# together, then Z), lowers the bed to the profile's bed_dry_z where it sets
# one (Max 4, Plus 5, and Q2, where a lower bed blocks the chamber heater's
# outlet),
# else to 10 mm above the Z axis's maximum, and
# parks the toolhead just in front of the waste chute: X at the chute's
# entrance, Y at the printer's chute_clear_y where its profile has one, else
# at chute_leave_y, where every move to the chute leaves the area behind the
# bed. It never enters the chute. Once the moves have finished it heats the
# bed and, where the printer has one, the chamber to TEMP, and runs the
# auxiliary fan by print start's chamber-wait rule (_VO_CHAMBER_AUX_FAN in
# heaters.cfg): the saved vo_chamber_heat_aux_fan, never slowing a faster
# fan, with the earlier speed put back at the end. The exhaust is set to 0
# at the start, as M141 and M191 set it when the chamber heats.
#
# The chamber holds at the profile's chamber_max_temp where it sets one, else
# 3 °C under the chamber heater's max_temp, where Klipper shuts down. That's
# 65 °C on the Max 4, Plus 5, and Q2. The bed holds at the profile's
# advertised_bed_max_temp, as vo_heater_limits holds every bed target, and 3 °C
# under its own max_temp. Only the Smart 5's, 80 °C, is below a dry's 100 °C.
#
# Like vo_box_heat's timed heat, the dry ends when its time runs out, when
# VO_BED_DRY_STOP runs, or when any command sets the bed's target to 0, and
# then turns the bed and chamber off and puts the auxiliary fan back. Nothing
# moves. Another nonzero bed target keeps it running. Klipper's idle timeout
# turns every heater off on its own schedule (the stock idle_timeout gcode's
# M140 S0 and M141 S0, then _KM_IDLE_TIMEOUT's TURN_OFF_HEATERS), so the dry
# ignores the bed while idle_timeout runs that script and puts its targets
# back once idle_timeout reports idle. Nothing is saved. Klipper starts every
# heater at 0, so after a restart or a power cut nothing heats until an
# operator starts another dry.
#
# Spools sit on the bed during a dry, so while one runs G28 is refused, and
# with it every probe and calibration command that homes through it, and
# vo_print_guard refuses print starts and the power-loss resume. The dry's own
# homes run before it reports an end time.
#
# The status reports the bed's drying temperature and when the dry ends, in
# seconds since the epoch, as vo_box_heat's end_times, or None for both.
#
# Spools dry in the printer's enclosed chamber, so the dry runs only on a
# printer with a chamber heater (Max 4, Plus 5, Q2) or whose profile sets
# enclosed (Smart 5). The Q2C, a Q2 without the chamber, runs the Q2's macros
# and has no chamber heater, so it gets neither the commands nor the status,
# and Valve Oil UI and the VO screen offer no Dry there.

import logging
import time

TEMP_RANGE = (40., 100.)
HOURS_RANGE = (1., 24.)
# Below the Z axis's maximum the bed is lowered to, mm.
Z_MARGIN = 10.
# Below a heater's max_temp its drying target stays, °C.
HEATER_MARGIN = 3.
CHAMBER = "heater_generic chamber"
EXHAUST_FAN = "fan_generic chamber_circulation_fan"
AUX_FAN = "fan_generic auxiliary_cooling_fan"
AUX_FAN_VARIABLE = "vo_chamber_heat_aux_fan"
CHECK_TIME = 1.
REFUSAL = ("Filament is drying on the bed. Stop the dry first, from Home or "
           "with VO_BED_DRY_STOP.")


def _hours(hours):
    return "1 hour" if hours == 1 else "%g hours" % (hours,)


class BedDry:
    REFUSAL = REFUSAL

    def __init__(self, config):
        self.printer = config.get_printer()
        self.reactor = self.printer.get_reactor()
        self.gcode = self.printer.lookup_object("gcode")
        self.bed = self.chamber = None
        # While a dry runs: (reactor time it ends, epoch time it ends).
        self.end = None
        self.temperature = None
        self.end_time = None
        # The targets the dry keeps through the idle timeout: the bed's and
        # the chamber's last seen while it ran.
        self.bed_target = self.chamber_target = 0.
        # The auxiliary fan's speed before the dry raised it, or None.
        self.fan_restore = None
        # vo-actor: a dry, which runs only between prints since vo_print_guard
        # refuses a print start while one runs; sets only the bed and chamber
        # targets and the auxiliary fan, and moves nothing.
        self.timer = self.reactor.register_timer(self._check)
        self.gcode.register_command("VO_BED_DRY", self.cmd_VO_BED_DRY,
                                    desc=self.cmd_VO_BED_DRY_help)
        self.gcode.register_command("VO_BED_DRY_STOP",
                                    self.cmd_VO_BED_DRY_STOP,
                                    desc=self.cmd_VO_BED_DRY_STOP_help)
        self.printer.register_event_handler("klippy:ready", self._ready)
        self.printer.register_event_handler("klippy:shutdown", self._shutdown)
        # vo-actor: the idle timeout while a dry runs, between prints; puts
        # back only the bed and chamber targets it turned off.
        self.printer.register_event_handler("idle_timeout:idle", self._idle)

    def _ready(self):
        heaters = self.printer.lookup_object("heaters")
        self.bed = heaters.lookup_heater("heater_bed")
        if self.printer.lookup_object(CHAMBER, None) is not None:
            self.chamber = heaters.lookup_heater("chamber")
        original = self.gcode.register_command("G28", None)
        if original is not None:
            self.gcode.register_command(
                "G28", self._guarded_home(original),
                desc=self.gcode.gcode_help.get("G28"))

    def drying(self):
        return self.end is not None

    def get_status(self, eventtime=None):
        return {"temperature": self.temperature, "end_time": self.end_time}

    # ----------------------------------------------------------- commands
    cmd_VO_BED_DRY_help = ("Dry filament on the bed: TEMP=<40-100> °C for "
                           "HOURS=<1-24>")

    def cmd_VO_BED_DRY(self, gcmd):
        temp = gcmd.get_float("TEMP", None)
        hours = gcmd.get_float("HOURS", None)
        if temp is None or not TEMP_RANGE[0] <= temp <= TEMP_RANGE[1]:
            raise gcmd.error("The drying temperature must be from %g to %g "
                             "°C." % TEMP_RANGE)
        if hours is None or not HOURS_RANGE[0] <= hours <= HOURS_RANGE[1]:
            raise gcmd.error("The drying time must be from %g to %g hours."
                             % HOURS_RANGE)
        if self.drying():
            raise gcmd.error(REFUSAL)
        if self._printing():
            raise gcmd.error("Filament can't dry on the bed while a print is "
                             "printing or paused.")
        park = self._park()
        if park is None:
            raise gcmd.error("This printer's profile has no waste chute "
                             "position to park the toolhead at.")
        self._prepare(*park)
        bed = min(temp, self._bed_cap())
        chamber = None
        if self.chamber is not None:
            chamber = min(temp, self._chamber_cap())
        self._heat(bed, chamber, hours)
        message = "Filament dries on the bed at %g °C for %s" % (
            bed, _hours(hours))
        if chamber is not None:
            message += ", with the chamber at %g °C" % (chamber,)
        message += ". VO_BED_DRY_STOP stops it."
        if bed < temp:
            message += (" This bed holds at most %g °C for a dry." % (bed,))
        gcmd.respond_info(message)

    cmd_VO_BED_DRY_STOP_help = "Stop drying filament on the bed"

    def cmd_VO_BED_DRY_STOP(self, gcmd):
        if not self.drying():
            gcmd.respond_info("No filament is drying on the bed.")
            return
        self._finish("stopped", self.gcode.run_script_from_command)
        gcmd.respond_info("The bed dry stopped. The bed and chamber are off.")

    def _guarded_home(self, original):
        def handler(gcmd):
            if self.drying():
                logging.info("vo_bed_dry: %s refused during a dry",
                             gcmd.get_commandline())
                raise gcmd.error(REFUSAL)
            return original(gcmd)
        return handler

    # --------------------------------------------------------- the dry
    def _printing(self):
        stats = self.printer.lookup_object("print_stats", None)
        sd = self.printer.lookup_object("virtual_sdcard", None)
        return ((stats is not None
                 and getattr(stats, "state", None) in ("printing", "paused"))
                or (sd is not None and sd.is_active()))

    def _variables(self, name):
        macro = self.printer.lookup_object("gcode_macro " + name, None)
        return getattr(macro, "variables", {}) if macro is not None else {}

    def _bed_cap(self):
        cap = self.bed.max_temp - HEATER_MARGIN
        try:
            return min(cap, float(self._variables("_vo_printer").get(
                "advertised_bed_max_temp", cap)))
        except (TypeError, ValueError):
            return cap

    def _chamber_cap(self):
        cap = self.chamber.max_temp - HEATER_MARGIN
        try:
            return min(cap, float(
                self._variables("_vo_printer").get("chamber_max_temp", cap)))
        except (TypeError, ValueError):
            return cap

    def _park(self):
        """(X, Y) just in front of the chute, from the printer's profile."""
        profile = self._variables("_vo_printer")
        try:
            return (float(profile["chute_entrance_x"]),
                    float(profile.get("chute_clear_y",
                                      profile["chute_leave_y"])))
        except (KeyError, TypeError, ValueError):
            return None

    def _dry_z(self, z_max):
        """Where the bed waits: the profile's bed_dry_z, above the chamber
        heater's outlet, which a lower bed blocks, else Z_MARGIN above the
        bottom of Z's travel."""
        lowest = z_max - Z_MARGIN
        try:
            return min(lowest, float(
                self._variables("_vo_printer").get("bed_dry_z", lowest)))
        except (TypeError, ValueError):
            return lowest

    def _prepare(self, park_x, park_y):
        """Homes what isn't homed, lowers the bed, and parks the toolhead just
        in front of the chute, and returns once the moves have finished."""
        toolhead = self.printer.lookup_object("toolhead")
        homed = toolhead.get_status(self.reactor.monotonic())["homed_axes"]
        homes = []
        if "x" not in homed or "y" not in homed:
            homes.append("G28 X Y")
        if "z" not in homed:
            homes.append("G28 Z")
        if homes:
            self.gcode.run_script_from_command("\n".join(homes))
        status = toolhead.get_status(self.reactor.monotonic())
        km = self._variables("_km_globals")
        self.gcode.run_script_from_command("\n".join((
            "SAVE_GCODE_STATE NAME=vo_bed_dry",
            "G90",
            "G1 Z%.3f F%g" % (self._dry_z(status["axis_maximum"][2]),
                              km.get("travel_speed_z", 480.)),
            # Straight forward out of the area behind the bed first.
            "_VO_LEAVE_CHUTE",
            "G1 X%g Y%g F%g" % (park_x, park_y,
                                km.get("travel_speed_xy", 12000.)),
            "M400",
            "RESTORE_GCODE_STATE NAME=vo_bed_dry")))

    def _heat(self, bed, chamber, hours):
        heaters = self.printer.lookup_object("heaters")
        heaters.set_temperature(self.bed, bed)
        self.bed_target = bed
        self.chamber_target = 0.
        if chamber is not None:
            heaters.set_temperature(self.chamber, chamber)
            self.chamber_target = chamber
        script = []
        if self.printer.lookup_object(EXHAUST_FAN, None) is not None:
            script.append("SET_FAN_SPEED FAN=chamber_circulation_fan SPEED=0")
        speed = self._aux_fan_speed()
        if speed is not None:
            script.append("M106 P2 S%d" % (round(speed * 255),))
        if script:
            self.gcode.run_script_from_command("\n".join(script))
        now = self.reactor.monotonic()
        seconds = hours * 3600.
        epoch = time.time() + seconds
        self.end = (now + seconds, epoch)
        self.temperature = bed
        self.end_time = float(round(epoch))
        self.reactor.update_timer(self.timer, now + CHECK_TIME)
        logging.info("vo_bed_dry: bed %g C, chamber %s, for %g hours",
                     bed, chamber, hours)

    def _aux_fan_speed(self):
        """The speed to run the auxiliary fan at, noting the one to put back,
        or None to leave it: _VO_CHAMBER_AUX_FAN's rule."""
        self.fan_restore = None
        fan = self.printer.lookup_object(AUX_FAN, None)
        if fan is None or self.chamber is None:
            return None
        save_variables = self.printer.lookup_object("save_variables", None)
        saved = (getattr(save_variables, "allVariables", None) or {}).get(
            AUX_FAN_VARIABLE,
            self._variables("_vo_globals").get("chamber_heat_aux_fan", 50))
        try:
            speed = min(max(float(saved), 0.), 100.) / 100.
        except (TypeError, ValueError):
            return None
        current = fan.get_status(self.reactor.monotonic())["speed"]
        if speed <= current:
            return None
        self.fan_restore = current
        return speed

    def _idle_timeout_running(self, eventtime):
        """Whether idle_timeout may be running its script, which turns every
        heater off; it reports Printing while it does."""
        idle = self.printer.lookup_object("idle_timeout", None)
        return (idle is not None
                and idle.get_status(eventtime).get("state") == "Printing")

    def _check(self, eventtime):
        if not self.drying():
            return self.reactor.NEVER
        if eventtime >= self.end[0]:
            self._finish("time")
            return self.reactor.NEVER
        if self._idle_timeout_running(eventtime):
            return eventtime + CHECK_TIME
        bed = self.bed.get_temp(eventtime)[1]
        if not bed:
            self._finish("bed off")
            return self.reactor.NEVER
        self.bed_target = bed
        if self.chamber is not None:
            self.chamber_target = self.chamber.get_temp(eventtime)[1]
        return eventtime + CHECK_TIME

    def _idle(self, print_time=None):
        """Puts back the targets the idle timeout turned off."""
        if not self.drying():
            return
        heaters = self.printer.lookup_object("heaters")
        eventtime = self.reactor.monotonic()
        for heater, target in ((self.bed, self.bed_target),
                               (self.chamber, self.chamber_target)):
            if heater is not None and target and not heater.get_temp(
                    eventtime)[1]:
                heaters.set_temperature(heater, target)
        logging.info("vo_bed_dry: kept through the idle timeout")

    def _finish(self, reason, run_script=None):
        """Ends the dry: the bed and chamber off and the auxiliary fan put
        back. Nothing moves."""
        self.end = self.temperature = self.end_time = None
        self.reactor.update_timer(self.timer, self.reactor.NEVER)
        heaters = self.printer.lookup_object("heaters")
        for heater in (self.bed, self.chamber):
            if heater is not None:
                heaters.set_temperature(heater, 0.)
        restore, self.fan_restore = self.fan_restore, None
        logging.info("vo_bed_dry: ended (%s)", reason)
        if reason == "time":
            self.gcode.respond_info("The bed dry has finished. The bed and "
                                    "chamber are off.")
        elif reason == "bed off":
            self.gcode.respond_info("The bed dry ended as the bed was turned "
                                    "off.")
        if restore is not None:
            script = "M106 P2 S%d" % (round(restore * 255),)
            try:
                (run_script or self.gcode.run_script)(script)
            except Exception:
                logging.exception("vo_bed_dry: putting the auxiliary fan "
                                  "back failed")

    def _shutdown(self):
        self.end = self.temperature = self.end_time = None
        self.fan_restore = None


class NoBedDry:
    """A printer without an enclosed chamber: no commands and no status, so
    no object for Valve Oil UI or the VO screen to find."""
    REFUSAL = REFUSAL

    def drying(self):
        return False


def enclosed(config):
    if config.has_section(CHAMBER):
        return True
    if not config.has_section("gcode_macro _vo_printer"):
        return False
    profile = config.getsection("gcode_macro _vo_printer")
    return profile.get("variable_enclosed", "False").strip() == "True"


def load_config(config):
    return BedDry(config) if enclosed(config) else NoBedDry()
