-- How many pages a content has (a PDF's pages; a Word, PowerPoint or
-- OpenDocument file's own count, as its program saved it), for the Files
-- grid ("12 pages") (crate::files::pages). Per content, so every file and
-- version with the same bytes shares it. NULL: not counted yet (the text
-- reader counts new contents, a background pass the ones from before);
-- 0: no pages to count (not a document, or unreadable).
ALTER TABLE file_blobs ADD COLUMN pages INTEGER;
