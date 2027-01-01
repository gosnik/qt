#!/usr/bin/env python3
"""Check the correspondence between key windows and CPU render boundaries."""
import runpy
from pathlib import Path

render_timings = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))["render_timings"]


def check(vulkan=False):
    starts = range(1000, 9000, 1000)
    windows = [(s, s + (200 if s == 5000 else 90)) for s in starts]
    keys = [f"qt-phases-us {s+1} {s+5} {s+10} {s+30} {s+95}" for s in starts]
    graph = [f"qt-graph-us {s+5} {s+12} {s+18} {s+50} {s+75}" for s in starts]
    returns = [f"qt-render-us {s+5} {s+10} {s+30} {s+95}" for s in starts]
    returns.append("qt-render-us 4980 4985 4990 5015")

    def trace(records, spans=windows, phases=keys, frames=returns):
        return render_timings("\n".join(phases + records + frames).encode(), spans)

    if vulkan:
        presents = [f"qt-vk-present-us {s+75} {s+92} 0 1" for s in starts]
        result = render_timings("\n".join(keys + graph + returns + presents).encode(), windows, vulkan=True)
        assert result["columns"][-4:] == ("before_present", "present", "after_present", "residual")
        assert result["samples_us"][5][-4:] == [0, 17, 3, -5]
        for label, records in [
            ("missing present", presents[:-1]),
            ("duplicate present", presents + presents[:1]),
            ("bad present result", [presents[0].replace(" 0 1", " 1 1")] + presents[1:]),
            ("bad swapchain", [presents[0].replace(" 0 1", " 0 2")] + presents[1:]),
            ("present before finish", [presents[0].replace("1075", "1060")] + presents[1:]),
            ("reversed present", [presents[0].replace("1092", "1074")] + presents[1:]),
            ("present after pixels", [presents[0].replace("1075", "1091")] + presents[1:]),
            ("missing warmup present", presents[1:]),
            ("present after returned", [presents[0].replace("1092", "1100")] + presents[1:]),
        ]:
            try:
                render_timings("\n".join(keys + graph + returns + records).encode(), windows, vulkan=True)
            except RuntimeError:
                continue
            raise AssertionError(f"Accepted {label}")
        unrelated = presents + ["qt-vk-present-us 1 2 0 1", "qt-vk-present-us 20000 20001 0 1"]
        render_timings("\n".join(keys + graph + returns + unrelated).encode(), windows, vulkan=True)
        return
    result = trace(graph)
    assert result["warmups"] == 4
    assert result["insert_ms"]["total"]["n"] == 2
    assert result["insert_ms"]["total"]["p95"] == .2
    assert result["insert_ms"]["at_p95"]["residual"] == .105
    assert result["delete_ms"]["at_p95"]["residual"] == -.005
    assert result["samples_us"][5] == [1, 4, 5, 2, 6, 12, 20, 25, 20, -5]
    prior = result["prior_observations"][4]
    assert prior["at_input"] == prior["at_handoff"] == 1
    assert prior["prior_remaining_ms"] == .01
    # Later project switching uses the same trace channels.
    assert trace(graph + ["qt-graph-us 9005 9012 9018 9050 9075"],
                 phases=keys + ["qt-phases-us 9001 9005 9010 9030 9095"]) == result

    for label, opts in [
        ("missing graph", dict(records=graph[:-1])),
        ("duplicate graph", dict(records=graph + graph[:1])),
        ("missing warmup", dict(records=graph[1:])),
        ("wrong key", dict(records=[graph[0].replace("1005", "1006")] + graph[1:])),
        ("missing phase", dict(records=graph, phases=keys[1:])),
        ("missing return", dict(records=graph, frames=returns[1:])),
        ("duplicate return", dict(records=graph, frames=returns + returns[:1])),
        ("mismatched extraction", dict(records=graph, frames=[returns[0].replace("1010", "1011")] + returns[1:])),
        ("mismatched entry", dict(records=graph, frames=[returns[0].replace("1030", "1031")] + returns[1:])),
        ("overlap", dict(records=graph, spans=[(1000, 2001)] + windows[1:])),
        ("early prepare", dict(records=[graph[0].replace("1012", "1009")] + graph[1:])),
        ("late prepare", dict(records=[graph[0].replace("1018", "1031")] + graph[1:])),
        ("reversed submit", dict(records=[graph[0].replace("1050", "1080")] + graph[1:])),
        ("late submit", dict(records=[graph[0].replace("1075", "1096")] + graph[1:])),
    ]:
        try:
            trace(**opts)
        except RuntimeError:
            continue
        raise AssertionError(f"Accepted {label}")


if __name__ == "__main__":
    check()
    check(True)
    print("Verified edit, graph and render alignment and rejected fourteen invalid frame traces and nine invalid presentation traces")
