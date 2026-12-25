-- Who began the publish that is under way (H-05, ADR 0057). Applied once by the migration runner; never edit an applied
-- migration, add a new file instead.

-- As `audit_log.actor` has it: numbers of the account and of its token, or that it was a session. The app finishes a publish
-- in the background, after a restart too, and the audit log still has to name whoever asked for it. NULL: nobody publishes,
-- or the publish was begun before this.
ALTER TABLE site_drafts ADD COLUMN publish_actor TEXT
    CHECK (publish_actor IS NULL OR state = 'publishing');
