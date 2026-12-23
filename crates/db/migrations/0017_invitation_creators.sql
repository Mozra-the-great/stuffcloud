-- Who made an invitation is looked up in the audit log when a token ends (#320, #399, ADR 0025).
-- Applied once by the migration runner; never edit an applied migration, add a new file instead.
--
-- Without this the look reads the whole log, once for each token that ends, on the one connection. The
-- index holds only the rows it needs, so the other rows cost nothing to write.
CREATE INDEX audit_log_invitation_creators ON audit_log (key) WHERE action = 'invitation.created';
