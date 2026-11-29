"""Repackage a port's wheel under the original's distribution name and version.

A port builds as ``<lib>-rust-port``, so it can't be mistaken for the original on PyPI.
To try it in place of the original, pip and ``importlib.metadata`` have to see the
original's name and version: dependents declare ``parse`` and check
``importlib.metadata.version("parse")``. Only the metadata changes; the compiled module
is the port's, byte for byte. Never publish a drop-in wheel.
"""

from __future__ import annotations

import base64
import hashlib
import re
import zipfile
from pathlib import Path


def _wheel_name(name: str) -> str:
    """A distribution name as wheel file names spell it (PEP 427)."""
    return re.sub(r"[-_.]+", "_", name)


def _record_hash(data: bytes) -> str:
    digest = base64.urlsafe_b64encode(hashlib.sha256(data).digest()).rstrip(b"=").decode()
    return f"sha256={digest}"


def make_drop_in(wheel: str | Path, name: str, version: str, out_dir: str | Path) -> Path:
    """Write a copy of ``wheel`` that installs as ``name`` ``version``; return its path."""
    wheel = Path(wheel)
    old_name, old_version, tags = wheel.stem.split("-", 2)
    old_info = f"{old_name}-{old_version}.dist-info"
    new_info = f"{_wheel_name(name)}-{version}.dist-info"
    out = Path(out_dir) / f"{_wheel_name(name)}-{version}-{tags}.whl"
    out.parent.mkdir(parents=True, exist_ok=True)
    files: dict[str, bytes] = {}
    with zipfile.ZipFile(wheel) as source:
        for info in source.infolist():
            if info.is_dir():
                continue
            path = info.filename
            if path.startswith(old_info + "/"):
                path = new_info + path[len(old_info):]
            files[path] = source.read(info)
    metadata = files[f"{new_info}/METADATA"].decode("utf-8")
    metadata = re.sub(r"(?m)^Name: .*$", f"Name: {name}", metadata, count=1)
    metadata = re.sub(r"(?m)^Version: .*$", f"Version: {version}", metadata, count=1)
    if "Summary:" in metadata:
        metadata = re.sub(r"(?m)^Summary: .*$", "Summary: Drop-in build of an experimental Rust port; not the original", metadata, count=1)
    files[f"{new_info}/METADATA"] = metadata.encode("utf-8")
    record_path = f"{new_info}/RECORD"
    files.pop(record_path, None)
    lines = [f"{path},{_record_hash(data)},{len(data)}" for path, data in sorted(files.items())]
    lines.append(f"{record_path},,")
    files[record_path] = ("\n".join(lines) + "\n").encode("utf-8")
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as target:
        for path in sorted(files, key=lambda p: (p.startswith(new_info), p)):  # dist-info last, as wheels do
            target.writestr(path, files[path])
    return out
