#!/usr/bin/env python3
"""Cold-launch real APKs over MCP. Keep M9 JNI evidence separate from UI results."""
import argparse
import base64
from contextlib import closing
import hashlib
import json
import os
from pathlib import Path
import re
import struct
import xml.etree.ElementTree as ET
import zipfile
import zlib

from mcp_stdio import StdioSession


CONTROL = 'org.primftpd'
EXTRA = {
    CONTROL: ('org.primftpd_71.apk', 'd36566e774e2d0446dcbb41438d22e62d198688aac2711ba7afaa6ea2fdd577d'),
    'org.schabi.newpipe': ('NewPipe_v0.29.3.apk', '0ab2b9b5103bd3173cb4540f9a2fe660d93a44ac17254e7d13b26d1d8f012192'),
}


def inputs(report):
    data = json.loads(report.read_text())
    if data['passed'] is not True or len(data['apks']) != 5:
        raise ValueError('expected the five successful M9 APK probes')
    cases = EXTRA.copy()
    for row in data['apks']:
        package, name = row['apk'], row['file']
        if (package in cases or not re.fullmatch(r'[a-zA-Z0-9_.]+', package)
                or not re.fullmatch(re.escape(package) + r'_\d+\.apk', name)
                or row['passed'] is not True or row['abi'] != 'Arm64'
                or not any(c['native_instructions'] > 0 for c in row['jni_calls'])):
            raise ValueError(f'invalid M9 ARM64 evidence for {package}')
        cases[package] = name, row['sha256']
    return cases


def decode_rgb(png):
    # rd-render emits non-interlaced RGB8 with None, Sub or Up scanlines.
    if png[:8] != b'\x89PNG\r\n\x1a\n':
        raise ValueError('invalid PNG signature')
    pos, compressed = 8, bytearray()
    while True:
        length, kind = struct.unpack_from('>I4s', png, pos)
        end = pos + 8 + length
        body = png[pos + 8:end]
        if zlib.crc32(png[pos + 4:end]) != struct.unpack_from('>I', png, end)[0]:
            raise ValueError('bad PNG CRC')
        if pos == 8 and (kind != b'IHDR' or body != struct.pack('>IIBBBBB', 720, 1440, 8, 2, 0, 0, 0)):
            raise ValueError('expected a 720x1440 RGB8 screenshot')
        pos = end + 4
        if kind == b'IDAT':
            compressed.extend(body)
        elif kind == b'IEND':
            if length or pos != len(png):
                raise ValueError('invalid PNG end')
            break
    stride = 720 * 3
    expected = (stride + 1) * 1440
    decoder = zlib.decompressobj()
    raw = decoder.decompress(compressed, expected + 1)
    if len(raw) != expected or not decoder.eof or decoder.unused_data:
        raise ValueError('invalid PNG scanlines')
    previous = bytes(stride)
    rgb = bytearray()
    for offset in range(0, expected, stride + 1):
        row = bytearray(raw[offset + 1:offset + 1 + stride])
        if raw[offset] == 1:
            for i in range(3, stride):
                row[i] = (row[i] + row[i - 3]) & 255
        elif raw[offset] == 2:
            for i in range(stride):
                row[i] = (row[i] + previous[i]) & 255
        elif raw[offset] != 0:
            raise ValueError('unexpected PNG filter')
        rgb.extend(row)
        previous = row
    if rgb == rgb[:3] * (720 * 1440):
        raise ValueError('uniform framebuffer')
    return rgb


def pixels(png):
    return hashlib.sha256(decode_rgb(png)).hexdigest()


