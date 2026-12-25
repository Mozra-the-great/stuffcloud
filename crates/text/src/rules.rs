//! What the languages look like: tables only, read by [`crate::lexer`].

/// How a language is coloured.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Form {
    /// Not at all.
    Plain,
    /// It is rendered, not coloured.
    Markdown,
    /// Comments, strings, numbers and words.
    Code(&'static Rules),
    /// Tags with attributes.
    Markup,
    /// Lines that came and went.
    Diff,
}

/// A piece between two marks.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Quoted {
    pub(crate) open: &'static str,
    pub(crate) close: &'static str,
    /// The character that takes the meaning of the next one away.
    pub(crate) escape: Option<char>,
    pub(crate) reach: Reach,
}

/// How far a string without an end goes.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    /// It is none when it does not end within a few characters: `'` also starts a lifetime in Rust.
    Char,
    /// To the end of the line.
    Line,
    /// To the end of the text.
    Text,
}

/// The rules of a language.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Rules {
    pub(crate) line_comments: &'static [&'static str],
    /// They count before the ones of a line: `--[[` before `--`.
    pub(crate) block_comments: &'static [(&'static str, &'static str)],
    pub(crate) strings: &'static [Quoted],
    /// Words with a meaning of their own.
    pub(crate) words: &'static [&'static str],
    /// Whether these words count in upper and lower case.
    pub(crate) any_case: bool,
    /// Whether a comment starts only after a space, and a string not right after a word: `a#b`, `don't`.
    pub(crate) loose: bool,
    /// Whether a line can start with a name before `:` or `=`, or a section in brackets.
    pub(crate) keys: bool,
}

const fn quoted(
    open: &'static str,
    close: &'static str,
    escape: Option<char>,
    reach: Reach,
) -> Quoted {
    Quoted {
        open,
        close,
        escape,
        reach,
    }
}

const ESCAPE: Option<char> = Some('\\');
const DOUBLE: Quoted = quoted("\"", "\"", ESCAPE, Reach::Line);
const SINGLE: Quoted = quoted("'", "'", ESCAPE, Reach::Line);
const CHAR: Quoted = quoted("'", "'", ESCAPE, Reach::Char);
const TEMPLATE: Quoted = quoted("`", "`", ESCAPE, Reach::Text);
const THREE_DOUBLE: Quoted = quoted("\"\"\"", "\"\"\"", ESCAPE, Reach::Text);
const THREE_SINGLE: Quoted = quoted("'''", "'''", ESCAPE, Reach::Text);
const SLASHES: &[(&str, &str)] = &[("/*", "*/")];

/// The start of every table.
const NONE: Rules = Rules {
    line_comments: &[],
    block_comments: &[],
    strings: &[DOUBLE, SINGLE],
    words: &[],
    any_case: false,
    loose: false,
    keys: false,
};

/// Languages in the family of C.
const C_LIKE: Rules = Rules {
    line_comments: &["//"],
    block_comments: SLASHES,
    strings: &[DOUBLE, CHAR],
    ..NONE
};

#[rustfmt::skip]
pub(crate) const C: Rules = Rules {
    words: &["NULL", "auto", "bool", "break", "case", "char", "const", "constexpr", "continue", "default", "do", "double", "else", "enum", "extern", "false", "float", "for", "goto", "if", "inline", "int", "long", "nullptr", "register", "restrict", "return", "short", "signed", "sizeof", "static", "struct", "switch", "true", "typedef", "union", "unsigned", "void", "volatile", "while"],
    ..C_LIKE
};

#[rustfmt::skip]
pub(crate) const CPP: Rules = Rules {
    words: &["NULL", "alignas", "alignof", "auto", "bool", "break", "case", "catch", "char", "class", "co_await", "co_return", "co_yield", "concept", "const", "consteval", "constexpr", "constinit", "continue", "decltype", "default", "delete", "do", "double", "else", "enum", "explicit", "export", "extern", "false", "final", "float", "for", "friend", "goto", "if", "import", "inline", "int", "long", "module", "mutable", "namespace", "new", "noexcept", "nullptr", "operator", "override", "private", "protected", "public", "requires", "return", "short", "signed", "sizeof", "static", "static_assert", "struct", "switch", "template", "this", "thread_local", "throw", "true", "try", "typedef", "typeid", "typename", "union", "unsigned", "using", "virtual", "void", "volatile", "while"],
    ..C_LIKE
};

