# Changelog

All notable changes to FontNest are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the version numbers follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

FontNest reads this file to show its release notes in the app. It pulls the copy from the `main`
branch so it can show notes for versions newer than the one you have installed, and falls back to
a bundled copy when you are offline.

## [Unreleased]

## [0.2.0] - 2026-12-08

### Added

- FontNest can now be reshaped from a folder of plain files. Open folder in Settings takes you
  there, and saving a file in it changes the window within a second. Themes can change every
  color, paint the window with gradients or images, blur what shows through, round the corners and
  set the interface fonts. Layouts move the navigation, the view and any panels around.
  `keys.json` rebinds every shortcut, and specimen templates add waterfalls, paragraphs, posters
  and type scales to the preview. The folder comes with a guide and a working example of each.

- Mods add panels of your own to the window: notes on a family, a list of recent installs, whatever
  you write. They are small JavaScript files that run in a sandbox with no access to your files,
  the network or the rest of the app, and a mod does nothing until you enable it and approve what
  it asks for. No mod can install or remove a font; the most it can do is open the same review you
  would.

- Ctrl+K opens a command palette that runs any command, switches theme or layout, and finds a
  family by name.

- A theme that would make text hard to read is refused with the reason, and a file with a mistake
  never takes effect: FontNest keeps the last version that worked and writes what went wrong next
  to it. Ctrl+Alt+Shift+Esc always puts the shipped look back.

- Settings now lists every font FontNest has installed on this computer, from Discover or from a
  file you imported, and each one can be removed on its own rather than a whole family at a time.
  Removing has never deleted anything: the file is moved into FontNest's own data and taken out of
  service. What is new is that the app remembers it, so a font you removed is listed as set aside
  with when it went, and Put back returns it. A font whose set-aside copy has been changed since is
  refused rather than put back, and one you have installed again by other means is left alone.
  Put back also refuses when another font has taken the name this one was registered under, so
  it never knocks that font out of service. Set-aside fonts show what they are holding, and Delete
  frees that space for good. It asks first, because it is the one thing in FontNest that cannot be
  undone. Both are written down before they start, like installing and removing, so if FontNest
  is closed or crashes halfway through, the next launch finishes the job or puts things back.

- You can install font files you already have. Import fonts in the library takes single files or a
  whole folder, and before anything is written it shows you what it found: the family and style
  inside each file, its version, what the font itself says about its licence and embedding, how
  big it is, and the name it would be installed under. Files that cannot be installed say why,
  each in its own words: a collection or a web font can be previewed but not installed, a file
  that will not parse is named as such, one already installed is left alone, and a font the
  system owns is never claimed. Fonts install for your account only, and each file stands on its
  own, so one bad file in a folder of twenty does not undo the nineteen that worked. As with
  Discover, the whole operation is written down before it starts, so closing the app mid-import
  leaves nothing half installed. An imported font is removed from Settings like any other font
  FontNest installed.

- FontNest reopens where you left it. The window comes back at the size and position you gave it,
  maximized if that is how you closed it, and the app returns to the view you were last on with
  your search, filters, sort order and place in the list still there. If you closed it on a screen
  that is no longer plugged in, it keeps the size and comes back on a screen you can see, rather
  than opening somewhere you cannot reach it. A font you had open that has since been uninstalled
  is not reopened, and you land on the library instead of an empty panel.

- Every family in Discover has an Install button on its row now, so you don't have to open the
  family first. It opens the install review with every style selected. Turn on Quick install in
  Settings and the same button installs the whole family straight away. Every file is still
  checked against FontNest's list before anything is installed, and a family that shares its name
  with one already on your computer still stops at the review, which tells you why.

