# Files

Off unless the administrator turns it on (`FILES_ENABLED`, see
[configuration](configuration.md)); then *Files* is in the side rail, and can be one of the tabs
at the bottom on phones (Settings → Mobile). Its sidebar has *My files* (a tree of your folders),
*Recent* and *Trash*, then *Mail attachments*, *Chat files* when chat is set up, and
*Immich* when you have connected an [Immich](#immich) server.


<p align="center">
  <img src="screenshots/files-desktop.webp" alt="Files on the desktop in the dark theme: the folder tree with Mail attachments and Chat files below it, and recent files as a grid of thumbnails of pictures, a PSD, PDFs and Word and Excel pages" width="73%">
  <img src="screenshots/files-phone.webp" alt="Files on a phone in the dark theme: recent files as a grid of thumbnails, a Photoshop poster, a scanned letter, a photographed receipt and Word and Excel pages" width="22%">
</p>

## Working with files

- **Upload** with the Upload button (files, or a whole folder), by dragging files and folders
  from your computer onto the list, onto a folder in the list or in the tree, or by pasting
  files. One file goes up at a time; the upload tray shows each one's progress, can cancel or
  retry it, and says why one failed (quota, too large, a name that cannot be used). When names
  are taken it asks once per upload: keep both (a number is added), a new version of the file
  that is there, or skip them.
- **Scan** (in the Android app): *Upload → Scan a document*, or *Scan a document* under the
  round ＋ on a phone, and the app icon's *Scan* shortcut (a long press). With Google Play
  services the app uses Google's document scanner: it finds the page's edges, straightens and
  cleans it up, takes several pages, and gives one PDF; the app needs no camera permission for
  it. Without Play services (or when the scanner cannot be had) the camera takes one picture per
  page, uploaded as JPEGs without that cleanup. Rave then asks for the folder (the one open, or
  for the shortcut the one the last scan went to) and the name (*Scan 2026-12-22 14.05*, a number
  added per picture) and uploads it as any other upload; the text is read (OCR) as for any PDF or
  picture, so the scan can be searched for. At most 50 MB a scan. Not in a browser.
- **Scan folders** (Settings → Files → *Scan folders*): up to 12 named places for scans, such as
  *Private* and *Company*, each a folder of My files and, if you like, a tag (an existing one, or a
  new one made there). They are chips at the top of the save dialog: one tap goes to its folder,
  and its tag is put on every file of the scan; going to another folder (or *Another folder*)
  saves without a tag. The scan folder used last comes chosen next time. In the Android app each
  scan folder is also a shortcut on the app icon (*Scan to Private*, a long press; as many as the
  launcher shows, in your order), which you can drag to the home screen: it scans and opens the
  save dialog with that scan folder chosen, so you only confirm the name. A scan folder whose
  folder was deleted shows as broken in Settings and is left out of the dialog and the app until
  you give it another folder. Signing out of the app or *Change server* removes its shortcuts.
- **The list**: folders first, sorted by name, change date, size, type or [document
  date](#document-fields), set with *Sort* (⇅) in the header or by clicking a column's heading
  (the grid follows the same order; the browser remembers it on this device); a click on a name
  opens a folder or previews a file (images, PDFs with text you can select and copy, text; office
  files when the server converts
  them, `OFFICE_CONVERTER_URL` or `OFFICE_CLI_URL`); other files download. Select rows with their box, Ctrl/⌘ or
  Shift to download, move (a folder picker), tag or delete several at once; the ⋯ of a row has
  rename and move too. On a desktop, drag a row (or the selected rows, when you drag one of
  them) onto a folder in the list, a folder in the tree, *My files* or a folder of the path
  above the list to move it there. A right-click on a row (or Shift+F10) opens its ⋯ actions
  at the pointer, or those of the selection when the row is one of several selected. Delete puts things in the trash (Undo in the toast); the trash restores
  them, or deletes some or all forever after asking. *Details* (the ⓘ) shows a file's dates,
  where it is, its tags, the mail it came from (a link to the message), the text read from it
  (see *The text read from a file* below) and its versions. Its first row, *Name*, is a field
  like the document fields: type a new name and press Enter or leave the field to rename it
  (Escape puts it back; a name already taken is said under the field). A file's extension is
  shown after the field and kept (typing it as well does not add it twice); to change the
  extension use *Rename* in the ⋯ menu. F2 with the details shown puts the cursor there with the
  name selected.
  Under its name, ‹ and › (or `k` and `j`) go to the previous and next file of the list as it
  is shown: the folder in its order, the search results or a saved view, folders passed over,
  with where the file is (*3 / 41*); at the end of what is loaded the next page is loaded. The
  row of the file shown is selected, and on a phone the details sheet steps the same way. Stepping
  through the preview with ← and → takes the details along, so they show the last file previewed
  when it closes.
- **Preview pane**: on a wide window (at least 1200 px), the *Preview pane* button in the header
  (beside the ⓘ) shows the selected file beside the list, between it and its details, as
  Paperless-ngx shows a document beside its fields: fill in a scan's date, correspondent and
  type while you read it. Turning it on opens *Details* too (the ⓘ still hides them). The pane
  shows what the preview shows (PDFs with their text, pictures, video and audio, text, office
  files converted to PDF) without the overlay, with *Download* and *Open full preview* (⤢) in its
  header; a folder, several items or nothing selected leave a line saying so. A file is loaded
  only once it has been selected a moment, so holding ↓ does not fetch each file passed, and a
  long PDF draws only the pages in view. The arrow keys in the list (and `j` and `k`) move the
  selection, and the preview and the details follow it; so does *Done*. A click on a file's name
  selects it, a second click (or Enter, or a double-click) opens the full preview. Drag the
  dividers to make the list or the details wider or narrower; a narrow list shows only the names,
  and the selection's actions become icons. The browser remembers the pane and the widths on
  this device; it is off by default, and not offered on phones, in narrower windows, or in *Mail
  attachments*, *Chat files* and Immich.
- **The preview's strip**: the row of files above the full preview shows the same thumbnails
  as the grid (a picture, a PDF's or office document's first page), loaded as the tiles come
  into view, and the type's icon where there is none; *Mail attachments* too.
- **Pages on document cards**: in the grid a PDF, Word, PowerPoint or OpenDocument text or
  presentation file shows its page count (*12 pages*) where other files show their size (the size
  on hover). A PDF is counted from its page tree in the readers' worker process (its pages are not
  run, nothing is OCR'd), an office file from the count its program saved in it (`docProps/app.xml`,
  `meta.xml`; spreadsheets have none). New contents are counted when their text is read; contents
  from before are counted once in the background after start, one at a time with a pause between,
  going on after a restart where it was. Stored per content (`file_blobs.pages`, V160).
- **Thumbnails in the list**: each row of the list shows that thumbnail, small, in place of the
  type's icon (the icon until it has loaded, and where there is none), fetched as rows come
  into view.
- **Tags and dates in the list**: a row's tags sit beside its name, cut with … (the whole name
  on hover) and *+N* for those that do not fit; a narrow list shows them as coloured dots. The
  date column is *Modified*, or, sorted by the document date, *Date*: each file's document date
  (when the file last changed for one without, in italics), so the order and the dates agree.
- **List or grid**: the *List* / *Grid* switch in the header shows a place as tiles, folders
  first, pictures with a thumbnail (made by the server on first view) and other files with their
  type's icon. Selecting, the arrow keys, Enter, Delete, the menus and dragging work as in the
  list. The browser remembers the choice; the list is the default. *Mail attachments* and *Chat
  files* have the switch too, each remembered on its own: their tiles stay under the message's
  or the chat's heading (or run on in *One list*), a tile opens the preview and its ⋯ is the
  row's menu.
- **Thumbnails** (the grid, and the rows and tiles of *Mail attachments*): pictures, HEIC photos
  and the first page of PDFs everywhere. Office documents
  (Word, Excel, PowerPoint, OpenDocument, RTF: what the preview converts) show their first page
  when an office converter is configured (`OFFICE_CLI_URL` or `OFFICE_CONVERTER_URL`): the
  document goes to PDF through the preview's converter and cache (a document already previewed
  is not converted again, nor is one previewed after its thumbnail was made), at most one per
  user and two at a time. Videos (MP4, QuickTime, WebM, Matroska) show a frame about a tenth in
  when ffmpeg is installed (the Rave and all-in-one images have it; other installs need
  `ffmpeg` on the `PATH`, else videos keep their icon). ffmpeg runs as a separate process under
  the OCR worker's limits, reads only the file it is given (no network, no playlists), and is
  never part of the server. The
  tile shows the icon until the thumbnail is ready; a file the converter or ffmpeg cannot read,
  or that fails twice, keeps it. While the converter is busy the server answers
  `503 PREVIEW_BUSY` with `Retry-After` instead of "no thumbnail", and the tile asks again.
- **Videos a browser cannot play**: phones record HEVC (H.265), often 10-bit HDR, which Chrome
  and Firefox on Linux (and some Windows machines) do not decode. When the original does not play
  in the preview (the players load nothing before Play), the server converts it to H.264 and
  the preview plays that instead, with
  *Converting the video for this browser…* until the first picture comes (a few seconds: the
  video streams while it is converted). HDR is tone mapped to SDR; the picture is at most
  1920×1080 (1080×1920 upright). An H.264 video that only needs a new container is copied, not
  encoded. Nothing is converted ahead of time, only when a video is viewed; the result is kept
  per user (`VIDEO_TRANSCODE_CACHE_MB`, 2000 MB by default, the least recently viewed removed
  first, none kept more than 30 days after it was last viewed), so the next view, on any
  device, starts at once and can be seeked. The same video in chat, Files and mail is converted
  once. One conversion runs at a time on the server, the users waiting taking turns (each with at
  most two waiting; more get `503 PREVIEW_BUSY`); one nobody watches any more is given up
  (waiting: at once; running: after 30 seconds). ffmpeg runs under the OCR worker's limits
  (`OCR_MEMORY_MB`, 1 GB by default, enough for a 4K phone video on two threads; no network;
  only MP4, QuickTime, WebM and Matroska files, nothing they point to) and is judged by its
  progress: stopped after two minutes without any, when slower than a tenth of real time, or
  after eight hours. Videos over four hours are not converted, nor one whose result would not fit
  the user's cache or half the free disk (`413 PREVIEW_TOO_LARGE`). A video whose conversion
  failed answers with that failure at once for an hour, and the preview shows the download. A
  chat video or mail attachment seen before is found without fetching it again. Needs ffmpeg and ffprobe with x264 and the `zscale` filter (zimg): the
  Rave and all-in-one images have them, and so has Debian's or Ubuntu's `ffmpeg` package for
  other installs (reported as the `video_transcode` capability). Without them, or when the
  conversion fails, the preview says the format cannot be played here and offers the download.
  Mail attachments and chat files open in the same preview and are converted the same way.
- **Photoshop files (PSD/PSB)**: shown in the grid and the preview as the composite image
  Photoshop stores (no browser shows PSD), converted to JPEG by the OCR's worker process with its
  limits, the layers left out first. A file saved without *Maximize compatibility* has no
  composite and keeps its icon; *Edit* opens it in PhotoCraft.
- **JPEG 2000 files (JP2, J2K)**: shown in the grid and the preview as JPEG (browsers no longer
  show JPEG 2000), converted by the OCR's worker process with its limits, in every build.
- **Pictures**: the preview zooms and turns the view as for attachments, and *Quick edit*
  rotates, flips, resizes or crops a JPEG, PNG, WebP, TIFF or GIF on the server (EXIF
  orientation applied first, up to 50 megapixels), shown first, with Undo for each step. Save
  makes a new version of the same format (JPEG at quality 90; the earlier one stays in the
  versions); a GIF is saved as a PNG beside it. Heavier editing is PhotoCraft's (*Edit*).
