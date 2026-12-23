"""icloud-bridge: line-delimited JSON bridge between icopia (Rust) and iCloud Photos.

Uses the pyicloud_ipd library from icloudpd. One JSON request per line on stdin;
one JSON response per line on stdout. Everything else (logs) goes to stderr.

Requests:
  {"cmd":"session"}                      -> {"ok":true}
  {"cmd":"login","password":"..."}       -> {"ok":true,"requires_2fa":bool}
  {"cmd":"code_2fa","code":"123456"}     -> {"ok":true} | {"ok":false,"error":"invalid_code"}
  {"cmd":"list"}                         -> {"asset":{...}}* {"warning":"..."}* {"ok":true,"total":N,"skipped":M}
  {"cmd":"delete","ids":[...]}           -> {"ok":true,"deleted":[...],"failed":[{"id":..,"error":..}]}
  {"cmd":"restore","ids":[...]}          -> {"ok":true,"restored":[...],"failed":[{"id":..,"error":..}]}
     (restores from "Recently Deleted" in the personal library; ids come from list)
  {"cmd":"refresh","ids":[...]}          -> {"asset":{...}}* {"ok":true,"total":N,"missing":[...]}
     (fresh URLs for ids from the last listing; "missing": not listed, deleted, or without original)
Errors: {"ok":false,"error":"session_expired"|"credentials"|"other","detail":"..."}
In delete/restore, "apple_limit" = Apple asks to slow down (HTTP 503): the rest of the batch is not
attempted and returns with that error to retry later; "retry" = TRY_AGAIN_LATER for an item.
"""
from __future__ import annotations

import argparse
import contextlib
import http.cookiejar
import io
import json
import logging
import os
import sys
import time
import traceback
import urllib.parse
from typing import Any, Callable, Dict, List, Optional, Tuple

from pyicloud_ipd.asset_version import ITEM_TYPE_EXTENSIONS, AssetVersion
from pyicloud_ipd.base import PyiCloudService
from pyicloud_ipd.exceptions import (PyiCloudAPIResponseException, PyiCloudFailedLoginException,
                                     PyiCloudServiceUnavailableException)
from pyicloud_ipd.item_type import AssetItemType
from pyicloud_ipd.services.photos import PhotoAlbum, PhotoAsset, filename_with_fallback
from pyicloud_ipd.version_size import AssetVersionSize, LivePhotoVersionSize
from tzlocal import get_localzone

PERSONAL_LIBRARY = "PrimarySync"

_output: Any = None  # set in main(); tests replace it
_emitted = 0  # protocol lines written: a command only retries if it has not emitted anything yet

# Commands retried once if Apple asks to re-authenticate (e.g. 421 right after login).
RETRYABLE = ("session", "list", "refresh", "albums")


class SessionExpired(Exception):
    pass


class CredentialsError(Exception):
    pass


def respond(obj: Dict[str, Any]) -> None:
    global _emitted
    _output.write(json.dumps(obj) + "\n")
    _output.flush()
    _emitted += 1


# --- Atomic session writes ---
# pyicloud_ipd rewrites the session file and cookies on EVERY request, truncating them first.
# If the process dies mid-write (pause, cancel, shutdown, power loss), the session is left empty or
# broken and the user must sign in again. We write to a temporary file and replace atomically.

def _replace(tmp: str, path: str) -> None:
    # On Windows, os.replace fails if another process has the file open at that moment.
    for attempt in range(10):
        try:
            os.replace(tmp, path)
            return
        except PermissionError:
            if attempt == 9:
                logging.warning("Could not update %s (busy); keeping previous version", path)
                return
            time.sleep(0.05)


@contextlib.contextmanager
def _write_atomic(path: str, encoding: str) -> Any:
    tmp = f"{path}.{os.getpid()}.tmp"
    try:
        with open(tmp, "w", encoding=encoding) as f:
            yield f
            f.flush()
            os.fsync(f.fileno())
        _replace(tmp, path)
    finally:
        if os.path.exists(tmp):
            os.remove(tmp)