#[rustfmt::skip]
pub(crate) const CSHARP: Rules = Rules {
    strings: &[THREE_DOUBLE, quoted("@\"", "\"", None, Reach::Text), DOUBLE, CHAR],
    words: &["abstract", "as", "async", "await", "base", "bool", "break", "byte", "case", "catch", "char", "checked", "class", "const", "continue", "decimal", "default", "delegate", "do", "double", "else", "enum", "event", "explicit", "extern", "false", "finally", "fixed", "float", "for", "foreach", "get", "goto", "if", "implicit", "in", "init", "int", "interface", "internal", "is", "lock", "long", "namespace", "new", "null", "object", "operator", "out", "override", "params", "private", "protected", "public", "readonly", "record", "ref", "required", "return", "sealed", "set", "short", "sizeof", "static", "string", "struct", "switch", "this", "throw", "true", "try", "typeof", "uint", "ulong", "unsafe", "using", "var", "virtual", "void", "volatile", "when", "where", "while", "yield"],
    ..C_LIKE
};

#[rustfmt::skip]
pub(crate) const JAVA: Rules = Rules {
    strings: &[THREE_DOUBLE, DOUBLE, CHAR],
    words: &["abstract", "assert", "boolean", "break", "byte", "case", "catch", "char", "class", "const", "continue", "default", "do", "double", "else", "enum", "extends", "false", "final", "finally", "float", "for", "goto", "if", "implements", "import", "instanceof", "int", "interface", "long", "native", "new", "null", "package", "permits", "private", "protected", "public", "record", "return", "sealed", "short", "static", "strictfp", "super", "switch", "synchronized", "this", "throw", "throws", "transient", "true", "try", "var", "void", "volatile", "while", "yield"],
    ..C_LIKE
};

#[rustfmt::skip]
pub(crate) const KOTLIN: Rules = Rules {
    strings: &[THREE_DOUBLE, DOUBLE, CHAR],
    words: &["abstract", "as", "break", "by", "class", "companion", "const", "constructor", "continue", "data", "do", "else", "enum", "false", "final", "finally", "for", "fun", "if", "import", "in", "init", "inline", "interface", "internal", "is", "lateinit", "null", "object", "open", "operator", "out", "override", "package", "private", "protected", "public", "return", "sealed", "super", "suspend", "this", "throw", "true", "try", "typealias", "val", "var", "vararg", "when", "where", "while"],
    ..C_LIKE
};

#[rustfmt::skip]
pub(crate) const SWIFT: Rules = Rules {
    strings: &[THREE_DOUBLE, DOUBLE],
    words: &["actor", "as", "associatedtype", "async", "await", "break", "case", "catch", "class", "continue", "default", "defer", "deinit", "do", "else", "enum", "extension", "fallthrough", "false", "fileprivate", "final", "for", "func", "guard", "if", "import", "in", "init", "inout", "internal", "is", "lazy", "let", "mutating", "nil", "open", "operator", "override", "private", "protocol", "public", "repeat", "rethrows", "return", "self", "some", "static", "struct", "subscript", "super", "switch", "throw", "throws", "true", "try", "typealias", "unowned", "var", "weak", "where", "while"],
    ..C_LIKE
};

#[rustfmt::skip]
pub(crate) const GO: Rules = Rules {
    strings: &[DOUBLE, CHAR, quoted("`", "`", None, Reach::Text)],
    words: &["any", "bool", "break", "byte", "case", "chan", "const", "continue", "default", "defer", "else", "error", "fallthrough", "false", "float64", "for", "func", "go", "goto", "if", "import", "int", "int64", "interface", "iota", "make", "map", "nil", "package", "range", "return", "rune", "select", "string", "struct", "switch", "true", "type", "uint", "uint64", "var"],
    ..C_LIKE
};

