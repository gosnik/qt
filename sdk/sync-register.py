"""Refresh plan pointers while retaining audit history and explicit assignments."""
import argparse
import graphlib
import hashlib
import json
import re
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--check", action="store_true", help="Check evidence and plan alignment without writing")
args = parser.parse_args()
root = Path(__file__).resolve().parents[1]
path = root / "docs/implementation-register.jsonl"
original = path.read_text() if path.exists() else ""
prior = {r["id"]: r for r in map(json.loads, original.splitlines())}
if len(prior) != len(original.splitlines()):
    raise SystemExit("Duplicate register ID")
rows = {}
checked = set()
section = ""
parents = {}
for line, raw in enumerate((root / "PLAN.md").read_text().splitlines(), 1):
    if raw.startswith("#"):
        section = raw.lstrip("# ")
        parents.clear()
    match = re.match(r"^( *)- \[([ xX])\] (.*)", raw)
    if not match:
        continue
    indent, mark, requirement = match.groups()
    key = hashlib.sha256((section + "\n" + requirement).encode()).hexdigest()[:12]
    if mark.lower() == "x":
        checked.add(key)
    if key in rows:
        raise ValueError(f"Duplicate requirement at {line}")
    for depth in list(parents):
        if depth >= len(indent):
            del parents[depth]
    row = prior.pop(key, dict(id=key, original=requirement, state="Pending",
        owner="coordinator", dependencies=[], modules=[], acceptance="Original requirement and subordinate checks in PLAN.md",
        validation=[], issues=["Fresh audit pending"], decisions=[]))
    if row["original"] != requirement:
        raise SystemExit(f"Original requirement mismatch at {line}")
    row.update(line=line, section=section, parent=parents.get(max(parents, default=-1)))
    parents[len(indent)] = key
    rows[key] = row
if prior:
    raise SystemExit(f"Reconcile changed requirements before sync: {list(prior)}")
# Dependencies point from an acceptance gate to its prerequisites.
# Parent is a location in PLAN, not a prerequisite of the child.
graph = {key: row["dependencies"] for key, row in rows.items()}
unknown = {ref for refs in graph.values() for ref in refs if ref not in rows}
if unknown:
    raise SystemExit(f"Unknown requirement dependencies: {sorted(unknown)}")
try:
    graphlib.TopologicalSorter(graph).prepare()
except graphlib.CycleError as error:
    raise SystemExit(f"Cyclic requirement dependencies: {error.args[1]}") from error
updated = "".join(json.dumps(r, ensure_ascii=False) + "\n" for r in rows.values())
if args.check:
    states = {"Pending", "Blocked", "In progress", "Awaiting review",
              "Awaiting integration", "Awaiting validation", "Complete"}
    for key, row in rows.items():
        done = row["state"] == "Complete"
        if row["state"] not in states or (key in checked) != done:
            raise SystemExit(f"Check completion state for {key}")
        if not all(row.get(k) for k in ("owner", "modules", "acceptance", "validation")):
            raise SystemExit(f"Missing audit details for {key}")
        if bool(row["issues"]) == done:
            raise SystemExit(f"Check recorded issues for {key}")
        if done and any(dep not in checked for dep in row["dependencies"]):
            raise SystemExit(f"Unfinished prerequisite for {key}")
    if updated != original:
        raise SystemExit("Register is stale. Run sdk/sync-register.py and review the changes.")
else:
    path.write_text(updated)
print(len(rows), "requirements")
