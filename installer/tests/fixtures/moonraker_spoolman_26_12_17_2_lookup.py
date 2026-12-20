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
        return 0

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

