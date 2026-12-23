import io
import json
import os
import sys
from datetime import datetime, timezone

import pytest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import icloud_bridge as ib  # noqa: E402
from pyicloud_ipd.exceptions import PyiCloudFailedLoginException  # noqa: E402
from pyicloud_ipd.item_type import AssetItemType  # noqa: E402
from pyicloud_ipd.version_size import AssetVersionSize, LivePhotoVersionSize  # noqa: E402


class V:
    def __init__(self, size, url, type, checksum="ck"):
        self.size = size
        self.url = url
        self.type = type
        self.checksum = checksum


class FakeAsset:
    def __init__(self, id="AbC-123+xyz", name="IMG_0001.HEIC", versions=None,
                 item_type=AssetItemType.IMAGE, fields=None, master_fields=None,
                 date=datetime(2026, 8, 10, 23, 37, 18, tzinfo=timezone.utc)):
        self.id = id
        self._name = name
        self.versions = versions if versions is not None else {}
        self.item_type = item_type
        self.item_type_extension = "HEIC"
        self._asset_record = {"fields": fields or {}, "recordChangeTag": "tag1", "recordName": id}
        self._master_record = {"fields": master_fields or {}, "recordName": id}
        self.asset_date = date
        self.has_asset_date = True
        self.added_date = date

    def calculate_filename(self):
        return self._name


class FakeApi:
    def __init__(self, requires_2fa=False):
        self.requires_2fa = requires_2fa
        self.requires_2sa = False
        self.pushes = 0

    def trigger_push_notification(self):
        self.pushes += 1
        return True

    def validate_2fa_code(self, code):
        return code == "123456"


@pytest.fixture(autouse=True)
def output(monkeypatch):
    buf = io.StringIO()
    monkeypatch.setattr(ib, "_output", buf)
    return buf


def lines(buf):
    return [json.loads(l) for l in buf.getvalue().splitlines()]


def test_edited_live_photo_has_three_parts():
    a = FakeAsset(
        versions={
            AssetVersionSize.ORIGINAL: V(100, "u1", "public.heic"),
            LivePhotoVersionSize.ORIGINAL: V(50, "u2", "com.apple.quicktime-movie"),
            AssetVersionSize.ADJUSTED: V(80, "u3", "public.jpeg"),
        },
        fields={"resJPEGFullRes": {}},
    )
    j = ib.asset_to_json(a, "PrimarySync")
    assert j["base_name"] == "IMG_0001"
    assert j["library"] == "PrimarySync"
    assert [(p["kind"], p["extension"], p["size"]) for p in j["parts"]] == [
        ("original", "HEIC", 100), ("live", "MOV", 50), ("edited", "JPG", 80)]


def test_without_edit_excludes_edited():
    a = FakeAsset(versions={
        AssetVersionSize.ORIGINAL: V(100, "u1", "public.heic"),
        AssetVersionSize.ADJUSTED: V(100, "u1", "public.heic"),
    })
    assert [p["kind"] for p in ib.asset_to_json(a, "PrimarySync")["parts"]] == ["original"]


def test_video_only_original():
    a = FakeAsset(name="IMG_0002.MOV", item_type=AssetItemType.MOVIE, versions={
        AssetVersionSize.ORIGINAL: V(900, "u", "com.apple.quicktime-movie"),
        LivePhotoVersionSize.ORIGINAL: V(1, "x", "com.apple.quicktime-movie"),
    })
    parts = ib.asset_to_json(a, "PrimarySync")["parts"]
    assert [(p["kind"], p["extension"]) for p in parts] == [("original", "MOV")]


def test_without_original_is_skipped():
    assert ib.asset_to_json(FakeAsset(versions={}), "PrimarySync") is None


def test_without_name_uses_fallback():
    a = FakeAsset(name=None, versions={AssetVersionSize.ORIGINAL: V(1, "u", "public.heic")})
    assert ib.asset_to_json(a, "PrimarySync")["base_name"] == "AbC_123_xyz"


def test_extension():
    assert ib.extension_from("public.webp", "photo.webp") == "WEBP"
    assert ib.extension_from("public.heic", "x.jpg") == "HEIC"
    assert ib.extension_from("weird", "noext") == "BIN"


def test_local_date_with_offset():
    a = FakeAsset(versions={AssetVersionSize.ORIGINAL: V(1, "u", "public.heic")})
    f = datetime.fromisoformat(ib.asset_to_json(a, "PrimarySync")["date"])
    assert f.utcoffset() is not None
    assert f == a.asset_date


