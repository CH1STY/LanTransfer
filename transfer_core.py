"""LAN file transfer protocol. Standard library only; Python 3.9+."""
import hashlib
import hmac
import http.server
import json
import os
from pathlib import Path, PurePosixPath
import re
import secrets
import socket
import threading
import urllib.error
import urllib.parse
import urllib.request
import uuid

CHUNK = 1024 * 1024
MAX_MANIFEST = 16 * 1024 * 1024


class TransferError(Exception):
    pass


class Cancelled(TransferError):
    pass


def checksum(path, cancel=None):
    digest = hashlib.sha256()
    with open(path, 'rb') as source:
        while True:
            if cancel and cancel.is_set():
                raise Cancelled('Cancelled')
            data = source.read(CHUNK)
            if not data:
                break
            digest.update(data)
    return digest.hexdigest()


def signature(path):
    stat = path.stat()
    return stat.st_size, stat.st_mtime_ns


def build_catalog(selections, progress=None, cancel=None):
    """Snapshot an explicit allowlist; never expose arbitrary filesystem paths."""
    catalog = {}
    names = set()
    seen = set()
    for selection in selections:
        selected = Path(selection)
        if selected.is_symlink():
            raise TransferError('Symbolic links cannot be shared: ' + str(selected))
        root = selected.resolve(strict=True)
        if not root.is_file() and not root.is_dir():
            raise TransferError('Not a regular file or folder: ' + str(root))
        candidates = [root] if root.is_file() else sorted(root.rglob('*'))
        for candidate in candidates:
            if cancel and cancel.is_set():
                raise Cancelled('Cancelled')
            if candidate.is_symlink() or not candidate.is_file():
                continue
            path = candidate.resolve(strict=True)
            if root.is_dir():
                try:
                    path.relative_to(root)
                except ValueError:
                    continue
            if path in seen:
                continue
            seen.add(path)
            relative = root.name if root.is_file() else root.name + '/' + candidate.relative_to(root).as_posix()
            safe_parts(relative)
            if relative.casefold() in names:
                raise TransferError('Duplicate shared path: ' + relative + '. Rename one of the selected folders/files.')
            names.add(relative.casefold())
            if progress:
                progress('Preparing ' + relative)
            before = signature(path)
            digest = checksum(path, cancel)
            if signature(path) != before:
                raise TransferError('File changed while preparing: ' + str(path))
            file_id = uuid.uuid4().hex
            catalog[file_id] = {'id': file_id, 'path': relative, 'size': before[0],
                                'sha256': digest, '_source': path, '_signature': before}
    if not catalog:
        raise TransferError('Select at least one non-empty folder or file. Empty folders are not transferred.')
    return catalog