#[rustfmt::skip]
pub(crate) const RUST: Rules = Rules {
    strings: &[quoted("r##\"", "\"##", None, Reach::Text), quoted("r#\"", "\"#", None, Reach::Text), quoted("r\"", "\"", None, Reach::Text), quoted("\"", "\"", ESCAPE, Reach::Text), CHAR],
    words: &["Self", "as", "async", "await", "bool", "break", "char", "const", "continue", "crate", "dyn", "else", "enum", "extern", "f32", "f64", "false", "fn", "for", "i128", "i16", "i32", "i64", "i8", "if", "impl", "in", "isize", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "static", "str", "struct", "super", "trait", "true", "type", "u128", "u16", "u32", "u64", "u8", "union", "unsafe", "use", "usize", "where", "while"],
    ..C_LIKE
};

#[rustfmt::skip]
pub(crate) const JAVASCRIPT: Rules = Rules {
    strings: &[DOUBLE, SINGLE, TEMPLATE],
    words: &["abstract", "any", "as", "async", "await", "boolean", "break", "case", "catch", "class", "const", "continue", "debugger", "declare", "default", "delete", "do", "else", "enum", "export", "extends", "false", "finally", "for", "from", "function", "get", "if", "implements", "import", "in", "instanceof", "interface", "keyof", "let", "namespace", "never", "new", "null", "number", "of", "private", "protected", "public", "readonly", "return", "satisfies", "set", "static", "string", "super", "switch", "this", "throw", "true", "try", "type", "typeof", "undefined", "unknown", "var", "void", "while", "with", "yield"],
    ..C_LIKE
};

#[rustfmt::skip]
pub(crate) const PHP: Rules = Rules {
    line_comments: &["//", "#"],
    block_comments: SLASHES,
    strings: &[quoted("\"", "\"", ESCAPE, Reach::Text), quoted("'", "'", ESCAPE, Reach::Text)],
    words: &["abstract", "and", "array", "as", "break", "case", "catch", "class", "clone", "const", "continue", "declare", "default", "do", "echo", "else", "elseif", "empty", "enum", "extends", "false", "final", "finally", "fn", "for", "foreach", "function", "global", "goto", "if", "implements", "include", "include_once", "instanceof", "interface", "isset", "match", "namespace", "new", "null", "or", "print", "private", "protected", "public", "readonly", "require", "require_once", "return", "static", "switch", "this", "throw", "trait", "true", "try", "unset", "use", "var", "while", "xor", "yield"],
    any_case: true,
    ..NONE
};

pub(crate) const CSS: Rules = Rules {
    block_comments: SLASHES,
    line_comments: &["//"],
    keys: true,
    loose: true,
    ..NONE
};

pub(crate) const JSON: Rules = Rules {
    line_comments: &["//"],
    block_comments: SLASHES,
    strings: &[DOUBLE],
    words: &["false", "null", "true"],
    ..NONE
};

