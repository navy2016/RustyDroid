#!/usr/bin/env python3
"""在单次冷启动 MCP 会话中验证 NetGuard 首次协议弹窗布局与点击 I disagree 退出。"""
import argparse
from contextlib import closing
import hashlib
import json
import os
from pathlib import Path
import re
import runpy
import xml.etree.ElementTree as ET

from mcp_stdio import StdioSession


PACKAGE = 'eu.faircode.netguard'
APK = 'eu.faircode.netguard_2026080101.apk'
DIGEST = '158b4308da0006298d22ed557adbff24b282fddeb1bc0b3468829a60f405a8c4'
VERSION = '2.337'
LIBRARY = 'libnetguard.so'
DISAGREE = 'I disagree'
AGREE = 'I agree'
BOUNDS_RE = re.compile(r'^\[(\d+),(\d+)\]\[(\d+),(\d+)\]$')
GATE = runpy.run_path(str(Path(__file__).with_name('real-apk-mcp.py')))
frame = GATE['frame']


def parse_bounds(text):
    match = BOUNDS_RE.fullmatch(text or '')
    if not match:
        raise ValueError(f'invalid bounds: {text!r}')
    x1, y1, x2, y2 = (int(group) for group in match.groups())
    return x1, y1, x2, y2


def assert_visible_in_viewport(label, bounds_text):
    x1, y1, x2, y2 = parse_bounds(bounds_text)
    if x2 <= x1 or y2 <= y1 or x1 < 0 or y1 < 0 or x2 > 720 or y2 > 1440:
        raise ValueError(f'{label} has invalid or off-screen bounds: {bounds_text}')
    return [x1, y1, x2 - x1, y2 - y1]


def sample(session, row, label):
    state = GATE['native'](session)
    row[label] = state
    if (state['abi'] != 'Arm64' or state['instructions'] <= 0
            or LIBRARY not in state['libraries'] or state.get('missing_imports') != []):
        raise ValueError(f'incomplete ARM64 execution at {label}: {state}')
    if state['instructions'] < row.get('last_instructions', 0):
        raise ValueError(f'native counter decreased at {label}')
    row['last_instructions'] = state['instructions']