def frame(session, folder, package, label):
    xml = session.call('ui_tree', {'format': 'xml'})
    (folder / f'{label}.xml').write_text(xml)
    nodes = ET.fromstring(xml).findall('.//node')
    if not nodes or any(n.get('package') != package for n in nodes):
        raise ValueError('empty or wrong-package view tree')
    result = session.call('screenshot')
    if not isinstance(result, dict):
        raise RuntimeError(f'screenshot: {result}')
    images = [c for c in result['content'] if c['type'] == 'image' and c['mimeType'] == 'image/png']
    if len(images) != 1:
        raise ValueError('missing PNG')
    png = base64.b64decode(images[0]['data'], validate=True)
    (folder / f'{label}.png').write_bytes(png)
    try:
        return {'nodes': len(nodes), 'clickable': sum(n.get('clickable') == 'true' for n in nodes),
                'xml_sha256': hashlib.sha256(xml.encode()).hexdigest(), 'png_bytes': len(png),
                'png_sha256': hashlib.sha256(png).hexdigest(), 'rgb_sha256': pixels(png)}
    except ValueError as exc:
        if str(exc) == 'uniform framebuffer':
            # 首帧纯色失败时补充同会话只读诊断，定位布局/绘制原因，不放宽断言。
            diag = {}
            try:
                obs = session.call('observe', {'format': 'json', 'diff': False, 'boxes': True})
                if isinstance(obs, dict):
                    diag['observe'] = {
                        'ops': obs.get('ops'),
                        'texts': len(obs.get('texts') or []),
                        'boxes': len(obs.get('boxes') or []),
                        'images': len(obs.get('images') or []),
                        'background': obs.get('background'),
                        'draw_error': obs.get('draw_error'),
                    }
            except Exception:
                pass
            try:
                health = session.call('runtime_health')
                if isinstance(health, dict):
                    diag['health'] = {
                        'clock_ms': health.get('clock_ms'),
                        'looper_pending': health.get('looper_pending'),
                        'fuel_used': health.get('fuel_used'),
                    }
            except Exception:
                pass
            try:
                logs = session.call('logs', {'clear': False})
                if isinstance(logs, dict) and logs.get('logs'):
                    diag['logs_tail'] = logs['logs'][-600:]
            except Exception:
                pass
            (folder / f'{label}-diag.json').write_text(json.dumps(diag, indent=2) + '\n')
        raise


def native(session):
    state = session.call('native_state')
    abi, count = state.get('abi'), state['instructions']
    if (state['enabled'] is not True or abi not in (None, 'Arm64') or count < 0
            or (count and abi != 'Arm64') or state.get('missing_imports')):
        raise ValueError(f'unexpected native state: {state}')
    sample = {'abi': abi, 'instructions': count, 'libraries': state['libraries']}
    for key in ('registered_methods', 'missing_imports', 'arena_bytes', 'call_fuel_limit'):
        if key in state:
            sample[key] = state[key]
    return sample


def apk_libraries(apk):
    abis, arm64 = set(), set()
    with zipfile.ZipFile(apk) as archive:
        for entry in archive.infolist():
            match = re.fullmatch(r'lib/([^/]+)/([^/]+\.so)', entry.filename)
            if match:
                abis.add(match[1])
                if match[1] == 'arm64-v8a':
                    arm64.add(match[2])
    return sorted(abis), sorted(arm64)


def arm64_evidence(row):
    # 只用本次冷启动已有的累计读数，不能把独立 JNI 探针或 APK 内的库当成执行记录。
    required = ('launch_native', 'before_back', 'after_back')
    stages = ('launch_native', 'after_first_frame', 'before_encode', 'after_encode_tap',
              'after_encode', 'after_result_frame', 'before_back', 'after_back',
              'after_back_frame', 'at_failure')
    samples = [(key, row[key]) for key in stages if key in row]
    counts = [s['instructions'] for _, s in samples]
    first = next((key for key, s in samples if s['abi'] == 'Arm64' and s['instructions'] > 0), None)
    monotonic = all(a <= b for a, b in zip(counts, counts[1:]))
    packaged = set(row['apk_arm64_libraries'])
    complete = (row['passed'] and row['cold_launch'] and bool(row['first_frame'])
                and all(key in row for key in required) and first is not None and monotonic
                and all(s['abi'] == 'Arm64' and s.get('missing_imports') == []
                        and not packaged.isdisjoint(s['libraries'])
                        for _, s in samples if s['instructions'] > 0))
    return dict(first_positive_sample=first, last_instructions=counts[-1] if counts else None,
                monotonic=monotonic if len(samples) > 1 else None, complete=complete)


