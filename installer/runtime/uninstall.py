from __future__ import annotations

import dataclasses
import json
import re
import shutil
import subprocess
import urllib.request
from pathlib import Path

from .addons_cli import maybe_remove_addons
from . import boot_logo, box_config, camera, filament_database, filament_library, klipper_cfg, klipper_tree, messages, patches, saved_calibration, touchscreen
from .legacy_manual_install import install_started_path
from .auto_update import (
    auto_updates_configured,
    enrollment_path,
    remove_auto_update_units,
    remove_state as remove_auto_update_state,
    set_experimental_updates,
)
from . import printer_clock, printer_time_zone, update_check, update_folder, update_window
from .box_enablement import recover_saved_variables, saved_variable_verify_marker_path
from . import firmware_update, thr_firmware
from .board_firmware import ADMISSION_FILE
from .board_restore import restore_board_firmware
from .box_firmware import HOLD_FILE
from .sudo import SudoError, authenticate_sudo, run_sudo
from .valve_oil_status import remove_status
from .backup import (
    build_uninstall_backup_label,
    create_config_backup,
    list_installer_backups,
    prune_installer_backups,
    utc_now,
)
from .compatibility import (
    CompatibilityValidationError,
    validate_installed_state_identity,
    validate_patch_ledger,
)
from .config_transaction import FileChangePlan, apply_file_change_plan
from .ensure_lines import has_active_line, remove_active_line
from .errors import InstalledPackageValidationError, OperationCancelled, UnfinishedInstallError
from .firmware import detect_firmware_key_best_effort
from .interaction import (
    confirm_yes,
    maybe_restart_klipper,
    prompt_yes,
    maybe_restart_pending_service_if_idle,
)
from .fs_atomic import atomic_delete
from .mirror import detect_uninstall_managed_tree_drift, remove_tree
from .path_safety import ensure_uninstall_paths_safe
from .source_patches import (
    remove_extra_module,
    restore_source_patch,
    validate_source_state,
)
from .process_restart import read_printer_info, restart_entries, write_restart_marker
from .models import (
    DriftRecord,
    EnsureLineSpec,
    IncludeLineIntent,
    InstalledState,
    ManagedTreeIntent,
    Manifest,
    PatchLedgerEntry,
    RuntimePaths,
    StateFileIntent,
    SystemOptimizationCliOptions,
    UninstallPlan,
    UninstallResult,
)
from .postflight import verify_uninstall_postflight
from .preflight import run_uninstall_preflight
from .rollback import RollbackJournal
from .state_file import (
    StateValidationError,
    delete_state_file,
    load_installed_state,
    remove_stale_record,
    state_paths,
    state_present,
)
from . import earlier_names
from .system_optimizations import (
    KEPT_LEDGER_FILE,
    ROCKCHIP_ROOT_SYNC_OPERATION,
    finalize_legacy_system_ledger_migration,
    host_leftovers_present,
    maybe_prompt_restore_system_optimizations,
    migrate_legacy_system_ledger,
    recover_pending_legacy_system_ledger_migration,
    restore_system_optimizations,
    recovered_system_ledger,
    remove_system_ledger_copy,
    retire_earlier_host_names,
    system_ledger_needs_migration,
    system_root_allowed,
    validate_legacy_system_ledger,
    validate_system_ledger,
)



