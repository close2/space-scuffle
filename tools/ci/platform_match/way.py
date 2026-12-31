"""mac-2 (from mac-1): what a script may do on GitHub's Mac, then the way of a player from the marked zip file to the first match, alone.
way.py ZIP OUT"""
import os, re, subprocess as sp, sys, time, traceback
from pathlib import Path
import back, ocr, Quartz as Q
import numpy as np
from PIL import Image
sys.stdout.reconfigure(encoding='utf-8', errors='replace'); ZIP, OUT = Path(sys.argv[1]), Path(sys.argv[2]).resolve(); OUT.mkdir(parents=True, exist_ok=True); T0 = time.time(); N = [0]
HOME = Path.home(); CONF = HOME / 'Library/Application Support/space-scuffle'; DOWN = HOME / 'Downloads'
def say(*x): print(time.strftime('%H:%M:%S', time.gmtime()), '%6.1f' % (time.time() - T0), *x, flush=True)
def sh(*c, to=60, quiet=False):
    try: r = sp.run(c, capture_output=True, text=True, errors='replace', timeout=to); t = (r.stdout + r.stderr).strip()
    except sp.TimeoutExpired: t = 'NO ANSWER'
    if not quiet: say('$', ' '.join(map(str, c))[:200], '->', t[-1500:])
    return t
def desk(name):
    N[0] += 1; f = OUT / f'{N[0]:02}-{name}.png'; r = sp.run(['screencapture', '-x', str(f)], capture_output=True, text=True); say('picture', f.name, r.stderr.strip() if r.stderr else ''); return f
def windows():
    "every window on the screen: program, title, place"
    out = [(w.get('kCGWindowOwnerName'), w.get('kCGWindowName'), w.get('kCGWindowLayer'), *(int(w['kCGWindowBounds'][k]) for k in ('X', 'Y', 'Width', 'Height'))) for w in Q.CGWindowListCopyWindowInfo(Q.kCGWindowListOptionOnScreenOnly | Q.kCGWindowListExcludeDesktopElements, 0) or []]
    return [w for w in out if w[0] not in ('Window Server', 'Control Center', 'SystemUIServer', 'Dock', 'Spotlight')]
AGENTS = ('CoreServicesUIAgent', 'UserNotificationCenter', 'SecurityAgent', 'universalAccessAuthWarn', 'Archive Utility')
def dialogs(press=None):
    "words and buttons of the system's own boxes"
    n = 0
    for p in AGENTS:
        t = back.osa(f'tell application "System Events" to tell process "{p}" to get {{value of static texts of windows, name of buttons of windows, value of static texts of groups of windows, name of buttons of groups of windows}}')
        if "Can’t get" in t or "Can't get" in t or not t.strip(', '): continue
        say('BOX of', p, ':', t); n += 1
        if press: say('press', press, back.osa(f'tell application "System Events" to tell process "{p}" to click button "{press}" of window 1')[:200])
    return n
W = back.Win(0)
def key(k, *mods, hold=.12):
    for m in mods: W.key(m, 1); time.sleep(.08)
    W.key(k, 1); time.sleep(hold); W.key(k, 0); time.sleep(.08)
    for m in reversed(mods): W.key(m, 0); time.sleep(.08)
def screen_click(x, y, b=1):
    W.at = (x, y); W.mouse(Q.kCGEventMouseMoved, 0); time.sleep(.3); W.button(b, 1); time.sleep(.1); W.button(b, 0); time.sleep(.3)
def click(x, y, b=1): W.move(x, y); time.sleep(.4); W.button(b, 1); time.sleep(.12); W.button(b, 0); time.sleep(.5)
def pid(): r = sh('pgrep', '-x', 'space-scuffle', quiet=True).split(); return int(r[-1]) if r else None
def logs(): return sorted(CONF.glob('log-*.txt'))
def logtail(n=14): L = logs(); say('LOGS', [x.name for x in L]); [say('  |', l[:260]) for l in (L[-1].read_text(errors='replace').splitlines()[-n:] if L else [])]
def terminal():
    "what stands in the Terminal's front window, read through the accessibility the runner has"
    t = ''
    for path in ('text area 1 of scroll area 1 of splitter group 1', 'text area 1 of scroll area 1'):
        t = back.osa(f'tell application "System Events" to tell process "Terminal" to get value of {path} of window 1')
        if 'error' not in t[:60]: break
    return t.strip()
