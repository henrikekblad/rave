-- Which account mail belongs to (fetch/source.rs): an account with a
-- "deliver to folder" of its own and filters on (LMTP, the Sieve script
-- decides where its mail goes) delivers into the inbox as well as its
-- folder, since mail no rule files stays in the inbox. Its addresses now
-- count there, so inbox rows classified without them become unknown again
-- for the sync worker's source backfill (as after V107). Nothing changes
-- without such an account.
UPDATE messages SET fetched_from = NULL
 WHERE folder = 'INBOX' AND fetched_from IS NOT NULL
   AND EXISTS (SELECT 1 FROM fetch_accounts
                WHERE apply_filters = 1 AND deliver_folder IS NOT NULL
                  AND deliver_folder <> '' AND upper(deliver_folder) <> 'INBOX');
