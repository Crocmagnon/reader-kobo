#!/usr/bin/env python3
"""End-to-end scenarios: Readeck, reader-hub and reader-kobo (the emulator), all real.

tools/e2e/run.py [--keep] [SCENARIO...]   (all scenarios by default; see README.md)

Builds the emulator from this working tree and spreads the scenarios over WORKERS child processes,
each with its own reader-hub dev stack ($READER_HUB_DIR/dev/stack), emulator, library and
Settings.toml under target/e2e/<n>/. A screenshot after each step goes to
target/e2e/shots/<scenario>/. Everything is then stopped (--keep: one worker, left running). No
scenario is handed out after a failed one, and the exit is non-zero. Assertions read
`tools/emu state`, the client's state file, Readeck's API and the emulator's log.
"""
import collections, contextlib, fcntl, http.server, io, json, os, pathlib, re, selectors, shutil, signal
import subprocess, sys, tempfile, threading, time, traceback, urllib.error, urllib.parse, urllib.request, uuid

ROOT = pathlib.Path(__file__).resolve().parents[2]
E2E = ROOT / "target/e2e"
WORKERS = 7
# A worker's directory, its emulator's working directory: the parent names it in EMU_DIR.
WORK = pathlib.Path(os.environ.get("EMU_DIR", E2E / "1"))
LIBRARY = WORK / "library"
RUN = WORK / "stack"  # its STACK_RUN
STACK = pathlib.Path(os.environ.get("READER_HUB_DIR", "~/Projects/github.com/Crocmagnon/reader-hub")).expanduser() / "dev/stack"
sys.path.insert(0, str(STACK))
import stack  # noqa: E402  (reader-hub's dev/stack/stack.py)

# The stack's articles: Orchard is 2 pages long, Keeper and Clockmaker 3 (Kobo Libra, defaults).
ORCHARD = "Notes from an Abandoned Orchard"
KEEPER = "The Keeper of the Northern Light"
CLOCKMAKER = "The Clockmaker's Apprentice"
BOOK = "Three Stories"  # BookOrbit's: the three articles as chapters
SECOND_BOOK = "The Orchard"  # BookOrbit's other one, one chapter

# Framebuffer coordinates on the home view (1264×1680, thumbnail view).
ROW_Y, ROW_H = 290, 170       # first shelf row, row height
STATUS_LINE = (370, 1620)     # bottom bar: opens the library menu
SYNC_ENTRY = (340, 1515)      # "Synchroniser" in that menu
MARK_UNREAD_DY = 385          # "Marquer comme non lu" below a long-pressed row, for a book in progress
# On the reading view.
PAGE_CENTER = (632, 840)      # shows the bars
SYNC_LINE = (632, 1505)       # above the bottom bar
TOP_TITLE = (400, 52)         # in the top bar: opens the book's menu
BOOKMARKS_ENTRY = (358, 158)  # "Marque-pages" in that menu
BOOKMARK_CORNER = (1220, 40)  # top right: bookmarks the page
ANNOTATIONS_ENTRY = BOOKMARKS_ENTRY  # "Annotations", above "Marque-pages" once there is a highlight
WORD = (400, 600)             # a word of Keeper's second page
ANNOTATE_ENTRY = (400, 887)   # "Annoter" in the menu of the word held
HIGHLIGHT_ENTRY = (725, 887)  # "Surligner" in its submenu
REMOVE_HIGHLIGHT_ENTRY = (400, 782)  # "Supprimer le surlignage" in the menu of a highlighted word
MENU_ICON = (1208, 54)        # in the top bar: opens the main menu
SYSTEM_ENTRY = (1040, 477)    # "System" in that menu
SSH_ENTRY = (500, 683)        # in its submenu
SSH_COMMAND = (960, 787)      # in SSH's own: "Activer" or "Désactiver"
CHAPTER_LABEL = (400, 1622)   # in the bottom bar: opens the table of contents
CLOSE_TOC = (1206, 57)
LAYOUT_BUTTON = (55, 1622)    # "Aa" in the bottom bar: opens the layout panel
SIZE_DOWN = (873, 958)        # on that panel, "Taille −"
SIZE_UP = (1197, 958)         # and "Taille +"
SIZE_VALUE = (1035, 958)      # and its value
BOOK_STYLE = (632, 1624)      # and "Style du livre", its last row
KEY_1 = (117, 1256)            # on the keyboard it opens
KEY_RETURN = (1146, 1490)
ABOVE_PANEL = (632, 250)
SEARCH_BUTTON = (1208, 1622)  # the magnifier in the bottom bar: opens the search field
GULLS_RETURN = ((632, 1263), (803, 1148), (1088, 1263), (1088, 1263), (288, 1263), (1174, 1378))
FIRST_HIT = (632, 200)        # in the list of search results
CLOSE_SEARCH = (1203, 60)     # the cross over the page, after a result was opened
OUTSIDE_NOTE = (632, 250)
OUTSIDE_QUESTION = (632, 250)
DEFINE_ENTRY = (400, 677)     # "Dictionnaire" in the menu of the word held, highlighted or not
BACK_ARROW = (55, 52)             # top left of the dictionary
BOTTOM_BANNER_RIGHT = (1200, 1650)  # in the south-east corner
LEFT_EDGE_UP = (20, 1000, 20, 600)  # raises the frontlight
SAVE_LINK_BUTTON = (632, 1550)  # "Ajouter à Readeck", under a tapped link's QR code
PORTRAIT, LANDSCAPE = 0, 1        # the Libra H2O's rotations: the other way round on other models
# The emulator's waits on the way to sleep, in seconds, shorter than the e-reader's 3, 15 and 20:
# before the sleep sync, between two suspensions, and the limit of that sync.
PREPARE, RETRY, SYNC_LIMIT = 2, 5, 10

shots_dir, shot_n = None, 0


# --- Driving the emulator.

def emu(*args):
    # Bounded: a frozen emulator fails the scenario instead of blocking the run.
    out = subprocess.run([ROOT / "tools/emu", *map(str, args)], capture_output=True, text=True,
                         timeout=30).stdout.strip()
    if not out.startswith("ok"):
        raise RuntimeError(f"tools/emu {' '.join(map(str, args))}: {out}")
    return out[3:]


def state():
    return json.loads(emu("state"))


def shot(name):
    global shot_n
    shot_n += 1
    emu("shot", shots_dir / f"{shot_n:02}-{name}.png")


def pause():
    """Lets a menu open or close: the control socket can't see menus."""
    time.sleep(0.5)


def wait(check, what, timeout=20):
    return stack.wait(check, timeout, 0.2, what)


def row_y(title):
    """The first row titled `title`. Miniflux serves Keeper and Clockmaker too, under the same
    titles: home lists libraries in the stack's order (`readeck` first) and in rank order, so the
    first one is Readeck's."""
    titles = state()["titles"]
    assert title in titles, f"{title!r} not listed: {titles}"
    return ROW_Y + ROW_H * titles.index(title)


def last_sync():
    """The client's last sync, from its state file: (time, result)."""
    try:
        s = json.loads((LIBRARY / ".reader-hub-state.json").read_text())["last_sync"]
        return s["at"], s["result"]
    except (OSError, ValueError, KeyError, TypeError):
        return None


def sync_from_menu():
    """Status line, then "Synchroniser"; returns once the client has recorded a new sync."""
    before = last_sync()
    emu("tap", *STATUS_LINE)
    pause()
    shot("menu")
    emu("tap", *SYNC_ENTRY)
    wait(lambda: last_sync() not in (None, before), "a new sync")
    pause()  # the menu closes a moment after the tap
    shot("synced")


def open_book(title):
    emu("tap", 500, row_y(title))
    wait(lambda: state()["view"] == "reader", f"{title!r} to open")
    shot("opened")


def open_at_start(title):
    """Opens a book on its first page, wherever an earlier scenario left it."""
    open_book(title)
    page = None
    while state()["page"] != page:
        page = state()["page"]
        emu("button", "backward")
        pause()


def forward():
    page = state()["page"]
    emu("button", "forward")
    wait(lambda: (s := state())["view"] != "reader" or s["page"] != page, "the next page")


def back_home():
    emu("button", "home")
    wait(lambda: state()["view"] == "home", "the home view")
    shot("home")


def close_book():
    """Back home, returning once the sync that closing a book starts has ended."""
    before = last_sync()
    back_home()
    wait(lambda: last_sync() not in (None, before), "the sync after closing the book")


def synced_status():
    status = state()["status"] or ""
    return "Synchronisé à " in status or status.startswith("màj · Synchro ")  # update offered


def sync_in_reader(bars=False):
    """The bars' sync line (`bars`: already shown); returns once the client has recorded a new
    sync."""
    before = last_sync()
    tap_reader_sync(bars)
    wait(lambda: last_sync() not in (None, before), "a new sync")
    pause()
    shot("synced")


def tap_reader_sync(bars=False):
    if not bars:
        emu("tap", *PAGE_CENTER)
        pause()
    shot("sync-line")
    emu("tap", *SYNC_LINE)
    pause()
    # No shot here: on a slow machine it can outlast the 4 s message that callers look for next.


