from __future__ import annotations

from .errors import InstallerError


OPERATION = "moonraker_spoolman_box_slots"
FILE = "/home/qidi/moonraker/moonraker/components/spoolman.py"
RESTART_SERVICE = "moonraker.service"

# QIDI ships Moonraker 0.9.3's Spoolman component unchanged. Upstream later fixed two problems that a QIDI Box hits
# (Arksine/moonraker b3f9566 and 06cdffa): usage after a filament change was charged only once the extruder passed
# the furthest point the previous spool reached, so every Box unload's extruder pull went uncharged on the new spool,
# and Tornado before 6.5, which QIDI ships, can drop a pinged websocket early. The ready handler also seeds the last
# extruder position, because vo_spoolman switches spools as soon as Klipper starts, before the toolhead reports a
# move. A spool picked in Fluidd while a Box slot is loaded is passed to vo_spoolman as that slot's spool.
IMPORT_STOCK = (
    "import tornado.websocket as tornado_ws",
    "from ..common import RequestType, HistoryFieldData",
)
IMPORT_PATCHED = (
    "import tornado.websocket as tornado_ws",
    "from tornado import version_info as tornado_version",
    "from ..common import RequestType, HistoryFieldData",
)
INIT_STOCK = (
    "        self._highest_epos: float = 0",
    '        self._current_extruder: str = "extruder"',
)
INIT_PATCHED = (
    "        self._highest_epos: float = 0",
    "        self._last_epos: float = 0",
    "        self._vo_slot_tasks: set = set()",
    '        self._current_extruder: str = "extruder"',
)
PING_STOCK = (
    "                    ping_interval=20.,",
    "                    ping_timeout=60.",
)
PING_PATCHED = (
    "                    # vo: Tornado before 6.5 can close a pinged websocket early",
    "                    ping_interval=None if tornado_version < (6, 5) else 20.",
)
READY_STOCK = ("            self._highest_epos = initial_e_pos",)
READY_PATCHED = ("            self._highest_epos = self._last_epos = initial_e_pos",)
STATUS_STOCK = (
    '        epos: float = toolhead.get("position", [0, 0, 0, self._highest_epos])[3]',
    '        extr = toolhead.get("extruder", self._current_extruder)',
)
STATUS_PATCHED = (
    '        epos: float = toolhead.get("position", [0, 0, 0, self._highest_epos])[3]',
    "        self._last_epos = epos",
    '        extr = toolhead.get("extruder", self._current_extruder)',
)
SET_STOCK = (
    "        self.database.insert_item(DB_NAMESPACE, ACTIVE_SPOOL_KEY, spool_id)",
    "        self.server.send_event(",
)
SET_PATCHED = (
    "        self.database.insert_item(DB_NAMESPACE, ACTIVE_SPOOL_KEY, spool_id)",
    "        # vo: charge the new spool from the current extruder position",
    "        self._highest_epos = self._last_epos",
    "        self.server.send_event(",
)
REQUEST_STOCK = (
    '            spool_id = web_request.get_int("spool_id", None)',
    "            self.set_active_spool(spool_id)",
    "        # For GET requests we will simply return the spool_id",
    '        return {"spool_id": self.spool_id}',
)
REQUEST_PATCHED = (
    '            spool_id = web_request.get_int("spool_id", None)',
    "            self.set_active_spool(spool_id)",
    "            # vo: a spool picked while a QIDI Box slot is loaded is that slot's spool",
    "            task = self.eventloop.create_task(self._vo_assign_loaded_slot(spool_id))",
    "            self._vo_slot_tasks.add(task)",
    "            task.add_done_callback(self._vo_slot_tasks.discard)",
    "        # For GET requests we will simply return the spool_id",
    '        return {"spool_id": self.spool_id}',
    "",
    "    async def _vo_assign_loaded_slot(self, spool_id: Optional[int]) -> None:",
    "        try:",
    "            result = await self.klippy_apis.query_objects(",
    '                {"vo_spoolman": ["loaded_slot"]}, default={}',
    "            )",
    '            if result.get("vo_spoolman", {}).get("loaded_slot") is None:',
    "                return",
    "            await self.klippy_apis.run_gcode(",
    '                f"VO_SPOOLMAN_SLOT SPOOL={spool_id or 0}"',
    "            )",
    "        except Exception:",
    '            logging.exception("Unable to assign the spool to the loaded QIDI Box slot")',
)
# vo_spoolman asks, for each QIDI Box slot read with a tag, which spool Spoolman 0.27 or later links the tag's UID to,
# and is answered with _VO_SPOOLMAN_TAG: the spool, or 0 for none, for Spoolman unreachable, or for an earlier Spoolman.
# An earlier Spoolman ignores the tag filter and lists every spool, so only a spool listing the UID among its tags counts.
REMOTE_STOCK = (
    "        self.server.register_remote_method(",
    '            "spoolman_set_active_spool", self.set_active_spool',
    "        )",
)
REMOTE_PATCHED = (
    "        self.server.register_remote_method(",
    '            "spoolman_set_active_spool", self.set_active_spool',
    "        )",
    "        # vo: the Spoolman spool linked to a QIDI Box slot's spool tag",
    "        self.server.register_remote_method(",
    '            "vo_spoolman_find_tag", self._vo_find_tag',
    "        )",
)
FIND_STOCK = ("    async def _handle_status_request(self, web_request: WebRequest) -> Dict[str, Any]:",)
FIND_PATCHED = (
    "    def _vo_find_tag(self, slot: int, tag: str, uid: str) -> None:",
    "        task = self.eventloop.create_task(self._vo_answer_tag(slot, tag, uid))",
    "        self._vo_slot_tasks.add(task)",
    "        task.add_done_callback(self._vo_slot_tasks.discard)",
    "",
    "    async def _vo_answer_tag(self, slot: int, tag: str, uid: str) -> None:",
    "        if (",
    "            type(slot) is not int or not 0 <= slot <= 16",
    '            or not isinstance(tag, str) or re.fullmatch(r"[0-9a-f]{8}", tag) is None',
    '            or not isinstance(uid, str) or re.fullmatch(r"(?:[0-9A-F]{2}){4,10}", uid) is None',
    "        ):",
    "            return",
    "        spool_id = 0",
    "        try:",
    "            if self.ws_connected:",
    "                response = await self.http_client.get(",
    '                    f"{self.spoolman_url}/v1/spool?tag={uid}",',
    "                    connect_timeout=1., request_timeout=3., enable_cache=False",
    "                )",
    "                spools = [] if response.has_error() else response.json()",
    "                for spool in spools if isinstance(spools, list) else []:",
    '                    tags = spool.get("tags") if isinstance(spool, dict) else None',
    '                    if isinstance(tags, list) and any(isinstance(t, dict) and t.get("uid") == uid for t in tags):',
    '                        spool_id = spool["id"] if type(spool.get("id")) is int else 0',
    "                        break",
    "        except Exception:",
    '            logging.exception("Unable to find the spool of a QIDI Box spool tag")',
    "        try:",
    "            await self.klippy_apis.run_gcode(",
    '                f"_VO_SPOOLMAN_TAG SLOT={slot} TAG={tag} SPOOL={spool_id}"',
    "            )",
    "        except Exception:",
    '            logging.exception("Unable to give the QIDI Box slot its tag\'s spool")',
    "",
    "    async def _handle_status_request(self, web_request: WebRequest) -> Dict[str, Any]:",
)
# Spool changes from Spoolman's websocket go to Moonraker's clients, so a browser that can't reach Spoolman still sees
# them, and the status reply says so: Valve Oil UI polls only a Moonraker without it.
NOTIFY_STOCK = ('        self.server.register_notification("spoolman:spoolman_status_changed")',)
NOTIFY_PATCHED = NOTIFY_STOCK + ('        self.server.register_notification("vo_spoolman:spool_changed", "vo_spoolman_changed")',)
DECODE_STOCK = (
    '        if event.get("resource") != "spool":',
    "            return",
    '        if self.spool_id is not None and event.get("type") == "deleted":',
)
DECODE_PATCHED = DECODE_STOCK[:2] + (
    '        self.server.send_event("vo_spoolman:spool_changed", event)',
) + DECODE_STOCK[2:]
CHANGES_STOCK = ('            "pending_reports": pending,',)
CHANGES_PATCHED = CHANGES_STOCK + ('            "vo_spool_changes": True,',)
# Replace the previous lookup only after recognizing the whole installed patch.
SCAN_PATCHED = tuple(r'''
    def _vo_find_tag(self, slot, tag, uid, request=None, profile=None, weight=None, link=None, report=True):
        if (type(slot) is not int or not 0 <= slot <= 16
                or not isinstance(tag, str) or not re.fullmatch("[0-9a-f]{8}", tag)
                or not isinstance(uid, str) or not re.fullmatch("(?:[0-9A-F]{2}){4,10}", uid)
                or (request is not None and (not isinstance(request, str) or not re.fullmatch("[0-9a-f]{16}", request)))
                or (weight is not None and (type(weight) is not int or not 0 <= weight <= 100000))
                or (link is not None and (type(link) is not int or link <= 0))):
            return
        task = self.eventloop.create_task(self._vo_answer_tag(slot, tag, uid, request, profile, weight, link, report))
        self._vo_slot_tasks.add(task)
        task.add_done_callback(self._vo_slot_tasks.discard)

    async def _vo_answer_tag(self, slot, tag, uid, request, profile, weight, link, report):
        spool, note = 0, ""
        try:
            if self.ws_connected and not self.is_closing:
                if request is None:  # Klipper has not restarted since the update
                    spool = await self._vo_lookup(uid)
                else:
                    async with self._vo_registration:
                        spool, note = await self._vo_scan(slot, uid, request, profile, weight, link, report)
        except Exception:
            logging.warning("Could not register the QIDI Box tag in slot %d", slot)
            if weight is not None or link is not None:
                note = " CHECK=1"
        if not self.is_closing:
            try:
                suffix = f" READ={request}" if request else ""
                await self.klippy_apis.run_gcode(f"_VO_SPOOLMAN_TAG SLOT={slot} TAG={tag} SPOOL={spool}{suffix}{note}")
            except Exception:
                logging.warning("Could not return the spool for QIDI Box slot %d", slot)

    async def _vo_lookup(self, uid):
        # Servers before 0.27 ignore the tag filter and return every spool.
        response = await self.http_client.get(
            f"{self.spoolman_url}/v1/spool?tag={uid}", connect_timeout=1., request_timeout=3., enable_cache=False
        )
        rows = [] if response.has_error() else response.json()
        for spool in rows if isinstance(rows, list) else []:
            tags = spool.get("tags") if isinstance(spool, dict) else None
            if isinstance(tags, list) and not spool.get("archived"):
                if not any(isinstance(t, dict) and t.get("uid") == uid for t in tags):
                    continue
                return self._vo_id(spool)
        return await self._vo_extra(uid)

    async def _vo_extra(self, uid):
        """The spool whose card_uids extra lists UID, as tools that provision OpenSpool tags record it without
        linking a Spoolman tag; 0 for none."""
        try:
            response = await self.http_client.get(
                f"{self.spoolman_url}/v1/spool", connect_timeout=1., request_timeout=3., enable_cache=False
            )
            rows = [] if response is None or response.has_error() else response.json()
        except Exception:
            rows = []
        for spool in rows if isinstance(rows, list) else []:
            if not spool.get("archived") and self._vo_extra_uid(spool, uid):
                return self._vo_id(spool)
        return 0

    @staticmethod
    def _vo_extra_uid(spool, uid):
        extra = spool.get("extra") if isinstance(spool, dict) else None
        value = extra.get("card_uids") if isinstance(extra, dict) else None
        if not isinstance(value, str):
            return False
        if len(value) >= 2 and value[0] == '"' and value[-1] == '"':
            value = value[1:-1]  # a JSON string of the list, as provisioning tools write it
        return uid in value.replace(":", "").replace(" ", "").upper().split(",")

    @staticmethod
    def _vo_id(row):
        value = row["id"]
        if type(value) is not int or value <= 0:
            raise ValueError("Invalid Spoolman ID")
        return value

    async def _vo_scan(self, slot, uid, request, profile, weight, link, report=True):
        import hashlib
        instance = self.server.get_app_args()["instance_uuid"]
        reader = f"vo-{hashlib.sha256(instance.encode()).hexdigest()[:12]}-{'usb' if slot == 16 else slot // 2}"
        pair = "AB" if slot % 4 < 2 else "CD"
        name = "External spool" if slot == 16 else f"QIDI Box {slot // 4 + 1} {pair}"
        scan = {"uid": uid, "reader_id": reader, "name": name}
        layout = profile.get("format") if isinstance(profile, dict) else None
        if layout in ("qidi", "anycubic", "elegoo", "bambu", "creality", "tigertag", "opentag3d", "openspool"):
            scan["format"] = layout

        async def api(path, body=None):
            if body is not None:
                state = await self.klippy_apis.query_objects({"vo_spoolman": ["tag_reads"]}, default={})
                if state.get("vo_spoolman", {}).get("tag_reads", {}).get(f"slot{slot}") != request:
                    raise ValueError("Superseded tag read")
            if not self.ws_connected or self.is_closing:
                raise ValueError("Disconnected")
            response = await self.http_client.request(
                method="GET" if body is None else "POST", url=f"{self.spoolman_url}/v1/{path}",
                body=body, connect_timeout=1., request_timeout=3., enable_cache=False
            )
            if path == "tag/scan" and response.status_code in (404, 405):
                return None
            if not 200 <= response.status_code < 300:
                raise ValueError("Spoolman request failed")
            result = response.json()
            if result is None:
                raise ValueError("Missing Spoolman response")
            return result

        if report:
            match = await api("tag/scan", scan)
            if match is None:
                return await self._vo_lookup(uid), ""
            if match["uid"] != uid or match["reader_id"] != reader:
                raise ValueError("Wrong scan")
            if match["matched_spool_id"] is not None:
                spool = match["spool"]
                if (self._vo_id(spool) != match["matched_spool_id"] or spool.get("archived") is not False
                        or not any(t["uid"] == uid for t in spool["tags"])):
                    return 0, " CHECK=1"
                return spool["id"], ""
            if match["matched_filament_id"] is not None or match.get("filament") or match.get("spool"):
                return 0, " CHECK=1"
            spool = await self._vo_extra(uid)
            if spool:
                return spool, ""
            if link is None and weight is None:
                return 0, ""
        # Recheck both kinds of owner without generating a second reader event.
        async def owner():
            spools = await api(f"spool?tag={uid}&allow_archived=true")
            if spools != []:
                spool, = spools
                if spool["archived"] is not False or not any(t["uid"] == uid for t in spool["tags"]):
                    return 0, " CHECK=1"
                if link is not None and link != self._vo_id(spool):
                    return 0, " CHECK=1"
                return self._vo_id(spool), ""
            if await api(f"filament?tag={uid}") != []:
                return 0, " CHECK=1"
            return None

        if not report:
            existing = await owner()
            if existing is not None:
                return existing

        # A spool POST and its tag link are separate transactions. Never POST twice
        # after a lost reply. Resume only a known spool in this same inventory.
        key = "vo_pending_" + hashlib.sha256((self.spoolman_url + "\0" + uid).encode()).hexdigest()
        pending = await self.database.get_item(DB_NAMESPACE, key, None)
        if link is None:
            if pending == 0:
                return 0, " CHECK=1"
            if pending is None:
                if not profile:
                    return 0, " CHECK=1"
                filament, grams = await self._vo_filament(api, profile, weight)
                if type(grams) not in (int, float) or not 0 < grams <= 100000:
                    return 0, ""
                # A different reader may have registered it during catalog lookup.
                existing = await owner()
                if existing is not None:
                    return existing
                await self.database.insert_item(DB_NAMESPACE, key, 0)
                created = await api("spool", {"filament_id": filament, "initial_weight": grams})
                pending = self._vo_id(created)
                await self.database.insert_item(DB_NAMESPACE, key, pending)
            link = pending
        if type(link) is not int or link <= 0:
            raise ValueError("Invalid spool")
        spool = await api(f"spool/{link}")
        if self._vo_id(spool) != link or spool["archived"] is not False or (link == pending and spool["tags"]):
            return 0, " CHECK=1"
        await api(f"spool/{link}/tag", {k: scan[k] for k in ("uid", "format") if k in scan})
        spool = await api(f"spool/{link}")
        if self._vo_id(spool) != link or spool["archived"] is not False or not any(t["uid"] == uid for t in spool["tags"]):
            return 0, " CHECK=1"
        if pending is not None:
            await self.database.delete_item(DB_NAMESPACE, key)
        return link, ""

    async def _vo_filament(self, api, profile, weight):
        vendor, name, material = (profile[k] for k in ("vendor", "name", "material"))
        colors = profile["colors"]
        if (not all(isinstance(s, str) and s.strip() and s.isprintable() and len(s) <= 64
                    for s in (vendor, name, material)) or not isinstance(colors, list) or not 1 <= len(colors) <= 4
                or not all(isinstance(c, str) and re.fullmatch("[0-9A-Fa-f]{6}", c) for c in colors)):
            raise ValueError("Incomplete tag")
        if name.casefold().startswith(vendor.casefold() + " "):
            name = name[len(vendor) + 1:]
        variants = [v for v in await api("vendor") if v["name"].casefold() == vendor.casefold()]
        color = "color_hex" if len(colors) == 1 else "multi_color_hexes"
        rgb = ",".join(colors).upper()
        if variants:
            row, = variants
            vendor_id = self._vo_id(row)
            matches = [f for f in await api(f"filament?vendor.id={vendor_id}")
                       if (f.get("vendor") or {}).get("id") == vendor_id and f.get("diameter") == 1.75
                       and (f.get("name") or "").casefold() == name.casefold()
                       and (f.get("material") or "").casefold() == material.casefold()
                       and (f.get(color) or "").upper() == rgb]
            if matches:
                row, = matches
                return self._vo_id(row), weight or row.get("weight")
        if not weight:
            return None, None
        # Approximate densities in g/cm³, as for Spoolman's own tag imports.
        density = {"PLA": 1.24, "PETG": 1.27, "ABS": 1.04, "ASA": 1.07, "TPU": 1.21,
                   "PA6": 1.14, "PA12": 1.01, "PC": 1.20, "PCTG": 1.23, "HIPS": 1.04, "PVA": 1.23}
        item = {"name": name, "material": material, color: rgb, "diameter": 1.75,
                "density": density.get(material.upper(), 1.24)}
        if len(colors) > 1:
            item["multi_color_direction"] = "coaxial"
        if not variants:
            vendor_id = self._vo_id(await api("vendor", {"name": vendor}))
        item["vendor_id"] = vendor_id
        return self._vo_id(await api("filament", item)), weight

'''.splitlines()[1:]) + FIND_STOCK
SCAN_REMOTE = REMOTE_PATCHED + ("        self._vo_registration = asyncio.Lock()",)
# The card_uids lookup this generation adds, which the one release 26.12.17.2 installed does not have, and the
# _vo_id definition its removal leaves behind.
_VO_EXTRA_METHODS = '''    async def _vo_extra(self, uid):
        """The spool whose card_uids extra lists UID, as tools that provision OpenSpool tags record it without
        linking a Spoolman tag; 0 for none."""
        try:
            response = await self.http_client.get(
                f"{self.spoolman_url}/v1/spool", connect_timeout=1., request_timeout=3., enable_cache=False
            )
            rows = [] if response is None or response.has_error() else response.json()
        except Exception:
            rows = []
        for spool in rows if isinstance(rows, list) else []:
            if not spool.get("archived") and self._vo_extra_uid(spool, uid):
                return self._vo_id(spool)
        return 0

    @staticmethod
    def _vo_extra_uid(spool, uid):
        extra = spool.get("extra") if isinstance(spool, dict) else None
        value = extra.get("card_uids") if isinstance(extra, dict) else None
        if not isinstance(value, str):
            return False
        if len(value) >= 2 and value[0] == '"' and value[-1] == '"':
            value = value[1:-1]  # a JSON string of the list, as provisioning tools write it
        return uid in value.replace(":", "").replace(" ", "").upper().split(",")

    @staticmethod
    def _vo_id(row):'''