- You can look closely at a font in Discover before you install it. Open a family there and
  choose Open preview, and it opens in the same inspector your installed fonts use: the type
  tester, every style, variable axes, the character grid, glyph outlines, metrics, names and the
  parser export. The family is also saved as a tab in the sidebar next to your library fonts, with
  its own icon and a "not installed" note so you can tell the two apart, and the tab is still
  there the next time you open FontNest. To keep a family for later without opening it, press the
  plus at the end of its row, the same as in your library; the list stays where it is. Each file
  is downloaded and checked only when the part of the page that needs it comes into view, and
  nothing is installed by looking. The preview has an
  Install button of its own, which opens the same review as the one on the row and follows Quick
  install the same way. Once the family is installed the tab stays as it was, says Installed, and
  Show in Library takes you to the copy on your computer.

- A damaged font ledger is no longer a dead end. When FontNest finds its record of the fonts it
  installed damaged, Settings offers to rebuild it, and shows you first what the new one would
  list: the fonts from the last copy FontNest saved that are still on this computer exactly as it
  left them, and any font in your font folder whose file shows FontNest installed it. Anything it
  cannot be sure of is left out and stays where it is. Nothing is rebuilt until you say so, no font
  is installed, moved or removed, and the damaged ledger is kept in FontNest's data folder rather
  than deleted. Afterwards installing and removing work again without a restart. To make this
  possible FontNest now saves a copy of the ledger after every install, import and removal, and
  keeps the latest from each of its last four sessions.

- FontNest manages fonts on Linux now, not only on Windows. Installing from Discover, importing
  files you already have, removing, putting back and deleting all work there, with the same
  checks and the same record of every change. Your fonts go into a folder of FontNest's own inside
  your font folder (`~/.local/share/fonts/FontNest`), so they stay apart from fonts you or another
  program put there, and FontNest still removes only what it can prove it installed. An
  application that was already open may need reopening before it lists a new font.

- You can download FontNest for Linux. Every release has an AppImage, a `.deb` for Debian and
  Ubuntu, and an `.rpm` for Fedora and openSUSE. The AppImage updates itself the way the Windows
  app does: Settings offers the new version, checks its signature, puts it in place and restarts.
  Installing a `.deb` or `.rpm` takes your administrator password, and FontNest never asks for
  that, so those copies tell you when a new version is out and open the release page for you to
  download it. A copy you got some other way, from your distribution or built yourself, says its
  updates come from wherever you got it, rather than reporting a failed check.

### Changed

- Your settings are FontNest's own now, not the web view's. They used to live in browser storage,
  which meant no version, no repair, and nothing to stop them vanishing if that storage was ever
  cleared. FontNest keeps them in its own file beside the font ledger, written the same careful
  way: an interrupted write cannot leave half a file, a file it cannot read is set aside rather
  than deleted and the app tells you it started fresh, and settings written by a newer version are
  left alone instead of overwritten. If you open an older FontNest after a newer one, it says so,
  and anything you change lasts until you quit rather than being saved over the newer settings.
  The saved window position is treated the same way. Your existing settings move across the first
  time you open this version, so there is nothing to redo.

- FontNest now carries the two typefaces its interface is designed in, so the app looks the same
  on every machine instead of falling back to whatever the computer happens to have installed. Geist
  arrives as a variable font, so the weights the interface asks for are the weights you see, and a
  face labelled italic is set in a real italic rather than a slanted copy. The quiet moments, no
  fonts found and no conflicts found, are set in Instrument Serif. Nothing here needs a network
  connection, and neither typeface joins your catalogue or can be installed from it.

- The window gives more of itself to your fonts. In Your fonts and Discover the list now starts
  at the very top: the title, Import and Preview a font, the filters, the sort order and the
  specimen controls have moved into a panel on the right. Each filter has its own row there, so
  you can see what is on without opening anything.

- That panel folds down to a narrow strip of icons, the way the sidebar on the left does. Use the
  handle on its edge, the right-click menu, or Ctrl+Alt+B, and FontNest remembers how you left
  it. Folded, the strip still has Import and Preview a font, shows how many filters are on, and
  opens the panel at filters, sort or specimen. On a narrow window the panel opens over the list
  instead of squeezing it.

- The rows between specimens are tighter. The preview text field only appears when you choose
  Your text, and Reset all only when there is something to reset.

