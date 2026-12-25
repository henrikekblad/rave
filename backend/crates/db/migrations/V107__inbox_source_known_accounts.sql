-- Which account mail belongs to (fetch/source.rs), two corrections:
--
-- 1. A source only names a connected account: an X-Rave-Fetched-From header
--    a sender wrote into directly delivered mail no longer counts unless it
--    is one of the accounts' names. Inbox rows naming no account (such a
--    header, stored before) become unknown again. A name with characters the
--    header carries as '?' does not match here and is simply classified
--    again.
-- 2. A folder an account delivers into ("deliver to folder") is that
--    account's inbox: its sources are now kept current like the inbox's, and
--    its mail that names no account is the account's. Its rows, mostly stored
--    as direct ('') before, all become unknown again.
--
-- The sync worker's source backfill fills NULL back in (a batch per cycle,
-- newest first, the inbox first, as after V087). Other folders do not show a
-- source, so they are left alone.
UPDATE messages SET fetched_from = NULL
 WHERE folder = 'INBOX' AND fetched_from <> ''
   AND fetched_from NOT IN (SELECT name FROM fetch_accounts);
UPDATE messages SET fetched_from = NULL
 WHERE folder <> 'INBOX' AND fetched_from IS NOT NULL
   AND folder IN (SELECT deliver_folder FROM fetch_accounts);