def test_session_without_token_is_expired():
    def factory(_pw):
        raise PyiCloudFailedLoginException("no session")
    p = ib.Bridge("me@x.com", "c", factory=factory)
    with pytest.raises(ib.SessionExpired):
        p.handle({"cmd": "session"})


def test_session_requiring_2fa_is_expired():
    p = ib.Bridge("me@x.com", "c", factory=lambda _pw: FakeApi(requires_2fa=True))
    with pytest.raises(ib.SessionExpired):
        p.handle({"cmd": "session"})


def test_login_and_code(output):
    api = FakeApi(requires_2fa=True)
    p = ib.Bridge("me@x.com", "c", factory=lambda _pw: api)
    p.handle({"cmd": "login", "password": "x"})
    p.handle({"cmd": "code_2fa", "code": "000000"})
    p.handle({"cmd": "code_2fa", "code": "123456"})
    assert lines(output) == [
        {"ok": True, "requires_2fa": True},
        {"ok": False, "error": "invalid_code"},
        {"ok": True},
    ]
    assert api.pushes == 1  # Apple only sends the code if requested


def test_login_without_2fa_does_not_request_code(output):
    api = FakeApi(requires_2fa=False)
    p = ib.Bridge("me@x.com", "c", factory=lambda _pw: api)
    p.handle({"cmd": "login", "password": "x"})
    assert api.pushes == 0


def test_login_with_bad_password():
    def factory(_pw):
        raise PyiCloudFailedLoginException("bad")
    p = ib.Bridge("me@x.com", "c", factory=factory)
    with pytest.raises(ib.CredentialsError):
        p.handle({"cmd": "login", "password": "x"})


def test_delete_only_listed_and_personal(output):
    deleted = []
    p = ib.Bridge("me@x.com", "c", factory=lambda _pw: FakeApi(),
                  deleter=lambda lib, a: deleted.append(a.id))
    p.cache = {
        "A1": ("PrimarySync", "lib", FakeAsset(id="A1")),
        "S1": ("SharedSync-1", "lib2", FakeAsset(id="S1")),
    }
    p.handle({"cmd": "delete", "ids": ["A1", "S1", "ZZ"]})
    assert deleted == ["A1"]
    assert lines(output) == [{
        "ok": True, "deleted": ["A1"],
        "failed": [{"id": "S1", "error": "shared_library"},
                   {"id": "ZZ", "error": "not_listed"}],
    }]


def test_list_emits_assets_warnings_and_total(output):
    class Lib:
        def __init__(self, assets):
            self.all = assets

    class Broken:
        id = "A3"

        @property
        def versions(self):
            raise ValueError("broken")

    good = FakeAsset(id="A1", versions={AssetVersionSize.ORIGINAL: V(1, "u", "public.heic")})
    no_original = FakeAsset(id="A2", versions={})
    p = ib.Bridge("me@x.com", "c", factory=lambda _pw: FakeApi())
    p.libraries = lambda: [("PrimarySync", Lib([good, no_original, Broken()]))]
    p.handle({"cmd": "list"})
    ls = lines(output)
    assert ls[0]["asset"]["id"] == "A1"
    assert "warning" in ls[1]
    assert ls[-1] == {"ok": True, "total": 1, "skipped": 2}
    assert set(p.cache) == {"A1"}


def _res(size, url, ck="k"):
    return {"value": {"size": size, "downloadURL": url, "fileChecksum": ck}}


def test_raw_jpeg_copies_alternative():
    a = FakeAsset(versions={
        AssetVersionSize.ORIGINAL: V(100, "u1", "public.jpeg"),
        AssetVersionSize.ALTERNATIVE: V(300, "u2", "com.adobe.raw-image"),
    }, master_fields={"resOriginalRes": {}, "resOriginalAltRes": {}})
    j = ib.asset_to_json(a, "PrimarySync")
    assert [(p["kind"], p["extension"], p["size"], p["url"]) for p in j["parts"]] == [
        ("original", "JPG", 100, "u1"), ("alternative", "DNG", 300, "u2")]
    assert j["releasable"] is True


def test_edited_video_copies_render():
    a = FakeAsset(name="IMG_0002.MOV", item_type=AssetItemType.MOVIE, versions={
        AssetVersionSize.ORIGINAL: V(900, "u", "com.apple.quicktime-movie"),
    }, fields={"resVidFullRes": _res(700, "uv", "ckv"),
               "resVidFullFileType": {"value": "com.apple.quicktime-movie"},
               "resVidMedRes": {}, "resVidSmallRes": {}, "resJPEGThumbRes": {}},
       master_fields={"resOriginalRes": {}})
    j = ib.asset_to_json(a, "PrimarySync")
    assert [(p["kind"], p["extension"], p["size"], p["url"], p["checksum"]) for p in j["parts"]] == [
        ("original", "MOV", 900, "u", "ck"), ("edited", "MOV", 700, "uv", "ckv")]
    assert j["releasable"] is True


