from __future__ import annotations

from .errors import InstallerError
from .naming import has_marker

# vo_usb_tag_reader (installer/klipper/extras/usb_tag_reader.py) drives USB CCID readers through usbfs from Klipper,
# which runs as the qidi user, and usbfs device nodes are root's alone by default. The rule gives USB devices with a
# CCID interface (class 0x0B, smart card and NFC readers) to the qidi user itself, so Klipper opens a reader as soon
# as it is plugged in, with no group to exist or join and no reboot. A reader already plugged in when the rule is
# first installed gets it the next time it is plugged in.
OPERATION = "usb_tag_reader_access"
RULE_FILE = "/etc/udev/rules.d/99-vo-usb-tag-reader.rules"
RULE_MARKER = "# vo:usb-tag-reader-rule\n"
RULE_CONTENT = RULE_MARKER + """\
# Lets Klipper open USB NFC readers (CCID) for Valve Oil's USB tag reader. Installed by Valve Oil.
ACTION=="add|change", SUBSYSTEM=="usb", ENV{DEVTYPE}=="usb_device", ENV{ID_USB_INTERFACES}=="*:0b????:*", OWNER="qidi", MODE="0660"
"""


def patch_rule(current: str) -> str:
    if current == "" or has_marker(current, RULE_MARKER):
        return RULE_CONTENT
    raise InstallerError(f"Existing {RULE_FILE} is unrecognized and was preserved.")
