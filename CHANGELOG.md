# Changelog

## Unreleased

- `text.edit` changes text to Chinese with digits, Latin letters or signs beside it (`2027 年度报告`), which it refused for the
  first digit: each part is drawn from a font that has it, and the paragraph stays one. Traditional Chinese beside digits is
  no longer drawn in Japanese forms. A character that no font here can draw is named in the refusal.
- `file.getHiddenInfo` does not count the time of the last save, which every save writes again: after the metadata is removed
  it answers none, where it answered one.
- Exporting a PDF with a damaged page shows one notice instead of two, in the language of the editor: the file may lack
  something, and which page to compare with the document. The engine's own words for it are in the answer an agent gets; the
  browser's console gets the page and nothing of the document.
- Compressed content that was damaged and still decodes to its end is told too: its checksum is wrong and some of it is no
  content of a page, or it ends long before its last byte. Data that are whole with a wrong checksum, as some programs write
  them, are exported without a word.
- In the editor, a button that can do nothing without a value asks for it: a watermark or a header for its text, a
  background for its color, protecting for the passwords (typed twice, and hidden), a field's properties for the field, the
  tab order, page boxes, the view a file opens with. Fields, links, bookmarks, pictures and paragraphs are chosen from a
  list instead of typed as a name or a number, and the form is filled in with how they are, their place on the page too; only
  what is changed is sent. What the document does not tell is shown as left as it is, and a value that is emptied is sent as
  none or refused at its field. A list has all there is, however long the document's is.
- The text of one line of a paragraph can be changed in the editor, and a paragraph's width, spacing and weight. An agent's
  `text.edit` takes `italic` for a paragraph without `fontFamily`, as it takes `bold`: it was dropped without a word.
- What could not be looked for is no longer answered as not there. In a damaged file whose pages can only be shown,
  `accessibility.check`, `accessibility.listFigures`, `pdfa.verify`, `signature.list`, `file.getHiddenInfo`, `file.auditSpace`
  and `form.detectFields` are refused with the reason, and the editor says so, its panels of form fields and
  bookmarks too. So are `link.list`, `form.listFields`, `content.list`, `comment.list` and the steps to the next comment,
  `file.listRevisions`, and `bookmark.list` unless bookmarks were read with the pages, which it lists; and `text.listLines`,
  `text.listParagraphs` and `page.listImages` of a page whose content could not be read and where nothing was found. A page
  with too much on it to look through is not called damaged.
- Finding or removing hidden information in a file that has none counted, and that still holds earlier versions of itself,
  says that there are some, also for what was deleted and is not saved yet; saved after it was removed, the file holds the
  last version only, without the deleted words. `file.getHiddenInfo` answers `earlierRevisions`, null where that is not
  known because the index of the file had to be rebuilt, and `notRemovableReason`, why `file.removeHidden` would be refused:
  for a signed document, or one whose security allows no changes, the editor says what to do next instead of sending the
  person there, and the refusals are in the language of the editor.
- Going to a page (typed, a bookmark, a link, the next comment, Page Down) no longer jumps back to the one before, which
  happened when that one was still being drawn.
- `text.edit` with `fontFamily` alone keeps a paragraph bold and italic as it is, and `text.listParagraphs` answers both as
  the file describes the font: bold also by the font's own program and by the width of its stems, as in the files of
  typesetting programs. Where nothing in the file says whether it is bold, `bold` is left out, and the font is changed with
  `bold` only. A slant that the paragraph's own font is not known to have is refused without `fontFamily` instead of changing
  the font without a word.
- A place dragged on another page than the one a link or picture is on turns to its page instead of taking a place without
  a height. A list field's blank choice stays when its other choices are changed, and a grey or four-ink fill of a comment
  is shown and can be taken away.
- `file.compareMark` marks what is gone from a document without a word too, at the top of its page. The list of differences
  in the editor says when it is cut off.
- Mark for redaction marks the selected text, or with none a box for each drag over the pages.
- A form field, or a measurement scale, added in the editor without a name no longer gets the name of the person.
- The checks of the editor tell what they found: accessibility, PDF/A, signatures, hidden information, the space used, the
  form fields found and the differences between two files, each with its pages and what to do next. A button with nothing to
  do here says so. Next, Previous and Go to a comment go to the comment.