def test_derivatives_do_not_prevent_release():
    a = FakeAsset(versions={AssetVersionSize.ORIGINAL: V(100, "u1", "public.heic")},
                  fields={"resJPEGMedRes": {}, "resJPEGThumbRes": {}, "resJPEGLargeRes": {}},
                  master_fields={"resOriginalRes": {}, "resJPEGThumbRes": {}})
    assert ib.asset_to_json(a, "PrimarySync")["releasable"] is True


def test_unknown_data_is_not_releasable():
    for fields, master in [({"resSidecarRes": {}}, {}),
                           ({}, {"resSomethingNewRes": {}}),
                           ({"resVidFullRes": {}}, {})]:  # edited video of a Live Photo: not copied
        a = FakeAsset(versions={AssetVersionSize.ORIGINAL: V(100, "u1", "public.heic")},
                      fields=fields, master_fields=master)
        assert ib.asset_to_json(a, "PrimarySync")["releasable"] is False, (fields, master)


class Response:
    def __init__(self, body, status_code=200, ok=None):
        self._body = body
        self.status_code = status_code
        self.ok = (status_code < 400) if ok is None else ok

    def json(self):
        if isinstance(self._body, Exception):
            raise self._body
        return self._body


class FakeSession:
    def __init__(self, response):
        self.response = response
        self.sent = []

    def post(self, url, data=None, headers=None):
        self.sent.append(json.loads(data))
        return self.response


class FakeLib:
    def __init__(self, response):
        self.service_endpoint = "https://x"
        self.params = {"a": "1"}
        self.zone_id = {"zoneName": "PrimarySync"}
        self.session = FakeSession(response)


def _delete_with(response, id="A1"):
    lib = FakeLib(response)
    return ib.delete_in_icloud(lib, FakeAsset(id=id)), lib


def test_delete_in_icloud_succeeds_only_for_requested_record():
    r, lib = _delete_with(Response({"records": [{"recordName": "A1", "fields": {"isDeleted": {"value": 1}}}]}))
    assert r is None
    assert lib.session.sent[0]["operations"][0]["record"]["recordName"] == "A1"


def test_delete_in_icloud_ambiguous_responses_do_not_count():
    cases = [
        Response({}),                                            # no records
        Response({"records": []}),
        Response({"records": [{"recordName": "OTHER"}]}),         # different record
        Response(ValueError("not json")),                        # unreadable body
        Response({"records": [{"recordName": "A1"}]}, status_code=500),  # HTTP error
        Response({"records": [{"recordName": "A1"}]}, ok=False),
        Response(["not", "a", "dict"]),
    ]
    for c in cases:
        assert _delete_with(c)[0] == "unknown_response", c._body


def test_delete_in_icloud_returns_server_error():
    r, _ = _delete_with(Response({"records": [{"recordName": "A1", "serverErrorCode": "ACCESS_DENIED"}]}))
    assert r == "ACCESS_DENIED"
    # Op-Lock and similar: retried later.
    r, _ = _delete_with(Response({"records": [{"recordName": "A1", "serverErrorCode": "CONFLICT"}]}))
    assert r == "retry"
    r, _ = _delete_with(Response({"records": [{"recordName": "A1"}]}, status_code=503))
    assert r == "apple_limit"


def test_delete_stops_batch_on_apple_limit(output):
    from pyicloud_ipd.exceptions import PyiCloudServiceUnavailableException
    attempted = []

    def deleter(lib, a):
        attempted.append(a.id)
        if a.id == "A2":
            raise PyiCloudServiceUnavailableException("Apple iCloud is temporary refusing to serve icloudpd")

    p = _bridge_with_cache(deleter, ["A1", "A2", "A3"])
    p.handle({"cmd": "delete", "ids": ["A1", "A2", "A3"]})
    assert attempted == ["A1", "A2"], "do not continue with the rest of the batch"
    assert lines(output) == [{"ok": True, "deleted": ["A1"],
                              "failed": [{"id": "A2", "error": "apple_limit"},
                                         {"id": "A3", "error": "apple_limit"}]}]


def _bridge_with_cache(deleter, ids):
    p = ib.Bridge("me@x.com", "c", factory=lambda _pw: FakeApi(), deleter=deleter)
    p.cache = {i: ("PrimarySync", "lib", FakeAsset(id=i)) for i in ids}
    return p