def open_session(path: str, mode: str = "r", *args: Any, **kwargs: Any) -> Any:
    """Replaces `open` inside pyicloud_ipd.session: atomic writes, normal reads."""
    if "w" in mode:
        return _write_atomic(path, kwargs.get("encoding") or "utf-8")
    return open(path, mode, *args, **kwargs)


class AtomicCookieJar(http.cookiejar.LWPCookieJar):
    def save(self, filename: Optional[str] = None, ignore_discard: bool = False,
             ignore_expires: bool = False) -> None:
        path = filename or self.filename
        tmp = f"{path}.{os.getpid()}.tmp"
        try:
            super().save(tmp, ignore_discard, ignore_expires)
            _replace(tmp, path)
        finally:
            if os.path.exists(tmp):
                os.remove(tmp)


def enable_atomic_writes() -> None:
    import pyicloud_ipd.session as session_mod
    session_mod.open = open_session  # type: ignore[attr-defined]
    http.cookiejar.LWPCookieJar = AtomicCookieJar  # type: ignore[misc]


def extension_from(uti: str, name: str) -> str:
    if uti in ITEM_TYPE_EXTENSIONS:
        return ITEM_TYPE_EXTENSIONS[uti]
    ext = os.path.splitext(name)[1][1:]
    return ext.upper() if ext else "BIN"


def date_from(asset: Any) -> str:
    if asset.has_asset_date:
        dt = asset.asset_date
    else:
        try:
            dt = asset.added_date
        except (KeyError, TypeError, ValueError):
            dt = asset.asset_date
    return dt.astimezone(get_localzone()).isoformat()


def added_date_from(asset: Any, fallback: str) -> str:
    """When it was added to the library (local RFC 3339); if unknown, capture date."""
    try:
        return asset.added_date.astimezone(get_localzone()).isoformat()
    except (KeyError, TypeError, ValueError, AttributeError):
        return fallback


def _part(kind: str, version: Any, extension: str) -> Dict[str, Any]:
    return {"kind": kind, "size": int(version.size), "url": version.url,
            "extension": extension, "checksum": version.checksum or ""}


# res*Res fields that are only reduced copies (thumbnails, previews) and can be regenerated.
DERIVATIVES = {"resJPEGLarge", "resJPEGMed", "resJPEGThumb", "resVidMed", "resVidSmall"}


class _AssetRef:
    """Minimal cached reference for refresh/delete (~200 B instead of full ~12 KB PhotoAsset)."""
    __slots__ = ("id", "_asset_record", "_master_record")

    def __init__(self, asset: Any) -> None:
        self.id = asset.id
        ar = getattr(asset, "_asset_record", None) or {}
        mr = getattr(asset, "_master_record", None) or {}
        asset_rec: Dict[str, Any] = {}
        if "recordName" in ar:
            asset_rec["recordName"] = ar["recordName"]
        if "recordChangeTag" in ar:
            asset_rec["recordChangeTag"] = ar["recordChangeTag"]
        master_rec: Dict[str, Any] = {}
        if "recordName" in mr:
            master_rec["recordName"] = mr["recordName"]
        self._asset_record = asset_rec
        self._master_record = master_rec


def _fields(record: Any) -> Dict[str, Any]:
    if not isinstance(record, dict):
        return {}
    return record.get("fields") or {}


def _res_prefixes(asset: Any) -> set:
    """Prefixes of all resources ('res...Res' fields) of the asset and its master."""
    prefixes = set()
    for record in (getattr(asset, "_asset_record", None), getattr(asset, "_master_record", None)):
        for key in _fields(record):
            if key.startswith("res") and key.endswith("Res") and len(key) > 6:
                prefixes.add(key[:-3])
    return prefixes


def _version_from_fields(fields: Dict[str, Any], prefix: str) -> Optional[AssetVersion]:
    res = (fields.get(f"{prefix}Res") or {}).get("value")
    kind = (fields.get(f"{prefix}FileType") or {}).get("value")
    if not res or not kind:
        return None
    return AssetVersion(res["size"], res["downloadURL"], kind, res.get("fileChecksum"))


