from hypothesis import given, strategies as st, settings
from portwright.compare import same, get, PythonExpression as PE
from portwright.compare.strategies import text
from portwright.compare.session import Pair
from helpers import *


# ---------- easter ----------
@given(st.one_of(st.integers(1, 9999), st.integers(-5, 12000), junk), st.one_of(st.integers(1, 3), st.integers(-3, 6), junk))
def test_easter(y, m):
    same("easter.easter", y, m)


@given(st.one_of(st.integers(1, 9999), st.integers(-5, 12000)))
def test_easter_default(y):
    same("easter.easter", y)


@given(st.integers(1, 9999))
def test_easter_all(y):
    for m in (1, 2, 3):
        same("easter.easter", y, m)
    same("easter.easter", year=y, method=3)


def test_easter_consts():
    get("easter")
    for n in ("EASTER_JULIAN", "EASTER_ORTHODOX", "EASTER_WESTERN"):
        get("easter." + n)
    same("easter.easter")
    same("easter.easter", 2000, 4)


# ---------- utils ----------
@given(dts(), opt_tz)
def test_default_tzinfo(d, tz):
    same("utils.default_tzinfo", d, tz if tz is not None else PE("__import__('dateutil.tz',fromlist=['x']).tzutc()"))


@given(junk, junk)
def test_default_tzinfo_bad(a, b):
    same("utils.default_tzinfo", a, b)


@given(dts(), dts(), st.one_of(st.integers(0, 4000000).map(lambda s: td(seconds=s)), st.integers(-5, 5).map(lambda s: td(days=s)), junk))
def test_within_delta(a, b, d):
    same("utils.within_delta", a, b, d)


@given(dts(naive_only=True), st.integers(0, 3).map(lambda s: td(seconds=s)))
def test_within_delta_close(a, d):
    same("utils.within_delta", a, a, d)


@given(opt_tz)
def test_today(tz):
    get("utils")
    r = same("utils.today", tz) if tz is not None else same("utils.today")


@settings(max_examples=5)
@given(st.sampled_from([1, "UTC", b"x", [], 1.5]))
def test_today_bad(x):
    same("utils.today", x)


# ---------- zoneinfo ----------
@given(st.one_of(st.sampled_from(["UTC", "America/New_York", "Europe/London", "Nope", "", "Asia/Tokyo", "EST5EDT", "Etc/GMT+5"]), text(max_size=8), junk))
def test_zoneinfo_gettz(n):
    same("zoneinfo.gettz", n)


_ZONES = []


def _zones():
    # building a ZoneInfoFile loads every zone (slow, big), so build it once per session
    if not _ZONES:
        _ZONES.append(same("zoneinfo.ZoneInfoFile"))
        _ZONES.append(same("zoneinfo.get_zonefile_instance"))
    return _ZONES


def test_zoneinfo_misc():
    same("zoneinfo.gettz_db_metadata")
    same("zoneinfo.get_zonefile_instance")
    same("zoneinfo.get_zonefile_instance", True)
    same("zoneinfo.get_zonefile_instance", 1, 2)
    same("zoneinfo.get_zonefile_instance", foo=1)


@settings(max_examples=40)
@given(st.one_of(st.sampled_from(["UTC", "America/New_York", "Nope", "Europe/Paris", "Asia/Tokyo", "EST5EDT", "", "US/Pacific"]), text(max_size=6), junk), junk)
def test_zonefile_get(n, default):
    z, z2 = _zones()
    if not isinstance(z, Pair):
        return
    z.call("get", n, default)
    z.call("get", n)
    same("zoneinfo.ZoneInfoFile.get", z, n)
    same("zoneinfo.ZoneInfoFile.get", z, n, default)
    same("zoneinfo.ZoneInfoFile.get", z2, n)
    z.get("metadata")
    z.get("zones") if False else None


@settings(max_examples=8)
@given(junk.filter(lambda x: x is not None))
def test_zonefile_ctor(x):
    same("zoneinfo.ZoneInfoFile", x)


