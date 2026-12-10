#!/usr/bin/env python3
"""Run the source-bundle, bridge, JNI, and UI proof through real MCP tools."""
import argparse, hashlib, json, os, selectors, signal, subprocess, time
from pathlib import Path

p = argparse.ArgumentParser()
p.add_argument('--rd', type=Path, required=True)
p.add_argument('--apk', type=Path, required=True)
p.add_argument('--out', type=Path, required=True)
a = p.parse_args()
a.rd = a.rd.resolve()
a.apk = a.apk.resolve()
a.out = a.out.resolve()
a.out.mkdir(parents=True, exist_ok=True)
package = 'org.rustydroid.demo.reactnative'
activity = 'Lorg/rustydroid/nativeworkbench/MainActivity;'

def digest(tag, left, right):
    value = 2166136261 ^ tag
    for number in (left, right):
        for shift in range(4):
            value = ((value ^ ((number >> (8 * shift)) & 255)) * 16777619) & 0xffffffff
    return value & 0x7fffffff

env = dict(os.environ)
env.pop('RD_NATIVE_ABI', None)
env.pop('RD_JS_WORKER', None)
env['RD_MCP_SANDBOX'] = str(a.apk.parent) + os.pathsep + str(a.out)
env['RD_JIT'] = 'off'
proc = subprocess.Popen([str(a.rd), 'mcp'], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                        stderr=(a.out / 'stderr.log').open('wb'), bufsize=0, env=env,
                        start_new_session=True)
selector = selectors.DefaultSelector()
selector.register(proc.stdout, selectors.EVENT_READ)
pending = b''
sequence = 0
transcript = (a.out / 'transcript.jsonl').open('w')

def rpc(method, params=None, notification=False):
    global pending, sequence
    request = {'jsonrpc': '2.0', 'method': method, 'params': params or {}}
    if not notification:
        sequence += 1
        request['id'] = sequence
    proc.stdin.write((json.dumps(request) + '\n').encode())
    if notification:
        transcript.write(json.dumps({'request': request, 'notification': True}) + '\n')
        transcript.flush()
        return None
    deadline = time.monotonic() + 180
    while True:
        while b'\n' not in pending:
            remaining = deadline - time.monotonic()
            if remaining <= 0 or not selector.select(remaining):
                raise RuntimeError(f'MCP timeout: {method}')
            chunk = os.read(proc.stdout.fileno(), 65536)
            if not chunk:
                raise RuntimeError(f'MCP exited: {proc.poll()}')
            pending += chunk
        line, pending = pending.split(b'\n', 1)
        response = json.loads(line)
        if response.get('id') == sequence:
            transcript.write(json.dumps({'request': request, 'response': response}) + '\n')
            transcript.flush()
            return response

def call(name, args=None):
    response = rpc('tools/call', {'name': name, 'arguments': args or {}})
    if 'error' in response:
        raise RuntimeError(f'{name}: JSON-RPC error: {response["error"]}')
    result = response['result']
    texts = [item['text'] for item in result.get('content', []) if item['type'] == 'text']
    if result.get('isError'):
        raise RuntimeError(f'{name}: {texts}')
    if not texts:
        return None
    try:
        return json.loads(texts[0])
    except json.JSONDecodeError:
        return texts[0]

summary = {
    'apk': a.apk.name,
    'apk_sha256': hashlib.sha256(a.apk.read_bytes()).hexdigest(),
    'abi_override': None,
    'success': False,
}
try:
    initialized = rpc('initialize', {
        'protocolVersion': '2024-11-05', 'capabilities': {},
        'clientInfo': {'name': 'react-native-arm64-gate', 'version': '1'},
    })
    if 'result' not in initialized:
        raise RuntimeError(f'initialize failed: {initialized}')
    rpc('notifications/initialized', notification=True)
    tools = rpc('tools/list')['result']['tools']
    if len(tools) != 52:
        raise RuntimeError(f'expected 52 registered MCP tools, got {len(tools)}')
    call('install', {'apk': str(a.apk)})
    info = call('app_info')
    if info['package'] != package or info['target_sdk'] != 37:
        raise RuntimeError(f'unexpected package or target SDK: {info}')
    adapters = {item['id'] for item in info['engines']['engines']
                if item['registry_adapter_status'] == 'AVAILABLE_BOUNDED'}
    if 'react-native' not in adapters:
        raise RuntimeError(f'react-native adapter is unavailable: {adapters}')
    call('launch', {'engine': 'react-native'})
    native = call('native_state')
    js = native.get('react_native', {})
    expected = f'Result: {digest(1, 5, 0)}'
    if native.get('selected_engine') != 'react-native':
        raise RuntimeError(f'unexpected engine selection: {native}')
    if native.get('abi') != 'Arm64' or native.get('instructions', 0) <= 0:
        raise RuntimeError(f'AArch64 guest did not execute: {native}')
    if native.get('missing_imports'):
        raise RuntimeError(f'unresolved ARM64 imports: {native["missing_imports"]}')
    if js.get('js_instructions_used', 0) <= 0 or js.get('host_calls') != 1:
        raise RuntimeError(f'Boa bridge evidence is incomplete: {js}')
    if js.get('last', {}).get('value') != 5:
        raise RuntimeError(f'Boa host call returned the wrong value: {js}')
    observed = call('assert_text', {'resource_id': package + ':id/result', 'expected': expected})
    logs = call('logs')
    log_text = logs.get('logs', '') if isinstance(logs, dict) else logs
    if not isinstance(log_text, str) or 'Native result=' not in log_text:
        raise RuntimeError(f'JNI demo result log missing: {logs}')
    if js.get('evaluations') != 1:
        raise RuntimeError(f'Activity did not invoke the bundle bridge exactly once: {js}')
    summary.update(success=True, engine='react-native', expected_ui=expected,
                   js_instructions=js['js_instructions_used'], host_calls=js['host_calls'],
                   native_abi=native['abi'], native_instructions=native['instructions'],
                   missing_imports=native['missing_imports'], limitations=js['limitations'],
                   tool_count=len(tools), final_report={'native': native, 'ui_assertion': observed})
finally:
    summary['calls_recorded'] = sequence
    transcript.close()
    try:
        os.killpg(proc.pid, signal.SIGTERM)
        proc.wait(timeout=5)
    except (ProcessLookupError, subprocess.TimeoutExpired):
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
    (a.out / 'summary.json').write_text(json.dumps(summary, indent=2) + '\n')
print(json.dumps(summary, indent=2))
