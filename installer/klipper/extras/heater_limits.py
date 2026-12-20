# Heater target limits for Valve Oil.
#
# QIDI's Klipper checks a heater's target only against its max_temp, the
# temperature at which Klipper shuts the printer down, and checks its
# target_max_temp only for the chamber. Valve Oil UI and the VO screen keep
# targets at or below what QIDI advertises for the printer, a few degrees under
# max_temp so a target there can overshoot without a shutdown, and a QIDI Box
# heater at or below its target_max_temp. G-code, the console, the slicer and
# QIDI's own modules could still set any target up to max_temp.
#
# This module caps every heater's target at the same limits, whatever sets it:
# M104, M109, M140, M190, SET_HEATER_TEMPERATURE, or code calling set_temp. A
# higher target becomes the limit and the console says so, so a print file
# asking for too much keeps printing at the limit rather than failing. A target
# of 0 is off. max_temp and Klipper's shutdown checks are unchanged.
#
# A heater's limit is the lowest of the printer profile's advertised maximum
# for it (gcode_macro _vo_printer), its target_max_temp, and its max_temp. A
# heater with none of those below its max_temp is left as it is.

import logging

PROFILE_SECTION = "gcode_macro _vo_printer"
# The printer profile's variable holding each heater's advertised maximum, as
# Valve Oil UI and the VO screen read it.
ADVERTISED = {
    "extruder": "variable_advertised_nozzle_max_temp",
    "heater_bed": "variable_advertised_bed_max_temp",
    "chamber": "variable_advertised_chamber_max_temp",
}


class HeaterLimits:
    def __init__(self, config):
        self.printer = config.get_printer()
        self.advertised = {}
        if config.has_section(PROFILE_SECTION):
            profile = config.getsection(PROFILE_SECTION)
            for heater, option in ADVERTISED.items():
                value = profile.getfloat(option, None)
                if value is not None:
                    self.advertised[heater] = value
        self.limits = {}
        self.printer.register_event_handler("klippy:connect", self._connect)

    def _connect(self):
        pheaters = self.printer.lookup_object("heaters", None)
        for name, heater in sorted(getattr(pheaters, "heaters", {}).items()):
            max_temp = getattr(heater, "max_temp", None)
            if max_temp is None or not callable(getattr(heater, "set_temp", None)):
                logging.warning("vo_heater_limits: %s has an unexpected heater"
                                " layout; its targets are not limited", name)
                continue
            limit = min(max_temp, getattr(heater, "target_max_temp", max_temp),
                        self.advertised.get(name, max_temp))
            if limit >= max_temp:
                continue
            self.limits[name] = limit
            heater.set_temp = Limit(self.printer, name, limit, heater.set_temp)
            logging.info("vo_heater_limits: %s targets go no higher than %g C",
                         name, limit)

    def get_status(self, eventtime):
        return {"limits": dict(self.limits)}


class Limit:
    """A heater's set_temp that caps the target at the heater's limit."""

    def __init__(self, printer, name, limit, set_temp):
        self.printer, self.name, self.limit = printer, name, limit
        self.set_temp = set_temp
        # The last capped request, so a print file repeating it warns once.
        self.warned = None

    def __call__(self, degrees):
        if degrees > self.limit:
            if degrees != self.warned:
                self.warned = degrees
                self.printer.lookup_object("gcode").respond_info(
                    "The %s target of %.0f °C is above this printer's"
                    " %.0f °C limit, so it heats to %.0f °C." % (
                        self.name, degrees, self.limit, self.limit))
            degrees = self.limit
        else:
            self.warned = None
        return self.set_temp(degrees)


def load_config(config):
    return HeaterLimits(config)