def run_uninstall(
    paths: RuntimePaths,
    manifest: Manifest,
    compatibility,
    reporter,
    *,
    dry_run: bool = False,
    input_stream=None,
    urlopen=urllib.request.urlopen,
    disk_usage=shutil.disk_usage,
    environ: dict[str, str] | None = None,
    system_options: SystemOptimizationCliOptions | None = None,
    run=subprocess.run,
) -> UninstallResult:
    env = {} if environ is None else environ
    system_options = system_options or SystemOptimizationCliOptions()
    reporter.debug(
        event="uninstall.start",
        dry_run=dry_run,
        package_version=manifest.package.version,
    )

    reporter.status(messages.CHECKING_FIRMWARE_VERSION)
    current_firmware = detect_firmware_key_best_effort(paths.firmware_manifest_path, manifest)
    reporter.debug(
        event="uninstall.firmware.detected",
        firmware_version=current_firmware or "unknown-firmware",
        manifest_path=paths.firmware_manifest_path,
    )

    reporter.status(messages.CHECKING_INSTALLED_PACKAGE)
    ensure_uninstall_paths_safe(paths=paths, manifest=manifest)
    state_path = paths.printer_data_root / manifest.state_file
    if not dry_run:
        recover_pending_legacy_system_ledger_migration(paths, state_path)
        # Uninstall keeps the operator's saved variables, including what a power cut took during an earlier run's
        # SAVE_VARIABLE.
        recover_saved_variables(paths, reporter=reporter, urlopen=urlopen)
    include_line = manifest.include_line
    managed_tree_root = paths.printer_data_root / manifest.managed_tree.destination
    include_line_path = paths.printer_data_root / include_line.file

    pending_saved_variables_marker = saved_variable_verify_marker_path(paths)
    non_patch_markers = {
        "state_file": state_present(state_path),
        "managed_tree": managed_tree_root.exists(),
        "include_line": include_line_path.exists()
        and has_active_line(klipper_cfg.read_text(include_line_path), include_line.line),
    }
    reporter.debug(
        event="uninstall.markers.checked",
        state_file=non_patch_markers["state_file"],
        managed_tree=non_patch_markers["managed_tree"],
        include_line=non_patch_markers["include_line"],
        pending_saved_variables=pending_saved_variables_marker.exists(),
    )

    state = None
    state_invalid = False
    if state_present(state_path):
        try:
            state = load_installed_state(state_path)
            validate_installed_state_identity(state, manifest)
            validate_patch_ledger(state, compatibility)
        except (StateValidationError, CompatibilityValidationError):
            state_invalid = True
            state = None
    patch_markers = {}
    if state is not None:
        patch_markers = detect_patch_markers(paths=paths, state=state)
        reporter.debug(
            event="uninstall.ledger.loaded",
            package_version=state.package_version,
            patch_markers=sum(1 for value in patch_markers.values() if value),
        )
    elif state_invalid:
        reporter.debug(event="uninstall.ledger.invalid", state_path=state_path)
    else:
        reporter.debug(event="uninstall.ledger.missing", state_path=state_path)

    if not any(non_patch_markers.values()) and not any(patch_markers.values()):
        # No configuration of Valve Oil's is left, as after QIDI's firmware package replaced the config folder, a restore
        # of a backup from before the install, or an uninstall a power cut stopped after it deleted the installed state.
        # The host changes the kept record names are still undone.
        host_ledger, kept_patches = orphaned_host_record(paths=paths, manifest=manifest, environ=env, run=run)
        config_changes = _kept_patch_changes(paths=paths, manifest=manifest, patch_ledger=kept_patches,
                                             include_line=include_line, firmware=current_firmware)
        if (host_ledger is not None or config_changes or _extra_modules_present(paths, manifest)
                or host_leftovers_present(manifest, paths=paths, environ=env)):
            if dry_run:
                reporter.line(messages.UNINSTALL_HOST_ONLY)
                reporter.debug(event="uninstall.complete", dry_run=True, action="host-changes-only")
                return UninstallResult(patch_results=(), managed_tree_drift=(), backup_label=None,
                                       backup_zip_path=None, dry_run=True)
            return _uninstall_host_changes(
                paths=paths, manifest=manifest, ledger=host_ledger or {}, config_changes=config_changes,
                reporter=reporter,
                input_stream=input_stream, urlopen=urlopen, environ=env, system_options=system_options, run=run,
            )
        if pending_saved_variables_marker.exists() and not dry_run:
            atomic_delete(pending_saved_variables_marker)
        if install_started_path(paths).exists() and not dry_run:
            atomic_delete(install_started_path(paths))
        if not dry_run:
            # An earlier release's uninstall removed only the state's YAML copy.
            remove_stale_record(state_path)
            _remove_update_check(paths=paths, reporter=reporter, input_stream=input_stream, environ=env, run=run)
            # A boot partition an earlier uninstall left partly written, or a record of QIDI's it kept, is seen to.
            boot_logo.uninstall(paths, reporter=reporter, environ=env, input_stream=input_stream, run=run)
            if paths.restart_marker_path.exists():
                # The restart an uninstall a power cut stopped left pending.
                _restart_after_uninstall(paths=paths, manifest=manifest, reporter=reporter, urlopen=urlopen)
        reporter.emit_nothing_to_uninstall()
        reporter.debug(event="uninstall.complete", action="nothing-to-uninstall")
        return UninstallResult(
            patch_results=(),
            managed_tree_drift=(),
            backup_label=None,
            backup_zip_path=None,
        )

    if any(non_patch_markers.values()) and (state is None or state_invalid):
        if state is None and not state_invalid and install_started_path(paths).exists():
            raise UnfinishedInstallError()
        raise InstalledPackageValidationError()

    assert state is not None
    try:
        if system_ledger_needs_migration(state.system_ledger):
            validate_legacy_system_ledger(state.system_ledger, manifest=manifest, paths=paths, environ=env)
        else:
            validate_system_ledger(state.system_ledger, manifest=manifest, paths=paths)
    except StateValidationError as exc:
        raise InstalledPackageValidationError() from exc
    # What the ledger lost to a QIDI update from a USB drive, the touchscreen, or a firmware zip, so it is undone too.
    recovered = recovered_system_ledger(state.system_ledger, manifest=manifest, paths=paths, environ=env, run=run)
    if recovered is not state.system_ledger:
        from dataclasses import replace
        state = replace(state, system_ledger=recovered)
    validate_source_state(
        state,
        manifest.install.source_patches,
        upgrade_sources=compatibility,
        expected_firmware=current_firmware,
    )

    reporter.status(messages.PERFORMING_UNINSTALL_PREFLIGHT_CHECKS)
    run_uninstall_preflight(
        paths=paths,
        state=state,
        include_line_file=include_line.file,
        state_file_path=manifest.state_file,
        reporter=reporter,
        urlopen=urlopen,
        disk_usage=disk_usage,
    )
    managed_tree_drift = detect_uninstall_managed_tree_drift(
        destination_root=paths.printer_data_root / state.managed_tree.root,
        printer_data_root=paths.printer_data_root,
        state=state,
    )
    reporter.debug(
        event="uninstall.managed_tree_drift.detected",
        drift_records=len(managed_tree_drift),
    )

    restore_system = False
    if not dry_run and not confirm_yes(
        reporter=reporter,
        input_stream=input_stream,
        question=messages.UNINSTALL_CONFIRMATION_PROMPT,
        instruction=messages.UNINSTALL_CONFIRMATION_INSTRUCTION,
        cancel_message=messages.UNINSTALL_CANCELLED,
    ):
        reporter.debug(event="uninstall.cancelled", dry_run=False)
        raise OperationCancelled(messages.UNINSTALL_CANCELLED)
    reboot_authorized = system_options.reboot_host
    if not dry_run:
        restore_system = maybe_prompt_restore_system_optimizations(
            state=state,
            reporter=reporter,
            input_stream=input_stream,
            cli_options=system_options,
        )
        # Asked now, with the other questions, so nothing waits for an answer once the uninstall changes the printer.
        if (restore_system and not reboot_authorized and input_stream is not None
                and ROCKCHIP_ROOT_SYNC_OPERATION in ((state.system_ledger or {}).get("restore_preimages") or {})):
            reboot_authorized = prompt_yes(
                reporter=reporter,
                input_stream=input_stream,
                question=messages.UNINSTALL_REBOOT_PROMPT,
                instruction=messages.UNINSTALL_REBOOT_PROMPT_INSTRUCTION,
            )

    reporter.status(messages.CREATING_BACKUP)
    started_at = utc_now()
    backup_label = build_uninstall_backup_label(
        current_firmware=current_firmware,
        package_version=state.package_version,
        moment=started_at,
    )
    plan = build_uninstall_plan(
        paths=paths,
        manifest=manifest,
        state=state,
        include_line=include_line,
        backup_label=backup_label,
        managed_tree_drift=managed_tree_drift,
        current_firmware=current_firmware,
    )
    reporter.debug(
        event="uninstall.plan.built",
        patches=len(plan.patch_results),
        managed_tree_drift=len(plan.managed_tree_drift),
    )
    if not dry_run and system_ledger_needs_migration(state.system_ledger):
        from dataclasses import replace
        state = replace(
            state,
            system_ledger=migrate_legacy_system_ledger(
                state.system_ledger,
                manifest=manifest,
                paths=paths,
                environ=env,
            ),
        )

    backup_zip_path = None
    if not dry_run:
        existing_backups = list_installer_backups(
            paths.printer_data_root,
            install_label_prefix=manifest.backup.label_prefix,
        )
        reporter.debug(
            event="uninstall.backups.detected",
            existing_backups=len(existing_backups),
            backup_root=paths.backup_root,
        )
        backup_zip_path = create_config_backup(
            printer_data_root=paths.printer_data_root,
            source_directory=manifest.backup.source_directory,
            backup_label=backup_label,
            external_files=tuple(
                (
                    entry.id,
                    entry.destination,
                    paths.managed_klipper_root / entry.destination,
                )
                for entry in state.source_patches
            ),
            external_firmware=state.runtime_firmware,
            # Uninstall doesn't stop for a damaged library: its file goes in as it is.
            extra_members=filament_library.backup_members(paths.printer_data_root, env, keep_damaged=True),
        )
        pruned_backups = prune_installer_backups(
            paths.printer_data_root,
            install_label_prefix=manifest.backup.label_prefix,
            keep_path=backup_zip_path,
        )
        reporter.debug(
            event="uninstall.backup.created",
            backup_label=backup_label,
            backup_zip_path=backup_zip_path,
            pruned_backups=len(pruned_backups),
        )
        if pruned_backups:
            reporter.debug(
                event="uninstall.backup.retention.pruned",
                removed=", ".join(str(path) for path in pruned_backups),
            )

    reporter.status(messages.UNINSTALLING)
    if dry_run:
        _emit_uninstall_dry_run_counters(reporter, state)
        result = UninstallResult(
            patch_results=plan.patch_results,
            managed_tree_drift=plan.managed_tree_drift,
            backup_label=plan.backup_label,
            backup_zip_path=None,
            dry_run=True,
        )
        reporter.emit_uninstall_dry_run(plan=plan)
        reporter.debug(event="uninstall.complete", dry_run=True, backup_label=plan.backup_label)
        return result

    # Before anything else changes, while Klipper and Valve Oil's board tools are as the install left them; a write that
    # wasn't verified stops the uninstall here.
    restore_board_firmware(paths=paths, reporter=reporter, input_stream=input_stream, environ=env, run=run,
                           urlopen=urlopen)
    result = _execute_uninstall(
        paths=paths,
        manifest=manifest,
        reporter=reporter,
        state=state,
        include_line=include_line,
        plan=plan,
        backup_zip_path=backup_zip_path,
        input_stream=input_stream,
        urlopen=urlopen,
        restore_system=restore_system,
        environ=env,
        run=run,
    )
    finalize_legacy_system_ledger_migration(paths)
    return dataclasses.replace(result, reboot_authorized=reboot_authorized)