def question():
    """The position question, once shown."""
    try:
        q = wait(lambda: state()["question"], "the question")
    except TimeoutError as e:
        raise RuntimeError(f"no question; last sync: {last_sync()}, state: {state()}, "
                           f"Keeper adopted: {hub_doc(KEEPER)[1]}, on reader-hub: {hub_state(KEEPER)}") from e
    pause()
    shot("question")
    return q


def answer(button):
    emu("tap", *button)
    wait(lambda: state()["question"] is None, "the question to close")


def keeper_asks(ahead=None):
    """Keeper open on its second page, another e-reader further on: not synced yet. Returns
    reader-hub's fraction for that second page. `ahead`: how far after it the other one is."""
    open_at_start(KEEPER)
    forward()
    close_book()
    here = hub_state(KEEPER)["position"]["fraction"]
    move_elsewhere(KEEPER, 0.9 if ahead is None else here + ahead)
    pause()
    open_book(KEEPER)
    return here


def open_layout_panel():
    emu("tap", *PAGE_CENTER)
    pause()
    emu("tap", *LAYOUT_BUTTON)
    wait(lambda: state()["panel"], "the layout panel")
    pause()
    shot("panel")


def close_layout_panel():
    emu("tap", *ABOVE_PANEL)
    wait(lambda: not state()["panel"], "the panel to close")


def font_size():
    return state()["layout"]["font_size"]


def step_size(button, size):
    emu("tap", *button)
    wait(lambda: font_size() == size, f"font size {size}")


# --- reader-hub.

def client_state():
    return json.loads((LIBRARY / ".reader-hub-state.json").read_text())


def hub_doc(title):
    """The ID of Readeck's document titled `title`, and what the client adopted for it."""
    s = client_state()
    doc = next(d for d in s["manifest"]["documents"] if d["title"] == title and d["source"] == "readeck")
    return doc["id"], s["docs"][doc["id"]]["adopted"]


def adopted_rev(title):
    return hub_doc(title)[1]["position_rev"]


def hub_state(title):
    """What reader-hub holds for Readeck's document titled `title`."""
    doc = hub_doc(title)[0]
    env = stack.read_env()
    reply = stack.request("POST", env["READER_HUB_URL"] + "/api/v1/sync", env["READER_HUB_TOKEN"],
                          {"updates": [], "held": {}})[2]
    return next(d for d in reply["documents"] if d["id"] == doc)["state"]


def move_elsewhere(title, fraction):
    """Writes a position to reader-hub, as another e-reader would."""
    doc, adopted = hub_doc(title)
    env = stack.read_env()
    update = {"id": str(uuid.uuid4()), "document_id": doc, "cycle": adopted["cycle"], "kind": "set_position",
              "position": {**adopted["position"], "fraction": fraction, "approximate": True},
              "base_rev": adopted["position_rev"], "prev_write_id": ""}
    reply = stack.request("POST", env["READER_HUB_URL"] + "/api/v1/sync", env["READER_HUB_TOKEN"],
                          {"updates": [update], "held": {}})[2]
    state = next(d for d in reply["documents"] if d["id"] == doc)["state"]
    assert state["position_write_id"] == update["id"], f"reader-hub refused the position: {state}"


# --- Readeck.

def readeck():
    return stack.readeck_from_env()


def bookmark(title):
    """The unarchived Readeck bookmark with this title."""
    marks = readeck()._call("GET", "?" + urllib.parse.urlencode({"is_archived": "false"}))[2]
    found = [b for b in marks if b["title"] == title]
    assert found, f"no unarchived bookmark titled {title!r}"
    return found[0]


def unarchived_titles():
    return sorted(b["title"] for b in readeck()._call("GET", "?is_archived=false")[2])


# --- Scenarios.

def first_sync():
    wait(synced_status, "the first sync")
    s = state()
    shot("home")
    # The stack's other libraries (Flux, Livres) are listed too.
    assert "Readeck" in s["dirs"], s
    assert all(t in s["titles"] for t in unarchived_titles()), s


def mark_new(title):
    """Long press on the book, then "Marquer comme non lu"; returns once Readeck's progress is back to 0."""
    bid = bookmark(title)["id"]
    before = last_sync()
    y = row_y(title)
    emu("hold", 500, y)
    pause()
    shot("book-menu")
    emu("tap", 450, y + MARK_UNREAD_DY)
    wait(lambda: last_sync() not in (None, before), "the sync after the mark")
    wait(lambda: readeck().get(bid)["read_progress"] == 0, "Readeck's read_progress back to 0")


def read_a_bit(title, pages):
    # Read by an earlier scenario: nothing would prove that this reading is what Readeck records.
    if readeck().get(bookmark(title)["id"])["read_progress"] > 0:
        mark_new(title)
    open_at_start(title)
    for _ in range(pages):
        forward()
        assert state()["view"] == "reader", f"{title!r} ended before {pages} pages"
        shot("page")
    back_home()
    bid = bookmark(title)["id"]
    return wait(lambda: readeck().get(bid)["read_progress"] > 0, "Readeck's read_progress > 0")


def read_then_close():
    # Orchard, listed first, is two pages long: paging twice would finish it.
    read_a_bit(KEEPER, 2)


def finish_archives():
    bid = bookmark(ORCHARD)["id"]
    count = state()["titles"].count(ORCHARD)
    # Offline: the book stays listed, and what it queues stays to be read.
    stop_hub()
    open_book(ORCHARD)
    for _ in range(10):
        if state()["view"] != "reader":
            break
        last = state()["page"]
        forward()
    assert state()["view"] == "home", "still reading after 10 pages"
    shot("finished")
    queued = wait(lambda: client_state()["queue"], "the reading to be queued")
    assert any(u["kind"] == "MarkRead" for u in queued), queued
    # Reopened: on its last page, and closing it queues nothing.
    open_book(ORCHARD)
    assert state()["page"] == last, state()
    back_home()
    assert [u["id"] for u in client_state()["queue"]] == [u["id"] for u in queued], client_state()["queue"]
    start_hub()
    sync_from_menu()
    wait(lambda: readeck().get(bid)["is_archived"], "Readeck to archive it")
    sync_from_menu()
    assert state()["titles"].count(ORCHARD) == count - 1, state()


def set_bookmark():
    """Bookmarks the page on screen: nothing in `tools/emu state` shows it."""
    emu("tap", *BOOKMARK_CORNER)
    pause()
    shot("bookmarked")


def open_title_menu():
    emu("tap", *PAGE_CENTER)
    pause()
    shot("bars")
    emu("tap", *TOP_TITLE)
    pause()
    shot("title-menu")


def open_and_leave_list(entry, name):
    """A list of the book's title menu, a document of its own, then the book again."""
    book = state()["path"]
    open_title_menu()
    emu("tap", *entry)
    wait(lambda: state()["path"] != book, f"the list of {name}")
    shot(name)
    emu("button", "home")
    wait(lambda: state()["path"] == book, "the book again")


def word_menu(name, *entries):
    """Holds a finger on WORD, then taps `entries`, one per menu level."""
    emu("hold", *WORD)
    pause()
    shot(f"{name}-menu")
    for entry in entries:
        emu("tap", *entry)
        pause()
    shot(name)


def annotations_of(path):
    books = json.loads((LIBRARY / ".metadata.json").read_text())
    fp = next(fp for fp, book in books.items() if book["file"]["path"] == path)
    return json.loads((LIBRARY / ".reading-states" / f"{fp}.json").read_text()).get("annotations", [])


def back_from_dictionary(name):
    wait(lambda: state()["view"] == "other", "the dictionary")
    shot(name)
    emu("tap", *BACK_ARROW)
    wait(lambda: state()["view"] == "reader", "the book again")


def highlighted_word_looked_up():
    open_at_start(KEEPER)
    book = state()["path"]
    forward()
    word_menu("highlighted", ANNOTATE_ENTRY, HIGHLIGHT_ENTRY)
    word_menu("looked-up", DEFINE_ENTRY)
    back_from_dictionary("dictionary")
    emu("hold", *WORD, 3000)  # the very long hold, without going through the menu
    back_from_dictionary("dictionary-held")
    close_book()
    assert len(annotations_of(book)) == 1, annotations_of(book)
    open_book(KEEPER)
    word_menu("removed", REMOVE_HIGHLIGHT_ENTRY)
    close_book()
    assert not annotations_of(book), annotations_of(book)


def received_position_kept():
    open_at_start(KEEPER)
    forward()
    close_book()
    move_elsewhere(KEEPER, 0.55)
    rev = adopted_rev(KEEPER)
    sync_from_menu()
    received = adopted_rev(KEEPER)
    assert received != rev, f"the position written elsewhere was not adopted: still revision {rev}"
    open_book(KEEPER)
    close_book()
    assert last_sync()[1] == "Ok", last_sync()  # a failed sync would leave the revision too
    assert adopted_rev(KEEPER) == received, f"sent back: revision {received} → {adopted_rev(KEEPER)}"