_VO_ID_DEF = '''    @staticmethod
    def _vo_id(row):'''
# Patched by releases before 26.12.06.1, which had no tag lookup.
EARLIER_BLOCKS = (
    (IMPORT_STOCK, IMPORT_PATCHED),
    (INIT_STOCK, INIT_PATCHED),
    (PING_STOCK, PING_PATCHED),
    (READY_STOCK, READY_PATCHED),
    (STATUS_STOCK, STATUS_PATCHED),
    (SET_STOCK, SET_PATCHED),
    (REQUEST_STOCK, REQUEST_PATCHED),
)
PREVIOUS_BLOCKS = EARLIER_BLOCKS + ((REMOTE_STOCK, REMOTE_PATCHED), (FIND_STOCK, FIND_PATCHED))
BLOCKS = PREVIOUS_BLOCKS + ((NOTIFY_STOCK, NOTIFY_PATCHED), (DECODE_STOCK, DECODE_PATCHED), (CHANGES_STOCK, CHANGES_PATCHED))


class MoonrakerSpoolmanError(InstallerError):
    pass


def patch_spoolman(text: str) -> str:
    newline = "\r\n" if "\r\n" in text else "\n"
    blocks = [(newline.join(stock) + newline, newline.join(patched) + newline) for stock, patched in BLOCKS]

    def is_patched(stock: str, patched: str) -> bool:
        return text.count(patched) == 1 and text.count(stock) == patched.count(stock)

    def is_stock(stock: str, patched: str) -> bool:
        return text.count(stock) == 1 and text.count(patched) == 0

    recognized = "class SpoolManager:" in text and 'ACTIVE_SPOOL_KEY = "spoolman.spool_id"' in text
    # Normalize a current install to the previous version for the same exact checks.
    scans = newline.join(SCAN_PATCHED) + newline
    remote = newline.join(SCAN_REMOTE) + newline
    # The scan generations earlier releases installed, each this one with the card_uids lookup taken out:
    # 26.12.17.2's own still accepts slot 16, and 26.12.14.1 through 26.12.17.1 reject it. Recognizing both lets
    # an install written by any of those releases upgrade instead of being refused.
    scans_lf = "\n".join(SCAN_PATCHED) + "\n"
    scans_17_2_lf = (
        scans_lf.replace(_VO_EXTRA_METHODS, _VO_ID_DEF, 1)
        .replace("        return await self._vo_extra(uid)\n", "        return 0\n", 1)
        .replace(
            "            spool = await self._vo_extra(uid)\n"
            "            if spool:\n"
            '                return spool, ""\n'
            "            if link is None and weight is None:\n",
            "            if link is None and weight is None:\n",
            1,
        )
    )
    scans_pre_17_2_lf = (
        scans_17_2_lf.replace("not 0 <= slot <= 16", "not 0 <= slot < 16", 1)
        .replace('-{\'usb\' if slot == 16 else slot // 2}"', '-{slot // 2}"', 1)
        .replace('        name = "External spool" if slot == 16 else f"QIDI Box {slot // 4 + 1} {pair}"\n', "", 1)
        .replace(
            '        scan = {"uid": uid, "reader_id": reader, "name": name}\n',
            '        scan = {"uid": uid, "reader_id": reader, "name": f"QIDI Box {slot // 4 + 1} {pair}"}\n',
            1,
        )
        .replace(', "tigertag", "opentag3d", "openspool")', ', "tigertag", "opentag3d")', 1)
    )
    earlier_scans = (
        (scans, remote),
        (scans_17_2_lf[:-1].replace("\n", newline) + newline, remote),
        (scans_pre_17_2_lf[:-1].replace("\n", newline) + newline, remote),
    )
    for installed_scans, installed_remote in earlier_scans:
        if installed_scans in text and installed_remote in text:
            text = text.replace(installed_scans, newline.join(FIND_PATCHED) + newline, 1)
            text = text.replace(installed_remote, newline.join(REMOTE_PATCHED) + newline, 1)
            break
    for boundary in (len(BLOCKS), len(PREVIOUS_BLOCKS), len(EARLIER_BLOCKS), 0):
        if recognized and all((is_patched if i < boundary else is_stock)(*block)
                              for i, block in enumerate(blocks)):
            result = text
            for stock, patched in blocks[boundary:]:
                result = result.replace(stock, patched, 1)
            result = result.replace(newline.join(FIND_PATCHED) + newline, scans, 1)
            result = result.replace(newline.join(REMOTE_PATCHED) + newline, remote, 1)
            compile(result, "spoolman.py", "exec")
            return result
    raise MoonrakerSpoolmanError("Moonraker spoolman.py does not match the reviewed QIDI source; preserving it.")