def build_uninstall_plan(
    *,
    paths: RuntimePaths,
    manifest: Manifest,
    state: InstalledState,
    include_line: EnsureLineSpec,
    backup_label: str,
    managed_tree_drift: tuple[DriftRecord, ...],
    current_firmware: str | None = None,
) -> UninstallPlan:
    ledger = _uninstall_patch_ledger(
        paths=paths, manifest=manifest, state=state, firmware=current_firmware
    )
    patch_results = _collect_uninstall_patch_results(paths=paths, ledger=ledger)
    include_line_intents = _collect_uninstall_include_line_intents(
        paths=paths,
        include_line=include_line,
    )
    managed_tree_intent = ManagedTreeIntent(
        id=manifest.managed_tree.id,
        source=None,
        destination=state.managed_tree.root,
        action="remove",
    )
    return UninstallPlan(
        backup_label=backup_label,
        file_changes=_build_uninstall_file_changes(
            paths=paths,
            ledger=ledger,
            include_line=include_line,
        ),
        managed_tree_intent=managed_tree_intent,
        include_line_intents=include_line_intents,
        patch_results=patch_results,
        managed_tree_drift=managed_tree_drift,
        state_file_intent=StateFileIntent(path=manifest.state_file, action="delete"),
    )



def _execute_uninstall(
    *,
    paths: RuntimePaths,
    manifest: Manifest,
    reporter,
    state: InstalledState,
    include_line: EnsureLineSpec,
    plan: UninstallPlan,
    backup_zip_path,
    input_stream,
    urlopen,
    restore_system: bool,
    environ: dict[str, str],
    run=subprocess.run,
) -> UninstallResult:
    managed_tree_root = paths.printer_data_root / state.managed_tree.root
    include_line_path = paths.printer_data_root / include_line.file
    state_path = paths.printer_data_root / manifest.state_file
    journal = RollbackJournal(
        paths.recovery_sentinel_path,
        printer_data_root=paths.printer_data_root,
        source_directory=manifest.backup.source_directory,
    )
    patch_results = []
    uninstall_counters = _uninstall_counters_template(state)
    uninstall_counters["managed_tree_drift"][0] = 1
    # Removing the VO screen stops it; QIDI's app takes the touchscreen at the end, if an app was on it.
    screen_root = touchscreen.system_root(environ)
    screen_was_running = touchscreen.running(run, screen_root)
    try:
        touched_files = {*state_paths(state_path), include_line_path, saved_variable_verify_marker_path(paths)}
        touched_files.update(paths.printer_data_root / entry.file for entry in state.patch_ledger)
        touched_files.update(change.path for change in plan.file_changes)
        for path in touched_files:
            journal.track_file(path)
        for entry in state.source_patches:
            journal.track_file(paths.managed_klipper_root / entry.destination)
        journal.track_tree(managed_tree_root)
        reporter.debug(
            event="uninstall.rollback.tracking",
            tracked_files=len(touched_files),
            tracked_trees=1,
        )

        source_restores = tuple(entry for entry in state.source_patches if (paths.managed_klipper_root / entry.destination).is_file() and (paths.managed_klipper_root / entry.destination).read_bytes() != entry.original_bytes)
        if source_restores:
            pid, _ = read_printer_info(paths.moonraker_url, urlopen=urlopen)
            journal.track_file(paths.restart_marker_path)
            journal.note_write()
            write_restart_marker(
                paths,
                tuple(
                    (entry.id, entry.destination, entry.original_sha256)
                    for entry in source_restores
                ),
                operation="uninstall",
                process_id=pid,
            )
            for entry in source_restores:
                journal.note_write()
                restore_source_patch(paths=paths, entry=entry)

        patch_results.extend(plan.patch_results)
        apply_file_change_plan(plan.file_changes, journal=journal)
        uninstall_counters["patches"][0] = len(state.patch_ledger)
        reporter.emit_uninstall_counters(**_freeze_counters(uninstall_counters))

        include_changed = any(
            change.path == include_line_path for change in plan.file_changes
        )
        uninstall_counters["include_removal"][0] = int(include_changed)
        reporter.emit_uninstall_counters(**_freeze_counters(uninstall_counters))

        # The config no longer names them. Each is tracked, so a later step that fails puts them back with the config
        # that names them, and Klipper still loads.
        _remove_extra_modules(paths=paths, manifest=manifest, reporter=reporter, journal=journal)

        remove_tree(managed_tree_root, journal)
        uninstall_counters["managed_tree_removal"][0] = 1
        reporter.emit_uninstall_counters(**_freeze_counters(uninstall_counters))

        verify_uninstall_postflight(
            paths=paths,
            state=state,
            patch_results=tuple(patch_results),
            include_line=include_line,
        )
        uninstall_counters["postflight"][0] = 1
        reporter.emit_uninstall_counters(**_freeze_counters(uninstall_counters))

        _undo_host_changes(paths=paths, manifest=manifest, ledger=state.system_ledger, reporter=reporter,
                           input_stream=input_stream, environ=environ, restore_system=restore_system, run=run,
                           urlopen=urlopen, journal=journal)

        if any(path.exists() for path in state_paths(state_path)):
            journal.note_write()
            delete_state_file(state_path)
        _remove_records(paths, journal=journal)
        uninstall_counters["state_remove"][0] = 1
        reporter.emit_uninstall_counters(**_freeze_counters(uninstall_counters))
    except BaseException as exc:
        reporter.debug(
            event="uninstall.failure",
            backup_label=plan.backup_label,
            error_type=type(exc).__name__,
            message=getattr(exc, "message", str(exc)),
            rollback_started=journal.write_started,
        )
        if journal.write_started:
            journal.rollback_or_raise(
                exc, backup_label=plan.backup_label, backup_zip_path=backup_zip_path
            )
        raise

    result = UninstallResult(
        patch_results=tuple(patch_results),
        managed_tree_drift=plan.managed_tree_drift,
        backup_label=plan.backup_label,
        backup_zip_path=backup_zip_path,
    )
    _finish_uninstall(paths=paths, reporter=reporter, input_stream=input_stream, environ=environ, run=run,
                      result=result, screen_root=screen_root, screen_was_running=screen_was_running)
    _restart_after_uninstall(paths=paths, manifest=manifest, reporter=reporter, urlopen=urlopen)
    reporter.debug(
        event="uninstall.complete",
        dry_run=False,
        backup_label=plan.backup_label,
        backup_zip_path=backup_zip_path,
        managed_tree_drift=len(result.managed_tree_drift),
        user_modified_patches=len(
            [item for item in result.patch_results if item.classification == patches.USER_MODIFIED]
        ),
    )
    return result



