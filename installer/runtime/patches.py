from __future__ import annotations

import re
from pathlib import Path

from . import klipper_cfg
from .manifest import patch_variant_maximum, select_patch_variant
from .models import PatchLedgerEntry, PatchResult, PatchSpec, SectionPatchSpec


INSTALL_APPLIED = "applied"
INSTALL_NOOP_DESIRED = "noop_desired"
UNINSTALL_REVERTED = "reverted"
UNINSTALL_NOOP_EXPECTED = "noop_expected"
USER_MODIFIED = "user_modified"
SECTION_DELETED = "__VO_SECTION_DELETED__"
OPTION_ABSENT = klipper_cfg.OPTION_ABSENT
# A set_options target whose section isn't in its file, as when the operator moved it to an include of their own.
SECTION_ABSENT = "__VO_SECTION_ABSENT__"
_SECTION_HASH = re.compile(r"[0-9a-f]{64}")


def live_option_value(text: str, entry) -> str:
    """The value a set_options patch, or its ledger entry, finds in its file. An option the section doesn't have reads
    as OPTION_ABSENT and a section the file doesn't have as SECTION_ABSENT, so a target the operator removed or moved
    matches neither the expected nor the desired value and is kept as user-modified (issue #827). A section or
    option found twice still raises TargetResolutionError."""
    try:
        return klipper_cfg.option_value(text, entry.section, entry.option, absent_ok=True)
    except klipper_cfg.TargetResolutionError as exc:
        if exc.reason == "missing":
            return SECTION_ABSENT
        raise


def is_section_hash(value: str) -> bool:
    """A section delete's recorded original that is only its normalized SHA-256, which earlier releases recorded
    for a section already gone when no install record said what it held."""
    return _SECTION_HASH.fullmatch(value) is not None


def stock_section_text(stock_root: Path, file: str, section: str, normalized_sha256: str) -> str | None:
    """QIDI's text of `section` from the bundled stock config, when it is the section a delete expects."""
    try:
        text = klipper_cfg.resolve_unique_section(klipper_cfg.read_text(stock_root / file), section).text
    except (OSError, klipper_cfg.TargetResolutionError):
        return None
    return text if klipper_cfg.normalized_section_sha256(text) == normalized_sha256 else None


def expects_absent(entry) -> bool:
    """Whether a set_options patch, or its ledger entry, is for an option QIDI's config doesn't have."""
    variants = getattr(entry, "variants", None)
    if variants is not None:
        return any(getattr(variant, "expected", None) == OPTION_ABSENT for variant in variants)
    return getattr(entry, "expected", None) == OPTION_ABSENT


def classify_install_patch(current: str, patch: PatchSpec, firmware_version: str, prior_state=None) -> PatchResult:
    variant = select_patch_variant(patch, firmware_version)
    ledger_expected = None
    if current == variant.desired:
        classification = INSTALL_NOOP_DESIRED
    elif current == variant.expected:
        classification = INSTALL_APPLIED
    elif _prior_managed_value(current, prior_state, patch):
        classification = INSTALL_APPLIED
    elif _above_maximum(current, patch_variant_maximum(patch, variant)):
        classification = INSTALL_APPLIED
        ledger_expected = current
    else:
        classification = USER_MODIFIED
    return PatchResult(
        id=patch.id,
        file=patch.file,
        section=patch.section,
        option=patch.option,
        current=current,
        expected=variant.expected,
        desired=variant.desired,
        classification=classification,
        ledger_expected=ledger_expected,
    )


def _above_maximum(current: str, maximum: float | None) -> bool:
    if maximum is None:
        return False
    try:
        return float(current) > maximum
    except ValueError:
        return False



def _prior_managed_value(current: str, prior_state, patch: PatchSpec) -> bool:
    # Values earlier releases set. The Plus 5 had 565 mm/s probing travel before its 400 mm/s limit, the error
    # macro was OPTIMIZED_CANCEL_PRINT_ON_ERROR before 26.11.18.2, and the Plus 5 and Smart 5 extruder ran at 0.6 A
    # from 26.11.23.3 to 26.11.29.1.
    prior_values = {
        "stepper_x_homing_speed": ("100",),
        "stepper_y_homing_speed": ("100",),
        "stepper_x_homing_retract_speed": ("1000.0",),
        "stepper_y_homing_retract_speed": ("1000.0",),
        "z_tilt_speed": ("600", "565"),
        "bed_mesh_speed": ("600", "565"),
        "virtual_sdcard_on_error_gcode": ("OPTIMIZED_CANCEL_PRINT_ON_ERROR",),
        "extruder_run_current": ("0.6",),
    }.get(patch.id, ())
    if current not in prior_values or prior_state is None:
        return False
    return any(
        entry.id == patch.id
        and entry.target_tuple == patch.target_tuple
        and entry.expected == select_patch_variant(patch, prior_state.runtime_firmware).expected
        and entry.desired == current
        and entry.install_result in {INSTALL_APPLIED, INSTALL_NOOP_DESIRED}
        for entry in prior_state.patch_ledger
    )


def classify_install_section_delete(
    current: str | None, patch: SectionPatchSpec, firmware_version: str
) -> PatchResult:
    variant = select_patch_variant(patch, firmware_version)
    if current is None:
        classification = INSTALL_NOOP_DESIRED
        expected = variant.expected_normalized_sha256
        current_value = SECTION_DELETED
    else:
        current_hash = klipper_cfg.normalized_section_sha256(current)
        if current_hash == variant.expected_normalized_sha256:
            classification = INSTALL_APPLIED
        else:
            classification = USER_MODIFIED
        expected = current if classification == INSTALL_APPLIED else variant.expected_normalized_sha256
        current_value = current
    return PatchResult(
        id=patch.id,
        file=patch.file,
        section=patch.section,
        option=patch.option,
        current=current_value,
        expected=expected,
        desired=SECTION_DELETED,
        classification=classification,
    )



def same_value(current: str, expected: str, option: str) -> bool:
    """Whether a patch target holds the expected value. A section compares without its final line break: QIDI ends
    some files on a section with none, and a section put back there by uninstall gains one when another is put back
    after it."""
    if current == expected:
        return True
    texts = option == "__section__" and SECTION_DELETED not in (current, expected)
    return texts and current.rstrip("\r\n") == expected.rstrip("\r\n")


def classify_uninstall_patch(current: str, entry: PatchLedgerEntry) -> PatchResult:
    if same_value(current, entry.expected, entry.option):
        classification = UNINSTALL_NOOP_EXPECTED
    elif current == entry.desired:
        classification = UNINSTALL_REVERTED
    else:
        classification = USER_MODIFIED
    return PatchResult(
        id=entry.id,
        file=entry.file,
        section=entry.section,
        option=entry.option,
        current=current,
        expected=entry.expected,
        desired=entry.desired,
        classification=classification,
    )