- **Drawing on a picture** ([#121](https://github.com/henrikekblad/rave/issues/121)): *Draw* in
  Quick edit marks a photo before it is saved or sent on: a pen, arrows, circles, rectangles,
  short text, and *Blur* boxes that pixelate what is under them (a name, an address, a number
  plate). Six colours (red first) and three line sizes; each mark is undone and redone (Ctrl/⌘+Z,
  Ctrl/⌘+Shift+Z or Ctrl+Y), and *Draw* right after a drawing reopens its marks until Save. It
  works with a mouse, a pen or a finger. On Save the browser draws the marks on a transparent
  layer the size of the picture, which the server lays over it; a blur box is done by the server
  on the picture's own pixels (blocks of 1/64 of the long side, each the average of what was
  under it), so the hidden detail is not in the saved file.
  The rest is as for the other quick edits: the file is written anew (EXIF orientation applied,
  the other metadata such as GPS left out), a new version in Files, a copy for a mail
  attachment. A 16-bit or grey picture that is drawn on is saved as 8-bit colour.
- **iPhone photos (HEIC/HEIF)**: browsers other than Safari cannot show them, so the server
  converts them to JPEG for the preview (at most 4096 px on the long side) and for the grid
  view's thumbnails, here and for mail attachments. The conversion runs in the OCR's worker
  process with its limits (see [attachment search](search.md#heic-photos)), in the
  published image and the release tarballs. Quick edit does not take them; *Download* gives the
  original.
- **Drag out to your computer** ([#123](https://github.com/henrikekblad/rave/issues/123)): on a
  desktop, drag a file (a row or tile of Files, *Mail attachments* or *Chat files*, an
  attachment chip of a message, a file card in a chat) out of the browser onto the desktop, a
  file manager or another app to save it there. One file per drag: the one dragged, even with
  several selected; folders are not dragged out. The same drag still moves things within Files.
  It works in Chromium browsers (Chrome, Edge, Brave, Opera); Firefox and Safari do not support
  it (nothing happens). It works on Windows and macOS. On Linux it depends on the file manager
  taking Chrome's drop (XDS): GNOME Files 43 and later and Wayland sessions do not, so there
  use *Download*, or [mount Files](#mount-on-your-computer-webdav) and drag from that folder.
- **Phones**: a tap opens the preview, the ⋯ opens the actions in a sheet (including Select),
  the places are in the ☰ drawer, and Upload is the round button.

- **My files**: folders and files of your own, uploaded one by one or as whole folder trees (the
  folders come along), renamed and moved freely. Names are unique per folder whatever their
  case, and names other systems cannot store (`CON`, `a:b`, a trailing dot) or that show as
  something else (invisible and text-direction characters) are refused. Folders go 128 levels
  deep at most.
- **Versions**: every save is kept for a day, then one a day for 30 days, then the last 20;
  pinned versions stay. An older version can be downloaded or made current again (as a new
  version, so nothing is lost). A save based on an older version than the current one (another
  device saved in between) is kept as a *conflict* version beside it and never overwrites it;
  conflict versions are never pruned.
- **Searchable scans** (Settings → Files → *Make scans searchable*, off by default): when the
  [built-in OCR](search.md#built-in-ocr) reads the text of a photo or scan of a document (JPEG,
  PNG, WebP, TIFF, HEIC, JPEG 2000) or of a PDF whose pages are only scanned images, Rave saves a
  PDF you can search and copy text from as a new version of the same file: the pages look as
  before, with the recognised text laid invisibly over the words. A picture becomes a PDF
  (`receipt.jpg` becomes `receipt.pdf`; a free name is picked if that one is taken), and its
  version shows *Made searchable*. The original stays as the version before it, pinned so it is
  never pruned; restoring it brings back the picture with its old name and type. A JPEG is kept
  as it was inside the PDF (no quality lost, little added); other pictures are stored as JPEG
  (quality 80) or, for black and white pages, losslessly. It is a plain PDF (1.7), not PDF/A.
  Each version is made searchable once, only when the reading found at least 40 letters; the
  switch covers files read after it is on. PDFs with a text layer on any page, signed and
  encrypted PDFs, and PDFs with more than `OCR_MAX_PAGES` pages are left alone. The new version
  counts against your Files quota; when the quota is full the original stays and nothing is
  made. Search, thumbnails and the preview use the new version.
  - **Files you already had**: *Make searchable* in a file's ⋯ menu (and on its details), on a
    selection, or *Make scans in this folder searchable…* on a folder (with its subfolders or
    not) does the same for files already there, whether the switch is on or not. Turning the
    switch on asks once whether to do it for all your files; Settings → Files → *Make existing
    scans searchable* starts that any time. It is offered only on pictures the OCR reads and on
    PDFs of scanned pages without text (Rave takes a quick look at a PDF the first time it is
    listed, and remembers what it found), never on a file made searchable before. It runs in the
    background with its progress above the list: *Stop* ends it after the file it is on,
    *Resume* goes on where it stood (also after a restart), and at the end it says how many were
    made searchable, already had text, were not readable scans (signed, encrypted, no text
    found), too large, did not fit the quota, or failed (*Try the failed ones again* in the summary
    tries just those again; *Resume* on a stopped job tries them too). One job runs
    at a time; starting another adds its files to it. It never takes all of the OCR's workers,
    so new files' text is still read meanwhile.
  - **Which entry where**: the ⋯ menu of a scan or picture not made searchable yet (and a
    selection with one) has only *Make searchable*: it reads the text and makes the PDF in one
    go. A file made searchable before has neither entry there. Its details keep *Make
    searchable* (when it applies) and *Read again* in the *Text* section.
  - **Read the text again** (*Read again* in the *Text* section of a scan's or picture's details):
    the search reads the file's text again, the OCR included, whether it had text or not, and
    makes no PDF by itself: after a better OCR language was set, or when a photo was read badly. It runs in
    the background ahead of the files waiting to be read; the old text is found (and shown) until
    the new one is in. With *Make scans searchable* on, a scan read again becomes a searchable PDF
    as a new one would. A file made searchable before is a PDF with a text layer now: reading it
    again reads that layer, not the original picture (restore the original version to read that
    again).
- **The text read from a file**: the *Text* section of a file's details, closed until opened,
  shows the text the Files search read from it: a document's text, a PDF's text layer, the OCR
  of a scan or picture. *Copy* copies it; it says which version it was read from (the current
  one). A file not read yet says so, and the text appears once it is read; one where nothing was
  found says that. While a file is read again the text read before stays until the new one is in.
  A long text shows its first 200 kB and says how much there is. For your own files (`GET
  /api/files/{id}/text`) and, read only, for [people outside Rave](#people-outside-rave) on the
  files shared with them (`GET /api/files/shared-with-me/{share}/text?file=`); not on shared
  links. AI agents get the same text with `get_file`.
- **Trash**: deleted files and folders (with what is in them) stay 30 days and can be restored
  where they were, or emptied at once. Deleting a folder for good leaves what was deleted from
  it before: that keeps its own entry in the trash.
- **Keep files for years (retention lock)**: for bookkeeping, a folder can keep what is in it
  for a number of years. In the folder's details (the ⓘ button), *Keep files…* → *Keep files
  for a number of years* (1 to 30). Each file in it, subfolders included, is then kept until the
  end of the year it was added, plus that many years (the Swedish rule for receipts: added in
  March 2026 with 7 years, kept until 1 January 2034). Until then it cannot be deleted (moved to
  the trash, deleted for good, or emptied from the trash: *Empty trash* leaves it and says how
  many stayed), moved out of the folder or into one with a shorter lock, and none of its versions
  is removed: the hourly version pruning skips it, so every save stays. Renaming, tags, moving
  within the folder and new versions are fine, and the locked folder itself can be renamed or
  moved: its lock goes with it. A file that went to the trash from the folder
  before the lock was set is kept there too. The lock holds the same way over WebDAV and for AI
  agents; the details of a held file say until when, and its folder shows a lock in the list.
  Setting a lock or a longer one is free; a shorter one or turning it off asks for your
  password again (and your second step), and every change is in Settings → Activity. Settings →
  Files lists the folders with a lock. A server administrator can lift a lock (Settings → Users
  → ⋯ → *Retention locks*), which shows in your Activity log and the administrators' log.
  Desktop scratch files (`.DS_Store`, `~$name`, ...) are never held. It is not a WORM store: an
  administrator with access to the server's disks can still remove files.
- **Tags**: the same tags as mail, one list for both. The tag menus of Files list the tags on at
  least one file (not counting the trash) and tags not used anywhere yet; type in the menu's field
  to find any tag, also one used only in mail or notes, and a name no tag has offers *Create tag
  "…"*, which makes the tag and puts it on the file (or on every selected file). *Save to Files* from a mail attachment
  (the folder button beside each attachment of a message, in its preview, and in *Mail
  attachments*) copies the message's tags and keeps a link back to the message; the default
  folder is *Saved from mail* (*Saved from chat* for a file from *Chat files*). *Attach from Files* (the folder button in the composer) attaches
  files from My files to the message. A mail filter can do the saving for you: the action *Save
  attachments to Files* puts the PDFs (or pictures, or all attachments) of matching new mail in
  a folder you pick, once each, also when your filters are a server-side Sieve script
  ([Filters](mail.md#filters-and-vacation)).
- **Pictures in a message and in chat**: right-click a picture in a mail's text (a long press
  on a phone, or Shift+F10 / the menu key on a picture that has the focus) for *Save to Files…*,
  *Save as…*, *Copy image* and *Open in preview*. An inline picture is saved as the attachment it
  is; a remote one (shown once the message's images are allowed) is fetched again through the
  server's image proxy, with its limits (public addresses only, pictures up to 10 MB), and only
  for the user it was shown to; a picture written into the mail (`data:`) is saved from its bytes
  (not SVG). A remote picture loaded straight from the sender (the image proxy off) keeps the
  browser's own menu. In chat, the ⋯ menu (a right-click or Shift+F10 on a picture, a long press
  on a phone) of a picture or file has *Save to Files…*, *Save as…* and, for pictures, *Copy
  image*; an opened picture has *Save to Files* beside *Download*. *Copy image* needs https.
- **Search** (the field above the list; operators show as chips) in the mail syntax: `tag:`, `-tag:`, `type:docs|sheets|slides|pdf|images|other`,
  `name:`, `content:`, `in:Projects/Specs` (or `in:trash`), `larger:10M`, `smaller:500k`, `before:` and
  `after:` dates as in mail search (the document date when a file has one, else the date the file was last changed), the [document
  fields](#document-fields)' `correspondent:`, `type:`, `asn:`, `field:` and `amount>`, and words in the name or inside the file: the text of PDFs,
  Word, Excel, PowerPoint, OpenDocument, RTF and text files, and of scans and photos with the
  built-in OCR, read as for [attachments](search.md#files). Name matches come first,
  then text matches with the words around the match marked; `content:` searches the text only,
  `name:` the name only. Files you already had are read in the background after the upgrade
  (Settings → Status shows how many wait, and then how many have text that search finds).
  `sort:name`, `sort:newest`, `sort:oldest`, `sort:largest`, `sort:smallest` or `sort:type` lists
  the results in that order instead of the best match first.
- **Dates as in Paperless-ngx**: `created:` is the document date (else the date the file was
  last changed, as `date:`), `added:` when the file came into Rave (uploaded, saved or imported)
  and `modified:` when it was last changed. Each takes a year, month or day (`created:2026`,
  `created:2026-03`, `created:2026-03-14`), `today`, `yesterday`, `"this week"`, `"this month"`,
  `"this year"`, `"previous week"`, `"previous month"`, `"previous quarter"`, `"previous
  year"`, a time back from now (`created:-2weeks`: from then until now; units `days`, `weeks`,
  `months`, `years`, `hours`, `minutes`, also `d`, `w`, `mo`, `y`, `h`, `min`) or a range
  `[A to B]` of any of these and `now`, `to` in any case and either end open with `*` or left
  out: `created:[-1 month to now]`, `added:[-1 week to now]`, `modified:[* to 2026-01-01]`,
  `created:[2025 to 2026-02]`. A day is a whole day in UTC, as for `date:`; `date:` takes the
  same values. A value that cannot be read is searched for as words.
- **Saved views**: the bookmark beside the search keeps the search under a name, with its order
  (*Order* in the dialog writes `sort:`) and its folder (`in:Receipts/2026` in the search). The
  views are listed in the sidebar under *Saved views*, on every device; a click shows what
  matches now. A view's ⋯ menu (shown on hover and focus; also a right-click, a long press or
  Shift+F10 on the view) has *Rename*, *Update to the current search* (the view takes the
  search shown now, for when you changed a view's search and want to keep it; greyed out when no
  other search is shown) and *Delete*. Settings → Files lists them too. They are saved searches
  of their own kind, apart from mail's and chat's.
- **Mail attachments** as a place of their own: every attachment of the mail Rave has cached,
  newest first, by message (a row that opens) or as one list, filtered by type, sender, date and
  connected account, with the message's tags shown as inherited, *Show message* and *Save to
  Files*;
  invitations, contact cards, signatures and delivery reports are left out. Nothing is copied:
  they follow the mail. Pictures (HEIC photos too) and PDFs show a thumbnail in place of their
  icon, made by the server from the attachment on first view as the grid's are and kept for
  that message; an attachment it cannot read keeps its icon, and an encrypted message's
  attachments (decrypted in your browser) never get one.
- **Chat files** (when chat is set up): the pictures, documents, videos and audio files posted in
  your chats, of every network and both accounts, older history and encrypted chats included,
  newest first. By chat, the chat's first three files show at once with *Show N more* (on a
  phone a chat folds to its newest file's name and how many more), or as one list that names
  each file's chat. Pictures, and videos whose sender attached a thumbnail, show it in place of
  their icon (never fetched from the original). Filter by type, sender, chat, network and date, or with the search above the
  list (`type:`, `from:`, `in:` with a chat's name, `larger:`/`smaller:`, dates and words in the
  name). Each file can be previewed (office files through the converter, as mail attachments),
  downloaded, saved to My files (*Saved from chat* unless you pick a folder; the file keeps a
  link back to its message, under *Details*) or followed to its message with *Show in chat*.
  Stickers and voice messages are left out, and so is what you removed from your history (a
  message, or a conversation's history, [chat](chat.md)) or what was deleted in the chat.
  Nothing is copied: the files come from the chat when opened. They are found through the chat
  search index, so a chat's files show once its history has been read.
- **The same file twice**: when you upload a file, or save one with *Save to Files* (from mail,
  chat, a picture in a message or Immich), whose bytes are already a file in My files (not in
  the trash), the upload tray says *Already in Files:* with its path, *Open* to go to it and
  *Upload anyway* to add the copy (*Save anyway* for a save). Uploading a folder stops at the
  first such file; what came before it is stored. Automatic ways in do not ask: the filter
  action *Save attachments to Files* and the Google Drive and Takeout imports skip a file Files
  already has, and say so (the import's summary lists them as *already in Files*). Over
  [WebDAV](#mount-on-your-computer-webdav) a copy is stored as asked, as on any drive. A new
  version of a file, a copy made in Files and what the editors save are never asked about.
- **Storage**: the same bytes are stored once per user (a file saved twice, or a version that
  goes back to earlier content, takes no more room). A quota per user (5 GB by default) counts
  versions and the trash. Uploads stream to disk, so large files need no memory. Downloads are
  always served as files to save, never shown as a page from Rave's address.
- Files are part of a user's export (with a manifest of paths, tags, versions and document
  fields) and are
  removed when the user is deleted. Where the server keeps them: [below](#where-the-files-are-kept).
- **Import from Google Drive** (*Import* in the sidebar, or *Google Drive* on a Google account's
  card in Settings → Accounts). Everything lands in one new folder, *Google Drive (imported
  YYYY-MM-DD)*, with Drive's folder tree, so nothing mixes with what is here until you move it.
  - **With the Google account** (when the server has Google sign-in set up and the account is
    connected with its calendar): Rave asks Google once for read-only access to Drive (*Approve
    access at Google*) and brings My Drive in the background, with progress on the card, Stop
    and Resume (also after a restart). Google Docs, Sheets, Slides and Drawings become docx,
    xlsx, pptx and png; Google exports at most 10 MB, larger ones are skipped and listed. A file
    Google keeps in several folders lands in the first. Shortcuts, forms, sites and maps are
    skipped and listed; files over the upload limit (`FILES_MAX_UPLOAD_MB`) too. *Shared with
    me* comes only when ticked, into a folder of its own; shared drives are not imported.
    Comments, suggestions, version history and sharing are not imported. Modification times are
    kept. When Google limits the requests the import waits (a minute and longer, or what Google
    says) and goes on by itself. When Google refuses Rave's sign-in (the Google password was
    changed, or Rave's access removed), the import stops and says so, with *Sign in again*; after
    that, *Resume* goes on (see [Signing in
    again](other-accounts.md#sign-in-with-google--microsoft-oauth-20)). *Import again* brings
    only what is new or changed at Google since: a changed file becomes a new version of its
    file here only when you have not changed that one here (otherwise it is skipped with a note), and nothing else is downloaded again.
  - **With a Google Takeout archive** (no Google sign-in): export Drive at takeout.google.com as
    .zip, with a file size up to the upload limit, and upload each part under *Google Takeout
    archive*. Parts uploaded the same day go into the same folder, and a file one archive
    brought is not brought again by another. Archives are checked before anything is unpacked
    (entries, sizes and how much they unpack to, against zip bombs), paths that would leave the
    folder are refused and listed, and names go through the same rules as uploads. The archive
    is removed once it is imported. Archives do not count against the quota, so the one of a
    stopped or failed import is kept for *Resume* only for 7 days, and only until the next
    archive is uploaded; after that, upload it again (what it brought stays, and only what is
    missing comes).
  - When it is done, a summary stays: files imported, how much, and what was not imported and
    why (a file whose content is already in My files is skipped as *already in Files*). One
    import runs at a time.
- **Import from Paperless-ngx**: see [below](#import-from-paperless-ngx).

### Import from Paperless-ngx

*Import* in the sidebar → *Paperless-ngx* (or Settings → Import & export → *Paperless-ngx*)
brings the documents of a [Paperless-ngx](https://docs.paperless-ngx.com) server into a folder
of Files, with their document fields, through Paperless' REST API. Give the server's address
(with or without `/api`) and an API token (in Paperless under *My profile → API auth token*).
The token is used only by the Rave server, stored encrypted while the import runs or waits to
be resumed and forgotten when it is done, when Paperless refuses it, when the import is
removed and a week after the import stopped or failed (going on then asks for the token
again); it is never shown again or written to a log. Rave only reads from Paperless.

- **Dry run** first, if you like: it reads the whole server and says how many documents and
  how much would come (originals and archive copies), how many were imported before, which tags,
  correspondents, types and fields would be made, which rules and saved views would be made or
  left out, how the files would be named (a few names, and how many documents share a name
  with another), and what is not supported. Nothing is written. Whether a document's content
  is already in Files it cannot say (Paperless gives an MD5 of the original, Files keeps
  SHA-256), so that shows only while importing.
- **Import** puts everything in a new folder, *Paperless-ngx (imported YYYY-MM-DD)*, or a
  folder you pick; with *A folder per document type* each type gets a subfolder. It runs in
  the background with progress, Stop and Resume (also after a restart). One import runs at a
  time; a folder under a retention lock or a scan folder is a target like any other, and
  nothing in it is removed or replaced.
- **File names**: Paperless lets many documents have one title, so *File names* chooses how
  they are told apart (the extension is always the original's, `.pdf` with the searchable
  copy; characters a name may not have become `_`, and a title is cut at 150 characters):
  - *Title* (the default): `Broadband.pdf`; when the folder has a file of that name, the
    document date is added, `Broadband 2026-03-10.pdf`, and only when that is taken too a
    number, `Broadband 2026-03-10 (2).pdf`.
  - *Title and date*: always `Broadband 2026-03-10.pdf`.
  - *Date - correspondent - title*, as Paperless names its files: `2026-03-10 - Example Net
    AB - Broadband.pdf`, leaving out what a document has no value for (`2026-03-10 -
    Broadband.pdf`).
- **Content already in Files**: a document whose original is a file in the target folder
  (or a folder in it) already is not brought again: what that file has no value for (date,
  correspondent, type, ASN, a custom field; notes when it has none) is filled in from
  Paperless and its tags are added, never changing what is set; the summary counts these as
  *already here*. A document whose original is a file only elsewhere in My files (an earlier
  Google Drive import, say) is brought into the target folder all the same, as a file of its
  own with all its fields, on the bytes Files has stored already: no more space is used and
  the quota does not change (Files stores each content once, however many files have it). The
  file elsewhere is left as it is. The summary lists these documents with the folder their
  content was in, and counts them as imported.
- **Import again** (start it again with the same address) brings only what is new, into the
  folder of the earlier import unless you choose another or *Use a new folder*: each
  Paperless document is remembered by its id, so one already brought, or one deleted here
  since, is not brought again. Files it brought that still have the name it gave them are
  named again by the *File names* chosen (in the folder they are in now; a file you renamed
  keeps your name), and the summary counts them. A document an earlier version of Rave
  skipped because its content was a file outside the target folder comes into the folder now.

What comes over:

| Paperless-ngx | In Rave |
|---|---|
| Document (original file) | A file named after its title, the original as its first version |
| Archive copy (searchable PDF) | The current version, the original kept (pinned) before it, as [*Make scans searchable*](#working-with-files) does; *Originals only* leaves it out |
| Content (the text Paperless read) | The file's text for search, so it is not read again |
| Created | The document date (set by hand) |
| Modified | The file's modification time |
| Correspondent, document type | Correspondent, document type (made when missing) |
| Tags | Tags, with their colours (made when missing); a name with `/` becomes a nested tag (`Home/Insurance` below `Home`), which the dry run lists |
| ASN | ASN; if another file here has the number, that file keeps it and the import lists the conflict |
| Custom fields: string, integer, float, monetary, date, boolean, url, select | Text, number, amount with currency (`SEK123.45`), date, yes/no, web address, choice; a text over 2,000 characters becomes a note |
| Notes | Notes, with their author and time in the text |
| Matching rules (Any, All, Exact, Regular expression) on tags, correspondents and types | [Document rules](#document-fields), made **turned off**, for you to check and turn on; one you delete is not made again by a later import of the server (saved views alike) |
| Saved views | Saved views of Files, when Rave's search can say the same (title, content, tags, correspondent, type, ASN, dates: created, added and modified before, after, from and to, and the relative dates such as *Within 1 month* or *Previous quarter* as `created:[-1 month to now]`, `created:"previous quarter"`); a second view of the same name gets a number (`This month (2)`), one whose search or name a saved view here has already is left out and listed |

Not imported, and listed in the summary: storage paths (all documents go into the target
folder), *Fuzzy* and *Auto* matching (and rules Rave cannot express), custom fields of type
*document link* (and types Rave does not know), saved views with other filters, values that do
not fit their field, workflows, mail rules, users, groups, permissions, share links and
Paperless' history. Lists the token may not read (for example custom fields) are named in the
summary too. A document that comes with Paperless' text counts as already processed, so
Rave's own document rules and date reading do not run on it; one Paperless had no text for gets
them once, when Rave reads text from it (OCR), as any file without text does.

The server must be reachable from the Rave server: public servers over https, servers on your
network only when the administrator lists them in `FILES_IMPORT_ALLOWED_PRIVATE_HOSTS` (see
[configuration](configuration.md)). Redirects are not followed. A document's download may take at most 10 minutes (and 2 without
any bytes); one that takes longer is tried again at the next runs. Needs `FILES_ENABLED`; not in
the demo. Tested against a running Paperless-ngx (the `latest` image of December 2026) and an
in-process imitation of its REST API (the shapes of API version 9, and the older ones for tag
colours, select options and notes).

## Signing a PDF

*Sign* (the signature icon in the preview's header) puts your signature, your initials and the date on a
PDF: an attachment of a message, or a PDF in My files.

- **A visual signature**: what is added is a picture of your signature (and the date as text)
  on the page, as when you sign a printout and scan it. It is not a digital (cryptographic)
  signature that proves who signed and that nothing changed since; a PAdES digital signature
  may come later. The dialog says so.
- **Placing**: choose *Signature*, *Initials* or *Date*, then click or tap where it goes (or
  *put it on page N* for the page in view, without a pointer). Drag a stamp to move it, drag its
  corner or pinch it with two fingers to size it, and × or *Remove* takes it away. With the
  keyboard, Tab reaches each stamp: the arrow keys move it (Shift for larger steps), `+` and `-`
  size it, Delete removes it. Escape lets go of the stamp in hand first, then closes.
- **Your signature**: type your name (it is filled in from your identity) and pick a
  handwriting font, Dancing Script, Caveat or the device's own script font, or draw it on the
  pad with a finger, a pen or the mouse; black or blue ink. *Keep for next time* (on by default)
  keeps it in your account, so the next time it is one click, on every device; up to 20
  signatures and initials together, removed with the bin on each. They are kept as pictures
  (PNG) in your own database and never shown to anyone else.
- **From a message** (the attachment's preview): *Reply with signed copy* opens a reply to the
  message with the signed PDF attached, *Forward* forwards the message with the signed PDF in
  place of the original (the other attachments come along; a signed copy over the 25 MB a
  message takes is named as not attached), *Save to Files* keeps the signed
  copy in Files (*Saved from mail* first), and *Download* saves it on the device. The file is
  named *Contract (signed).pdf*.
- **From Files** (the file's preview): *Save as new version* makes the signed PDF the file's
  current version (the unsigned one stays in [Versions](#working-with-files), with the note
  *Signed*; when the file was saved elsewhere in between, the signed copy is kept as a conflict
  version instead), *Save as copy* puts *Contract (signed).pdf* next to it.
- **In the browser**: the pages are stamped in your browser (with
  [pdf-lib](https://github.com/cantoo-scribe/pdf-lib), MIT), and only the finished PDF goes to
  the server. The original bytes are kept and the signature is added as an update to the file,
  so a digital signature the PDF already has still covers the version it signed (a PDF reader
  may say the document was changed after signing; Rave warns before you sign such a PDF). Form
  fields keep how they look. A PDF that needs a password to open cannot be signed; one that only
  restricts changes (an owner password) is signed and saved without that restriction.

## Document fields

Files can be described as in Paperless-ngx, so a folder of scanned letters, invoices and
receipts can be found by who sent them, what they are and when they were written, not only by
their name and text. All of it is per user and optional.

- **Where**: *Details* (the ⓘ) of a file has a *Document* section; each change saves on its
  own. Settings → Files → *Document fields* manages the lists and the rules.
- **Document date**: the date the document was written, not when it was uploaded. For files
  added after the upgrade it is read from the file's text (OCR included) once the text is
  there; *Read the date from the text*, the button beside it, reads it again for any file. Rave looks for dates in Swedish
  and English (`2026-03-14`, `14/3/2026`, `14.03.26`, `14 mars 2026`, `March 14, 2026`,
  `den 14 mars 2026`…) and picks the one beside a word such as *Fakturadatum*, *Datum*,
  *Invoice date* or *Date*, or under such a heading in a table, before the first one on the
  page; due dates, periods, birth dates and dates far in the future are passed over. A date
  read from the text says so; one you set is never replaced. The list's *Date* column sorts by
  it; a file without one sorts by the date it was last changed (its *Modified*; its *Date* stays
  empty), and `date:`, `after:` and `before:` use that date too.
- **Correspondent**: who it is from (or to), typed freely with the names used before
  suggested; a new name joins the list.
- **Document type**: one of your own list (*Invoice*, *Receipt*, *Contract*…).
- **ASN** (archive serial number): the number written on the paper copy, unique among your
  files, including those in the trash, so a file restored from the trash never finds its number
  taken; *Next free number* gives the highest plus one, the trash counted. Emptying the trash
  frees its numbers.
- **Custom fields**: fields you define in Settings, each of a kind: text, number, amount (with
  a currency, `1 234,50 kr` and `EUR 12.50` are understood), date, yes/no, web address or a
  choice from a list. Add one to a file with *Add field*.
- **Payment details**: Rave looks in every file whose text is read for the **due date**, the
  **amount to pay** (with its currency), the **payment account** (`Bankgiro 5050-5056`, `PlusGiro
  123 45 67-4`, `IBAN SE45 5000 0000 0583 9825 7466 (BIC ESSESESS)`, a Norwegian `Kontonummer
  1234.56.78903`, a Danish `Reg.nr. 1234 Kontonr. 0001234567`, a Danish FI creditor `FIK +71
  12345678`), the **payment reference** (an OCR number, an RF reference, a Norwegian KID, a Finnish
  reference `86851 62596 19897`, a Swiss QR reference `21 00000 00003 13947 14300 09017`, a Danish
  payment ID, or another reference) and the **payee**. Invoices from Sweden, Norway, Finland,
  Denmark and Switzerland are understood with their own numbers, and those of the euro area by
  their IBAN and RF reference.
  - **The *Payment* section** of a file's details lists what was found, each value with a copy
    button (the account's number alone, the amount without thousands separators: ready to paste
    into a bank's app) and, in small letters, where it was found (*QR code*, *Payment slip*,
    *Text*); an IBAN's BIC has a line of its own. A tick marks a value its field already holds; a
    field that holds a value you set says so under it. The section is not there when nothing is
    found. Closing it is remembered in the browser. [People outside Rave](#people-outside-rave)
    see it read-only on a share that shows document fields (`GET
    /api/files/shared-with-me/{share}/payment?file=`); looking there finds and keeps the values
    as your own look does, and never writes them to the fields.
  - **Written to the fields by themselves** when the find is strong: a checked account number or
    a value from a QR code or a machine line, with an amount or a due date, whatever the
    document's type. For an **invoice** everything found is written: a file whose document type is
    called *Invoice*, *Faktura*, *Rechnung*, *Lasku*, *Factuur*, *Facture*, *Fattura*, *Factura*,
    *Fatura* or *Счёт* (any case; set by hand before the text is read, or by a rule), or one a rule
    with the action *Read payment details* picks out. This happens once, when the file's text is
    read (as the date), and again when its QR codes are read. Anything weaker (an amount alone, say)
    only shows in the section, with **Save to fields** there to write it.
  - **Receipts** are already paid, so only the **amount paid** (the total, VAT included) and the
    **VAT** are shown, when the VAT is labelled (*Moms*, *Varav moms*, *Moms 25%*, *Summa moms*,
    *VAT*, *MwSt.*, *ALV*…; several rates are added up). The section marks them **Paid**, each with
    a copy button; nothing of a receipt is written to the fields, strong or not, and no due date,
    account, reference or payee is shown. A file is a receipt when its document type is called
    *Receipt*, *Kvitto*, *Kvittering*, *Quittung*, *Kassenbon*, *Kuitti*, *Reçu*, *Ricevuta*,
    *Scontrino*, *Recibo* or *Чек*, or when its text says *Kvitto*, *Receipt*, *Betalt*, *Amount
    paid*, *Kvittonummer*, *Quittung*, *Kuitti* and the like and has no due date, no payment
    reference and no payment QR code or slip line.
  - **Invoices paid by direct debit**: when the text says it is paid by autogiro (*Betalas via
    autogiro*, *Dras via autogiro*, *Tack för att du betalar via autogiro*, *Betalningssätt:
    Autogiro*), SEPA Direct Debit, Lastschrift, Direktdebitering, Betalingsservice (*Trækkes via
    Betalingsservice*), AvtaleGiro (*Trekkes via AvtaleGiro*) and the like, only the **due date**
    and the **amount** are shown, marked **Autogiro** (*Direct debit*), and never the account, the
    reference or the payee, which would only invite paying it twice. Such an invoice is never
    strong: its due date and amount are written only for an invoice by its type, a rule or *Save to
    fields*. An offer to sign up for autogiro (or Betalingsservice, AvtaleGiro) does not count.
  - **Read again as a receipt or direct debit** (a file typed a receipt later, or when Rave reads
    differently): what Rave wrote to the fields itself that is no longer reported is taken out
    again (all of a receipt's; a direct debit's account, reference and payee); values you set stay.
  - **Files you already had** are looked at the first time their details are opened (their QR
    codes too); nothing is written to their fields then, *Save to fields* does it. What was found
    is kept per file, so opening the details again reads nothing until the file or its text
    changes.
  - **Where from**, per field the first that has it: a **QR code** on the invoice (EPC QR/GiroCode,
    the SEPA transfer code; the Swedish invoice QR that banks' apps scan; the **Swiss QR-bill**,
    whose billing information's invoice date and terms also give the due date), then a **machine
    line** (shown as *Payment slip*): the `# reference # kronor öre check > account #41#` line at
    the foot of a Swedish inbetalningskort, the Finnish **virtual bar code** (*virtuaaliviivakoodi*,
    the 54 digits of versions 4 and 5: IBAN, amount, reference and due date) and the Danish **FI
    payment line** (`+71<000000001234567+12345678<`, also `+73`, `+75` and the giro types `+01`,
    `+04`, `+15`), then the **text**: a Bankgiro, PlusGiro, Norwegian or Danish account number after
    its label (*Bankgiro*, *Kontonummer*, *Til konto*, *Reg.nr.* and *Kontonr.*), an IBAN or RF
    reference anywhere, and the values after labels such as *Förfallodatum*, *Att betala*, *OCR*,
    *Due date*, *Amount due*, *Fällig am*, *Eräpäivä*, *Viitenumero*, *Forfallsdato*, *Å betale*,
    *KID*, *Betalingsdato*, *Beløb*, *Betrag*, *Referenz*, *Référence*, *Vervaldatum*, *Date
    d'échéance*, *Scadenza*, *Срок оплаты* (on the same line, or under it in a table). Finnish forms'
    two-language labels (*Eräpäivä / Förfallodag*, *Saaja / Mottagare*) count as one. There is no
    country setting: what an invoice carries decides.
  - **Checked**: IBANs and RF references by their mod 97 check digits, Bankgiro and PlusGiro numbers
    and OCR numbers by their Luhn digit, the slip's amount by its check digit, Norwegian account
    numbers by mod 11, KID numbers by their mod 10 (Luhn) or mod 11 digit, Finnish references by
    their 7-3-1 digit, Swiss QR references by mod 10 recursive (and only with a QR-IBAN), the
    Danish payment ID by its Luhn digit (mod 11 also for the giro type 04), and a virtual bar code
    by its IBAN and reference; a number that fails is not taken (an OCR number, KID or *Viitenumero*
    after its label without a right check digit is kept as a plain reference). *Referens*
    (Finnish invoices in Swedish), *Referenz*, *Référence* and *Riferimento* give a reference only
    when it checks as one, and never after *Er*, *Vår*, *Ihre*, *Notre* and the like (a person's
    reference). A Danish account number has no check digit common to all banks: it is read only with
    its registration number, and is never strong by itself. Due dates years away are passed over.
  - **QR codes** are read from pictures (JPEG, PNG, TIFF, WebP) and from the first three pages of
    PDFs, rendered so codes drawn as vector graphics count too, in the same sandboxed worker
    process that reads scans (also without OCR); a few seconds after the text, as the worker is
    free, for files whose text gave something to pay (or invoices), and for others when their
    details are first opened.
  - **The fields** are made the first time, named in your language (*Due date*, *Amount to pay*,
    *Payment account*, *Payment reference*, *Payee*; *Förfallodatum*, *Att betala*, *Betalkonto*,
    *Betalningsreferens*, *Betalningsmottagare* in Swedish), or a field you already have of that
    name and kind is used. Rename them as you like: Rave keeps using them. Delete one and the
    automatic reading leaves it out; *Save to fields* or the rule action makes it again.
  - **Your values stay**: a value you (or a rule) set is never replaced; one Rave read is marked
    with a small icon beside the field's name and is replaced when it is read again (by *Save to
    fields*, or when the invoice's QR code is read after its text). The correspondent is never set
    from them.
  - **Search** with the field operators: `field:"Due date":<2027-01-01` (or `<=`, `>`, `>=`; a
    month: `field:"Due date":2026-12`), `field:"Amount to pay":>1000`, `amount>1000`,
    `field:"Payment reference":1234`.
- **Notes**: short notes on a file, with who wrote them and when.
- **Several files at once**: select them and press *Document* in the selection bar to set the
  type, correspondent or date (or clear them) on all of them.
- **Columns**: when a folder has files with document fields, the list shows *Date*,
  *Correspondent* and *Document type* as far as its width allows (not on phones).
- **Click to search**: the filter button beside the correspondent and the document type in
  *Details*, a correspondent or type in the list's columns, and a tag in *Details* or on a row
  search Files for it (`correspondent:"Example Energy"`, `doctype:Invoice`, `tag:"To review"`,
  quoted when the value has spaces), as Paperless' filter buttons do. The search covers all of
  My files, not only the folder you were in: "everything from this sender" is what such a click
  is for, wherever the files were filed; add `in:` in the search field to narrow it to a folder.
  A correspondent's search matches a part of the name, so similar names come too.
- **Search**: `correspondent:Example` (part of the name), `type:invoice` (a document type when
  it is not one of the file kinds; `doctype:` always means the document type), `asn:42`,
  `field:"Invoice number":2026-17`, `field:Paid:yes`, `field:Status` (has the field),
  `amount>100`, `amount:<=50`, and `date:2026-03`, `after:`, `before:` on the document date.
  `-correspondent:` and `-type:` leave out.
- **Rules**: Settings → Files → *Document fields* → *Document rules* run on files added after
  the upgrade, once each, when their text has been read (or at once for files without text).
  A file that had no text then gets its text later (OCR turned on, a scan made a searchable
  PDF): its date is read and the rules that its text makes hold run, once; rules that held
  without the text ran already and are not run again.
  Conditions: the text contains, the name contains, the text matches a regular expression, the
  mail sender contains (for files saved from mail) or the file was added to a folder; all or
  any of them. Actions: set the document type, correspondent or a field, add a tag, move to a
  folder, **set a field from the text** and **read payment details** (above). *Set field from text*
  takes a regular expression with a capture group, `( )`, around the value: `Kundnummer:?\s*(\d+)`
  puts `445566` of *Kundnummer: 445566* in the field you choose, the first match counting. The value
  is read as the field's kind: a date in any way the document date is (`14 mars 2026`,
  `14.03.2026`), an amount as you would type it (`1 234,50 kr`, `EUR 12.50`). An expression that
  does not compile, or has no capture group, is refused when the rule is saved, with the reason in
  the rule's dialog; expressions run in linear time, so none can hang the server. Nothing found
  sets nothing. Rules run in their order; *Stop here* keeps later rules off a file the rule matched.
  An action that cannot be done (a folder, type, correspondent, tag or field that is gone) is
  skipped and the rest goes on; Settings → Server → Activity lists it under *Document rules*
  with the file and the rule. A rule that names something deleted is marked in Settings and can
  still be switched off, renamed or deleted; choose something else in it to make it whole again.
- **Going through new files**: as Paperless-ngx's inbox tag, with an ordinary tag. Choose it
  in Settings → Files → *Document fields* → *Review tag* (none by default; it is per user and
  kept with your settings, on every device). A file with that tag has **Done** beside ‹ and ›
  at the top of its details: it takes the tag off and shows the next file of the list, with
  *Undo* in the toast (the tag back on, the file shown again). To set it up:
  1. Make a tag, *To review* say.
  2. Add a [document rule](#document-fields) with the condition *Added to folder* (your scan
     or inbox folder) and the action *Add tag* → *To review*, so each new file there gets it.
  3. Search `tag:"To review"` and keep it as a [saved view](#working-with-files) with the bookmark (add
     `sort:oldest` to go through them in the order they came).

  Open the view, select the first file and open *Details* (the ⓘ): set its date,
  correspondent, type and fields, press *Done*, and the next one is there. With the [preview
  pane](#working-with-files) on, the document is beside its fields and follows them. Done files leave the
  view; `j` and `k` step without marking anything done. A tag deleted later leaves no review tag
  set.
- **AI agents**: `get_document_fields` (with `files.read`) and `set_document_fields` (with
  `files.write`), see [AI agents](mcp.md#files).
- **Export**: the user export's files manifest has each file's document fields and notes, and
  the lists, field definitions and rules. WebDAV shows the files only.

## Immich

[Immich](https://immich.app) is a self-hosted photo library. Connect your own Immich server
and its photos appear in Files under *From elsewhere → Immich*. Nothing is copied: Rave reads
the timeline, albums, thumbnails and originals from Immich when you look at them, with your
API key, which stays on the Rave server (the browser never gets it).

- **Connect** in Settings → Accounts → *Connect Immich*: the server's address (with or without
  `/api`) and an API key made in Immich under *Account settings → API keys*. Give the key only
  the permissions Rave uses:

  | Permission | Needed for |
  |---|---|
  | `asset.read` | the timeline and search (required) |
  | `asset.view` | thumbnails and previews (required) |
  | `asset.download` | download, *Save to Files*, attaching to mail, quick edits |
  | `album.read` | albums |
  | `person.read` | the *People* filter |

  Without `asset.download` the place is browse-only; without `album.read` there is no Albums
  tab; without `person.read` the *People* button is greyed out and the account card says
  why (add the permission to the key in Immich, then *Change key*). A key with Immich's *all* works, and the account card suggests a narrower one. Rave
  checks the key when you connect (Immich's `GET /api/api-keys/me`, which tells a key its
  own permissions) and stores the address and key encrypted. *Disconnect* forgets both;
  nothing changes in Immich. One Immich server per user. Settings asks Immich again whether the
  key still works each time you open it, and the card says so when Immich no longer accepts
  the key, the address is no longer allowed on this server, or the stored connection can no
  longer be read (after a move of the data directory): *Change key* connects again.
- **Browse**: *Timeline* (newest first, under a heading for each month) and *Albums* (yours
  and those shared with you), photos or videos only, as tiles with Immich's own thumbnails.
  The Files search box searches Immich: with Immich's smart search when the server has it
  ("beach at sunset"), else by file name. To go back in time, *Jump to month* lists the
  months that have photos, by year, with how many (Immich's timeline buckets, also for one
  album or one person); picking one shows that month first and everything older below it.
  *Dates* limits the photos to a span (from, to, or both). *People* picks one or more of the
  people Immich has recognised (named ones first; photos with all of them). People, dates,
  the album, the type and the search words all apply together, as one search in Immich; each
  shows as a chip under the filters to take off again. Smart search lists by likeness, so its
  results have no month headings. The pickers (*Attach from Files → Immich*, *Insert image →
  From Immich*, chat's *+ → From Immich*) browse the same way, with the same *Timeline* and
  *Albums* tabs and filters.
- **Preview** shows the original of JPEG, PNG, WebP, GIF and TIFF pictures and of videos, and
  Immich's JPEG preview of the rest (HEIC, RAW), so every photo can be seen in any browser.
- **Actions** (the tile's ⋯ menu, and in the preview): download, *Save to Files* (a copy in
  *Saved from Immich*, or a folder you choose; the size Immich gives is checked against the
  upload limit and your quota first, then the original streams into Files, two at a time per
  user), *Send by mail* (a new message with the
  original attached) and *Attach to the open draft*. In the mail composer, *Attach from
  Files* has an *Immich* tab to pick photos (with search). Photos over the attachment limit
  (25 MB) cannot be attached. The editor's *Insert image → From Immich* puts photos in the
  message body instead, as Immich's preview (about 1440 px, any size of original); see
  [inline images](mail.md#reading-and-writing). In chat, **+ → From Immich** sends photos the
  same way, as Immich's preview; videos are not offered there yet (see
  [Chat](chat.md#what-you-can-do)).
- **Quick edit** (turn, flip, crop, resize, in the preview) saves the edited picture **as a
  copy in Files** (pictures up to 256 MB). The photo in Immich is never changed: Rave only reads from Immich. Saving
  back would need a key that may upload and change photos, and is left for later.

The server must be reachable from the Rave server: public servers over https, servers on your
network only when the administrator lists them in `IMMICH_ALLOWED_PRIVATE_HOSTS` (see
[configuration](configuration.md)). Thumbnails are fetched a few at a time per user, and the
browser keeps them for a day. Immich is part of Files, so it is off without `FILES_ENABLED`, and
never in the demo. Tested with Immich 3.4; Immich 2.0 or later is needed.

## Sharing

*Share…* in the ⋯ of a file or folder of My files (or its right-click menu) shares it with other
users of this server, makes public links to it, or both, as the administrator allows
(`FILES_SHARING`, `FILES_PUBLIC_LINKS`, see [configuration](configuration.md)). Sharing with
people on the server is on with Files; public links are off until an administrator turns them
on (`FILES_PUBLIC_LINKS=true`), and the Share dialog says so.
*Shared by me* in the sidebar lists every link and share in one place, with what each did
(downloads, last opened), to copy or remove. Settings → **Sharing** lists them too, next to
what you share in calendars and boards: each item with the people who have it (**Manage…**
opens its Share dialog) and your public links to copy or revoke; files shared with you are there
with **Open** and **Remove from my list**.

- **With people on this server** (**Can view**: read-only): start typing their address; people
  you already share with and your contacts are suggested. They find it under
  *Shared with me*, can open folders inside it and download its files, but not change, rename
  or delete anything. Only users who have signed in to this Rave can be chosen (not someone
  on another mail server, nor a disabled user); such an address gets the same answer as one
  nobody uses, and after ten of them in ten minutes you wait a few minutes before the next. What they see follows your copy: renames,
  new versions and moves inside the folder show at once; put in the trash or moved out of a
  shared folder, it is gone for them (restored, it is back). It counts against your quota,
  not theirs. You stop sharing with the ✕ beside their name; they can take it off their own
  list. Writing together in a shared folder is not there yet.
- **Public links**: anyone with the link can see the file (or the folder's files) and download
  it at `https://<your Rave>/s/<token>`, without an account. The address is Rave's public one
  (`WEBAUTHN_RP_ORIGIN` with `BASE_PATH`), as for booking pages, or the one in your browser when
  that is not set ([links for people outside](remote-access.md#links-for-people-outside)). Choose when it expires (1, 7, 30,
  90 or 365 days, or never when the server allows it; 7 by default), optionally a password (8
  characters or more) and a download limit. The link is copied as it is made; the dialog lists the item's links to copy
  again or remove. The page shows the name, who shared it and until when; pictures (PNG, JPEG,
  GIF, WebP) are shown, everything else is a download, and a folder's files are listed with
  its subfolders. With a download limit, previews are off and each download counts; with a
  password, nothing (not even the name) is shown before it is given, and every ten wrong ones in
  a row lock the link: the first time for 15 minutes, then for an hour each time, until the
  right one is given. An expired, removed, used-up or trashed link and one that never existed
  look the same to a visitor. How this is kept safe: [privacy and
  security](privacy-security.md#public-links-to-files).
- **In mail**: *Attach from Files* in the composer has *Insert links*: the picked files get
  public links (7 days) and lines with their names, sizes and links are added at the end of the
  message, with the date they work until. Files too large to attach can be picked for this.
- Deleting a user removes their links and shares, and what was shared with them.

### People outside Rave

*Share with someone outside Rave* in the Share dialog shares a file or folder read-only with
someone who has no mailbox here, such as a bookkeeper: give their name and email address and
press **Share**. Rave makes a Files-only account for that address (or reuses the one it has, when
another user shared with them before) and mails them an invitation from your own address with a
link to choose a password. The link works once, for 7 days; *Send link again* makes a new one
and the old one stops working, which is also what to do when they forget their password. The
link is only ever in the mail, never shown to you, so mail must work for this.

The invitation, and the note when you share more with someone who has one, goes out as your own
mail does: from your login address through Rave's SMTP server (`SMTP_HOST`) or that address's
own *Send through* server (Settings → Sender identities); on a server without `SMTP_HOST`, when
the login address has no *Send through* of its own, from your default sender identity through
its *Send through* server, with its name and Reply-To. When it cannot be sent the share is made
anyway, and the Share dialog says why (no server to send through, or the mail server's reply);
use *Send link again* in Settings → Sharing once mail works.

They know you by the name and address that mail came from, and that is what their pages show
("Alice Example (alice@example.com) shared files with you", *from …* on each share), never your
Rave login. Rave keeps the name and address of your latest such mail; for shares made before it
did, and while no mail has gone out, your default sender identity is shown instead.

- **What they see**: on `https://<your Rave>/guest` they sign in with their email address and
  password and see only *Shared with you*: the items shared with them and the folders inside
  (with just one shared folder, it opens at once; *Back* still leads to the list). A shared
  folder is your own Files, read-only, over the whole width of the window:
  - **List or grid**, with thumbnails of pictures and the first pages of PDFs (in the list's rows
    too), sorted by name, modified date, document date, size or type; their choice is kept in
    their browser.
  - **Preview** with a click, in the Files viewer (PDFs with selectable text, pictures, video and
    audio, office files as PDF when the server converts them), stepping through the folder with
    ← →; on a wide window the **preview pane** shows the selected file beside the list, as in
    Files.
  - **Download** a file, **several at once** (tick them, or click and shift-click, or select all)
    or a **whole folder** as one zip, made as it downloads. One zip holds at most 5,000 files
    and 4 GB, or 500 picked items, and looks at 20,000 items (files and folders) at most; past
    that they pick fewer. A picked item inside another picked folder is in the zip once.
  - **Search** in the share: names and the text of the files (also text read from scans), with
    the matching words shown; filter on the document date (else the last change), correspondent,
    document type and the tags they may set. Only ever within the share: the text index is
    searched among the share's files alone, so every match in it is found however your other
    files rank, and nothing about those shows. Searches, zips and payment details are limited
    per session (a burst of 60, then 2 a second; past that *Too many requests*).
  - **Details**, the Files details beside the list (a sheet on phones), with ‹ › to the previous
    and next file: size, where it is, modified, how many versions and when the current one was
    made (with *Download*), the tags they may set, the *Text* your Files search read from the
    file, and, unless you turn them off, its document fields (document date, correspondent,
    type, ASN and custom fields), also as columns in the list, with the **Payment** section
    (below) read-only: the values found with their copy buttons and where each was found, no
    *Save to fields* and nothing about what the fields hold. *Show document fields* under each
    such share in the Share dialog turns these off for that share (on by default), the Payment
    section with them. Notes are never shown, and nothing in the details can be changed but
    those tags.
  - **Their settings**: language, theme, how dates are written, the daily mail below, their
    password, and the browsers signed in to their account (sign out one, or every other one),
    and sign out.

  No mail, calendar, contacts, chat, Rave's own search or anything else of Rave, and nothing
  they can change in your files apart from the tags below. Uploading is not there yet.
- **Tags they may set**: under each such share in the Share dialog, pick which of your tags they
  may add and remove on the files in it (none by default), say *Booked* or *Paid*. They see
  only those tags and can toggle them; every change is written to your Files as any tag, and
  their activity in Settings → Sharing says who set what on which file.
- **What's new**: files added to a share since their previous visit are marked *New*, and *New
  since last visit* lists them all, anywhere in the share. A download marks a file seen; they
  can also mark files seen or not seen, or all at once. This is their own state, kept on the
  server; your Files are not changed by it.
- **Daily mail about new files**: once a night, at 03:00 by default (`FILES_EXTERNAL_DIGEST_HOUR`,
  read in your calendar's time zone, else the server's), each person you share with this way
  gets one mail from you listing the files added to your shares with them that they have not
  seen or downloaded, since your last such mail, their last sign-in and the share itself
  (whichever is latest): per share the names of up to 20 files, then *and N more*, with a link
  that opens the share on *New since last visit* (at `FILES_EXTERNAL_URL` or else the public
  address, as the invitation). Nothing new, no mail; at most one a day from each person who
  shares with them, so you can add files all day without flooding them. It goes out as your
  invitations do, but without you being signed in: through the *Send through* server of your
  login address or default identity, or Rave's SMTP server with your login while Rave keeps it
  for background work (a Rave window of yours was open lately); when none of those can carry it
  the mail waits for the next night, and the server log says why. They are only mailed while
  they can sign in (a password chosen, not blocked, not turned off by you), and each mail is in
  your activity for them. They turn it off in their Settings (*Daily mail about new files*, on
  by default) or with the link at the end of the mail; the link opens a page that asks first, so
  a mail scanner that opens links changes nothing, and it carries a signature of their account
  made with a key of the server (`files_external_digest.key` in the data directory) that can
  only turn off their own mail. Turning it off or on again shows in your activity too.
- **Managing them**: Settings → **Sharing** → *People outside Rave* lists everyone you shared
  with this way: invited or active, last sign-in, what they see and what they did (signed in,
  chose a password, tags). *Turn off* stops their access to what you share (other users who
  share with them are not affected), *Send link again* sends a new password link, and
  *Remove* stops all your shares with them; the account itself goes when nobody shares with them
  any more. When someone another user invited first, you see only what happened since you
  shared with them: their address rather than the other user's name for them, and a password,
  sign-in or link only from after that. Administrators see every such account under Settings → **Users**, and can block one
  for everyone or delete it.
- **Which address signs in where**: an address that has a mailbox here always signs in on the
  normal login page, with its mail password; the external sign-in never accepts it, and you
  cannot share with it as an outside person (share with it as a user). Rave knows an address
  has a mailbox when it has signed in to Rave before, is listed by the mail server's user
  directory, or is a shared mailbox; on a server without a user directory, a mailbox that has
  never signed in to Rave cannot be told apart, so share with such colleagues as users. A
  browser holds mailbox accounts or one outside person, not both.
- **Security**: passwords are at least 10 characters, stored as Argon2id. Five wrong ones from
  one address lock that address out of the account for 15 minutes, and sign-in requests are
  rate-limited per address. They sign in with a password only: no passkeys or two-step
  verification for them yet, and *Only allow SSO* does not apply to them. Changing the password
  signs out their other browsers; once nobody shares with them any more (turned off or removed
  by everyone) or an administrator blocks them, their sessions end at the next request. More in [privacy and security](privacy-security.md#people-outside-rave).
- **What they can never do**, whatever the page shows (the server refuses it, and a test walks
  every route to keep it so):
  - **No editing**: no editors (documents, spreadsheets, presentations, PDFs), no PDF actions, no
    *Open in*, no *Make searchable*, no conversions that make files. Previews and downloads of
    the current file (or a zip of several) are all.
  - **The current version only**: no version history, no older version to download or restore.
  - **Nothing of yours beyond the share**: no folders above what you shared, nothing in the
    trash, no notes, no document fields when you turn them off, no tags but those you allow for
    the share, no saved views, no activity, no other shares or links. Previews, zips and search
    reach only items inside the share, whatever id, folder or search words they send.
  - **No passing it on or changing it**: no public links, no shares, no copying into files of
    their own (they have none), no upload, new folder, rename, move or delete.
  - **No other ways in**: no WebDAV, app passwords, AI agents (MCP), push notifications, live
    updates, mailing a file or sharing to chat.
  - **Short sessions**: signed out after 30 minutes without use and after 12 hours in all
    (`FILES_EXTERNAL_IDLE_MINUTES`, `FILES_EXTERNAL_MAX_HOURS`); changing the password or *Sign
    out everywhere else* signs out their other browsers, and turning them off everywhere signs
    them out at the next request. They see and end only their own sessions.
  - **Downloads are noted**: each download and zip is in your activity for them, with the file
    (or the zip's name and how many files) and when. A file their page shows whole (a picture, a
    PDF or a text file opened in the preview) is a download too, since the whole file went to
    them; the same file again within 10 minutes is not noted twice. Reading a file's text or a preview Rave made of it (an office file as PDF, a picture as
    JPEG, a video converted for the browser) is noted as a view, at most once in 10 minutes per
    file; thumbnails in the grid are not noted.
- **Only their page on the internet**: to let people outside Rave in without exposing the rest of
  Rave, give them a port of their own: `FILES_EXTERNAL_BIND=0.0.0.0:3012` and
  `FILES_EXTERNAL_URL=https://files.example.com` (the address they reach it at, for the links in
  the mails), then expose only that port, through a reverse proxy with its own name or a NetBird
  (or other) reverse proxy, and keep Rave's own port internal. That port answers only their page,
  their sign-in and their files; every other route of Rave is absent there (404). They then sign
  in only there (`FILES_EXTERNAL_ONLY_ON_BIND`, on by default), and their sessions and cookies
  there are kept apart from the main address's. With Caddy:

  ```caddyfile
  files.example.com {
      reverse_proxy 127.0.0.1:3012 {
          header_up X-Real-IP {remote_host}
      }
  }
  ```

  The proxy's address must be in `TRUSTED_PROXIES` as for the main address, so sign-in limits
  count per visitor and cookies are `Secure` behind https. In the Docker stack, uncomment the
  `3012` line under `ports:` in `docker-compose.yml`. More in [remote
  access](remote-access.md#only-the-page-for-people-outside-rave).
- On by default with sharing; an administrator turns it off with `FILES_EXTERNAL_USERS=false`
  (see [configuration](configuration.md)), which stops new invitations and signs everyone outside
  out until it is turned on again.

## Mount on your computer (WebDAV)

*My files* can be opened as a drive on a computer or phone, over WebDAV, at

```
https://mail.example.com/dav/files/
```

(with `BASE_PATH`, under it: `https://example.com/webmail/dav/files/`). Off unless Files is on,
and never in the demo.

**Sign in with an app password, not your account password.** In Settings → Apps & access,
*Give access* → *My files on a computer* makes an app password for each device (name it after
the device, and choose under *Expires* whether it stops working on a given day).
Creating one asks for your password again (and your second step, if you have one), as changes to
how you sign in do; you are not asked again for ten minutes. The page shows the address and your user name (your Rave login); the password is shown once.
Your account password never works for WebDAV, so two-step verification is not bypassed; the
app passwords are listed with when they were last used, and revoking one cuts that device off
at once. An app password not used for 90 days stops working and is shown as *expired*: create a
new one for that device (the administrator sets the limit with `FILES_WEBDAV_IDLE_DAYS`, 0 for
never). Changing your password in Rave revokes them all (an administrator disabling the user or
resetting their password does too). Twenty wrong passwords from one address within ten minutes
and further attempts from it are refused for a while (429).

What a drive does with your files:

- **Saving a file makes a new version**, as saving in the web app does; the history is under
  *Versions* in Files. A client that saves by writing a temporary file and moving it over the
  original (Word, LibreOffice, many editors) also adds a version of the original, which keeps
  its versions, tags and links. A save based on an older version than the current one (sent with
  `If-Match`, as some sync tools do; rclone does not) is kept as a *conflict* version and refused, as in
  the web app. An empty file a client makes just before writing it (Explorer, Finder) does not
  stay in the history.
- **Deleting moves to the trash**, with what is inside a folder. Moving a folder over another
  one puts the replaced one in the trash. The exception is the scratch files apps write next to
  your documents (see below).
- **Scratch files** keep no versions and skip the trash, so they do not fill either: macOS's
  `.DS_Store` and `._name`, Windows' `Thumbs.db` and `desktop.ini`, Office's `~$name` owner
  files, LibreOffice's `.~lock.name#` and editors' `*.swp`. Saving one replaces it, and deleting
  one deletes it for good. A `*.tmp` file is deleted for good only when it was made over WebDAV
  in the last ten minutes and has one version; an older one, or one with versions (Word renames
  the original document to `~WRLnnnn.tmp` before it deletes it), goes to the trash. Files with
  these names that were uploaded or edited in the web app are treated like any other file. They
  are not refused: Finder fails a whole copy when it cannot write `._name`.
- The quota, the largest file (`FILES_MAX_UPLOAD_MB`) and the name rules are the web app's: a
  name with `\ : * ? " < > |`, a trailing dot or space, or a Windows device name (`CON`, `nul.txt`)
  is refused, and names are unique whatever their case. The client shows *disk full* (507) at the
  quota.
- Copies share the bytes of the original, so they take no quota.
- Locks are honoured (Office and Finder lock what they open) but kept in memory: a restart of
  Rave forgets them and clients lock again. Other extra properties a client sets (Windows'
  creation and access times, attributes) are accepted but not stored.
- **Modification times from the computer are kept** when the client sends them: sync tools that
  speak ownCloud's dialect (rclone with `vendor=owncloud`, see [below](#rclone)) send the file's
  time with each upload, move and copy (`X-OC-Mtime`), and Windows sets it after copying a file
  (`Win32LastModifiedTime`; also `lastmodified` and `getlastmodified` by PROPPATCH). That time is
  what *Modified* shows and sorts by in Files and what the drive lists, as a Google Drive import
  keeps Drive's; *Versions* still shows when each version was saved. A file saved without one
  (Finder, GNOME Files, the web app, an editor) is dated when it was saved.
- **Checksums:** each file's SHA-256 is listed as `oc:checksums` and sent as `OC-Checksum` with
  downloads and uploads, for clients that check what they got. An upload that comes with its own
  `OC-Checksum` (SHA-256, SHA-1 or MD5, as rclone sends SHA-1) is checked: when the bytes differ,
  nothing is kept and the upload is refused (400). Rave keeps no SHA-1 or MD5, which are the only
  checksums rclone reads, so rclone compares sizes and times.
- **A folder's retention lock** ([above](#working-with-files)) holds over WebDAV too: deleting a
  held file, or moving it out of its folder, is refused (403, shown as *permission denied* or
  *access denied*). Saving keeps working: a new version is added and the old ones stay, and the
  temporary-file save of Word and LibreOffice goes through. Word's leftover `~WRLnnnn.tmp` (the
  original document, renamed before Word deletes it) cannot be deleted while it is held and stays
  in the folder.
- **No duplicate check**: a file whose bytes are already in Files is stored as asked, as on any
  drive (the bytes are kept once).
- The trash and older versions are not shown over WebDAV; use the web app for them.

### macOS

Finder → *Go* → *Connect to Server* (⌘K), enter `https://mail.example.com/dav/files/`, then
your user name and the app password (*Remember this password in my keychain*). Finder writes
`._name` and `.DS_Store` files for its own metadata; they are stored without versions and
deleted for good (see *Scratch files* above). To stop it
on network drives: `defaults write com.apple.desktopservices DSDontWriteNetworkStores -bool true`.

### Windows

File Explorer → *This PC* → *Map network drive* → *Connect to a Web site that you can use to
store your documents and pictures*, or map `https://mail.example.com/dav/files/` as a drive
letter, then the user name and app password. It needs the *WebClient* service (started by
itself on most installs) and https: Windows sends passwords only over https. By default
Windows refuses files over 50 MB on a WebDAV drive; raise
`HKLM\SYSTEM\CurrentControlSet\Services\WebClient\Parameters\FileSizeLimitInBytes` (up to
`4294967295`) and restart WebClient. Tools such as [rclone](#rclone) or WinSCP have neither
limit.

### Linux

- **GNOME Files**: *Other Locations* (or *Network*) → *Connect to Server*: `davs://mail.example.com/dav/files/`
  (not `https://`). GNOME needs its WebDAV backend: on Arch the `gvfs-dnssd` package, on Debian
  and Ubuntu `gvfs-backends`, on Fedora `gvfs-fuse`/`gvfs` (installed by default); without it the
  address turns red and `davs://` is not in the list of protocols.
  (or `gio mount davs://alice%40example.com@mail.example.com/dav/files/`).
- **KDE Dolphin**: `webdavs://mail.example.com/dav/files/` in the location bar.
- **davfs2**, a mount for every program:

  ```sh
  sudo mount -t davfs https://mail.example.com/dav/files/ /mnt/rave
  ```

  or in `/etc/fstab` with the password in `/etc/davfs2/secrets`
  (`https://mail.example.com/dav/files/ alice@example.com rave_...`). davfs2 caches files
  locally and uploads them when closed.

### rclone

```sh
rclone config create rave webdav url=https://mail.example.com/dav/files/ vendor=owncloud \
  user=alice@example.com pass=$(rclone obscure 'rave_...')
rclone sync ~/Documents/Projects rave:Projects
rclone mount rave: ~/Rave --vfs-cache-mode writes
```

Use `vendor=owncloud`: rclone then sends each file's modification time and Rave keeps it (see
*Modification times* above), so a sync compares sizes and times and copies only what changed.
rclone sends a SHA-1 with each upload, which Rave checks; it finds no checksum it can read in
Rave's listing (it reads only SHA-1 and MD5), so `--checksum` and `rclone check` fall back to
sizes. `vendor=rclone` works too. Not `vendor=nextcloud`: it refuses an address without the
user name after `/dav/files/` (*the remote url looks incorrect*), and with
`nextcloud_chunk_size=0` every upload stops at *couldn't calculate checksum after upload: 405*.
Rave 0.27.0 and older keep no times from the computer: there, use `vendor=other`. For a folder
that is synced both ways, see the next section.

### Working offline (two-way sync)

A mounted drive needs the server. To keep a folder on the computer that works without a
connection and is synced both ways whenever Rave can be reached, use `rclone bisync` (rclone 1.66
or later; tested with 1.76), with the `rave` remote from [above](#rclone). Once, to start:

```sh
rclone mkdir rave:Laptop
mkdir -p ~/Rave && touch ~/Rave/RCLONE_TEST
rclone bisync ~/Rave rave:Laptop --resync --create-empty-src-dirs -v
```

Then, for every sync (by hand, or from a timer as below):

```sh
rclone bisync ~/Rave rave:Laptop --create-empty-src-dirs --check-access \
  --resilient --recover --max-lock 2m --conflict-suffix local,rave -v
```

- **The first run** (`--resync`) copies what is missing on either side; a file on both sides
  with different sizes takes the computer's copy (Rave keeps the other as an older version). The
  folder in Files must exist first (`rclone mkdir`), or the run stops with *directory not found*.
  Use `--resync` again only when bisync asks for it.
- **Sizes and modification times** decide what changed, on both sides: the remote must use
  `vendor=owncloud` ([above](#rclone)), so Rave keeps the computer's times. An edit that keeps a
  file's size is noticed wherever it was made (in the web app, by an editor, from another
  computer, which date the file when they save it), a run with nothing changed transfers nothing
  and adds no versions, and an uploaded file is not downloaded again.
- **`--check-access`** stops the run before anything happens when `RCLONE_TEST` is missing on
  either side (a disk that is not mounted, the wrong folder). Leave that file in place; it shows
  in Files like any other. Bisync also refuses a side that is suddenly empty, and stops when more
  than half of the files would be deleted (`--max-delete 50`, the default; `--force` goes ahead).
- **`--resilient --recover`** let a run that was cut off be run again as it is, without
  `--resync`; **`--max-lock 2m`** lets a lock left by a killed run expire.

**Offline**, a run fails at once (exit code 1, *Failed to create file system*) and changes
nothing; local changes go up at the next run that reaches Rave. If the connection drops during a
run, a file that was half uploaded is not kept in Files, and the next run finishes the job; files
that were already copied are compared and not duplicated.

**Changed on both sides** since the last run: both copies are kept, on both sides, as
`name.local1` (the computer's) and `name.rave1` (Rave's), and the original name goes. Rave's file
is renamed, so its versions stay with `name.rave1`. Keep the one you want and rename it back.
Rave makes no *conflict* version of its own here, as rclone does not send `If-Match`.
`--conflict-resolve newer` keeps the copy changed last under the original name instead (the
other one is still kept as `name.local1` or `name.rave1`); `--conflict-resolve path1` keeps the
computer's copy without asking, with Rave's edit kept under *Versions*.

**Deleting** a file on the computer moves it to Rave's trash. **Renaming** one on the computer is
an upload under the new name and a delete of the old (bisync cannot follow renames without
checksums), so its versions, tags and links go to the trash with the old name; rename in the web
app when they matter. A rename in Rave arrives on the computer as a new file.

Limits:

- **A name Rave refuses** (`a:b.txt`, see the name rules above) makes every run fail with *400 Bad
  Request* until it is renamed on the computer. **Two names that differ only in case**
  (`Report.txt` and `report.txt`) are one file in Rave: rclone uploads both into it, removes it
  again, and does so on every run, each time adding one to the trash. Rename one of them.
- **A folder synced before Rave kept times** (with `vendor=other` and `--ignore-times`): its
  files in Rave carry the times they were uploaded. Right after a successful run, switch the
  remote and set the times from the computer, which changes no file and adds no versions, then
  start bisync again:

  ```sh
  rclone config update rave vendor owncloud
  rclone copy ~/Rave rave:Laptop --refresh-times -v   # "Updated modification time" per file
  rclone bisync ~/Rave rave:Laptop --resync --create-empty-src-dirs -v
  ```

  and drop `--ignore-times` from the runs. On Rave 0.27.0 or older keep `vendor=other` and
  `--ignore-times` (there, an edit made in Rave that keeps the file's size is not noticed).

On **Linux**, a systemd user timer runs it every 15 minutes, in
`~/.config/systemd/user/rave-bisync.service`:

```ini
[Unit]
Description=Two-way sync of ~/Rave with Rave Files

[Service]
Type=oneshot
ExecStart=/usr/bin/rclone bisync %h/Rave rave:Laptop --create-empty-src-dirs --check-access --resilient --recover --max-lock 2m --conflict-suffix local,rave --log-file %h/.cache/rave-bisync.log -v
```

and `~/.config/systemd/user/rave-bisync.timer`:

```ini
[Unit]
Description=Sync ~/Rave with Rave Files every 15 minutes

[Timer]
OnBootSec=2min
OnUnitActiveSec=15min

[Install]
WantedBy=timers.target
```

then `systemctl --user enable --now rave-bisync.timer`. It runs while you are signed in
(`loginctl enable-linger` for always); a failed run shows in `systemctl --user status
rave-bisync` and the log. On **Windows**, a Task Scheduler task runs `rclone.exe` with the same
arguments (*Repeat task every* 15 minutes, `--log-file` for a log); on **macOS**, a launchd agent
in `~/Library/LaunchAgents` with `StartInterval` 900. A timer also keeps the app password in use,
so it does not expire after 90 days without use.

### Phones

- **Android**: a file manager with WebDAV, such as Material Files, Solid Explorer or
  CX File Explorer: add a WebDAV server with the address (https), user name and app password.
- **iPhone and iPad**: the Files app speaks SMB, not WebDAV; use an app with WebDAV (Documents,
  FE File Explorer, or the Files provider of such an app) with the same details.

## Where the files are kept

Each user's files are kept on the server as content-addressed blobs (`blobs/<ab>/<sha256>`,
each content once per user), with `thumbs/` (thumbnails, made again when missing), `tmp/`
(uploads still arriving) and `import/` (Google Takeout archives waiting to be unpacked) beside
them. By default that is `DATA_DIR/<user>/files/`. With **`FILES_DIR`** set, it is
`FILES_DIR/<user>/` instead, e.g. a NAS share, so the part that grows can live on bigger, slower
disks while the databases and search indexes stay in `DATA_DIR` (on an SSD). What moves and what
stays:

| | Without `FILES_DIR` | With `FILES_DIR` |
|---|---|---|
| The files' contents (blobs), thumbnails, unfinished uploads, Takeout archives | `DATA_DIR/<user>/files/` | `FILES_DIR/<user>/` |
| Names, folders, versions, tags, the trash (rows in the user's database), the Files search index | `DATA_DIR/<user>/` | `DATA_DIR/<user>/` (unchanged) |

The rows stay in the user's database because they change in the same transactions as the rest
of it (tags shared with mail, the quota), and a database on a network share is slow and can
break under SQLite's locking; the blobs are plain files written once, which any share holds
well. An upload is written to `tmp/` inside the same directory as the blobs and renamed into
place, so `FILES_DIR` can be on another file system than `DATA_DIR`. The quota is the same
either way.

- **At start** Rave checks that `FILES_DIR` is an absolute path, not `DATA_DIR` or inside it,
  and not inside the web app's files (`STATIC_DIR`), and that it can write there; otherwise it
  does not start, with the reason in the log. The path is checked with Files off too (deleting a
  user removes their files there). Rave never makes `FILES_DIR` itself: when it is not there
  (the share is not mounted), Rave starts and Files is refused until it is, so uploads never land
  on the disk below an empty mount point.
- **Which `DATA_DIR` it belongs to**: the user folders in `FILES_DIR` are named the same in every
  Rave, so on first use Rave writes one random id twice, as `.rave-files` in `FILES_DIR` and as
  `files-dir.id` in `DATA_DIR`, and uses `FILES_DIR` only while the two match. A `FILES_DIR`
  that belongs to another `DATA_DIR` (a reinstall or test instance pointed at the old share, a
  `DATA_DIR` restored from before `FILES_DIR` was set), a `FILES_DIR` without `.rave-files` (an
  empty mount point) while `DATA_DIR` has its id, and `FILES_DIR` unset while `DATA_DIR` has its
  id all refuse Files for everyone, with the reason in the log, and touch nothing there. Restore
  the matching `DATA_DIR` or mount the right share; to start an empty `FILES_DIR` on purpose,
  remove `files-dir.id` (the files in the old one are then not used). Keep both files in backups
  (they are inside the folders that are backed up anyway).
- **Leftovers**: the hourly clean-up removes blobs that no row lists (left by a crash between
  storing and recording an upload). It does nothing, and logs an error, when the database lists
  no file at all while the store has blobs, or when more than 20 would go: that means the
  database is not the one for these files (an older backup), and the files stay.
- **When a user's files are not where they should be**, Files is refused for that user (*Your
  files are not available right now*, `503 FILES_STORAGE_UNAVAILABLE`) rather than shown empty
  or without its contents, and nothing is written to the wrong place; the log says which
  directory and what to do. That is the case when `FILES_DIR` is set but files are still in
  `DATA_DIR/<user>/files/` (set later and not moved yet), or when the database lists files and
  `FILES_DIR/<user>/` has none (the share is not mounted). Nothing is deleted either way. Mail
  and everything else keep working.
- **Backups**: back up `FILES_DIR` together with `DATA_DIR` (a backup of `DATA_DIR` alone no
  longer has the files). The user export (Administration → Users) and deleting a user include
  `FILES_DIR`; the export's layout is the same either way (`rave-data/files/`).

**Moving existing files** to `FILES_DIR`: stop Rave, set `FILES_DIR`, run

```sh
rav-email-server files-move
```

with the same settings as the server (`DATA_DIR`, `FILES_DIR`), then start Rave. It refuses while
Rave runs on that `DATA_DIR`, from any container or host: the server holds a lock on
`DATA_DIR/rave.lock` while it runs, and `files-move` needs it too. `FILES_DIR` must exist (it
is not made). For every user it moves `DATA_DIR/<user>/files` to `FILES_DIR/<user>`: one
rename on the same file system, otherwise a copy (each file synced, its size checked and each
blob's content checked against its name) that is renamed into place before the old copy is
removed, so an interrupted move leaves the old files whole and can simply be run again. When
`FILES_DIR/<user>` has files already (a run that stopped while removing the old copy), the two
are merged: a blob on both sides is the same file (checked), what is missing is copied, then
the old copy is removed; a file that differs stops it with both kept. Links and other special
files stop it too, rather than being left behind. By hand it is the same: with Rave stopped,
`mv DATA_DIR/<user>/files FILES_DIR/<user>` for each user. The
[all-in-one image](../deploy/aio/README.md#files) does this by itself at the start after a
share is mapped to `/data/files`.

**Another `FILES_DIR`**: stop Rave, copy everything including `.rave-files` (`cp -a old/. new/`
or `rsync -a old/ new/`), point `FILES_DIR` at the copy and start Rave; remove the old folder
once all is well (on the LXC, `rave-admin files-dir <new>` refuses with these steps until the
copy is there). **To go back** to `DATA_DIR`, stop Rave, move each `FILES_DIR/<user>` to
`DATA_DIR/<user>/files`, unset `FILES_DIR`, remove `DATA_DIR/files-dir.id` and start it.

## Editing (beta)

When the administrator has set up the editors (`OFFICE_EDITOR_URL`, the
[rave-office](../deploy/office/README.md) image, on an address of its own such as
`office.example.com`: [setting up the address](../deploy/office/README.md#the-editors-address);
the address of its own keeps the editors and the documents they open walled off from your Rave
session, see [why](../deploy/stack/README.md#document-editors-beta)),
*Edit* is in the ⋯ of a file and in its preview:
Word and OpenDocument text (`.docx`, `.docm`, `.dotx`, `.dotm`, `.doc`, `.dot`, `.odt`, `.ott`,
`.fodt`, `.rtf`) in WordCraft, spreadsheets (`.xlsx`, `.xlsm`, `.xltx`, `.xltm`, `.xls`, `.xlt`,
`.xlsb`, `.ods`, `.slk`, `.csv`, `.tsv`) in GridCraft, PowerPoint (`.pptx`, `.potx`, `.ppsx`,
`.ppt`, `.pot`, `.pps`) in DeckCraft, PDF in PdfCraft, all from
[ArtCraft](https://github.com/storytold), and pictures in PhotoCraft: Photoshop (`.psd`,
`.psb`), PNG, JPEG, WebP, GIF, HEIC, TIFF, OpenEXR, camera raw files, GIMP, Krita, Paint.NET,
OpenRaster and the other formats it reads ([the full list](../deploy/office/README.md#formats)). The editors are labelled **beta**, picture
editing **experimental**; *Download* is always there, in the editor too, and the preview works
without them.

**Setting them up** (administrators): the editors are optional and off until set up, on every
install, always at an address of their own:

| Install | How |
|---|---|
| Docker stack | `compose.editors.yml` and `RAVE_OFFICE_DOMAIN` ([Document editors](../deploy/stack/README.md#document-editors-beta)) |
| Proxmox/LXC | `rave-admin editors enable https://office.example.com` ([deploy/lxc](../deploy/lxc/README.md#document-editors)) |
| All-in-one (Unraid, TrueNAS, Synology, `docker run`) | the `rave-aio:full` image with `RAVE_EDITORS=on`, `OFFICE_EDITOR_URL` and `RAVE_ORIGIN` ([deploy/aio](../deploy/aio/README.md#document-editors-beta)) |
| CasaOS, ZimaOS | the app's `rave-office-editors` service ([CasaOS](casaos.md#files)) |
| Anything else | the [rave-office](../deploy/office/README.md#running-it) image beside Rave, and `OFFICE_EDITOR_URL` |

Settings → Status shows an administrator whether they are set up, whether the server reaches
them and whether the browser does.

- **Where**: on a desktop the editor takes the content area beside the side rail (switching to
  another view keeps it open in the background); on a phone it is full screen, and the first
  time each editor is opened Rave asks first, as the browser downloads it once (WordCraft about
  44 MB, GridCraft and DeckCraft 14 MB, PhotoCraft 35 MB). PDFs open in the preview on phones,
  where PdfCraft's layout does not work yet.
- **New documents**: *New* beside *Upload* in a folder of My files (on a phone the round ＋,
  which then also offers *Upload files*) creates an empty Word document, Excel workbook or
  PowerPoint presentation there, named *Untitled document* and so on unless you type a name (a
  number is added when the name is taken), and opens it in its editor. The empty files are
  ordinary `.docx`, `.xlsx` and `.pptx` files (A4 page, one sheet, one 16:9 title slide) that
  Microsoft Office and LibreOffice open too, and count against the quota like an upload. Not in
  the public demo.
- **Saving**: Save (or Cmd/Ctrl+S, also the editor's own Save) stores a new version of the file.
  Unsaved changes are saved every 30 seconds and when you close the editor; these automatic
  saves take each other's place, so an afternoon of editing leaves one version of it in the
  history (plus one for each time you saved yourself) rather than one every 30 seconds against
  your quota. Opening another file while one is open saves the open one first (or asks, for a
  mail attachment's copy). The editor itself never sees your session: it runs from its own
  address, gets only the bytes of the one file, and Rave refuses its pages the live connection
  (its API answers them nothing they can read or change).
- **Conflicts**: each save says which version it was made from. When the file was saved
  elsewhere in between (another device, another tab), your save is kept as a *conflict* version
  in its history, nothing is overwritten, and the editor asks: *Open the current version*, or
  *Make mine current* (the other one stays in the history).
- **Formats**: a file is saved in its own format whenever the editor can write it (also
  `.odt`, `.rtf`, `.csv`, `.xlsm` with its macros, and a Photoshop `.psd` with its layers).
  Formats it only reads are saved in another, as a new file next to the original (a number is
  added when the name is taken), which then takes the later saves: `.doc`, `.xls`, `.ods` or
  `.ppt` as `.docx`, `.xlsx` or `.pptx`; GIF, HEIC and other flat pictures as PNG; TIFF, `.psb`,
  OpenEXR, camera raw and other layered or deep pictures as `.psd`, layers kept. The editor's
  status line says so before you save (*saves as Report.docx, next to the original*). The
  original is never overwritten with another format. A CSV keeps only the sheet that is shown.
  Affinity files open read-only (PhotoCraft cannot write them).
- **Mail attachments** (from *Mail attachments* and a message's attachment preview) open as a
  copy: Save asks where it goes, *Save to Files* (the folder picker, *Saved from mail* first;
  later saves are versions of that file) or *Attach to new draft*. Closing a copy with changes
  asks first.
- **Picture editing** has no proper link to PhotoCraft yet (it is driven like a user would), so
  it cannot tell Rave about unsaved changes: save before you close (closing asks). PNG, JPEG and
  WebP come back in their own format (flattened, as those formats are), a `.psd` as a `.psd`.
- **Fonts**: the editors bring free fonts that measure like Arial, Times New Roman, Courier
  New, Calibri and Cambria (Liberation, Carlito, Caladea) and Noto Sans and Serif, so Word and
  PowerPoint files keep their line breaks in WordCraft and DeckCraft, in every browser and
  without asking you anything ([bundled fonts](../deploy/office/README.md#bundled-fonts)).
  WordCraft's font box lists them next to its own fonts (the image carries WordCraft 0.21.0
  rebuilt with a fix for its font box until a WordCraft release has it,
  [known issues](../deploy/office/README.md#known-issues-beta)).
- **Previews from the same image**: with `OFFICE_CLI_URL` (rave-office's converter) Word,
  OpenDocument text, RTF, PowerPoint and Excel previews come from ArtCraft's command-line tools,
  many times faster than LibreOffice; old `.xls` and `.odp` files need the optional
  `OFFICE_CONVERTER_URL` ([configuration](configuration.md)) or download.