def _remove_extra_modules(*, paths: RuntimePaths, manifest: Manifest, reporter, journal: RollbackJournal | None) -> None:
    """Valve Oil's modules in QIDI's Klipper, and their earlier names. Without a journal (no configuration of Valve
    Oil's is left to undo), a module a config section still names stays, so Klipper loads what the config asks for."""
    named = None if journal is not None else _sections_named(paths)
    for module in manifest.install.extra_modules:
        target = paths.managed_klipper_root / module.destination
        if named is not None and Path(module.destination).stem in named:
            continue
        if journal is not None and target.is_file() and not target.is_symlink():
            journal.track_file(target)
        if remove_extra_module(paths=paths, module=module) and journal is not None:
            journal.note_write()
    if journal is None:
        return
    for removed in earlier_names.remove_earlier_klipper_modules(
        paths, [module.destination for module in manifest.install.extra_modules], journal=journal
    ):
        reporter.debug(event="uninstall.earlier_module.removed", path=removed)


def _sections_named(paths: RuntimePaths) -> set[str]:
    """The first word of every section header in the config folder's .cfg files: the Klipper modules it loads."""
    names: set[str] = set()
    root = paths.config_root
    if not root.is_dir():
        return names
    for path in root.rglob("*.cfg"):
        try:
            text = path.read_text(encoding="utf-8", errors="replace")
        except OSError:
            continue
        for match in re.finditer(r"(?m)^\[\s*([^\s\]]+)", text):
            names.add(match.group(1))
    return names