def _flag(fields: Dict[str, Any], name: str) -> bool:
    return bool((fields.get(name) or {}).get("value"))


def user_albums(lib: Any) -> List[Tuple[str, str, Any]]:
    """(id, path, album) of the albums created by the user, including those in folders.
    Not `lib.albums`: it adds Apple's smart folders and merges albums with the same name."""
    albums = []
    for path, record in lib._fetch_folders():
        album_id = record["recordName"]
        albums.append((album_id, path, PhotoAlbum(
            lib.params, lib.session, lib.service_endpoint, path,
            "CPLContainerRelationLiveByAssetDate", f"CPLContainerRelationNotDeletedByAssetDate:{album_id}",
            [{"fieldName": "parentId", "comparator": "EQUALS", "fieldValue": {"type": "STRING", "value": album_id}}],
            zone_id=lib.zone_id)))
    return albums


def asset_to_json(asset: Any, library: str) -> Optional[Dict[str, Any]]:
    versions = asset.versions
    original = versions.get(AssetVersionSize.ORIGINAL)
    if original is None:
        return None
    name = filename_with_fallback(asset.id, asset.item_type_extension)(asset.calculate_filename())
    parts = [_part("original", original, extension_from(original.type, name))]
    copied = {"resOriginal"}
    asset_fields = _fields(asset._asset_record)
    if asset.item_type == AssetItemType.MOVIE:
        if "resVidFullRes" in asset_fields:
            edited = _version_from_fields(asset_fields, "resVidFull")
            if edited is not None:
                parts.append(_part("edited", edited, extension_from(edited.type, name)))
                copied.add("resVidFull")
    else:
        live = versions.get(LivePhotoVersionSize.ORIGINAL)
        if live is not None:
            parts.append(_part("live", live, "MOV"))
            copied.add("resOriginalVidCompl")
        alternative = versions.get(AssetVersionSize.ALTERNATIVE)
        if alternative is not None:
            parts.append(_part("alternative", alternative, extension_from(alternative.type, name)))
            copied.add("resOriginalAlt")
        if "resJPEGFullRes" in asset_fields:
            edited = versions.get(AssetVersionSize.ADJUSTED)
            if edited is not None:
                parts.append(_part("edited", edited, extension_from(edited.type, name)))
                copied.add("resJPEGFull")
    # If iCloud stores something we do not copy (and is not a thumbnail), deleting the asset would lose it.
    releasable = not (_res_prefixes(asset) - copied - DERIVATIVES)
    date = date_from(asset)
    return {"id": asset.id, "library": library,
            "base_name": os.path.splitext(name)[0], "date": date,
            "added_date": added_date_from(asset, date),
            "releasable": releasable, "favorite": _flag(asset_fields, "isFavorite"),
            "hidden": _flag(asset_fields, "isHidden"), "parts": parts}


def delete_in_icloud(lib: Any, asset: Any) -> Optional[str]:
    """Moves the asset to 'Recently Deleted'. Returns None on success or an error code."""
    return mark_deleted(lib, asset, 1)


def restore_in_icloud(lib: Any, asset: Any) -> Optional[str]:
    """Restores the asset from 'Recently Deleted' (isDeleted = 0). None on success or error code."""
    return mark_deleted(lib, asset, 0)


MODIFY_BATCH_SIZE = 100  # operations per records/modify request (CloudKit allows up to 200 records)


