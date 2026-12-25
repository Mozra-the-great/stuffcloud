-- What `edge` knows (ADR 0060). `app` writes the whole file anew for each change, so there are no migrations: a change here
-- is a new FORMAT in lib.rs. Nothing about accounts, sessions or files of sites belongs here.

-- The sites that ask for a password. A name that is not here is unknown to `edge`.
CREATE TABLE protected_sites (
    -- <name>.<site base>, in lower case.
    host              TEXT    PRIMARY KEY,
    -- Whether the internet gets the site too. The tunnel listener answers any other one like an unknown name.
    is_public         INTEGER NOT NULL CHECK (is_public IN (0, 1)),
    -- Argon2id, with its parameters.
    password_hash     TEXT    NOT NULL,
    -- Random and new with every password: a cookie counts for one of them.
    password_version  BLOB    NOT NULL CHECK (length(password_version) = 16)
) STRICT, WITHOUT ROWID;

-- The keys that sign the cookie of a visitor. The one with the highest id signs, all of them count.
CREATE TABLE pass_keys (
    id       INTEGER PRIMARY KEY,
    key      BLOB    NOT NULL CHECK (length(key) = 32),
    -- When `app` made it (Unix milliseconds). `app` alone looks at it, to replace the key in time.
    made_at  INTEGER NOT NULL
) STRICT;

-- Random and new with every file: `app` compares it with its database, to notice that one of the two was put back. One row.
CREATE TABLE file_mark (
    mark  BLOB NOT NULL CHECK (length(mark) = 16)
) STRICT;