def bookmarks_keep_the_book_open():
    open_at_start(KEEPER)
    book = state()["path"]
    forward()
    set_bookmark()
    move_elsewhere(KEEPER, 0.9)
    rev, synced = adopted_rev(KEEPER), last_sync()
    open_and_leave_list(BOOKMARKS_ENTRY, "bookmarks")
    word_menu("highlighted", ANNOTATE_ENTRY, HIGHLIGHT_ENTRY)
    open_and_leave_list(ANNOTATIONS_ENTRY, "annotations")  # listed only with a highlight
    time.sleep(3)  # long enough for a sync, which must not happen
    shot("book-again")
    assert adopted_rev(KEEPER) == rev, f"adopted revision {rev} → {adopted_rev(KEEPER)} with the book on screen"
    assert last_sync() == synced, f"synced with the book on screen: {last_sync()}"
    word_menu("removed", REMOVE_HIGHLIGHT_ENTRY)  # it would move "Marque-pages" down in the menu
    close_book()


def question_go():
    keeper_asks()
    here = state()["page"]
    sync_in_reader()
    q = question()
    title, blank, local, received = q["lines"]
    assert (title, blank) == ("Position plus récente trouvée", ""), q
    for label, line in (("Ici", local), ("Reçue", received)):
        assert re.fullmatch(label + r" : ch\. .+…, page [\d.]+ \(\d+ %\)", line), q
    assert state()["page"] == here, "moved without asking"
    rev = hub_state(KEEPER)["position_rev"]
    answer(q["go"])
    there = state()["page"]
    assert there > here, state()
    wait(lambda: adopted_rev(KEEPER) == rev, "the answer to be recorded")
    shot("gone")
    sync_in_reader(bars=True)
    assert state()["question"] is None, state()
    assert hub_state(KEEPER)["position_rev"] == rev, "the position gone to was sent back"
    close_book()
    open_book(KEEPER)
    assert state()["page"] == there, state()
    close_book()


def same_page_adopted():
    keeper_asks(ahead=0.05)
    here = state()["page"]
    rev = hub_state(KEEPER)["position_rev"]
    sync_in_reader()
    wait(lambda: adopted_rev(KEEPER) == rev, "the position to be adopted")
    assert state()["question"] is None and state()["page"] == here, state()
    close_book()
    assert last_sync()[1] == "Ok", last_sync()
    assert hub_state(KEEPER)["position_rev"] == rev, "the position adopted was sent back"


def question_stay():
    fraction = keeper_asks()
    here = state()["page"]
    sync_in_reader()
    question()
    rev = hub_state(KEEPER)["position_rev"]
    # Turned with the question shown: it follows the screen.
    emu("rotate", LANDSCAPE)
    centred = lambda q: abs(q["stay"][0] + q["go"][0] - 1680) < 5 and q["go"][1] < 1264  # 1680 wide
    wait(lambda: (q := state()["question"]) and centred(q), "the question centred in landscape")
    pause()
    shot("landscape")
    answer(state()["question"]["stay"])
    emu("rotate", PORTRAIT)
    time.sleep(2)
    assert state()["page"] == here, state()
    sync_in_reader()
    server = hub_state(KEEPER)
    assert server["position_rev"] > rev, server
    assert abs(server["position"]["fraction"] - fraction) < 0.01, server
    assert state()["question"] is None, state()
    close_book()


def question_dismissed():
    keeper_asks()
    here = state()["page"]
    sync_in_reader()
    question()
    answer(OUTSIDE_QUESTION)
    assert state()["page"] == here, state()
    sync_in_reader(bars=True)
    question()  # nothing was decided: asked again
    answer(OUTSIDE_QUESTION)
    close_book()
    pause()
    open_book(KEEPER)
    assert state()["page"] > here, f"not at the received position: {state()}"
    close_book()


def question_waits_for_the_toc():
    keeper_asks()
    pid = int(stack.read_env()["READER_HUB_PID"])
    before = last_sync()
    # reader-hub frozen: the reply can't arrive before the table of contents is open.
    os.kill(pid, signal.SIGSTOP)
    try:
        tap_reader_sync()
        emu("tap", *CHAPTER_LABEL)
        pause()
        shot("toc")
    finally:
        os.kill(pid, signal.SIGCONT)
    wait(lambda: last_sync() not in (None, before), "a new sync")
    time.sleep(3)  # long enough for the question, which must not show
    shot("toc-after-sync")
    assert state()["question"] is None, state()
    emu("tap", *CLOSE_TOC)
    answer(question()["go"])
    close_book()


def answer_survives_a_crash():
    keeper_asks()
    here = state()["page"]
    sync_in_reader()
    q = question()
    emu("tap", *q["go"])
    there = wait(lambda: (p := state()["page"]) != here and p, "the received page")
    pid = int((WORK / "emu.pid").read_text())
    os.kill(pid, signal.SIGKILL)
    wait(lambda: not pathlib.Path(f"/proc/{pid}").exists(), "the emulator to die")
    before = last_sync()
    write_settings()  # else whether the book reopens depends on the scenarios before
    start_emulator()
    wait(lambda: last_sync() not in (None, before), "the startup sync")
    server = hub_state(KEEPER)
    assert abs(server["position"]["fraction"] - 0.9) < 0.05, f"the old page was sent back: {server}"
    pause()
    open_book(KEEPER)
    assert state()["page"] == there, state()
    close_book()


def book_reopened_after_restart():
    open_at_start(KEEPER)
    close_book()  # saves the first page: only the save at exit can then give the second one
    open_book(KEEPER)
    forward()
    left = state()
    stop_emulator(WORK)
    before = last_sync()
    start_emulator()  # on the Settings.toml saved at exit
    s = state()
    assert (s["view"], s.get("path"), s.get("page")) == ("reader", left["path"], left["page"]), s
    shot("reopened")
    wait(lambda: last_sync() not in (None, before), "the startup sync")

    # The same asked from outside, as contrib/ssh/restart.sh does. The emulator restarts in place.
    page = state()["page"]
    emu("button", "backward")  # the settings on disk hold `page`
    wait(lambda: state()["page"] != page, "the previous page")
    left, before = state(), last_sync()
    log = lambda: (WORK / "emu.log").read_text()
    os.kill(int((WORK / "emu.pid").read_text()), signal.SIGUSR1)
    wait(lambda: log().count("is running on") == 2, "the restart")
    assert "Restart asked from outside (SIGUSR1)." in log()
    s = state()
    assert (s["view"], s.get("path"), s.get("page")) == ("reader", left["path"], left["page"]), s
    shot("restarted")
    wait(lambda: last_sync() not in (None, before), "the sync after the restart")
    close_book()


def mark_new_from_menu():
    bid = bookmark(KEEPER)["id"]
    if readeck().get(bid)["read_progress"] == 0:
        read_a_bit(KEEPER, 1)
    mark_new(KEEPER)
    shot("marked-new")
    assert last_sync()[1] == "Ok", last_sync()
    assert synced_status(), state()
    assert KEEPER in state()["titles"], state()


def archived_elsewhere():
    count = state()["titles"].count(CLOCKMAKER)
    readeck().archive(bookmark(CLOCKMAKER)["id"])
    # reader-hub polls Readeck every 2 s: sync until the client hears of it. Miniflux's copy stays.
    for _ in range(10):
        sync_from_menu()
        if state()["titles"].count(CLOCKMAKER) == count - 1:
            return
    raise AssertionError(f"Readeck's {CLOCKMAKER!r} still listed: {state()}")


def added_elsewhere():
    count = state()["titles"].count(ORCHARD)
    readeck().add(f"{stack.read_env()['ARTICLES_URL']}/orchard.html?copy={time.time_ns()}")
    for _ in range(10):
        sync_from_menu()
        if state()["titles"].count(ORCHARD) == count + 1:
            return
    raise AssertionError(f"the new bookmark is not listed: {state()}")


def stack_book(title=BOOK):
    """One of the stack's BookOrbit books, as reader-hub lists it."""
    return next(d for d in stack.hub_sync()["documents"] if d["title"] == title)


def replace_book(folder, title, author, lang, chapters):
    """A new version of a BookOrbit book of the stack, then a rescan."""
    env = stack.read_env()
    new = WORK / "new-book.epub"
    stack.epub(new, title, author, lang, chapters)
    # Renamed into place: BookOrbit's scan misses a file rewritten where it is.
    os.replace(new, RUN / f"books/{folder}/{folder}.epub")
    stack.bookorbit_from_env(env).scan(env["BOOKORBIT_USER"], env["BOOKORBIT_PASSWORD"])


def republish_book():
    """A new version of that book: a paragraph added at its end."""
    articles = WORK / "new-version"
    subprocess.run(["rm", "-rf", articles], check=True)
    shutil.copytree(STACK / "articles", articles)
    chapters = sorted(articles.glob("*.html"))
    chapters[-1].write_text(chapters[-1].read_text().replace("</article>", "<p>One more line.</p></article>"))
    replace_book("three-stories", BOOK, "Reader Hub", "en", chapters)


def new_version_while_open():
    open_book(BOOK)
    path = state()["path"]
    forward()
    sync_in_reader()
    before = stack_book()
    old = before["file"]
    republish_book()
    new = wait(lambda: (f := stack_book()["file"]) != old and f, "reader-hub to list the new version", 60)
    sync_in_reader(bars=True)  # announces it, the old one on screen
    for _ in range(2):
        forward()
    page = state()["page"]
    sync_in_reader(bars=True)
    s = state()
    assert (s["path"], s["page"], s["question"]) == (path, page, None), s
    sent = stack_book()["state"]
    assert sent["position_rev"] > before["state"]["position_rev"], f"the pages turned were not sent: {sent}"
    assert sent["position"]["file"] == new, sent
    close_book()
    open_book(BOOK)
    s = state()
    assert new[:12] in s["path"] and s["page"] == page, s
    close_book()