def mark_deleted_batch(lib: Any, assets: List[Any], value: int) -> Dict[str, Optional[str]]:
    """Like mark_deleted, but with multiple assets in ONE request (atomic=False: each record
    is confirmed or fails individually). Returns {CPLAsset recordName: None | error code}."""
    url = f"{lib.service_endpoint}/records/modify?{urllib.parse.urlencode(lib.params)}"
    names = [a._asset_record["recordName"] for a in assets]
    payload = json.dumps({
        "atomic": False,
        "desiredKeys": ["isDeleted"],
        "operations": [{
            "operationType": "update",
            "record": {
                "fields": {"isDeleted": {"value": value}},
                "recordChangeTag": a._asset_record["recordChangeTag"],
                "recordName": a._asset_record["recordName"],
                "recordType": "CPLAsset",
            },
        } for a in assets],
        "zoneID": lib.zone_id,
    })
    try:
        response = lib.session.post(url, data=payload, headers={"Content-type": "application/json"})
    except PyiCloudAPIResponseException as e:
        if e.code == "TRY_AGAIN_LATER":
            return {n: "retry" for n in names}
        raise
    status = getattr(response, "status_code", None)
    if status in (429, 503):
        return {n: "apple_limit" for n in names}
    if getattr(response, "ok", True) is False or (isinstance(status, int) and status >= 400):
        return {n: "unknown_response" for n in names}
    try:
        body = response.json()
    except ValueError:
        return {n: "unknown_response" for n in names}
    records = body.get("records") if isinstance(body, dict) else None
    # Only count as done what iCloud explicitly confirms, record by record.
    result: Dict[str, Optional[str]] = {n: "unknown_response" for n in names}
    for record in records if isinstance(records, list) else []:
        name = record.get("recordName") if isinstance(record, dict) else None
        if name not in result:
            continue
        if "serverErrorCode" in record:
            code = str(record["serverErrorCode"])
            result[name] = "retry" if code in ("TRY_AGAIN_LATER", "CONFLICT", "OPLOCK_FAILURE") else code
        else:
            result[name] = None
    return result


def mark_deleted(lib: Any, asset: Any, value: int) -> Optional[str]:
    """records/modify on CPLAsset with isDeleted = value (requires current recordChangeTag)."""
    url = f"{lib.service_endpoint}/records/modify?{urllib.parse.urlencode(lib.params)}"
    payload = json.dumps({
        "atomic": True,
        "desiredKeys": ["isDeleted"],
        "operations": [{
            "operationType": "update",
            "record": {
                "fields": {"isDeleted": {"value": value}},
                "recordChangeTag": asset._asset_record["recordChangeTag"],
                "recordName": asset._asset_record["recordName"],
                "recordType": "CPLAsset",
            },
        }],
        "zoneID": lib.zone_id,
    })
    try:
        response = lib.session.post(url, data=payload, headers={"Content-type": "application/json"})
    except PyiCloudAPIResponseException as e:
        if e.code == "TRY_AGAIN_LATER":
            return "retry"
        raise
    if getattr(response, "status_code", None) in (429, 503):
        return "apple_limit"
    # Only count as deleted if iCloud explicitly confirms THAT record without error.
    status = getattr(response, "status_code", None)
    if getattr(response, "ok", True) is False or (isinstance(status, int) and status >= 400):
        return "unknown_response"
    try:
        body = response.json()
    except ValueError:
        return "unknown_response"
    records = body.get("records") if isinstance(body, dict) else None
    if not isinstance(records, list):
        return "unknown_response"
    name = asset._asset_record["recordName"]
    for record in records:
        if isinstance(record, dict) and record.get("recordName") == name:
            if "serverErrorCode" in record:
                code = str(record["serverErrorCode"])
                # CloudKit Op-Lock or similar "try again later": retried later in the same release.
                return "retry" if code in ("TRY_AGAIN_LATER", "CONFLICT", "OPLOCK_FAILURE") else code
            return None
    return "unknown_response"


# Records per records/lookup request (each asset has two: CPLAsset and CPLMaster).
RECORDS_PER_LOOKUP = 200


def desired_keys() -> List[str]:
    """The same fields requested by listing, so the JSON output is identical."""
    album = PhotoAlbum({}, None, "", "", "", "")  # type: ignore[arg-type]
    return list(album._list_query_gen(0, "")["desiredKeys"])


