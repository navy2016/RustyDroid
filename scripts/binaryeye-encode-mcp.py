#!/usr/bin/env python3
import argparse
from contextlib import closing
import hashlib
import json
import os
from pathlib import Path
import runpy
import xml.etree.ElementTree as ET

from mcp_stdio import StdioSession


GATE = runpy.run_path(str(Path(__file__).with_name('real-apk-mcp.py')))
PACKAGE = 'de.markusfisch.android.binaryeye'
ENCODER = PACKAGE + '.activity.EncodeActivity'
RESULT = PACKAGE + '.activity.BarcodeActivity'
LIBRARY = 'libzxingcpp_android.so'
DIGEST = '568cec6598dbf42fbde9071af8747071ffea798473016a3d77b6ddb3bff944f1'
PAYLOAD = 'RustyDroid-ARM64'
# 类名来自固定摘要的原包，混淆名只用于定位这版 DEX 的回调阶段。
DEX_CLASSES = (
    'Lg30;', 'Lh30;', 'Llb;', 'Lwh;', 'Lpp;',
    'Lde/markusfisch/android/binaryeye/activity/BarcodeActivity;',
    'Lde/markusfisch/android/zxingcpp/ZxingCpp;',
    'Lde/markusfisch/android/zxingcpp/ZxingCpp$BitMatrix;',
)


def sample(session, row, phase):
    state = GATE['native'](session)
    row[phase] = state
    if state['abi'] is not None and state.get('call_fuel_limit') != row['requested_native_call_fuel']:
        raise ValueError(f'native call fuel profile mismatch at {phase}')
    count = state['instructions']
    if count < row.get('last_instructions', 0):
        raise ValueError(f'native counter decreased at {phase}')
    row['last_instructions'] = count


def dex_sample(session, row, phase):
    # 记录每个类已进入过的不同 DEX 方法数，不能用作调用次数或原生指令数。
    data = session.call('get_coverage')
    if data['package'] != PACKAGE or data['analysis'] != 'method-entry-instrumentation':
        raise ValueError('unexpected DEX coverage source')
    counts = {c['class']: c['methods_executed'] for c in data['classes'] if c['class'] in DEX_CLASSES}
    row.setdefault('dex_methods_executed', {})[phase] = counts


def health(session, row, activity):
    status = session.call('runtime_health')
    if (status['session_id'] != row['session_id'] or status['running_package'] != PACKAGE
            or status['running'] is not True or status['finished'] is not False
            or status['activity'] != 'L' + activity.replace('.', '/') + ';' or status['fuel_used'] <= 0):
        raise ValueError(f'not running {activity} in the original session: {status.get("activity")}')
    return {k: status[k] for k in ('activity', 'fuel_used', 'clock_ms', 'heap_peak_bytes')}


def find(session, name, **criteria):
    selector = dict(resource_id=PACKAGE + ':id/' + name, visible=True, **criteria)
    found = session.call('find_views', selector)
    if found['truncated'] or found['total'] != 1:
        raise ValueError(f'expected one visible {name}, got {found["total"]}')
    return selector, found


def tap(session, name, **criteria):
    selector, found = find(session, name, enabled=True, **criteria)
    result = session.call('tap_view', dict(selector, expected_token=found['tree_token']))
    if result['target'] != found['matches'][0]:
        raise ValueError(f'{name} target changed')
    return result


def symbol_region(rgb, bounds):
    x, y, w, h = bounds
    left, top = max(x, 0), max(y, 0)
    right, bottom = min(x + w, 720), min(y + h, 1440)
    if min(right - left, bottom - top) < 21:
        raise ValueError('barcode view outside viewport or too small')
    # 只检查条码区域的二维明暗变化，不能据此证明条码解码内容。
    rows = []
    for i in range(top, bottom):
        start, end = (i * 720 + left) * 3, (i * 720 + right) * 3
        pixels = zip(rgb[start:end:3], rgb[start + 1:end:3], rgb[start + 2:end:3])
        rows.append(bytes((77 * r + 150 * g + 29 * b) >> 8 for r, g, b in pixels))

    def contrast_lines(lines):
        total = 0
        for line in lines:
            switches, last = 0, None
            for value in line:
                if 64 < value < 192:
                    continue
                light = value >= 192
                if last is not None and light != last:
                    switches += 1
                last = light
                if switches >= 8:
                    total += 1
                    break
        return total

    return dict(bounds=[left, top, right, bottom], rows=contrast_lines(rows),
                columns=contrast_lines(zip(*rows)))


