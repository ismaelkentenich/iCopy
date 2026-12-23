import json
import sys

expired = "--expired" in sys.argv


def asset(i):
    return {"id": i, "library": "PrimarySync", "base_name": "IMG_" + i,
            "date": "2026-08-10T19:37:18-04:00",
            "parts": [{"kind": "original", "size": 3, "url": "http://127.0.0.1:1/" + i,
                       "extension": "JPG", "checksum": "c"}]}


def out(o):
    sys.stdout.write(json.dumps(o) + "\n")
    sys.stdout.flush()


for line in sys.stdin:
    p = json.loads(line)
    c = p.get("cmd")
    if expired:
        out({"ok": False, "error": "session_expired"})
    elif c == "session":
        out({"ok": True})
    elif c == "login":
        out({"ok": True, "requires_2fa": True})
    elif c == "code_2fa":
        out({"ok": True} if p["code"] == "123456" else {"ok": False, "error": "invalid_code"})
    elif c == "list":
        out({"asset": asset("A1")})
        out({"warning": "asset X skipped: broken"})
        out({"asset": asset("A2")})
        out({"ok": True, "total": 2, "skipped": 1})
    elif c == "albums":
        out({"album": {"id": "AL1", "name": "Trips/Lisbon", "library": "PrimarySync", "items": ["A1"]}})
        out({"ok": True, "total": 1})
    elif c == "delete":
        ids = p["ids"]
        out({"ok": True, "deleted": [i for i in ids if i != "BAD"],
             "failed": [{"id": "BAD", "error": "retry"}] if "BAD" in ids else []})
    elif c == "restore":
        ids = p["ids"]
        out({"ok": True, "restored": [i for i in ids if i != "LOST"],
             "failed": [{"id": "LOST", "error": "not_in_recently_deleted"}] if "LOST" in ids else []})
    elif c == "refresh":
        ids = p["ids"]
        for i in ids:
            if i.startswith("A"):
                out({"asset": asset(i)})
        out({"ok": True, "total": sum(1 for i in ids if i.startswith("A")),
             "missing": [i for i in ids if not i.startswith("A")]})
    else:
        out({"ok": False, "error": "other", "detail": "unknown command: " + str(c)})