- There is one search box now, in the title bar. It searches your fonts, or Google Fonts while
  Discover is open, and `/` still jumps to it. The second box that used to sit under each heading
  is gone.

- Settings, Conflicts and What's new have smaller headings without the extra lines above and
  below them, and the switches in Settings are only as wide as their labels. A family's preview
  lists its facts on one line rather than as a row of pills.

- The sidebar button that scans your fonts is now called Scan again, and Settings sits beside it
  at the foot of the sidebar as well as behind the gear in the title bar. The title bar only shows
  the scan status while a scan is running.

- Asking for a rescan while one is still going, with the shortcut or from a mod, no longer starts
  a second scan beside it. You get the result of the scan that was already running. If a font was
  installed or removed in the meantime, FontNest scans once more when that one ends, so the list
  you get always includes the change.

- You can remove, put back or delete several fonts in Settings without waiting for each one.
  FontNest works through them in the order you clicked. Every row says what is happening to it,
  and if something could not be done the reason stays on that row. Before, clicking a second font
  while the first was busy did nothing at all.

- Installing from Discover is quicker. A family's files now download a few at a time over
  connections FontNest keeps open, instead of one by one with a fresh connection each. Other apps
  are told about new fonts without FontNest waiting on each of them in turn, which used to cost up
  to a second per busy app for every file, and importing and removing fonts gain from that too. The
  Install button is ready again as soon as the font is in place, while your list of fonts catches
  up in the background.

- FontNest now checks its own record of the fonts it installed every time it starts, together with
  the folder it installs fonts into and the one it keeps removed fonts in. If the record is
  damaged, or one of those folders has been replaced by a file or by a link to somewhere else,
  installing and removing are switched off for that session and Discover says why. Browsing and
  previewing carry on as usual, and fonts that are already installed stay as they are. The same
  goes for a start where FontNest cannot finish putting right a change that was interrupted last
  time. It used to note the problem in its log and carry on.

### Fixed

- Discover read a family's ExtraBold and UltraBold styles as plain Bold, so the specimen could be
  drawn in the wrong cut when you set its weight to 700 or 800. Each style now counts as the
  weight it is.

- Two notes under the glyph drawing in the inspector showed stray symbols where an ellipsis and a
  dash should have been. They read properly now.

- A font that lost its Windows registration could not be removed. FontNest refused, saying Windows
  no longer had it registered, and since the file was still sitting in your font folder there was
  no way to get rid of it except by hand. A missing registration means the font is already out of
  service, not that it stopped being FontNest's to take back, so it is now removed and set aside
  like any other. A registration that points at a _different_ file is still refused, because
  removing that one would take another font out of service.

- Some fonts could not be removed at all, with FontNest saying its record did not match where
  the font actually was. Windows writes the same path two ways, a plain one and a longer form,
  and a font recorded the longer way never matched the file it named. They match now, whichever
  way the path was written down. The same goes for a font that was removed and put back on a
  computer where Windows reaches your font folder by two different paths, for example after a
  profile was moved to another drive.

- The Sort button no longer looks switched on when it is set to its default order, so a
  highlighted control really does mean something is narrowing or reordering the list.

- FontNest now keeps a small log on your computer in every version, not only in development
  builds. It holds at most about 3 MB, stays in FontNest's own log folder and is never sent
  anywhere, and it records things like FontNest starting in read-only mode, which helps when
  something goes wrong.

- Which release notes you have already seen is now kept in FontNest's own settings. Clearing the
  app's web storage no longer makes the next launch act like a first one.

- A crash or power cut halfway through installing a font could leave a hidden temporary file in
  your font folder. The next start now clears it away with the rest of the unfinished install.

- Changes to your fonts can no longer run over each other. Installing, importing, removing, putting
  back and deleting now take turns, so two of them can't claim the same file or the same Windows
  registration at once. Downloads still run side by side. If an earlier change failed partway and
  is waiting for the next start to put things right, FontNest leaves that font alone until then and
  tells you to restart.

- Asking for something that is already done no longer ends in a false error. Deleting a font that
  was already deleted used to say it was still there. Delete also only ever removes the copy you
  were asked about, never one set aside since.

