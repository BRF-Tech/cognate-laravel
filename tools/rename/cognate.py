#!/usr/bin/env python3
"""The rename sweep: Phrust and Phgo become Cognate for Laravel.

    python3 tools/rename/cognate.py --check [--proposed] [--report FILE]   list, change nothing
    python3 tools/rename/cognate.py [--proposed] [--report FILE]           rewrite the checkout

It applies tools/rename/map.toml to the text of every file of the checkout (the files git
tracks, or every file under the root when it isn't a git checkout) and to every file path, in a
fixed order, then runs the map's post-steps (the shared vectors written again, the bridge
schemas' digests computed again), so the same checkout always gives the same result, and a
second run changes nothing. --check exits 1 when something would change, and runs no post-step.
Both modes report, per map row, the files and the occurrences it changes, and list for the
manual pass:

- collisions: a name a row writes that the checkout already uses for something else (for
  example X-Phrust-Nonce becoming X-Cognate-Nonce, which the connector already sends);
- leftovers: every token that still says phrust or phgo after the decided rows;
- tracker references the rows don't handle (task #N, F<n>, #N next to an F<n>).

It needs Python 3.11 or later (tomllib) and nothing else.
"""

import argparse
import collections
import fnmatch
import json
import os
import re
import subprocess
import sys
import tomllib

HERE = os.path.dirname(os.path.abspath(__file__))
TOKEN = re.compile(r"[A-Za-z0-9_][A-Za-z0-9_.\-/\\]*[A-Za-z0-9_]|[A-Za-z0-9_]")
OLD = re.compile(r"phrust|phgo", re.IGNORECASE)
TRACKER = [
    ("task", re.compile(r"\btask #[0-9]+")),
    ("defect", re.compile(r"(?<![:\w])F[0-9]+\b(?!\s*\|)")),
    ("numbered", re.compile(r"\((?:[^()]*, )?#[0-9]+\)|\b(?:Phrust|Phgo|Cognate) #[0-9]+")),
]
# Rust and Go names that look like a defect label and are not: FieldType's float variants.
NOT_DEFECTS = re.compile(r"(?:::|\.)F(?:32|64)\b|\bF(?:32|64)\b(?= ?(?:\||=>|,|\)))")


class Row:
    def __init__(self, raw, index):
        self.id = raw["id"]
        self.kind = raw["kind"]
        self.status = raw.get("status", "decided")
        self.files = raw.get("files")
        self.paths = raw.get("paths", True)
        if self.kind == "literal":
            self.pattern = re.compile(re.escape(raw["from"]))
            self.to = raw["to"].replace("\\", "\\\\")
        elif self.kind == "regex":
            source = raw["from"]
            # A name right after an escape in a string literal ("\\nphgo", "\\tX-Phrust-...") starts a
            # word too: a leading \b also matches after \n, \r and \t written out.
            if source.startswith("\\b"):
                source = "(?:(?<=\\\\[nrt])|\\b)" + source[2:]
            self.pattern = re.compile(source)
            self.to = raw["to"]
        else:
            raise SystemExit(f"map row {index} ({self.id}): kind must be literal or regex")
        if self.status not in ("decided", "proposed"):
            raise SystemExit(f"map row {self.id}: status must be decided or proposed")

    def applies_to(self, path):
        return self.files is None or any(fnmatch.fnmatch(path, p) for p in self.files)

    def apply(self, text):
        return self.pattern.subn(self.to, text)


def load_map(proposed):
    with open(os.path.join(HERE, "map.toml"), "rb") as f:
        raw = tomllib.load(f)
    if raw.get("version") != 1:
        raise SystemExit("map.toml: version must be 1")
    rows = [Row(r, i) for i, r in enumerate(raw.get("row", []))]
    ids = [r.id for r in rows]
    if len(ids) != len(set(ids)):
        raise SystemExit("map.toml: row ids must be unique")
    active = [r for r in rows if r.status == "decided" or proposed]
    posts = raw.get("post", [])
    accepted = {a["token"]: a["why"] for a in raw.get("accept", [])}
    for post in posts:
        if not isinstance(post.get("run"), list) or not post["run"]:
            raise SystemExit(f"map.toml: post-step {post.get('id')} needs a run list")
    return active, rows, raw.get("exclude", []), posts, accepted