- The commands that only list the document for an agent's next step (links, fields, text lines, objects and the like) are
  off the editor's ribbon, its menus and its command palette. Commands, parameters and answers are the same for an agent.
- The editor in Chinese has Chinese names for every button, field and choice, and for the values in Properties.

## 0.2.2027010117

- An agent's run of several steps that names the revision it read (`basis`) changes the agent's own comments as often as
  a run without it does. Another person's comment stays refused, with or without a `basis`. The run is tried on a copy
  that shares the PDF's bytes, so a large file is no longer written and read again for it.
- A form field's date or time `format` with the month and the minute in each other's letters (`MM/dd/yyyy`, `HH:mm`) is
  refused with the right one to write (`mm/dd/yyyy`, `HH:MM`): the field lost the month of the date it was filled with.
  The description says what the letters are.
- The dates of Fill & Sign: what an agent reads about `fillSign.setDateFormat` and the `format` of `fillSign.add` names
  the codes that are taken (`M` is the month, `M/d/yyyy` the default), and a pattern in other letters, such as
  `yyyy-mm-dd`, is refused with the right one to write. `YYYY` and `DD` are refused too instead of written as they are.
- A page label keeps the space that ends its prefix: numbering pages with the prefix `App ` answers and lists `App 1`, as
  the file says, no longer `App1`.
- `measure.setScale` says that it sets a scale and that `measure.getInfo` reads one. An agent's call that gives no scale
  to set, only a unit or a name, is refused instead of answering the old scale.
- `form.addField` refuses a radio button given both a `group` and another `name`, where it used to drop one of them. A
  radio button takes the name of its group, and its description says to give the group. It joins a group under a parent
  field too (`form.size`), which was refused for the period in the name.
- Two pages that have one list of annotations in the file no longer change together: a comment that is written in the
  list and deleted on one page stays on the other, and so does a link. A comment, a reply, a link, a form field or a
  signature added to one page is on that page only, and merging the comments of one page into its content leaves the
  other's.
- One who may only comment no longer deletes their comment while somebody else's reply to its pop-up would stay without
  what it answers, where the pop-up does not say that it is the comment's: both stay, as they do where it says so.
- What is filled in an XFA form stays when the form has a read-only field of the same name after the one that is filled
  in: a page turned afterwards wrote the other one's value into the form's data, which was shown when the file was opened
  again.
- A Word document, a web page or an RTF file made of a page that is damaged in part says so: the answer's `warnings`
  name the page and why it was not read in full, and the editor tells the person who exports. The file holds what could
  be read, as before. An export is refused only when nothing of any page can be read. Content whose filter, or a form
  whose kind, the file gives by reference is exported too, and empty forms no longer count against the most forms an
  export follows on a page.
- A text file says the same of a page that could not be read in full, and of a comment or a field on it whose picture
  could not, as their text is in it. A page whose content takes more than 512 MiB to read, or one stream of it more
  than 256 MiB, is not checked in full, which is said too; the text of it is in the file as before.
- The notice of an export in the editor says that the file may lack something, and why. It no longer says that a page could
  not be read in full where that is only not known, as of a text file of a PDF that can be shown and not edited.
- A page of another PDF used as a watermark, a background or a stamp says so too when it could not be read in full: the
  answer names the file, the page and why. One of which nothing can be read is refused, as it would show nothing.

## 0.2.2027010100

- A bookmark into another PDF keeps its title without pointing to a page in this one. Splitting by bookmarks no longer
  starts a part at a page number or destination name that belongs to the other file.
- The guide for agents and the description of `page.addText` say which text needs no font of its own: Chinese, Japanese
  and Arabic are written with `helvetica`, `times` and `courier` too.
- The replies that go with a deleted comment include those to its pop-up, as some programs write them: one who may only
  comment deletes nothing when one of them is somebody else's. When the pop-up does not say that it is the comment's, the
  replies to it stay.
