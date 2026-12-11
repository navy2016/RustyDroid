#!/usr/bin/env python3
"""Exercise compiled Android URLConnection bytecode through MCP and real sockets."""
import argparse
import base64
import hashlib
import http.server
import ipaddress
import json
import os
from pathlib import Path
import secrets
import selectors
import signal
import socket
import ssl
import subprocess
import threading
import time

PACKAGE = 'org.rustydroid.demo.network'
LOCAL = 'android.permission.ACCESS_LOCAL_NETWORK'


class ProbeServer(http.server.ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, host):
        super().__init__((host, 0), ProbeHandler)
        self.nonce = secrets.token_hex(16)
        self.records = []
        self.records_lock = threading.Lock()

    def observed(self):
        with self.records_lock:
            return list(self.records)


class ProbeHandler(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'

    def log_message(self, *_args):
        pass

    def do_GET(self):
        self.respond()

    def do_POST(self):
        self.respond()

    def respond(self):
        length = int(self.headers.get('Content-Length', '0'))
        if not 0 <= length <= 4096:
            self.send_error(413)
            return
        self.connection.settimeout(5)
        body = self.rfile.read(length).decode('utf-8')
        with self.server.records_lock:
            self.server.records.append({
                'method': self.command, 'path': self.path,
                'probe': self.headers.get('X-RustyDroid-Probe'), 'body': body,
            })
        if self.path == '/redirect':
            self.send_response(302)
            self.send_header('Location', '/chunked')
            self.send_header('Content-Length', '0')
            self.end_headers()
            return
        status = 404 if self.path == '/missing' else 200
        text = self.server.nonce + ('|' + body if self.command == 'POST' else '')
        data = text.encode()
        self.send_response(status)
        self.send_header('Content-Type', 'text/plain; charset=UTF-8')
        self.send_header('Connection', 'close')
        if self.path == '/chunked':
            self.send_header('Transfer-Encoding', 'chunked')
            self.end_headers()
            for part in (data[:7], data[7:]):
                self.wfile.write(f'{len(part):x}\r\n'.encode() + part + b'\r\n')
            self.wfile.write(b'0\r\n\r\n')
        else:
            self.send_header('Content-Length', str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        self.close_connection = True


class Session:
    def __init__(self, rd, folder, apks, sdk):
        folder.mkdir(parents=True, exist_ok=True)
        env = dict(os.environ, RD_SDK_INT=str(sdk), RD_SNAPSHOT='off', RD_JIT='off',
                   RD_MCP_SANDBOX=str(apks) + os.pathsep + str(folder))
        self.stderr = (folder / 'stderr.log').open('wb')
        self.transcript = (folder / 'transcript.jsonl').open('w')
        self.proc = subprocess.Popen([str(rd), 'mcp'], stdin=subprocess.PIPE,
                                     stdout=subprocess.PIPE, stderr=self.stderr,
                                     bufsize=0, env=env, start_new_session=True)
        self.selector = selectors.DefaultSelector()
        self.selector.register(self.proc.stdout, selectors.EVENT_READ)
        self.sequence = 0
        self.pending = b''
        try:
            self.rpc('initialize', {'protocolVersion': '2024-11-05', 'capabilities': {},
                                   'clientInfo': {'name': 'network-apk-gate', 'version': '1'}})
            self.rpc('notifications/initialized', notification=True)
        except Exception:
            self.close()
            raise

    def rpc(self, method, params=None, notification=False):
        request = {'jsonrpc': '2.0', 'method': method, 'params': params or {}}
        if not notification:
            self.sequence += 1
            request['id'] = self.sequence
        self.proc.stdin.write((json.dumps(request) + '\n').encode())
        if notification:
            return None
        deadline = time.monotonic() + 60
        while True:
            while b'\n' not in self.pending:
                remaining = deadline - time.monotonic()
                if remaining <= 0 or not self.selector.select(remaining):
                    raise RuntimeError(f'MCP timeout for {method}')
                chunk = os.read(self.proc.stdout.fileno(), 65536)
                if not chunk:
                    raise RuntimeError(f'MCP closed during {method}')
                self.pending += chunk
                if len(self.pending) > 16 * 1024 * 1024:
                    raise RuntimeError('MCP response exceeds limit')
            line, self.pending = self.pending.split(b'\n', 1)
            response = json.loads(line)
            if response.get('id') != self.sequence:
                continue
            self.transcript.write(json.dumps({'request': request, 'response': response}) + '\n')
            self.transcript.flush()
            if 'error' in response:
                raise RuntimeError(f'{method}: {response["error"]}')
            return response['result']

    def call(self, name, args=None):
        result = self.rpc('tools/call', {'name': name, 'arguments': args or {}})
        if result.get('isError'):
            raise RuntimeError(f'{name}: {result}')
        texts = [item['text'] for item in result.get('content', []) if item['type'] == 'text']
        if not texts:
            return result
        try:
            decoded = json.loads(texts[0])
        except json.JSONDecodeError:
            decoded = texts[0]
        if isinstance(decoded, dict) and decoded.get('ok') is False:
            raise RuntimeError(f'{name}: unsuccessful assertion {decoded}')
        return decoded

    def enter(self, field, text):
        found = self.call('find_views', {'resource_id': PACKAGE + ':id/' + field})
        if found['total'] != 1 or found['truncated']:
            raise RuntimeError(f'cannot find {field}: {found}')
        self.call('tap_view', {'resource_id': PACKAGE + ':id/' + field})
        self.call('type_text', {'text': text, 'replace': True})
        self.call('assert_text', {'resource_id': PACKAGE + ':id/' + field, 'expected': text})

    def fetch(self, endpoint, expected, method='GET', body=None):
        self.enter('endpoint', endpoint)
        if body is not None:
            self.enter('payload', body)
        result = self.call('tap_view', {'resource_id': PACKAGE + ':id/' + method.lower()})
        if not result.get('listener_acionado'):
            raise RuntimeError('network button did not execute its DEX listener')
        ready = self.call('wait_for_view', {'text': expected, 'timeout_ms': 1000, 'step_ms': 10})
        if not ready['condition_met']:
            raise RuntimeError(f'network result missing: expected {expected}, tree={self.call("ui_tree")}')
        self.call('assert_text', {'resource_id': PACKAGE + ':id/result', 'expected': expected})

    def close(self):
        try:
            os.killpg(self.proc.pid, signal.SIGTERM)
            self.proc.wait(timeout=5)
        except (ProcessLookupError, subprocess.TimeoutExpired):
            try:
                os.killpg(self.proc.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            self.proc.wait(timeout=5)
        self.selector.close()
        self.transcript.close()
        self.stderr.close()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--rd', required=True, type=Path)
    parser.add_argument('--apks', required=True, type=Path)
    parser.add_argument('--out', required=True, type=Path)
    args = parser.parse_args()
    rd, apks, out = args.rd.resolve(), args.apks.resolve(), args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    for variant in ('open', 'no-internet', 'strict'):
        if not (apks / f'network-{variant}.apk').is_file():
            raise RuntimeError(f'missing source-built {variant} APK')
    local_ip = socket.gethostbyname(socket.gethostname())
    ip = ipaddress.ip_address(local_ip)
    if not ip.is_private or ip.is_loopback:
        raise RuntimeError(f'local-permission test requires a private host interface, got {local_ip}')
    clear = ProbeServer('127.0.0.1')
    local = ProbeServer(local_ip)
    tls = ProbeServer('127.0.0.1')
    certificate = out / 'test-cert.pem'
    key = out / 'test-key.pem'
    subprocess.run(['openssl', 'req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '1',
                    '-subj', '/CN=localhost', '-addext', 'subjectAltName=IP:127.0.0.1',
                    '-keyout', str(key), '-out', str(certificate)], check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(certificate, key)
    tls.socket = context.wrap_socket(tls.socket, server_side=True)
    key.unlink()
    certificate.unlink()
    servers = [clear, local, tls]
    threads = [threading.Thread(target=server.serve_forever, daemon=True) for server in servers]
    for thread in threads:
        thread.start()
    base = f'http://127.0.0.1:{clear.server_port}'
    local_base = f'http://{local_ip}:{local.server_port}'
    tls_url = f'https://127.0.0.1:{tls.server_port}/secure'
    summary = {'success': False, 'kind': 'source-built project-owned APK, not third-party compatibility',
               'host': dict(os.uname()._asdict()) if hasattr(os.uname(), '_asdict') else list(os.uname()),
               'apk_sha256': {v: hashlib.sha256((apks / f'network-{v}.apk').read_bytes()).hexdigest()
                              for v in ('open', 'no-internet', 'strict')}, 'runs': []}
    try:
        for sdk in range(26, 38):
            session = Session(rd, out / f'api-{sdk}', apks, sdk)
            try:
                session.call('install', {'apk': str(apks / 'network-open.apk')})
                info = session.call('app_info')
                if info['package'] != PACKAGE or info['target_sdk'] != 37:
                    raise RuntimeError(f'wrong source APK: {info}')
                session.call('launch')
                reported = session.call('invoke', {'class': 'Lorg/rustydroid/demo/network/MainActivity;',
                                                   'method': 'runtimeSdk', 'sig': '()I', 'args': []})
                if reported['value'] != sdk:
                    raise RuntimeError(f'runtime SDK did not reach guest DEX: {reported}')
                session.fetch(base + '/get', 'HTTP 200 ' + clear.nonce)
                session.fetch(base + '/redirect', 'HTTP 200 ' + clear.nonce)
                body = secrets.token_hex(12)
                session.fetch(base + '/post', 'HTTP 200 ' + clear.nonce + '|' + body, 'POST', body)
                session.fetch(base + '/missing', 'HTTP 404 ' + clear.nonce)
                if sdk == 37:
                    before = len(local.observed())
                    session.fetch(local_base + '/local', 'ERROR java.net.SocketTimeoutException')
                    if len(local.observed()) != before:
                        raise RuntimeError('private request leaked before local grant')
                    session.call('permissions_grant', {'permission': LOCAL})
                    session.fetch(local_base + '/local', 'HTTP 200 ' + local.nonce)
                    session.call('permissions_revoke', {'permission': LOCAL})
                    session.fetch(local_base + '/local', 'ERROR java.net.SocketTimeoutException')
                    if len(local.observed()) != before + 1:
                        raise RuntimeError('private request leaked after permission revocation')
                    session.fetch(tls_url, 'ERROR javax.net.ssl.SSLHandshakeException')
                    if tls.observed():
                        raise RuntimeError('HTTP plaintext sent to an untrusted TLS peer')
                coverage = session.call('get_coverage')
                if coverage['methods_executed'] < 5:
                    raise RuntimeError(f'DEX execution not established: {coverage}')
                image = session.call('screenshot')
                png = base64.b64decode(next(c['data'] for c in image['content'] if c['type'] == 'image'))
                if not png.startswith(b'\x89PNG\r\n\x1a\n'):
                    raise RuntimeError('invalid headless screenshot')
                (out / f'api-{sdk}/frame.png').write_bytes(png)
                summary['runs'].append({'runtime_sdk': sdk, 'target_sdk': 37, 'success': True,
                                        'coverage': coverage, 'calls': session.sequence})
            finally:
                session.close()
        for variant, exception in [('no-internet', 'java.net.SocketException'), ('strict', 'java.io.IOException')]:
            session = Session(rd, out / variant, apks, 37)
            try:
                session.call('install', {'apk': str(apks / f'network-{variant}.apk')})
                session.call('launch')
                before = len(clear.observed())
                session.fetch(base + '/forbidden', 'ERROR ' + exception)
                if len(clear.observed()) != before:
                    raise RuntimeError(f'{variant} sent forbidden network traffic')
                summary['runs'].append({'variant': variant, 'success': True})
            finally:
                session.close()
        records = clear.observed()
        if len(records) != 12 * 5 or any(r['probe'] != 'dex' for r in records):
            raise RuntimeError(f'wrong server-observed request evidence: {records}')
        summary['success'] = True
    finally:
        for server in servers:
            server.shutdown()
            server.server_close()
        for thread in threads:
            thread.join(timeout=5)
        summary['requests'] = clear.observed()
        summary['private_requests'] = local.observed()
        summary['tls_plaintext_requests'] = tls.observed()
        (out / 'summary.json').write_text(json.dumps(summary, indent=2) + '\n')
    print(json.dumps({'success': summary['success'], 'runs': len(summary['runs']),
                      'requests': len(summary['requests']), 'out': str(out)}))


if __name__ == '__main__':
    main()