def test_delete_exception_mid_batch_preserves_prior_work(output):
    attempted = []

    def deleter(lib, a):
        attempted.append(a.id)
        if a.id == "A2":
            raise ValueError("boom")
        return None

    p = _bridge_with_cache(deleter, ["A1", "A2", "A3"])
    p.handle({"cmd": "delete", "ids": ["A1", "A2", "A3"]})
    assert attempted == ["A1", "A2", "A3"]
    assert lines(output) == [{"ok": True, "deleted": ["A1", "A3"],
                              "failed": [{"id": "A2", "error": "unknown: ValueError: boom"}]}]


def test_delete_session_expired_mid_batch_responds_partially(output):
    from pyicloud_ipd.exceptions import PyiCloudAPIResponseException
    attempted = []

    def deleter(lib, a):
        attempted.append(a.id)
        if a.id == "A2":
            raise PyiCloudAPIResponseException("Authentication required", "401")
        return None

    p = _bridge_with_cache(deleter, ["A1", "A2", "A3"])
    p.handle({"cmd": "delete", "ids": ["A1", "A2", "A3"]})
    assert attempted == ["A1", "A2"]
    assert lines(output) == [{"ok": True, "deleted": ["A1"],
                              "failed": [{"id": "A2", "error": "session_expired"},
                                         {"id": "A3", "error": "session_expired"}]}]


def test_list_includes_hidden_without_duplicates(output):
    class Lib:
        def __init__(self, all_assets, hidden=None):
            self.all = all_assets
            if hidden is not None:
                self.hidden = hidden

    def a(i):
        return FakeAsset(id=i, versions={AssetVersionSize.ORIGINAL: V(1, "u", "public.heic")})

    p = ib.Bridge("me@x.com", "c", factory=lambda _pw: FakeApi())
    p.libraries = lambda: [("PrimarySync", Lib([a("A1")], [a("H1"), a("A1")])),
                           ("SharedSync-1", Lib([a("S1")]))]
    p.handle({"cmd": "list"})
    ls = lines(output)
    assert [l["asset"]["id"] for l in ls if "asset" in l] == ["A1", "H1", "S1"]
    assert [l["asset"]["hidden"] for l in ls if "asset" in l] == [False, True, False]
    assert ls[-1] == {"ok": True, "total": 3, "skipped": 0}
    assert p.cache["H1"][0] == "PrimarySync"


def test_added_date():
    a = FakeAsset(versions={AssetVersionSize.ORIGINAL: V(1, "u", "public.heic")})
    a.added_date = datetime(2026, 10, 1, 12, 0, 0, tzinfo=timezone.utc)
    j = ib.asset_to_json(a, "PrimarySync")
    f = datetime.fromisoformat(j["added_date"])
    assert f.utcoffset() is not None
    assert f == a.added_date


def test_added_date_missing_falls_back_to_capture_date():
    class WithoutAdded(FakeAsset):
        @property
        def added_date(self):
            raise KeyError("addedDate")

        @added_date.setter
        def added_date(self, v):
            pass

    a = WithoutAdded(versions={AssetVersionSize.ORIGINAL: V(1, "u", "public.heic")})
    j = ib.asset_to_json(a, "PrimarySync")
    assert j["added_date"] == j["date"]


# --- refresh: records/lookup shape observed in the real API (Nov 2026) ---
ZONE = {"zoneName": "PrimarySync", "ownerRecordName": "_abc", "zoneType": "REGULAR_CUSTOM_ZONE"}


def _master(name, url, size=3249419, kind="public.heic", filename="SU1HXzM0MjEuSEVJQw=="):
    return {"recordName": name, "recordType": "CPLMaster", "recordChangeTag": "384q", "deleted": False,
            "pluginFields": {}, "fields": {
                "itemType": {"value": kind, "type": "STRING"},
                "filenameEnc": {"value": filename, "type": "ENCRYPTED_BYTES"},
                "resOriginalRes": {"value": {"fileChecksum": "ck" + name, "size": size, "wrappingKey": "k",
                                             "referenceChecksum": "r", "downloadURL": url}},
                "resOriginalFileType": {"value": kind, "type": "STRING"}}}


def _asset(name, master, tag="384r", **extra):
    fields = {"masterRef": {"value": {"recordName": master, "action": "DELETE_SELF", "zoneID": ZONE}, "type": "REFERENCE"},
              "assetDate": {"value": 1794065900000, "type": "TIMESTAMP"},
              "addedDate": {"value": 1794065900785, "type": "TIMESTAMP"}}
    fields.update(extra)
    return {"recordName": name, "recordType": "CPLAsset", "recordChangeTag": tag, "deleted": False,
            "pluginFields": {}, "fields": fields}