- An export to DOCX, HTML or RTF finds the text and the pictures of all its pages by one list of the pages, built once.
- A page keeps its label when moved or copied even if the PDF stores the first number, numbering style or start of the
  range in a separate object.

## 0.2.2026123021

- A PDF exported by an office program that puts a checksum of the file into it can be compressed and protected with a
  password. A PDF that also holds the editable document it was made from says so when it can't be.
- Filled-in form fields whose looks the file does not store are drawn from their values on the page, in images and in
  prints: text, choices, check marks, captions of buttons, borders and backgrounds. So are the text fields and choices
  of a form that asks its viewer to draw them. The file is not changed by it.
- A scan whose table of objects is one number off keeps its pictures when it is saved, compressed, split or combined.
  When a page's content or picture is in the file and its index leaves it out, writing the file anew or copying the page
  stops and names it.
- A highlight that another program wrote as a group blending with the page no longer covers the text under it.
- Text in a font the PDF names and does not hold is drawn in its own letters, also Chinese, Japanese, Korean, Russian,
  Greek and Central European ones, and in the common fonts also when the file does not say which characters they are.
  A letter nobody can tell is an empty box instead of another letter.
- A list with several entries picked in an XFA form keeps them when the file is saved, compressed or split.
- Where the XFA data of a form says something else than a read-only field, an edit that has nothing to do with that field
  leaves its data as it is.
- A page with a JPEG 2000 picture turned over into the corner of the page can be drawn.
- Some files that took minutes to draw, or to read the text of, take seconds: those with very large masks drawn small,
  with thousands of objects packed together, or with thousands of labels on a page.
- Letters are no longer missing where a font in the file has an index of glyphs that is out of order or cut, and a font's
  map to characters is read when its beginning is damaged.
- The colors of JPEG 2000 pictures follow the color space the PDF gives them, and their own opacity is used.
- A comment that is not to turn with its page is upright on a turned page, and stays so when it is merged into the page.
- A tiled fill whose tiles lie less than half a pixel apart is drawn. It was left out, or the page could not be drawn at all.
- The text of an old Chinese PDF that names its fonts and does not say that a character is two bytes is no longer read as
  Latin letters: nothing is read of it.
- The border of a comment without looks of its own has the width and the dashes the file gives it, wherever they are stored.
- Files with Brotli streams can be opened, also when their list of objects is in one, and pictures in them are drawn with
  their own colors.

## 0.2.2026123007

- A PDF that names a Chinese or Japanese font without holding it shows that text as soon as its editor is there,
  drawn with a font of the system, until the kit's own font is downloaded. It was left out for up to three seconds.
- Text and pictures added to a page keep their place and direction when the page is turned or cropped afterwards: listing
  them reads where they are seen, and changing the words, the font or the colour leaves them there. On a page of an
  incomplete file, where that can't be told, they are listed without a place, and can be deleted.
- Text and pictures added to a page change on that page alone, also when it was duplicated.
- An added picture is cropped by as much as was asked for, up to 0.45 of each side, and names what only text has when it is
  given that.
- A Word, RTF or HTML file exported from a PDF keeps each line whole when its fonts change inside it, with no space put
  between Chinese characters, and has tables whichever side their columns are aligned to, also when these stand as close
  as words do. Every text is in it once.
  Text is read along its own lines, so a page that is turned comes out as one that is not.
- Headers and footers are exported as the headers and footers of the Word or RTF file, with the number of each page, and
  once before and after the text of a web page. Watermarks, backgrounds and the numbers of lines are left out.
  A Word file of more pages than it has room for, each with its own header or footer, asks for fewer pages at a time.

## 0.2.2026122913

- Changes since 0.2.2026122801.

## 0.2.2026122821

- The selection bar moves into the page margin when there is room. Dragging across it starts a new text selection.
- Changing fonts keeps each part of a line or paragraph visible, invisible or outlined as before.
- A visible signature uses available fonts and names any characters it cannot show before signing. Opening a dynamic XFA form names characters its pages show as question marks.
- When people edit together, a tool reserves the same pages and objects as the editor, including the comments on a page it rotates.
- Dragging a text selection past the edge scrolls at the same speed on screens with different refresh rates.
  While the pages scroll, the selection ends at the pointer.