def exercise(session, apk, folder, row):
    installed = session.call('install', {'apk': str(apk)})
    info = session.call('app_info')
    if (installed['installed'] is not True or installed['package'] != PACKAGE
            or info['package'] != PACKAGE or info['version_name'] != VERSION):
        raise ValueError('NetGuard identity mismatch')
    row.update(version=info['version_name'], target_sdk=info['target_sdk'], stage='launch')
    launched = session.call('launch', {'package': PACKAGE})
    if (launched['launched'] is not True or launched['warm'] is not False or launched.get('snapshot')
            or launched['package'] != PACKAGE or not launched['activity']):
        raise ValueError('expected a cold manifest launch')
    health = session.call('runtime_health')
    if (health['running'] is not True or health['running_package'] != PACKAGE
            or health['finished'] is not False or health['fuel_used'] <= 0):
        raise ValueError('no live NetGuard activity with guest execution')
    row.update(cold_launch=True, activity=health['activity'], fuel_used=health['fuel_used'],
               stage='first_frame')
    sample(session, row, 'launch_native')
    row['first_frame'] = frame(session, folder, PACKAGE, 'first')
    sample(session, row, 'after_first_frame')

    # 验证首次协议 AlertDialog 的两个按钮均具备正尺寸且落在 720x1440 视口内。
    row['stage'] = 'dialog_layout'
    tree = ET.parse(folder / 'first.xml')
    nodes = list(tree.iter('node'))
    disagree_nodes = [
        n for n in nodes
        if n.get('class') == 'android.widget.Button'
        and n.get('text') == DISAGREE
        and n.get('clickable') == 'true'
    ]
    agree_nodes = [
        n for n in nodes
        if n.get('class') == 'android.widget.Button'
        and n.get('text') == AGREE
        and n.get('clickable') == 'true'
    ]
    if len(disagree_nodes) != 1 or len(agree_nodes) != 1:
        raise ValueError(
            f'expected one {DISAGREE!r} and one {AGREE!r} button, got '
            f'{len(disagree_nodes)} and {len(agree_nodes)}'
        )
    disagree_xywh = assert_visible_in_viewport(DISAGREE, disagree_nodes[0].get('bounds'))
    agree_xywh = assert_visible_in_viewport(AGREE, agree_nodes[0].get('bounds'))
    row['dialog_buttons'] = {DISAGREE: disagree_xywh, AGREE: agree_xywh}

    # 原包对首次协议弹窗设置了 setCancelable(false)，确认 BACK 投递后不会误结束 Activity。
    row['stage'] = 'back_guard'
    sample(session, row, 'before_back')
    key = session.call('key', {'key': 'BACK'})
    row['key'] = key
    if key['key'] != 'BACK' or key['delivered'] is not True:
        raise ValueError('BACK not delivered to dialog')
    sample(session, row, 'after_back')
    if session.call('assert_finished')['finished'] is not False:
        raise ValueError('non-cancelable EULA dialog unexpectedly finished on BACK')

    # 点击原包提供的 I disagree 按钮（ActivityMain$10.onClick 调用 finish()），绝不代用户同意协议。
    row['stage'] = 'disagree'
    selector = {'class': 'android.widget.Button', 'text': DISAGREE, 'clickable': True, 'enabled': True}
    matches = session.call('find_views', selector)
    if matches['truncated'] or matches['total'] != 1:
        raise ValueError(f'expected one clickable {DISAGREE!r} button: {matches}')
    x, y, w, h = matches['matches'][0]['bounds_xywh']
    if [x, y, w, h] != disagree_xywh:
        raise ValueError(f'{DISAGREE!r} bounds changed after BACK: {[x, y, w, h]} != {disagree_xywh}')
    tap = session.call('tap_view', dict(selector, expected_token=matches['tree_token']))
    row['tap'] = tap
    if tap['listener_acionado'] is not True or tap['target']['text'] != DISAGREE:
        raise ValueError(f'{DISAGREE!r} click listener did not run: {tap}')
    # AppCompat AlertController 通过 ButtonHandler 异步投递点击消息，需排空主线程 Looper。
    row['disagree_wait'] = session.call('wait', {'ms': 16})
    if session.call('assert_finished')['finished'] is not True:
        raise ValueError(f'tapping {DISAGREE!r} did not finish ActivityMain')
    sample(session, row, 'after_disagree')
    row.update(interaction='finished', stage='complete', passed=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--rd', type=Path, required=True)
    parser.add_argument('--apks', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    args = parser.parse_args()
    apk = args.apks.resolve() / APK
    folder = args.out.resolve() / PACKAGE
    folder.mkdir(parents=True, exist_ok=False)
    with apk.open('rb') as source:
        digest = hashlib.file_digest(source, 'sha256').hexdigest()
    if digest != DIGEST:
        raise ValueError('NetGuard SHA-256 mismatch')
    abis, arm64 = GATE['apk_libraries'](apk)
    row = dict(package=PACKAGE, sha256=digest, apk_abis=abis, apk_arm64_libraries=arm64,
               host=os.uname().machine, requested_sdk=34, requested_abi='arm64-v8a',
               stage='install', cold_launch=False, interaction=None, passed=False)
    try:
        with closing(StdioSession(args.rd.resolve(), folder, apk.parent, 34,
                                  client='netguard-dialog', abi='arm64-v8a')) as session:
            try:
                exercise(session, apk, folder, row)
            except Exception as exc:
                row['error'] = str(exc)[:800]
                try:
                    row['at_failure'] = GATE['native'](session)
                except Exception:
                    pass
                raise
    finally:
        row['arm64_guest'] = GATE['arm64_evidence'](row)
        (folder / 'summary.json').write_text(json.dumps(row, indent=2) + '\n')
        print('MCP NetGuard dialog:', json.dumps(row), flush=True)


if __name__ == '__main__':
    main()
