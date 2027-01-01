#!/usr/bin/env python3
"""Check Page caret and deletion across Markdown boundaries on private Xvfb."""
import argparse
import json
import os
from pathlib import Path
import runpy
import subprocess as sp
import time

from qt_novelist import copy
from qt_xvfb import X, XT

scenarios = ("task_passage", "task_partial_start", "task_partial_end", "task_cell", "task_button", "task_guard", "task_blank", "make_tasks", "make_tasks_focus", "make_tasks_numbered", "delete_heading", "delete_heading_focus", "delete_word", "delete_word_focus", "paste_search", "paste_lf", "paste_lf_focus", "mixed_clipboard", "mixed_clipboard_focus", "table_style", "table_style_focus", "table_pipe", "table_pipe_focus", "ordered_link", "ordered_link_focus", "prefix", "join", "newline", "nested_join", "nested_newline", "mixed_left", "mixed_right", "paste_start", "paste_replace", "paste_paragraph", "nested_paragraph", "sibling_paragraph", "long_formatted", "paste_link_paragraph", "focus_paste_paragraph", "focus_nested_paragraph", "focus_sibling_paragraph", "focus_soft_link", "hard_break", "hard_focus", "hard_link", "ordered_break", "ordered_break_focus", "escaped_prose", "escaped_focus", "escaped_source", "footnote_format", "image_format", "image_only", "neighboring_image", "recovery_note", "recovery_image", "recovery_focus", "recovery_mouse", "recovery_stale", "recovery_word", "soft_list", "soft_quote", "soft_plain", "link", "quote", "list", "list_link_enter", "list_blank_enter", "list_number", "list_year", "list_quantity", "list_period", "list_nested", "list_lift", "quote_link_enter", "quote_blank_enter", "list_split", "list_bold_split", "quote_split", "list_start", "list_ordered_start", "quote_start", "list_nested_start", "emphasis_space_before", "emphasis_space_after", "emphasis_crlf_after", "emphasis_insert", "checklist", "checklist_focus", "numbered_checklist", "numbered_checklist_focus", "checklist_excerpt", "checklist_blank", "checklist_words", "nested_child", "nested_excerpt", "nested_parent", "nested_lift", "nested_guard")
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("output", type=Path)
parser.add_argument("--scenario", choices=scenarios, action="append",
                    help="Run only the selected scenario; repeat to select several")
parser.add_argument("--table-toolbar", action="store_true",
                    help="Use the Bold and Italic buttons in the two table style scenarios")
args = parser.parse_args()
if args.table_toolbar and not args.scenario:
    args.scenario = ["table_style", "table_style_focus"]
out = args.output.resolve()
out.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
results = {}
failures = []


def check(name, actual, expected):
    results[name] = {"actual": actual, "expected": expected, "pass": actual == expected}
    if actual != expected:
        failures.append(name)
    (out / "result.json").write_text(json.dumps(results, ensure_ascii=False, indent=2) + "\n")


