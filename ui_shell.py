"""Desktop presentation layer. Transfer operations live in app.py."""
from pathlib import Path
import queue
import threading
import tkinter as tk
from tkinter import ttk

import customtkinter as ctk

BG = '#101116'
PANEL = '#191b23'
SURFACE = '#20232e'
LINE = '#2d303d'
TEXT = '#f2f3f8'
MUTED = '#979eaf'
ACCENT = '#a89aff'


class TransferWindow(ctk.CTk):
    def __init__(self):
        ctk.set_appearance_mode('dark')
        super().__init__()
        self.title('LAN Transfer')
        self.geometry('1180x790')
        self.minsize(1060, 740)
        self.configure(fg_color=BG)
        self.events = queue.Queue()
        self.selections = []
        self.server = None
        self.client = None
        self.manifest = []
        self.busy = self.preparing = False
        self.cancel = threading.Event()
        self.share_cancel = threading.Event()
        self.shared_paths = {}
        self.active_page = 'share'
        self.tables = {}
        self.grid_columnconfigure(1, weight=1)
        self.grid_rowconfigure(0, weight=1)
        self.setup_styles()
        self.build_sidebar()
        self.main = ctk.CTkFrame(self, fg_color=BG, corner_radius=0)
        self.main.grid(row=0, column=1, sticky='nsew', padx=30, pady=28)
        self.main.grid_columnconfigure(0, weight=1)
        self.main.grid_rowconfigure(2, weight=1)
        header = ctk.CTkFrame(self.main, fg_color='transparent')
        header.grid(row=0, column=0, sticky='ew')
        self.eyebrow = self.label(header, 'YOUR LOCAL CONNECTION', 11, MUTED, 'bold')
        self.eyebrow.pack(side='left')
        self.network_badge = ctk.CTkLabel(header, text='  ●  LAN mode  ', fg_color='#1d302a', text_color='#8dd8b2',
                                        corner_radius=12, height=28, font=('Segoe UI', 11))
        self.network_badge.pack(side='right')
        title_area = ctk.CTkFrame(self.main, fg_color='transparent')
        title_area.grid(row=1, column=0, sticky='ew', pady=(22, 25))
        self.page_title = self.label(title_area, 'Send files to a friend.', 32, TEXT, 'bold')
        self.page_title.pack(anchor='w')
        self.page_description = self.label(title_area, 'Pick your files. Share a code. Let the transfer happen.', 13, MUTED)
        self.page_description.pack(anchor='w', pady=(7, 0))
        self.pages = {}
        for name in ('share', 'receive'):
            frame = ctk.CTkFrame(self.main, fg_color='transparent')
            frame.grid(row=2, column=0, sticky='nsew')
            frame.grid_columnconfigure(0, weight=3, minsize=380)
            frame.grid_columnconfigure(1, weight=2, minsize=290)
            frame.grid_rowconfigure(0, weight=1)
            self.pages[name] = frame
        self.build_share(self.pages['share'])
        self.build_download(self.pages['receive'])
        self.share_state(False)
        footer = ctk.CTkFrame(self.main, fg_color='transparent')
        footer.grid(row=3, column=0, sticky='ew', pady=(18, 0))
        self.label(footer, 'DIRECT DEVICE TO DEVICE', 10, MUTED, 'bold').pack(side='left')
        self.label(footer, 'No uploads to the cloud.', 11, MUTED).pack(side='right')
        self.switch_page('share')
        self.after(80, self.drain)
        self.protocol('WM_DELETE_WINDOW', self.close)

    def setup_styles(self):
        style = ttk.Style(self)
        style.theme_use('clam')
        style.configure('Modern.Treeview', background=PANEL, fieldbackground=PANEL, foreground='#d9ddeb',
                        borderwidth=0, relief='flat', rowheight=48, font=('Segoe UI', 10))
        style.configure('Modern.Treeview.Heading', background=PANEL, foreground=MUTED,
                        borderwidth=0, relief='flat', font=('Segoe UI', 9), padding=(12, 10))
        style.map('Modern.Treeview', background=[('selected', '#34304e')], foreground=[('selected', '#e3dcff')])
        style.map('Modern.Treeview.Heading', background=[('active', PANEL)])
        style.layout('Modern.Treeview', [('Treeview.treearea', {'sticky': 'nswe'})])
        style.configure('Modern.Horizontal.TProgressbar', troughcolor=SURFACE, background=ACCENT,
                        bordercolor=SURFACE, lightcolor=ACCENT, darkcolor=ACCENT, thickness=6)

    def label(self, parent, text='', size=13, color=TEXT, weight='normal', **kwargs):
        return ctk.CTkLabel(parent, text=text, font=('Segoe UI', size, weight), text_color=color, **kwargs)

    def button(self, parent, text, command, primary=False, **kwargs):
        return ctk.CTkButton(parent, text=text, command=command, height=40, corner_radius=9,
                            font=('Segoe UI', 12, 'bold' if primary else 'normal'),
                            fg_color=ACCENT if primary else SURFACE,
                            hover_color='#bcafff' if primary else '#2d3140',
                            text_color='#181527' if primary else TEXT,
                            text_color_disabled='#656b7b', border_width=0, **kwargs)

    def entry(self, parent, variable, **kwargs):
        return ctk.CTkEntry(parent, textvariable=variable, height=43, corner_radius=9,
                           fg_color=BG, border_color=LINE, border_width=1,
                           text_color=TEXT, font=('Segoe UI', 12), **kwargs)

    def build_sidebar(self):
        side = ctk.CTkFrame(self, width=202, fg_color='#16171e', corner_radius=0)
        side.grid(row=0, column=0, sticky='ns')
        side.grid_propagate(False)
        side.grid_rowconfigure(5, weight=1)
        logo = ctk.CTkFrame(side, fg_color='transparent')
        logo.grid(row=0, column=0, sticky='ew', padx=23, pady=(30, 0))
        ctk.CTkLabel(logo, text='↗', width=36, height=36, corner_radius=10, fg_color=ACCENT,
                     text_color='#201b34', font=('Segoe UI', 24, 'bold')).pack(side='left')
        self.label(logo, 'LAN\nTransfer', 15, TEXT, 'bold', justify='left').pack(side='left', padx=(10, 0))
        self.label(side, 'WORKSPACE', 10, '#697083', 'bold').grid(row=1, column=0, sticky='w', padx=25, pady=(45, 12))
        self.nav = {}
        for row, (key, text) in enumerate([('share', '↗   Share files'), ('receive', '↙   Receive files')], 2):
            button = self.button(side, text, lambda page=key: self.switch_page(page), width=158, anchor='w')
            button.grid(row=row, column=0, padx=20, pady=4)
            self.nav[key] = button
        tip = ctk.CTkFrame(side, fg_color='#20222d', corner_radius=12)
        tip.grid(row=6, column=0, padx=18, pady=18, sticky='ew')
        self.label(tip, 'A little closer.', 13, TEXT, 'bold').pack(anchor='w', padx=15, pady=(16, 7))
        self.label(tip, 'Connect both PCs to\nthe same network to\nstart sharing.', 11, MUTED, justify='left').pack(anchor='w', padx=15, pady=(0, 16))
        self.label(side, '●  Local network edition', 10, '#7e879b').grid(row=7, column=0, padx=20, pady=(0, 22))

    def switch_page(self, page):
        self.active_page = page
        self.pages[page].tkraise()
        for key, button in self.nav.items():
            button.configure(fg_color='#302b47' if key == page else 'transparent',
                             text_color='#c9bdff' if key == page else MUTED)
        self.page_title.configure(text='Send files to a friend.' if page == 'share' else 'Receive files. Pick their home.')
        self.page_description.configure(text='Pick your files. Share a code. Let the transfer happen.' if page == 'share'
                                        else 'Connect to your friend and save files right where you want them.')

    def card(self, parent, column):
        card = ctk.CTkFrame(parent, fg_color=PANEL, corner_radius=16, border_width=1, border_color=LINE)
        card.grid(row=0, column=column, sticky='nsew', padx=(0, 18) if column == 0 else 0)
        return card

    def table(self, card, columns, empty_title, empty_description):
        host = ctk.CTkFrame(card, fg_color=PANEL, corner_radius=0)
        host.grid(row=2, column=0, sticky='nsew', padx=12, pady=(0, 8))
        host.grid_columnconfigure(0, weight=1)
        host.grid_rowconfigure(0, weight=1)
        tree = ttk.Treeview(host, columns=columns, show='headings', selectmode='extended',
                            style='Modern.Treeview', height=3)
        for column in columns:
            tree.heading(column, text=column.upper(), anchor='w')
            tree.column(column, width=220 if column in ('Name', 'File') else 86, minwidth=65,
                        stretch=column in ('Name', 'File'))
        tree.grid(row=0, column=0, sticky='nsew')
        scrollbar = ctk.CTkScrollbar(host, command=tree.yview, width=10, fg_color=PANEL,
                                    button_color='#383c4b', button_hover_color='#51576c')
        scrollbar.grid(row=0, column=1, sticky='ns')
        tree.configure(yscrollcommand=scrollbar.set)
        empty = ctk.CTkFrame(host, fg_color=PANEL, corner_radius=0)
        empty.place(relx=0.5, rely=0.52, anchor='center', relwidth=0.96, relheight=0.8)
        center = ctk.CTkFrame(empty, fg_color='transparent')
        center.place(relx=0.5, rely=0.45, anchor='center', relwidth=1)
        ctk.CTkLabel(center, text='↗' if columns[0] == 'Name' else '↙', width=64, height=64,
                     corner_radius=18, fg_color='#29263d', text_color=ACCENT,
                     font=('Segoe UI', 30)).pack(pady=(0, 20))
        self.label(center, empty_title, 17, TEXT, 'bold').pack()
        self.label(center, empty_description, 12, MUTED, justify='center').pack(pady=(8, 0))
        self.tables[tree] = empty
        return tree

    def update_empty(self, tree):
        empty = self.tables[tree]
        if tree.get_children():
            empty.place_forget()
        else:
            empty.place(relx=0.5, rely=0.52, anchor='center', relwidth=0.96, relheight=0.8)

    def build_share(self, frame):
        files = self.card(frame, 0)
        files.grid_columnconfigure(0, weight=1)
        files.grid_rowconfigure(2, weight=1)
        header = ctk.CTkFrame(files, fg_color='transparent')
        header.grid(row=0, column=0, sticky='ew', padx=20, pady=(22, 5))
        self.label(header, 'Your files', 17, TEXT, 'bold').pack(side='left')
        self.share_count = tk.StringVar(value='0 items')
        self.label(header, '', 11, MUTED, textvariable=self.share_count).pack(side='right')
        tools = ctk.CTkFrame(files, fg_color='transparent')
        tools.grid(row=1, column=0, sticky='ew', padx=20, pady=(12, 18))
        self.share_controls = []
        for label, command in [('+  Add files', self.add_files), ('+  Add folder', self.add_folder)]:
            button = self.button(tools, label, command, width=115)
            button.pack(side='left', padx=(0, 8))
            self.share_controls.append(button)
        self.shared_tree = self.table(files, ('Name', 'Type'), 'Your sharing list is empty.',
                                      'Add files or a folder to build\nyour sharing list.')
        bottom = ctk.CTkFrame(files, fg_color='transparent')
        bottom.grid(row=3, column=0, sticky='ew', padx=20, pady=(6, 18))
        remove = self.button(bottom, 'Remove selected', self.remove_shared, width=130)
        remove.configure(fg_color='transparent', text_color=MUTED)
        remove.pack(side='left')
        self.share_controls.append(remove)
        self.label(bottom, 'Originals stay on your PC', 10, MUTED).pack(side='right')
        details = self.card(frame, 1)
        details.grid_columnconfigure(0, weight=1)
        details.grid_rowconfigure(4, weight=1)
        self.label(details, 'Ready when you are.', 18, TEXT, 'bold').grid(row=0, column=0, sticky='w', padx=22, pady=(24, 10))
        intro = self.label(details, 'Start sharing to create a private\nconnection code for your friend.', 12, MUTED, justify='left')
        intro.grid(row=1, column=0, sticky='w', padx=22, pady=(0, 24))
        self.start_button = self.button(details, 'Start sharing   ↗', self.start_share, True)
        self.start_button.grid(row=2, column=0, sticky='ew', padx=22)
        self.stop_button = self.button(details, 'Stop sharing', self.stop_share, state='disabled')
        self.stop_button.grid(row=3, column=0, sticky='ew', padx=22, pady=(10, 0))
        code_area = ctk.CTkFrame(details, fg_color='transparent')
        code_area.grid(row=4, column=0, sticky='new', padx=22, pady=(28, 12))
        self.label(code_area, 'CONNECTION CODE', 10, MUTED, 'bold').pack(anchor='w')
        self.code = tk.StringVar()
        self.code_entry = self.entry(code_area, self.code, state='readonly')
        self.code_entry.pack(fill='x', pady=(10, 8))
        self.copy_button = self.button(code_area, 'Copy connection code', self.copy_code, state='disabled')
        self.copy_button.pack(fill='x')
        self.share_status = tk.StringVar(value='Only the files in your list will be shared.')
        self.label(code_area, '', 12, MUTED, textvariable=self.share_status, wraplength=245, justify='left').pack(anchor='w', pady=(16, 0))
        self.addresses = tk.StringVar()
        self.label(code_area, '', 10, MUTED, textvariable=self.addresses, wraplength=245, justify='left').pack(anchor='w', pady=(8, 0))
        advanced = ctk.CTkFrame(details, fg_color='transparent')
        advanced.grid(row=5, column=0, sticky='ew', padx=22, pady=(10, 22))
        self.label(advanced, 'Network port', 11, MUTED).pack(side='left')
        self.port = tk.StringVar(value='8765')
        self.port_entry = self.entry(advanced, self.port, width=80)
        self.port_entry.configure(height=32)
        self.port_entry.pack(side='right')

    def build_download(self, frame):
        files = self.card(frame, 0)
        files.grid_columnconfigure(0, weight=1)
        files.grid_rowconfigure(2, weight=1)
        heading = ctk.CTkFrame(files, fg_color='transparent')
        heading.grid(row=0, column=0, sticky='ew', padx=20, pady=(22, 0))
        self.label(heading, 'Shared with you', 17, TEXT, 'bold').pack(side='left')
        self.receive_count = tk.StringVar(value='Not connected')
        self.label(heading, '', 11, MUTED, textvariable=self.receive_count).pack(side='right')
        self.label(files, 'Choose what comes along.', 12, MUTED).grid(row=1, column=0, sticky='w', padx=20, pady=(8, 16))
        self.remote_tree = self.table(files, ('File', 'Size'), 'Your next files are a code away.',
                                      'Connect to your friend to see\nwhat they are sharing.')
        row = ctk.CTkFrame(files, fg_color='transparent')
        row.grid(row=3, column=0, sticky='ew', padx=20, pady=(6, 18))
        self.button(row, 'Select all', lambda: self.remote_tree.selection_set(self.remote_tree.get_children()), width=85).pack(side='left')
        self.selected_summary = tk.StringVar(value='0 selected')
        self.label(row, '', 11, MUTED, textvariable=self.selected_summary).pack(side='right')
        self.remote_tree.bind('<<TreeviewSelect>>', self.update_selection)
        details = self.card(frame, 1)
        details.grid_columnconfigure(0, weight=1)
        details.grid_rowconfigure(3, weight=1)
        connect = ctk.CTkFrame(details, fg_color='transparent')
        connect.grid(row=0, column=0, sticky='ew', padx=22, pady=(24, 0))
        self.label(connect, '01   Connect', 16, TEXT, 'bold').pack(anchor='w')
        self.label(connect, 'Paste the code your friend sent you.', 11, MUTED).pack(anchor='w', pady=(6, 12))
        connection_row = ctk.CTkFrame(connect, fg_color='transparent')
        connection_row.pack(fill='x')
        self.peer_code = tk.StringVar()
        self.peer_entry = self.entry(connection_row, self.peer_code, width=110)
        self.peer_entry.pack(side='left', fill='x', expand=True, padx=(0, 8))
        self.peer_entry.bind('<Return>', lambda _event: self.connect() if not self.busy else None)
        self.connect_button = self.button(connection_row, 'Connect', self.connect, width=90)
        self.connect_button.pack(side='right')
        save = ctk.CTkFrame(details, fg_color='transparent')
        save.grid(row=1, column=0, sticky='ew', padx=22, pady=(24, 0))
        self.label(save, '02   Save to', 16, TEXT, 'bold').pack(anchor='w')
        folder_row = ctk.CTkFrame(save, fg_color='transparent')
        folder_row.pack(fill='x', pady=(12, 0))
        self.destination = tk.StringVar(value=str(Path.home() / 'Downloads'))
        self.destination_entry = self.entry(folder_row, self.destination, width=110)
        self.destination_entry.pack(side='left', fill='x', expand=True, padx=(0, 8))
        self.browse_button = self.button(folder_row, 'Browse', self.browse, width=70)
        self.browse_button.pack(side='right')
        transfer = ctk.CTkFrame(details, fg_color='transparent')
        transfer.grid(row=2, column=0, sticky='ew', padx=22, pady=(24, 0))
        self.download_button = self.button(transfer, 'Download selected   ↓', self.download, True, state='disabled')
        self.download_button.pack(fill='x')
        self.pause_button = self.button(transfer, 'Pause transfer', self.cancel.set, state='disabled')
        self.pause_button.pack(fill='x', pady=(8, 0))
        status = ctk.CTkFrame(details, fg_color='transparent')
        status.grid(row=3, column=0, sticky='sew', padx=22, pady=(24, 22))
        status_heading = ctk.CTkFrame(status, fg_color='transparent')
        status_heading.pack(fill='x', pady=(0, 10))
        self.label(status_heading, 'TRANSFER', 10, MUTED, 'bold').pack(side='left')
        self.percent = tk.StringVar(value='Ready')
        self.label(status_heading, '', 11, ACCENT, textvariable=self.percent).pack(side='right')
        self.progress = ttk.Progressbar(status, maximum=100, style='Modern.Horizontal.TProgressbar')
        self.progress.pack(fill='x')
        self.download_status = tk.StringVar(value='Ready for a connection.')
        self.label(status, '', 11, MUTED, textvariable=self.download_status, wraplength=245, justify='left').pack(anchor='w', pady=(12, 0))
        self.open_folder_button = self.button(status, 'Open download folder   ↗', self.open_destination)

    def update_selection(self, _event=None):
        selected = self.remote_tree.selection()
        self.selected_summary.set('%d selected' % len(selected))
