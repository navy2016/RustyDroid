#!/usr/bin/env python3
"""Create deterministic localhost-only test CA data for the APK gate.
The public signing seed is fixture data, never production trust or a system root.
"""
import argparse
import hashlib
from pathlib import Path
import subprocess
import tempfile

TEST_PRIVATE_KEY = bytes.fromhex('302e020100300506032b657004220420') + hashlib.sha256(
    b'RustyDroid network fixture CA only; public test key v1'
).digest()


def run(*command, input=None):
    subprocess.run(command, input=input, check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--ca', type=Path, required=True)
    parser.add_argument('--issuer-cert', type=Path)
    parser.add_argument('--server-cert', type=Path)
    parser.add_argument('--server-key', type=Path)
    args = parser.parse_args()
    if bool(args.server_cert) != bool(args.server_key):
        parser.error('--server-cert and --server-key must be used together')
    args.ca.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='rd-network-test-ca-') as temporary:
        root = Path(temporary)
        ca_key = root / 'ca-key.pem'
        run('openssl', 'pkey', '-inform', 'DER', '-out', str(ca_key), input=TEST_PRIVATE_KEY)
        if not args.issuer_cert:
            run('openssl', 'req', '-new', '-x509', '-key', str(ca_key), '-days', '3',
                '-set_serial', '1', '-subj', '/CN=RustyDroid Public Test CA',
                '-addext', 'basicConstraints=critical,CA:TRUE',
                '-addext', 'keyUsage=critical,keyCertSign,cRLSign', '-out', str(args.ca))
        if args.server_cert:
            args.server_cert.parent.mkdir(parents=True, exist_ok=True)
            args.server_key.parent.mkdir(parents=True, exist_ok=True)
            request = root / 'server.csr'
            extensions = root / 'server.ext'
            extensions.write_text('basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=serverAuth\nsubjectAltName=IP:127.0.0.1\n')
            run('openssl', 'req', '-new', '-newkey', 'ed25519', '-nodes', '-subj', '/CN=localhost',
                '-keyout', str(args.server_key), '-out', str(request))
            run('openssl', 'x509', '-req', '-in', str(request), '-CA',
                str(args.issuer_cert or args.ca), '-CAkey', str(ca_key), '-set_serial', '2', '-days', '2', '-extfile', str(extensions),
                '-out', str(args.server_cert))


if __name__ == '__main__':
    main()