def exercise(session, apk, folder, row):
    setting = os.environ.get('RD_NATIVE_CALL_FUEL', '5000000')
    if setting not in ('5000000', '6000000'):
        raise ValueError('unsupported native call fuel profile')
    row['requested_native_call_fuel'] = int(setting)
    installed = session.call('install', {'apk': str(apk)})
    info = session.call('app_info')
    if (installed['installed'] is not True or installed['package'] != PACKAGE
            or info['package'] != PACKAGE or info['version_name'] != '1.75.5'
            or not any(c['kind'] == 'activity' and c['class'] == ENCODER and c['exported'] is True
                       for c in info['components'])):
        raise ValueError('expected pinned Binary Eye with exported encoder')
    row.update(stage='launch', version=info['version_name'], target_sdk=info['target_sdk'],
               session_id=installed['session_id'])
    # 只启动公开的编辑页，内部条码页必须由应用自己的点击回调打开。
    launch = session.call('launch', {'package': PACKAGE, 'activity': ENCODER})
    if (launch['launched'] is not True or launch['warm'] is not False or launch.get('snapshot')
            or launch['activity'] != 'L' + ENCODER.replace('.', '/') + ';'
            or launch['package'] != PACKAGE or not row['session_id']
            or launch['session_id'] != row['session_id']):
        raise ValueError('expected one cold launch without a snapshot')
    row['encoder'] = health(session, row, ENCODER)
    row.update(cold_launch=True, stage='first_frame')
    sample(session, row, 'launch_native')
    row['first_frame'] = GATE['frame'](session, folder, PACKAGE, 'first')
    sample(session, row, 'after_first_frame')
    row['stage'] = 'edit'
    row['editor_tap'] = tap(session, 'content')
    typed = session.call('type_text', {'text': PAYLOAD, 'replace': True})
    if typed['final_text'] != PAYLOAD:
        raise ValueError('editor did not accept the requested input')
    session.call('assert_text', {'resource_id': PACKAGE + ':id/content', 'expected': PAYLOAD})
    row['input_frame'] = GATE['frame'](session, folder, PACKAGE, 'input')
    inputs = ET.parse(folder / 'input.xml')
    row['spinner_labels'] = {
        name: node.get('text') for name in ('format', 'error_correction_level', 'colors')
        if (node := inputs.find(f".//node[@resource-id='{PACKAGE}:id/{name}']")) is not None
    }
    row['stage'] = 'encode'
    row['before_tap'] = health(session, row, ENCODER)
    dex_sample(session, row, 'before_encode')
    # native_state 会更新界面版本，采样后再获取令牌，查找和点击之间不插入其他请求。
    sample(session, row, 'before_encode')
    row['encode_tap'] = tap(session, 'encode', clickable=True)
    if row['encode_tap']['listener_acionado'] is not True:
        raise ValueError('encode listener not dispatched')
    # 点击处理器使用 View.post 延迟导航，必须在同一次启动内投递消息。
    row['stage'] = 'encode_callback'
    sample(session, row, 'after_encode_tap')
    row['callback_wait'] = session.call('wait', {'ms': 16})
    sample(session, row, 'after_encode')
    state = row['after_encode']
    row['encode_native_delta'] = state['instructions'] - row['before_encode']['instructions']
    row['callback_native_delta'] = state['instructions'] - row['after_encode_tap']['instructions']
    dex_sample(session, row, 'after_encode')
    row['result'] = health(session, row, RESULT)
    row['stage'] = 'result_frame'
    row['result_frame'] = GATE['frame'](session, folder, PACKAGE, 'result')
    # 在下一次 native_state 使缓存失效前读取同一帧的位图范围，便于区分控件和实际绘制。
    drawing = session.call('observe', {'format': 'json', 'diff': False})
    row['result_frame']['images_ltrb'] = drawing['images']
    sample(session, row, 'after_result_frame')
    # 原生计数是进程累计量；若还加载了其他库，不能把增量归给单一编码库。
    if (state['abi'] != 'Arm64' or state['libraries'] != [LIBRARY] or state.get('missing_imports') != []
            or row['encode_native_delta'] <= 0):
        raise ValueError('no unambiguous ARM64 ZXing execution during encoding')
    if row['input_frame']['rgb_sha256'] == row['result_frame']['rgb_sha256']:
        raise ValueError('encoding did not change RGB pixels')
    row['stage'] = 'barcode_pixels'
    _, result = find(session, 'barcode')
    bounds = result['matches'][0]['bounds_xywh']
    rgb = GATE['decode_rgb']((folder / 'result.png').read_bytes())
    region = symbol_region(rgb, bounds)
    row['symbol_region'] = region
    if min(region['rows'], region['columns']) < 8:
        raise ValueError('no two-dimensional contrast in barcode view')
    row['stage'] = 'back'
    health(session, row, RESULT)
    sample(session, row, 'before_back')
    key = session.call('key', {'key': 'BACK'})
    row['key'] = key
    if key['key'] != 'BACK' or key['delivered'] is not True:
        raise ValueError('BACK not delivered')
    sample(session, row, 'after_back')
    if session.call('assert_finished')['finished'] is True:
        status = session.call('runtime_health')
        if status['session_id'] != row['session_id'] or status['running_package'] != PACKAGE:
            raise ValueError('session changed after BACK')
        row['interaction'] = 'finished'
    else:
        row['returned'] = health(session, row, ENCODER)
        row['after_frame'] = GATE['frame'](session, folder, PACKAGE, 'after-back')
        sample(session, row, 'after_back_frame')
        if row['after_frame']['rgb_sha256'] == row['result_frame']['rgb_sha256']:
            raise ValueError('BACK did not change RGB pixels')
        row['interaction'] = 'pixels_changed'
    row.update(stage='complete', passed=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--rd', type=Path, required=True)
    parser.add_argument('--apks', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    args = parser.parse_args()
    apk = args.apks.resolve() / (PACKAGE + '_180.apk')
    with apk.open('rb') as f:
        if hashlib.file_digest(f, 'sha256').hexdigest() != DIGEST:
            raise ValueError('Binary Eye SHA-256 mismatch')
    abis, arm64 = GATE['apk_libraries'](apk)
    if LIBRARY not in arm64:
        raise ValueError('missing packaged ARM64 ZXing library')
    folder = args.out.resolve() / PACKAGE
    folder.mkdir(parents=True, exist_ok=False)
    row = dict(package=PACKAGE, sha256=DIGEST, apk_abis=abis, apk_arm64_libraries=arm64,
               host=os.uname().machine, requested_abi='arm64-v8a', requested_sdk=34,
               stage='initialize', cold_launch=False, first_frame=None, interaction=None, passed=False)
    try:
        with closing(StdioSession(args.rd.resolve(), folder, apk.parent, 34,
                                  client='binaryeye-encode', abi='arm64-v8a')) as session:
            row['stage'] = 'install'
            try:
                exercise(session, apk, folder, row)
            except (RuntimeError, ValueError, ET.ParseError) as exc:
                row['error'] = str(exc)[:1200]
                # 回调可能在原生返回后才遇到未支持的 API；保留原错误，不重新启动进程。
                if row['cold_launch'] and session.proc.poll() is None:
                    try:
                        sample(session, row, 'at_failure')
                    except (RuntimeError, ValueError, BrokenPipeError) as diagnostic:
                        row['sample_error'] = str(diagnostic)[:300]
                    if 'after_encode' not in row.get('dex_methods_executed', {}):
                        try:
                            dex_sample(session, row, 'at_failure')
                        except (RuntimeError, ValueError, BrokenPipeError) as diagnostic:
                            row['coverage_error'] = str(diagnostic)[:300]
    finally:
        row['arm64_guest'] = GATE['arm64_evidence'](row)
        (folder / 'summary.json').write_text(json.dumps(row, indent=2) + '\n')
        print('MCP Binary Eye encode:', json.dumps(row), flush=True)
    if not row['arm64_guest']['complete']:
        raise SystemExit('Binary Eye encode evidence incomplete: ' + row['stage'])


if __name__ == '__main__':
    main()
