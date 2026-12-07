#!/usr/bin/env python3
"""The rename sweep's post-step: the bridge schemas' digests written again.

A bridge schema (a JSON object with a "protocol" and a "sha256:" "digest") carries the digest of
its own content (crates/cognate-bridge-gen digest(): the document without "digest", every
"description" key dropped, as canonical JSON with sorted keys, hashed with SHA-256). The sweep
renames keys and values inside it, so the digest is computed again here for every schema of the
checkout, and its old value is replaced by the new one in every text file that names it (the
generated modules and clients that pin that schema). Nothing else changes.

    python3 tools/rename/schema_digests.py [--check]
"""

import hashlib
import json
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


def strip_descriptions(value):
    if isinstance(value, dict):
        return {k: strip_descriptions(v) for k, v in value.items() if k != "description"}
    if isinstance(value, list):
        return [strip_descriptions(v) for v in value]
    return value


def digest(document):
    body = {k: v for k, v in document.items() if k != "digest"}
    canonical = json.dumps(strip_descriptions(body), sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    return "sha256:" + hashlib.sha256(canonical.encode("utf-8")).hexdigest()


def files():
    out = subprocess.run(
        ["git", "-C", ROOT, "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
        capture_output=True,
        check=True,
    ).stdout
    # A path git still lists but the checkout no longer has (renamed, not yet added) is gone.
    return sorted({p for p in out.decode("utf-8").split("\0") if p and os.path.isfile(os.path.join(ROOT, p))})


def read(path):
    with open(os.path.join(ROOT, path), "rb") as f:
        data = f.read()
    if b"\0" in data:
        return None
    try:
        return data.decode("utf-8")
    except UnicodeDecodeError:
        return None


def main(argv):
    check = argv[1:] == ["--check"]
    paths = files()
    renamed = {}
    for path in paths:
        if not path.endswith(".json"):
            continue
        text = read(path)
        try:
            document = json.loads(text) if text is not None else None
        except ValueError:
            continue
        old = document.get("digest") if isinstance(document, dict) else None
        if not isinstance(old, str) or not old.startswith("sha256:") or "protocol" not in document:
            continue
        new = digest(document)
        if new != old:
            renamed[old] = new
            print(f"{path}: {old} -> {new}")
    changed = 0
    for path in paths:
        text = read(path)
        if text is None or not any(old in text for old in renamed):
            continue
        for old, new in renamed.items():
            text = text.replace(old, new)
        changed += 1
        if not check:
            with open(os.path.join(ROOT, path), "w", encoding="utf-8", newline="") as f:
                f.write(text)
    print(f"schema digests: {len(renamed)} changed, {changed} files {'to write' if check else 'written'}")
    return 1 if check and changed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
