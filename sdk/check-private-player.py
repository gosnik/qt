#!/usr/bin/env python3
"""Verify named private-player and editor geometry test receipts."""
import argparse
import csv
import math
from pathlib import Path
import re
import subprocess
import sys

PLAYER = [
    'manuscript::sugarcube::player::diagnostic::test_error_finds_unique_included_draft_expression',
    'manuscript::sugarcube::player::direct::direct_reveal_native_coordinates',
    'manuscript::sugarcube::player::direct::direct_viewport_uses_native_coordinates_and_stays_private',
    'manuscript::sugarcube::player::direct::live_hold_keeps_native_pointer_down_until_release',
    'manuscript::sugarcube::player::glass_test::glass_observatory_replays_controls_reveals_and_computed_destination',
    'manuscript::sugarcube::player::glass_test::native_prompt_and_keyboard_in_private_player',
    'manuscript::sugarcube::player::harlowe_trace_in_private_player',
    'manuscript::sugarcube::player::reviewed_inline_image_in_private_player',
    'manuscript::sugarcube::player::stock_trace_in_private_player',
]
WINDOWS_PLAYER = PLAYER + [
    'manuscript::sugarcube::player::browser::windows::exits::live_browser_members_are_private_and_signal_on_exit',
]
GEOMETRY = [
    'files::viewport::tests::mixed_direction_accesskit_and_selection_follow_source_offsets',
    'files::viewport::tests::reversed_word_click_caret_and_partial_highlight_match_the_ink',
    'files::viewport::tests::click_then_text_in_one_frame_uses_a_reversed_word_hit',
    'files::viewport::tests::directional_accessibility_roundtrips_backward_selection',
    'files::viewport::tests::offscreen_direction_ranges_rebase_across_empty_lines_and_equal_byte_edits',
]
SUMMARY = re.compile(r'test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out')
TEST = re.compile(r'(?m)^test ([^\r\n]+?) \.\.\. ')


def verify(text, names, summaries):
    starts = list(TEST.finditer(text))
    found = {}
    for i, match in enumerate(starts):
        end = starts[i + 1].start() if i + 1 < len(starts) else len(text)
        section = text[match.end():end]
        # --nocapture can interleave stderr before the status. A standalone
        # status line or an immediate status after the test prefix is accepted.
        status = re.search(r'\A\s*(ok|FAILED|ignored)(?:[ ,\r\n]|$)|^(ok|FAILED|ignored)(?:[, ].*)?\s*$', section, re.MULTILINE)
        if not status:
            raise ValueError(f"Missing result for {match.group(1)}")
        name = match.group(1)
        if name in found:
            raise ValueError(f"Duplicate test result: {name}")
        found[name] = status.group(1) or status.group(2)
    if set(found) != set(names) or any(v != 'ok' for v in found.values()):
        raise ValueError(f"Test mismatch: missing={sorted(set(names)-set(found))}, "
                         f"unexpected={sorted(set(found)-set(names))}, non-ok={[(k,v) for k,v in found.items() if v != 'ok']}")
    results = SUMMARY.findall(text)
    if len(results) != summaries or any(r[0] != 'ok' or int(r[2]) or int(r[3]) for r in results):
        raise ValueError(f"Failed, ignored or missing summaries: {results}")
    if sum(int(r[1]) for r in results) != len(names):
        raise ValueError(f"Incorrect passed count: {results}")


def verify_shutdown(stderr, name, exits):
    # Require one exit observation after each drained job in the current suite.
    # The older nine-case fixtures predate the independent live-member control.
    expected = 19 if exits else 18
    events = [line for line in stderr.splitlines()
              if line.startswith(('Twine browser job ', 'Twine process exits '))]
    stride = 2 if exits else 1
    if len(events) != expected * stride:
        raise ValueError(f'{name} lacks {expected} complete shutdown observations')
    for i in range(0, len(events), stride):
        job = re.fullmatch(r'Twine browser job active=0 total=([1-9][0-9]*)', events[i])
        if not job:
            raise ValueError(f'{name} invalid browser job drain')
        if exits:
            sample = re.fullmatch(
                r'Twine process exits observed=([1-9][0-9]*) missed=([0-9]+) pending=([0-9]+) remaining=0 wait_ms=[0-9]+',
                events[i + 1])
            if not sample:
                raise ValueError(f'{name} missing or unfinished browser exit check')
            observed, missed, pending = map(int, sample.groups())
            if observed > min(64, int(job[1])) or pending > observed or missed:
                raise ValueError(f'{name} incomplete or inconsistent browser exit sample')