def shot(name):
    N[0] += 1; f = OUT / f'{N[0]:02}-{name}.png'; W.find(); sp.run(['screencapture', '-x', '-o', f'-l{W.h}', str(f)]); im = Image.open(f); say('shot', f.name, 'pixels', im.size, 'points', W.b['Width'], W.b['Height'], 'at', W.b['X'], W.b['Y']); return im
def game(what, to=90):
    "waits for the window of a game that somebody else started"
    e = time.time() + to
    while time.time() < e:
        W.pid = pid() or 0
        if W.pid and W.find(): say('GAME', what, 'pid', W.pid, 'window', dict(W.b)); time.sleep(5); return True
        time.sleep(.5)
    say('NO GAME', what); return False
def gone(what, to=25):
    e = time.time() + to
    while time.time() < e and pid(): time.sleep(.3)
    say('AFTER', what, 'the program is', 'STILL THERE' if pid() else 'gone'); time.sleep(2); desk('after-' + what.replace(' ', '-')); say('Terminal says:', terminal()[-700:]); logtail()
def title(k):
    "a click on the red, yellow or green button of the title bar"
    W.find(); screen_click(W.b['X'] + dict(red=20, yellow=40, green=60)[k], W.b['Y'] + 14)
def match(what='match'):
    back.focus(W); click(272, 159); click(1068, 601); e = time.time() + 150
    while time.time() < e:
        if not pid(): return say('GAME GONE while loading')
        z = ocr.read(W.shot())
        if z['ok']: say('MATCH stands, clock', z['t']); time.sleep(2); shot(what); return True
        time.sleep(.5)
    shot('x-no-match'); say('MATCH not read'); return True
def clock(): z = ocr.read(W.shot()); return z['t'] if z['ok'] else z['raw'][-40:]
def scene(f):
    say('SCENE', f.__name__, '-', f.__doc__)
    try: f()
    except Exception: say('ERROR', traceback.format_exc()); desk('x-error')
# ----
def rights():
    "what this machine lets a script do"
    sh('sw_vers'); sh('system_profiler', 'SPDisplaysDataType'); sh('spctl', '--status'); sh('csrutil', 'status'); sh('defaults', 'read', '-g', 'com.apple.keyboard.fnState')
    say('may post events', Q.CGPreflightPostEventAccess(), 'may take pictures', Q.CGPreflightScreenCaptureAccess()); say('screen', back.screen()); desk('screen-at-first'); back.widen(); say('screen', back.screen())
    say('System Events:', back.osa('tell application "System Events" to get name of every process whose visible is true')); say('Finder:', back.osa('tell application "Finder" to get name of startup disk'))
    say('asks:', dialogs()); desk('screen-wide'); say('windows', windows())
def unpack():
    "marked as a download, then opened as by a double-click"
    global ZIP, FOLDER
    sh('sudo', 'spctl', '--global-enable'); sh('spctl', '--status')
    mark = '0083;%x;Safari;5A1C0E2B-1111-4222-8333-444455556666' % int(time.time()); z = DOWN / ZIP.name; DOWN.mkdir(exist_ok=True); ZIP.rename(z); ZIP = z; sh('xattr', '-w', 'com.apple.quarantine', mark, z); sh('xattr', '-l', z)
    before = set(DOWN.iterdir()); sh('open', z); e = time.time() + 300; size = -1
    while time.time() < e:
        time.sleep(4); new = [x for x in DOWN.iterdir() if x not in before and x.is_dir()]
        if new and not windows_of('Archive Utility'):
            s = sum(x.stat().st_size for x in new[0].rglob('*') if x.is_file())
            if s == size: break
            size = s
    say('new in Downloads', [x.name for x in new]); FOLDER = new[0]; sh('ls', '-la', FOLDER); inner = [x for x in FOLDER.iterdir() if x.is_dir()]
    if not (FOLDER / 'play.command').exists() and inner: say('one folder deeper:', inner[0].name); FOLDER = inner[0]; sh('ls', '-la', FOLDER)
    for f in ('play.command', 'space-scuffle', 'README.txt'): sh('xattr', '-l', FOLDER / f)
    sh('open', DOWN); time.sleep(3); desk('finder'); print((FOLDER / 'README.txt').read_text(), flush=True)
