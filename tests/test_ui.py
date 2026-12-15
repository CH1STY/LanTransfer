"""Exercise the actual desktop controls against a live local server."""
from pathlib import Path
import socket
import tempfile
import time
import tkinter as tk
import unittest
from unittest.mock import patch

from app import App


class DesktopSmokeTest(unittest.TestCase):
    def test_share_connect_download_controls(self):
        try:
            app = App()
        except tk.TclError as error:
            self.skipTest('Desktop unavailable: ' + str(error))
        app.withdraw()
        def wait_until(predicate):
            deadline = time.monotonic() + 15
            while not predicate():
                app.update()
                if time.monotonic() > deadline:
                    self.fail('Desktop operation timed out: ' + app.download_status.get() + '; ' + app.share_status.get())
                time.sleep(0.02)
        try:
            with tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                source = root / 'hello.txt'
                source.write_text('A direct transfer from the desktop UI!', encoding='utf-8')
                destination = root / 'downloads'
                destination.mkdir()
                with socket.socket() as probe:
                    probe.bind(('127.0.0.1', 0))
                    port = probe.getsockname()[1]
                app.port.set(str(port))
                app.add_selections([str(source)])
                with patch('app.messagebox.showerror') as errors:
                    app.start_share()
                    wait_until(lambda: app.server is not None)
                    app.peer_code.set('http://127.0.0.1:%d#%s' % (port, app.server.token))
                    app.connect()
                    wait_until(lambda: not app.busy)
                    self.assertEqual(len(app.manifest), 1)
                    app.destination.set(str(destination))
                    app.download()
                    wait_until(lambda: not app.busy)
                    self.assertEqual((destination / source.name).read_bytes(), source.read_bytes())
                    self.assertTrue(app.download_status.get().startswith('Complete.'))
                    errors.assert_not_called()
                server = app.server
                app.stop_share()
                wait_until(lambda: not server.thread.is_alive())
        finally:
            app.close()


if __name__ == '__main__':
    unittest.main()