class ShareServer:
    def __init__(self, catalog, port=8765, host='0.0.0.0', token=None):
        self.catalog = catalog
        self.token = token or secrets.token_urlsafe(24)
        self.active = threading.Event()
        owner = self

        class Handler(http.server.BaseHTTPRequestHandler):
            protocol_version = 'HTTP/1.1'

            def log_message(self, *_args):
                pass

            def reply(self, status, body=b'', headers=None):
                self.send_response(status)
                self.send_header('Content-Length', str(len(body)))
                self.send_header('Cache-Control', 'no-store')
                for key, value in (headers or {}).items():
                    self.send_header(key, value)
                self.end_headers()
                if body:
                    self.wfile.write(body)

            def do_GET(self):
                if not owner.active.is_set():
                    self.reply(503, b'Sharing stopped')
                    self.close_connection = True
                    return
                supplied = self.headers.get('Authorization', '')
                if not hmac.compare_digest(supplied.encode(), ('Bearer ' + owner.token).encode()):
                    self.reply(401, b'Invalid connection code')
                    return
                route = urllib.parse.urlsplit(self.path).path
                if route == '/api/files':
                    files = [{key: value for key, value in item.items() if not key.startswith('_')}
                             for item in owner.catalog.values()]
                    self.reply(200, json.dumps({'version': 1, 'files': files}).encode(),
                               {'Content-Type': 'application/json'})
                    return
                if not route.startswith('/api/files/'):
                    self.reply(404)
                    return
                item = owner.catalog.get(route[len('/api/files/'):])
                if not item:
                    self.reply(404)
                    return
                try:
                    if signature(item['_source']) != item['_signature']:
                        self.reply(409, b'File changed. Restart sharing to refresh the file list.')
                        return
                    source = open(item['_source'], 'rb')
                except OSError:
                    self.reply(410, b'File is no longer available')
                    return
                with source:
                    size = item['size']
                    start, end, status = 0, size - 1, 200
                    requested_range = self.headers.get('Range')
                    if requested_range:
                        match = re.fullmatch(r'bytes=(\d+)-(\d*)', requested_range)
                        if not match:
                            self.reply(416, headers={'Content-Range': 'bytes */' + str(size)})
                            return
                        start = int(match.group(1))
                        end = min(int(match.group(2)), size - 1) if match.group(2) else size - 1
                        if start >= size or start > end:
                            self.reply(416, headers={'Content-Range': 'bytes */' + str(size)})
                            return
                        status = 206
                    self.send_response(status)
                    self.send_header('Content-Type', 'application/octet-stream')
                    self.send_header('Content-Length', str(max(0, end - start + 1)))
                    self.send_header('Accept-Ranges', 'bytes')
                    self.send_header('Cache-Control', 'no-store')
                    if status == 206:
                        self.send_header('Content-Range', 'bytes %d-%d/%d' % (start, end, size))
                    self.end_headers()
                    source.seek(start)
                    remaining = end - start + 1
                    try:
                        while remaining > 0:
                            if not owner.active.is_set():
                                self.close_connection = True
                                break
                            data = source.read(min(CHUNK, remaining))
                            if not data:
                                self.close_connection = True
                                break
                            self.wfile.write(data)
                            remaining -= len(data)
                    except (ConnectionError, OSError):
                        self.close_connection = True

        class Server(http.server.ThreadingHTTPServer):
            daemon_threads = True

        self.httpd = Server((host, port), Handler)
        self.port = self.httpd.server_address[1]
        self.thread = None

    def start(self):
        self.active.set()
        self.thread = threading.Thread(target=self.httpd.serve_forever, daemon=True)
        self.thread.start()

    def stop(self):
        self.active.clear()
        if self.thread:
            self.httpd.shutdown()
        self.httpd.server_close()


def local_addresses():
    addresses = set()
    try:
        for item in socket.getaddrinfo(socket.gethostname(), None, socket.AF_INET):
            address = item[4][0]
            if not address.startswith('127.'):
                addresses.add(address)
    except OSError:
        pass
    return sorted(addresses) or ['127.0.0.1']