class LookupSession:
    """Responds to records/lookup with the records it has for each requested recordName."""

    def __init__(self, records):
        self.records = records
        self.sent = []
        self.urls = []

    def post(self, url, data=None, headers=None):
        self.urls.append(url)
        body = json.loads(data)
        self.sent.append(body)
        assert len(body["records"]) <= 200, "real API rejects more than 200 records per request"
        recs = [self.records.get(r["recordName"]) or
                {"recordName": r["recordName"], "reason": "Record not found", "serverErrorCode": "NOT_FOUND"}
                for r in body["records"]]
        return Response({"records": recs, "syncToken": "tok"})


class LookupLib:
    def __init__(self, records):
        self.service_endpoint = "https://p1-ckdatabasews.icloud.com:443/database/1/com.apple.photos.cloud/production/private"
        self.params = {"dsid": "1", "remapEnums": True}
        self.zone_id = ZONE
        self.session = LookupSession(records)


def _bridge_with_lookup(n, new_records):
    lib = LookupLib(new_records)
    p = ib.Bridge("a@b.c", "/tmp")
    for k in range(n):
        old = ib.PhotoAsset(_master(f"M{k}", f"https://c/old{k}?e=100"), _asset(f"A{k}", f"M{k}", tag="old"))
        p.cache[f"M{k}"] = ("PrimarySync", lib, old)
    return p, lib


def test_refresh_requests_asset_and_master_and_emits_new_urls(output):
    new_recs = {"A0": _asset("A0", "M0", tag="new"), "M0": _master("M0", "https://c/new0?e=999")}
    p, lib = _bridge_with_lookup(1, new_recs)
    p.handle({"cmd": "refresh", "ids": ["M0"]})
    out = lines(output)
    assert out[-1] == {"ok": True, "total": 1, "missing": []}
    a = out[0]["asset"]
    assert a["id"] == "M0" and a["base_name"] == "IMG_3421"
    assert a["parts"][0]["url"] == "https://c/new0?e=999"
    sent = lib.session.sent[0]
    assert sorted(r["recordName"] for r in sent["records"]) == ["A0", "M0"]
    assert sent["zoneID"] == ZONE
    assert "resOriginalRes" in sent["desiredKeys"] and "masterRef" in sent["desiredKeys"]
    assert lib.session.urls[0].startswith(lib.service_endpoint + "/records/lookup?")
    assert "dsid=1" in lib.session.urls[0]
    # Cache keeps the fresh record (new recordChangeTag, for later deletion).
    assert p.cache["M0"][2]._asset_record["recordChangeTag"] == "new"


def test_refresh_same_json_as_list_except_url(output):
    old = ib.PhotoAsset(_master("M0", "https://c/v?e=1"), _asset("A0", "M0"))
    new_recs = {"A0": _asset("A0", "M0"), "M0": _master("M0", "https://c/n?e=2")}
    p, lib = _bridge_with_lookup(0, new_recs)
    p.cache["M0"] = ("PrimarySync", lib, old)
    p.handle({"cmd": "refresh", "ids": ["M0"]})
    before = ib.asset_to_json(old, "PrimarySync")
    after = lines(output)[0]["asset"]
    for x in (before, after):
        for part in x["parts"]:
            part.pop("url")
    assert before == after


def test_refresh_not_found_deleted_and_unlisted_are_missing(output):
    new_recs = {"A0": _asset("A0", "M0"), "M0": _master("M0", "https://c/n0?e=9"),
                # A1/M1: NOT_FOUND (permanently deleted)
                "A2": _asset("A2", "M2", isDeleted={"value": 1}), "M2": _master("M2", "https://c/n2?e=9")}
    p, lib = _bridge_with_lookup(3, new_recs)
    p.handle({"cmd": "refresh", "ids": ["M0", "M1", "M2", "NOT-LISTED"]})
    out = lines(output)
    assert [o["asset"]["id"] for o in out[:-1]] == ["M0"]
    assert out[-1]["total"] == 1
    assert sorted(out[-1]["missing"]) == ["M1", "M2", "NOT-LISTED"]
    assert "M1" not in p.cache and "M2" not in p.cache


def test_refresh_in_batches_of_200_records(output):
    new_recs = {}
    for k in range(250):
        new_recs[f"A{k}"] = _asset(f"A{k}", f"M{k}")
        new_recs[f"M{k}"] = _master(f"M{k}", f"https://c/n{k}?e=9")
    p, lib = _bridge_with_lookup(250, new_recs)
    p.handle({"cmd": "refresh", "ids": [f"M{k}" for k in range(250)]})
    assert [len(e["records"]) for e in lib.session.sent] == [200, 200, 100]
    assert lines(output)[-1] == {"ok": True, "total": 250, "missing": []}


