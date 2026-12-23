#!/usr/bin/env python3
"""Rootless-first 专项验收：核验 rd mcp 与 JNI worker 权限及不可写输出目录反例。"""
import argparse
from contextlib import closing
import hashlib
import json
import os
from pathlib import Path
import runpy
import stat
import subprocess
import sys
import tempfile

from mcp_stdio import StdioSession


NETGUARD = runpy.run_path(str(Path(__file__).with_name('netguard-dialog-mcp.py')))
GATE = runpy.run_path(str(Path(__file__).with_name('real-apk-mcp.py')))
PACKAGE = NETGUARD['PACKAGE']
APK = NETGUARD['APK']
DIGEST = NETGUARD['DIGEST']


def parse_proc_status(text):
    fields = {}
    for line in text.splitlines():
        if ':' not in line:
            continue
        key, val = line.split(':', 1)
        fields[key.strip()] = val.strip()
    uid_parts = [int(x) for x in fields['Uid'].split()[:4]]
    gid_parts = [int(x) for x in fields['Gid'].split()[:4]]
    return {
        'name': fields.get('Name', ''),
        'state': fields.get('State', ''),
        'ppid': int(fields['PPid']),
        'ruid': uid_parts[0],
        'euid': uid_parts[1],
        'suid': uid_parts[2],
        'fsuid': uid_parts[3],
        'rgid': gid_parts[0],
        'egid': gid_parts[1],
        'cap_inh': fields['CapInh'],
        'cap_prm': fields['CapPrm'],
        'cap_eff': fields['CapEff'],
        'cap_bnd': fields.get('CapBnd', ''),
        'cap_amb': fields.get('CapAmb', ''),
    }


def read_proc_privileges(pid):
    proc_dir = Path('/proc') / str(pid)
    status_text = (proc_dir / 'status').read_text(encoding='utf-8', errors='replace')
    info = parse_proc_status(status_text)
    info['pid'] = pid
    try:
        raw_cmd = (proc_dir / 'cmdline').read_bytes()
        argv = [part.decode('utf-8', 'replace') for part in raw_cmd.split(b'\x00') if part]
        # 避免把内联 worker 源码写入摘要，仅保留可执行名与首个短参数。
        info['argv_preview'] = [arg[:80] for arg in argv[:2]]
    except OSError:
        info['argv_preview'] = []
    return info


def find_descendant_pids(root_pid):
    children = {}
    for entry in Path('/proc').iterdir():
        if not entry.name.isdigit():
            continue
        pid = int(entry.name)
        try:
            text = (entry / 'status').read_text(encoding='utf-8', errors='replace')
        except OSError:
            continue
        for line in text.splitlines():
            if line.startswith('PPid:'):
                ppid = int(line.split(':', 1)[1].strip())
                children.setdefault(ppid, []).append(pid)
                break
    found = []
    queue = list(children.get(root_pid, []))
    while queue:
        pid = queue.pop(0)
        found.append(pid)
        queue.extend(children.get(pid, []))
    return found


def assert_unprivileged(label, info):
    for key in ('ruid', 'euid', 'suid', 'fsuid'):
        if info[key] <= 0:
            raise ValueError(f'{label} must run with nonzero {key}, got {info[key]}')
    if int(info['cap_eff'], 16) != 0:
        raise ValueError(f'{label} must have empty CapEff, got {info["cap_eff"]}')


def check_writable_dir(path, label):
    if not path.is_dir() or not os.access(path, os.W_OK | os.X_OK):
        raise PermissionError(f'{label} is not writable: {path}')
    probe = path / f'.rootless-write-check-{os.getpid()}'
    probe.write_text('ok\n', encoding='utf-8')
    probe.unlink()