def files_of(root, exclude):
    try:
        out = subprocess.run(["git", "-C", root, "ls-files", "-z"], capture_output=True, check=True).stdout
        paths = [p for p in out.decode("utf-8").split("\0") if p]
    except (OSError, subprocess.CalledProcessError):
        paths = []
        for dirpath, dirnames, filenames in os.walk(root):
            # Not a git checkout: what git wouldn't track (build output, dependencies) is skipped.
            dirnames[:] = sorted(d for d in dirnames if d not in (".git", "target", "vendor", "node_modules"))
            for name in filenames:
                paths.append(os.path.relpath(os.path.join(dirpath, name), root).replace(os.sep, "/"))
    kept = (p for p in paths if not any(fnmatch.fnmatch(p, e) or fnmatch.fnmatch("/" + p, e) for e in exclude))
    # A path git still lists but the checkout no longer has (renamed and not yet added) is gone.
    return sorted(p for p in kept if os.path.isfile(os.path.join(root, p)))


def read_text(full):
    with open(full, "rb") as f:
        data = f.read()
    if b"\0" in data:
        return None
    try:
        return data.decode("utf-8")
    except UnicodeDecodeError:
        return None


def transform(text, path, rows, counts):
    for row in rows:
        if not row.applies_to(path):
            continue
        text, n = row.apply(text)
        if n and counts is not None:
            counts[row.id][0] += 1
            counts[row.id][1] += n
    return text