def test_refresh_session_expired_is_session_error(output, monkeypatch):
    from pyicloud_ipd.exceptions import PyiCloudAPIResponseException

    p, lib = _bridge_with_lookup(1, {})

    def fail(*a, **k):
        raise PyiCloudAPIResponseException("Authentication required for Account.", "421")

    monkeypatch.setattr(lib.session, "post", fail)
    with pytest.raises(PyiCloudAPIResponseException) as e:
        p.handle({"cmd": "refresh", "ids": ["M0"]})
    assert ib.is_session_error(e.value)


class ApiWithLibs(FakeApi):
    def __init__(self, libs):
        super().__init__()
        self.photos = type("Photos", (), {"private_libraries": libs})()


def _bridge_with_trash(trash_items, restorer):
    p = ib.Bridge("me@x.com", "c", factory=lambda _pw: ApiWithLibs({"PrimarySync": "lib"}), restorer=restorer)
    p.trash = lambda lib: iter(trash_items)
    return p


def test_restore_searches_recently_deleted(output):
    done = []
    trash_items = [FakeAsset(id=i) for i in ["X1", "A1", "A2", "A3"]]
    p = _bridge_with_trash(trash_items, lambda lib, a: done.append((lib, a.id)) or ("ACCESS_DENIED" if a.id == "A2" else None))
    p.handle({"cmd": "restore", "ids": ["A1", "A2", "ZZ"]})
    assert done == [("lib", "A1"), ("lib", "A2")], "only requested items, in personal library"
    assert lines(output) == [{"ok": True, "restored": ["A1"],
                              "failed": [{"id": "A2", "error": "ACCESS_DENIED"},
                                         {"id": "ZZ", "error": "not_in_recently_deleted"}]}]


def test_restore_session_expired_mid_way(output):
    from pyicloud_ipd.exceptions import PyiCloudAPIResponseException

    def restorer(lib, a):
        if a.id == "A2":
            raise PyiCloudAPIResponseException("Authentication required", "401")

    p = _bridge_with_trash([FakeAsset(id=i) for i in ["A1", "A2", "A3"]], restorer)
    p.handle({"cmd": "restore", "ids": ["A1", "A2", "A3"]})
    assert lines(output) == [{"ok": True, "restored": ["A1"],
                              "failed": [{"id": "A2", "error": "session_expired"},
                                         {"id": "A3", "error": "session_expired"}]}]


def test_restore_in_icloud_sets_is_deleted_to_zero():
    lib = FakeLib(Response({"records": [{"recordName": "A1", "fields": {"isDeleted": {"value": 0}}}]}))
    assert ib.restore_in_icloud(lib, FakeAsset(id="A1")) is None
    op = lib.session.sent[0]["operations"][0]
    assert op["record"]["fields"] == {"isDeleted": {"value": 0}}
    assert op["record"]["recordChangeTag"] == "tag1"
    assert ib.restore_in_icloud(FakeLib(Response({"records": []})), FakeAsset(id="A1")) == "unknown_response"


def test_china_domain_passed_to_pyicloud(monkeypatch):
    seen = []
    monkeypatch.setattr(ib, "PyiCloudService", lambda domain, *a, **k: seen.append(domain) or FakeApi())
    ib.Bridge("me@x.com", "c", domain="cn").connect()
    ib.Bridge("me@x.com", "c").connect()
    assert seen == ["cn", "com"]


# --- Batch deletion (multiple operations in a single records/modify request) ---

def test_batch_delete_single_request_and_per_record_result():
    resp = Response({"records": [
        {"recordName": "A1", "fields": {"isDeleted": {"value": 1}}},
        {"recordName": "A2", "serverErrorCode": "CONFLICT"},
        {"recordName": "A3", "serverErrorCode": "ACCESS_DENIED"},
    ]})
    lib = FakeLib(resp)
    r = ib.mark_deleted_batch(lib, [FakeAsset(id=i) for i in ("A1", "A2", "A3", "A4")], 1)
    assert len(lib.session.sent) == 1
    sent = lib.session.sent[0]
    assert sent["atomic"] is False
    assert [o["record"]["recordName"] for o in sent["operations"]] == ["A1", "A2", "A3", "A4"]
    # A4 was missing from the response: not counted as deleted
    assert r == {"A1": None, "A2": "retry", "A3": "ACCESS_DENIED", "A4": "unknown_response"}