def verify_windows_load(root, exits=False, *, separate=False):
    """Check a Session 0 comparison, including failures outside test assertions."""
    def read(name):
        return (root / name).read_text(encoding='utf-8-sig')

    runs = ('loaded-1', 'loaded-2', 'idle')
    if 'Finished `release` profile [optimized]' not in read('build.log'):
        raise ValueError('Missing successful optimized build')
    verify(read('cleanup.log'), [
        'manuscript::sugarcube::player::browser::windows::private_profile_retries_locked_files_and_pins_parent'
    ], 1)
    recovery = read('recovery.log')
    verify(recovery, [
        'manuscript::sugarcube::player::browser::windows::delayed_sharing_violation_keeps_original_pin_until_release'
    ], 1)
    recovery_err = read('recovery.err')
    expected_recovery_err = [
        'Twine browser locks ProfileLocks { root: false, directories: 0, files: 1, unknown: 0, truncated: false }',
        'Twine private profile cleanup failed (Uncategorized, OS code Some(32))',
    ]
    # The intentional lock outlives the immediate retry budget. The number of
    # test-only retries varies with scheduling. Only this control permits the
    # final sharing error, and only after observing the expected file lock.
    lines = recovery_err.splitlines()
    retries = lines[:-2]
    if (not retries or any(line != 'Retrying Twine profile removal (OS code Some(32))'
                           for line in retries) or lines[-2:] != expected_recovery_err):
        raise ValueError('Unexpected delayed recovery diagnostic')
    if not separate:
        verify_runs(read, runs, exits)
        return
    # The handle-retaining collector starts a fresh sample sequence for
    # each invocation. Never pool CPU samples or splice substitute trials.
    digest = read('test-hash.txt').strip().lower()
    for name in runs:
        trial = root / name
        if verify_single_windows_run(trial) != name:
            raise ValueError(f'{name} contains another trial')
        if (trial / 'test-hash.txt').read_text(encoding='utf-8-sig').strip().lower() != digest:
            raise ValueError(f'{name} used a different test executable')
        verify_graceful_close((trial / (name + '.err')).read_text(encoding='utf-8-sig'), name)


def verify_graceful_close(stderr, name):
    # The live-member control launches one raw process. Only the other
    # 18 jobs use the browser protocol. Require matching order per job.
    closes = raw = 0
    pending = False
    for line in stderr.splitlines():
        if line.startswith('Twine graceful close '):
            if pending or not re.fullmatch(
                    r'Twine graceful close queued=true written=true leader_exited=true drained_bytes=[0-9]+ elapsed_ms=[0-9]+',
                    line):
                raise ValueError(f'{name} incomplete graceful close')
            pending = True
        elif line.startswith('Twine browser job '):
            if pending:
                closes += 1
            elif line == 'Twine browser job active=0 total=1':
                raw += 1
            else:
                raise ValueError(f'{name} missing graceful close before job drain')
            pending = False
    if pending or closes != 18 or raw != 1:
        raise ValueError(f'{name} lacks 18 graceful closes and one process control')


def verify_single_windows_run(root):
    def read(name):
        return (root / name).read_text(encoding='utf-8-sig')

    if not re.fullmatch(r'[a-fA-F0-9]{64}', read('test-hash.txt').strip()):
        raise ValueError('Missing executable identity')
    name = read('results.txt').partition(' ')[0]
    if name not in ('loaded-1', 'loaded-2', 'idle'):
        raise ValueError('Unknown Windows run')
    verify_runs(read, (name,), True)
    return name


def verify_runs(read, runs, exits):
    profiles = read('profiles.log').splitlines()
    if profiles != [f'{name} remaining 0' for name in runs]:
        raise ValueError('Missing or nonzero private profile counts')
    elapsed = read('results.txt').splitlines()
    if len(elapsed) != len(runs):
        raise ValueError('Incomplete run timings')
    samples = [] if runs == ('idle',) else list(csv.DictReader(read('load.csv').splitlines()))
    groups = {'1': [], '2': []}
    for index, sample in enumerate(samples):
        run = sample.get('run')
        if (run not in groups or f'loaded-{run}' not in runs
                or (run == '1' and groups['2']) or sample.get('sample') != str(index)):
            raise ValueError('Invalid compiler sample sequence')
        fields = [sample.get(key) for key in ('seconds', 'rustc_cpu', 'rustc_count')]
        if not all(fields):
            raise ValueError('Incomplete compiler sample')
        seconds, cpu, count = float(fields[0]), float(fields[1]), int(fields[2])
        if not all(math.isfinite(x) and x >= 0 for x in (seconds, cpu)) or count < 0:
            raise ValueError('Invalid compiler reading')
        groups[run].append((seconds, cpu, count))

    for index, name in enumerate(runs):
        timing = re.fullmatch(rf'{name} 0 elapsed ([0-9]+(?:[.][0-9]+)?)', elapsed[index])
        if not timing or not 0 < float(timing[1]) < math.inf:
            raise ValueError(f'{name} failed or lacks valid timing')
        stderr = read(name + '.err')
        if ('Twine private profile cleanup failed' in stderr or 'Twine browser locks ' in stderr
                or 'Twine private profile recovery' in stderr or 'Twine profile owner failed' in stderr):
            raise ValueError(f'{name} reported a cleanup failure')
        verify_shutdown(stderr, name, exits)
        verify(read(name + '.log'), WINDOWS_PLAYER if exits else PLAYER, 1)
        if name == 'idle':
            continue
        duration = float(timing[1])
        rows = groups[name[-1]]
        if (len(rows) < 10 or rows[0][0] > 3 or not duration - 6 <= rows[-1][0] <= duration
                or sum(count > 0 for _, _, count in rows) < .9 * len(rows)):
            raise ValueError(f'Insufficient compiler coverage in {name}')
        increase = 0.0
        for a, b in zip(rows, rows[1:]):
            if not 0 <= b[0] - a[0] <= 6:
                raise ValueError(f'Compiler sample gap in {name}')
            if a[2] and b[2]:
                increase += max(0, b[1] - a[1])
        if increase < .5 * duration:
            raise ValueError(f'Insufficient compiler CPU use in {name}')


