-- Bodies the deep indexer could not fetch; after a few failures it stops trying
-- (they were fetched again every 30-second cycle, forever).
ALTER TABLE messages ADD COLUMN index_failures INTEGER NOT NULL DEFAULT 0;