- In a document that others edit too, a step another app sends is read in the form the tools list, and refused when the document changed since the app read it. Both were dropped on the way to the engine.

## 0.2.2026122801

- You can undo and redo a page rotation after a host inserts a page or adds a comment. The new page or comment stays.
- A host edit keeps your undo and redo history after an optimized save.
- The editor counts live edits it drops when someone rewrites the PDF and warns you about the loss.
- A host's comments and replies carry its author ID. The ID stays out of the saved PDF.
- A protected PDF whose index is damaged asks for its password and stays protected when it is saved. When the file names protection that cannot be read, saving is refused.
- A PDF with part of its index missing shows what the rest of it lists. If editing a page or saving the file could lose a newer version, the editor asks for a complete copy.
- Undo and redo keep what others changed. A batch of yours that fails leaves what you could redo as it was, also after an agent or a host has changed something, and a host that flattens marks on saving leaves your undo and redo alone.
- After saving an optimized copy, Undo and Redo refuse a step that would take back somebody else's edit. They also refuse to write the whole file anew if that would lose words a collaborator just changed in a comment.
- Undoing or redoing a step that wrote the whole file anew (applied redactions, a cleaned or protected file) is refused while the document has edits made since, and says so: take those back first.
- A save that is still being written when the document changes again is known for what it holds once it is done: an undo back to it leaves nothing unsaved, also in a protected PDF, which stays protected. A document stays unsaved while an earlier save may still reach the file, also after a later one failed or the file was read again, and has nothing unsaved when a collaborator takes back the change that came since.
- One who may only view or comment still may do no more after the file was replaced by another program and read again.
- When another program adds a comment while an earlier copy is still being saved, reading the file again shows the comment and keeps the document marked unsaved.
- An agent's measurements, redaction marks, Fill & Sign marks and review states carry the agent's own name and identity, as its comments do. Another author's `author` or `name` is refused on every one of them.
- A comment thread shows every reply under it, however deep, also where another program gave the comments no ids: they are what deleting the thread takes. One who may only comment deletes no thread with somebody else's reply in it. A form field or a link that names a comment stays when the comment is deleted.
- A damaged file whose latest save cannot be read in full opens read-only and names the object. It showed an older version of a page or a text, and the next save kept that one. When an older part of its index is damaged, a save that would leave out the objects listed there is refused.
- Changing a word on a page leaves the rest of its line or paragraph as it was drawn. A sign the font has twice could change its picture, a sign whose meaning the file does not say was dropped, and one ligature in the line put the whole line into another font. Text in another font that stands in the line or after it keeps its place. A change that does not say which of two signs that read alike it means, and one of text written from right to left, are refused with what to do instead.
- Text of a Symbol or ZapfDingbats font held in the file is read as the signs it shows, also where the file names them by private characters, as many office programs do. A bullet or an alpha was read as a letter or as nothing readable, and was not found or copied.
- Changing a word keeps signs drawn over it whose meaning the file does not say. On a long line with changes of appearance or spacing, the editor may ask you to change the two ends separately.
- Flattening comments keeps a comment that draws nothing, with all its replies, and says on which pages. This includes a sound or a stamp whose picture is missing, empty or draws only invisible text.
- An agent's comments carry the agent's own identity beside the name it shows, so it can change its own words and no one else's of the same name. A step the editor runs for you is an agent's too: it no longer changes what you wrote yourself.
- An agent that deletes a comment is refused when somebody has replied to it or to a reply under it since the agent read it. Check marks and changes of review state count too.
- A change a host makes through the tools is in nobody's undo history: the person's Undo takes back their own last step and leaves the host's change, and their Redo stays. The host's change was undone in its place.
- A PDF whose edits were all taken back has nothing unsaved, also when a person and an agent took theirs back in another order than they made them, and it is saved as the file it was, byte for byte. While nobody has said whether the last save reached the file, the document stays unsaved.
- A PDF protected with an open password opens again: the editor asks for the password, once more after a wrong one, and tells a wrong password from a damaged file. The document stays under its password over edits, saves and a file read again, until the protection is removed. A file whose password only restricts printing, copying or changes opens without asking.
- What a redaction covers leaves the saved file. The whole of a picture partly under a mark stayed in the file though the page no longer showed it, as did the text that stands in for redacted text, replies to a removed comment, the coordinates of an outline partly under the mark, and page thumbnails. The covered part is cut out of the picture and the outline; a picture that can't be read, or is too large to clear, goes whole.
- A redaction takes the letters under its mark in every font: those of the standard fonts without widths of their own, in vertical writing, and in fonts that name a character map (as many Chinese, Japanese and Korean files do) instead of holding one. The last letters of a name could stay, or its neighbour go in its place. The page is read again afterwards, and a redaction that would leave something under a mark is refused.
- A mark on a line of text is refused, naming the font, when the file does not say how wide the font's characters are: which of them the mark covers can't be told. Nothing changes then, and marks elsewhere on the page can be applied.
- A redaction in an XFA form takes the form's XFA data, a second copy of its texts and values, out of the whole file when a mark lies on the form: the document becomes an ordinary PDF form. The confirmation says so before, and `redaction.apply` answers it in `warnings`. Marks that lie on no part of the form leave the data as it is. Where the form's layout could not be worked out, a mark on one of its fields is refused.
- Removing hidden information takes it out of the file, not only off the page.
- Several commands sent as one step (`edit.batch`) act on the pages, links, texts and pictures their ids named when the step began, wherever the commands before moved them. After the first of two pages was deleted, the second id named the page behind it. A command whose object can no longer be told from another is refused, and the whole step with it.
- A step of more than a hundred commands is undone whole, and taken back whole when one of its commands fails.
- Flattening a form keeps the values of fields whose file stores no appearance for them.
- A text or choice field that holds the word `Off` reads as `Off`. It read as empty.
- Fields of one name, on a duplicated page or in combined forms, are one field: a value goes into all of them or, where one does not take it, into none, and deleting the field deletes them all. A read-only one keeps its own value, and `form.fill` names it in `rejected` as `locked`. A field of another kind that has the same name is left alone. A redaction deletes the one under the mark. Only the first was filled, deleted or redacted.
- A number typed as `12,50` is 12.5 in a field that writes its decimals after a comma, and is refused in one that does not. It became 1250.
- A Word document or web page exported from a scanned PDF holds scans stored as fax, JBIG2 or JPEG 2000 pictures. They were left out. A page whose text or pictures can't be read is named and the export refused, where the file lacked them and said nothing.
- The undo history of a large file takes less memory.
- `pdfa.convert` (Save as PDF/A) writes the fonts a file names and does not hold into it, such as Helvetica of added text, text boxes and form fields, so such a file becomes PDF/A. The page looks and reads as before. A composite font the file does not hold, and a font with a character the kit has no shape for, stay as they are and are named.
- Text in Symbol and ZapfDingbats is read as the signs it shows. A file seldom says what those are, so an alpha was read as `a` when the text was edited or the font went by another name, and a check mark as nothing: neither was found or copied. Search finds Δ, Ω and μ by the signs a keyboard has for them too, and Save as PDF/A writes down what each sign is.
- The font SymbolMT, where the file does not hold it, is drawn with Symbol's signs. It was drawn as Latin letters. A font the file does not hold that only has "Dingbats" in its name is no longer drawn with the signs of ZapfDingbats.
- An object of a damaged file that can't be read is no longer dropped without a word when the file is written anew. The edit is refused, naming the object, and the file stays as it is. A file every save would write anew opens read-only and says which object it is; its pages can still be extracted.
- Extracting, splitting, combining, inserting and duplicating pages stop at an object of the file that can't be read and name it. The page came out blank, or was missing, and nothing was said.
- A comment, a form field, a signature, a watermark, an edit or a redaction on a page whose list of comments or of fonts and pictures can't be read is refused. The list was replaced by a new one.
- Setting a password keeps the private data another program stores for a page (`/PieceInfo`). It was dropped where the page only refers to it.
- A file with a damaged page opens read-only and says which object of the file can't be read. A comment, an edit, a signature or a redaction could land on the page after the one it was made on. A file whose list of pages names a page twice opens read-only for the same reason.
- The pages after a damaged one are shown, as is the rest of a page after a part of it that can't be read. They were missing, and a file whose first page was damaged could not be opened.
- A page whose content may be longer than could be read, because the file's note of its length is damaged, is shown, and changing or redacting it is refused. What was not read was dropped without a word.
- In a damaged file the newest version of an object is the one that is shown and saved. An older one could take its place.
- A PDF whose trailer counts more objects than a file can have takes comments without losing its own pages. A new object could take the place of the document's catalog or a page. A file that numbers its own objects that high opens read-only and says why.
- Ctrl+C copies the selected text in a browser built on WebKit on Linux while the pages have the keyboard. Only the Copy button did.
- `pdfa.verify` names a file whose first line no comment of binary bytes follows, which PDF/A asks for, and `pdfa.convert` writes such a file anew. It was called compliant.
- Today's date in Fill & Sign and the date and time on a dynamic stamp are the person's own in the editor, in the browser's time zone. They were UTC, so in Shanghai the morning's date was yesterday's. A stamp an agent puts on without the editor says `UTC` after its time.
- The test that no tool leaves its root folder passes on Windows without Developer Mode. It planted no link there, so about 15 tools wrote inside the root and were counted as leaks; it now makes a junction. What the tools refuse is unchanged.

