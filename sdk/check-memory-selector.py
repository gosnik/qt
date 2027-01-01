#!/usr/bin/env python3
"""Compare QT memory context offline using one fresh database per user and mode.

Defaults to synthetic TRIP_DETAILS queries. Optional public data must match
the pinned revisions. Measurements cover retrieval only, without answering
questions or invoking external providers.
"""
import argparse
import hashlib
import random
import json
import os
from pathlib import Path
import select
import signal
import statistics
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
DETAILS = (
    "the train to the coast was late",
    "she packed watercolours and a sketchbook",
    "a museum of old maps closed early",
    "her sister joined for the weekend hike",
    "the hostel served pancakes every morning",
    "rain cancelled the boat tour twice",
)
DOCS = [{"id": f"trip-{i}", "content": f"Caroline mentioned her trip: {d}"}
        for i, d in enumerate(DETAILS)]
DOCS.append({"id": "move", "content": "Caroline moved to Lisbon in spring for a design job."})
CASES = {
    "original": (
        ("What did Caroline bring along to draw?", "trip-1"),
        ("What was served for breakfast at Caroline's lodging?", "trip-4"),
        ("Which city became Caroline's home for work?", "move"),
    ),
    "heldout": (
        ("Which outing was disrupted by bad weather?", "trip-5"),
        ("Who accompanied Caroline on the weekend walk?", "trip-3"),
        ("What happened to the journey to the seaside?", "trip-0"),
    ),
}


def local_settings(args):
    if args.settings:
        source = json.loads(args.settings.read_text())
        models = source.get("llama", {}).get("models", [])
        selected = [model for model in models if model.get("id") == args.model_id]
        if len(selected) != 1:
            raise ValueError("settings must contain exactly one matching local llama model")
        path = Path(selected[0]["path"]).expanduser()
        if not path.is_absolute():
            path = args.settings.resolve().parent / path
    else:
        path = args.model
    path = path.resolve(strict=True)
    if not path.is_file() or path.suffix.lower() != ".gguf":
        raise ValueError("select an existing local GGUF model")
    # Copy only the selected file path. Never copy provider credentials or
    # unrelated settings from a user's configuration into the test home.
    return {"llama": {
        "backend": {"gpuLayers": 0},
        "context": {"contextSize": 8192},
        "models": [{"id": args.model_id, "name": args.model_id, "path": str(path),
                    "contextWindow": 8192, "maxTokens": 512}],
    }}


def diagnostic_kind(messages):
    kinds = set()
    for msg in messages:
        lower = msg.lower()
        if "timed_out=1" in lower:
            kinds.add("timeout")
        elif "output was rejected" in lower:
            kinds.add("rejected_output")
        elif "pre-search" in lower:
            kinds.add("presearch_diagnostic")
        else:
            kinds.add("other")
    return sorted(kinds)


def sample_cases():
    for cohort, cases in CASES.items():
        for index, (query, expected) in enumerate(cases):
            yield f"{cohort}-case{index}", DOCS, [(cohort, index, query, [expected])]


def pinned(path, digest):
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError(f"unexpected fixture revision: {path.name}")
    return json.loads(data)


def locomo_cases(path, per_conversation):
    conversations = pinned(path, "79fa87e90f04081343b8c8debecb80a9a6842b76a7aa537dc9fdf651ea698ff4")
    for sample in conversations:
        docs = [{"id": turn["dia_id"], "content": turn["speaker"] + ": " + turn["text"]}
                for key, turns in sample["conversation"].items()
                if key.startswith("session_") and isinstance(turns, list)
                for turn in turns]
        ids = {doc["id"] for doc in docs}
        if len(ids) != len(docs):
            raise ValueError("duplicate conversation turn")
        cases = [("locomo", f"{sample['sample_id']}/{i}", qa["question"], qa["evidence"])
                 for i, qa in enumerate(sample["qa"])
                 if qa["category"] != 5 and qa["evidence"] and set(qa["evidence"]) <= ids]
        random.Random(sample["sample_id"]).shuffle(cases)
        if len(cases) < per_conversation:
            raise ValueError("insufficient evidence-linked queries")
        yield sample["sample_id"], docs, cases[:per_conversation]


