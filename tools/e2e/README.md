# End-to-end scenarios

Readeck, reader-hub and reader-kobo (the emulator built from this working tree), all real. Run by
hand, and by the `end-to-end scenarios` workflow on pull requests that change more than
documentation: with reader-hub's `main`, whose commit is in its log. reader-hub's pull requests call
the same workflow to test their branch against this repository's `main`. A failed run keeps
`target/e2e/shots`, `emu.log` and `up.log` as an artifact.

```sh
mise run e2e                         # every scenario
mise run e2e offline added_elsewhere # some of them
mise run e2e --keep first_sync       # one worker, left running afterwards
```

Needs what the emulator needs ([doc/BUILD.md](../../doc/BUILD.md#host-development)), plus what reader-hub's
[`dev/stack`](https://github.com/Crocmagnon/reader-hub/tree/main/dev/stack) needs (`go`, `curl`,
`python3`). The reader-hub clone is `$READER_HUB_DIR`, by default
`~/Projects/github.com/Crocmagnon/reader-hub`; its stacks run its code as it is in that clone, which
must know `STACK_RUN`.

The full suite takes about 2 min with the emulator already built (over 10 min with a single worker). `run.py` builds the emulator, then
starts 7 workers (fewer for fewer than 7 scenarios; about 6 GB of memory), each with:

- its directory `target/e2e/<n>/`, emptied at start, where its emulator runs: `Settings.toml` (only
  the `[reader-hub]` section, `cover-fill:` as the sleep image and `south-east-corner = "next-page"` for the
  reader), `library/`, `emu.pid`,
  `emu.log`, `up.log`, and links to the repository root's resources. The root's `Settings.toml` is
  not touched;
- its reader-hub stack (`dev/stack/up.sh` with `STACK_RUN=target/e2e/<n>/stack`): articles,
  Readeck and reader-hub on free local ports;
- its emulator, whose control socket is in a temporary directory under `/tmp`.

A free worker takes the next scenario, from the end of the list, where the long sleep ones are (a
single worker runs them in the order given). One line is printed per finished scenario, with a
screenshot after each step in `target/e2e/shots/<scenario>/` (and a `failure` one). After a failure
no more are handed out, the running ones finish, the tracebacks are printed and the exit is
non-zero. Ctrl-C or SIGTERM stops everything; a run after a killed one clears what it left. Only one
run at a time in a worktree.

`--keep` uses one worker and prints how to drive its emulator with `tools/emu` and how to stop it.

Assertions read `tools/emu state` (the current view, its titles or document page, the status
line), the client's state file (`.reader-hub-state.json`: when the last sync happened, how it
ended and what was adopted), Readeck's API and the emulator's log (`emu.log`: how the
sleep image was drawn, how often the suspension was asked for). Never pixels. Waits are bounded polls; the only
fixed pauses are 0.5 s to let a menu open or close, since menus are not in `state`, and 3 s where
a scenario proves that nothing happens, 2 s for a rotation, and the ones that prove that a woken
device stays awake (below).

On the way to sleep the e-reader waits 3 s before its sync, 15 s between two suspensions and at
most 20 s for that sync. `run.py` shortens them to `PREPARE`, `RETRY` and `SYNC_LIMIT` (2, 5 and
10 s), which the emulator reads in `PLATO_SLEEP_DELAYS`. The pauses and bounds of the sleep
scenarios are computed from them.
Taps use fixed coordinates of the Kobo Libra H2O home
and reading views (top of `run.py`).

## Scenarios

Each one runs alone too, on a fresh stack with three articles listed. In a run, a worker's scenarios
follow one another on the same stack, in an order that varies from run to run: none may rely on what
another left.

| Scenario | Proves |
|---|---|
| `ssh_from_menu` | Main menu → System → SSH → the command says "SSH activé"; the same place then turns it off. The emulator's server is a fake. |
| `first_sync` | At start, the status line reads "Synchronisé à …", the library has a "Readeck" directory (next to the stack's Flux and Livres) and lists the titles Readeck has unarchived, among others. |
| `read_then_close` | Opening "The Keeper of the Northern Light", paging twice and going back home gives Readeck a `read_progress` > 0. (Orchard, listed first, is only two pages long.) |
| `finish_archives` | Paging past the last page of Orchard returns to the list; Readeck archives it; after "Synchroniser" it is listed once less. |
| `search_in_book` | With Keeper open, the magnifier of the bars and "gulls" typed list its only hit; tapping it shows a later page, and the cross closes the search there. |
| `note_in_a_window` | "The Orchard" (BookOrbit) is republished as one long link to its footnote: a tap on the text shows the note in its window, and a tap outside closes it without leaving the page. |
| `mark_new_from_menu` | Long press on Keeper (read first if it has no progress) → "Marquer comme non lu": the sync ends `Ok`, the status line says "Synchronisé à …", it is still listed and Readeck's `read_progress` is 0. |
| `received_position_kept` | With Keeper read to its second page and closed, another e-reader writes a position and "Synchroniser" adopts it; opening the book and closing it without turning a page sends nothing back: the adopted revision stays. |
| `bookmarks_keep_the_book_open` | With Keeper open, a page turned and bookmarked, another e-reader writes a position to reader-hub; opening the list of bookmarks and leaving it, then highlighting a word and doing the same with the list of annotations, syncs nothing and adopts nothing. The highlight is removed before closing. |
| `highlighted_word_looked_up` | With Keeper on its second page, a word highlighted: "Dictionnaire" in its menu opens the dictionary, and so does holding the finger longer. Once the book is closed, its reading state still has the highlight, which is then removed. |
| `question_go` | With Keeper open on its second page, another e-reader writes a further position: a tap on the sync line of the bars asks with both positions, without moving. "Y aller" shows the received page and reader-hub's revision is adopted; a second sync sends nothing back, and the book reopens there. |
| `same_page_adopted` | As above with the other position on the displayed page: no question, the revision is adopted, and closing sends nothing back. |
| `question_stay` | The question follows a rotation; "Rester ici" then a sync puts the current page on reader-hub, although it is behind. |
| `question_dismissed` | A tap outside the question decides nothing: the page stays, the next sync asks again, and after closing the book reopens at the received position. |
| `question_waits_for_the_toc` | With reader-hub frozen until the table of contents is open, the question waits for it to be closed. |
| `answer_survives_a_crash` | "Y aller", `kill -9` of the emulator, restart: reader-hub keeps the received position after the startup sync, and the book opens there. The restart is on fresh settings, at home. |
| `book_reopened_after_restart` | With Keeper open and a page turned, the emulator is stopped and restarted on the settings it saved: it reopens on that book and page. A page back, then `SIGUSR1`: it saves, restarts on that page, and the home button leads home. |
| `archived_elsewhere` | Archiving Clockmaker through Readeck's API, then status line → "Synchroniser", removes Readeck's copy from the list (Miniflux serves the same title). reader-hub polls Readeck every 2 s, so this syncs until it is gone (at most 10 times). |
| `added_elsewhere` | A new bookmark (a copy of Orchard under another URL) added through Readeck's API appears in the list after "Synchroniser" (same retry). |
| `new_version_while_open` | With the BookOrbit book open, its file is republished: pages turned after a sync announced the new version still reach reader-hub, without a question, and the book reopens in the new version on the same page. |
| `offline` | With reader-hub stopped, "Synchroniser" shows "Serveur injoignable" and the list is unchanged; so does the banner of a book then opened; restarted (and recorded in the stack's `env` for `down.sh`), the next sync shows "Synchronisé à …". |
| `link_saved_to_readeck` | "The Orchard" (BookOrbit) is republished as one long link to the stack's articles server: a tap on the text, then "Ajouter à Readeck", shows "Lien gardé", and Readeck has the bookmark. The page does not move, no question is asked, and the sync that sends the link sends the page turned just before. The bookmark is then archived. |
| `pages_turned_during_a_download` | The emulator is restarted behind a relay that holds back reader-hub's files (its own, in `run.py`). With Keeper open, a full sync asked from the reader asks for a new document: with that download held, two pages turn. Released, the page stays, no question is asked, the document has arrived, and closing sends that page's position to reader-hub. The emulator is then restarted on the stack, the document archived. |
| `sleep_and_wake_from_home` | With the radio switched on by a sync that found reader-hub down, another e-reader writes a position: the power button on home adopts it, the banner reads "Synchronisé à …" and stays at `asleep`, the sleep image is opened once; the light and the radio are off at `suspending`. Once the suspension is asked for again, `RETRY` later, it is still `asleep`. The button again removes the sleep screen, turns the light back on, the status line reads "Synchronisé à …", and a book opens. |
| `sleep_during_a_full_sync` | With reader-hub frozen, "Synchroniser" from home then the button: `syncing`; unfrozen, `suspending` follows before the limit and the banner reads "Synchronisé à …". Positions another e-reader wrote before the sync are kept. |
| `sleep_from_home_gives_up` | On home without network (reader-hub stopped, `netup hold`), `suspending` `SYNC_LIMIT` after `syncing`, the banner reading "Synchronisation interrompue", the sleep image opened once; sleeping again waits for nothing and the banner reads "En pause · …". |
| `sleep_from_another_library` | With another library selected (the emulator restarted with it), another e-reader's position is adopted by the sleep sync. |
| `wake_while_preparing` | The power button twice in a row, the second before `PrepareSuspend`: the sleep screen (the cover) is drawn then removed, no sleep sync starts, and the emulator stays awake. |
| `sleep_sends_the_page` | With Keeper open and a page turned, the power button: reader-hub gets the page, `suspending` follows `preparing` before the limit, and the banner reads "Synchronisé à …", still at `asleep`. |
| `sleep_syncs_once_connected` | Without network (reader-hub stopped, `netup hold`), the sleep stays `syncing` with the radio on and the banner reading "Synchronisation…"; reader-hub restarted and the connection reported, the page is sent and `suspending` follows, before the limit. |
| `sleep_gives_up` | The same without restoring the network: `suspending` `SYNC_LIMIT` after `syncing`, the banner reading "Synchronisation interrompue", then "En pause"; sleeping again waits for nothing and the banner reads "En pause · …". A sync asked by hand sends the queued page. |
| `sleep_with_a_frozen_hub` | With reader-hub frozen, `suspending` `SYNC_LIMIT` after `syncing`, the banner reading "Synchronisation interrompue"; woken and reader-hub unfrozen, the sync ends without a pause and the emulator stays awake. |
| `wake_during_the_sleep_sync` | With reader-hub frozen to hold `syncing`, the button wakes: light and book back, a page turns; unfrozen, the sync ends and the emulator stays awake past the limit and the retry. The next sleep reaches `suspending`. |
| `question_on_wake` | Another e-reader's position, received by the sleep sync: no question under the sleep screen; at wake-up it is asked, the page not moved. |
| `question_after_waking` | Another e-reader's position, written while the emulator sleeps: waking syncs, switching the radio on; a page turns meanwhile, then the question is asked, the page not moved. Asleep again and woken with reader-hub stopped, the first banner reads "Serveur injoignable". |
| `question_on_opening` | Asleep on home with reader-hub stopped, another e-reader then writes a position: woken on home, opening the book syncs, and the question is asked, the page not moved, no banner. |
| `sleep_under_the_dictionary` | With the dictionary over the book after a page turned, the sleep sync sends that page. |
| `sleep_cover_fills` | With Keeper open in portrait, the power button: the emulator's log says its cover (its first page, it has none) is drawn upright and fills the screen. |
| `notifications_take_turns` | With Keeper open, the bars' sync line reads the status line; a tap on it shows "Synchronisation…" then "Synchronisé à …" there, without any message. A sync asked on that line, the bars closed before it ends, shows "Synchronisé à …", then nothing; during a message, a swipe up the left edge shows the light level in the top banner without changing the bottom one, and a tap on the bottom banner turns the page. A message follows a rotation and the return home; going to sleep during one leaves nothing at wake-up. |
| `notification_over_the_toc` | With reader-hub frozen, "Synchroniser", then the table of contents, which closes the bars; once the sync ends, "Synchronisé à …" shows over the table, in place of its footer. |
| `layout_for_every_book` | With Keeper on its second page, "Aa" opens the panel: three "+" on the size without waiting make it 1.5 larger, three "−" give back the same page; after a "+", a page turned with the panel open, "−" then "+" come back to that page. "Style du livre" set to "Non" moves the start of the third page and "Oui" brings it back. A tap above the panel closes it without turning the page, and `Settings.toml` has the new size and the style left at "Non", which the restart keeps. A second book, whose reading state is given another size (the emulator restarted), opens with the common one. There, the size is typed after tapping its value. With that input open again, a rotation closes the panel and leaves no keyboard. |

## Adding a scenario

The full suite should stay under 3 min 30, so that it is run often. This is a goal, not a strict
limit, and it is measured on the workstation: the CI is slower.

- Extend a scenario that already goes through the situation; add one only for a new path.
- Wait for a state with a bounded poll. Apart from `pause()`, for the menus,
  and the 2 s after a rotation, a fixed pause only proves that nothing happens, and is as short as
  that allows.
- A stage of the sleep that lasts a few seconds may be over before the emulator answers, as it does
  not while it draws: `wait_asleep()`, unless a frozen or stopped reader-hub holds the stage.
- Put a long scenario at the end of `SCENARIOS`: it is handed out first, instead of keeping one
  worker busy after the others are done.
- Give the full suite's duration on the workstation, before and after, in the pull request. Over
  3 min 30, first look for what is slow (each scenario's duration is printed), then try other
  values of `WORKERS`.

## `tools/emu state`

```
$ tools/emu state
ok {"dirs":["Flux","Livres","Readeck"],"level":null,"light":50.0,"notification":null,"radio":"off","sleep":null,"sleep_screen":false,"sleep_status":null,"status":"Synchronisé à 22 h 44","titles":["Notes from an Abandoned Orchard", …],"view":"home"}
ok {"level":null,"light":50.0,"notification":null,"page":876,"pages":3360,"layout":{"font_size":11.0,"ignore_document_css":true,"line_height":1.2,"margin_width":8},"note":false,"panel":false,"path":"b5310f4b…-a3a094a5ad0b.epub","question":null,"radio":"off","results":false,"search":null,"sleep":null,"sleep_screen":false,"sleep_status":null,"status":"Synchronisé à 22 h 44","sync_line":"Synchronisé à 22 h 44","view":"reader"}
```

`view` is `home`, `reader` or `other`. `notification` and `level` are the texts of the bottom and top
banners in sight, or null. `question` is null, or the reader-hub position question: its
`lines` and the centres of its `stay` and `go` buttons. `sync_line` is the text of the sync line of
the bars, or null without it. `layout` holds the settings common to every
book, `panel` whether the layout panel is open. `search` is the number of hits of the current
search, or null, `results` whether their list is open, `note` whether a footnote window is. `page` and `pages` are Plato's: byte offsets for EPUBs.

`light` is the frontlight's intensity, `radio` the simulated radio (`off`, `on` or `connected`).
`sleep` is null, `preparing`, `syncing` (the sleep sync),
`suspending` or `asleep`: `button power` puts the emulator to sleep
and wakes it as on the e-reader, but it never suspends; a long press quits it. `sleep_screen`: the sleep screen is shown,
over the view reported. `sleep_status`: the text of the banner along its bottom, or null.

The simulated radio switched off leaves the machine's network on. For a scenario without Wi-Fi,
stop reader-hub (a refused connection reads as no network) and hold back the simulated connection:
`tools/emu netup hold`, then `tools/emu netup release` reports it if the radio is on.