def windows_of(n): return [w for w in windows() if w[0] == n]
def refused():
    "play.command opened with the mark still on it; the box; what System Settings offers"
    sh('open', FOLDER / 'play.command', to=15); desk('refused'); say('windows', windows()); n = dialogs('Done'); time.sleep(2)
    if not n: say('NO BOX'); dialogs('OK')
    if pid(): say('IT STARTED WITH THE MARK ON'); return game('marked') and (title('red'), gone('marked start'))
def unmark():
    "Terminal, the typed words, the folder drawn into the window, Return"
    sh('open', '-a', 'Terminal'); time.sleep(4); t = windows_of('Terminal'); say('Terminal', t)
    sh('open', FOLDER.parent); time.sleep(3); say(back.osa(f'tell application "Finder"\nset bounds of front window to {{1000, 60, 1700, 560}}\nset current view of front window to icon view\nend tell')); time.sleep(2)
    p = back.osa(f'tell application "Finder" to get position of (POSIX file "{FOLDER}" as alias)'); say('the folder stands at', p, 'windows', windows())
    sh('open', '-a', 'Terminal'); time.sleep(2); back.osa('tell application "System Events" to keystroke "xattr -dr com.apple.quarantine "'); time.sleep(1); desk('typed')
    m = re.findall(r'-?\d+', p); f = windows_of('Finder')
    if len(m) == 2 and f:
        x, y = f[0][3] + 156 + int(m[0]), f[0][4] + 52 + int(m[1]); say('drag from', x, y); W.at = (x, y); W.mouse(Q.kCGEventMouseMoved, 0); time.sleep(.5); W.button(1, 1); time.sleep(.8)
        for k in range(1, 41): W.at = (x + (400 - x) * k / 40, y + (300 - y) * k / 40); W.mouse(Q.kCGEventLeftMouseDragged, 0); time.sleep(.04)
        time.sleep(1); desk('dragging'); W.button(1, 0); time.sleep(1.5)
    t = terminal(); say('Terminal says', t[-300:]); desk('dragged')
    if FOLDER.name not in t: say('THE DRAG DID NOT TAKE; the path is typed'); sh('open', '-a', 'Terminal'); time.sleep(1); back.osa(f'tell application "System Events" to keystroke "\\"{FOLDER}\\""'); time.sleep(1)
    sh('open', '-a', 'Terminal'); time.sleep(1); key('Return'); time.sleep(4); say('Terminal says', terminal()[-400:]); desk('unmarked')
    for f in ('play.command', 'space-scuffle', 'README.txt', 'assets'): say('mark on', f, ':', sh('xattr', '-l', FOLDER / f, quiet=True) or 'none')
    if sh('xattr', '-l', FOLDER / 'play.command', quiet=True): say('STILL MARKED; the command is run by the script'); sh('xattr', '-dr', 'com.apple.quarantine', FOLDER)
def first():
    "play.command by a double-click; the first screen, Controls, typing; the red button"
    say('settings folder before', CONF.exists()); sh('open', FOLDER / 'play.command')
    if not game('play.command'): desk('x-no-game'); dialogs(); say('Terminal says', terminal()[-900:]); return
    say('in front', W.active()); desk('first-start'); dialogs(); im = shot('first-screen'); logtail(40); back.focus(W); click(262, 601); time.sleep(1); shot('controls'); say('golden?'); key('Escape'); time.sleep(1); shot('after-escape')
    click(640, 159); time.sleep(1); shot('host-page'); click(640, 261); key('a', 'cmd'); time.sleep(.3)
    for c in 'ada': key(c)
    key('c', 'shift'); time.sleep(1); shot('typed-name-after-cmd-a'); key('a', 'ctrl'); [key(c) for c in 'eva']; time.sleep(1); shot('typed-name-after-ctrl-a'); click(1068, 601); time.sleep(4); shot('hosting'); desk('hosting-desk'); say('asks:', dialogs()); say('windows', windows())
    title('red'); gone('red button while hosting')