class PeerClient:
    def __init__(self, connection_code):
        parts = urllib.parse.urlsplit(connection_code.strip())
        try:
            valid = (parts.scheme == 'http' and parts.hostname and parts.port
                     and parts.fragment and not parts.username and not parts.password
                     and parts.path in ('', '/') and not parts.query)
        except ValueError:
            valid = False
        if not valid:
            raise TransferError('Paste the full connection code: http://IP:PORT#TOKEN')
        self.base = urllib.parse.urlunsplit(('http', parts.netloc, '', '', ''))
        self.token = parts.fragment
        # A peer connection must not follow a redirect or use a system HTTP proxy.
        class NoRedirect(urllib.request.HTTPRedirectHandler):
            def redirect_request(self, *_args, **_kwargs):
                return None
        self.opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())

    def request(self, route, headers=None):
        request_headers = {'Authorization': 'Bearer ' + self.token}
        request_headers.update(headers or {})
        request = urllib.request.Request(self.base + route, headers=request_headers)
        try:
            return self.opener.open(request, timeout=15)
        except urllib.error.HTTPError as error:
            messages = {401: 'Connection code rejected. Copy the current code from the sender.',
                        409: 'The sender changed this file. Ask them to restart sharing.',
                        410: 'The sender removed this file.'}
            error.close()
            raise TransferError(messages.get(error.code, 'Peer returned HTTP ' + str(error.code))) from error
        except urllib.error.URLError as error:
            raise TransferError('Cannot reach the sender. Check the IP, port, Wi-Fi and Windows Firewall. ' + str(error.reason)) from error

    def files(self):
        with self.request('/api/files') as response:
            data = response.read(MAX_MANIFEST + 1)
        if len(data) > MAX_MANIFEST:
            raise TransferError('The file list is too large.')
        try:
            manifest = json.loads(data)
            if manifest['version'] != 1 or not isinstance(manifest['files'], list):
                raise ValueError()
            seen = set()
            for item in manifest['files']:
                if (not re.fullmatch(r'[a-f0-9]{32}', item['id'])
                        or not re.fullmatch(r'[a-f0-9]{64}', item['sha256'])
                        or type(item['size']) is not int or item['size'] < 0):
                    raise ValueError()
                safe_parts(item['path'])
                if item['path'].casefold() in seen:
                    raise ValueError()
                seen.add(item['path'].casefold())
            return manifest['files']
        except (KeyError, TypeError, ValueError) as error:
            raise TransferError('The sender returned an invalid file list.') from error

    def download(self, item, destination, cancel=None, progress=None):
        parts = safe_parts(item['path'])
        root = Path(destination).resolve(strict=True)
        if not root.is_dir():
            raise TransferError('Choose a destination folder.')
        target = root.joinpath(*parts)
        ensure_inside(target, root)
        target.parent.mkdir(parents=True, exist_ok=True)
        ensure_inside(target, root)
        if target.exists():
            if target.is_file() and target.stat().st_size == item['size'] and checksum(target, cancel) == item['sha256']:
                if progress:
                    progress(item['size'], item['size'])
                return target
            raise TransferError('A different file already exists: ' + str(target) + '. Choose another destination or rename it.')
        # A dedicated cache avoids collisions with real shared files named *.part.
        cache = root / '.lan-transfer-cache'
        ensure_inside(cache, root)
        cache.mkdir(exist_ok=True)
        ensure_inside(cache, root)
        partial = cache / (hashlib.sha256(item['path'].encode()).hexdigest() + '-' + item['sha256'] + '.part')
        ensure_inside(partial, root)
        offset = partial.stat().st_size if partial.exists() else 0
        if offset > item['size']:
            partial.unlink()
            offset = 0
        if cancel and cancel.is_set():
            raise Cancelled('Paused. Press Download to resume.')
        if progress:
            progress(offset, item['size'])
        if offset < item['size'] or not partial.exists():
            headers = {'Range': 'bytes=%d-' % offset} if offset else {}
            with self.request('/api/files/' + item['id'], headers) as response:
                if offset:
                    expected = 'bytes %d-%d/%d' % (offset, item['size'] - 1, item['size'])
                    if response.status != 206 or response.headers.get('Content-Range') != expected:
                        raise TransferError('Sender did not accept the resume offset.')
                elif response.status != 200:
                    raise TransferError('Unexpected transfer response.')
                if int(response.headers.get('Content-Length', '-1')) != item['size'] - offset:
                    raise TransferError('Unexpected transfer size.')
                with open(partial, 'ab' if offset else 'wb') as output:
                    while offset < item['size']:
                        if cancel and cancel.is_set():
                            raise Cancelled('Paused. Press Download to resume.')
                        data = response.read(min(256 * 1024, item['size'] - offset))
                        if not data:
                            raise TransferError('Connection ended early. Press Download to resume.')
                        output.write(data)
                        offset += len(data)
                        if progress:
                            progress(offset, item['size'])
        if checksum(partial, cancel) != item['sha256']:
            partial.unlink()
            raise TransferError('Checksum failed. The partial file was removed; download again.')
        # Use exclusive creation so an existing destination is never overwritten.
        ensure_inside(target, root)
        try:
            os.link(partial, target)
        except FileExistsError:
            raise TransferError('Destination file appeared during transfer: ' + str(target))
        except OSError:
            # Filesystems without hard links: exclusive copy, retaining the resume cache on failure.
            import shutil
            with open(target, 'xb') as output:
                try:
                    with open(partial, 'rb') as source:
                        shutil.copyfileobj(source, output, CHUNK)
                except BaseException:
                    output.close()
                    target.unlink()
                    raise
        partial.unlink()
        return target


def safe_parts(name):
    if not isinstance(name, str) or not name or '\\' in name or '\x00' in name:
        raise TransferError('Unsafe shared path.')
    parts = name.split('/')
    reserved = {'CON', 'PRN', 'AUX', 'NUL'} | {'COM%d' % n for n in range(1, 10)} | {'LPT%d' % n for n in range(1, 10)}
    if PurePosixPath(name).is_absolute() or any(
            not part or part in ('.', '..') or part[-1:] in (' ', '.')
            or any(ord(c) < 32 or c in '<>:"|?*' for c in part)
            or part.split('.')[0].upper() in reserved
            or part.casefold() == '.lan-transfer-cache' for part in parts):
        raise TransferError('Unsafe or unsupported shared path: ' + name)
    return parts


def ensure_inside(path, root):
    try:
        path.resolve().relative_to(root)
    except ValueError:
        raise TransferError('Destination contains a link outside the selected folder.')