def run(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    cwd = Path(__file__).resolve().parent.parent / 'crates/qt-app'
    calls = [('player-tests.log', ['manuscript::sugarcube::player', '--ignored', '--test-threads=1', '--nocapture'])]
    calls += [('geometry-tests.log', ['--exact', name, '--include-ignored']) for name in GEOMETRY]
    for filename, args in calls:
        result = subprocess.run([str(binary), *args], cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        mode = 'ab' if filename == 'geometry-tests.log' and (output / filename).exists() else 'wb'
        with (output / filename).open(mode) as f:
            f.write(result.stdout)
        if result.returncode:
            raise ValueError(f"Test command failed ({result.returncode}): {args}")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    group = p.add_mutually_exclusive_group(required=True)
    group.add_argument('--binary', type=Path, help='compiled qt-app test binary')
    group.add_argument('--logs', type=Path, help='directory containing the two test logs')
    group.add_argument('--windows-comparison', type=Path,
                       help='verify separate loaded-1, loaded-2 and idle directories, controls, identity and graceful exits')
    group.add_argument('--windows-run', type=Path, help='verify one run-private-player.ps1 directory')
    group.add_argument('--windows-load', type=Path, help='verify two loaded runs and one post-build run')
    group.add_argument('--player-log', type=Path, help='verify named assertions only, without Windows process or cleanup evidence')
    p.add_argument('--output', type=Path, help='new directory for direct-run raw logs')
    p.add_argument('--windows-exits', action='store_true',
                   help='require the Windows member control and, for load runs, all process exit observations')
    a = p.parse_args()
    players = WINDOWS_PLAYER if a.windows_exits else PLAYER
    if a.windows_comparison:
        if a.output:
            p.error('--output is only for --binary')
        verify_windows_load(a.windows_comparison, exits=True, separate=True)
        print('PASS: 30 named tests, 54 graceful closes and three process controls')
        return
    if a.windows_run:
        if a.output:
            p.error('--output is only for --binary')
        name = verify_single_windows_run(a.windows_run)
        print(f'PASS: {name} only, 10 named tests and 19 shutdown observations')
        return
    if a.windows_load:
        if a.output:
            p.error('--output is only for --binary')
        verify_windows_load(a.windows_load, a.windows_exits)
        print('PASS: two loaded suites and one post-build suite, no remaining profiles')
        return
    if a.player_log:
        if a.output:
            p.error('--output is only for --binary')
        verify(a.player_log.read_text(encoding='utf-8-sig'), players, 1)
        print(f'PASS: {len(players)} private-player tests by name only. Use --windows-run for cleanup.')
        return
    if a.binary:
        if not a.output:
            p.error('--binary requires --output')
        if a.output.exists() and any(a.output.iterdir()):
            p.error('--output must be empty')
        root = a.output.resolve()
        run(a.binary.resolve(), root)
    else:
        if a.output:
            p.error('--output is only for --binary')
        root = a.logs
    verify((root / 'player-tests.log').read_text(encoding='utf-8-sig'), players, 1)
    verify((root / 'geometry-tests.log').read_text(encoding='utf-8-sig'), GEOMETRY, 5)
    print(f'PASS: {len(players)} private-player and 5 geometry tests by name')
    if a.windows_exits:
        print('Process and cleanup qualification requires --windows-run or --windows-load.')


if __name__ == '__main__':
    try:
        main()
    except (OSError, ValueError) as error:
        print(f'FAIL: {error}', file=sys.stderr)
        sys.exit(1)