def quit_():
    "Cmd+Q in the first screen, then a match alone with Cmd+Q and one with the red button"
    for what in ('start screen', 'match', 'match red'):
        sh('open', FOLDER / 'play.command')
        if not game(what): desk('x-no-game'); continue
        back.focus(W)
        if what != 'start screen' and not match(what.replace(' ', '-')): title('red'); continue
        if not pid(): gone(what); continue
        back.focus(W); title('red') if what.endswith('red') else key('q', 'cmd'); gone('leaving ' + what)
def words(): return [l for l in terminal().splitlines() if l.strip()]
def killed_():
    "a match alone is killed; the words of play.command, and what they say to do, done"
    sh('open', FOLDER / 'play.command')
    if not game('to be killed') or not match('kill'): return
    os.kill(pid(), 9); gone('kill'); sh('open', '-a', 'Terminal'); time.sleep(2); desk('kill-terminal'); T = words(); k = next((n for n, l in enumerate(T) if 'stopped by itself' in l), 0); say('WORDS'); [say('  >', l) for l in T[max(0, k - 4):]]
    x = logs()[-1].read_text(errors='replace'); say('user in the log:', [w for w in ('/Users/', HOME.name) if w in x])
    f = next((l for l in T if l.startswith('~/')), None); say('the file it names', f, 'is the newest:', f and Path(f).expanduser() == logs()[-1]); goto(f or '~/Library/Application Support/space-scuffle', 'named-file')
def goto(line, name):
    "Finder, Go, Go to Folder, the line pasted, Return"
    sp.run(['pbcopy'], input=line, text=True); sh('open', '-a', 'Finder'); time.sleep(2); key('g', 'shift', 'cmd'); time.sleep(2); key('a', 'cmd'); key('v', 'cmd'); time.sleep(2); desk('goto-' + name); key('Return'); time.sleep(3); desk('gone-to-' + name)
    say('Finder shows', back.osa('tell application "Finder" to get POSIX path of (target of front window as alias)'), 'chosen', back.osa('tell application "Finder" to get name of every item of (get selection)'))
def readme_folder():
    "README's line about the folder of the logs, followed"
    goto('~/Library/Application Support/space-scuffle', 'folder'); say('without the space at the end:', sh('xattr', '-dr', f'com.apple.quarantine{FOLDER}', quiet=True)[:300])