def rename(path, rows, counts):
    new = path
    for row in rows:
        if row.paths:
            new, n = row.apply(new)
            if n and counts is not None:
                counts[row.id][2] += 1
    return new


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--check", action="store_true", help="list what would change, change nothing")
    parser.add_argument("--proposed", action="store_true", help="apply the proposed rows too")
    parser.add_argument("--report", help="write the full report as JSON to this file")
    parser.add_argument("--no-post", action="store_true", help="skip the post-steps (a directory that isn't a checkout)")
    parser.add_argument("--root", default=os.path.dirname(os.path.dirname(HERE)), help="the checkout")
    args = parser.parse_args(argv[1:])
    rows, all_rows, exclude, posts, accepted = load_map(args.proposed)
    root = os.path.abspath(args.root)

    counts = collections.defaultdict(lambda: [0, 0, 0])
    before_tokens = collections.Counter()
    changed, moved, skipped, not_idempotent = {}, {}, [], []
    leftovers = collections.defaultdict(lambda: [0, set()])
    tracker = collections.defaultdict(list)
    for path in files_of(root, exclude):
        text = read_text(os.path.join(root, path))
        if text is None:
            skipped.append(path)
            new_path = rename(path, rows, counts)
            if new_path != path:
                moved[path] = new_path
            continue
        before_tokens.update(TOKEN.findall(text))
        new = transform(text, path, rows, counts)
        new_path = rename(path, rows, counts)
        if transform(new, new_path, rows, None) != new or rename(new_path, rows, None) != new_path:
            not_idempotent.append(path)
        if new != text:
            changed[path] = new
        if new_path != path:
            moved[path] = new_path
        for token in TOKEN.findall(new):
            if OLD.search(token):
                leftovers[token][0] += 1
                leftovers[token][1].add(new_path)
        for line_no, line in enumerate(new.split("\n"), 1):
            for kind, pattern in TRACKER:
                for m in pattern.finditer(line):
                    if kind == "defect" and NOT_DEFECTS.search(line[max(0, m.start() - 12) : m.end() + 4]):
                        continue
                    tracker[kind].append(f"{new_path}:{line_no}: {line.strip()[:160]}")

    # A name a row writes that the checkout already has, which the row didn't write.
    collisions = []
    accepted_hits = []
    seen = set()
    lowered = collections.Counter(t.lower() for t in before_tokens)
    for token in sorted(before_tokens):
        if not OLD.search(token):
            continue
        mapped = transform(token, "", [r for r in rows if r.files is None], None)
        if mapped == token or mapped in seen:
            continue
        seen.add(mapped)
        if token in accepted:
            accepted_hits.append(f"{token} -> {mapped}: accepted ({accepted[token]})")
            continue
        if mapped in before_tokens:
            collisions.append(f"{token} -> {mapped}: already used ({before_tokens[mapped]} times)")
        elif mapped.lower() in lowered and mapped.lower().startswith("x-"):
            collisions.append(f"{token} -> {mapped}: already used as a header, in another case")
    targets = [p for p in moved.values()]
    for p, n in collections.Counter(targets).items():
        if n > 1 or (p not in moved and os.path.exists(os.path.join(root, p))):
            collisions.append(f"path {p}: two files would get it, or it exists")

    print(f"map: {len(rows)} of {len(all_rows)} rows ({'decided and proposed' if args.proposed else 'decided only'})")
    print(f"{'row':<22} {'status':<9} {'files':>6} {'occurrences':>12} {'paths':>6}")
    for row in all_rows:
        c = counts.get(row.id, [0, 0, 0])
        active = "" if row in rows else " (not applied)"
        print(f"{row.id:<22} {row.status:<9} {c[0]:>6} {c[1]:>12} {c[2]:>6}{active}")
    print(f"files changed: {len(changed)}; paths renamed: {len(moved)}; not text (paths only): {len(skipped)}")
    print(f"collisions: {len(collisions)}")
    for c in collisions:
        print("  " + c)
    print(f"accepted collisions: {len(accepted_hits)}")
    for c in accepted_hits:
        print("  " + c)
    print(f"not idempotent: {len(not_idempotent)}")
    for p in not_idempotent:
        print("  " + p)
    ranked = sorted(leftovers.items(), key=lambda kv: (-kv[1][0], kv[0]))
    print(f"leftover tokens with phrust/phgo: {len(ranked)} distinct, {sum(v[0] for _, v in ranked)} in all (top 40)")
    for token, (n, files) in ranked[:40]:
        print(f"  {n:>6} in {len(files):>4} files  {token}")
    for kind, hits in sorted(tracker.items()):
        print(f"tracker references left ({kind}): {len(hits)}")
        for hit in hits[:15]:
            print("  " + hit)

    if args.report:
        with open(args.report, "w", encoding="utf-8", newline="\n") as f:
            json.dump(
                {
                    "rows": {r.id: dict(zip(("files", "occurrences", "paths"), counts.get(r.id, [0, 0, 0])), status=r.status, applied=r in rows) for r in all_rows},
                    "changed": sorted(changed),
                    "moved": dict(sorted(moved.items())),
                    "not_text": skipped,
                    "collisions": collisions,
                    "accepted_collisions": accepted_hits,
                    "not_idempotent": not_idempotent,
                    "leftovers": {t: {"count": n, "files": sorted(files)} for t, (n, files) in ranked},
                    "tracker": {k: v for k, v in sorted(tracker.items())},
                },
                f,
                indent=1,
                sort_keys=True,
            )
            f.write("\n")

    if not_idempotent:
        print("refused: the map isn't idempotent on the files listed")
        return 2
    for post in posts:
        note = " (would run)" if args.check else " (skipped: --no-post)" if args.no_post else ""
        print(f"post-step {post['id']}: {' '.join(post['run'])}{note}")
    if args.check:
        return 1 if changed or moved else 0
    for path, text in changed.items():
        with open(os.path.join(root, path), "w", encoding="utf-8", newline="") as f:
            f.write(text)
    for path, new_path in moved.items():
        os.renames(os.path.join(root, path), os.path.join(root, new_path))
    print(f"wrote {len(changed)} files, renamed {len(moved)}")
    for post in [] if args.no_post else posts:
        done = subprocess.run(post["run"], cwd=root, capture_output=True, text=True)
        print(f"post-step {post['id']}: exit {done.returncode}")
        if done.returncode != 0:
            print(done.stdout[-2000:] + done.stderr[-2000:])
            return 3
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