def new_article(title):
    """An article of that title on the stack's articles server, not in Readeck yet; its URL."""
    name = f"e2e-{time.time_ns()}.html"
    (RUN / "www" / name).write_text((RUN / "www/orchard.html").read_text().replace(ORCHARD, title))
    return f"{stack.read_env()['ARTICLES_URL']}/{name}"


def hub_lists(title):
    return any(d["title"] == title for d in stack.hub_sync()["documents"])


def downloaded(title):
    """Whether the client holds the file of `title` that reader-hub lists."""
    d = next((d for d in client_state()["manifest"]["documents"] if d["title"] == title), None)
    return d is not None and any(LIBRARY.rglob(f"{d['id']}-{d['file'][:12]}.epub"))


def archive_and_forget(url):
    """Archives Readeck's bookmark of `url`, until the client no longer lists it."""
    mark = wait(lambda: saved_bookmark(url), f"Readeck to list {url}")
    wait(lambda: readeck().get(mark["id"])["loaded"], "Readeck to load it", 60)
    readeck().archive(mark["id"])
    wait(lambda: not hub_lists(mark["title"]), "reader-hub to drop it", 30)
    sync_from_menu()
    assert mark["title"] not in state()["titles"], state()


def saved_bookmark(url):
    marks = readeck()._call("GET", "?" + urllib.parse.urlencode({"is_archived": "false"}))[2]
    return next((b for b in marks if b["url"] == url), None)


class HoldDownloads(http.server.ThreadingHTTPServer):
    """reader-hub behind a relay that holds back the files asked for while `release` is clear;
    `asked` is set once one is."""

    def __init__(self, hub):
        super().__init__(("127.0.0.1", 0), Relay)
        self.hub, self.asked, self.release = hub, threading.Event(), threading.Event()
        self.release.set()
        threading.Thread(target=self.serve_forever, daemon=True).start()