- An application update waits for font changes to finish before it closes FontNest, instead of
  cutting one off halfway.

- Removing a font, or putting one back, while another program had its file open could leave a
  second copy behind. After a failed Put back that copy sat in your font folder with nothing
  listing it, and FontNest then failed to tidy it up at every start until it stopped trying. A
  move that cannot finish now undoes itself, so the font stays where it was and you can try again
  once the other program lets go.

- If an install or an import was cut short at the wrong moment, the next start could remove a font
  file that was already in your font folder under the name FontNest was about to use, even though
  FontNest had not put it there. An install now stops before it begins when that file exists, and
  leaves it alone.

- On Linux every preview was drawn in a stand-in font instead of the font it was meant to show,
  in the library, in Discover and in the glyph grid alike. The window was turning away the fonts
  FontNest handed it. Previews show the real font now, and a theme's images load there for the
  same reason.

- FontNest no longer talks about Windows when it is running somewhere else. A font the system
  owns was said to belong to Windows, and Install promised to add a family to your Windows
  account. What it says now describes the computer it is on.

### Security

- FontNest now asks Windows where your personal font folder is, rather than trusting a setting any
  program that starts it could change. The same goes for the system font folder it never imports
  from.

- Every request the window makes to FontNest is now checked to come from FontNest's own window
  before anything happens. Reading your fonts, your settings and the Google Fonts list used to
  skip that check.

## [0.1.5] - 2026-09-14

### Added

- Discover can now remove fonts it installed. Open a family you have installed and Remove takes
  its files back out of Windows for your account.
- Before it removes anything, FontNest checks that the file really is one it installed, and it
  does not take its own records for that. It works out where the file should be from the
  catalogue built into the app, then reads the file itself: the name, the folder it sits in, the
  bytes it holds and what Windows currently has registered for it all have to agree. A file that
  has been swapped, moved, linked somewhere else or that Windows protects is left exactly where
  it is, and the app tells you which files it kept and why.
- Removing a font does not delete it. The file is moved into a folder inside FontNest's own data,
  so it is still on your computer if you change your mind, although the app has no button to put
  it back yet. As with installing, the whole removal is written down before it starts: if FontNest
  is closed or killed halfway through, the next launch puts the fonts back.

### Changed

- A font now keeps the same identity when its file is renamed or moved to another folder on the
  same drive. FontNest used to name each font after where it sat on disk and each family after how
  its name was spelled, so renaming a file, or a family arriving under a slightly different
  spelling, quietly turned it into a different font: a saved family stopped matching and the
  preview you had open pointed at nothing. Fonts are now identified by the record your filesystem
  keeps for the file, which a rename does not change, and FontNest writes that down so the answer
  survives a restart. Two copies of the same font installed in two places still count as two
  fonts, which is what the Conflicts view is there to show you. One-off cost of the change: saved
  families from an older version are cleared, so you will need to save them again.

- Installing fonts from Discover is now crash-safe. FontNest writes down every file it is about to
  place and every registry entry it is about to make before it touches either, and only records
  the install once all of it succeeded. If the app is closed, killed or loses power halfway
  through, the next launch reads that note and puts your computer back the way it was, so you are
  never left with fonts that are half-installed and that FontNest cannot see or remove. Discover
  tells you when it has cleaned something up, and says so plainly in the rare case it could not.
- The character grid, the glyph drawing and the metric chart in a font's preview now draw the
  selected face's own file rather than asking your system for the family by name. This matters
  most for coverage: your system used to quietly borrow a character from another font when the
  face was missing it, so a character could look supported when it was not. Anything the face
  does not have now shows as missing, and a face that has no real bold or italic is no longer
  faked into one. If the file cannot be loaded for some reason, the grid says so instead of
  pretending.
- Fonts that share a file with others (Cambria, Yu Gothic and the rest of the .ttc collections)
  now preview as the face you picked. Previously the preview fell back to the first face in the
  file, so choosing a different style could leave the specimen unchanged.