#[rustfmt::skip]
pub(crate) const PYTHON: Rules = Rules {
    line_comments: &["#"],
    strings: &[THREE_DOUBLE, THREE_SINGLE, DOUBLE, SINGLE],
    words: &["False", "None", "True", "and", "as", "assert", "async", "await", "break", "case", "class", "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "match", "nonlocal", "not", "or", "pass", "raise", "return", "self", "try", "while", "with", "yield"],
    ..NONE
};

#[rustfmt::skip]
pub(crate) const RUBY: Rules = Rules {
    line_comments: &["#"],
    block_comments: &[("=begin", "=end")],
    words: &["alias", "and", "begin", "break", "case", "class", "def", "defined", "do", "else", "elsif", "end", "ensure", "false", "for", "if", "in", "module", "next", "nil", "not", "or", "raise", "redo", "require", "rescue", "retry", "return", "self", "super", "then", "true", "undef", "unless", "until", "when", "while", "yield"],
    ..NONE
};

#[rustfmt::skip]
pub(crate) const LUA: Rules = Rules {
    line_comments: &["--"],
    block_comments: &[("--[[", "]]")],
    strings: &[DOUBLE, SINGLE, quoted("[[", "]]", None, Reach::Text)],
    words: &["and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if", "in", "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while"],
    ..NONE
};

#[rustfmt::skip]
pub(crate) const SQL: Rules = Rules {
    line_comments: &["--"],
    block_comments: SLASHES,
    strings: &[quoted("'", "'", None, Reach::Text), quoted("\"", "\"", None, Reach::Line)],
    words: &["add", "all", "alter", "and", "as", "asc", "begin", "between", "by", "cascade", "case", "check", "commit", "constraint", "create", "cross", "default", "delete", "desc", "distinct", "drop", "else", "end", "exists", "foreign", "from", "full", "function", "grant", "group", "having", "if", "in", "index", "inner", "insert", "integer", "into", "is", "join", "key", "left", "like", "limit", "not", "null", "offset", "on", "or", "order", "outer", "primary", "references", "returning", "right", "rollback", "select", "set", "table", "text", "then", "transaction", "trigger", "union", "unique", "update", "using", "values", "view", "when", "where", "with"],
    any_case: true,
    ..NONE
};

#[rustfmt::skip]
pub(crate) const SHELL: Rules = Rules {
    line_comments: &["#"],
    strings: &[quoted("\"", "\"", ESCAPE, Reach::Text), quoted("'", "'", None, Reach::Text)],
    words: &["break", "case", "continue", "do", "done", "elif", "else", "esac", "eval", "exec", "exit", "export", "fi", "for", "function", "if", "in", "local", "readonly", "return", "set", "shift", "source", "then", "trap", "unset", "until", "while"],
    loose: true,
    ..NONE
};

#[rustfmt::skip]
pub(crate) const POWERSHELL: Rules = Rules {
    line_comments: &["#"],
    block_comments: &[("<#", "#>")],
    strings: &[quoted("\"", "\"", Some('`'), Reach::Text), quoted("'", "'", None, Reach::Text)],
    words: &["begin", "break", "catch", "class", "continue", "do", "else", "elseif", "end", "enum", "exit", "filter", "finally", "for", "foreach", "function", "if", "in", "param", "process", "return", "switch", "throw", "trap", "try", "until", "using", "while"],
    any_case: true,
    loose: true,
    ..NONE
};

#[rustfmt::skip]
pub(crate) const DOCKERFILE: Rules = Rules {
    line_comments: &["#"],
    words: &["add", "arg", "as", "cmd", "copy", "entrypoint", "env", "expose", "from", "healthcheck", "label", "onbuild", "run", "shell", "stopsignal", "user", "volume", "workdir"],
    any_case: true,
    loose: true,
    ..NONE
};

pub(crate) const MAKEFILE: Rules = Rules {
    line_comments: &["#"],
    words: &[
        "define", "else", "endef", "endif", "export", "ifdef", "ifeq", "ifndef", "ifneq", "include",
    ],
    loose: true,
    keys: true,
    ..NONE
};

pub(crate) const YAML: Rules = Rules {
    line_comments: &["#"],
    words: &["false", "null", "true"],
    loose: true,
    keys: true,
    ..NONE
};

pub(crate) const TOML: Rules = Rules {
    line_comments: &["#"],
    strings: &[
        THREE_DOUBLE,
        THREE_SINGLE,
        DOUBLE,
        quoted("'", "'", None, Reach::Line),
    ],
    words: &["false", "true"],
    loose: true,
    keys: true,
    ..NONE
};

pub(crate) const INI: Rules = Rules {
    line_comments: &["#", ";"],
    strings: &[DOUBLE],
    loose: true,
    keys: true,
    ..NONE
};