def test_batch_delete_apple_limit_marks_whole_batch():
    lib = FakeLib(Response({}, status_code=503))
    r = ib.mark_deleted_batch(lib, [FakeAsset(id="A1"), FakeAsset(id="A2")], 1)
    assert r == {"A1": "apple_limit", "A2": "apple_limit"}


def test_bridge_deletes_in_batches_of_100_and_stops_on_apple_limit(output):
    calls = []

    def batch_fn(lib, assets):
        calls.append(len(assets))
        if len(calls) == 2:
            return {a._asset_record["recordName"]: "apple_limit" for a in assets}
        return {a._asset_record["recordName"]: None for a in assets}

    p = ib.Bridge("me@x.com", "c", factory=lambda _pw: FakeApi(), batch_deleter=batch_fn)
    ids = [f"A{i}" for i in range(250)]
    p.cache = {i: ("PrimarySync", "lib", FakeAsset(id=i)) for i in ids}
    p.cache["S1"] = ("SharedSync-1", "lib2", FakeAsset(id="S1"))
    p.handle({"cmd": "delete", "ids": ids + ["S1", "ZZ"]})
    r = lines(output)[-1]
    assert calls == [100, 100]           # third batch is not sent after throttling
    assert r["deleted"] == ids[:100]
    errors = {f["id"]: f["error"] for f in r["failed"]}
    assert errors["S1"] == "shared_library" and errors["ZZ"] == "not_listed"
    assert all(errors[i] == "apple_limit" for i in ids[100:])


def test_bridge_without_injected_deleter_uses_batches():
    p = ib.Bridge("me@x.com", "c", factory=lambda _pw: FakeApi())
    assert p._batch_deleter is not None
    p2 = ib.Bridge("me@x.com", "c", factory=lambda _pw: FakeApi(), deleter=lambda l, a: None)
    assert p2._batch_deleter is None


# --- Session: transient Apple errors and partial writes must not require re-login ---

def _error_421():
    from pyicloud_ipd.exceptions import PyiCloudAPIResponseException
    return PyiCloudAPIResponseException("Authentication required for Account.", "421")


class ApiFailingOnce(FakeApi):
    """Photos return 421 until re-authenticated with the saved token."""

    def __init__(self, failures=1, auth_ok=True):
        super().__init__()
        self.failures = failures
        self.auth_ok = auth_ok
        self.auths = 0
        lib = type("Lib", (), {"all": [FakeAsset(id="A1", versions={
            AssetVersionSize.ORIGINAL: V(10, "https://u/1", "public.heic")})]})()
        self._libs = {"PrimarySync": lib}

    def authenticate(self):
        self.auths += 1
        if not self.auth_ok:
            raise PyiCloudFailedLoginException("invalid token")

    @property
    def photos(self):
        if self.failures > 0:
            self.failures -= 1
            raise _error_421()
        return type("Photos", (), {"private_libraries": self._libs})()


def test_transient_421_reauthenticates_with_token_and_retries(output):
    api = ApiFailingOnce()
    created = []
    p = ib.Bridge("me@x.com", "c", factory=lambda _pw: created.append(1) or api)
    p.handle({"cmd": "list"})
    assert api.auths == 1 and len(created) == 1
    assert lines(output)[-1] == {"ok": True, "total": 1, "skipped": 0}


def test_persistent_421_remains_session_error(output):
    from pyicloud_ipd.exceptions import PyiCloudAPIResponseException
    api = ApiFailingOnce(failures=5)
    p = ib.Bridge("me@x.com", "c", factory=lambda _pw: api)
    with pytest.raises(PyiCloudAPIResponseException) as e:
        p.handle({"cmd": "list"})
    assert ib.is_session_error(e.value) and api.auths == 1, "only one retry"


def test_421_with_expired_token_is_session_expired(output):
    p = ib.Bridge("me@x.com", "c", factory=lambda _pw: ApiFailingOnce(auth_ok=False))
    with pytest.raises(ib.SessionExpired):
        p.handle({"cmd": "list"})


def test_does_not_retry_if_already_emitted(output, monkeypatch):
    from pyicloud_ipd.exceptions import PyiCloudAPIResponseException
    api = ApiFailingOnce(failures=0)
    p = ib.Bridge("me@x.com", "c", factory=lambda _pw: api)

    def partial():
        ib.respond({"asset": {"id": "A1"}})
        raise _error_421()

    monkeypatch.setattr(p, "list_assets", partial)
    with pytest.raises(PyiCloudAPIResponseException):
        p.handle({"cmd": "list"})
    assert api.auths == 0, "retrying would duplicate already emitted items"