def _extra_modules_present(paths: RuntimePaths, manifest: Manifest) -> bool:
    """Whether any of Valve Oil's modules, as this release ships it, is in QIDI's Klipper."""
    for module in manifest.install.extra_modules:
        target = paths.managed_klipper_root / module.destination
        try:
            if target.is_file() and not target.is_symlink() and \
                    target.read_bytes() == (paths.installer_root / module.source).read_bytes():
                return True
        except OSError:
            continue
    return False


def orphaned_host_record(*, paths: RuntimePaths, manifest: Manifest, environ: dict[str, str],
                         run) -> tuple[dict | None, tuple[PatchLedgerEntry, ...]]:
    """What Valve Oil changed that no installed state records any more: the host changes in the copy kept in
    printer_data, with what it lost to a QIDI update recovered (system_optimizations.recovered_system_ledger), or what
    the earlier ledgers and the files under Valve Oil's own names give without it, and the config patches the copy
    holds. The host record is None when it names nothing to undo."""
    if manifest.system_optimizations is None or not system_root_allowed(paths=paths, environ=environ):
        return None, ()
    kept, patch_ledger = None, ()
    try:
        data = json.loads((paths.printer_data_root / KEPT_LEDGER_FILE).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        data = None
    if isinstance(data, dict):
        candidate = data.get("system_ledger")
        try:
            if isinstance(candidate, dict) and not system_ledger_needs_migration(candidate):
                validate_system_ledger(candidate, manifest=manifest, paths=paths)
                kept = candidate
        except StateValidationError:
            kept = None
        patch_ledger = _parse_kept_patches(data.get("patch_ledger"))
    ledger = recovered_system_ledger(kept, manifest=manifest, paths=paths, environ=environ, run=run)
    if not isinstance(ledger, dict) or not ledger.get("restore_preimages"):
        return None, patch_ledger
    try:
        validate_system_ledger(ledger, manifest=manifest, paths=paths)
    except StateValidationError:
        return None, patch_ledger
    return ledger, patch_ledger


def _parse_kept_patches(raw) -> tuple[PatchLedgerEntry, ...]:
    """The config patches the kept copy holds, as the installed state wrote them; none when any is malformed."""
    if not isinstance(raw, list):
        return ()
    entries = []
    for item in raw:
        if not isinstance(item, dict):
            return ()
        try:
            entry = PatchLedgerEntry(**{name: item[name] for name in (
                "id", "file", "section", "option", "expected", "desired", "install_result")})
        except (KeyError, TypeError):
            return ()
        if not all(isinstance(value, str) for value in entry.__dict__.values()) \
                or entry.file.startswith("/") or ".." in Path(entry.file).parts:
            return ()
        entries.append(entry)
    return tuple(entries)


def _kept_patch_changes(*, paths: RuntimePaths, manifest: Manifest, patch_ledger: tuple[PatchLedgerEntry, ...],
                        include_line: EnsureLineSpec, firmware: str | None):
    """The config changes that undo the kept config patches still in place, as a whole uninstall undoes them. A QIDI
    update replaced most of the files they were in, and kept others, such as timelapse.cfg."""
    if not patch_ledger:
        return ()
    entries = tuple(entry for entry in patch_ledger if (paths.printer_data_root / entry.file).is_file())
    try:
        ledger = _uninstall_patch_ledger(paths=paths, manifest=manifest, state=_HostRecord({}, entries),
                                         firmware=firmware)
        return tuple(_build_uninstall_file_changes(paths=paths, ledger=ledger, include_line=include_line))
    except (OSError, klipper_cfg.TargetResolutionError, ValueError):
        return ()


def _uninstall_host_changes(*, paths: RuntimePaths, manifest: Manifest, ledger: dict, config_changes, reporter,
                            input_stream, urlopen, environ: dict[str, str],
                            system_options: SystemOptimizationCliOptions, run) -> UninstallResult:
    """Uninstall with no installed state or macros left: the config patches the kept record names that are still in
    place, Valve Oil's modules in QIDI's Klipper, and the host changes the record names are undone, with the same
    questions as a whole uninstall, and its records go."""
    reporter.line(messages.UNINSTALL_HOST_ONLY)
    if not confirm_yes(
        reporter=reporter,
        input_stream=input_stream,
        question=messages.UNINSTALL_CONFIRMATION_PROMPT,
        instruction=messages.UNINSTALL_CONFIRMATION_INSTRUCTION,
        cancel_message=messages.UNINSTALL_CANCELLED,
    ):
        raise OperationCancelled(messages.UNINSTALL_CANCELLED)
    record = _HostRecord(ledger)
    restore_system = maybe_prompt_restore_system_optimizations(state=record, reporter=reporter,
                                                               input_stream=input_stream, cli_options=system_options)
    reboot_authorized = system_options.reboot_host
    if (restore_system and not reboot_authorized and input_stream is not None
            and ROCKCHIP_ROOT_SYNC_OPERATION in (ledger.get("restore_preimages") or {})):
        reboot_authorized = prompt_yes(reporter=reporter, input_stream=input_stream,
                                       question=messages.UNINSTALL_REBOOT_PROMPT,
                                       instruction=messages.UNINSTALL_REBOOT_PROMPT_INSTRUCTION)
    reporter.status(messages.UNINSTALLING)
    restore_board_firmware(paths=paths, reporter=reporter, input_stream=input_stream, environ=environ, run=run,
                           urlopen=urlopen)
    screen_root = touchscreen.system_root(environ)
    screen_was_running = touchscreen.running(run, screen_root)
    if config_changes:
        journal = RollbackJournal(paths.recovery_sentinel_path, printer_data_root=paths.printer_data_root,
                                  source_directory=manifest.backup.source_directory)
        for change in config_changes:
            journal.track_file(change.path)
        try:
            apply_file_change_plan(config_changes, journal=journal)
        except BaseException as exc:
            if journal.write_started:
                journal.rollback_or_raise(exc, backup_label=None, backup_zip_path=None)
            raise
    _remove_extra_modules(paths=paths, manifest=manifest, reporter=reporter, journal=None)
    _undo_host_changes(paths=paths, manifest=manifest, ledger=ledger, reporter=reporter, input_stream=input_stream,
                       environ=environ, restore_system=restore_system, run=run, urlopen=urlopen, journal=None)
    _remove_records(paths, journal=None)
    result = UninstallResult(patch_results=(), managed_tree_drift=(), backup_label=None, backup_zip_path=None,
                             reboot_authorized=reboot_authorized)
    _finish_uninstall(paths=paths, reporter=reporter, input_stream=input_stream, environ=environ, run=run,
                      result=result, screen_root=screen_root, screen_was_running=screen_was_running)
    _restart_after_uninstall(paths=paths, manifest=manifest, reporter=reporter, urlopen=urlopen)
    reporter.debug(event="uninstall.complete", dry_run=False, action="host-changes-only")
    return result


def _restart_after_uninstall(*, paths: RuntimePaths, manifest: Manifest, reporter, urlopen) -> None:
    """Klipper restarts on what the uninstall left, or the restart an earlier run left pending runs and its marker
    goes."""
    if paths.restart_marker_path.exists():
        maybe_restart_pending_service_if_idle(
            paths=paths,
            allowed_entries=restart_entries(manifest),
            reporter=reporter,
            input_stream=None,
            urlopen=urlopen,
        )
    else:
        maybe_restart_klipper(paths=paths, reporter=reporter, urlopen=urlopen)


class _HostRecord:
    """The parts of an installed state the host restore and the config patches' undoing read."""

    def __init__(self, ledger: dict, patch_ledger: tuple[PatchLedgerEntry, ...] = ()) -> None:
        self.system_ledger = ledger
        self.patch_ledger = patch_ledger


def _undo_host_changes(*, paths: RuntimePaths, manifest: Manifest, ledger, reporter, input_stream,
                       environ: dict[str, str], restore_system: bool, run, urlopen,
                       journal: RollbackJournal | None) -> None:
    """Every host change, and what goes with them, after the configuration no longer uses them."""
    # Enrollment goes before the update check's units, so a check that survives their removal can't install or
    # reconcile anything; a rollback puts it back.
    if journal is not None:
        journal.track_file(enrollment_path(paths))
    if enrollment_path(paths).exists():
        if journal is not None:
            journal.note_write()
        atomic_delete(enrollment_path(paths))
    restore_system_optimizations(
        paths=paths,
        manifest=manifest,
        state=_HostRecord(ledger),
        reporter=reporter,
        input_stream=input_stream,
        environ=environ,
        include_optional=restore_system,
        run=run,
        urlopen=urlopen,
    )
    retire_earlier_host_names(paths=paths, reporter=reporter, input_stream=input_stream, environ=environ, run=run)
    boot_logo.uninstall(paths, reporter=reporter, environ=environ, input_stream=input_stream, run=run)
    # QIDI's touchscreen app is back and writes box.cfg again; the Box monitor and its rule are gone with the host
    # changes, and its records go with them.
    box_config.remove_files(paths)
    # The VO screen's unit went with the host changes. A touchscreen choice an earlier release recorded goes too.
    _remove_vo_screen(paths=paths, reporter=reporter, input_stream=input_stream, environ=environ, run=run)
    # Valve Oil's Klipper is gone with the host changes: the operator's choice, the launcher's record, and Klipper's
    # acknowledgement go with it.
    klipper_tree.remove_state_files(paths.printer_data_root)
    # vo_box_rfid is gone: the filaments it moved out of QIDI's list for being above the nozzle's limit go back.
    for problem in filament_database.restore_removed(paths.printer_data_root):
        reporter.line(f"  QIDI's filaments above the nozzle limit could not all be put back: {problem}.")
    # Stock QIDI code reads only QIDI's file, so the library filaments saved slots use go into it and none of them
    # is an unknown ID that stops Klipper. The library stays for a later install.
    for line in filament_library.export_for_uninstall(printer_data_root=paths.printer_data_root,
                                                      config_root=paths.config_root, environ=environ,
                                                      journal=journal):
        reporter.line(f"  {line}")
    # The camera's crowsnest.conf flag went with the config patches; QIDI's camera entry goes back with it.
    camera.after_uninstall(paths, reporter=reporter, urlopen=urlopen)
    # The 12-hour clock the status service set from the time zone, while nobody has changed it.
    printer_clock.restore_at_uninstall(paths, reporter=reporter, urlopen=urlopen)


def _remove_records(paths: RuntimePaths, *, journal: RollbackJournal | None) -> None:
    """The kept record of the host changes, once they are undone and the installed state is gone, and the markers an
    install left."""
    remove_system_ledger_copy(paths)
    for marker in (saved_variable_verify_marker_path(paths), install_started_path(paths)):
        if marker.exists():
            if journal is not None:
                journal.note_write()
            atomic_delete(marker)


def _finish_uninstall(*, paths: RuntimePaths, reporter, input_stream, environ, run, result: UninstallResult,
                      screen_root, screen_was_running: bool) -> None:
    maybe_remove_addons(paths=paths, reporter=reporter, input_stream=input_stream, environ=environ, run=run)
    reporter.emit_uninstall_success(
        patch_results=result.patch_results,
        managed_tree_drift=result.managed_tree_drift,
    )
    _remove_update_check(paths=paths, reporter=reporter, input_stream=input_stream, environ=environ, run=run)
    _remove_firmware_delivery_state(paths=paths, reporter=reporter, input_stream=input_stream, environ=environ, run=run)
    _give_touchscreen_to_qidi(paths=paths, reporter=reporter, input_stream=input_stream, environ=environ, run=run,
                              root=screen_root, was_running=screen_was_running)


def detect_patch_markers(*, paths: RuntimePaths, state: InstalledState) -> dict[str, bool]:
    markers = {}
    for entry in state.patch_ledger:
        path = paths.printer_data_root / entry.file
        if not path.exists():
            markers[entry.id] = False
            continue
        try:
            text = klipper_cfg.read_text(path)
            if entry.option == "__section__":
                current = _section_text_or_deleted(text, entry.section)
            else:
                current = klipper_cfg.resolve_unique_option(text, entry.section, entry.option).value
        except klipper_cfg.TargetResolutionError:
            markers[entry.id] = False
            continue
        markers[entry.id] = current == entry.desired
    return markers



def _remove_update_check(*, paths: RuntimePaths, reporter, input_stream, environ, run) -> None:
    """Enrollment first, then what the check found waiting and its own records, then any units of the check that the
    host restore left: an earlier release's, or those of an install with nothing left to uninstall."""
    try:
        atomic_delete(enrollment_path(paths))
    except OSError:
        pass
    remove_status(paths)
    remove_auto_update_state(paths)
    update_check.remove_files(paths)
    update_folder.remove_copy(paths)
    update_window.remove_settings(paths)
    if system_root_allowed(paths=paths, environ=environ):
        printer_time_zone.restore_at_uninstall(paths, reporter=reporter, environ=environ, run=run)
    try:
        set_experimental_updates(paths, False)
    except OSError:
        pass
    if not auto_updates_configured(environ):
        return
    try:
        password = authenticate_sudo(run=run, environ=environ, reporter=reporter, input_stream=input_stream)
    except SudoError as exc:
        reporter.line(f"{messages.AUTO_UPDATE_DISABLE_FAILED} {exc.message}")
        return
    remove_auto_update_units(environ=environ, run=run, password=password)



def _remove_vo_screen(*, paths: RuntimePaths, reporter, input_stream, environ, run) -> None:
    """A touchscreen choice an earlier release left goes with the VO screen. Its unit and files go with the other host
    patches."""
    try:
        touchscreen.retire_choice(paths.printer_data_root)
    except OSError:
        pass  # with the VO screen gone, QIDI's app starts whatever the record says


def _give_touchscreen_to_qidi(*, paths: RuntimePaths, reporter, input_stream, environ, run, root, was_running) -> None:
    """Once everything else is undone: QIDI's app starts, if a touchscreen app ran when the uninstall began and none
    runs now. With the VO screen gone, QIDI's app is the one the touchscreen helper starts."""
    if not was_running or touchscreen.running(run, root):
        return
    try:
        password = authenticate_sudo(run=run, environ=environ, reporter=reporter, input_stream=input_stream)
        touchscreen.start(paths, sudo=lambda command: run_sudo(command, run=run, password=password, timeout=120),
                          root=root)
    except (SudoError, touchscreen.TouchscreenError) as exc:
        reporter.line(messages.QIDI_APP_NOT_STARTED.format(reason=getattr(exc, "message", None) or exc))


def _remove_firmware_delivery_state(*, paths: RuntimePaths, reporter, input_stream, environ, run) -> None:
    """Board admission, Box holds, the last firmware update's result, and the firmware update's unit go too, so a
    later install counts as a new one and reads every board again. The boards' firmware was put back first
    (board_restore)."""
    for name in (ADMISSION_FILE, HOLD_FILE):
        try:
            atomic_delete(paths.printer_data_root / name)
        except OSError:
            pass
    firmware_update.remove_files(paths)
    units = [(firmware_update.unit_path(environ),
              lambda **kwargs: firmware_update.remove_unit(**kwargs, environ=environ)),
             (thr_firmware.SYSTEMD_DIR / thr_firmware.RESCUE_UNIT, thr_firmware.remove_rescue_unit)]
    if not any(target.exists() for target, _ in units):
        return
    try:
        password = authenticate_sudo(run=run, environ=environ, reporter=reporter, input_stream=input_stream)
    except SudoError as exc:
        reporter.line(f"{firmware_update.UNIT} and {thr_firmware.RESCUE_UNIT} were not removed: {exc.message}")
        return
    for target, remove in units:
        if target.exists():
            remove(run=run, password=password)


def _uninstall_patch_ledger(
    *, paths: RuntimePaths, manifest: Manifest, state: InstalledState, firmware: str | None
) -> tuple[PatchLedgerEntry, ...]:
    """Option patches whose desired value is QIDI's own for the installed firmware stay at it.

    A QIDI firmware update doesn't rewrite the config, so these patches bring a printer that came from older
    firmware up to QIDI's newer values; uninstall leaves QIDI's current value instead of the older one.
    """
    printer = manifest.printer_for_firmware(firmware) if firmware else None
    stock_root = paths.installer_root / printer.stock_snapshot(firmware) if printer is not None else None
    ledger = []
    for entry in state.patch_ledger:
        if entry.option == "__section__" and patches.is_section_hash(entry.expected):
            # An install that found the section already deleted recorded only its hash: put QIDI's text back,
            # or leave it deleted when the bundle has no copy, rather than writing the hash into the file.
            stock = (
                patches.stock_section_text(stock_root, entry.file, entry.section, entry.expected)
                if stock_root is not None
                else None
            )
            entry = dataclasses.replace(entry, expected=stock if stock is not None else patches.SECTION_DELETED)
        elif (
            stock_root is not None
            and entry.option != "__section__"
            and entry.expected != entry.desired
            and _stock_option_value(stock_root / entry.file, entry) == entry.desired
        ):
            entry = dataclasses.replace(entry, expected=entry.desired)
        ledger.append(entry)
    return tuple(ledger)


def _stock_option_value(path, entry: PatchLedgerEntry) -> str | None:
    try:
        return klipper_cfg.resolve_unique_option(
            klipper_cfg.read_text(path), entry.section, entry.option
        ).value
    except (OSError, klipper_cfg.TargetResolutionError):
        return None


def _collect_uninstall_patch_results(
    *, paths: RuntimePaths, ledger: tuple[PatchLedgerEntry, ...]
) -> tuple:
    results = []
    for entry in ledger:
        path = paths.printer_data_root / entry.file
        text = klipper_cfg.read_text(path)
        if entry.option == "__section__":
            current = _section_text_or_deleted(text, entry.section)
            results.append(patches.classify_uninstall_patch(current, entry))
        else:
            current = klipper_cfg.option_value(
                text, entry.section, entry.option, absent_ok=patches.expects_absent(entry)
            )
            results.append(patches.classify_uninstall_patch(current, entry))
    return tuple(results)


def _build_uninstall_file_changes(
    *, paths: RuntimePaths, ledger: tuple[PatchLedgerEntry, ...], include_line: EnsureLineSpec
):
    file_plan = FileChangePlan()
    for entry in ledger:
        path = paths.printer_data_root / entry.file
        text = file_plan.text(path)
        if entry.option == "__section__":
            current = _section_text_or_deleted(text, entry.section)
            result = patches.classify_uninstall_patch(current, entry)
            if result.classification == patches.UNINSTALL_REVERTED:
                file_plan.replace_text(path, klipper_cfg.append_section(text, result.expected))
        else:
            current = klipper_cfg.option_value(
                text, entry.section, entry.option, absent_ok=patches.expects_absent(entry)
            )
            result = patches.classify_uninstall_patch(current, entry)
            if result.classification == patches.UNINSTALL_REVERTED:
                file_plan.replace_text(
                    path,
                    klipper_cfg.set_option_value(
                        text, entry.section, entry.option, result.expected
                    ),
                )
    path = paths.printer_data_root / include_line.file
    if path.exists():
        text = file_plan.text(path)
        new_text = remove_active_line(text, include_line.line)
        if new_text != text:
            file_plan.replace_text(path, new_text)
    # Chopper tuning's X/Y registers leave printer.cfg's SAVE_CONFIG block with its module, which homed X/Y on the
    # stock registers.
    path = paths.printer_data_root / "config/printer.cfg"
    if path.exists():
        text = file_plan.text(path)
        new_text = saved_calibration.without_chopper_registers(text)
        if new_text != text:
            file_plan.replace_text(path, new_text)
    return file_plan.changes()


def _section_text_or_deleted(text: str, section: str) -> str:
    try:
        return klipper_cfg.resolve_unique_section(text, section).text
    except klipper_cfg.TargetResolutionError as exc:
        if exc.reason == "missing":
            return patches.SECTION_DELETED
        raise



def _collect_uninstall_include_line_intents(
    *,
    paths: RuntimePaths,
    include_line: EnsureLineSpec,
) -> tuple[IncludeLineIntent, ...]:
    include_line_path = paths.printer_data_root / include_line.file
    text = klipper_cfg.read_text(include_line_path)
    return (
        IncludeLineIntent(
            id=include_line.id,
            file=include_line.file,
            line=include_line.line,
            after=None,
            action="remove"
            if has_active_line(text, include_line.line)
            else "already_absent",
        ),
    )



def _uninstall_counters_template(state: InstalledState) -> dict[str, list[int]]:
    return {
        "patches": [0, len(state.patch_ledger)],
        "include_removal": [0, 1],
        "managed_tree_drift": [0, 1],
        "managed_tree_removal": [0, 1],
        "postflight": [0, 1],
        "state_remove": [0, 1],
    }



def _emit_uninstall_dry_run_counters(reporter, state: InstalledState) -> None:
    counters = _uninstall_counters_template(state)
    counters["managed_tree_drift"][0] = counters["managed_tree_drift"][1]
    for name in ("patches", "include_removal", "managed_tree_removal", "postflight", "state_remove"):
        counters[name][0] = counters[name][1]
        reporter.emit_uninstall_counters(**_freeze_counters(counters))



def _freeze_counters(counters: dict[str, list[int]]) -> dict[str, tuple[int, int]]:
    return {name: (value[0], value[1]) for name, value in counters.items()}
