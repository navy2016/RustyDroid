#!/usr/bin/env python3
"""Reject modified/text-incompatible bundles and mismatched ABI without fallback."""
import argparse, hashlib, json, os, subprocess, zipfile
from pathlib import Path

parser = argparse.ArgumentParser()
parser.add_argument('--rd', type=Path, required=True)
parser.add_argument('--apk', type=Path, required=True)
parser.add_argument('--forced-abi', default='x86_64')
parser.add_argument('--out', type=Path, required=True)
args = parser.parse_args()
args.rd = args.rd.resolve()
args.apk = args.apk.resolve()
args.out = args.out.resolve()
args.out.mkdir(parents=True, exist_ok=True)

invalid_bundle = args.out / 'react-native-invalid-source.apk'
with zipfile.ZipFile(args.apk) as original, zipfile.ZipFile(invalid_bundle, 'w', compression=zipfile.ZIP_DEFLATED) as broken:
    for entry in original.infolist():
        data = original.read(entry.filename)
        if entry.filename == 'assets/index.android.bundle':
            data = b'while(true){}'
        broken.writestr(entry, data)

def run(name, fixture, abi=None, expected=None, expected_cause=None):
    env = dict(os.environ)
    env.pop('RD_NATIVE_ABI', None)
    if abi:
        env['RD_NATIVE_ABI'] = abi
    result = subprocess.run(
        [str(args.rd), 'engine', 'run', 'react-native', str(fixture.resolve()), '--json'],
        env=env, capture_output=True, text=True, timeout=60,
    )
    (args.out / f'{name}.stdout').write_text(result.stdout)
    (args.out / f'{name}.stderr').write_text(result.stderr)
    try:
        error = json.loads(result.stderr)
    except json.JSONDecodeError as exc:
        raise AssertionError((name, 'typed JSON error required', result.stderr)) from exc
    assert result.returncode != 0, (name, 'negative fixture must fail', result.stdout)
    assert not result.stdout.strip(), (name, 'no fallback/success stdout', result.stdout)
    assert error.get('code'), (name, 'typed error code required', error)
    if expected:
        assert error['code'] == expected, (name, expected, error)
    if expected_cause:
        assert expected_cause in error.get('cause', ''), (name, expected_cause, error)
    assert any(token in (error.get('cause', '') + ' ' + error['code']).lower()
               for token in ('bundle', 'source', 'abi', 'native', 'librdcalc')), (name, error)
    return {
        'name': name,
        'success': True,
        'apk_sha256': hashlib.sha256(fixture.read_bytes()).hexdigest(),
        'exit_code': result.returncode,
        'typed_error': error,
        'success_stdout_absent': True,
    }

cases = [
    run('modified-source-bundle', invalid_bundle, expected='JS_BUNDLE_REJECTED'),
    run(
        'forced-non-arm64-abi', args.apk, abi=args.forced_abi,
        expected='JAVA_EXCEPTION',
        expected_cause='ARM64-only React Native demo',
    ),
]
summary = {'success': all(case['success'] for case in cases), 'negative_cases': cases}
(args.out / 'summary.json').write_text(json.dumps(summary, indent=2) + '\n')
print(json.dumps(summary, indent=2))
