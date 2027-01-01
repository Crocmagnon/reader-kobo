Table of Contents
=================

* [Home](#home)
   * [Navigation bar](#navigation-bar)
   * [Shelf](#shelf)
   * [Search bar](#search-bar)
      * [Field selectors](#field-selectors)
      * [State selectors](#state-selectors)
   * [Bottom bar](#bottom-bar)
* [Reader](#reader)
   * [Viewer](#viewer)
      * [Text Selection](#text-selection)
   * [Layout panel](#layout-panel)
   * [Bottom bar](#bottom-bar-1)
   * [Top bar](#top-bar)
* [Home &amp; Reader](#home--reader)
   * [Menus](#menus)
   * [Main menu](#main-menu)
   * [Top bar](#top-bar-1)
   * [Bottom bar](#bottom-bar-2)
   * [Keyboard](#keyboard)
* [Dictionary](#dictionary)
* [Input Fields](#input-fields)
* [Annex](#annex)
   * [Combination Sequences](#combination-sequences)

<!-- Created by https://github.com/ekalinin/github-markdown-toc -->

# Home

The following swipe sequences are recognized:

- Arrow west/east: go to the first/last page.
- Arrow north: set the current directory to the library's path.
- Arrow south: toggle the search bar.

## Navigation bar

This optional bar can be shown by swiping from the top bar to the shelf, and hidden by swiping from the shelf to the top bar.

This bar shows at most `max-levels` directory levels starting at the current directory. It can be used to navigate within the directory hierarchy.

- Tap to select/de-select a directory.
- Swipe north/south to resize.
- Swipe west/east to go to the next/previous page.

The selected directory is remembered for each library, and shown again after a restart. If it is gone, or is an empty reader-hub collection, its parent is shown instead.

## Shelf

This is a view of the books within the current directory.

- Swipe west/east to go to the next/previous page.
- Tap on a book entry to open it.

The following swipe sequences are recognized:

- Arrow west/east: go to the first/last page.
- Top or bottom left/right corner: go to the previous/next status change.

## Search bar

The input's text is interpreted as a regular expression, and a book will match if any of its title, subtitle, author, site, series or file path matches. A series is also matched with its number (`saga 2`, `Saga #2`). The file path of a reader-hub book, made of ids, is left out.

Case, accents and ligatures are ignored: *etat* finds *État*, *coeur* finds *Cœur*, *l'ete* finds *L’Été*. When the input holds none of `\ . * + ? ( ) [ ] { } | ^ $`, punctuation other than the apostrophe is ignored too: *jean-paul* and *jean paul* find one another.

One can target specific fields or states using selectors. A selector is a sequence of characters that starts with a single quote and is followed by a letter which represent a field or a state.

### Field selectors

The text that will be searched for is given after the selector.

- *t*: title.
- *u*: subtitle.
- *a*: author.
- *y*: year.
- *l*: language.
- *p*: publisher.
- *s*: series.
- *e*: edition.
- *v*: volume.
- *n*: number.

### State selectors

An exclamation mark can be prepended to a state selector's letter to invert its meaning.

- *R*: reading.
- *N*: new.
- *F*: finished.
- *A*: has annotations.
- *B*: has bookmarks.
- *O*: opened after the given date and time.
- *D*: added after the given date and time.

## Bottom bar

Tap and hold the next/previous page icon to go the last/first page.

Tap the library label to bring up the library menu.

# Reader

## Viewer

The screen is divided into nine regions:

![Touch Regions](../artworks/touch_regions.svg)

Tap gestures by region:

- *WS* (West Strip):
	- Normal Mode: previous page.
	- Search Mode: previous results page.
- *ES* (East Strip):
	- Normal Mode: next page.
	- Search Mode: next results page.
- *CR* (Center Rectangle) and *SS* (South Strip): toggle the top and bottom bars.
- *NS* (North Strip): bring up the book menu.
- *NWC* (North-West Corner): previous location.
- *NEC* (North-East Corner): toggle bookmark.
- *SWC* (South-West Corner): toggle the frontlight in normal mode (the table of contents stays reachable from the bars), previous page in search mode.
- *SEC* (South-East Corner): go to page in normal mode, next page in search mode.

While reading EPUB or HTML, tap the bottom edge of the screen to toggle the progress bar.

In an EPUB, tap the number at the right end of the mini progress bar to switch
between turns left in the chapter (➤, the default) and turns left in the book
(◆). Hold the number to make that choice the default for other books. reader-kobo
remembers a different choice for an individual book.

You can also tap or hold the label while it shows `-- ➤` or `--- ◆`. The
dashes remain until an exact count is available. In chapter mode, the mini
bar shows the book count for eight seconds when reader-kobo finishes calculating
it, then returns to the chapter count. Reopening a book with a saved count
skips the preview. Changing the counter leaves page numbers, bookmarks and
the progress bar itself unchanged.

Swipe west/east to go to the next/previous page.

Rotate to change the screen orientation (one finger is the center, the other describes the desired rotation with a circular motion around the center: the two fingers should land and take off simultaneously).

The following swipe sequences are recognized:

![Swipe Sequences](../artworks/swipe_sequences.svg)

- Arrow west/east: go to the previous/next chapter in normal mode, the first/last results in search mode.
- Arrow north/south: start searching text backward/forward.
- Top left/right corner: go to the previous/next bookmark.
- Bottom left corner: toggle the frontlight.
- Bottom right corner: toggle the dithering mode.

The following diagonal swipe sequences are recognized:

- to northeast ↗ : toggle inverted mode
- to southwest ↙ : go back to home screen
- to northwest ↖ : rotate screen 90 degrees counterclockwise
- to southeast ↘ : rotate screen 90 degrees clockwise

Simultaneous swipe sequences:

- Cross (east arrow with the left hand, west arrow with the right hand): go back to the home screen.
- Diamond (west arrow with the left hand, east arrow with the right hand): toggle the top and bottom bars.
- Top left/right multi-corner: go to the previous/next annotation or highlight.

### Text Selection

To select text, tap and hold the first or last word of the selection. Wait for the selection feedback. Move your finger on the other end of the selection and lift it. If you've made a mistake, select *Annoter*, then *Ajuster la sélection*, and tap on the correct ends; tap and hold the selection when you're done.

### Images

In EPUB and HTML books, tap and hold an image to show it as large as the screen allows, in the book's orientation. The image turns when you turn the device, as the rotation lock allows, so a landscape image fills more of the screen when you turn the device sideways. Tap, swipe or press a page button to go back to the book; if you turned the device, the book then takes its new orientation.

## Layout panel

In EPUB and HTML books, *Aa* in the bottom bar opens the layout panel: size, line height, margins, weight, font, alignment and the book's style. The page above shows each change. Tap the value of size, line height, margins or weight to type it: a comma or a point, a minus sign for a negative weight; a value out of bounds is brought to the bound, and a text that is not a number changes nothing. Tap above the panel to close it; the page buttons still turn pages while it is open, and a rotation or going to sleep closes it. Changes come back to the place you were reading before the first of them, even after closing and opening the panel again, unless you moved in the book since: a page turned, even there and back, a jump, or a position taken from another e-reader. Closing the book forgets that place.

These settings are common to all books and saved in the `[reader]` section of `Settings.toml` when the panel closes. The values a book was given by an earlier version are kept in its reading state and ignored. The display of the progress bar remains per book.

*Graisse* goes from -3.0 to +3.0 in 0.5 steps: negative lightens, positive boldens, and zero keeps the font's original strokes. It preserves the text layout. Its units are pixels at 300 DPI, scaled for the device.

*Style du livre* is *Oui* or *Non*; a tap switches it. *Oui* applies all of the book's CSS. *Non* leaves out its margins, sizes, fonts and alignment, and keeps its italics, bold, small caps, underlining and strikethrough, superscripts and subscripts, and the text it hides. It also removes the blank between two dialogue lines: a paragraph that opens with a dash (`—`, `–`, `―`, or `-` and a space) sticks to the paragraph just before it when that one opens with a dash or a quotation mark (`«`, `“`, `„`, `"`). It is `ignore-document-css` in `Settings.toml`: `true` for *Non*. Either way, underlined and struck through text is drawn as such (`text-decoration`, `<u>`, `<ins>`, `<s>`, `<del>`, `<strike>`), links included when the book underlines them.

## Bottom bar

In EPUB and HTML books it holds *Aa*, the chapter, the location and search. Tap the location to show or hide the slider above it; on the slider, *n°* asks for a location. While you drag, the slider shows the location aimed at, redrawn a few times a second at most, and the arrow on its right leads back to the place you left. Pages made on the fly (list of annotations) have no *Aa*.

In a reader-hub book, a line above this bar tells how the sync goes, as on the home view (*Synchroniser* before there is anything to tell). Tap it to sync. While it is in sight, a sync asked by hand shows no message; close the bars and you are told how it ends. The search hides it.

In an EPUB, `ℓ 43.5 / 380` gives your current location to one decimal place
and the book’s total length rounded to a whole number. One location represents
2,048 bytes of uncompressed source text, including markup. Locations stay the
same when you change the font or margins. The table of contents shows the
starting location of each chapter and subsection on the right.

Only EPUB books are read. A PDF or another format listed by an earlier version stays listed, with its file and reading state, and says it is not supported when tapped.

The expanded bottom bar shows how many page turns remain in the current
EPUB chapter. It shows zero on the last screen and leaves the count blank
when the exact number is unknown. The mini progress bar shows dashes instead.

By default, reader-kobo displays the first page, then paginates the EPUB in the
background. It counts the remaining turns in your current chapter first,
even when the chapter spans many files. If you jump ahead or back, reader-kobo
finishes the file in progress, then prioritizes your new chapter. It keeps
the work already done. Changing the font size or another layout setting
starts a pass for the new layout.

To disable whole-book pagination, set `idle-pagination = false` under
`[reader]` in `Settings.toml`. Only in this mode does
`chapter-endpoint-lookahead-files` limit how many extra files reader-kobo can
lay out to count chapter turns. The default is `3`. Continuation files
and the file containing the next chapter's start share this allowance.
If the gap exceeds it, reader-kobo skips the extra work. Set it to `0` to use
existing layouts only. The former name `chapter-page-count-extra-files`
is still accepted.

Full-text search also reuses cached EPUB layouts. You can start searching
while pagination is still running. When you reopen a fully paginated
book, reader-kobo reads the saved counts immediately and rebuilds any missing
layouts as you reach them.

reader-kobo keeps the five most recently used layouts per book, including partial
layouts. When the library cache exceeds 512 MiB or 33% of free space, reader-kobo
removes cached layouts one book at a time, starting with the book you opened
least recently. This leaves your books, bookmarks and reading positions intact.

Each reader-kobo update lays every book out again, at its next opening. After
replacing fonts, you can clear the layout cache by placing an empty
file named `INVALIDATE_LAYOUT_CACHE` at the top level of the USB drive.
On its next launch, reader-kobo clears the layout caches of all available libraries
and removes the file. reader-kobo rebuilds the layouts as you read.

A centered timer sized to `max(screen width, screen height) / 15` appears before EPUB loading/navigation predicted to take
roughly 150 ms or longer. The prediction uses uncached HTML size; actual time
also depends on styles, images, and typography. The dial has a filled face and overlays the page without an outer background and disappears when the
page is drawn.

In other documents, tap and hold the next/previous page icon to go to the next/previous chapter.

## Top bar

Tap the title label to bring up the book menu.

# Home & Reader

Tap the top left (NW) and bottom right (SE) corners together to do a full screen refresh.

Tap the bottom left (SW) and top right (NE) corners together to take a screenshot.

## Menus

You can select a menu entry *without closing the menu* by tapping and holding it.

## Main menu

The menu icon at the right of the top bar opens it:

- *Rotation*: what the gyroscope may do (*Auto*, *Portrait*, *Paysage*, *Ignorer*), and the screen orientation.
- *Sens des boutons*.
- *Lecteur USB*.
- *Système*: *À propos*, *Informations système*, *SSH* ([if the firmware has the server](SSH.md)), and two troubleshooting screens, *Événements tactiles* and *Valeurs de rotation*. The arrow in the middle of the screen leads back from *Événements tactiles*; *Valeurs de rotation* closes once you have tapped every mark it shows.
- *Quitter*: *Relancer*, *Redémarrer* and *Quitter*.

The Wi-Fi setting is behind the Wi-Fi icon of the top bar, *Inverser les couleurs* in the frontlight window.

## Top bar

The frontlight can be toggled by holding the frontlight icon. Tapping it opens the frontlight window: the intensity and warmth sliders, and *Inverser les couleurs*. Tap outside the window to close it.

## Bottom bar

Tap the page indicator to go a specific page.

## Keyboard

The *ALT* and *MAJ* keys can be locked by tapping them twice.

The *COMP* (combine) key can be used to enter special characters, e.g.: `COMP o e` produces `œ` (cf. [Combination Sequences](#combination-sequences)).

A tap and hold on the delete or motion keys will act on words instead of characters.

Tap and hold the space bar to bring up the keyboard layouts menu.

Keyboard layouts are described through a JSON object with the following keys:

- *name*: displayed in the keyboard layouts menu.
- *outputs*: list of output keys for each modifier combination (*none*, *shift*, *alt*, *shift+alt*).
- *keys*: description of each key on the keyboard. The following special key names (and abbreviations) are recognized: *Shift* (*Sft*), *Return* (*Ret*), *Alternate* (*Alt*), *Combine* (*Cmb*), *MoveFwd* (*MoveF*, *MF*), *MoveBwd* (*MoveB*, *MB*), *DelFwd* (*DelF*, *DF*), *DelBwd* (*DelB*, *DB*), *Space* (*Spc*). *▢* is used to indicate an output key.
- *widths*: width/height ratio for each key. The key gap's ratio is 0.06.

# Dictionary

*Dictionary* is launched from the *Reader* view by tapping and holding a word or by making a text selection and tapping *Dictionnaire* in the selection menu. On a highlight, tap and hold it then tap *Dictionnaire* to look up the first words of the highlight, or keep holding to look up the word under your finger. The top-left *back arrow* leads back to the book.

A word written after a French elision (*l'homme*, *qu’il*, *lorsqu'elle*) is looked up whole first, then without the elided word; either apostrophe works.

Dictionaries will be searched recursively in the `dictionaries` directory. The supported format is *dictd*: `.dict.dz` (or `.dict`) and `.index`. The dictionary definitions can be styled by creating a stylesheet at `css/dictionary-user.css`. The definitions that aren't formatted with XML are wrapped inside a *pre* tag. The font size and margin width can be changed in the `[dictionary]` section of `Settings.toml`.

On a Kobo, `tools/install_dictionaries.py`, run on a computer while the e-reader is shared over USB, installs free French and English dictionaries, all under CC BY-SA 4.0: [reader.dict](https://www.reader-dict.com)'s *Wiktionnaire (fr)* and *Wiktionary (en)* (definitions, etymology-free, with inflected forms; about 70 MB each) and [WikDict](https://www.wikdict.com)'s *WikDict fr-en* and *WikDict en-fr* (translations, in the *StarDict* format; the script gives them a *dictd* index). It downloads them into `~/.cache/reader-kobo/dictionaries`, replaces those already installed, and ties each one to its language in `Settings.toml`. The dictionaries are not part of the package: an over-the-air update keeps them, and installing them again (`--refresh` to download their new versions) needs the e-reader connected.

The script writes each index sorted, with the code reader-kobo reads it with, so it needs the repository's Rust toolchain: a word is then found on the e-reader without loading the index. Any other index is loaded whole at the first definition looked up, which takes several seconds in a large dictionary, and stays in memory until reader-kobo restarts. To sort another dictionary's index, run `cargo run --release -p plato-core --example sort_index -- <index> <sorted index>` and replace the index with the result; do it again whenever the dictionary changes. A dictionary installed before this has to be installed again.

A search that takes long, such as an approximate one in a large dictionary (tried when the word itself is not found), shows a clock and an *Annuler* button.

You can select the search target by tapping the label in the bottom bar. You can set the input languages of a dictionary by tapping and holding the target's label. You can then provide a comma-separated list of IETF language tags (e.g.: *en, en-US, en-GB*). The book's language is compared by its primary language, ignoring case: *fr-FR*, *fra* and *French* all match *fr*.

You can toggle the fuzzy search mode by tapping the related entry in the search menu (brought up by tapping the search icon). If it's enabled, the headwords that differ only slightly ([Levenshtein distance](https://en.wikipedia.org/wiki/Levenshtein_distance) ≤ 1) from the current query will be considered matches.

# Input Fields

Tapping an input field will:
- Focus the input field if it isn't.
- Move the cursor under your finger if it is.

Tap and hold inside an input field to bring up the input history menu.

# Annex

## Combination Sequences

	o e   œ       a `   à       u "   ű       ] ]   ⟧
	O e   Œ       e `   è       o "   ő       + -   ±
	a e   æ       i `   ì       U "   Ű       - :   ÷
	A E   Æ       o `   ò       O "   Ő       < =   ≤
	c ,   ç       u `   ù       z .   ż       > =   ≥
	C ,   Ç       A `   À       Z .   Ż       = /   ≠
	a ;   ą       E `   È       t h   þ       - ,   ¬
	e ;   ę       I `   Ì       T h   Þ       ~ ~   ≈
	A ;   Ą       O `   Ò       a o   å       < <   «
	E ;   Ę       U `   Ù       A o   Å       > >   »
	a ~   ã       a ^   â       l /   ł       1 2   ½
	o ~   õ       e ^   ê       d /   đ       1 3   ⅓
	n ~   ñ       i ^   î       o /   ø       2 3   ⅔
	A ~   Ã       o ^   ô       L /   Ł       1 4   ¼
	O ~   Õ       u ^   û       D /   Đ       3 4   ¾
	N ~   Ñ       w ^   ŵ       O /   Ø       1 5   ⅕
	a '   á       y ^   ŷ       m u   µ       2 5   ⅖
	e '   é       A ^   Â       l -   £       3 5   ⅗
	i '   í       E ^   Ê       p p   ¶       4 5   ⅘
	o '   ó       I ^   Î       s o   §       1 6   ⅙
	u '   ú       O ^   Ô       | -   †       5 6   ⅚
	y '   ý       U ^   Û       | =   ‡       1 8   ⅛
	z '   ź       W ^   Ŵ       s s   ß       3 8   ⅜
	s '   ś       Y ^   Ŷ       S s   ẞ       5 8   ⅝
	c '   ć       a :   ä       o _   º       7 8   ⅞
	n '   ń       e :   ë       a _   ª       # f   ♭
	A '   Á       i :   ï       o o   °       # n   ♮
	E '   É       o :   ö       ! !   ¡       # s   ♯
	I '   Í       u :   ü       ? ?   ¿       % o   ‰
	O '   Ó       y :   ÿ       . -   ·       e =   €
	U '   Ú       A :   Ä       . =   •       o r   ®
	Y '   Ý       E :   Ë       . >   ›       o c   ©
	Z '   Ź       I :   Ï       . <   ‹       o p   ℗
	S '   Ś       O :   Ö       ' 1   ′       t m   ™
	C '   Ć       U :   Ü       ' 2   ″       
	N '   Ń       Y :   Ÿ       [ [   ⟦       

Menus use the available space above or below their anchor, with a small screen-edge clearance. Additional columns and a “Plus” submenu appear only when entries exceed the available height and width.

### Search results list

Book search opens a results list immediately and adds matches as they are found.
Results are grouped by chapter when chapter information is available. Each result
shows a bold page location and a context snippet with the matching text highlighted
inline. The search term appears at the upper left. Libra displays six results per
page, with whitespace between chapter groups.

Use *Préc.*/*Suiv.*, swipe, or the hardware page buttons to browse the list. Tap a result
to open its book page. The right-aligned **Livre »** footer control opens the book
without selecting a different result. Tap the **« nn trouvés…** or **« nn résultats**
link in the book's results bar to return to the same list page.

Before the first result arrives, the list displays **Recherche : <term>**. The
upper-right Stop button stops scanning and preserves the results. After scanning
stops or finishes, it becomes Close; tapping Close exits search mode and returns
to the book. Search results remain interactive while scanning continues.

In book search mode, the top status bar and ordinary page arrows are hidden.
The results bar shows **nn trouvés…** while scanning and **nn résultats** when
stopped or complete. Page labels use lowercase **page** and omit percentages.
Stop/Close appears immediately at the upper right. The search input bar retains
its original smaller X.
