#!/usr/bin/env python3
"""Exercise NewPipe's initial modal and subsequent BACK in one cold MCP session."""
import argparse
from contextlib import closing
import hashlib
import json
import os
from pathlib import Path
import runpy
import xml.etree.ElementTree as ET

from mcp_stdio import StdioSession


PACKAGE = 'org.schabi.newpipe'
TITLE = 'Keep Android Open'
GATE = runpy.run_path(str(Path(__file__).with_name('real-apk-mcp.py')))
APK, DIGEST = GATE['EXTRA'][PACKAGE]
frame = GATE['frame']


def sample(session, row, label):
    state = session.call('native_state')
    fields = ('enabled', 'abi', 'instructions', 'libraries', 'registered_methods',
              'missing_imports', 'first_mmap')
    row[label] = {k: state.get(k) for k in fields}
    if (state['enabled'] is not True or state['abi'] != 'Arm64' or state['instructions'] <= 0
            or 'libsqliteJni.so' not in state['libraries'] or state['missing_imports'] != []):
        raise ValueError(f'incomplete ARM64 execution at {label}')
    mapping = state['first_mmap']
    if (not mapping or mapping['shm_suffix'] is not True or mapping['flags'] != 1
            or mapping['prot'] != 3 or mapping['length'] <= 0 or mapping['address'] is None
            or mapping['address'] <= 0 or mapping['errno'] is not None):
        raise ValueError(f'no successful shared file mapping at {label}')
    if state['instructions'] < row['last_instructions']:
        raise ValueError('native counter decreased')
    row['last_instructions'] = state['instructions']


def exercise(session, apk, folder, row):
    installed = session.call('install', {'apk': str(apk)})
    info = session.call('app_info')
    if (installed['installed'] is not True or installed['package'] != PACKAGE
            or info['package'] != PACKAGE or info['version_name'] != '0.29.3'):
        raise ValueError('NewPipe identity mismatch')
    row.update(version=info['version_name'], target_sdk=info['target_sdk'], stage='launch')
    launched = session.call('launch', {'package': PACKAGE})
    if (launched['launched'] is not True or launched['warm'] is not False or launched.get('snapshot')
            or launched['package'] != PACKAGE or not launched['activity']):
        raise ValueError('expected a cold manifest launch')
    health = session.call('runtime_health')
    if (health['running'] is not True or health['running_package'] != PACKAGE
            or health['finished'] is not False or health['fuel_used'] <= 0):
        raise ValueError('no live NewPipe activity with guest execution')
    row.update(cold_launch=True, activity=health['activity'], fuel_used=health['fuel_used'],
               launch_native=GATE['native'](session), stage='first_frame')
    row['last_instructions'] = row['launch_native']['instructions']
    row['first_frame'] = frame(session, folder, PACKAGE, 'first')
    sample(session, row, 'after_first_frame')

    row['stage'] = 'dialog'
    root = ET.parse(folder / 'first.xml').find('node')
    if root is None or not len(root):
        raise ValueError('missing window hierarchy')
    modal = root[-1]
    if (modal.get('class') != 'android.widget.LinearLayout'
            or not any(n.get('text') == TITLE for n in modal.findall('node'))):
        raise ValueError('expected the Keep Android Open dialog')
    row['dialog_title'] = TITLE
    selector = {'class': 'android.widget.Button', 'text': 'OK', 'clickable': True, 'enabled': True}
    buttons = [n for n in modal.findall('node') if n.get('class') == selector['class']
               and n.get('text') == selector['text'] and n.get('clickable') == 'true']
    matches = session.call('find_views', selector)
    if len(buttons) != 1 or matches['truncated'] or matches['total'] != 1:
        raise ValueError('expected one visible confirmation button')
    x, y, w, h = matches['matches'][0]['bounds_xywh']
    if buttons[0].get('bounds') != f'[{x},{y}][{x+w},{y+h}]':
        raise ValueError('confirmation button moved or belongs to another window')
    tap = session.call('tap_view', dict(selector, expected_token=matches['tree_token']))
    row['tap'] = tap
    if tap['listener_acionado'] is not True or tap['target']['text'] != 'OK':
        raise ValueError('confirmation listener not called')
    row['before_back_frame'] = frame(session, folder, PACKAGE, 'before-back')
    if any(n.get('text') == TITLE for n in ET.parse(folder / 'before-back.xml').iter('node')):
        raise ValueError('dialog still present after confirmation')
    if row['first_frame']['rgb_sha256'] == row['before_back_frame']['rgb_sha256']:
        raise ValueError('confirmation produced no pixel change')
    row['tap_interaction'] = 'pixels_changed'

    # BACK must have its own effect relative to the screen after the tap.
    row['stage'] = 'back'
    if session.call('assert_finished')['finished'] is not False:
        raise ValueError('activity finished before BACK')
    sample(session, row, 'before_back')
    key = session.call('key', {'key': 'BACK'})
    row['key'] = key
    if key['key'] != 'BACK' or key['delivered'] is not True:
        raise ValueError('BACK not delivered')
    sample(session, row, 'after_back')
    finished = session.call('assert_finished')['finished']
    if finished is True:
        row['interaction'] = 'finished'
    elif finished is False:
        row['after_frame'] = frame(session, folder, PACKAGE, 'after-back')
        sample(session, row, 'after_back_frame')
        if row['after_frame']['rgb_sha256'] != row['before_back_frame']['rgb_sha256']:
            row['interaction'] = 'pixels_changed'
    if row['interaction'] not in ('finished', 'pixels_changed'):
        raise ValueError('BACK produced no visible change or finish')
    row.update(stage='complete', passed=True)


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
        raise ValueError('NewPipe SHA-256 mismatch')
    abis, arm64 = GATE['apk_libraries'](apk)
    row = dict(package=PACKAGE, sha256=digest, apk_abis=abis, apk_arm64_libraries=arm64,
               host=os.uname().machine, requested_sdk=34,
               requested_abi='arm64-v8a', stage='install', cold_launch=False,
               interaction=None, passed=False)
    try:
        with closing(StdioSession(args.rd.resolve(), folder, apk.parent, 34,
                                  client='newpipe-dialog', abi='arm64-v8a')) as session:
            exercise(session, apk, folder, row)
    except Exception as exc:
        row['error'] = str(exc)[:800]
        raise
    finally:
        row['arm64_guest'] = GATE['arm64_evidence'](row)
        (folder / 'summary.json').write_text(json.dumps(row, indent=2) + '\n')
        print('MCP NewPipe dialog:', json.dumps(row), flush=True)


if __name__ == '__main__':
    main()