def lookup_records(lib: Any, names: List[str]) -> Dict[str, Dict[str, Any]]:
    """CloudKit records/lookup: {recordName: record}. Failed ones carry 'serverErrorCode'."""
    url = f"{lib.service_endpoint}/records/lookup?{urllib.parse.urlencode(lib.params)}"
    payload = json.dumps({
        "records": [{"recordName": n} for n in names],
        "zoneID": lib.zone_id,
        "desiredKeys": desired_keys(),
    })
    response = lib.session.post(url, data=payload, headers={"Content-type": "text/plain"})
    body = response.json()
    records = body.get("records") if isinstance(body, dict) else None
    if not isinstance(records, list):
        raise ValueError(f"unexpected records/lookup response: {str(body)[:200]}")
    return {r["recordName"]: r for r in records if isinstance(r, dict) and "recordName" in r}


def _valid_record(record: Optional[Dict[str, Any]]) -> bool:
    if not isinstance(record, dict) or "serverErrorCode" in record or record.get("deleted"):
        return False
    fields = _fields(record)
    return not any((fields.get(c) or {}).get("value") for c in ("isDeleted", "isExpunged"))


def is_apple_limit(e: Exception) -> bool:
    """Apple throttles on excessive requests (e.g. after thousands of deletions): must wait."""
    if isinstance(e, PyiCloudServiceUnavailableException):
        return True
    code = str(getattr(e, "code", "") or "")
    return code in ("503", "429") or "temporary refusing" in str(e)


def is_session_error(e: Exception) -> bool:
    code = str(getattr(e, "code", "") or "")
    return code in ("401", "421", "AUTHENTICATION_FAILED") or "Authentication required" in str(e)