def run_positive(rd, apk, out_dir):
    if os.path.exists('/dev/kvm'):
        raise RuntimeError('/dev/kvm must not be present in Rootless-first gate')
    if os.geteuid() <= 0:
        raise RuntimeError(f'driver must run as non-root user, got euid={os.geteuid()}')
    tmp_dir = Path(tempfile.gettempdir())
    check_writable_dir(tmp_dir, 'temporary directory')
    out_dir.mkdir(parents=True, exist_ok=True)
    check_writable_dir(out_dir, 'output directory')

    folder = out_dir / PACKAGE
    folder.mkdir(parents=True, exist_ok=False)
    with apk.open('rb') as source:
        digest = hashlib.file_digest(source, 'sha256').hexdigest()
    if digest != DIGEST:
        raise ValueError('NetGuard SHA-256 mismatch')
    abis, arm64 = GATE['apk_libraries'](apk)
    row = dict(
        package=PACKAGE,
        sha256=digest,
        apk_abis=abis,
        apk_arm64_libraries=arm64,
        host=os.uname().machine,
        requested_sdk=34,
        requested_abi='arm64-v8a',
        dev_kvm_present=os.path.exists('/dev/kvm'),
        stage='install',
        cold_launch=False,
        interaction=None,
        passed=False,
    )

    with closing(StdioSession(rd, folder, apk.parent, 34,
                              client='rootless-gate', abi='arm64-v8a')) as session:
        try:
            # 在 NetGuard 冷启动加载 libnetguard.so 并保活 JNI worker 时分别采样双进程权限。
            installed = session.call('install', {'apk': str(apk)})
            info = session.call('app_info')
            if (installed['installed'] is not True or installed['package'] != PACKAGE
                    or info['package'] != PACKAGE or info['version_name'] != NETGUARD['VERSION']):
                raise ValueError('NetGuard identity mismatch')
            row.update(version=info['version_name'], target_sdk=info['target_sdk'], stage='launch')
            launched = session.call('launch', {'package': PACKAGE})
            if (launched['launched'] is not True or launched['warm'] is not False
                    or launched.get('snapshot') or launched['package'] != PACKAGE
                    or not launched['activity']):
                raise ValueError('expected a cold manifest launch')
            health = session.call('runtime_health')
            if (health['running'] is not True or health['running_package'] != PACKAGE
                    or health['finished'] is not False or health['fuel_used'] <= 0):
                raise ValueError('no live NetGuard activity with guest execution')
            row.update(cold_launch=True, activity=health['activity'],
                       fuel_used=health['fuel_used'], stage='privileges')
            NETGUARD['sample'](session, row, 'launch_native')

            rd_priv = read_proc_privileges(session.proc.pid)
            assert_unprivileged('rd mcp', rd_priv)
            descendants = [
                priv for pid in find_descendant_pids(session.proc.pid)
                for priv in (read_proc_privileges(pid),)
                if not priv.get('state', '').startswith('Z')
            ]
            if not descendants:
                raise ValueError('expected at least 1 live JNI worker child, found 0')
            for idx, worker_priv in enumerate(descendants):
                assert_unprivileged(f'jni_worker[{idx}]', worker_priv)
                if worker_priv['pid'] == rd_priv['pid']:
                    raise ValueError('JNI worker must be a separate process from rd mcp')
            row['processes'] = {
                'rd_mcp': rd_priv,
                'jni_worker': descendants[-1],
                'jni_workers': descendants,
            }

            row['stage'] = 'first_frame'
            row['first_frame'] = GATE['frame'](session, folder, PACKAGE, 'first')
            NETGUARD['sample'](session, row, 'after_first_frame')

            # 验证按钮尺寸、BACK 防护、点击 I disagree 并排空主线程结束应用。
            import xml.etree.ElementTree as ET
            row['stage'] = 'dialog_layout'
            nodes = list(ET.parse(folder / 'first.xml').iter('node'))
            disagree_nodes = [
                n for n in nodes
                if n.get('class') == 'android.widget.Button'
                and n.get('text') == NETGUARD['DISAGREE']
                and n.get('clickable') == 'true'
            ]
            agree_nodes = [
                n for n in nodes
                if n.get('class') == 'android.widget.Button'
                and n.get('text') == NETGUARD['AGREE']
                and n.get('clickable') == 'true'
            ]
            if len(disagree_nodes) != 1 or len(agree_nodes) != 1:
                raise ValueError('expected one I disagree and one I agree button')
            disagree_xywh = NETGUARD['assert_visible_in_viewport'](
                NETGUARD['DISAGREE'], disagree_nodes[0].get('bounds'))
            agree_xywh = NETGUARD['assert_visible_in_viewport'](
                NETGUARD['AGREE'], agree_nodes[0].get('bounds'))
            row['dialog_buttons'] = {
                NETGUARD['DISAGREE']: disagree_xywh,
                NETGUARD['AGREE']: agree_xywh,
            }

            row['stage'] = 'back_guard'
            NETGUARD['sample'](session, row, 'before_back')
            key = session.call('key', {'key': 'BACK'})
            row['key'] = key
            if key['key'] != 'BACK' or key['delivered'] is not True:
                raise ValueError('BACK not delivered to dialog')
            NETGUARD['sample'](session, row, 'after_back')
            if session.call('assert_finished')['finished'] is not False:
                raise ValueError('non-cancelable EULA dialog unexpectedly finished on BACK')

            row['stage'] = 'disagree'
            selector = {
                'class': 'android.widget.Button',
                'text': NETGUARD['DISAGREE'],
                'clickable': True,
                'enabled': True,
            }
            matches = session.call('find_views', selector)
            if matches['truncated'] or matches['total'] != 1:
                raise ValueError('expected one clickable I disagree button')
            if matches['matches'][0]['bounds_xywh'] != disagree_xywh:
                raise ValueError('I disagree bounds changed after BACK')
            tap = session.call('tap_view', dict(selector, expected_token=matches['tree_token']))
            row['tap'] = tap
            if tap['listener_acionado'] is not True or tap['target']['text'] != NETGUARD['DISAGREE']:
                raise ValueError('I disagree click listener did not run')
            row['disagree_wait'] = session.call('wait', {'ms': 16})
            if session.call('assert_finished')['finished'] is not True:
                raise ValueError('tapping I disagree did not finish ActivityMain')
            NETGUARD['sample'](session, row, 'after_disagree')
            row.update(interaction='finished', stage='complete', passed=True)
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
    return row


