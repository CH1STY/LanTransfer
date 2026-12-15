import hashlib
import json
import os
from pathlib import Path
import tempfile
import subprocess
import threading
import unittest
import urllib.error
import urllib.request

from transfer_core import (Cancelled, PeerClient, ShareServer, TransferError,
                           build_catalog, safe_parts)


class TransferTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.root = Path(self.temporary.name)
        self.source = self.root / 'Shared'
        self.source.mkdir()
        (self.source / 'nested').mkdir()
        self.payload = bytes(range(256)) * 10000
        (self.source / 'nested' / 'example.bin').write_bytes(self.payload)
        (self.source / 'empty.txt').write_bytes(b'')
        (self.source / '你好.txt').write_text('Hello, friend!', encoding='utf-8')
        self.destination = self.root / 'Received'
        self.destination.mkdir()
        self.catalog = build_catalog([self.source])
        self.server = ShareServer(self.catalog, 0, '127.0.0.1')
        self.server.start()
        self.base = 'http://127.0.0.1:%d' % self.server.port
        self.client = PeerClient(self.base + '#' + self.server.token)

    def tearDown(self):
        self.server.stop()
        self.temporary.cleanup()

    def binary_item(self):
        return next(item for item in self.client.files() if item['path'].endswith('example.bin'))

    def test_catalog_auth_and_no_source_path_leak(self):
        with self.assertRaises(urllib.error.HTTPError) as raised:
            urllib.request.urlopen(self.base + '/api/files')
        self.assertEqual(raised.exception.code, 401)
        raised.exception.close()
        files = self.client.files()
        self.assertEqual(len(files), 3)
        self.assertTrue(all(set(item) == {'id', 'path', 'size', 'sha256'} for item in files))
        with self.assertRaises(TransferError):
            PeerClient(self.base + '#wrong').files()
        for route in ['/api/files/unknown', '/api/files/../../Windows/win.ini', '/']:
            with self.assertRaises(TransferError):
                self.client.request(route)

    def test_end_to_end_and_existing_files(self):
        for item in self.client.files():
            target = self.client.download(item, self.destination)
            self.assertEqual(hashlib.sha256(target.read_bytes()).hexdigest(), item['sha256'])
            self.assertEqual(self.client.download(item, self.destination), target)
        target = self.destination / 'Shared' / 'nested' / 'example.bin'
        target.write_bytes(b'keep my local file')
        with self.assertRaises(TransferError):
            self.client.download(self.binary_item(), self.destination)
        self.assertEqual(target.read_bytes(), b'keep my local file')

    def test_pause_and_resume(self):
        item = self.binary_item()
        cancel = threading.Event()
        def progress(done, _total):
            if done >= 256 * 1024:
                cancel.set()
        with self.assertRaises(Cancelled):
            self.client.download(item, self.destination, cancel, progress)
        partial = list((self.destination / '.lan-transfer-cache').glob('*.part'))[0]
        offset = partial.stat().st_size
        self.assertGreater(offset, 0)
        self.assertLess(offset, len(self.payload))
        updates = []
        target = self.client.download(item, self.destination, progress=lambda done, total: updates.append(done))
        self.assertEqual(updates[0], offset)
        self.assertEqual(target.read_bytes(), self.payload)
        self.assertFalse(partial.exists())

    def test_range_and_changed_source(self):
        item = self.binary_item()
        with self.client.request('/api/files/' + item['id'], {'Range': 'bytes=100-199'}) as response:
            self.assertEqual(response.status, 206)
            self.assertEqual(response.read(), self.payload[100:200])
        for value in ('bytes=999999999-', 'bytes=-10', 'bytes=20-1', 'bytes=1-2,5-6'):
            with self.assertRaises(TransferError):
                self.client.request('/api/files/' + item['id'], {'Range': value})
        (self.source / 'nested' / 'example.bin').write_bytes(b'changed')
        with self.assertRaisesRegex(TransferError, 'changed'):
            self.client.download(item, self.destination)

    def test_corrupt_partial_is_removed(self):
        item = self.binary_item()
        cache = self.destination / '.lan-transfer-cache'
        cache.mkdir()
        partial = cache / (hashlib.sha256(item['path'].encode()).hexdigest() + '-' + item['sha256'] + '.part')
        partial.write_bytes(b'wrong prefix')
        with self.assertRaisesRegex(TransferError, 'Checksum failed'):
            self.client.download(item, self.destination)
        self.assertFalse(partial.exists())
        self.assertFalse((self.destination / item['path']).exists())
        self.assertEqual(self.client.download(item, self.destination).read_bytes(), self.payload)

    def test_reject_unsafe_paths_without_writing(self):
        item = self.binary_item()
        for name in ('../escape', '/absolute', 'C:/Windows/test', 'a\\b', 'a/../b',
                     'a//b', 'NUL.txt', 'a/COM1', 'a/file.', 'a/file ',
                     '.lan-transfer-cache/private', 'a/<b>', 'a/\x00b'):
            with self.subTest(name=name), self.assertRaises(TransferError):
                self.client.download(dict(item, path=name), self.destination)
        self.assertEqual(list(self.destination.iterdir()), [])

    def test_duplicate_names_are_rejected(self):
        other = self.root / 'other'
        other.mkdir()
        (other / 'empty.txt').write_bytes(b'other')
        with self.assertRaisesRegex(TransferError, 'Duplicate'):
            build_catalog([self.source / 'empty.txt', other / 'empty.txt'])

    def test_destination_symlink_cannot_escape(self):
        outside = self.root / 'outside'
        outside.mkdir()
        try:
            (self.destination / 'Shared').symlink_to(outside, target_is_directory=True)
        except OSError:
            if os.name != 'nt':
                self.skipTest('Creating symlinks is not permitted')
            environment = dict(os.environ, LAN_TEST_LINK=str(self.destination / 'Shared'), LAN_TEST_TARGET=str(outside))
            subprocess.run(['powershell', '-NoProfile', '-Command',
                            'New-Item -ItemType Junction -Path $env:LAN_TEST_LINK -Target $env:LAN_TEST_TARGET | Out-Null'],
                           env=environment, check=True, capture_output=True)
        with self.assertRaises(TransferError):
            self.client.download(self.binary_item(), self.destination)
        self.assertEqual(list(outside.iterdir()), [])


class ParsingTests(unittest.TestCase):
    def test_bad_codes(self):
        for code in ('', 'hello', 'http://host#token', 'https://host:80#token',
                     'http://host:bad#token', 'http://user:pass@host:80#token',
                     'http://host:80/api/files#token', 'http://host:80'):
            with self.subTest(code=code), self.assertRaises(TransferError):
                PeerClient(code)


if __name__ == '__main__':
    unittest.main()