class Bridge:
    def __init__(self, apple_id: str, cookies: str,
                 factory: Optional[Callable[[Optional[str]], Any]] = None,
                 deleter: Optional[Callable[[Any, Any], Optional[str]]] = None,
                 restorer: Optional[Callable[[Any, Any], Optional[str]]] = None,
                 domain: str = "com",
                 batch_deleter: Optional[Callable[[Any, List[Any]], Dict[str, Optional[str]]]] = None) -> None:
        self.apple_id = apple_id
        self.cookies = cookies
        self.domain = domain
        self.api: Any = None
        self._sleep: Callable[[float], None] = time.sleep
        self.cache: Dict[str, Tuple[str, Any, Any]] = {}
        self._factory = factory or self._real_factory
        self._deleter = deleter or delete_in_icloud
        self._restorer = restorer or restore_in_icloud
        # Batch delete by default; if an individual deleter is injected (tests), use that.
        if batch_deleter is not None:
            self._batch_deleter = batch_deleter
        elif deleter is None:
            self._batch_deleter = lambda lib, assets: mark_deleted_batch(lib, assets, 1)
        else:
            self._batch_deleter = None

    def _real_factory(self, password: Optional[str]) -> Any:
        # "com" (worldwide) or "cn" (Mainland China iCloud).
        return PyiCloudService(self.domain, self.apple_id, lambda: password, cookie_directory=self.cookies)

    def connect(self, password: Optional[str] = None) -> Any:
        try:
            return self._factory(password)
        except PyiCloudFailedLoginException as e:
            if password is None:
                raise SessionExpired() from e
            raise CredentialsError(str(e)) from e

    def ready_api(self) -> Any:
        if self.api is None:
            try:
                api = self.connect()
            except SessionExpired:
                # Apple sometimes briefly rejects validating a good session: confirm with a second
                # attempt before asking the user to sign in again.
                logging.warning("Session did not validate; retrying before marking expired")
                self._sleep(3)
                api = self.connect()
            if api.requires_2fa or api.requires_2sa:
                raise SessionExpired()
            self.api = api
        return self.api

    def libraries(self) -> List[Tuple[str, Any]]:
        photos = self.ready_api().photos
        libs = [(n, l) for n, l in photos.private_libraries.items()
                if n == PERSONAL_LIBRARY or n.startswith("SharedSync-")]
        if not any(n == PERSONAL_LIBRARY for n, _ in libs):
            libs.insert(0, (PERSONAL_LIBRARY, photos))
        return libs

    def _reauthenticate(self) -> None:
        """Refreshes the session using the saved token (no password) on the same object."""
        if self.api is None:
            raise SessionExpired()
        try:
            self.api.authenticate()
        except PyiCloudFailedLoginException as e:
            raise SessionExpired() from e
        if self.api.requires_2fa or self.api.requires_2sa:
            raise SessionExpired()

    def handle(self, req: Dict[str, Any]) -> None:
        if req.get("cmd") not in RETRYABLE:
            return self._handle(req)
        before = _emitted
        try:
            self._handle(req)
        except PyiCloudAPIResponseException as e:
            if not is_session_error(e) or _emitted != before or self.api is None:
                raise
            logging.warning("Apple asks to re-authenticate (%s): refreshing session and retrying", e)
            self._reauthenticate()
            self._handle(req)

    def _handle(self, req: Dict[str, Any]) -> None:
        cmd = req.get("cmd")
        if cmd == "session":
            self.ready_api()
            respond({"ok": True})
        elif cmd == "login":
            self.api = None
            self.api = self.connect(str(req["password"]))
            requires_2fa = bool(self.api.requires_2fa or self.api.requires_2sa)
            if requires_2fa and hasattr(self.api, "trigger_push_notification"):
                # Since 2026 Apple only sends the code to trusted devices if explicitly requested
                # (PUT /verify/trusteddevice/securitycode), like icloudpd does.
                if not self.api.trigger_push_notification():
                    logging.warning("Could not ask Apple to send the 2FA code")
            respond({"ok": True, "requires_2fa": requires_2fa})
        elif cmd == "code_2fa":
            if self.api is None:
                raise SessionExpired()
            if self.api.validate_2fa_code(str(req["code"])):
                respond({"ok": True})
            else:
                respond({"ok": False, "error": "invalid_code"})
        elif cmd == "list":
            self.list_assets()
        elif cmd == "delete":
            self.delete_assets(list(req.get("ids", [])))
        elif cmd == "restore":
            self.restore_assets([str(i) for i in req.get("ids", [])])
        elif cmd == "refresh":
            self.refresh_assets([str(i) for i in req.get("ids", [])])
        elif cmd == "albums":
            self.list_albums()
        else:
            respond({"ok": False, "error": "other", "detail": f"unknown command: {cmd}"})

    def _walk(self) -> Any:
        """All assets from each library, including the hidden album, without repeating ids.
        The last value says whether it came from the hidden album."""
        seen = set()
        for name, lib in self.libraries():
            albums = [lib.all]
            hidden = getattr(lib, "hidden", None)
            if hidden is not None:
                albums.append(hidden)
            for album in albums:
                for asset in album:
                    try:
                        i = asset.id
                    except Exception:  # noqa: BLE001 - handled by asset_to_json
                        i = None
                    if i is not None:
                        if i in seen:
                            continue
                        seen.add(i)
                    yield name, lib, asset, album is hidden

    def list_assets(self) -> None:
        self.cache = {}
        total = 0
        skipped = 0
        for name, lib, asset, from_hidden in self._walk():
            try:
                j = asset_to_json(asset, name)
            except Exception as e:  # an odd asset must not crash the listing
                skipped += 1
                logging.exception("asset skipped")
                respond({"warning": f"asset {getattr(asset, 'id', '?')} skipped: {e}"})
                continue
            if j is None:
                skipped += 1
                continue
            j["hidden"] = j["hidden"] or from_hidden
            self.cache[asset.id] = (name, lib, _AssetRef(asset))
            total += 1
            respond({"asset": j})
        respond({"ok": True, "total": total, "skipped": skipped})

    def list_albums(self) -> None:
        """Each album created by the user with the ids of its items. Any failure aborts: a partial
        answer would look like albums or photos removed by the user."""
        total = 0
        for name, lib in self.libraries():
            for album_id, path, album in user_albums(lib):
                respond({"album": {"id": album_id, "name": path, "library": name,
                                   "items": list(dict.fromkeys(a.id for a in album))}})
                total += 1
        respond({"ok": True, "total": total})

    def refresh_assets(self, ids: List[str]) -> None:
        """Fresh URLs only for these ids (from the last listing), without re-listing everything."""
        missing: List[str] = []
        total = 0
        groups: Dict[int, Tuple[Any, List[Tuple[str, str, Any]]]] = {}
        for i in dict.fromkeys(ids):
            entry = self.cache.get(i)
            if entry is None:
                missing.append(i)
                continue
            library, lib, asset = entry
            groups.setdefault(id(lib), (lib, []))[1].append((i, library, asset))
        per_lookup = RECORDS_PER_LOOKUP // 2
        for lib, items in groups.values():
            for start in range(0, len(items), per_lookup):
                batch = items[start:start + per_lookup]
                names: List[str] = []
                for _, _, old in batch:
                    names += [old._asset_record["recordName"], old._master_record["recordName"]]
                records = lookup_records(lib, list(dict.fromkeys(names)))
                for i, library, old in batch:
                    asset_rec = records.get(old._asset_record["recordName"])
                    master_rec = records.get(old._master_record["recordName"])
                    j = None
                    if _valid_record(asset_rec) and _valid_record(master_rec):
                        new_asset = PhotoAsset(master_rec, asset_rec)
                        try:
                            j = asset_to_json(new_asset, library)
                        except Exception:  # noqa: BLE001 - as in list: do not crash batch
                            logging.exception("asset %s could not be refreshed", i)
                    if j is None:
                        missing.append(i)
                        self.cache.pop(i, None)
                        continue
                    self.cache[i] = (library, lib, _AssetRef(new_asset))
                    total += 1
                    respond({"asset": j})
        respond({"ok": True, "total": total, "missing": missing})

    def delete_assets(self, ids: List[str]) -> None:
        """Always responds with what was done so far, even if something fails mid-batch."""
        if self._batch_deleter is not None:
            self._delete_in_batches(ids)
            return
        deleted: List[str] = []
        failed: List[Dict[str, str]] = []
        session_expired = False
        stopped: Optional[str] = None
        for i in ids:
            if session_expired:
                failed.append({"id": i, "error": "session_expired"})
                continue
            if stopped:
                failed.append({"id": i, "error": stopped})
                continue
            entry = self.cache.get(i)
            if entry is None:
                failed.append({"id": i, "error": "not_listed"})
                continue
            library, lib, asset = entry
            if library != PERSONAL_LIBRARY:
                failed.append({"id": i, "error": "shared_library"})
                continue
            error = _apply(self._deleter, lib, asset)
            session_expired = error == "session_expired"
            if error == "apple_limit":
                stopped = error
            if error:
                failed.append({"id": i, "error": error})
            else:
                deleted.append(i)
        respond({"ok": True, "deleted": deleted, "failed": failed})

    def _delete_in_batches(self, ids: List[str]) -> None:
        """Groups ids by library and sends them in requests of up to MODIFY_BATCH_SIZE.
        Same rules as individual deletion; responds with what was done even if something fails."""
        deleted: List[str] = []
        failed: List[Dict[str, str]] = []
        valid: List[Tuple[str, Any, Any]] = []
        for i in ids:
            entry = self.cache.get(i)
            if entry is None:
                failed.append({"id": i, "error": "not_listed"})
            elif entry[0] != PERSONAL_LIBRARY:
                failed.append({"id": i, "error": "shared_library"})
            else:
                valid.append((i, entry[1], entry[2]))
        stopped: Optional[str] = None
        for start in range(0, len(valid), MODIFY_BATCH_SIZE):
            batch = valid[start:start + MODIFY_BATCH_SIZE]
            if stopped:
                failed += [{"id": i, "error": stopped} for i, _, _ in batch]
                continue
            lib = batch[0][1]
            try:
                result = self._batch_deleter(lib, [a for _, _, a in batch])
            except Exception as e:  # noqa: BLE001
                error = _code_from_exception(e, f"batch of {len(batch)}")
                result = {a._asset_record["recordName"]: error for _, _, a in batch}
            for i, _, asset in batch:
                error = result.get(asset._asset_record["recordName"], "unknown_response")
                if error in ("apple_limit", "session_expired"):
                    stopped = error
                if error:
                    failed.append({"id": i, "error": error})
                else:
                    deleted.append(i)
        respond({"ok": True, "deleted": deleted, "failed": failed})

    def trash(self, lib: Any) -> Any:
        """Items in 'Recently Deleted' of that library."""
        return lib.recently_deleted

    def restore_assets(self, ids: List[str]) -> None:
        """Finds ids in 'Recently Deleted' of the personal library (where they carry their current
        recordChangeTag) and restores them. Always responds with what was done so far."""
        pending = dict.fromkeys(ids)
        restored: List[str] = []
        failed: List[Dict[str, str]] = []
        lib = next(l for n, l in self.libraries() if n == PERSONAL_LIBRARY)
        session_expired = False
        limit = False
        for asset in self.trash(lib):
            if not pending or session_expired or limit:
                break
            i = asset.id
            if i not in pending:
                continue
            del pending[i]
            error = _apply(self._restorer, lib, asset)
            session_expired = error == "session_expired"
            limit = error == "apple_limit"
            if error:
                failed.append({"id": i, "error": error})
            else:
                restored.append(i)
        reason = "session_expired" if session_expired else "apple_limit" if limit else "not_in_recently_deleted"
        failed += [{"id": i, "error": reason} for i in pending]
        respond({"ok": True, "restored": restored, "failed": failed})