def test_zonefile_stream():
    same("zoneinfo.ZoneInfoFile", PE("__import__('io').BytesIO(b'')"))
    same("zoneinfo.ZoneInfoFile", PE("__import__('io').BytesIO(b'garbage'*100)"))
    same("zoneinfo.ZoneInfoFile", PE("__import__('io').BytesIO()"))
    same("zoneinfo.ZoneInfoFile", PE("__import__('io').StringIO('x')"))


IMPORT_REBUILD = "__import__('dateutil.zoneinfo.rebuild',fromlist=['x'])"
IGNORE = PE(f"({IMPORT_REBUILD}, __import__('warnings').simplefilter('ignore'), 'f')[2]")


@given(st.one_of(text(max_size=5), junk), st.one_of(st.none(), text(max_size=3)), st.sampled_from(["gz", "bz2", "xx"]))
def test_rebuild(fn, tag, fmt):
    same("easter.easter", 2000, PE(f"({IMPORT_REBUILD}, 3)[1]"))
    same("zoneinfo.rebuild.rebuild", fn)
    same("zoneinfo.rebuild.rebuild", fn, tag, fmt)
    same("zoneinfo.rebuild.rebuild", fn, tag=tag, format=fmt, zonegroups=[], metadata={})
    same("zoneinfo.rebuild.rebuild", IGNORE, tag, fmt)
    same("zoneinfo.rebuild.rebuild", IGNORE)
    same("zoneinfo.rebuild.rebuild", IGNORE, tag=tag, format=fmt, zonegroups=[1], metadata={})


def test_rebuild_warning():
    same("easter.easter", 2000, PE(f"({IMPORT_REBUILD}, 3)[1]"))
    same("zoneinfo.rebuild.RebuildDeprecationWarning", "x")
    same("zoneinfo.rebuild.RebuildDeprecationWarning")
    same("zoneinfo.rebuild.rebuild")
    same("zoneinfo.rebuild.rebuild", "a", "b", "gz", [], None, 1)


# ---------- windows (not present on this platform) ----------
def test_win():
    for _ in range(4):
        get("tz.tzwin"); get("tz.tzwinlocal")


TAR = "\nimport io, tarfile, json\ndef make(meta=True, links=True, junk=False):\n    buf = io.BytesIO()\n    tf = tarfile.open(fileobj=buf, mode='w', dereference=True)\n    for n, p in [('UTC', '/usr/share/zoneinfo/UTC'), ('Europe/London', '/usr/share/zoneinfo/Europe/London'), ('America/New_York', '/usr/share/zoneinfo/America/New_York')]:\n        tf.add(p, n)\n    if links:\n        ti = tarfile.TarInfo('Zulu'); ti.type = tarfile.SYMTYPE; ti.linkname = 'UTC'; tf.addfile(ti)\n        ti = tarfile.TarInfo('GB'); ti.type = tarfile.LNKTYPE; ti.linkname = 'Europe/London'; tf.addfile(ti)\n    if meta:\n        data = json.dumps({'metadata_version': 2.0, 'tzversion': '2020a'}).encode()\n        ti = tarfile.TarInfo('METADATA'); ti.size = len(data); tf.addfile(ti, io.BytesIO(data))\n    if junk:\n        ti = tarfile.TarInfo('Bad/Zone'); ti.size = 5; tf.addfile(ti, io.BytesIO(b'xxxxx'))\n    tf.close(); buf.seek(0)\n    return buf\n"


def tar_expr(**kw):
    a = ", ".join(f"{k}={v!r}" for k, v in kw.items())
    return PE(f"(lambda g: (exec(TAR_SRC, g), g['make']({a}))[1])({{}})".replace("TAR_SRC", repr(TAR)))


@given(st.booleans(), st.booleans(), st.booleans(), st.sampled_from(["UTC", "Zulu", "GB", "Europe/London", "America/New_York", "Bad/Zone", "Nope", "METADATA"]))
@settings(max_examples=20)
def test_zonefile_tarball(meta, links, bad, n):
    z = same("zoneinfo.ZoneInfoFile", tar_expr(meta=meta, links=links, junk=bad))
    if isinstance(z, Pair):
        z.call("get", n)
        same("zoneinfo.ZoneInfoFile.get", z, n, "dflt")
        z.get("metadata")
        z.get("zones")