- FontNest now keeps a version stamp on the record of the fonts it installed for you, and upgrades
  that record in one step that either finishes or leaves it exactly as it was. Records written by
  earlier versions are picked up as they are, with nothing lost.
- If that record cannot be opened, or was written by a newer FontNest than the one you are running,
  FontNest stays open as a read-only library: you can browse, preview and inspect everything, but
  installing is switched off and Discover says why rather than letting an install fail halfway.
  The same happens when a second FontNest is already running, so two copies can never install or
  remove fonts at the same time.

- Parser JSON is now a capped sample of a face instead of a full dump. It carries up to a few
  thousand glyphs and Unicode mappings, tells you how many the face actually has, and lists the
  totals under `limits` in the snapshot itself. Copy JSON still gives you the whole thing.

- The window shrinks a lot further now (down to 520px wide), so you can snap FontNest to a third
  of the screen or park it beside your design tool. The compact layouts were already written, the
  window just refused to get small enough to reach them.
- The sidebar stays a sidebar at every window size. It narrows to an icon rail when there is not
  much room instead of folding into a strip along the top, so the navigation is where you left it
  no matter how you resize.
- Typing in a specimen no longer writes your settings to disk on every keystroke, and previewing
  one font after another no longer keeps every font you looked at loaded for the rest of the
  session.
- Previews in Discover are no longer carried into the view as text. A font file used to be encoded
  into the message that delivers it, which made it about a third larger and put a copy inside the
  page itself. Discover now fetches the font from FontNest's own internal channel using a handle
  that means nothing outside the app, the same way previews of your installed fonts already work,
  and a family you have already looked at is served from what is already in memory instead of being
  read again. Scrolling a long list of families is lighter on memory as a result.

### Fixed

- Opening Parser JSON on a big font, a CJK family for instance, used to hang FontNest while it
  built one enormous document, and every other font action queued up behind it. The snapshot now
  arrives in pieces with a progress readout, the rest of the app stays responsive while it loads,
  and closing the panel or moving to another face stops the work rather than finishing something
  nobody is waiting for.
- The preview size slider now goes all the way down. Anything you set below 40px used to draw at
  40px anyway, so the readout said one thing and the specimen showed another.
- What's New lost the 0.1.4 heading, so everything that shipped in 0.1.4 was listed as unreleased
  and the 0.1.4 release itself was missing from the list. Both are back where they belong.

## [0.1.4] - 2026-08-07

### Added

- Every font now says where it came from. Fonts that ship with your operating system are labelled
  System font, the rest are labelled Installed (your account) or All users, and a family whose
  styles come from more than one place reads Mixed sources. The label shows up in the library list,
  the inspector, the font preview page, and the Conflicts view, which now also tells you when part
  of a duplicated family belongs to the operating system and should be left alone. The library's
  Source filter is now an Origin filter, so you can narrow the list to just the fonts you installed.
- Variable fonts are marked as such in the library, the font preview page, and the style lists, so
  you can tell at a glance which families cover a range of weights or widths from one file. A new
  Technology filter narrows the library to variable or static families, and searching for
  "variable" finds them too.

- Discover can sort by Trending or Most popular, so you can see what the rest of the world is
  picking up instead of scrolling an alphabetical wall of 1,928 families. Trending is now what
  you land on when you open Discover.

- Discover has a Weight slider too, and it fetches what it needs to be honest about it. A family
  that ships a variable file moves through its real weight range. A family that ships one file per
  weight downloads the cut closest to where you put the slider, and if it has no cut that close,
  the specimen says which one you are looking at instead of letting the web view fake a bold.
- The library toolbar has a Weight slider next to Size. Drag it and every specimen in the list
  redraws at that weight. Variable families move through their whole range, families that only
  own certain weights fall back to the closest one they have and say which, and Reset all puts it
  back to Regular. That "Closest cut" note shows up as you drag and fades out once you have read
  it, in both Library and Discover.
