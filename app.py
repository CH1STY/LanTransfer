"""Launch with python app.py. Both peers use this same application."""
import queue
import os
from pathlib import Path
import threading
import time
import tkinter as tk
from tkinter import filedialog, messagebox, ttk

from transfer_core import Cancelled, PeerClient, ShareServer, build_catalog, local_addresses
from ui_shell import TransferWindow


def size_label(value):
    for unit in ('B', 'KB', 'MB', 'GB', 'TB'):
        if value < 1024 or unit == 'TB':
            return ('%.1f %s' % (value, unit)) if unit != 'B' else '%d B' % value
        value /= 1024


class App(TransferWindow):
    def add_files(self):
        self.add_selections(filedialog.askopenfilenames(title='Choose files to share'))

    def add_folder(self):
        folder = filedialog.askdirectory(title='Choose a folder to share')
        if folder:
            self.add_selections([folder])

    def add_selections(self, paths):
        for path in paths:
            if path not in self.selections:
                self.selections.append(path)
                item = self.shared_tree.insert('', 'end', values=(Path(path).name, 'Folder' if Path(path).is_dir() else 'File'))
                self.shared_paths[item] = path
        self.share_count.set('%d items' % len(self.selections))
        self.update_empty(self.shared_tree)
        self.share_state(False)

    def remove_shared(self):
        if self.server or self.preparing:
            return
        for item in self.shared_tree.selection():
            self.selections.remove(self.shared_paths.pop(item))
            self.shared_tree.delete(item)
        self.share_count.set('%d items' % len(self.selections))
        self.update_empty(self.shared_tree)
        self.share_state(False)

    def share_state(self, active):
        for control in self.share_controls + [self.port_entry, self.start_button]:
            control.configure(state='disabled' if active else 'normal')
        self.stop_button.configure(state='normal' if active else 'disabled')
        self.copy_button.configure(state='normal' if self.code.get() else 'disabled')
        self.start_button.configure(text='Preparing files…' if self.preparing else ('Sharing is live' if active else 'Start sharing   ↗'))
        if not active and not self.selections:
            self.start_button.configure(state='disabled')

    def start_share(self):
        try:
            port = int(self.port.get())
            if not 1 <= port <= 65535:
                raise ValueError()
        except ValueError:
            messagebox.showerror('Invalid port', 'Choose a port from 1 to 65535.')
            return
        if not self.selections:
            messagebox.showinfo('Choose files', 'Add files or a folder first.')
            return
        self.preparing = True
        self.share_cancel.clear()
        self.share_state(True)
        selections = list(self.selections)
        self.share_status.set('Preparing and hashing shared files…')

        def work():
            try:
                catalog = build_catalog(selections, lambda text: self.events.put(('share_status', text)), self.share_cancel)
                if self.share_cancel.is_set():
                    raise Cancelled('Sharing cancelled.')
                server = ShareServer(catalog, port)
                server.start()
                self.events.put(('shared', server))
            except Exception as error:
                self.events.put(('share_error', str(error)))
        threading.Thread(target=work, daemon=True).start()

    def stop_share(self):
        self.share_cancel.set()
        if self.preparing:
            self.share_status.set('Cancelling preparation…')
            return
        if self.server:
            server = self.server
            self.server = None
            threading.Thread(target=server.stop, daemon=True).start()
        self.code.set('')
        self.addresses.set('')
        self.share_status.set('Sharing stopped. The old connection code is no longer valid for new requests.')
        self.share_state(False)

    def copy_code(self):
        if self.code.get():
            self.clipboard_clear()
            self.clipboard_append(self.code.get())
            self.share_status.set('Connection code copied. Send it privately to your friend.')

    def busy_state(self, busy):
        self.busy = busy
        for control in (self.connect_button, self.peer_entry, self.browse_button, self.destination_entry):
            control.configure(state='disabled' if busy else 'normal')
        self.download_button.configure(state='normal' if self.manifest and not busy else 'disabled')
        self.pause_button.configure(state='normal' if busy else 'disabled')
        self.connect_button.configure(text='Wait…' if busy else ('Reconnect' if self.client else 'Connect'))

    def connect(self):
        code = self.peer_code.get()
        if not code.strip():
            self.download_status.set('Paste your friend’s connection code above first.')
            self.peer_entry.focus_set()
            return
        self.client = None
        self.manifest = []
        self.remote_tree.delete(*self.remote_tree.get_children())
        self.update_empty(self.remote_tree)
        self.receive_count.set('Connecting…')
        self.progress['value'] = 0
        self.percent.set('Ready')
        self.open_folder_button.pack_forget()
        self.busy_state(True)
        self.pause_button.configure(state='disabled')
        self.download_status.set('Connecting…')

        def work():
            try:
                client = PeerClient(code)
                self.events.put(('connected', (client, client.files())))
            except Exception as error:
                self.events.put(('download_error', str(error)))
        threading.Thread(target=work, daemon=True).start()

    def browse(self):
        path = filedialog.askdirectory(title='Choose download destination')
        if path:
            self.destination.set(path)

    def open_destination(self):
        destination = getattr(self, 'last_destination', None)
        if destination and Path(destination).is_dir():
            os.startfile(str(destination))

    def download(self):
        selected = self.remote_tree.selection()
        if not selected:
            messagebox.showinfo('Select files', 'Select one or more files, or click Select all.')
            return
        destination = Path(self.destination.get())
        if not destination.is_dir():
            messagebox.showerror('Choose a folder', 'The destination must be an existing folder.')
            return
        items = [self.manifest[int(index)] for index in selected]
        self.last_destination = str(destination.resolve())
        client = self.client
        self.cancel.clear()
        self.busy_state(True)
        self.progress['value'] = 0
        self.percent.set('0%')
        self.open_folder_button.pack_forget()
        self.download_button.configure(text='Downloading…')
        self.download_status.set('Starting transfer…')

        def work():
            total = sum(item['size'] for item in items)
            completed = 0
            last_update = [0.0]
            try:
                for item in items:
                    if self.cancel.is_set():
                        raise Cancelled('Paused. Press Download selected to resume.')

                    file_started = time.monotonic()
                    baseline = [None]

                    def update(done, size):
                        now = time.monotonic()
                        if baseline[0] is None:
                            baseline[0] = done
                        if now - last_update[0] > 0.1 or done == size:
                            last_update[0] = now
                            filename = Path(item['path']).name
                            if len(filename) > 42:
                                filename = filename[:22] + '…' + filename[-16:]
                            text = '%s · %s / %s%s' % (filename, size_label(done), size_label(size),
                                                       ' · Verifying…' if done == size else '')
                            elapsed = now - file_started
                            if done < size and elapsed > 0.3:
                                text += ' · %s/s' % size_label((done - baseline[0]) / elapsed)
                            self.events.put(('progress', ((completed + done) / max(total, 1) * 100, text)))
                    client.download(item, destination, self.cancel, update)
                    completed += item['size']
                self.events.put(('download_done', 'Complete. %d file(s) saved and verified.' % len(items)))
            except Cancelled:
                self.events.put(('download_paused', 'Paused. Keep the same destination and selection, then click Download selected to resume.'))
            except Exception as error:
                self.events.put(('download_error', str(error)))
        threading.Thread(target=work, daemon=True).start()

    def drain(self):
        for _ in range(100):
            try:
                event, value = self.events.get_nowait()
            except queue.Empty:
                break
            if event == 'share_status':
                self.share_status.set(value)
            elif event == 'shared':
                self.preparing = False
                if self.share_cancel.is_set():
                    threading.Thread(target=value.stop, daemon=True).start()
                    self.share_state(False)
                    self.share_status.set('Sharing cancelled.')
                    continue
                self.server = value
                addresses = local_addresses()
                self.code.set('http://%s:%d#%s' % (addresses[0], value.port, value.token))
                self.addresses.set('Available on ' + ', '.join(addresses))
                self.share_status.set('Live · %d files ready. Send the code to your friend and keep this window open.' % len(value.catalog))
                self.share_state(True)
            elif event == 'share_error':
                self.preparing = False
                self.share_state(False)
                self.share_status.set(value)
                if not self.share_cancel.is_set():
                    messagebox.showerror('Could not start sharing', value)
            elif event == 'connected':
                self.client, self.manifest = value
                self.remote_tree.delete(*self.remote_tree.get_children())
                for index, item in enumerate(self.manifest):
                    self.remote_tree.insert('', 'end', iid=str(index), values=(item['path'], size_label(item['size'])))
                self.remote_tree.selection_set(self.remote_tree.get_children())
                self.update_empty(self.remote_tree)
                self.receive_count.set('%d files · %s' % (len(self.manifest), size_label(sum(i['size'] for i in self.manifest))))
                self.update_selection()
                self.busy_state(False)
                self.download_status.set('Connected. %d file(s), %s. Choose a destination and download.' % (len(self.manifest), size_label(sum(i['size'] for i in self.manifest))))
            elif event == 'progress':
                self.progress['value'], text = value
                self.percent.set('%d%%' % min(100, value[0]))
                self.download_status.set(text)
            elif event in ('download_done', 'download_paused', 'download_error'):
                self.busy_state(False)
                self.download_button.configure(text='Download selected   ↓')
                self.download_status.set(value)
                if event == 'download_done':
                    self.progress['value'] = 100
                    self.percent.set('100% · Verified')
                    self.download_button.configure(text='Download selected   ↓')
                    self.open_folder_button.pack(fill='x', pady=(12, 0))
                elif event == 'download_paused':
                    self.download_button.configure(text='Resume download   ↓')
                    self.percent.set('Paused')
                elif event == 'download_error':
                    self.percent.set('Needs attention')
                    if not self.client:
                        self.receive_count.set('Not connected')
        self.after(80, self.drain)

    def close(self):
        self.cancel.set()
        self.share_cancel.set()
        if self.server:
            threading.Thread(target=self.server.stop, daemon=True).start()
        self.destroy()


if __name__ == '__main__':
    App().mainloop()