def run_negative_unwritable(rd, apk, unwritable_dir=None):
    created_tmp = None
    try:
        if unwritable_dir is None:
            created_tmp = Path(tempfile.mkdtemp(prefix='rootless-neg-'))
            target = created_tmp / 'readonly-out'
            target.mkdir(mode=0o755)
            os.chmod(target, stat.S_IRUSR | stat.S_IXUSR | stat.S_IRGRP | stat.S_IXGRP | stat.S_IROTH | stat.S_IXOTH)
            parent_snapshot = sorted(p.name for p in created_tmp.iterdir())
        else:
            target = unwritable_dir
            parent_snapshot = None

        before_entries = sorted(p.name for p in target.iterdir())
        proc = subprocess.run(
            [
                sys.executable,
                str(Path(__file__).resolve()),
                '--rd', str(rd),
                '--apks', str(apk.parent),
                '--out', str(target),
                '--positive-only',
            ],
            capture_output=True,
            text=True,
            timeout=60,
        )
        after_entries = sorted(p.name for p in target.iterdir())
        if proc.returncode == 0:
            raise RuntimeError('negative test unexpectedly succeeded on unwritable output directory')
        if before_entries != after_entries:
            raise RuntimeError(f'unwritable directory was modified: {before_entries} -> {after_entries}')
        if created_tmp is not None:
            after_parent = sorted(p.name for p in created_tmp.iterdir())
            if parent_snapshot != after_parent:
                raise RuntimeError(f'fallback write occurred in parent directory: {parent_snapshot} -> {after_parent}')
        stderr_tail = (proc.stderr or proc.stdout).strip()[-400:]
        if not any(tok in stderr_tail for tok in ('PermissionError', 'Permission denied', 'Read-only file system', 'not writable')):
            raise RuntimeError(f'unexpected failure reason for unwritable output: {stderr_tail}')
        return {
            'passed': True,
            'exit_code': proc.returncode,
            'target_unchanged': True,
            'parent_unchanged': True if created_tmp is not None else None,
            'error_excerpt': stderr_tail,
        }
    finally:
        if created_tmp is not None:
            target = created_tmp / 'readonly-out'
            if target.exists():
                os.chmod(target, 0o700)
                target.rmdir()
            created_tmp.rmdir()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--rd', type=Path, required=True)
    parser.add_argument('--apks', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--unwritable-out', type=Path, default=None)
    parser.add_argument('--positive-only', action='store_true')
    args = parser.parse_args()

    rd = args.rd.resolve()
    apk = args.apks.resolve() / APK
    out_dir = args.out.resolve()

    positive = run_positive(rd, apk, out_dir)
    if args.positive_only:
        return

    negative = run_negative_unwritable(rd, apk, args.unwritable_out.resolve() if args.unwritable_out else None)
    report = {
        'host': os.uname().machine,
        'driver': read_proc_privileges(os.getpid()),
        'dev_kvm_present': os.path.exists('/dev/kvm'),
        'positive': positive,
        'negative_unwritable_out': negative,
        'passed': bool(positive.get('passed') and negative.get('passed')),
    }
    (out_dir / 'rootless-summary.json').write_text(json.dumps(report, indent=2) + '\n')
    print('MCP Rootless gate:', json.dumps(report), flush=True)
    if not report['passed']:
        sys.exit(1)


if __name__ == '__main__':
    main()