def run_mode(args, out, settings, mode, batches):
    home = out / mode / "home"
    home.mkdir(parents=True)
    # No inherited provider credentials, proxy settings or agent configuration.
    env = {k: os.environ[k] for k in ("PATH", "LD_LIBRARY_PATH", "LANG", "LC_ALL")
           if k in os.environ}
    env.update(HOME=str(home), XDG_CONFIG_HOME=str(home / "config"),
               XDG_CACHE_HOME=str(home / "cache"), QT_AMB_SETTINGS=str(settings),
               QT_AMB_PREHANDLER_MODEL=f"llama/{args.model_id}",
               QT_AMB_PRESEARCH="0" if mode == "gather_only" else "1",
               QT_AMB_GATHER="1", GGML_VK_VISIBLE_DEVICES="")
    if args.supporting_evidence:
        env["QT_AMB_SUPPORTING_EVIDENCE"] = "1"
    if mode != "fallback":
        env["QT_AMB_PREHANDLER_EXE"] = str(args.cli.resolve())
    proc = subprocess.Popen([str(args.bridge.resolve()), str(out / mode / "state")],
                            stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                            stderr=subprocess.DEVNULL, text=True, env=env,
                            start_new_session=True)
    try:
        def request(payload):
            start = time.monotonic()
            proc.stdin.write(json.dumps(payload) + "\n")
            proc.stdin.flush()
            if not select.select([proc.stdout], [], [], args.timeout)[0]:
                raise TimeoutError(f"{mode}: bridge request exceeded timeout")
            line = proc.stdout.readline()
            elapsed = round((time.monotonic() - start) * 1000)
            if not line:
                raise RuntimeError(f"{mode}: bridge exited before responding")
            response = json.loads(line)
            if not response.get("ok"):
                raise RuntimeError(f"{mode}: bridge rejected {payload['op']}")
            return response["data"], elapsed

        rows = []
        for user, docs, cases in batches:
            receipt, _ = request({"op": "ingest", "user": user, "docs": docs})
            if receipt["documents"] != len(docs):
                raise RuntimeError("incomplete ingest")
            eligible = {doc["id"] for doc in docs}
            for cohort, i, query, expected in cases:
                data, elapsed = request({"op": "context", "user": user, "query": query})
                ids = [r["doc_id"] for r in data["results"]]
                if not set(ids) <= eligible:
                    raise RuntimeError(f"{user}: out-of-scope document returned")
                trace = {}
                if args.shortlist_trace:
                    if "shortlist_doc_ids" not in data:
                        raise RuntimeError("shortlist tracing requires a benchmark-trace bridge")
                    if bool(data.get("supporting_evidence")) != args.supporting_evidence:
                        raise RuntimeError("bridge did not acknowledge requested selector profile")
                    shortlist = data["shortlist_doc_ids"]
                    if not set(shortlist) <= eligible:
                        raise RuntimeError(f"{user}: out-of-scope shortlist returned")
                    trace = {
                        "shortlist": shortlist,
                        "shortlist_hit": bool(set(expected).intersection(shortlist)),
                        "shortlist_matched_items": len(set(expected).intersection(shortlist)),
                        "shortlist_covered": set(expected) <= set(shortlist),
                    }
                rows.append({"mode": mode, "cohort": cohort, "case": i,
                             "expected": expected if args.locomo or args.precision else expected[0],
                             "exact": set(ids) == set(expected),
                             "selected": ids, "hit": bool(set(expected).intersection(ids)),
                             "matched_items": len(set(expected).intersection(ids)), "elapsed_ms": elapsed,
                             "gathered": data["gathered"],
                             "valid_selection": bool(data["isolated_agent"] and not data["deterministic_fallback"]),
                             "deterministic_fallback": bool(data["deterministic_fallback"]),
                             "search_query_count": len(data["search_queries"]),
                             "diagnostics": diagnostic_kind(data["diagnostics"]), **trace})
            if args.locomo or args.precision:
                (out / f"{mode}-partial.json").write_text(json.dumps(rows))
                print(mode, user, len(rows), flush=True)
        proc.stdin.close()
        proc.wait(timeout=30)
        if proc.returncode:
            raise RuntimeError(f"{mode}: bridge exited unsuccessfully")
        return rows
    finally:
        if proc.poll() is None:
            os.killpg(proc.pid, signal.SIGKILL)
            proc.wait()