# Separate desktops give each fixture an indexed, existing article.md.
for scenario in args.scenario or scenarios:
    with editor["desktop"](args.binary.resolve(), 60) as (ui, display, _, root):
        path = root / "project-first/article.md"
        original = {
            "task_passage": 'Before.\r\n\r\n**Sea** [café](map.md "潮")\r\n\r\nTail.',
            "task_partial_start": 'Before.\r\n\r\n**Sea** [café](map.md "潮")\r\n\r\nTail.',
            "task_partial_end": 'Before.\r\n\r\n**Sea** [café](map.md "潮")\r\n\r\nTail.',
            "task_cell": '| Sea | Sky |\r\n| --- | --- |\r\n| Fog | Sun |\r\n',
            "task_button": 'Sea [café](map.md "潮")\r\n\r\nTail.',
            "task_guard": 'Sea\r\n> Quoted **words**',
            "task_blank": '\r\n\r\nTail.',
            "make_tasks": '**Sea**\r\n[café](map.md "潮")',
            "make_tasks_focus": '**Sea**\r\n[café](map.md "潮")',
            "make_tasks_numbered": '09) [X] Keep\r\n    + **Sea**\r\n10) [café](map.md "潮")',
            "quote": "> First\r\n> Second\r\n",
            "list": "- First\r\n+ Second\r\n",
            "prefix": "one\r\n\r\nTail café 🌊.\r\n",
            "join": "🌊 Start\r\n\r\n**one** **two**\r\n\r\nFin 🐚.\r\n",
            "newline": "🌊 Start\r\n\r\n**one**\r\n**two**\r\n\r\nFin 🐚.\r\n",
            "nested_join": "🌊 Start\r\n\r\n[***one*** ___two___](a.md \"Fog\")\r\n\r\nFin 🐚.\r\n",
            "nested_newline": "🌊 Start\r\n\r\n__*one*__\r\n_**two**_\r\n\r\nFin 🐚.\r\n",
            "mixed_left": "🌊 Start\r\n\r\n***one*** __two__\r\n\r\nTail café.\r\n",
            "mixed_right": "🌊 Start\r\n\r\n[*one* __*two*__](a.md \"Fog\")\r\n\r\nTail café.\r\n",
            "paste_start": "In **mist** now\r\n\r\nTail café.\r\n",
            "paste_replace": "In [***mist***](a.md \"Fog\") now\r\n\r\nTail café.\r\n",
            "delete_heading": "## **海 mist** now ###\r\n\r\nTail café.\r\n",
            "delete_heading_focus": "## **海 mist** now ###\r\n\r\nTail café.\r\n",
            "delete_word": 'A [***海 mist***](map.md "潮") now.\r\n\r\nTail café.\r\n',
            "delete_word_focus": 'A [***海 mist***](map.md "潮") now.\r\n\r\nTail café.\r\n',
            "paste_search": "海 霧\r\n\r\nTail café.\r\n",
            "paste_lf": "海 霧\r\n\r\nTail café.\r\n",
            "paste_lf_focus": "海 霧\r\n\r\nTail café.\r\n",
            "mixed_clipboard": "In **mist** now\r\n\r\nTail café.\r\n",
            "mixed_clipboard_focus": "In **mist** now\r\n\r\nTail café.\r\n",
            "paste_paragraph": "In **mist** now\r\n\r\nTail café.\r\n",
            "nested_paragraph": "In **blue _mist_ falls** now\r\n\r\nTail café.\r\n",
            "sibling_paragraph": "In **[blue](b.md) _mist_ [falls](c.md)** now\r\n\r\nTail café.\r\n",
            "long_formatted": "",
            "focus_paste_paragraph": "In [**mist**](a.md \"Fog\") now\r\n\r\nTail café.\r\n",
            "focus_nested_paragraph": 'In [blue **mist** falls](a.md "Fog") now\r\n\r\nTail café.\r\n',
            "focus_sibling_paragraph": 'In [**mist** _falls_](a.md "Fog") now\r\n\r\nTail café.\r\n',
            "escaped_prose": "In \\*mist\\* and \\_fog\\_ now.\r\n\r\nTail café.\r\n",
            "escaped_source": "In \\*mist\\* and \\_fog\\_ now.\r\n\r\nTail café.\r\n",
            "escaped_focus": "In \\*mist\\* and \\_fog\\_ now.\r\n\r\nTail café.\r\n",
            "footnote_format": "海[^1] and mist.\r\n\r\n[^1]: Café.\r\n",
            "image_only": "![海](art.png \"Fog\") and mist.\r\n",
            "recovery_mouse": "![Sea mist](art.png) here.\r\n",
            "recovery_stale": "海[^1] and mist.\r\n\r\n[^1]: Café.\r\n",
            "recovery_word": "海[^1] and mist.\r\n\r\n[^1]: Café.\r\n",
            "recovery_note": "海[^1] and mist.\r\n\r\n[^1]: Café.\r\n",
            "recovery_image": "![Sea mist](art.png) here.\r\n",
            "recovery_focus": "海[^1] and mist.\r\n\r\n[^1]: Café.\r\n",
            "image_format": "![海](art.png \"Fog\") and mist.\r\n",
            "neighboring_image": "[**blue _sea_**](a.md \"Fog\") then ![霧](img.png)\r\n",
            "focus_soft_link": '+ [**mist**](a.md "Fog") now\r\n\r\nTail café.\r\n',
            "hard_link": 'Sea **[青風\\\r\nmist](a.md "霧")** now\r\n',
            "hard_break": "In **blue\\\r\nmist** now\r\n\r\nTail café.\r\n",
            "hard_focus": "In **blue  \r\nmist** now\r\n\r\nTail café.\r\n",
            "table_pipe": '| Sea | Route |\r\n| --- | --- |\r\n| 海 | [Pier\\|West](map.md "潮") |\r\n\r\nTail\r\n',
            "table_pipe_focus": '| Sea | Route |\r\n| --- | --- |\r\n| 海 | [Pier\\|West](map.md "潮") |\r\n\r\nTail\r\n',
            "table_style": '| Sea | Route |\r\n| --- | --- |\r\n| [海\\|Pier](map.md "潮") | Calm |\r\n\r\nTail\r\n',
            "table_style_focus": '| Sea | Route |\r\n| --- | --- |\r\n| [海\\|Pier](map.md "潮") | Calm |\r\n\r\nTail\r\n',
            "ordered_link": '12. **Café [pier](maps/pier.md "潮")**\r\n13. Next\r\n',
            "ordered_link_focus": '12. **Café [pier](maps/pier.md "潮")**\r\n13. Next\r\n',
            "ordered_break": "1. **Café**\r\n2. 海\\\r\n   **霧雨**\r\n3. Last\r\n",
            "ordered_break_focus": "1. **Café**\r\n2. 海\\\r\n   **霧雨**\r\n3. Last\r\n",
            "soft_list": "+ [**mist**](a.md \"Fog\") now\r\n\r\nTail café.\r\n",
            "soft_quote": "> ***mist*** now\r\n\r\nTail café.\r\n",
            "soft_plain": "- mist now\r\n\r\nTail café.\r\n",
            "paste_link_paragraph": "In [***mist***](a.md \"Fog\") now\r\n\r\nTail café.\r\n",
            "link": "🌊 Before one\r\n\r\nTail café.\r\n",
            "list_link_enter": "+ **First** [link](notes.md)\r\n\r\nTail café.\r\n",
            "checklist": '+ [X] **Sea** [café](map.md "潮")\r\n\r\nTail.\r\n',
            "checklist_focus": '+ [X] **Sea** [café](map.md "潮")\r\n\r\nTail.\r\n',
            "numbered_checklist": '09) [X] **Sea** [café](map.md "潮")\r\n\r\nTail.\r\n',
            "numbered_checklist_focus": '09) [X] **Sea** [café](map.md "潮")\r\n\r\nTail.\r\n',
            "nested_child": '- Parent\r\n  + [X] **Sea** [café](map.md "潮")\r\n  + Note\r\n\r\nTail.\r\n',
            "nested_excerpt": '- Parent\r\n  + [X] **Sea** [café](map.md "潮")\r\n  + Note\r\n\r\nTail.\r\n',
            "nested_parent": '- [X] Parent\r\n  * [ ] Child\r\n  * Note\r\n- Next\r\n',
            "nested_guard": '- [X] Parent\r\n  * [ ] Child\r\n  * Note\r\n- Next\r\n',
            "nested_lift": '8. Parent\r\n   * [X] First\r\n\r\nTail.\r\n',
            "checklist_excerpt": '+ [X] **Sea** [café](map.md "潮")\r\n\r\nTail.\r\n',
            "checklist_words": '+ [X] **Sea** [café](map.md "潮")\r\n\r\nTail.\r\n',
            "checklist_blank": '+ [X] **Sea** [café](map.md "潮")\r\n\r\nTail.\r\n',
            "list_blank_enter": "* First\r\n\r\nTail.\r\n",
            "list_year": "2026 — The café reopened.\n\nTail.\n",
            "list_quantity": "3.5 miles before dawn.\n\nTail.\n",
            "list_period": "9. Before dawn\n\nTail.\n",
            "list_number": "9) [Sea](notes.md)\r\n\r\nTail.\r\n",
            "list_nested": "- Parent\r\n  + First\r\n\r\nTail.\r\n",
            "list_lift": "9. Parent\r\n   - First\r\n\r\nTail.\r\n",
            "quote_link_enter": "> **First** [café](notes.md)\r\n\r\nTail.\r\n",
            "quote_blank_enter": "> First\r\n\r\nTail.\r\n",
            "list_nested_start": "- Parent\r\n  + sail\r\n\r\nTail.\r\n",
            "list_start": "+ [café](notes.md)\r\n\r\nTail.\r\n",
            "list_ordered_start": "9) **sail**\r\n\r\nTail.\r\n",
            "quote_start": "> sail\r\n\r\nTail.\r\n",
            "list_split": "+ [café](notes.md) sail\r\n\r\nTail.\r\n",
            "list_bold_split": "9) **Blue sail**\r\n\r\nTail.\r\n",
            "quote_split": "> Sea breeze\r\n\r\nTail.\r\n",
            "emphasis_insert": "Sea***mist*** now\r\n\r\nTail café.\r\n",
            "emphasis_space_before": "Sea _mist_ now\r\n\r\nTail café.\r\n",
            "emphasis_space_after": "__Sea__ mist now\r\n\r\nTail café.\r\n",
            "emphasis_crlf_after": "__Sea__\r\nmist now\r\n\r\nTail café.\r\n",
        }[scenario]
        if scenario == "long_formatted":
            paragraphs = []
            for i in range(200):
                paragraphs.append(f"Paragraph {i} **blue 海** [mist](notes-{i}.md \"霧\") and _café_.")
            original = "\r\n\r\n".join(paragraphs)
            assert len(original.encode()) > 8192
        path.write_bytes(original.encode())
        editor["palette"](ui, "article")
        editor["palette"](ui, "compose")
        if scenario in ("make_tasks_focus", "delete_heading_focus", "delete_word_focus", "paste_lf_focus", "mixed_clipboard_focus", "table_style_focus", "table_pipe_focus", "checklist_focus", "numbered_checklist_focus", "hard_focus", "ordered_break_focus", "ordered_link_focus"):
            editor["palette"](ui, "focus")

        def key(k, mod=None, pause=.22):
            ui.key(k, mod)
            time.sleep(pause)

        def ctrl_alt_enter(chord="Return"):
            control = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(b"Control_L"))
            XT.XTestFakeKeyEvent(ui.d, control, 1, 0)
            X.XFlush(ui.d)
            time.sleep(.1)
            key(chord, "Alt_L", pause=.4)
            XT.XTestFakeKeyEvent(ui.d, control, 0, 0)
            X.XFlush(ui.d)
            time.sleep(.7)

        def shot(name):
            time.sleep(.5)
            sp.run(["import", "-display", display, "-window", hex(ui.win),
                    out / (name + ".png")], check=True)

        def paste_clipboard(value):
            alternatives = {}
            if scenario.startswith("mixed_clipboard"):
                alternatives = {
                    "text/html": '<p><a href="hidden.html">&#28023;</a></p><p><i>&#38695;</i></p>',
                    "text/rtf": r"{\rtf1\ansi\uc1\b\u28023?\b0\par\par\i\u-26841?}",
                }
            clipboard = sp.Popen(
                ["/usr/bin/python3", "-c",
                 "import tkinter as t,sys; r=t.Tk(); r.withdraw(); "
                 "r.clipboard_clear(); r.clipboard_append(sys.argv[1]); "
                 "import json; "
                 "[r.clipboard_append(v,type=k) for k,v in json.loads(sys.argv[2]).items()]; "
                 "r.update(); print('ready',flush=True); r.mainloop()", value, json.dumps(alternatives)],
                env=dict(os.environ, DISPLAY=display), stdout=sp.PIPE, text=True,
            )
            try:
                if clipboard.stdout.readline().strip() != "ready":
                    raise RuntimeError("Private clipboard owner failed to start")
                observed = sp.check_output(
                    ["/usr/bin/python3", "-c", "import tkinter as t,sys; r=t.Tk(); r.withdraw(); "
                     "sys.stdout.buffer.write(r.clipboard_get().encode()); r.destroy()"],
                    env=dict(os.environ, DISPLAY=display), timeout=5,
                ).decode()
                if observed != value:
                    raise RuntimeError("Private clipboard did not retain the requested text")
                for mime, payload in alternatives.items():
                    offered = sp.check_output(
                        ["/usr/bin/python3", "-c", "import tkinter as t,sys; r=t.Tk(); r.withdraw(); "
                         "sys.stdout.buffer.write(r.clipboard_get(type=sys.argv[1]).encode()); r.destroy()", mime],
                        env=dict(os.environ, DISPLAY=display), timeout=5,
                    ).decode()
                    check(scenario + "_" + mime.split("/")[-1], offered, payload)
                ctrl = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(b"Control_L"))
                XT.XTestFakeKeyEvent(ui.d, ctrl, 1, 0)
                X.XFlush(ui.d)
                time.sleep(.2)
                ui.key("v")
                time.sleep(.2)
                XT.XTestFakeKeyEvent(ui.d, ctrl, 0, 0)
                X.XFlush(ui.d)
                time.sleep(.8)
            finally:
                clipboard.terminate()
                clipboard.wait(timeout=5)

        def saved():
            key("s", "Control_L", .7)
            return path.read_bytes().decode()

        ui.click(410, 209)
        key("Home", "Control_L")
        if scenario == "task_cell":
            for _ in range(2):
                key("Right")
            for _ in "Sea":
                key("Right", "Shift_L")
            check("task_cell_selection", copy(ui, display), "Sea")
            ctrl_alt_enter("u")
            check("task_cell_preserved", saved(), original)
            shot(scenario)
        elif scenario in ("task_passage", "task_partial_start", "task_partial_end"):
            key("Down")
            key("Down")
            key("Home")
            if scenario == "task_partial_start":
                for _ in "Sea ":
                    key("Right", pause=.08)
            if scenario == "task_partial_end":
                for _ in "Sea":
                    key("Right", "Shift_L", .08)
            else:
                key("End", "Shift_L")
            excerpt = {"task_partial_start": "café", "task_partial_end": "Sea"}.get(scenario, "Sea café")
            check(scenario + "_selection", copy(ui, display), excerpt)
            key("F10", pause=.8)
            key("a", "Control_L")
            check(scenario + "_excerpt", copy(ui, display), excerpt)
            ctrl_alt_enter("u")
            if scenario == "task_passage":
                created = original.replace("**Sea**", "- [ ] **Sea**")
                check("passage_create", saved(), created)
                shot(scenario)
                key("z", "Control_L", .7)
                check("passage_creation_undo", saved(), original)
                key("y", "Control_L", .7)
                check("passage_creation_redo", saved(), created)
                ctrl_alt_enter("u")
                check("passage_remove", saved(), original.replace("**Sea**", "- **Sea**"))
                key("z", "Control_L", .7)
                check("passage_removal_undo", saved(), created)
                # Remove box in the compact selected-passage toolbar.
                ui.click(548, 141)
                time.sleep(.7)
                check("passage_button_remove", saved(), original.replace("**Sea**", "- **Sea**"))
                key("z", "Control_L", .7)
                check("passage_button_undo", saved(), created)
            else:
                check(scenario + "_protected", saved(), original)
                key("a", "Control_L")
                check(scenario + "_intact", copy(ui, display), excerpt)
                shot(scenario)
        elif scenario == "task_button":
            # The compact 1320 x 880 toolbar has a checkbox after Quote.
            shot("task-button-before")
            ui.click(977, 152)
            time.sleep(.7)
            created = "- [ ] " + original
            check("task_button_create", saved(), created)
            shot("task-button-applied")
            ui.click(909, 152)
            time.sleep(.7)
            check("task_button_remove", saved(), "- " + original)
            key("z", "Control_L", .7)
            check("task_button_undo_remove", saved(), created)
            key("z", "Control_L", .7)
            check("task_button_undo_create", saved(), original)
        elif scenario == "task_guard":
            key("a", "Control_L")
            ctrl_alt_enter("u")
            check("task_refused_quotation", saved(), original)
            shot("task-guard")
        elif scenario == "task_blank":
            ctrl_alt_enter("u")
            check("task_blank_start", saved(), "- [ ] " + original)
            key("z", pause=.7)
            check("task_blank_text", saved(), "- [ ] z" + original)
            key("z", "Control_L", .7)
            check("task_blank_undo_text", saved(), "- [ ] " + original)
            key("z", "Control_L", .7)
            check("task_blank_undo", saved(), original)
        elif scenario.startswith("make_tasks"):
            key("a", "Control_L")
            shot(scenario + "-before")
            ctrl_alt_enter("u")
            if scenario == "make_tasks_numbered":
                created = original.replace("+ ", "+ [ ] ").replace("10) ", "10) [ ] ")
            else:
                created = "- [ ] " + original.replace("\r\n", "\r\n- [ ] ")
            check(scenario + "_created", saved(), created)
            shot(scenario + "-created")
            key("z", "Control_L", .7)
            check(scenario + "_undo", saved(), original)
            key("y", "Control_L", .7)
            check(scenario + "_redo", saved(), created)
            ctrl_alt_enter("u")
            cleared = created.replace("[X] ", "").replace("[ ] ", "")
            check(scenario + "_cleared", saved(), cleared)
            key("z", "Control_L", .7)
            check(scenario + "_undo_clear", saved(), created)
        elif scenario == "prefix":
            key("3", "Shift_L")
            key("space", pause=.8)
            shot("prefix-entered")
            check("prefix_source", saved(), "# " + original)
            # Separate history groups so Undo removes X, and Redo restores it.
            time.sleep(1.7)
            key("x", "Shift_L", .8)
            shot("prefix-typed")
            expected = "# X" + original
            check("typed_source", saved(), expected)
            time.sleep(1.7)
            key("z", "Control_L", .7)
            check("typed_undo", saved(), "# " + original)
            key("y", "Control_L", .7)
            check("typed_redo", saved(), expected)
        elif scenario in ("nested_child", "nested_excerpt"):
            key("Down")
            key("Home")
            if scenario == "nested_excerpt":
                key("End", "Shift_L")
                check("selected_child", copy(ui, display), "  ☑ Sea café")
                key("F10", pause=.8)
                key("a", "Control_L", .3)
                check("focused_child", copy(ui, display), "  ☑ Sea café")
            key("End")
            ctrl_alt_enter()
            reopened = original.replace("[X]", "[ ]")
            check(scenario + "_toggle", saved(), reopened)
            key("Return", pause=.7)
            empty = reopened.replace("  + Note", "  + [ ] \r\n  + Note")
            check(scenario + "_sibling", saved(), empty)
            if scenario == "nested_child":
                # Outdenting here would reparent the following Note.
                key("Return", pause=.7)
                check("no_reparent", saved(), empty)
            key("z", pause=.7)
            typed = empty.replace("[ ] \r\n", "[ ] z\r\n")
            check(scenario + "_typed", saved(), typed)
            shot(scenario)
            key("z", "Control_L", .7)
            check(scenario + "_undo", saved(), empty)
            key("z", "Control_L", .7)
            check(scenario + "_undo_return", saved(), reopened)
            key("z", "Control_L", .7)
            check(scenario + "_undo_toggle", saved(), original)
            key("y", "Control_L", .7)
            check(scenario + "_redo_toggle", saved(), reopened)
        elif scenario in ("nested_parent", "nested_guard"):
            if scenario == "nested_guard":
                key("End", "Shift_L")
                check("parent_selection", copy(ui, display), "☑ Parent")
                key("F10", pause=.8)
                key("a", "Control_L", .3)
                check("parent_excerpt", copy(ui, display), "☑ Parent")
            key("End")
            key("Return", pause=.7)
            if scenario == "nested_guard":
                check("protected_children", saved(), original)
            else:
                added = original.replace("- Next", "- [ ] \r\n- Next")
                check("after_children", saved(), added)
                key("z", pause=.7)
                check("after_children_caret", saved(), added.replace("[ ] \r\n", "[ ] z\r\n"))
            shot(scenario)
        elif scenario == "nested_lift":
            key("Down")
            key("End")
            key("Return", pause=.7)
            check("lift_child", saved(), original.replace("First", "First\r\n   * [ ] "))
            key("Return", pause=.7)
            check("lift_parent", saved(), original.replace("First", "First\r\n9. "))
            key("z", pause=.7)
            check("lift_typed", saved(), original.replace("First", "First\r\n9. z"))
            shot(scenario)
        elif scenario == "checklist_words":
            key("Right")
            key("Right")
            for _ in "Sea":
                key("Right", "Shift_L")
            check("words_selection", copy(ui, display), "Sea")
            key("F10", pause=.8)
            key("a", "Control_L", .3)
            check("words_only", copy(ui, display), "Sea")
            key("End")
            ctrl_alt_enter()
            check("words_protected", saved(), original)
            shot("words-only")
        elif scenario == "checklist_excerpt":
            key("End", "Shift_L")
            check("excerpt_selection", copy(ui, display), "☑ Sea café")
            key("F10", pause=.8)
            key("a", "Control_L", .3)
            check("excerpt_only", copy(ui, display), "☑ Sea café")
            key("End")
            ctrl_alt_enter()
            reopened = original.replace("[X]", "[ ]")
            check("excerpt_toggle", saved(), reopened)
            shot("excerpt-reopened")
            key("Return", pause=.7)
            key("z", pause=.7)
            check("excerpt_add", saved(), reopened.replace("\r\n", "\r\n+ [ ] z\r\n", 1))
            key("a", "Control_L", .3)
            check("excerpt_copy", copy(ui, display), "☐ Sea café\n☐ z")
        elif scenario == "checklist_blank":
            key("End")
            key("Return", pause=.7)
            key("Return", pause=.7)
            key("z", pause=.7)
            check("checklist_exit", saved(), original.replace("\r\n", "\r\n\r\nz\r\n", 1))
            shot("checklist-exit")
        elif scenario in ("checklist", "checklist_focus", "numbered_checklist", "numbered_checklist_focus"):
            marker = "10)" if scenario.startswith("numbered_") else "+"
            key("End")
            key("Return", pause=.7)
            key("z", pause=.7)
            expected = original.replace("\r\n", f"\r\n{marker} [ ] z\r\n", 1)
            check(scenario + "_new_item", saved(), expected)
            blank = expected.replace("[ ] z", "[ ] ")
            key("z", "Control_L", .7)
            check(scenario + "_undo", saved(), blank)
            key("z", "Control_L", .7)
            check(scenario + "_undo_return", saved(), original)
            key("y", "Control_L", .7)
            check(scenario + "_redo_return", saved(), blank)
            key("y", "Control_L", .7)
            check(scenario + "_redo", saved(), expected)
            shot(scenario + "-new-item")
            key("End")
            key("Home")
            ctrl_alt_enter()
            toggled = expected.replace("[ ]", "[x]", 1)
            check(scenario + "_toggle", saved(), toggled)
            time.sleep(1.7)
            key("z", "Control_L", .7)
            check(scenario + "_toggle_undo", saved(), expected)
            key("y", "Control_L", .7)
            check(scenario + "_toggle_redo", saved(), toggled)
            shot(scenario + "-toggle")
            if scenario in ("checklist", "numbered_checklist"):
                # Fixed 1320 × 880 desktop, contextual button beside Picture.
                ui.click(837, 152)
                time.sleep(.7)
                check(scenario + "_toolbar_reopen", saved(), expected)
                ui.click(837, 152)
                time.sleep(.7)
                check(scenario + "_toolbar_done", saved(), toggled)
        elif scenario.startswith(("list_", "quote_")):
            if scenario in ("list_nested", "list_lift", "list_nested_start"):
                key("Down")
            key("End")
            if scenario.endswith(("_split", "_start")):
                for _ in range(4):
                    key("Left", pause=.08)
            key("Return", pause=.7)
            intermediate = {
                "list_blank_enter": "* First\r\n* \r\n\r\nTail.\r\n",
                "list_lift": "9. Parent\r\n   - First\r\n   - \r\n\r\nTail.\r\n",
                "quote_blank_enter": "> First\r\n> \r\n\r\nTail.\r\n",
            }
            if scenario in intermediate:
                key("Return", pause=.7)
            if scenario in ("list_year", "list_quantity"):
                # Ordinary prose uses the editor's timed history groups. Verify
                # Enter separately and let that group settle before typing.
                check(scenario + "_enter", saved(), original.replace("\n", "\n\n", 1))
                time.sleep(1.7)
            key("x", pause=.7)
            expected = {
                "list_nested_start": "- Parent\r\n\r\n  + \r\n  + xsail\r\n\r\nTail.\r\n",
                "list_start": "+ \r\n+ [xcafé](notes.md)\r\n\r\nTail.\r\n",
                "list_ordered_start": "9) \r\n10) **xsail**\r\n\r\nTail.\r\n",
                "quote_start": "> \r\n> xsail\r\n\r\nTail.\r\n",
                "list_split": "+ [café](notes.md) \r\n+ xsail\r\n\r\nTail.\r\n",
                "list_bold_split": "9) **Blue** \r\n10) **xsail**\r\n\r\nTail.\r\n",
                "quote_split": "> Sea br\r\n> xeeze\r\n\r\nTail.\r\n",
                "list_link_enter": "+ **First** [link](notes.md)\r\n+ x\r\n\r\nTail café.\r\n",
                "list_blank_enter": "* First\r\n\r\nx\r\n\r\nTail.\r\n",
                "list_year": "2026 — The café reopened.\nx\n\nTail.\n",
                "list_quantity": "3.5 miles before dawn.\nx\n\nTail.\n",
                "list_period": "9. Before dawn\n10. x\n\nTail.\n",
                "list_number": "9) [Sea](notes.md)\r\n10) x\r\n\r\nTail.\r\n",
                "list_nested": "- Parent\r\n  + First\r\n  + x\r\n\r\nTail.\r\n",
                "list_lift": "9. Parent\r\n   - First\r\n10. x\r\n\r\nTail.\r\n",
                "quote_link_enter": "> **First** [café](notes.md)\r\n> x\r\n\r\nTail.\r\n",
                "quote_blank_enter": "> First\r\n\r\nx\r\n\r\nTail.\r\n",
            }[scenario]
            shot(scenario + "-typed")
            check(scenario + "_typed", saved(), expected)
            time.sleep(1.7)
            key("z", "Control_L", .7)
            before_typing = expected.replace("x", "")
            check(scenario + "_undo", saved(), before_typing)
            key("z", "Control_L", .7)
            before_return = intermediate.get(scenario, original)
            check(scenario + "_undo_return", saved(), before_return)
            key("y", "Control_L", .7)
            check(scenario + "_redo_return", saved(), before_typing)
            key("y", "Control_L", .7)
            check(scenario + "_redo", saved(), expected)
        elif scenario == "emphasis_insert":
            for _ in range(3):
                key("Right", pause=.08)
            key("space", pause=.6)
            spaced = original.replace("Sea", "Sea ")
            check("insert_space", saved(), spaced)
            time.sleep(1.7)
            key("x", pause=.6)
            typed = spaced.replace("mist", "xmist")
            check("insert_letter", saved(), typed)
            shot("emphasis_insert-typed")
            key("z", "Control_L", .7)
            check("undo_letter", saved(), spaced)
            key("z", "Control_L", .7)
            check("undo_space", saved(), original)
            key("y", "Control_L", .7)
            check("redo_space", saved(), spaced)
            key("y", "Control_L", .7)
            check("redo_letter", saved(), typed)
            key("a", "Control_L", .3)
            check("insert_visible_copy", copy(ui, display), "Sea xmist now\n\nTail café.\n")
        elif scenario == "hard_link":
            for _ in "Sea 青風\nmi":
                key("Right", pause=.08)
            for _ in "風\nmi":
                key("Left", "Shift_L", pause=.08)
            check("hard_link_selection", copy(ui, display), "風\nmi")
            key("b", "Control_L", .7)
            changed = 'Sea [**青**風\\\r\nmi**st**](a.md "霧") now\r\n'
            check("hard_link_partial_bold", saved(), changed)
            check("hard_link_retained", copy(ui, display), "風\nmi")
            shot("hard-link-edited")
            key("z", "Control_L", .7)
            check("hard_link_undo", saved(), original)
            key("y", "Control_L", .7)
            check("hard_link_redo", saved(), changed)
        elif scenario in ("table_style", "table_style_focus"):
            phrase = "海|Pier │ Calm"

            def select_cells(reverse=False):
                key("Home", "Control_L")
                key("Down")
                key("Down")
                key("Home")
                for _ in range(2 + (len(phrase) if reverse else 0)):
                    key("Right", pause=.08)
                for _ in phrase:
                    key("Left" if reverse else "Right", "Shift_L", pause=.08)

            def styled(token):
                return original.replace("海\\|Pier", token + "海\\|Pier" + token).replace(
                    "Calm", token + "Calm" + token)

            def apply_style(letter):
                if args.table_toolbar:
                    bold, italic = (239, 265) if scenario.endswith("_focus") else (473, 495)
                    ui.click(bold if letter == "b" else italic, 152)
                    time.sleep(.6)
                else:
                    key(letter, "Control_L", .6)

            select_cells()
            check(scenario + "_selection", copy(ui, display), phrase)
            apply_style("b")
            check(scenario + "_bold", saved(), styled("**"))
            check(scenario + "_bold_selection", copy(ui, display), phrase)
            shot(scenario + "-bold")
            key("z", "Control_L", .6)
            check(scenario + "_undo", saved(), original)
            key("y", "Control_L", .6)
            check(scenario + "_redo", saved(), styled("**"))
            apply_style("b")
            check(scenario + "_clear", saved(), original)
            select_cells(reverse=True)
            check(scenario + "_reverse", copy(ui, display), phrase)
            apply_style("i")
            check(scenario + "_italic", saved(), styled("*"))
            check(scenario + "_italic_selection", copy(ui, display), phrase)
            shot(scenario + "-italic")
            apply_style("i")
            check(scenario + "_restore", saved(), original)
        elif scenario in ("table_pipe", "table_pipe_focus"):
            visible = "│ Sea │ Route │\n┼ ─── ┼ ─── ┼\n│ 海 │ Pier|West │\n\nTail\n"
            key("a", "Control_L")
            check(scenario + "_visible", copy(ui, display), visible)

            def after_s():
                key("Home", "Control_L")
                for _ in "│ S":
                    key("Right", pause=.1)

            after_s()
            key("backslash", "Shift_L", .5)
            typed = original.replace("Sea", "S\\|ea")
            check(scenario + "_typed", saved(), typed)
            key("z", "Control_L", .5)
            check(scenario + "_undo", saved(), original)
            key("y", "Control_L", .5)
            check(scenario + "_redo", saved(), typed)
            key("BackSpace", pause=.5)
            check(scenario + "_deleted", saved(), original)
            after_s()
            paste_clipboard("A|B")
            check(scenario + "_paste", saved(), original.replace("Sea", "SA\\|Bea"))
            for _ in "A|B":
                key("Left", "Shift_L", pause=.1)
            check(scenario + "_selection", copy(ui, display), "A|B")
            shot(scenario + "-paste")
        elif scenario in ("ordered_link", "ordered_link_focus"):
            for _ in "12. ":
                key("Right", pause=.08)
            for _ in "Café pier":
                key("Right", "Shift_L", pause=.08)
            check(scenario + "_selection", copy(ui, display), "Café pier")
            key("i", "Control_L", .7)
            changed = original.replace("**", "***")
            check(scenario + "_italic", saved(), changed)
            check(scenario + "_retained", copy(ui, display), "Café pier")
            shot(scenario + "-italic")
            key("i", "Control_L", .7)
            check(scenario + "_plain", saved(), original)
            key("z", "Control_L", .7)
            check(scenario + "_undo", saved(), changed)
            key("y", "Control_L", .7)
            check(scenario + "_redo", saved(), original)
        elif scenario in ("ordered_break", "ordered_break_focus"):
            key("Home", "Control_L", .4)
            key("a", "Control_L", .2)
            key("c", "Control_L", .4)
            check(scenario + "_initial_visible_copy", copy(ui, display), "1. Café\n2. 海\n   霧雨\n3. Last\n")
            key("Home", "Control_L", .2)
            for _ in range(len("1. Café\n2. 海\n   霧")):
                key("Right", pause=.08)
            key("x", "Shift_L", .7)
            shot(scenario + "-edited")
            expected = original.replace("霧雨", "霧X雨")
            check(scenario + "_source", saved(), expected)
            key("a", "Control_L", .2)
            key("c", "Control_L", .4)
            check(scenario + "_visible_copy", copy(ui, display), "1. Café\n2. 海\n   霧X雨\n3. Last\n")
            key("z", "Control_L", .7)
            check(scenario + "_undo", saved(), original)
            key("y", "Control_L", .7)
            check(scenario + "_redo", saved(), expected)
        elif scenario in ("hard_break", "hard_focus"):
            # The visible hard break is a newline, but the authored marker is
            # either a single backslash or two spaces before CRLF.
            key("Home", "Control_L", .4)
            key("a", "Control_L", .2)
            key("c", "Control_L", .4)
            check(scenario + "_initial_visible_copy", copy(ui, display), "In blue\nmist now\n\nTail café.\n")
            key("Home", "Control_L", .2)
            for _ in range(8):
                key("Right", pause=.08)
            shot(scenario + "-before-edit")
            key("x", pause=.7)
            expected = original.replace("mist", "xmist")
            check(scenario + "_source", saved(), expected)
            key("a", "Control_L", .2)
            key("c", "Control_L", .4)
            check(scenario + "_visible_copy", copy(ui, display), "In blue\nxmist now\n\nTail café.\n")
            key("z", "Control_L", .7)
            check(scenario + "_undo", saved(), original)
            key("y", "Control_L", .7)
            check(scenario + "_redo", saved(), expected)
        elif scenario in ("emphasis_space_before", "emphasis_space_after", "emphasis_crlf_after"):
            key("Home", "Control_L")
            for _ in range(3):
                key("Right", pause=.08)
            key("Delete", pause=.8)
            expected = {
                "emphasis_space_before": "Sea*mist* now\r\n\r\nTail café.\r\n",
                "emphasis_space_after": "**Sea**mist now\r\n\r\nTail café.\r\n",
                "emphasis_crlf_after": "**Sea**mist now\r\n\r\nTail café.\r\n",
            }[scenario]
            check(scenario + "_source", saved(), expected)
            time.sleep(1.7)
            key("z", "Control_L", .7)
            check(scenario + "_undo", saved(), original)
            key("y", "Control_L", .7)
            check(scenario + "_redo", saved(), expected)
            key("a", "Control_L", .2)
            key("c", "Control_L", .5)
            shot(scenario + "-redo")
            check(scenario + "_visible_copy", copy(ui, display), "Seamist now\n\nTail café.\n")
        elif scenario in ("quote", "list"):
            key("End")
            key("Delete", pause=.6)
            shot(scenario + "-protected")
            check(scenario + "_protected", saved(), original)
            # Select the newline, marker and space deliberately to join lines.
            key("Home", "Control_L")
            key("End")
            for _ in range(3):
                key("Right", "Shift_L")
            marker = "│" if scenario == "quote" else "•"
            check(scenario + "_selection", copy(ui, display), "\n" + marker + " ")
            key("space", pause=.6)
            expected = original[:2] + "First Second\r\n"
            check(scenario + "_explicit_join", saved(), expected)
            key("z", "Control_L", .7)
            check(scenario + "_undo", saved(), original)
            key("y", "Control_L", .7)
            check(scenario + "_redo", saved(), expected)
        elif scenario in ("join", "newline", "nested_join", "nested_newline", "mixed_left", "mixed_right"):
            prefix = "🌊 Start\n\none"
            for _ in prefix:
                key("Right", pause=.08)
            if scenario in ("join", "nested_join", "mixed_left", "mixed_right"):
                key("Right", "Shift_L")
                shot(scenario + "-separator-selected")
                check(scenario + "_selected_separator", copy(ui, display), " ")
                key("Delete", pause=.8)
            else:
                key("Right")
                key("BackSpace", pause=.8)
            shot(scenario + "-deleted")
            if scenario in ("join", "newline"):
                gap = " " if scenario == "join" else "\r\n"
                expected = original.replace("**one**" + gap + "**two**", "**onetwo**")
            elif scenario == "nested_join":
                expected = original.replace(
                    "[***one*** ___two___](a.md \"Fog\")",
                    "[***onetwo***](a.md \"Fog\")",
                )
            elif scenario == "mixed_left":
                expected = "🌊 Start\r\n\r\n***one*two**\r\n\r\nTail café.\r\n"
            elif scenario == "mixed_right":
                expected = "🌊 Start\r\n\r\n[*one**two***](a.md \"Fog\")\r\n\r\nTail café.\r\n"
            else:
                expected = original.replace(
                    "__*one*__\r\n_**two**_",
                    "__*onetwo*__",
                )
            check(scenario + "_source", saved(), expected)
            time.sleep(1.7)
            key("z", "Control_L", .7)
            check(scenario + "_undo", saved(), original)
            key("y", "Control_L", .7)
            check(scenario + "_redo", saved(), expected)
        elif scenario == "paste_start":
            for _ in range(3):
                key("Right", pause=.08)
            paste_clipboard(" 海 ")
            pasted = "In  **海 mist** now\r\n\r\nTail café.\r\n"
            shot("paste_start-pasted")
            check("paste_start_source", saved(), pasted)
            time.sleep(1.7)
            key("x", "Shift_L", .7)
            typed = "In  **海 Xmist** now\r\n\r\nTail café.\r\n"
            check("paste_start_typed", saved(), typed)
            time.sleep(1.7)
            key("z", "Control_L", .7)
            check("paste_start_undo_typed", saved(), pasted)
            key("z", "Control_L", .7)
            check("paste_start_undo", saved(), original)
            key("y", "Control_L", .7)
            check("paste_start_redo", saved(), pasted)
            key("a", "Control_L", .2)
            check("paste_start_visible_copy", copy(ui, display), "In  海 mist now\n\nTail café.\n")
        elif scenario == "paste_replace":
            for _ in "In ":
                key("Right", pause=.08)
            for _ in "mist":
                key("Right", "Shift_L", pause=.08)
            paste_clipboard(" Café 海 ")
            pasted = "In [ ***Café 海*** ](a.md \"Fog\") now\r\n\r\nTail café.\r\n"
            shot("paste_replace-pasted")
            check("paste_replace_source", saved(), pasted)
            key("a", "Control_L", .2)
            check("paste_replace_visible_copy", copy(ui, display), "In  Café 海  now\n\nTail café.\n")
            key("z", "Control_L", .7)
            check("paste_replace_undo", saved(), original)
            key("y", "Control_L", .7)
            check("paste_replace_redo", saved(), pasted)
        elif scenario in ("delete_heading", "delete_heading_focus"):
            key("Right", "Shift_L")
            check(scenario + "_selected", copy(ui, display), "海")
            key("Delete", pause=.7)
            first = original.replace("**海 mist**", " **mist**")
            check(scenario + "_first", saved(), first)
            shot(scenario + "-first")
            key("a", "Control_L")
            check(scenario + "_visible", copy(ui, display), " mist now\n\nTail café.\n")
            key("z", "Control_L", .7)
            check(scenario + "_undo", saved(), original)
            key("y", "Control_L", .7)
            check(scenario + "_redo", saved(), first)
        elif scenario in ("delete_word", "delete_word_focus"):
            for _ in "A ":
                key("Right", pause=.1)
            key("Right", "Shift_L")
            check(scenario + "_selected", copy(ui, display), "海")
            key("Delete", pause=.7)
            first = original.replace("***海 mist***", " ***mist***")
            check(scenario + "_first", saved(), first)
            shot(scenario + "-first")
            key("x", "Shift_L", .7)
            check(scenario + "_typed", saved(), first.replace("[ ", "[X "))
            key("z", "Control_L", .7)
            check(scenario + "_undo_typing", saved(), first)
            key("z", "Control_L", .7)
            check(scenario + "_undo_first", saved(), original)
            key("y", "Control_L", .7)
            check(scenario + "_redo_first", saved(), first)
            key("z", "Control_L", .7)
            key("Home", "Control_L")
            for _ in "A 海 mist":
                key("Right", pause=.1)
            for _ in "mist":
                key("Left", "Shift_L", .1)
            check(scenario + "_reverse", copy(ui, display), "mist")
            key("x", "Control_L", .7)
            last = original.replace("***海 mist***", "***海*** ")
            check(scenario + "_last", saved(), last)
            shot(scenario + "-last")
            key("a", "Control_L")
            check(scenario + "_visible", copy(ui, display), "A 海  now.\n\nTail café.\n")
            key("z", "Control_L", .7)
            check(scenario + "_undo_last", saved(), original)
            key("y", "Control_L", .7)
            check(scenario + "_redo_last", saved(), last)
        elif scenario == "paste_search":
            key("k", "Control_L", .5)
            paste_clipboard("sea\nfog")
            key("a", "Control_L")
            check("paste_search_line", copy(ui, display), "sea fog")
            check("paste_search_before_escape", path.read_bytes().decode(), original)
            shot("paste-search")
            key("Escape", pause=.5)
            check("paste_search_draft", saved(), original)
        elif scenario in ("paste_lf", "paste_lf_focus"):
            key("Right")
            key("Right", "Shift_L")
            check(scenario + "_selection", copy(ui, display), " ")
            paste_clipboard("\n")
            pasted = original.replace("海 霧", "海\r\n霧")
            check(scenario + "_source", saved(), pasted)
            shot(scenario + "-pasted")
            key("x", "Shift_L", .7)
            check(scenario + "_caret", saved(), pasted.replace("霧", "X霧"))
            key("z", "Control_L", .7)
            check(scenario + "_undo_typed", saved(), pasted)
            key("z", "Control_L", .7)
            check(scenario + "_undo", saved(), original)
            key("y", "Control_L", .7)
            check(scenario + "_redo", saved(), pasted)
        elif scenario in ("paste_paragraph", "mixed_clipboard", "mixed_clipboard_focus"):
            for _ in range(3):
                key("Right", pause=.08)
            paste_clipboard("海\n\n霧")
            pasted = "In **海**\r\n\r\n**霧mist** now\r\n\r\nTail café.\r\n"
            shot(scenario + "-pasted")
            check(scenario + "_source", saved(), pasted)
            key("x", "Shift_L", .7)
            typed = "In **海**\r\n\r\n**霧Xmist** now\r\n\r\nTail café.\r\n"
            check(scenario + "_typed", saved(), typed)
            key("z", "Control_L", .7)
            check(scenario + "_undo_typed", saved(), pasted)
            key("z", "Control_L", .7)
            check(scenario + "_undo", saved(), original)
            key("y", "Control_L", .7)
            check(scenario + "_redo", saved(), pasted)
            key("a", "Control_L", .2)
            check(scenario + "_visible_copy", copy(ui, display), "In 海\n\n霧mist now\n\nTail café.\n")
        elif scenario in ("nested_paragraph", "sibling_paragraph"):
            for _ in "In blue mi":
                key("Right", pause=.08)
            paste_clipboard("海\n\n霧")
            pasted = original.replace("mist", "mi海_**\r\n\r\n**_霧st")
            shot(scenario + "-pasted")
            check(scenario + "_source", saved(), pasted)
            key("x", "Shift_L", .7)
            check(scenario + "_typed", saved(), pasted.replace("霧st", "霧Xst"))
            key("z", "Control_L", .7)
            check(scenario + "_undo_typed", saved(), pasted)
            key("z", "Control_L", .7)
            check(scenario + "_undo", saved(), original)
            key("y", "Control_L", .7)
            check(scenario + "_redo", saved(), pasted)
            key("a", "Control_L", .2)
            check(scenario + "_visible_copy", copy(ui, display), "In blue mi海\n\n霧st falls now\n\nTail café.\n")
        elif scenario in ("soft_list", "soft_quote", "soft_plain"):
            for _ in range(4):
                key("Right", pause=.08)
            paste_clipboard("海\n霧")
            pasted = original.replace("mist", "mi海\r\n霧st")
            shot(scenario + "-pasted")
            check(scenario + "_source", saved(), pasted)
            key("x", "Shift_L", .7)
            typed = pasted.replace("霧st", "霧Xst")
            check(scenario + "_typed", saved(), typed)
            key("z", "Control_L", .7)
            check(scenario + "_undo_typed", saved(), pasted)
            key("z", "Control_L", .7)
            check(scenario + "_undo", saved(), original)
            key("y", "Control_L", .7)
            check(scenario + "_redo", saved(), pasted)
            key("a", "Control_L", .2)
            projected = {"soft_list": "• mi海\n霧st now\n\nTail café.\n",
                         "soft_quote": "│ mi海\n霧st now\n\nTail café.\n",
                         "soft_plain": "• mi海\n霧st now\n\nTail café.\n"}[scenario]
            check(scenario + "_visible_copy", copy(ui, display), projected)
        elif scenario in ("focus_paste_paragraph", "focus_nested_paragraph", "focus_sibling_paragraph", "focus_soft_link"):
            phrase = "海\n\n霧"
            if scenario == "focus_soft_link":
                prefix, before, after = "soft_focus", "• m", "t now"
                phrase = "海\n霧"
                pasted = original.replace("mist", "m海\r\n霧t")
            elif scenario == "focus_nested_paragraph":
                prefix, before, after = "nested_focus", "In blue m", "t falls now"
                pasted = 'In [blue **m海**](a.md "Fog")\r\n\r\n[**霧t** falls](a.md "Fog") now\r\n\r\nTail café.\r\n'
            elif scenario == "focus_sibling_paragraph":
                prefix, before, after = "sibling_focus", "In m", "t falls now"
                pasted = 'In [**m海**](a.md "Fog")\r\n\r\n[**霧t** _falls_](a.md "Fog") now\r\n\r\nTail café.\r\n'
            else:
                prefix, before, after = "focus", "In m", "t now"
                pasted = 'In [**m海**](a.md "Fog")\r\n\r\n[**霧t**](a.md "Fog") now\r\n\r\nTail café.\r\n'
            for _ in before:
                key("Right", pause=.08)
            for _ in "is":
                key("Right", "Shift_L", pause=.08)
            check(prefix + "_initial_selection", copy(ui, display), "is")
            key("F10", pause=.8)
            key("a", "Control_L", .2)
            check(prefix + "_before", copy(ui, display), "is")
            paste_clipboard(phrase)
            shot(prefix + "-pasted")
            check(prefix + "_source", saved(), pasted)
            key("a", "Control_L", .2)
            check(prefix + "_copy", copy(ui, display), phrase)
            key("z", "Control_L", .7)
            check(prefix + "_undo", saved(), original)
            key("y", "Control_L", .7)
            check(prefix + "_redo", saved(), pasted)
            key("Escape", pause=.5)
            editor["palette"](ui, "compose")
            key("a", "Control_L", .2)
            check(prefix + "_return", copy(ui, display), before + phrase + after + "\n\nTail café.\n")
            shot(prefix + "-return")
        elif scenario in ("footnote_format", "image_format", "image_only"):
            visible = {"footnote_format": "海[1] and", "image_format": "海 and", "image_only": "海"}[scenario]
            for _ in visible:
                key("Right", "Shift_L", pause=.08)
            check(scenario + "_selection", copy(ui, display), visible)
            key("b" if scenario == "footnote_format" else "i", "Control_L", .7)
            changed = ("**海[^1] and** mist.\r\n\r\n[^1]: Café.\r\n"
                       if scenario == "footnote_format" else
                       "*![海](art.png \"Fog\") and* mist.\r\n")
            if scenario == "image_only":
                changed = "*![海](art.png \"Fog\")* and mist.\r\n"
            shot(scenario + "-formatted")
            check(scenario + "_source", saved(), changed)
            check(scenario + "_retained", copy(ui, display), visible)
            key("z", "Control_L", .7)
            check(scenario + "_undo", saved(), original)
            key("y", "Control_L", .7)
            check(scenario + "_redo", saved(), changed)
            if scenario == "footnote_format":
                key("Home", "Control_L")
                for _ in "海[":
                    key("Right", pause=.12)
                key("Return", "Control_L", .7)
                shot("formatted-definition")
                check("formatted_definition", copy(ui, display), "Café.")
                key("Return", "Control_L", .7)
                check("formatted_return", copy(ui, display), "1")
                check("formatted_jump_source", saved(), changed)
        elif scenario == "neighboring_image":
            for _ in range(6):
                key("Right", "Shift_L", pause=.08)
            check("neighboring_image_selection", copy(ui, display), "blue s")
            key("b", "Control_L", .7)
            changed = "[blue _s**ea**_](a.md \"Fog\") then ![霧](img.png)\r\n"
            shot("neighboring-image-formatted")
            check("neighboring_image_source", saved(), changed)
            check("neighboring_image_retained", copy(ui, display), "blue s")
            key("z", "Control_L", .7)
            check("neighboring_image_undo", saved(), original)
            key("y", "Control_L", .7)
            check("neighboring_image_redo", saved(), changed)
        elif scenario in ("recovery_note", "recovery_image", "recovery_focus", "recovery_mouse", "recovery_stale", "recovery_word"):
            def expand_excerpt(extra_alt=False):
                control = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(b"Control_L"))
                shift = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(b"Shift_L"))
                space = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(b"space"))
                modifiers = [control, shift]
                if extra_alt:
                    modifiers.append(X.XKeysymToKeycode(ui.d, X.XStringToKeysym(b"Alt_L")))
                for code in modifiers:
                    XT.XTestFakeKeyEvent(ui.d, code, 1, 0)
                XT.XTestFakeKeyEvent(ui.d, space, 1, 0)
                XT.XTestFakeKeyEvent(ui.d, space, 0, 0)
                for code in reversed(modifiers):
                    XT.XTestFakeKeyEvent(ui.d, code, 0, 0)
                X.XFlush(ui.d)
                time.sleep(.6)
            picture = scenario in ("recovery_image", "recovery_mouse")
            focus = scenario == "recovery_focus"
            partial = "Sea" if picture else "海[1"
            if scenario == "recovery_word":
                key("Right")
                partial = "[1]"
            for _ in partial:
                key("Right", "Shift_L", pause=.08)
            check(scenario + "_partial", copy(ui, display), partial)
            if focus:
                key("F10", pause=.8)
                key("a", "Control_L", .3)
                check(scenario + "_excerpt", copy(ui, display), partial)
            command = "i" if picture else "b"
            key(command, "Control_L", .7)
            shot(scenario + "-helper")
            check(scenario + "_refused", saved(), original)
            check(scenario + "_unchanged", copy(ui, display), partial)
            if scenario == "recovery_note":
                # Deliver press and release together. The final modifier state
                # cannot distinguish this from Ctrl+Shift+Space.
                expand_excerpt(extra_alt=True)
                check("recovery_extra_alt", copy(ui, display), partial)
                check("recovery_extra_alt_source", saved(), original)
                shot("recovery-extra-alt")
            stale = scenario == "recovery_stale"
            if stale:
                key("Home", "Control_L")
                for _ in "海[1] ":
                    key("Right", pause=.08)
                for _ in "and":
                    key("Right", "Shift_L", .08)
                shot("recovery-moved")
            if scenario == "recovery_mouse":
                ui.click(361, 184)
                time.sleep(.7)
            else:
                expand_excerpt()
            expanded = "Sea mist" if picture else "海[1]"
            check(scenario + "_selection", copy(ui, display), "and" if stale else partial if focus else expanded)
            check(scenario + "_no_edit", saved(), original)
            if not focus and not stale:
                key(command, "Control_L", .7)
                changed = ("*![Sea mist](art.png)* here.\r\n" if picture else
                           "**海[^1]** and mist.\r\n\r\n[^1]: Café.\r\n")
                check(scenario + "_source", saved(), changed)
                key("z", "Control_L", .7)
                check(scenario + "_undo", saved(), original)
                key("y", "Control_L", .7)
                check(scenario + "_redo", saved(), changed)
        elif scenario == "long_formatted":
            prefix = "Paragraph 0 blue 海 "
            for _ in prefix:
                key("Right", pause=.01)
            key("Right")
            key("x", pause=.7)
            changed = original.replace("[mist]", "[mxist]", 1)
            shot("long-formatted-label")
            check("long_formatted_source", saved(), changed)
            key("z", "Control_L", .7)
            check("long_formatted_undo", saved(), original)
            key("y", "Control_L", .7)
            check("long_formatted_redo", saved(), changed)
            time.sleep(1.7)
            key("End", "Control_L")
            key("x", "Shift_L", .7)
            check("long_formatted_later", saved(), changed + "X")
            key("z", "Control_L", .7)
            check("long_formatted_later_undo", saved(), changed)
            key("a", "Control_L")
            visible = "\n\n".join(
                f"Paragraph {i} blue 海 {'mist' if i else 'mxist'} and café."
                for i in range(len(paragraphs))
            )
            check("long_formatted_copy", copy(ui, display), visible)
        elif scenario == "paste_link_paragraph":
            for _ in "In ":
                key("Right", pause=.08)
            for _ in "mist":
                key("Right", "Shift_L", pause=.08)
            paste_clipboard("Café\n\n海")
            pasted = "In [***Café***](a.md \"Fog\")\r\n\r\n[***海***](a.md \"Fog\") now\r\n\r\nTail café.\r\n"
            shot("paste_link_paragraph-pasted")
            check("paste_link_paragraph_source", saved(), pasted)
            key("a", "Control_L", .2)
            check("paste_link_paragraph_visible_copy", copy(ui, display), "In Café\n\n海 now\n\nTail café.\n")
            key("z", "Control_L", .7)
            check("paste_link_paragraph_undo", saved(), original)
            key("y", "Control_L", .7)
            check("paste_link_paragraph_redo", saved(), pasted)
        elif scenario == "escaped_source":
            for _ in "In ":
                key("Right", pause=.08)
            for _ in "*mist*":
                key("Right", "Shift_L", .08)
            check("escape_label", copy(ui, display), "*mist*")
            ui.click(560, 151)
            shot("escaped-markdown")
            check("escape_spelling", copy(ui, display), "\\*mist\\*")
            ui.click(300, 151)
            time.sleep(.6)
            check("escape_return", copy(ui, display), "*mist*")
            ui.click(475, 151)
            shot("escaped-bold")
            changed = original.replace("\\*mist\\*", "**\\*mist\\***")
            check("escape_bold", saved(), changed)
            check("escape_bold_copy", copy(ui, display), "*mist*")
            key("z", "Control_L", .7)
            check("escape_bold_undo", saved(), original)
            key("y", "Control_L", .7)
            check("escape_bold_redo", saved(), changed)
        elif scenario in ("escaped_prose", "escaped_focus"):
            key("a", "Control_L")
            check(scenario + "_visible", copy(ui, display), "In *mist* and _fog_ now.\n\nTail café.\n")
            key("Home", "Control_L")
            for _ in "In ":
                key("Right", pause=.08)
            shot(scenario + "-before")
            if scenario == "escaped_prose":
                key("x", "Shift_L", .7)
                check("escaped_prose_typed", saved(), original.replace("In ", "In X"))
                key("z", "Control_L", .7)
                check("escaped_prose_undo", saved(), original)
                key("Home", "Control_L")
                for _ in "In ":
                    key("Right", pause=.08)
                key("Right", "Shift_L")
                check("escaped_prose_selection", copy(ui, display), "*")
                key("x", "Shift_L", .7)
                changed = original.replace("\\*", "X", 1)
            else:
                for _ in "*mist*":
                    key("Right", "Shift_L", .08)
                key("F10", pause=.8)
                key("a", "Control_L", .2)
                check("escaped_focus_selection", copy(ui, display), "*mist*")
                shot("escaped_focus-selection")
                paste_clipboard("海")
                changed = original.replace("\\*mist\\*", "海")
            check(scenario + "_source", saved(), changed)
            shot(scenario + "-after")
            key("z", "Control_L", .7)
            check(scenario + "_replace_undo", saved(), original)
            key("y", "Control_L", .7)
            check(scenario + "_redo", saved(), changed)
            if scenario == "escaped_focus":
                key("Escape", pause=.5)
                editor["palette"](ui, "compose")
                key("a", "Control_L", .2)
                check("escaped_focus_return", copy(ui, display), "In 海 and _fog_ now.\n\nTail café.\n")
        else:
            for _ in "🌊 Before ":
                key("Right", pause=.08)
            paste_clipboard("[海](notes.md)")
            pasted = original.replace("one", "[海](notes.md)one", 1)
            shot("link-pasted")
            check("link_paste_source", saved(), pasted)
            time.sleep(1.7)
            key("x", "Shift_L", .8)
            expected = original.replace("one", "[海](notes.md)Xone", 1)
            shot("link-typed")
            check("link_typed_source", saved(), expected)
            time.sleep(1.7)
            key("z", "Control_L", .7)
            check("link_undo", saved(), pasted)
            key("y", "Control_L", .7)
            check("link_redo", saved(), expected)
        check(scenario + "_no_manuscript_metadata", (root / "project-first/novel.json").exists(), False)

if failures:
    raise SystemExit("FAIL: " + ", ".join(failures) + "; see " + str(out / "result.json"))
print("PASS: Page boundary scenarios, source bytes, undo and redo:",
      ", ".join(args.scenario or scenarios))