def _apply(func: Callable[[Any, Any], Optional[str]], lib: Any, asset: Any) -> Optional[str]:
    """Deletes or restores an asset; an exception becomes an error code (nothing loses prior progress)."""
    try:
        return func(lib, asset)
    except Exception as e:  # noqa: BLE001
        return _code_from_exception(e, getattr(asset, "id", "?"))


def _code_from_exception(e: Exception, item: str) -> str:
    """Translates an iCloud exception to a protocol error code."""
    if is_apple_limit(e):
        logging.warning("Apple asks to wait: %s", e)
        return "apple_limit"
    if isinstance(e, SessionExpired) or (
            isinstance(e, PyiCloudAPIResponseException) and is_session_error(e)):
        return "session_expired"
    logging.exception("failed with %s", item)
    return f"unknown: {type(e).__name__}: {e}"


def main(argv: Optional[List[str]] = None) -> None:
    global _output
    ap = argparse.ArgumentParser()
    ap.add_argument("--cookies", required=True)
    ap.add_argument("--apple-id", required=True)
    ap.add_argument("--domain", choices=["com", "cn"], default="com")
    args = ap.parse_args(argv)
    _output = io.TextIOWrapper(sys.stdout.buffer, encoding="utf-8", newline="\n")
    sys.stdout = sys.stderr  # nothing from the library may pollute the protocol
    logging.basicConfig(stream=sys.stderr, level=logging.INFO,
                        format="%(asctime)s %(levelname)s %(message)s")
    enable_atomic_writes()
    bridge = Bridge(args.apple_id, args.cookies, domain=args.domain)
    for line in io.TextIOWrapper(sys.stdin.buffer, encoding="utf-8"):
        line = line.strip()
        if not line:
            continue
        try:
            bridge.handle(json.loads(line))
        except SessionExpired:
            respond({"ok": False, "error": "session_expired"})
        except CredentialsError as e:
            respond({"ok": False, "error": "credentials", "detail": str(e)})
        except PyiCloudAPIResponseException as e:
            if is_session_error(e):
                respond({"ok": False, "error": "session_expired"})
            else:
                traceback.print_exc()
                respond({"ok": False, "error": "other", "detail": str(e)})
        except Exception as e:
            traceback.print_exc()
            respond({"ok": False, "error": "other", "detail": f"{type(e).__name__}: {e}"})


if __name__ == "__main__":
    main()