- The font preview page now shows a variable font as a range of weights instead of a single row.
  It samples the weight axis at the usual named steps (Thin through Black) that fall inside the
  font's range, plus the exact ends, and draws a real specimen at each one. Fonts that carry other
  axes such as width, optical size, or slant also get a row of sliders that redraw the big sample
  live, with a button to put every axis back to its default. Dragging the weight, or any axis,
  now moves the type smoothly through the whole range instead of jumping between fixed cuts,
  because the preview reads the font's own file rather than the handful of named instances
  Windows hands the web view.

### Changed

- The controls at the top of the font preview page now follow whatever you are reading. Over the
  big sample they set its size and weight; in the styles the same bar switches to row size and
  drives those rows; in the characters it resizes the glyph grid and keeps the Basic and Full set
  toggle in reach. The slider is always changing something on screen instead of sitting dead, and
  the controls that used to sit in a section heading no longer scroll out of reach as you read.

- Every row in the library has a small plus button now. It drops the family straight into your
  saved previews in the sidebar without opening anything or losing your place, and turns into a
  tick you can click again to take it back out.
- Opening a family in the library shows something worth reading. The panel used to repeat the
  origin, format, style count and spacing already printed on the row above it, then finish with a
  grid of fifteen letters that told you nothing about a font's coverage. Both are gone. What is
  left is a line of the things the row cannot fit (the weight range the family covers, how many
  files it is made of, where it came from) and the list of styles, which now sets every style in
  the same words. Comparing Light against Black used to mean comparing two different words at two
  different widths; now the cuts line up and you can actually see the difference. The panel opens
  and closes with a short slide, and holds still if you have reduced motion turned on.
- The full character map still lives in the font preview page, and families with more than twelve
  styles now have a link straight to it.
- The sliders in FontNest are drawn by the app now instead of the web view, so they match
  everything around them: a slimmer track that fills in as you drag, a round handle that grows
  slightly under the pointer, and the same colors in light and dark.
- The row of filter dropdowns in Library and Discover is now a single Filters button. It opens one
  panel with every filter grouped by name, so you can set a few in one visit instead of opening
  five menus, and the button carries a small count of how many are on. Sort keeps its own control
  next to it. The chips naming your active filters moved up beside the search box, where they used
  to be pushed off screen on narrower windows, and each one still removes its filter when clicked.
- The search and preview text boxes in Library and Discover dropped their "Search" and "Preview
  text" captions. The icon and the placeholder already said what they were, and the room goes to
  the fields instead. Screen readers still announce both.

## [0.1.3] - 2026-07-21

### Added

- Right-click now opens a FontNest menu instead of the browser one, and it changes depending on
  what you clicked. On a family: open it, save it to previews, review a conflict, copy the name or
  a ready-to-paste CSS font stack, or show the file in your file manager. On a single style: copy
  the PostScript name, the style, the file name, or a full CSS declaration. On a character: copy
  the character, its codepoint, an HTML entity, or a CSS escape, or drop it into your preview text.
  Right-clicking selected text offers to copy it, use it as your preview text, or search your
  library for it, and text fields get proper Cut, Copy, Paste, Select all, and Clear. Right-click
  anywhere else for rescan, theme, sidebar, and the main views. The menu works from the keyboard
  too, with the Menu key or Shift+F10, then arrows and typing to pick an item. The highlight
  slides between items the same way the sidebar's does.
- A Focus outlines setting under Settings > Accessibility. Turn it on to draw a visible outline
  around whatever has keyboard focus (the editable preview text, search, buttons, and controls),
  which helps if you navigate with the keyboard. It is off by default.

### Changed

- Previewing a font file from disk now opens the system file picker and shows the font in its own
  preview, instead of quietly adding a temporary entry to your library. For now you can preview
  TrueType and OpenType files (.ttf, .otf, .ttc, .otc).

### Fixed

- Show in file manager no longer dumps you in a random folder for fonts that came with Windows.
  Windows presents its own font folder as a control panel rather than a directory, and the files
  inside it cannot be picked out individually, so Explorer was quietly giving up and opening
  whatever folder it happened to default to. FontNest now opens the Windows Fonts folder itself
  and tells you why it could not highlight the file. Fonts you installed yourself are still
  selected directly, and font files whose names contain spaces or commas now work too.
