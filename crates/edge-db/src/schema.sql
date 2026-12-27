-- What `edge` knows (ADR 0060). `app` writes the whole file anew for each change, so there are no migrations: a change here
-- is a new FORMAT in lib.rs. Nothing about accounts, sessions or files of sites belongs here.

-- The sites that ask for a password, and the texts that can be read once. A name that is not here is unknown to `edge`.
CREATE TABLE protected_sites (
    -- <name>.<site base>, in lower case.
    host              TEXT    PRIMARY KEY,
    -- Whether the internet gets the site too. The tunnel listener answers any other one like an unknown name.
    is_public         INTEGER NOT NULL CHECK (is_public IN (0, 1)),
    -- Argon2id, with its parameters. NULL: it has no password.
    password_hash     TEXT,
    -- Random and new with every password: a cookie counts for one of them.
    password_version  BLOB    CHECK (length(password_version) = 16),
    -- Whether it is a text that can be read once.
    read_once         INTEGER NOT NULL CHECK (read_once IN (0, 1)),
    -- Which version of the text it is, while nobody has read it. NULL: somebody has.
    read_id           BLOB    CHECK (length(read_id) = 16),
    CHECK ((password_hash IS NULL) = (password_version IS NULL)),
    CHECK (read_once = 1 OR (read_id IS NULL AND password_hash IS NOT NULL))
) STRICT, WITHOUT ROWID;

-- The keys that sign the cookie of a visitor. The one with the highest id signs, all of them count.
CREATE TABLE pass_keys (
    id       INTEGER PRIMARY KEY,
    key      BLOB    NOT NULL CHECK (length(key) = 32),
    -- When `app` made it (Unix milliseconds). `app` alone looks at it, to replace the key in time.
    made_at  INTEGER NOT NULL
) STRICT;

-- Random and new with every file: `app` compares it with its database, to notice that one of the two was put back. One row. It stays as it is in every
-- FORMAT: `app` reads it from the file of another build too (ADR 0074).
CREATE TABLE file_mark (
    mark  BLOB NOT NULL CHECK (length(mark) = 16)
) STRICT;
