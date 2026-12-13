"""Bounded stdio client for APK smoke tests, one fresh rd process per session."""
import json
import os
import selectors
import signal
import subprocess
import time


class StdioSession:
    def __init__(self, rd, folder, apks, sdk, *, client, abi=None):
        folder.mkdir(parents=True, exist_ok=True)
        env = dict(os.environ, RD_SDK_INT=str(sdk), RD_SNAPSHOT='off', RD_JIT='off',
                   RD_MCP_SANDBOX=str(apks) + os.pathsep + str(folder))
        if abi is not None:
            env['RD_NATIVE_ABI'] = abi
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
                                    'clientInfo': {'name': client, 'version': '1'}})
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
        texts = [item['text'] for item in result.get('content', []) if item['type'] == 'text']
        if result.get('isError'):
            raise RuntimeError(f'{name}: {texts}')
        if not texts:
            return result
        try:
            decoded = json.loads(texts[0])
        except json.JSONDecodeError:
            decoded = texts[0]
        if isinstance(decoded, dict) and decoded.get('ok') is False:
            raise RuntimeError(f'{name}: unsuccessful assertion {decoded}')
        return decoded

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
        self.proc.stdin.close()
        self.proc.stdout.close()
        self.transcript.close()
        self.stderr.close()