## 0.2.2026122601

- A PDF opens without the kit's Chinese font, four megabytes the editor read and kept twice for every file, unless the file names a Chinese font it does not embed or somebody writes Chinese into it. A page drawn before the font came is drawn again.
- A host's steps through the tools (`origin: "system"`) take the parameters and ids `pdf_commands` lists, on a file that is open too, and answer the same ids. The kit read them as its editor's own calls and refused what the guide shows, such as `page.insertBlank`.
- An agent reads every bookmark of a long list: a page of `bookmark.list` is one that reaches it whole, and `next` goes on from its end. A page of 100 was cut on the way, and `next` passed over the rest of it.
- The summary of a PDF says what is in it (`12 pages`). It was the size of the picture.
- Text is added to a page in any font installed on the computer (`page.addText` and `content.set`, `fontFamily`), by any of its names, such as a Chinese font by its Chinese one. Only the kit's own fonts were taken, and every other name was refused. The page carries the shapes and the text, so it reads the same where the font is not installed.
- A header, a footer and a watermark are written in Chinese, and in any other script the kit's fonts have; they were refused. The pages of one share its glyphs, which go when it is replaced or removed.
- A measurement's label, the name on a stamp and the words over a redacted area are drawn in Chinese. They became `?`, the last for good while `redaction.apply` said it had worked. Words no font here can draw are refused by `redaction.mark`, and by `redaction.apply` before anything is removed.
- A Chinese text added to a page takes the glyphs drawn for it out of the file when it is changed or deleted.
- An agent exports the pages it names: `pages` of `file.export` is one string of page numbers and ranges (`"1-3,5"`) in the command's schema too, which asked for a list of page ids the command refused.
- `file.properties` says `hasJavascript` for a script only, wherever the file has it. Any action of a form field counted, such as a button that opens a web address, while a script that runs when the document or a page opens did not.
- A check mark on a comment has an empty appearance, as a reply has, so the file still converts to PDF/A.
- `comment.mark`, `comment.resolve` and `comment.setReviewState` write the caller's name, and without one the state alone. They wrote `set by unknown`.
- `pdfa.verify` and `pdfa.convert` name the fonts not embedded that a page or an appearance has in its own resources, such as Helvetica of added text; such a file was called compliant.
- A page keeps its label (i, ii, A-1 …) when pages are moved, deleted, inserted, duplicated, extracted or combined, and a page of another file brings its own. The labels stayed where they were, so without one page of the front matter the first page of the body became `iii`. A new blank page has none, a file that counts from 1 goes on counting, and `page.number` renumbers.
- Text that no font here can draw (Chinese in a headless process, say) no longer goes to `?` in silence: `form.fill`, `form.setProps`, `form.addField`, `comment.add`, `fillSign.add`, `measure.distance` and every other edit that draws it answer a warning that names the characters, and the editor shows them in a notice.
- Flattening refuses while a field, text box, stamp or measurement it would merge into the page shows `?` for a character of its text, whichever program drew it, and changes nothing; so does removing the form with the hidden information. It kept only the `?`: the value was gone. Where a font for it came since, the text is drawn again and flattened.
- A button's caption is drawn from the kit's document fonts, as a field's value is. Chinese in it showed as `?`.
- A field of one line shows the line breaks of its value as spaces. It showed `?`.