def aggregate(rows):
    times = [row["elapsed_ms"] for row in rows]
    hits = sum(row["hit"] for row in rows)
    selected = sum(len(row["selected"]) for row in rows)
    matches = sum(row["matched_items"] for row in rows)
    def labels(row):
        value = row["expected"]
        return set(value) if isinstance(value, list) else {value}
    result = {"cases": len(rows),
            "nonempty_targets": sum(bool(labels(row)) for row in rows),
            "covered_nonempty": sum(bool(labels(row)) and labels(row) <= set(row["selected"])
                                    for row in rows),
            "empty_correct": sum(not labels(row) and not row["selected"] for row in rows),
            "valid_selections": sum(row["valid_selection"] for row in rows),
            "deterministic_fallbacks": sum(row["deterministic_fallback"] for row in rows),
            "hits": hits, "exact_sets": sum(row["exact"] for row in rows),
            "selected_items": selected,
            "labeled_selected_items": matches, "selected_item_precision": matches / selected if selected else None,
            "latency_ms": {"min": min(times), "median": statistics.median(times), "max": max(times),
                           "total": sum(times)}}
    if rows and "shortlist" in rows[0]:
        result["shortlist"] = {
            "items": sum(len(row["shortlist"]) for row in rows),
            "hits": sum(row["shortlist_hit"] for row in rows),
            "labeled_items": sum(row["shortlist_matched_items"] for row in rows),
            "covered_nonempty": sum(bool(labels(row)) and row["shortlist_covered"] for row in rows),
            "available_but_not_selected": sum(row["shortlist_hit"] and not row["hit"] for row in rows),
        }
    return result


def paired_comparisons(rows, require_trace=False):
    """Compare complete, label-identical cohorts without emitting case contents."""
    modes = {}
    for row in rows:
        mode = row["mode"]
        if mode not in ("fallback", "both", "gather_only"):
            raise ValueError("unknown comparison mode")
        key = (row["cohort"], row["case"])
        indexed = modes.setdefault(mode, {})
        if key in indexed:
            raise ValueError(f"duplicate case in {mode}")
        expected = row["expected"]
        labels = set(expected) if isinstance(expected, list) else {expected}
        indexed[key] = (row, labels, set(row["selected"]))
    if "fallback" not in modes or len(modes) < 2:
        raise ValueError("paired comparison needs fallback and at least one other mode")
    baseline = modes["fallback"]
    result = {}
    for mode, other in modes.items():
        if mode == "fallback":
            continue
        if other.keys() != baseline.keys():
            raise ValueError(f"incomplete case pairs for {mode}")
        counts = {"pairs": len(baseline), "lost_hits": 0, "gained_hits": 0,
                  "exact_set_losses": 0, "exact_set_gains": 0,
                  "lost_hits_by_outcome": {"valid_empty": 0, "valid_other": 0,
                                           "invalid": 0, "deterministic": 0}}
        trace_flags = ["shortlist" in row for row, _, _ in other.values()]
        if any(trace_flags) and not all(trace_flags):
            raise ValueError(f"incomplete shortlist trace for {mode}")
        traced = bool(trace_flags) and all(trace_flags)
        if require_trace and not traced:
            raise ValueError(f"shortlist trace missing for {mode}")
        if traced:
            counts["lost_hits_by_stage"] = {"before_selection": 0, "present_but_omitted": 0}
        for key, (row, labels, selected) in other.items():
            _, base_labels, base_selected = baseline[key]
            if labels != base_labels:
                raise ValueError(f"expected labels differ for {mode}")
            base_hit, hit = bool(labels & base_selected), bool(labels & selected)
            counts["lost_hits"] += base_hit and not hit
            counts["gained_hits"] += hit and not base_hit
            counts["exact_set_losses"] += base_selected == labels and selected != labels
            counts["exact_set_gains"] += selected == labels and base_selected != labels
            if base_hit and not hit:
                if row.get("deterministic_fallback"):
                    outcome = "deterministic"
                elif not row.get("valid_selection"):
                    outcome = "invalid"
                else:
                    outcome = "valid_other" if selected else "valid_empty"
                counts["lost_hits_by_outcome"][outcome] += 1
                if traced:
                    stage = "present_but_omitted" if labels & set(row["shortlist"]) else "before_selection"
                    counts["lost_hits_by_stage"][stage] += 1
        result[f"fallback_vs_{mode}"] = counts
    return result


def load_comparison(path):
    if path.is_file():
        data = json.loads(path.read_text())
        return data["cases"] if isinstance(data, dict) else data
    complete = path / "results.json"
    if complete.is_file():
        return load_comparison(complete)
    files = [path / f"{mode}-partial.json" for mode in ("fallback", "both", "gather_only")]
    return [row for file in files if file.is_file() for row in load_comparison(file)]