def exercise(session, apk, folder, row):
    package = row['package']
    row['stage'] = 'install'
    installed = session.call('install', {'apk': str(apk)})
    info = session.call('app_info')
    if installed['installed'] is not True or installed['package'] != package or info['package'] != package:
        raise ValueError('installed APK identity mismatch')
    row.update(version=info['version_name'], target_sdk=info['target_sdk'], stage='launch')
    launched = session.call('launch', {'package': package})
    if (launched['launched'] is not True or launched['warm'] is not False or launched.get('snapshot')
            or launched['package'] != package or not launched['activity']):
        raise ValueError('expected a fresh manifest launcher')
    row.update(cold_launch=True, launcher=launched['activity'], stage='runtime_health')
    health = session.call('runtime_health')
    if (health['running'] is not True or health['running_package'] != package
            or health['finished'] is not False or health['fuel_used'] <= 0):
        raise ValueError('no live activity with guest execution')
    row.update(fuel_used=health['fuel_used'], activity=health['activity'], stage='native_state')
    row['launch_native'] = native(session)
    row['stage'] = 'first_frame'
    row['first_frame'] = frame(session, folder, package, 'first')
    row['stage'] = 'back'
    if session.call('assert_finished')['finished'] is not False:
        raise RuntimeError('activity finished before BACK')
    row['before_back'] = native(session)
    key = session.call('key', {'key': 'BACK'})
    row['key'] = key
    if key['key'] != 'BACK' or key['delivered'] is not True:
        raise RuntimeError('BACK not delivered')
    row['after_back'] = native(session)
    delta = row['after_back']['instructions'] - row['before_back']['instructions']
    if delta < 0:
        raise ValueError('native counter decreased')
    row['back_native_delta'] = delta
    finished = session.call('assert_finished')['finished']
    if finished is True:
        row['interaction'] = 'finished'
    elif finished is False:
        after = frame(session, folder, package, 'after-back')
        row['after_frame'] = after
        if after['rgb_sha256'] != row['first_frame']['rgb_sha256']:
            row['interaction'] = 'pixels_changed'
        elif after['xml_sha256'] != row['first_frame']['xml_sha256']:
            row['interaction'] = 'tree_only'
    if row['interaction'] not in ('finished', 'pixels_changed'):
        raise RuntimeError('BACK produced no visible change or finish')
    row.update(stage='complete', passed=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--rd', type=Path, required=True)
    parser.add_argument('--apks', type=Path, required=True)
    parser.add_argument('--jni-report', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--sdk', type=int, choices=range(26, 38), default=34)
    args = parser.parse_args()
    out, apks = args.out.resolve(), args.apks.resolve()
    out.mkdir(parents=True, exist_ok=True)
    rows = []
    for package, (name, digest) in inputs(args.jni_report).items():
        apk, folder = apks / name, out / package
        folder.mkdir(exist_ok=False)
        with apk.open('rb') as f:
            if hashlib.file_digest(f, 'sha256').hexdigest() != digest:
                raise ValueError(f'APK SHA-256 mismatch: {name}')
        abis, arm64 = apk_libraries(apk)
        row = dict(package=package, sha256=digest, apk_abis=abis, apk_arm64_libraries=arm64,
                   stage='initialize', cold_launch=False, first_frame=None, interaction=None, passed=False)
        try:
            with closing(StdioSession(args.rd.resolve(), folder, apks, args.sdk,
                                      client='real-apk-gate', abi='arm64-v8a')) as session:
                exercise(session, apk, folder, row)
        except (RuntimeError, ValueError, ET.ParseError, struct.error, zlib.error, BrokenPipeError) as exc:
            row['error'] = str(exc)[:1600]
        row['arm64_guest'] = arm64_evidence(row)
        rows.append(row)
        (folder / 'summary.json').write_text(json.dumps(row, indent=2) + '\n')
        print('MCP real APK:', json.dumps(row), flush=True)
    # Primftpd is the launchable control. Other launcher failures are compatibility data.
    control = next(r for r in rows if r['package'] == CONTROL)
    summary = dict(host=os.uname().machine, requested_sdk=args.sdk, requested_abi='arm64-v8a',
                   control_passed=control['passed'], all_passed=all(r['passed'] for r in rows),
                   arm64_complete=[r['package'] for r in rows if r['arm64_guest']['complete']],
                   runs=rows)
    (out / 'summary.json').write_text(json.dumps(summary, indent=2) + '\n')
    if not control['passed']:
        raise SystemExit('Primftpd must cold-launch, render and respond to BACK')


if __name__ == '__main__':
    main()