## 0.2.8

- `pdf.scripts-not-run` is no longer reported for a form whose only scripts are the standard formats, checks and calculations Kition PDF performs itself.
- Recognize text is in no menu where it cannot run: the packages do not hold the models it needs.
- `form.addField` names an agent only the field kinds it may give; a date is a text field with a date format.
- File › Export… (Cmd+Shift+E) writes the pages as PNG or JPEG pictures, one file a page, the whole document's text, a Word document or a web page.
- `kit.json` claims conformance level `agent-ready`: when another program writes the file anew while an agent's session has undo history, `pdf_inspect` answers the new file and says it changed (`changedOutside`), and the undo steps of the old file end. Every call was refused until then.
- An agent exports the document: `pdf_export` (`file.export`) writes the pages as PNG or JPEG pictures (`pages`, `dpi`, `quality`), their text (`txt`), a Word document (`docx`) or a web page (`html`).
- `pdf_inspect`'s preview takes a `target` (a page, a comment, a link, a form field or an item of page content, by its `id`, or a diagnostic's target), draws up to 2 pixels per point and up to 4096 pixels a side, and without a target draws the whole document. `file.render` is the command behind it and is no longer a step's (`page` and `doc` are gone).
- `pdf_check` reports text cut off by its form field or text box (`pdf.text-overflow`) and added content outside its page (`pdf.content-off-page`).
- A file put back to an earlier revision while a session holds a later one is read again instead of refused.
- A document brought back to its saved state by an undo or redo is its file again, so a change another program makes to the file is taken in instead of refused. An undo that does not lead back to what the file holds leaves the document unsaved, and Revert after an undo past a save gives the saved file.
- The pages no longer jump by half the options bar when it comes just as a page is drawn (a note pressed, a comment chosen in the panel), which could make a double-click on a note miss it.
- Full screen is no longer shown for a moment with the find bar over the page when it was open.
- A comment's user ids are never read from a file: an object read from a PDF's bytes comes without `/KitionAuthor` and `/KitionMentions`, so `comment.list`, editing a comment, the KDM state and pages inserted from another PDF take no identity a file holds; only the session's (and its KDM state's) count. The boolean `"detached": true` overlay form is no longer read.

