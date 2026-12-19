-- Token provenance (A-08 review, #299, ADR 0023 addendum). Applied once by the migration
-- runner; never edit an applied migration, add a new file instead.
--
-- A token with `tokens:write` may make child tokens (a subset of its scopes, never ending
-- later). `issued_by_token_id` names the token that made a token, so revoking, rotating or
-- narrowing the parent ends the children too (the store lists the descendants and audits each
-- one; `ON DELETE CASCADE` with `PRAGMA foreign_keys = ON` is the second line of defence when a
-- row is deleted any other way, for example with its owner). It is NULL for a token made by a
-- browser session, the operator's command line or the bootstrap, and for every token that
-- existed before this migration (their provenance was never recorded).
--
-- A parent exists before its children, so the references form a forest and never a cycle. The
-- column is set when a token is created and never changes. It holds an internal id only: no
-- name, prefix, secret or address.
ALTER TABLE api_tokens
    ADD COLUMN issued_by_token_id INTEGER REFERENCES api_tokens (id) ON DELETE CASCADE;
CREATE INDEX api_tokens_by_issuer ON api_tokens (issued_by_token_id)
    WHERE issued_by_token_id IS NOT NULL;
