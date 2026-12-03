"""Click synthetic Markdown links in a native reader window without moving the system pointer."""

import argparse
import ctypes as ct
from ctypes import wintypes as wt
import json
import os
from pathlib import Path
import subprocess
import time

parser = argparse.ArgumentParser()
parser.add_argument('--exe', type=Path, required=True)
parser.add_argument('--output', type=Path, required=True)
args = parser.parse_args()
out = args.output.resolve()
out.mkdir(parents=True, exist_ok=True)
report = out / 'native.json'
profile = out / 'profile'
profile.mkdir(exist_ok=True)
(profile / 'state.json').write_text('{"version":1,"spread":false}', encoding='utf-8')
env = dict(os.environ, SAE_READER_DATA_DIR=str(profile), SAE_READER_QA_REPORT=str(report),
           SAE_READER_QA_SCENARIO='markdown-links')
env.pop('SAE_READER_QA_SCREENSHOTS', None)
env.pop('SLINT_SCALE_FACTOR', None)
user = ct.WinDLL('user32', use_last_error=True)
user.SetProcessDpiAwarenessContext(ct.c_void_p(-4))
enum_proc = ct.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
user.EnumWindows.argtypes = [enum_proc, wt.LPARAM]
user.GetWindowThreadProcessId.argtypes = [wt.HWND, ct.POINTER(wt.DWORD)]
user.IsWindowVisible.argtypes = [wt.HWND]
user.GetClassNameW.argtypes = [wt.HWND, wt.LPWSTR, ct.c_int]
user.GetWindowTextW.argtypes = [wt.HWND, wt.LPWSTR, ct.c_int]
user.GetWindow.argtypes = [wt.HWND, wt.UINT]
user.GetWindow.restype = wt.HWND
user.PostMessageW.argtypes = [wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM]

fixture = Path(__file__).resolve().parents[1] / 'tests/fixtures/markdown-links.md'
proc = subprocess.Popen([str(args.exe.resolve()), str(fixture)], env=env)
checks = {}


def wait_for(description, check):
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        value = check()
        if value:
            return value
        if proc.poll() is not None:
            raise RuntimeError('Reader exited during the link test')
        time.sleep(0.02)
    raise RuntimeError(f'Timed out waiting for {description}')


def windows(dialog):
    found = []

    @enum_proc
    def collect(hwnd, _):
        pid = wt.DWORD()
        user.GetWindowThreadProcessId(hwnd, ct.byref(pid))
        if pid.value == proc.pid and user.IsWindowVisible(hwnd):
            title = ct.create_unicode_buffer(256)
            cls = ct.create_unicode_buffer(128)
            user.GetWindowTextW(hwnd, title, len(title))
            user.GetClassNameW(hwnd, cls, len(cls))
            if dialog and cls.value == '#32770' or not dialog and title.value.endswith('Sae Reader'):
                found.append(hwnd)
        return True

    user.EnumWindows(collect, 0)
    return found


def probe(command=None):
    command = command or str(time.monotonic_ns())
    temp = report.with_suffix('.tmp')
    temp.write_text(command, encoding='ascii')
    temp.replace(report.with_suffix('.probe'))

    def read():
        try:
            sample = json.loads(report.with_suffix('.sample').read_text(encoding='utf-8'))
        except (OSError, ValueError):
            return None
        return sample if sample['seq'] == command else None

    return wait_for(f'probe {command}', read)


def post(hwnd, message, wparam=0, lparam=0):
    if not user.PostMessageW(hwnd, message, wparam, lparam):
        raise ct.WinError(ct.get_last_error())


def click(sample, kind):
    point = next(link['xy'] for link in sample['links'] if link['kind'] == kind)
    x, y = map(round, point)
    position = x | y << 16
    post(hwnd, 0x0200, 0, position)
    post(hwnd, 0x0201, 1, position)
    post(hwnd, 0x0202, 0, position)


def key(code, character=None):
    scan = user.MapVirtualKeyW(code, 0) << 16
    post(hwnd, 0x0100, code, scan | 1)
    if character is not None:
        post(hwnd, 0x0102, ord(character), scan | 1)
    post(hwnd, 0x0101, code, scan | 0xC0000001)


def source_page():
    sample = probe()
    if sample['ready'] and sample['height'] == 520 and sample['page'] == 0 and len(sample['links']) == 4:
        return sample


try:
    hwnd = wait_for('reader window', lambda: windows(False))[0]
    probe('size')
    source = wait_for('the four links on the first page', source_page)

    click(source, 'web')
    dialog = wait_for('default browser confirmation', lambda: windows(True))[0]
    assert user.GetWindow(dialog, 4) == hwnd, 'Browser confirmation has the wrong owner'
    post(dialog, 0x0111, 7)  # IDNO keeps CI independent of the installed browser.
    wait_for('confirmation to close', lambda: not windows(True))
    source = wait_for('the same page after declining the website', source_page)
    checks['web_click_and_decline'] = True

    click(source, 'heading')
    heading_page = wait_for('the heading page', lambda: sample if (sample := probe())['ready']
                            and sample['back'] and sample['page'] > 0 and sample['links'] else None)
    checks['same_document_heading'] = True
    click(heading_page, 'heading')
    wait_for('the first page after following the return link', source_page)

    probe('search')
    key(0x46, 'f')
    key(0x0D, '\r')
    wait_for('typed f to be submitted in search', lambda: (sample := probe())['search_submitted']
             and sample['search'] and not sample['fullscreen'])
    probe('dismiss')
    checks['letter_in_search'] = True

    source = wait_for('the active document after closing search', source_page)
    click(source, 'local')
    wait_for('the heading in the other document', lambda: (sample := probe())['ready']
             and sample['page'] > 0 and not sample['back'] and not sample['links'])
    checks['relative_document_heading'] = True
finally:
    (out / 'checks.json').write_text(json.dumps(checks, indent=2), encoding='utf-8')
    proc.terminate()
    proc.wait(timeout=5)