def compare_profiles(standard_path, experiment_path, subset=False):
    """Compare two completed, traced runs without exposing case data."""
    def load(path, profile):
        if path.is_dir():
            path = path / "results.json"
        data = json.loads(path.read_text())
        if not isinstance(data, dict) or data.get("selector_profile") != profile:
            raise ValueError("incorrect selector profile")
        rows = data.get("cases")
        if not isinstance(rows, list) or not rows or not isinstance(data.get("scope"), str):
            raise ValueError("missing results or scope")
        modes = {}
        for row in rows:
            mode = row["mode"]
            if mode not in ("fallback", "both", "gather_only"):
                raise ValueError("unknown comparison mode")
            key = (row["cohort"], row["case"])
            indexed = modes.setdefault(mode, {})
            if key in indexed:
                raise ValueError("duplicate case")
            expected = row["expected"]
            labels = expected if isinstance(expected, list) else [expected]
            if not all(isinstance(label, str) for label in labels) or len(set(labels)) != len(labels):
                raise ValueError("invalid labels")
            if not isinstance(row.get("shortlist"), list):
                raise ValueError("shortlist trace missing")
            indexed[key] = row
        # This also checks complete, label-identical mode pairs and trace coverage.
        paired_comparisons(rows, require_trace=True)
        if any(list(indexed) != list(modes["fallback"]) for indexed in modes.values()):
            raise ValueError("different ordered mode cases")
        return data["scope"], modes

    scope, standard = load(standard_path, "standard")
    other_scope, experiment = load(experiment_path, "supporting-evidence")
    if scope != other_scope or standard.keys() != experiment.keys():
        raise ValueError("different scopes or modes")
    baseline = standard["fallback"]
    other_baseline = experiment["fallback"]
    if subset:
        if not other_baseline.keys() < baseline.keys():
            raise ValueError("experiment must be a strict subset of standard cases")
        matched = [key for key in baseline if key in other_baseline]
    else:
        matched = list(baseline)
    if matched != list(other_baseline):
        raise ValueError("different ordered baseline cases")
    for mode in standard:
        if set(matched) != experiment[mode].keys():
            raise ValueError("incomplete profile pairs")
        for key in matched:
            row = standard[mode][key]
            other = experiment[mode][key]
            def labels(r):
                value = r["expected"]
                return set(value) if isinstance(value, list) else {value}
            if labels(row) != labels(other):
                raise ValueError("changed labels")
            if mode == "fallback" and (
                row["selected"] != other["selected"]
                or row["shortlist"] != other["shortlist"]
                or row["deterministic_fallback"] != other["deterministic_fallback"]
            ):
                raise ValueError("different ordered deterministic baseline")
    result = {"matched_cases": len(matched), "omitted_standard_cases": len(baseline) - len(matched),
              "modes": {}}
    for mode in standard:
        if mode == "fallback":
            continue
        left = [standard[mode][key] for key in matched]
        right = [experiment[mode][key] for key in matched]
        # Reuse the paired comparison logic with standard as the reference.
        paired = [dict(row, mode="fallback") for row in left]
        paired.extend(dict(row, mode="both") for row in right)
        changes = paired_comparisons(paired, require_trace=True)["fallback_vs_both"]
        result["modes"][mode] = {
            "same_ordered_shortlists": sum(
                a["shortlist"] == b["shortlist"] for a, b in zip(left, right)
            ),
            "standard": aggregate(left),
            "supporting_evidence": aggregate(right),
            "changes": changes,
        }
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bridge", type=Path, default=ROOT / "target/debug/examples/amb_bridge")
    parser.add_argument("--cli", type=Path, default=ROOT / "target/debug/qt-cli")
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--model", type=Path, help="local GGUF file")
    source.add_argument("--settings", type=Path, help="read only the matching llama model path from this JSON")
    source.add_argument("--compare-results", type=Path, help="summarize paired results offline")
    parser.add_argument("--compare-profile", type=Path,
                        help="compare this supporting-evidence run with --compare-results offline")
    parser.add_argument("--profile-subset", action="store_true",
                        help="allow the experimental run to be a strict ordered subset of the standard run")
    parser.add_argument("--model-id", default="qwen")
    parser.add_argument("--output-dir", type=Path, help="parent for a fresh selector-* run directory")
    parser.add_argument("--timeout", type=int, default=180, help="seconds per bridge request")
    parser.add_argument("--supporting-evidence", action="store_true",
                        help="use experimental local supporting-evidence prompt with traced bridge")
    parser.add_argument("--shortlist-trace", action="store_true",
                        help="record scoped candidate IDs and coverage (requires benchmark-trace bridge)")
    corpus = parser.add_mutually_exclusive_group()
    corpus.add_argument("--precision", type=Path, help="pinned PrecisionMemBench fixtures directory")
    corpus.add_argument("--locomo", type=Path, help="pinned LoCoMo data/locomo10.json")
    parser.add_argument("--per-conversation", type=int, default=30)
    parser.add_argument("--conversation", action="append", help="replay a named LoCoMo cohort, e.g. conv-30")
    parser.add_argument("--modes", nargs="+", choices=["fallback", "both", "gather_only"],
                        default=["fallback", "both", "gather_only"])
    args = parser.parse_args()
    if args.compare_profile and not args.compare_results:
        parser.error("--compare-profile requires --compare-results")
    if args.profile_subset and not args.compare_profile:
        parser.error("--profile-subset requires --compare-profile")
    if args.supporting_evidence and (not args.shortlist_trace or args.compare_results):
        parser.error("--supporting-evidence requires a new --shortlist-trace run")
    if args.compare_results:
        if args.locomo or args.precision or args.output_dir:
            parser.error("--compare-results cannot be combined with corpus or output options")
        try:
            result = (compare_profiles(args.compare_results, args.compare_profile, args.profile_subset)
                      if args.compare_profile else
                      paired_comparisons(load_comparison(args.compare_results), args.shortlist_trace))
            print(json.dumps(result, indent=2))
        except (OSError, ValueError, KeyError, TypeError) as error:
            if args.compare_profile:
                parser.error("invalid profile comparison: check profiles, scope, pairs, labels and traces")
            parser.error(f"invalid comparison: {error}")
        return
    if args.output_dir is None:
        parser.error("--output-dir is required for a run")
    if args.conversation and not args.locomo:
        parser.error("--conversation requires --locomo")
    if args.per_conversation < 1 or len(set(args.modes)) != len(args.modes):
        parser.error("select a positive sample size and unique modes")
    if not args.model_id or not all(c.isascii() and (c.isalnum() or c in "-_") for c in args.model_id):
        parser.error("model-id must contain only ASCII letters, digits, hyphens or underscores")
    if args.timeout <= 0:
        parser.error("timeout must be positive")
    for binary in (args.bridge, args.cli):
        if not binary.is_file() or not os.access(binary, os.X_OK):
            parser.error(f"executable not found: {binary}")
    settings = local_settings(args)
    args.output_dir.mkdir(parents=True, exist_ok=True)
    out = Path(tempfile.mkdtemp(prefix="selector-", dir=args.output_dir.resolve()))
    settings_file = out / "settings.json"
    settings_file.write_text(json.dumps(settings, indent=2))
    rows = []
    summary = {}
    if args.precision:
        from precision_cases import batches as precision_batches
        batches = list(precision_batches(args.precision))
        scope = "PrecisionMemBench relevantBeliefs exact sets only, prefiltered user and scope"
    elif args.locomo:
        batches = list(locomo_cases(args.locomo, args.per_conversation))
        if args.conversation:
            wanted = set(args.conversation)
            batches = [batch for batch in batches if batch[0] in wanted]
            if len(batches) != len(wanted):
                parser.error("unknown LoCoMo conversation")
        scope = "LoCoMo dialogue evidence retrieval, conversation-stratified text-only subset"
    else:
        batches = list(sample_cases())
        scope = "local synthetic fixture smoke test only"
    cohorts = sorted({case[0] for _, _, cases in batches for case in cases})
    print(f"Run: {out}", flush=True)
    for mode in args.modes:
        mode_rows = run_mode(args, out, settings_file, mode, batches)
        rows.extend(mode_rows)
        summary[mode] = {
            cohort: aggregate([row for row in mode_rows if row["cohort"] == cohort])
            for cohort in cohorts
        }
        result = {"scope": scope, "cases": rows, "summary": summary,
                  "selector_profile": "supporting-evidence" if args.supporting_evidence else "standard"}
        if "fallback" in summary and len(summary) > 1:
            result["paired_comparisons"] = paired_comparisons(rows, args.shortlist_trace)
        (out / "results.json").write_text(json.dumps(result, indent=2))
        print(mode, json.dumps(summary[mode]), flush=True)
    print(f"Results: {out / 'results.json'}")


if __name__ == "__main__":
    main()