def test_briefly_rejected_session_is_retried_before_asking_login(output):
    attempts = []

    def factory(_pw):
        attempts.append(1)
        if len(attempts) == 1:
            raise PyiCloudFailedLoginException("validate returned 421")
        return FakeApi()

    p = ib.Bridge("me@x.com", "c", factory=factory)
    p._sleep = lambda s: None
    p.handle({"cmd": "session"})
    assert len(attempts) == 2 and lines(output) == [{"ok": True}]


def test_partial_session_write_does_not_destroy_previous(tmp_path):
    path = tmp_path / "account.session"
    path.write_text('{"session_token": "good"}', encoding="utf-8")
    with pytest.raises(RuntimeError):
        with ib.open_session(str(path), "w", encoding="utf-8") as f:
            f.write('{"sess')
            raise RuntimeError("process dies mid-write")
    assert json.loads(path.read_text(encoding="utf-8")) == {"session_token": "good"}
    assert list(tmp_path.iterdir()) == [path], "no leftover temp files"
    with ib.open_session(str(path), "w", encoding="utf-8") as f:
        json.dump({"session_token": "new"}, f)
    assert json.loads(path.read_text(encoding="utf-8")) == {"session_token": "new"}


def test_cookies_are_saved_atomically(tmp_path):
    import http.cookiejar
    path = tmp_path / "account"
    jar = ib.AtomicCookieJar(filename=str(path))
    jar.set_cookie(http.cookiejar.Cookie(0, "X-APPLE-WEBAUTH-TOKEN", "v", None, False, ".icloud.com", True, True,
                                         "/", True, True, None, False, None, None, {}))
    jar.save(ignore_discard=True, ignore_expires=True)
    other = http.cookiejar.LWPCookieJar(filename=str(path))
    other.load(ignore_discard=True, ignore_expires=True)
    assert [c.name for c in other] == ["X-APPLE-WEBAUTH-TOKEN"]
    assert list(tmp_path.iterdir()) == [path]


def test_atomic_writes_apply_to_pyicloud(monkeypatch):
    import http.cookiejar
    import pyicloud_ipd.session as session_mod
    monkeypatch.setattr(http.cookiejar, "LWPCookieJar", http.cookiejar.LWPCookieJar)
    monkeypatch.setattr(session_mod, "open", open, raising=False)
    ib.enable_atomic_writes()
    assert session_mod.open is ib.open_session
    assert http.cookiejar.LWPCookieJar is ib.AtomicCookieJar


def test_favorite_and_hidden_flags():
    v = {AssetVersionSize.ORIGINAL: V(1, "u", "public.heic")}
    j = ib.asset_to_json(FakeAsset(versions=v, fields={"isFavorite": {"value": 1}, "isHidden": {"value": 0}}), "PrimarySync")
    assert (j["favorite"], j["hidden"]) == (True, False)
    j = ib.asset_to_json(FakeAsset(versions=v), "PrimarySync")
    assert (j["favorite"], j["hidden"]) == (False, False)


class AlbumLib:
    params: dict = {}
    session = None
    service_endpoint = "https://x"
    zone_id = {"zoneName": "PrimarySync"}

    def _fetch_folders(self):
        return [("Trips/Lisbon", {"recordName": "AL1"}), ("Family", {"recordName": "AL2"}),
                ("Family", {"recordName": "AL3"})]


def test_albums_keep_folders_and_repeated_names(output, monkeypatch):
    content = {"AL1": ["A1", "A2", "A1"], "AL2": [], "AL3": ["A2"]}
    monkeypatch.setattr(ib.PhotoAlbum, "photos",
                        property(lambda a: iter([FakeAsset(id=i) for i in content[a.obj_type.split(":")[1]]])))
    b = ib.Bridge("me@x.com", "c", factory=lambda _p: ApiWithLibs())
    b.libraries = lambda: [("PrimarySync", AlbumLib())]
    b.handle({"cmd": "albums"})
    out = lines(output)
    assert [(o["album"]["id"], o["album"]["name"], o["album"]["items"]) for o in out[:-1]] == [
        ("AL1", "Trips/Lisbon", ["A1", "A2"]), ("AL2", "Family", []), ("AL3", "Family", ["A2"])]
    assert out[-1] == {"ok": True, "total": 3}


def test_albums_failure_is_not_reported_as_complete(output, monkeypatch):
    def broken(_a):
        raise ValueError("network")
    monkeypatch.setattr(ib.PhotoAlbum, "photos", property(broken))
    b = ib.Bridge("me@x.com", "c", factory=lambda _p: None)
    b.libraries = lambda: [("PrimarySync", AlbumLib())]
    with pytest.raises(ValueError):
        b.handle({"cmd": "albums"})
    assert lines(output) == []