## 0.2.7

- A PDF carries no Kition identity: no save writes `/Info /KitionDocId`, and one an older file holds is not read and is dropped when a save writes the information dictionary. `file.identity` answers none and `file.fork` writes the same bytes; a KDM state made for a file has the id its bytes name.
- One comment permission rule (KitCommon CM-C12) in the kit's own comment commands, by the person's role (`setCommentRole`: edit, comment, view): a commenter edits, deletes and moves only their own comments (a thread only when every comment in it is theirs), anyone who names themselves changes only their own comments' text, and one who may only view changes none. `comment.edit`, `comment.delete` and `comment.move` take `author` and `name`. The comments panel's own `canEdit`/`canDelete` are gone (the SDK's default applies).
- `comment.edit` checks that a comment's text is the caller's own in every role whenever anyone is named: the call's `author` or `name`, or the person the session serves (`setCommentName`, whose name a person's call is matched by first); an editor who named no one changed anyone's text. A commenter deletes a reply only when the replies under it, which go with it, are theirs too (KitCommon CM-C12).
- `comment.list` names a comment `comment:<annotation id>`, never its thread's id (a thread was named like its first comment, so the comments part, which holds each id once, refused the list and a PDF with comments kept no KDM state). In the editor a thread stays its annotation's id; to an agent it is `thread:<annotation id>` (was `comment:…`). `id` takes only a thread (a reply names none), `comment` only a comment's `comment:…`; `comment.reply` takes `comment` to answer one reply, and answers the reply's `comment:…`.
- A comment thread is `thread:<annotation id>` in the editor too, as to an agent: `comment.list`, the answers (`comment.add`'s, `comment.goto`'s) and the comments part name it so, and the comment commands take `id` only in that form (a bare annotation id is refused); a comment stays `comment:<annotation id>`.
- The development host is opened with `?kdm-state=1` (was `?replica=1`); the test host no longer sends `othersReadOnly`.
- No user id goes into a PDF (KitCommon CM-C13): no save writes `/KitionAuthor` or `/KitionMentions` (`kition_pdf_cos::PRIVATE_COMMENT_KEYS`), appended or rewritten; names stay as `/T` and the plain "@Name" in `/Contents`. The open document and its KDM state still hold them, and the session keeps them across saves (`kition_pdf_annot::CommentIds`): taken after every change, from an older file's keys when it opens, and put back into a comment's object before its text or mentions change.
- The engine exports `reconcileComments`, `setCommentRole` and `setCommentName` (`kition_kit::export_comment_members!`; the hand-written `setCommentRole` is gone). On opening, a `mirror` comments part gives the comments back their authors' user ids and, while a comment's body is the part's, the mentioned people's, by `/NM` (`kition_kit::comments::reconcile_own`); the file and the undo history are untouched. `setCommentName`: a comment whose author is only the person's name is theirs for a call that names no one.

