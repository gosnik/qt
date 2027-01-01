"""Scoped PrecisionMemBench relevant-beliefs fixtures for local retrieval evaluation.

``batches(root)`` takes the pinned fixture directory and yields isolated
(user, scope) corpora and exact expected relevant ID sets. This is not the
official end-to-end adapter or its persona, pinned, question or session score.
"""
from collections import defaultdict
from hashlib import sha256
import json
from pathlib import Path

_HASHES = {
    "beliefs.seed.json": "35659b3b9a581b644fc6746e1b4e902c3e7b56c0973b546bf7b0816a69e3de98",
    "retrieval.cases.json": "09e99f0852280538abe34b03570f65583fdb10df3c554b7150f0f665d5db709c",
    "session-retrieval.cases.json": "f24a359cdb2bf50237e1ab463af938cd54a81917f64c8d97304de318aed4cc1c",
}


def batches(root):
    """Yield ``(safe_user_key, docs, cases)`` grouped by user and exact scope."""
    root = Path(root)
    data = {}
    for name, expected in _HASHES.items():
        raw = (root / name).read_bytes()
        if sha256(raw).hexdigest() != expected:
            raise ValueError(f"Unexpected fixture SHA256: {name}")
        data[name] = json.loads(raw)
    beliefs = data["beliefs.seed.json"]
    ids = [b["_id"] for b in beliefs]
    if len(ids) != len(set(ids)):
        raise ValueError("Duplicate belief ID")
    groups = defaultdict(list)
    for case in data["retrieval.cases.json"]:
        relevant = case["expect"].get("relevantBeliefs", {})
        if "shouldOnlyInclude" not in relevant:
            continue
        user = case.get("userId", "test-user")
        scope = tuple(case["scope"])
        groups[(user, scope)].append(case)
    for (user, scope), cases in groups.items():
        scope_set = set(scope)
        eligible = [b for b in beliefs if b["user_id"] == user
                    and scope_set.intersection(b["scope"])
                    and not b["pinned"] and b["type"] != "open_question"
                    and b["epistemic_status"] != "superseded"
                    and b["resolved_at"] is None and b["superseded_by"] is None]
        docs = [{"id": b["_id"], "content": " ".join(
            str(part) for part in [b["canonical_name"], *b["aliases"], b["content"], b["why_it_matters"]] if part
        )} for b in eligible]
        allowed = {d["id"] for d in docs}
        selected = []
        for case in cases:
            expected = case["expect"]["relevantBeliefs"]["shouldOnlyInclude"]
            if len(expected) != len(set(expected)) or not set(expected) <= allowed:
                raise ValueError(f"Invalid or ineligible expected IDs: {case['caseId']}")
            selected.append(("precision", case["caseId"], case["query"], expected))
        # No fixture strings enter a filesystem path or bridge user name.
        key = "precision-" + sha256(json.dumps([user, scope], ensure_ascii=False,
                                              separators=(",", ":")).encode()).hexdigest()
        yield key, docs, selected


if __name__ == "__main__":
    import sys
    batches_ = list(batches(sys.argv[1]))
    print(f"{len(batches_)} isolated user/scope batches, "
          f"{sum(len(cases) for _, _, cases in batches_)} exact-set cases, "
          f"{sum(len(docs) for _, docs, _ in batches_)} scoped document entries")