def anyway():
    "README's other way: the mark set again, refused, Done, System Settings, Privacy & Security, Open Anyway; a question for a password is not answered"
    m = '0083;%x;Safari;5A1C0E2B-1111-4222-8333-444455556677' % int(time.time()); sh('xattr', '-w', 'com.apple.quarantine', m, FOLDER / 'play.command'); sh('xattr', '-w', 'com.apple.quarantine', m, FOLDER / 'space-scuffle')
    for n in range(1, 4):
        sh('open', FOLDER / 'play.command', to=15) if n == 1 else None; time.sleep(3); desk(f'anyway-refused-{n}')
        if not dialogs('Done'): say('NO BOX', n); break
        time.sleep(1); sh('open', 'x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Security'); time.sleep(8); desk(f'anyway-settings-{n}')
        r = back.osa('tell application "System Events" to tell process "System Settings"\nset frontmost to true\nrepeat with e in (entire contents of window 1)\ntry\nif class of e is button and (name of e as text) contains "Anyway" then return (position of e as list) & (size of e as list)\nend try\nend repeat\nreturn "none"\nend tell', to=90); say('the button stands at', r); v = [int(x) for x in re.findall(r'-?\d+', r)]
        if len(v) != 4: return
        screen_click(v[0] + v[2] // 2, v[1] + v[3] // 2); time.sleep(4); desk(f'anyway-pressed-{n}'); say('windows', windows()); dialogs('Open Anyway'); time.sleep(5); desk(f'anyway-box-{n}'); w = windows(); say('windows', w); dialogs()
        if any(x[0] == 'SecurityAgent' or 'uthenticat' in str(x[0]) for x in w): say('IT ASKS FOR THE PASSWORD: not answered'); key('Escape'); return
        if pid(): say('IT STARTED', n); game('anyway'); title('red'); gone('open anyway'); return
def state(what): say('STATE', what, 'clock', clock() if W.find() else '-', 'window', W.b and dict(W.b), 'front', W.active(), 'minimised', W.iconic()); [say('   ', l[:200]) for l in logs()[-1].read_text(errors='replace').splitlines() if 'Window:' in l][-1:]
def window():
    "full screen by the green button and by Ctrl+Cmd+F, back, minimise by the yellow button and Cmd+M, hide by Cmd+H, sizes"
    say(window.__doc__); state('before'); title('green'); time.sleep(5); desk('green'); state('full'); key('f', 'ctrl', 'cmd'); time.sleep(5); desk('green-back'); state('back')
    key('f', 'ctrl', 'cmd'); time.sleep(5); state('full by keys'); W.at = (1919, 500); W.mouse(Q.kCGEventMouseMoved, 0); time.sleep(3); desk('full-right-edge'); W.at = (900, 0); W.mouse(Q.kCGEventMouseMoved, 0); time.sleep(3); desk('full-top-edge'); W.at = (900, 1079); W.mouse(Q.kCGEventMouseMoved, 0); time.sleep(3); desk('full-bottom-edge'); W.at = (900, 500); W.mouse(Q.kCGEventMouseMoved, 0)
    key('f', 'ctrl', 'cmd'); time.sleep(5); title('yellow'); time.sleep(4); desk('yellow'); state('minimised'); say(back.focus(W)); time.sleep(3); state('restored'); shot('restored'); key('m', 'cmd'); time.sleep(3); state('Cmd+M'); back.focus(W); time.sleep(2); key('h', 'cmd'); time.sleep(3); desk('cmd-h'); state('Cmd+H'); back.focus(W); time.sleep(2); state('shown')
    for w, h in ((1600, 900), (801, 451), (400, 300), (1280, 720)): say(W.resize(w, h)); time.sleep(3); shot(f'size-{w}x{h}'); say([l for l in logs()[-1].read_text(errors='replace').splitlines() if 'Window:' in l][-1:])
def keys():
    "the keys of the Controls page that macOS may keep"
    say(keys.__doc__); sh('defaults', 'read', 'com.apple.symbolichotkeys'); back.focus(W); W.move(640, 300); time.sleep(1); shot('keys-before')
    for k, m in (('i', ('ctrl',)), ('1', ('ctrl',)), ('Right', ()), ('Down', ()), ('Right', ('ctrl',)), ('Up', ('ctrl',)), ('Down', ('ctrl',)), ('F1', ('ctrl',)), ('F2', ('ctrl',)), ('F3', ('ctrl',)), ('F4', ('ctrl',)), ('F1', ()), ('F2', ()), ('F3', ()), ('F4', ()), ('F5', ()), ('BackSpace', ()), ('space', ('ctrl',)), ('Tab', ('cmd',))):
        n = '+'.join((*m, k)); key(k, *m, hold=.5 if k in ('Right', 'Down', 'Up') and not m else .15); time.sleep(1.8); say('KEY', n, 'front', W.active(), 'windows', [w[:2] for w in windows()][:4]); desk('key-' + n)
        if not W.active(): key('Escape'); time.sleep(1); back.focus(W); time.sleep(1); say('  back in front', W.active())
    W.key('ctrl', 1); time.sleep(.3); click(500, 300); W.key('ctrl', 0); time.sleep(1); shot('ctrl-click')
def retina():
    "a second screen with two pixels to the point, made for this test"
    x = OUT.parent / 'retina'; sh('clang', '-fobjc-arc', '-framework', 'Cocoa', '-o', x, Path(__file__).parent / 'retina.m'); v = sp.Popen([str(x)], stdout=sp.PIPE, text=True); n = v.stdout.readline().split(); say('second screen', n); n = int(n[0]); time.sleep(5); say('screens', Q.CGGetActiveDisplayList(9, None, None))
    b = Q.CGDisplayBounds(n); m = Q.CGDisplayCopyDisplayMode(n); say('bounds', b, 'mode', m and (Q.CGDisplayModeGetWidth(m), Q.CGDisplayModeGetPixelWidth(m)))
    if not b.size.width: v.kill(); return say('NO SECOND SCREEN')
    sh('open', FOLDER / 'play.command')
    if not game('retina'): return desk('x-no-game')
    say('to the other screen', W.place(int(b.origin.x) + 60, int(b.origin.y) + 60)); time.sleep(5); shot('retina-first-screen'); logtail(6); back.focus(W)
    if match('retina-match'): time.sleep(5); state('retina'); title('green'); time.sleep(6); shot('retina-full'); state('retina full'); key('f', 'ctrl', 'cmd'); time.sleep(4)
    key('q', 'cmd'); gone('retina'); v.kill()
def hover(x, y, secs=2.5): W.at = (x, y); W.mouse(Q.kCGEventMouseMoved, 0); time.sleep(secs)
def second():
    "four camera places by Shift+F1 to F4, left, recalled out of order; the menu's and the setup's list of keys in several sizes"
    back.widen(); sh('open', FOLDER / 'play.command')
    if not game('second'): return desk('x-no-game')
    back.focus(W); click(262, 601); time.sleep(1); shot('controls-1280x720')
    for w, h in ((1600, 900), (960, 540)): say(w, h, W.resize(w, h)); time.sleep(3); shot(f'controls-{w}x{h}')
    say(W.resize(1280, 720)); time.sleep(3); shot('controls-1280x720-again'); key('Escape'); time.sleep(1)
    if not match('second'): return
    back.focus(W); spots = ((25, 575), (150, 575), (25, 700), (150, 690))
    for k, p in enumerate(spots, 1):
        click(*p); W.move(640, 300); time.sleep(.5); key(f'F{k}', 'shift'); time.sleep(1.2); desk(f'stored-F{k}'); say('front', W.active(), 'clock', clock()); back.focus(W)
    click(90, 632); W.move(640, 300); time.sleep(.6); shot('left-all')
    for k in (3, 1, 4, 2): key(f'F{k}'); time.sleep(1); im = shot(f'recalled-F{k}'); say('F', k, 'clock', clock())
    click(150, 575); W.move(640, 300); key('F1', 'shift'); time.sleep(.6); click(90, 632); W.move(640, 300); time.sleep(.6); key('F1'); time.sleep(1); shot('F1-stored-anew')
    click(1245, 12); time.sleep(1.5); shot('menu-1280x720')
    for w, h in ((1600, 900), (1280, 720)): say(w, h, W.resize(w, h)); time.sleep(3); shot(f'menu-{w}x{h}')
    key('Escape'); time.sleep(1); title('green'); time.sleep(5); desk('full'); state('full'); key('F2', 'shift'); time.sleep(1); key('F3'); time.sleep(1); desk('full-F3'); key('F2'); time.sleep(1); desk('full-F2'); say('front', W.active())
    key('q', 'cmd'); gone('Cmd+Q in full screen')
if ZIP.is_dir(): FOLDER = ZIP; scene(second)
else:
    for f in (rights, unpack, refused, unmark, first, quit_, killed_, readme_folder, second, anyway): scene(f)
if pid(): os.kill(pid(), 9)
sh('ls', '-la', CONF); (OUT / 'player-logs').mkdir(exist_ok=True); [sh('cp', x, OUT / 'player-logs', quiet=True) for x in CONF.glob('*')]; say('end'); os._exit(0)