## 0.2.6

- Changes since 0.2.5.

## 0.2.5

- Changes since 0.2.4.

## 0.2.4

- Changes since 0.2.3.

## 0.2.3

- The manifest declares KHP 202612. The document format is unchanged.

## 0.2.2

- The editor uses Kition SDK 0.2.2. Agents use the same commands and data types in the editor and in headless sessions.

- An agent runs only the commands it is offered: the kit's own check is an allow-list, so a command
  new to the engine is the person's until it is listed. `file.render` is offered to agents (a
  picture of one page), as the kept way of `page.render` and `comment.previewImage` says. A
  comment's `anchor` and its `point` refuse a member they do not list. Another writer's change of
  a field's go-to, reset or show/hide actions refuses an agent's `form.setActions` that rests on
  them, and a metadata write no longer rests on when another program last saved (`/ModDate`).
## 0.2.0

- Version 0.2.0: Kition's vocabulary unification is an incompatible change, so every Kition
  package moves from 0.1.x to 0.2.0 together. Protocol and format versions stay 1.
- The person's view (page and camera) is kept by the host (`view-state`), not in the browser's
  storage.
- Comments are PDF annotations on every host; a comment written for a known person carries their
  identity in `/KitionAuthor` beside the name. The headless kit declares `model.liveStart` and
  `model.liveReceive`.
- A PDF carries its document id in `/Info /KitionDocId`, written by the kit's first save;
  `file.identity` reads it and `file.fork` writes a new one.
- A certified document refuses, before the edit, what its certification's DocMDP level does not
  allow, and says why.
- Co-editing: a writing command the lease table does not name locks the pages it names, or the whole
  document; a lease held from a press or a focus is confirmed before its commit writes.
- No document scripts: `script.run`, `script.list`, `script.set`, `script.enabled` and
  `form.setScript` are removed, with the editor's JavaScript console and document scripts entries.
  A script the file holds is kept as it is; `form.listActions` lists one as not run, and
  `form.setActions` refuses a script.
- No JavaScript at all, for security: Kition PDF runs no script a document holds. The JavaScript
  and FormCalc runtime is removed with its crate (`kition-pdf-js`, and with it `boa_engine`), so a
  form field's keystroke, format, validate and calculate scripts and an XFA form's scripts no longer
  run on open, on a fill or on a click; the JavaScript preference and the Action Wizard's "Run a
  JavaScript" step go too. A field's standard format, validation and calculation, which a file holds
  as built-in script calls of a fixed shape (and `form.setProps` writes), are performed by the kit
  itself; any other script is kept untouched and does nothing. `pdf_check` reports
  `pdf.scripts-not-run` (info) once for a document that holds scripts.

## 0.1.0

The first public version of Kition PDF.