- The window now appears as soon as it has finished painting instead of hanging back for a few
  seconds. It was missing a permission it needed to show itself, so it was falling through to a
  delayed safety net.
- Darkened a few of the faintest labels in light mode. The smallest secondary text was too low
  contrast to read comfortably against the lighter panels; it now meets the accessibility contrast
  bar.

### Security

- A font file you preview from disk is now checked by FontNest's Rust core before any of its bytes
  reach the preview. Every face is parsed and validated first, and the bytes are served to the
  preview through an internal handle rather than a file path, so a malformed or hostile font cannot
  slip straight into the app.

## [0.1.2] - 2026-07-19

### Added

- A What's New screen that lists the changes in each version and marks the one you are running.
  Open it from Settings, or from the prompt that shows up the first time you launch a new build.

### Changed

- Reworked the sidebar so a single highlight slides between whatever item you are on, top to
  bottom. The buttons along the bottom (Fetch fonts, Patch notes, Settings) now widen to show
  their labels when you hover them or when they are active.
- Changed the default preview text to "What is life but a fevered dream".
- The Fetch fonts view now uses the same preview text as the rest of the app, so what you type in
  one place shows up everywhere instead of keeping its own separate copy.
- Moved the "Catalogue ready" status chip to the left of the title bar, next to the app name. It
  no longer crowds the search field on the busy right side.
- Dropped the "Workspace" and "Saved previews" headings in the sidebar and put a thin divider line
  between the two groups instead. Frees up vertical space so more of your saved previews fit.
- Added a Collapse sidebar / Expand sidebar option to the menu in the top bar, so you can toggle the
  sidebar without reaching for its edge.

### Fixed

- FontNest no longer flashes a blank white screen or the wrong theme when it launches. The window
  now stays hidden until its first frame is painted in your saved light or dark theme, so it opens
  straight into the right colors.

## [0.1.1] - 2026-07-18

### Changed

- Tested the whole auto-update path, from the signed GitHub release feed through downloading,
  checking the signature, and installing.

### Removed

- Took some unused files and folders out of the app bundle to keep the installer smaller.

## [0.1.0] - 2026-07-18

The first public release of FontNest, a desktop app for browsing and managing the fonts installed
on your computer.

### Added

- A library that scans your installed fonts and groups them by family and face. Each family shows
  where it came from, its file formats, how many styles it has, and whether it is proportional or
  monospaced.
- Previews that render each family in its own typeface. Type your own preview text, change the
  size, and pin families to a list you can reorder and compare side by side.
- A closer look at any face: metrics, name and license fields, embedding permissions, and
  variable-font axes. You can render single glyph outlines, browse a character sample, and export
  the parsed data as JSON.
- Google Fonts discovery. Browse, search, and filter the catalogue with real previews. Installs
  happen per user, and every file is checked against the trusted catalogue before it lands, so a
  mismatched download gets rejected.
- Conflict detection that flags families with duplicate or clashing files so you can review them.
- The Quiet Ledger interface: a custom title bar and window layout, matching light and dark
  themes, comfortable and compact density options, keyboard shortcuts, and controls that work
  with the keyboard and screen readers.
- Automatic updates. FontNest checks the official GitHub release feed and installs an update once
  it has verified the signature.
- Apache-2.0 license.

[Unreleased]: https://github.com/AlirezaKJ/Font-Nest/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/AlirezaKJ/Font-Nest/compare/v0.1.5...v0.2.0
[0.1.5]: https://github.com/AlirezaKJ/Font-Nest/compare/v0.1.4...v0.1.5
[0.1.4]: https://github.com/AlirezaKJ/Font-Nest/compare/v0.1.3...v0.1.4
[0.1.3]: https://github.com/AlirezaKJ/Font-Nest/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/AlirezaKJ/Font-Nest/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/AlirezaKJ/Font-Nest/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/AlirezaKJ/Font-Nest/releases/tag/v0.1.0