class Relay(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path.startswith("/api/v1/files/") and not self.server.release.is_set():
            self.server.asked.set()
            self.server.release.wait(25)  # under the client's timeout
        self.relay()

    def do_POST(self):
        self.relay()

    def relay(self):
        body = self.rfile.read(int(self.headers["Content-Length"])) if "Content-Length" in self.headers else None
        headers = {h: self.headers[h] for h in ("Authorization", "Content-Type") if h in self.headers}
        request = urllib.request.Request(self.server.hub + self.path, body, headers, method=self.command)
        try:
            reply = urllib.request.urlopen(request, timeout=30)
        except urllib.error.HTTPError as e:
            reply = e
        with reply:
            data = reply.read()
            self.send_response(reply.status)
            self.send_header("Content-Type", reply.headers.get("Content-Type", ""))
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

    def log_message(self, *_):
        pass


def pages_turned_during_a_download():
    sync_from_menu()
    # Keeper's third page, as reader-hub records it, then back to the first one. A position already
    # on the page shown is kept as it is: move it to the first page before turning to the third.
    open_at_start(KEEPER)
    close_book()
    open_book(KEEPER)
    first = state()["page"]
    forward()
    forward()
    third = state()["page"]
    close_book()
    fraction = hub_state(KEEPER)["position"]["fraction"]
    open_at_start(KEEPER)
    close_book()
    assert hub_state(KEEPER)["position"]["fraction"] < fraction, hub_state(KEEPER)
    relay = HoldDownloads(stack.read_env()["READER_HUB_URL"])
    try:
        restart_emulator(hub_url=f"http://127.0.0.1:{relay.server_port}")
        wait(synced_status, "the sync at startup")
        title = "Pages Turned Meanwhile"
        url = new_article(title)
        readeck().add(url)
        wait(lambda: hub_lists(title), "reader-hub to list it", 30)
        open_book(KEEPER)
        assert state()["page"] == first, state()
        relay.release.clear()
        before = last_sync()
        tap_reader_sync()
        assert relay.asked.wait(10), f"no file asked for: {last_sync()}"
        emu("tap", *PAGE_CENTER)  # hides the bars
        pause()
        forward()
        forward()
        assert state()["page"] == third, state()
        assert last_sync() == before and not downloaded(title), "the sync ended during the pages turned"
        shot("turned")
        relay.release.set()
        wait(lambda: last_sync() not in (None, before), "the end of the sync")
        time.sleep(3)  # long enough for a question, or for the page to move
        s = state()
        assert (s["page"], s["question"]) == (third, None), s
        assert last_sync()[1] == "Ok" and downloaded(title), (last_sync(), s)
        shot("synced")
        close_book()
        sent = hub_state(KEEPER)["position"]["fraction"]
        assert abs(sent - fraction) < 0.001, f"reader-hub has {sent}, the page on screen is at {fraction}"
        assert title in state()["titles"], state()
    finally:
        relay.release.set()
        restart_emulator()
        relay.shutdown()
        relay.server_close()
    wait(synced_status, "the sync at startup")
    archive_and_forget(url)


def link_saved_to_readeck():
    title = "Saved From A Link"
    url = new_article(title)
    # The second book becomes a link from end to end: a tap anywhere in its text hits it.
    chapter = WORK / "links.html"
    line = f'<p><a href="{url}">' + "a link to save for later " * 12 + "</a></p>"
    chapter.write_text(f"<title>{SECOND_BOOK}</title><article>{line * 12}</article>")
    old = stack_book(SECOND_BOOK)["file"]
    replace_book("the-orchard", SECOND_BOOK, "Tomas Ferrand", "fr", [chapter])
    wait(lambda: stack_book(SECOND_BOOK)["file"] != old, "reader-hub to list the new version", 60)
    sync_from_menu()
    assert downloaded(SECOND_BOOK), client_state()["manifest"]
    open_at_start(SECOND_BOOK)
    forward()
    page, rev = state()["page"], stack_book(SECOND_BOOK)["state"]["position_rev"]
    before = last_sync()
    emu("tap", *PAGE_CENTER)  # a link: its QR code, not the bars
    pause()
    shot("qr")
    emu("tap", *SAVE_LINK_BUTTON)
    wait_message("Lien gardé")
    shot("saved")
    wait(lambda: saved_bookmark(url), "the link in Readeck", 30)
    wait(lambda: last_sync() not in (None, before), "the sync that sent the link")
    time.sleep(3)  # long enough for a question, which must not show
    s = state()
    assert (s["view"], s["page"], s["question"]) == ("reader", page, None), s
    assert stack_book(SECOND_BOOK)["state"]["position_rev"] > rev, "the page turned was not sent with the link"
    close_book()
    archive_and_forget(url)


def search_in_book():
    open_at_start(KEEPER)
    first = state()["page"]
    emu("tap", *PAGE_CENTER)
    pause()
    emu("tap", *SEARCH_BUTTON)
    pause()
    shot("keyboard")
    for key in GULLS_RETURN:  # a word of the last page only
        emu("tap", *key)
    wait(lambda: (s := state())["results"] and s["search"] == 1, "the only result, listed")
    pause()
    shot("results")
    emu("tap", *FIRST_HIT)
    wait(lambda: not state()["results"], "the list to close")
    s = state()
    shot("result")
    assert s["page"] > first, (first, s)
    emu("tap", *CLOSE_SEARCH)
    wait(lambda: state()["search"] is None, "the search to close")
    assert state()["page"] == s["page"], (s, state())
    close_book()


def note_in_a_window():
    # The second book becomes a link to its own footnote from end to end.
    chapter = WORK / "notes.html"
    line = '<p><a href="#n1">' + "a note to open in a window " * 6 + "</a></p>"
    note = '<aside role="doc-footnote" id="n1"><p>A footnote.</p></aside>'
    chapter.write_text(f"<title>{SECOND_BOOK}</title><article>{line * 12}{note}</article>")
    old = stack_book(SECOND_BOOK)["file"]
    replace_book("the-orchard", SECOND_BOOK, "Tomas Ferrand", "fr", [chapter])
    wait(lambda: stack_book(SECOND_BOOK)["file"] != old, "reader-hub to list the new version", 60)
    sync_from_menu()
    assert downloaded(SECOND_BOOK), client_state()["manifest"]
    open_at_start(SECOND_BOOK)
    page = state()["page"]
    emu("tap", *PAGE_CENTER)  # a link: its note, not the bars
    wait(lambda: state()["note"], "the note's window")
    pause()
    shot("note")
    emu("tap", *OUTSIDE_NOTE)  # on a link too: it only closes the window
    wait(lambda: not state()["note"], "the window to close")
    pause()
    s = state()
    shot("closed")
    assert (s["page"], s["note"]) == (page, False), s
    close_book()


def stop_hub():
    env = stack.read_env()
    os.kill(int(env["READER_HUB_PID"]), signal.SIGTERM)
    wait(lambda: not answers(env["READER_HUB_URL"]), "reader-hub to stop")


def start_hub():
    with open(RUN / "reader_hub.log", "a") as log:
        hub = subprocess.Popen([RUN / "reader-hub", "serve"], stdin=subprocess.DEVNULL, stdout=log, stderr=log,
                               env={**os.environ, "READER_HUB_CONFIG": str(RUN / "config.json")})
    with open(RUN / "env", "a") as f:  # for down.sh
        f.write(f"READER_HUB_PID={hub.pid}\n")
    wait(lambda: answers(stack.read_env()["READER_HUB_URL"]), "reader-hub to restart")


def offline():
    titles = state()["titles"]
    stop_hub()
    sync_from_menu()
    s = state()
    assert s["status"] == "Serveur injoignable", s
    assert s["titles"] == titles, s
    # Opening a book syncs too, and says how it ended.
    wait_no_message()
    open_book(KEEPER)
    banner = wait(lambda: state()["notification"], "a banner")
    assert banner == "Serveur injoignable", banner
    shot("opened-unreachable")
    close_book()
    start_hub()
    sync_from_menu()
    assert synced_status(), state()
    assert state()["titles"] == titles, state()


def press_power():
    emu("button", "power")


def wait_sleep(stage, timeout=20):
    """The state, once `sleep` reads `stage` (None: awake). `suspending` also accepts `asleep`, which
    follows it. A stage that lasts a few seconds may be over before the emulator answers: only wait
    for `preparing` or `syncing` when something holds it."""
    stages = ("suspending", "asleep") if stage == "suspending" else (stage,)
    return wait(lambda: (s := state())["sleep"] in stages and s, f"sleep to be {stage}", timeout)


def wait_asleep(timeout=20):
    """The state, once gone to sleep, at whatever stage."""
    return wait(lambda: (s := state())["sleep"] and s, "sleep", timeout)


def wait_sleep_status(start, timeout=5):
    """The state, once the sleep screen's banner starts with `start`."""
    return wait(lambda: (s := state()) and (s["sleep_status"] or "").startswith(start) and s,
                f"the banner to read {start!r}", timeout)


def sleep_images():
    """The sleep images drawn, one log line each time one is opened."""
    return [l for l in (WORK / "emu.log").read_text().splitlines() if l.startswith("Sleep image ")]


def sleep_syncs():
    """How many sleep syncs were started: one each time the preparation of a sleep ends."""
    return (WORK / "emu.log").read_text().count("reader-hub: sleep: waiting for sync")


def suspensions():
    """How many times the suspension was asked for."""
    return (WORK / "emu.log").read_text().count("Went to sleep on")


def keeper_read():
    """Keeper read and closed, so that the sleep screen is its cover."""
    sync_from_menu()
    open_book(KEEPER)
    other_page()
    close_book()


def sleep_and_wake_from_home():
    keeper_read()
    # The emulator starts with the radio off: a sync that finds reader-hub down switches it on.
    stop_hub()
    sync_from_menu()
    start_hub()
    s = state()
    assert s["radio"] != "off" and s["light"] > 0 and s["sleep"] is None, s
    assert s["status"] == "Serveur injoignable", s
    move_elsewhere(KEEPER, 0.9)  # read on another e-reader
    rev, images, suspended = hub_rev(KEEPER), len(sleep_images()), suspensions()
    press_power()
    s = wait_asleep()
    assert s["sleep_screen"] and s["view"] == "home", s
    s = wait_sleep("suspending")
    assert s["sleep_screen"] and s["light"] == 0 and s["radio"] == "off", s
    suspending = time.monotonic()
    wait_sleep_status("Synchronisé à ")
    assert adopted_rev(KEEPER) == rev, "the position written elsewhere was not adopted"
    shot("sleep-screen")
    s = wait_sleep("asleep", 30)
    assert time.monotonic() - suspending > RETRY - 2, f"asleep sooner than {RETRY} s after suspending"
    assert s["sleep_status"].startswith("Synchronisé à "), s
    assert len(sleep_images()) == images + 1, sleep_images()[images:]
    wait(lambda: suspensions() >= suspended + 2, "the suspension to be asked for again", 30)
    assert state()["sleep"] == "asleep", state()
    press_power()
    s = wait_sleep(None)
    assert not s["sleep_screen"] and s["light"] > 0, s
    assert synced_status(), s
    pause()
    shot("awake")
    open_book(KEEPER)
    close_book()


def sleep_during_a_full_sync():
    sync_from_menu()
    # A book already read here, and one only read elsewhere.
    assert hub_state(ORCHARD)["status"] == "unread", hub_state(ORCHARD)
    for title in (KEEPER, ORCHARD):
        move_elsewhere(title, 0.9)
    written = {title: hub_state(title) for title in (KEEPER, ORCHARD)}
    before, pid = last_sync(), hub_pid()
    os.kill(pid, signal.SIGSTOP)  # holds the sync
    try:
        emu("tap", *STATUS_LINE)
        pause()
        emu("tap", *SYNC_ENTRY)
        pause()
        press_power()
        wait_sleep("syncing")
        syncing = time.monotonic()
    finally:
        os.kill(pid, signal.SIGCONT)
    wait_sleep("suspending", SYNC_LIMIT + 5)
    assert time.monotonic() - syncing < SYNC_LIMIT - 2, "the limit, not the end of the sync"
    wait_sleep_status("Synchronisé à ")
    assert last_sync() not in (None, before) and last_sync()[1] == "Ok", last_sync()
    for title, state_there in written.items():
        assert hub_state(title) == state_there, f"{title}: the position written elsewhere was overwritten"
    shot("synced")
    wake_up()


def sleep_from_home_gives_up():
    keeper_read()
    radio_off()
    stop_hub()
    emu("netup", "hold")
    images = len(sleep_images())
    press_power()
    assert_gives_up_at_the_limit()
    wait(lambda: "En pause" in (state()["status"] or ""), "the pause", 5)
    s = state()
    assert s["view"] == "home" and s["sleep_status"] == "Synchronisation interrompue", s
    assert len(sleep_images()) == images + 1, sleep_images()[images:]
    shot("interrupted")
    wake_up()
    press_power()  # paused: nothing to wait for
    wait_asleep()
    wait_sleep("suspending", PREPARE + 2)
    wait_sleep_status("En pause · ")
    wake_up()
    start_hub()
    emu("netup", "release")
    sync_from_menu()
    assert synced_status(), state()


def restart_emulator(other_library=None, hub_url=None):
    stop_emulator(WORK)  # first: it saves Settings.toml on exit
    write_settings(other_library, hub_url)
    start_emulator()


def sleep_from_another_library():
    sync_from_menu()
    open_book(KEEPER)
    close_book()
    move_elsewhere(KEEPER, 0.9)
    rev = hub_rev(KEEPER)
    other = WORK / "other-library"
    other.mkdir(exist_ok=True)
    try:
        restart_emulator(other)
        assert state()["status"] is None and KEEPER not in state()["titles"], state()
        assert adopted_rev(KEEPER) != rev, "adopted before the sleep"
        press_power()
        wait_sleep("suspending", 30)
        wait_sleep_status("Synchronisé à ")
        assert adopted_rev(KEEPER) == rev, "the position written elsewhere was not adopted"
        shot("synced")
        wake_up()
    finally:
        restart_emulator()
    wait(synced_status, "the sync at startup")


def wake_while_preparing():
    open_book(KEEPER)  # a cover as the sleep screen is reported in the log
    images, syncs = len(sleep_images()), sleep_syncs()
    press_power()
    press_power()  # queued behind the first one: handled while preparing, however long the drawing
    wait(lambda: len(sleep_images()) > images, "the sleep screen")
    s = wait_sleep(None)
    assert not s["sleep_screen"], s
    time.sleep(PREPARE + 2)  # past the delay after which it would have gone on
    s = state()
    assert s["sleep"] is None and not s["sleep_screen"] and s["light"] > 0, s
    assert sleep_syncs() == syncs, "woken too late: the preparation was over"
    shot("still-awake")
    close_book()


def wake_up():
    press_power()
    return wait_sleep(None)


def hub_pid():
    return int(stack.read_env()["READER_HUB_PID"])


def hub_rev(title):
    return hub_state(title)["position_rev"]


def radio_off():
    """Switches the simulated radio off, on the home view: a sleep does, after its sync."""
    if state()["radio"] != "off":
        press_power()
        wait_sleep("suspending", 30)
        assert wake_up()["radio"] == "off", state()


def other_page():
    """Turns to another page of the open book, back if it can; returns that page. A page is an
    offset in the book, not 0 for the first one."""
    page = state()["page"]
    emu("button", "backward")
    pause()
    if state()["page"] == page:
        forward()
    return state()["page"]


def turn_a_page():
    """Turns to another page of the open Keeper; returns reader-hub's revision from before."""
    rev = hub_rev(KEEPER)
    other_page()
    return rev


def keeper_turned():
    """Keeper open after a sync, on another page than the one reader-hub holds; its revision."""
    sync_from_menu()
    open_book(KEEPER)
    return turn_a_page()


def sleep_sends_the_page():
    rev = keeper_turned()
    press_power()
    wait_asleep()
    wait(lambda: state()["sleep"] != "preparing", "preparing to end")
    s = wait_sleep("suspending", SYNC_LIMIT - 2)  # the end of the sync, not the limit
    assert s["sleep_screen"] and s["light"] == 0 and s["radio"] == "off", s
    assert hub_rev(KEEPER) > rev, "the page was not sent"
    wait_sleep_status("Synchronisé à ")
    shot("synced")
    s = wait_sleep("asleep", 30)
    assert s["sleep_status"].startswith("Synchronisé à "), s
    wake_up()
    close_book()


def sleep_syncs_once_connected():
    radio_off()
    rev = keeper_turned()
    stop_hub()
    emu("netup", "hold")
    press_power()
    wait_sleep("syncing")
    syncing = time.monotonic()
    s = wait(lambda: (s := state())["radio"] == "on" and s, "the radio on", 10)
    assert s["sleep"] == "syncing" and s["sleep_screen"] and s["light"] == 0, s
    assert s["sleep_status"] == "Synchronisation…", s
    shot("syncing")
    start_hub()
    emu("netup", "release")
    wait_sleep("suspending", SYNC_LIMIT + 5)
    assert time.monotonic() - syncing < SYNC_LIMIT - 2, "the limit, not the end of the sync"
    assert hub_rev(KEEPER) > rev, "the page was not sent"
    wake_up()
    close_book()


def assert_gives_up_at_the_limit():
    wait_sleep("syncing")
    syncing = time.monotonic()
    wait_sleep("suspending", SYNC_LIMIT + 10)
    waited = time.monotonic() - syncing
    assert SYNC_LIMIT - 2 <= waited <= SYNC_LIMIT + 5, f"suspending {waited:.1f} s after syncing"
    print(f"[gave up after {waited:.1f} s]", end=" ", flush=True)


def sleep_gives_up():
    radio_off()
    rev = keeper_turned()
    stop_hub()
    emu("netup", "hold")
    press_power()
    assert_gives_up_at_the_limit()
    wait(lambda: "En pause" in (state()["status"] or ""), "the pause", 5)
    s = state()
    assert s["sleep_screen"] and s["light"] == 0 and s["radio"] == "off", s
    assert s["sleep_status"] == "Synchronisation interrompue", s  # the late end changes nothing
    shot("interrupted")
    wake_up()
    press_power()  # paused: nothing to wait for
    wait_asleep()
    asleep = time.monotonic()
    wait_sleep("suspending", PREPARE + 2)
    print(f"[then suspending {time.monotonic() - asleep:.1f} s after going to sleep]", end=" ", flush=True)
    wait_sleep_status("En pause · ")
    wake_up()
    start_hub()
    emu("netup", "release")
    back_home()  # paused: closing syncs nothing
    sync_from_menu()
    assert synced_status(), state()
    assert hub_rev(KEEPER) > rev, "the queued page was not sent"


def sleep_with_a_frozen_hub():
    rev = keeper_turned()
    before, pid = last_sync(), hub_pid()
    os.kill(pid, signal.SIGSTOP)
    try:
        press_power()
        assert_gives_up_at_the_limit()  # the request alone would time out after 30 s
        assert state()["sleep_status"] == "Synchronisation interrompue", state()
        wake_up()
    finally:
        os.kill(pid, signal.SIGCONT)
    wait(lambda: last_sync() not in (None, before), "the sleep sync to end")
    assert last_sync()[1] == "Ok" and "En pause" not in state()["status"], (last_sync(), state())
    assert hub_rev(KEEPER) > rev, "the page was not sent"
    time.sleep(5)
    assert state()["sleep"] is None, state()
    close_book()


def wake_during_the_sleep_sync():
    rev = keeper_turned()
    light, before, pid = state()["light"], last_sync(), hub_pid()
    os.kill(pid, signal.SIGSTOP)  # holds the sync
    try:
        press_power()
        s = wait_sleep("syncing")
        assert s["sleep_screen"] and s["light"] == 0, s
        s = wake_up()
        assert not s["sleep_screen"] and s["light"] == light > 0, s
    finally:
        os.kill(pid, signal.SIGCONT)
    other_page()
    wait(lambda: last_sync() not in (None, before), "the sleep sync to end")
    assert last_sync()[1] == "Ok", last_sync()
    assert hub_rev(KEEPER) > rev, "the page was not sent"
    time.sleep(max(SYNC_LIMIT, RETRY) + 2)  # past the limit and the delay before the device sleeps
    s = state()
    assert s["sleep"] is None and not s["sleep_screen"] and s["light"] == light, s
    shot("still-awake")
    press_power()
    wait_sleep("suspending", 30)
    wake_up()
    close_book()


def question_on_wake():
    keeper_asks()
    here, rev, before = state()["page"], hub_rev(KEEPER), last_sync()
    press_power()
    wait_sleep("suspending", 30)
    assert last_sync() != before, "not synced"
    assert state()["question"] is None and adopted_rev(KEEPER) != rev, state()
    shot("asleep")
    wake_up()
    q = question()
    assert state()["page"] == here, state()
    answer(q["stay"])
    close_book()


def question_after_waking():
    keeper_turned()
    press_power()
    wait_sleep("suspending", 30)
    move_elsewhere(KEEPER, 0.9)  # read on another e-reader while this one sleeps
    stop_hub()
    emu("netup", "hold")
    page = state()["page"]
    s = wake_up()
    assert s["page"] == page and s["question"] is None, s
    wait(lambda: state()["radio"] == "on", "the radio on", 10)
    turned = other_page()
    start_hub()
    emu("netup", "release")
    q = question()
    assert state()["page"] == turned, state()
    answer(q["stay"])
    # Woken with reader-hub down: the first banner is the sync's end, not the Wi-Fi's.
    wait_no_message()
    press_power()
    wait_sleep("suspending", 30)
    stop_hub()
    wake_up()
    banner = wait(lambda: state()["notification"], "a banner")
    assert banner == "Serveur injoignable", banner
    shot("unreachable")
    start_hub()
    close_book()


def question_on_opening():
    """Read on elsewhere while this one sleeps on home: opening the book syncs and asks."""
    open_at_start(KEEPER)
    forward()
    close_book()
    # The sleep's sync fails: the one that closing did is not taken for recent.
    stop_hub()
    press_power()
    wait_sleep("suspending", 30)
    start_hub()
    move_elsewhere(KEEPER, 0.9)
    assert wake_up()["view"] == "home"
    pause()
    wait_no_message()
    before = last_sync()
    open_book(KEEPER)
    here = state()["page"]
    q = question()
    assert last_sync() != before and state()["page"] == here, state()
    pause()  # the sync has ended: the question tells enough
    assert state()["notification"] is None, state()
    answer(q["stay"])
    close_book()


def sleep_under_the_dictionary():
    rev = keeper_turned()
    word_menu("word", DEFINE_ENTRY)
    wait(lambda: state()["view"] == "other", "the dictionary")
    shot("dictionary")
    press_power()
    wait_sleep("suspending", 30)
    assert hub_rev(KEEPER) > rev, "the page was not sent"
    assert wake_up()["view"] == "other", state()
    emu("tap", *BACK_ARROW)
    wait(lambda: state()["view"] == "reader", "the book again")
    close_book()


def sleep_cover_fills():
    open_book(KEEPER)
    before = len(sleep_images())
    press_power()
    wait_asleep()
    line = wait(lambda: sleep_images()[before:], "the sleep image to be drawn")[0]
    shot("cover")
    assert ", not turned, " in line and line.endswith(", filled."), line
    wake_up()
    close_book()


def answers(url):
    try:
        return stack.answers(url)
    except OSError:
        return False


def wait_message(prefix):
    return wait(lambda: (s := state()) and (s["notification"] or "").startswith(prefix) and s,
                f"the {prefix!r} message")


def wait_no_message():
    wait(lambda: state()["notification"] is None, "the message to leave")


def wait_sync_line(prefix):
    wait(lambda: (state()["sync_line"] or "").startswith(prefix), f"the sync line to read {prefix!r}")


@contextlib.contextmanager
def frozen_hub():
    """A sync asked meanwhile ends only after."""
    pid = hub_pid()
    os.kill(pid, signal.SIGSTOP)
    try:
        yield
    finally:
        os.kill(pid, signal.SIGCONT)


def sync_then_hide_bars():
    """A sync asked from the reader's bars, the bars closed before it ends: its result is notified."""
    with frozen_hub():
        tap_reader_sync()
        emu("tap", *PAGE_CENTER)
        wait(lambda: state()["sync_line"] is None, "the bars to close")


def notifications_take_turns():
    open_book(KEEPER)
    page = None
    while state()["page"] != page:  # back to the first page, wherever an earlier scenario left it
        page = state()["page"]
        emu("button", "backward")
        pause()
    # From the bars, their line tells how the sync goes: no message does.
    wait_no_message()
    emu("tap", *PAGE_CENTER)
    pause()
    s = state()
    assert s["sync_line"] == s["status"], s
    shot("sync-line")
    with frozen_hub():
        emu("tap", *SYNC_LINE)
        wait_sync_line("Synchronisation…")
        assert state()["notification"] is None, state()
        shot("syncing")
    wait_sync_line("Synchronisé à ")
    pause()  # its end is told just after
    s = state()
    assert s["notification"] is None, s
    emu("tap", *PAGE_CENTER)  # hides the bars

    sync_then_hide_bars()
    message = wait_message("Synchronisé à ")["notification"]
    emu("swipe", *LEFT_EDGE_UP)
    s = wait(lambda: (s := state())["level"] and s, "the light level")
    assert s["level"].startswith("Lumière : ") and s["notification"] == message, s
    page = s["page"]
    emu("tap", *BOTTOM_BANNER_RIGHT)
    wait(lambda: state()["page"] > page, "the tap on the banner to turn the page")
    shot("both-banners")
    wait_no_message()

    sync_then_hide_bars()
    wait_message("Synchronisé à ")
    emu("rotate", LANDSCAPE)
    time.sleep(2)
    s = state()
    assert s["notification"], s
    shot("landscape")
    emu("rotate", PORTRAIT)
    time.sleep(2)
    wait_no_message()

    sync_then_hide_bars()
    wait_message("Synchronisé à ")
    press_power()
    s = wait_asleep()
    assert s["notification"] is None and s["level"] is None, s
    pause()
    press_power()
    s = wait_sleep(None)
    pause()
    s = state()
    assert s["notification"] is None and s["level"] is None, s
    shot("awake")

    sync_then_hide_bars()
    wait_message("Synchronisé à ")
    emu("button", "home")
    wait(lambda: state()["view"] == "home", "the home view")
    assert state()["notification"], state()
    shot("home-with-banner")
    wait_no_message()


def notification_over_the_toc():
    open_book(KEEPER)
    with frozen_hub():  # the sync can't end before the table of contents is open
        tap_reader_sync()
        emu("tap", *CHAPTER_LABEL)  # closes the bars
        wait(lambda: state()["sync_line"] is None, "the bars to close")
    wait_message("Synchronisé à ")
    shot("over-the-toc")
    wait_no_message()
    shot("toc")
    emu("tap", *CLOSE_TOC)
    pause()
    close_book()


def toggle_book_style(on):
    emu("tap", *BOOK_STYLE)
    wait(lambda: state()["layout"]["ignore_document_css"] != on, f"the book's style: {on}")


def layout_for_every_book():
    open_at_start(KEEPER)
    forward()
    page, size = state()["page"], font_size()
    open_layout_panel()
    assert state()["page"] == page, state()

    # Readeck's style sheet moves the page breaks: the third page starts elsewhere without it.
    forward()
    third = state()["page"]
    toggle_book_style(False)
    shot("without-the-book-style")
    assert state()["page"] != third, state()
    toggle_book_style(True)
    assert state()["page"] == third, (third, state())
    emu("button", "backward")
    wait(lambda: state()["page"] == page, "the second page")

    # Tapped without waiting: none is lost, and going back gives the same page.
    for _ in range(3):
        emu("tap", *SIZE_UP)
    wait(lambda: font_size() == size + 1.5, "three larger sizes")
    shot("larger")
    for _ in range(3):
        emu("tap", *SIZE_DOWN)
    wait(lambda: font_size() == size, "three smaller sizes")
    assert state()["page"] == page, (page, state())

    step_size(SIZE_UP, size + 0.5)
    here = state()["page"]
    forward()
    page = state()["page"]
    assert page != here and state()["panel"], state()
    step_size(SIZE_DOWN, size)
    step_size(SIZE_UP, size + 0.5)
    assert state()["page"] == page, (page, state())

    toggle_book_style(False)
    page = state()["page"]
    close_layout_panel()
    pause()
    shot("closed")
    assert state()["page"] == page, (page, state())
    saved = (WORK / "Settings.toml").read_text()
    assert f"\nfont-size = {size + 0.5}\n" in saved, saved
    assert "\nignore-document-css = true\n" in saved, saved

    # Another book, with a size of its own left by an earlier version: ignored.
    close_book()
    open_at_start(CLOCKMAKER)
    forward()
    path, page = state()["path"], state()["page"]
    close_book()
    stop_emulator(WORK)
    books = json.loads((LIBRARY / ".metadata.json").read_text())
    fp = next(fp for fp, book in books.items() if book["file"]["path"] == path)
    state_file = LIBRARY / ".reading-states" / f"{fp}.json"
    state_file.write_text(json.dumps({**json.loads(state_file.read_text()), "fontSize": 2 * size}))
    before = last_sync()
    start_emulator()
    wait(lambda: last_sync() not in (None, before), "the startup sync")
    pause()
    open_at_start(CLOCKMAKER)
    assert (state()["path"], font_size()) == (path, size + 0.5), state()
    assert state()["layout"]["ignore_document_css"], state()
    forward()
    assert state()["page"] == page, (page, state())

    open_layout_panel()
    toggle_book_style(True)
    # Typed, back to the size the other scenarios expect.
    assert size == 11, size
    for key in (SIZE_VALUE, KEY_1, KEY_1, KEY_RETURN):
        emu("tap", *key)
    wait(lambda: font_size() == size, "the typed size")
    assert state()["panel"], state()
    # With the input open, a rotation closes it along with the panel.
    emu("tap", *SIZE_VALUE)
    pause()
    emu("rotate", LANDSCAPE)
    wait(lambda: not state()["panel"], "the rotation to close the panel")
    emu("rotate", PORTRAIT)
    time.sleep(2)
    page = state()["page"]
    emu("tap", *KEY_RETURN)  # turns the page only if no keyboard was left there
    wait(lambda: state()["page"] != page, "a page turn where the keyboard was")
    close_book()


def ssh_from_menu():
    """The emulator's ssh server only remembers whether it was turned on."""
    if state()["view"] != "home":
        back_home()
    for outcome in ("SSH activé", "SSH désactivé"):  # the same place: the command follows the state
        emu("tap", *MENU_ICON)
        pause()
        emu("tap", *SYSTEM_ENTRY)
        pause()
        emu("tap", *SSH_ENTRY)
        pause()
        shot("ssh-menu")
        emu("tap", *SSH_COMMAND)
        wait_message(outcome)
        pause()  # the menu closes a moment after the tap


SCENARIOS = [ssh_from_menu, first_sync, read_then_close, finish_archives, mark_new_from_menu, received_position_kept,
             bookmarks_keep_the_book_open, highlighted_word_looked_up, question_go, same_page_adopted, question_stay, question_dismissed,
             question_waits_for_the_toc, answer_survives_a_crash, book_reopened_after_restart,
             search_in_book, note_in_a_window,
             archived_elsewhere, added_elsewhere, new_version_while_open, offline, link_saved_to_readeck,
             pages_turned_during_a_download,
             sleep_and_wake_from_home, sleep_during_a_full_sync, sleep_from_home_gives_up, sleep_from_another_library, wake_while_preparing,
             sleep_sends_the_page, sleep_syncs_once_connected, sleep_gives_up, sleep_with_a_frozen_hub,
             wake_during_the_sleep_sync, question_on_wake, question_after_waking, question_on_opening,
             sleep_under_the_dictionary, sleep_cover_fills, notifications_take_turns,
             notification_over_the_toc, layout_for_every_book]


# --- Setup and teardown.

def write_settings(other_library=None, hub_url=None):
    """`other_library`: a second library, the selected one. `hub_url`: reader-hub's, if not the
    stack's."""
    env = stack.read_env()
    (WORK / "Settings.toml").write_text(
        "selected-library = 0\n"
        + (f'[[libraries]]\nname = "Autre"\npath = {json.dumps(str(other_library))}\n\n'
           if other_library else "libraries = []\n\n") +
        '[reader]\nsouth-east-corner = "next-page"\n\n'
        '[intermissions]\nsuspend = "cover-fill:"\npower-off = "logo:"\nshare = "logo:"\n\n[reader-hub]\n'
        f"url = {json.dumps(hub_url or env['READER_HUB_URL'])}\ntoken = {json.dumps(env['READER_HUB_TOKEN'])}\n"
        f"library-path = {json.dumps(str(LIBRARY))}\n")


def start_emulator():
    subprocess.run([ROOT / "tools/emu-start.sh"], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                   timeout=60)


def stop_emulator(work):
    """Stops the emulator running in `work`, if any, and waits for it to be gone."""
    try:
        pid = int((work / "emu.pid").read_text())
        if os.readlink(f"/proc/{pid}/cwd") != str(work):
            return  # the PID has been reused
        os.kill(pid, signal.SIGTERM)
        try:
            wait(lambda: not pathlib.Path(f"/proc/{pid}").exists(), "the emulator to exit", timeout=10)
        except TimeoutError:
            os.kill(pid, signal.SIGKILL)
    except (OSError, ValueError):
        pass


def stop_up(work):
    """Stops the up.sh that a killed worker left starting `work`'s stack, if any."""
    try:
        pid = int((work / "up.pid").read_text())
        environment = pathlib.Path(f"/proc/{pid}/environ").read_bytes().split(b"\0")
        if f"STACK_RUN={work / 'stack'}".encode() in environment:  # else the PID has been reused
            os.killpg(pid, signal.SIGTERM)
            wait(lambda: not pathlib.Path(f"/proc/{pid}").exists(), "up.sh to exit", timeout=30)
    except (OSError, ValueError):
        pass


def clear(work):
    """Stops what runs in a worker's directory, left by this run or by a killed one."""
    stop_up(work)
    stop_emulator(work)
    run = work / "stack"
    down = subprocess.run([STACK / "down.sh"], env={**os.environ, "STACK_RUN": str(run)}, stdout=subprocess.DEVNULL)
    if down.returncode and not (run / "env").exists():
        shutil.rmtree(run)  # up.sh killed at its very start: no stack yet, down.sh leaves it
    if (link := work / "socket").is_symlink():
        shutil.rmtree(os.readlink(link), ignore_errors=True)
        link.unlink()


def prepare(work):
    """Empties a worker's directory and fills it; returns the worker's environment."""
    shutil.rmtree(work, ignore_errors=True)  # removes the links, not what they point to
    work.mkdir()
    for entry in ROOT.iterdir():
        if not entry.name.startswith(".") and entry.name not in ("Settings.toml", "target"):
            (work / entry.name).symlink_to(entry)
    # A socket's path is limited to 107 bytes, which a worktree's can exceed.
    sockets = tempfile.mkdtemp(prefix="kobo-e2e-", dir="/tmp")
    (work / "socket").symlink_to(sockets)
    return {**os.environ, "EMU_DIR": str(work), "STACK_RUN": str(work / "stack"),
            "PLATO_CONTROL_SOCKET": f"{sockets}/emu.sock", "PLATO_SLEEP_DELAYS": f"{PREPARE},{RETRY},{SYNC_LIMIT}"}


class Interrupted(BaseException):
    """SIGINT or SIGTERM."""


def interrupt(*_):
    ignore_interrupts()
    raise Interrupted


def ignore_interrupts():
    """So that a second signal does not cut the cleanup short. Not SIG_IGN, which the commands run
    by the cleanup would inherit."""
    for sig in (signal.SIGINT, signal.SIGTERM):
        signal.signal(sig, lambda *_: None)


def on_interrupts():
    for sig in (signal.SIGINT, signal.SIGTERM):
        signal.signal(sig, interrupt)


# --- A worker: scenario names on standard input, one JSON line per result on standard output.

def start_stack():
    log = WORK / "up.log"
    with open(log, "w") as err:
        # Its own process group: an interruption stops the command up.sh is waiting for too, so
        # that its cleanup runs at once.
        up = subprocess.Popen([STACK / "up.sh"], stdout=subprocess.DEVNULL, stderr=err, start_new_session=True)
    (WORK / "up.pid").write_text(str(up.pid))
    try:
        code = up.wait()
    except BaseException:
        os.killpg(up.pid, signal.SIGTERM)
        up.wait()
        raise
    if code:
        raise RuntimeError(f"up.sh failed:\n{log.read_text()}")


def wait_first_sync():
    """Until the emulator lists the articles. The status line and the list are updated in order by
    its main loop; the state file is written by the sync thread, sometimes before the list is
    filled."""
    try:
        wait(synced_status, "the client's first sync")
    except TimeoutError as e:
        log = (WORK / "emu.log").read_text()[-4000:]
        raise RuntimeError(f"no first sync; last sync: {last_sync()}, state: {state()}\n{log}") from e


def run_scenario(scenario):
    global shots_dir, shot_n
    name = scenario.__name__
    shots_dir, shot_n = E2E / "shots" / name, 0
    shots_dir.mkdir(parents=True)
    started, notes, trace = time.monotonic(), io.StringIO(), None
    with contextlib.redirect_stdout(notes):
        try:
            scenario()
        except Exception:
            trace = traceback.format_exc()
            try:
                shot("failure")
            except Exception:
                pass
    return {"name": name, "seconds": time.monotonic() - started, "notes": notes.getvalue(), "trace": trace}


def worker(keep):
    on_interrupts()
    results = os.fdopen(os.dup(1), "w")
    os.dup2(2, 1)  # only results go to the parent

    def send(message):
        print(json.dumps(message), file=results, flush=True)

    by_name = {f.__name__: f for f in SCENARIOS}
    try:
        try:
            start_stack()
            write_settings()
            start_emulator()
            wait_first_sync()  # every scenario starts from a synced list
        except Exception:
            send({"name": f"worker {WORK.name}", "trace": traceback.format_exc()})
            return
        send({})  # ready
        for line in sys.stdin:
            send(run_scenario(by_name[line.strip()]))
    except Interrupted:
        keep = False
    except BrokenPipeError:
        pass  # the parent is gone
    finally:
        ignore_interrupts()
        if not keep:
            clear(WORK)


# --- The parent.

def dispatch(workers, queue, failures):
    """Hands the scenarios out to the workers as they become free, until all have exited. After a
    failure, no more."""
    with selectors.DefaultSelector() as selector:
        for w in workers:
            selector.register(w.stdout, selectors.EVENT_READ, w)
        running = {}  # worker → the scenario it was given
        while selector.get_map():
            for key, _ in selector.select():
                w = key.data
                line = w.stdout.readline()
                if not line:  # it has exited
                    selector.unregister(w.stdout)
                    if w.wait() or not w.stdin.closed:  # it was not told to stop
                        name = running.pop(w, f"worker {workers.index(w) + 1}")
                        print(f"{name} ... FAILED", flush=True)
                        failures.append((name, f"its worker exited with code {w.returncode}"))
                    continue
                result = json.loads(line)
                if result:
                    running.pop(w, None)
                    if result["trace"]:
                        print(f"{result['name']} ... {result.get('notes', '')}FAILED", flush=True)
                        log = E2E / str(workers.index(w) + 1) / "emu.log"
                        failures.append((f"{result['name']} (emulator's log: {log})", result["trace"]))
                    else:
                        print(f"{result['name']} ... {result['notes']}ok ({result['seconds']:.1f} s)", flush=True)
                try:
                    if queue and not failures:
                        running[w] = queue.popleft()
                        print(running[w], file=w.stdin, flush=True)
                    else:
                        w.stdin.close()
                except BrokenPipeError:
                    pass  # it has died: seen on its output


def main(args):
    keep = "--keep" in args
    names = [a for a in args if a != "--keep"]
    order = [f.__name__ for f in SCENARIOS]
    unknown = [n for n in names if n not in order]
    if unknown:
        sys.exit(f"unknown scenario(s) {unknown}; known: {order}")
    chosen = names or order
    count = 1 if keep else min(WORKERS, len(chosen))
    if count > 1:  # the long ones, the sleep scenarios, are at the end: first out
        chosen = sorted(chosen, key=order.index, reverse=True)
    # An older stack would ignore STACK_RUN: its down.sh would stop the stack of that clone.
    if any("STACK_RUN" not in (STACK / script).read_text() for script in ("up.sh", "down.sh")):
        sys.exit(f"{STACK} does not know STACK_RUN: update that reader-hub clone, or set READER_HUB_DIR")

    E2E.mkdir(parents=True, exist_ok=True)
    lock = open(E2E / "lock", "w")
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        sys.exit("another run is going on in this worktree (or a killed one is still cleaning up)")
    on_interrupts()

    started = time.monotonic()
    directories = [E2E / str(n) for n in range(1, count + 1)]
    workers, failures, interrupted = [], [], False
    try:
        for work in E2E.glob("[0-9]*"):
            clear(work)
        shutil.rmtree(E2E / "shots", ignore_errors=True)
        build = subprocess.run(["cargo", "build", "-q", "-p", "emulator"], cwd=ROOT, capture_output=True, text=True)
        if build.returncode:  # else its warnings, repeated at every run, would bury the results
            sys.exit(build.stderr)
        command = [sys.executable, __file__, "--worker", *(["--keep"] if keep else [])]
        for work in directories:
            # A session of its own: a Ctrl-C or `timeout` reaches the parent only, which passes it
            # on. The lock goes along: held until the last worker has cleaned up.
            workers.append(subprocess.Popen(command, env=prepare(work), stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                            text=True, start_new_session=True, pass_fds=[lock.fileno()]))
        dispatch(workers, collections.deque(chosen), failures)
    except Interrupted:
        interrupted = True
        for w in workers:
            w.send_signal(signal.SIGTERM)
    finally:
        ignore_interrupts()
        for w in workers:
            with contextlib.suppress(BrokenPipeError):
                w.stdin.close()
            w.wait()
        if keep and not interrupted and workers:
            where = f"EMU_DIR={directories[0]} PLATO_CONTROL_SOCKET={os.readlink(directories[0] / 'socket')}/emu.sock"
            print(f"kept running; drive it with: {where} tools/emu state\n"
                  f"to stop it: {where} tools/emu stop; STACK_RUN={directories[0] / 'stack'} {STACK / 'down.sh'}\n"
                  "(the next run does it too)")
        else:
            for work in directories:
                clear(work)  # for a worker that died without doing it

    if interrupted:
        sys.exit("interrupted")
    for name, trace in failures:
        print(f"\n--- {name}\n{trace}")
    if failures:
        sys.exit(1)
    print(f"all {len(chosen)} scenario(s) passed in {time.monotonic() - started:.0f} s; shots in {E2E / 'shots'}")


if __name__ == "__main__":
    if sys.argv[1:2] == ["--worker"]:
        worker("--keep" in sys.argv)
    else:
        main(sys.argv[1:])
