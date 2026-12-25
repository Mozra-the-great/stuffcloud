//! The languages a text can have.

use crate::rules::{
    C, CPP, CSHARP, CSS, DOCKERFILE, Form, GO, INI, JAVA, JAVASCRIPT, JSON, KOTLIN, LUA, MAKEFILE,
    PHP, POWERSHELL, PYTHON, RUBY, RUST, SHELL, SQL, SWIFT, TOML, YAML,
};

/// A language: what the sender chooses, and what the page says.
#[derive(Debug, PartialEq, Eq)]
pub struct Language {
    /// Its name in the API.
    pub id: &'static str,
    /// Its name for people.
    pub name: &'static str,
    /// What files in it end with, in lower case.
    endings: &'static [&'static str],
    /// What files in it are called, in lower case.
    names: &'static [&'static str],
    /// The programs that run it, for a first line with `#!`.
    programs: &'static [&'static str],
    pub(crate) form: Form,
}

const fn language(
    id: &'static str,
    name: &'static str,
    endings: &'static [&'static str],
    form: Form,
) -> Language {
    Language {
        id,
        name,
        endings,
        names: &[],
        programs: &[],
        form,
    }
}

/// Text without colours, for everything that is not known.
pub const PLAIN: Language = language("text", "Text", &["txt", "log"], Form::Plain);

/// Every language, by id.
#[rustfmt::skip]
pub const LANGUAGES: &[Language] = &[
    language("c", "C", &["c", "h"], Form::Code(&C)),
    language("cpp", "C++", &["cpp", "cc", "cxx", "hpp", "hh", "hxx"], Form::Code(&CPP)),
    language("csharp", "C#", &["cs"], Form::Code(&CSHARP)),
    language("css", "CSS", &["css", "scss", "less"], Form::Code(&CSS)),
    language("diff", "Diff", &["diff", "patch"], Form::Diff),
    Language { names: &["dockerfile", "containerfile"], ..language("dockerfile", "Dockerfile", &["dockerfile"], Form::Code(&DOCKERFILE)) },
    language("go", "Go", &["go"], Form::Code(&GO)),
    language("html", "HTML", &["html", "htm", "xhtml", "vue", "svelte"], Form::Markup),
    language("ini", "INI", &["ini", "cfg", "conf", "properties"], Form::Code(&INI)),
    language("java", "Java", &["java"], Form::Code(&JAVA)),
    Language { programs: &["node", "deno", "bun"], ..language("javascript", "JavaScript", &["js", "mjs", "cjs", "jsx"], Form::Code(&JAVASCRIPT)) },
    language("json", "JSON", &["json", "jsonc", "geojson", "webmanifest"], Form::Code(&JSON)),
    language("kotlin", "Kotlin", &["kt", "kts"], Form::Code(&KOTLIN)),
    Language { programs: &["lua"], ..language("lua", "Lua", &["lua"], Form::Code(&LUA)) },
    Language { names: &["makefile", "gnumakefile"], ..language("makefile", "Makefile", &["mk"], Form::Code(&MAKEFILE)) },
    language("markdown", "Markdown", &["md", "markdown"], Form::Markdown),
    Language { programs: &["php"], ..language("php", "PHP", &["php"], Form::Code(&PHP)) },
    Language { programs: &["pwsh"], ..language("powershell", "PowerShell", &["ps1", "psm1", "psd1"], Form::Code(&POWERSHELL)) },
    Language { programs: &["python"], ..language("python", "Python", &["py", "pyi"], Form::Code(&PYTHON)) },
    Language { names: &["gemfile", "rakefile"], programs: &["ruby"], ..language("ruby", "Ruby", &["rb"], Form::Code(&RUBY)) },
    language("rust", "Rust", &["rs"], Form::Code(&RUST)),
    Language { programs: &["sh", "bash", "dash", "zsh", "ksh"], ..language("shell", "Shell", &["sh", "bash", "zsh"], Form::Code(&SHELL)) },
    language("sql", "SQL", &["sql"], Form::Code(&SQL)),
    language("swift", "Swift", &["swift"], Form::Code(&SWIFT)),
    PLAIN,
    language("toml", "TOML", &["toml"], Form::Code(&TOML)),
    language("typescript", "TypeScript", &["ts", "mts", "cts", "tsx"], Form::Code(&JAVASCRIPT)),
    language("xml", "XML", &["xml", "svg", "xsl", "rss", "atom"], Form::Markup),
    language("yaml", "YAML", &["yaml", "yml"], Form::Code(&YAML)),
];

impl Language {
    /// The language with this id.
    #[must_use]
    pub fn of_id(id: &str) -> Option<&'static Self> {
        LANGUAGES.iter().find(|language| language.id == id)
    }

    /// The language of a file that nobody has chosen one for: by its name, or by a first line with `#!`. It never guesses
    /// from the content.
    #[must_use]
    pub fn of_file(name: &str, content: &str) -> &'static Self {
        let name = name.to_ascii_lowercase();
        let ending = name.rsplit_once('.').map(|(_, ending)| ending);
        LANGUAGES
            .iter()
            .find(|language| language.names.contains(&name.as_str()))
            .or_else(|| Self::with_ending(ending?))
            .or_else(|| {
                let program = program(content)?;
                LANGUAGES
                    .iter()
                    .find(|language| language.programs.contains(&program))
            })
            .unwrap_or(&PLAIN)
    }

    /// The language that a block of code in Markdown names: an id, or what its files end with.
    pub(crate) fn of_label(label: &str) -> &'static Self {
        let label = label.to_ascii_lowercase();
        Self::of_id(&label)
            .or_else(|| Self::with_ending(&label))
            .unwrap_or(&PLAIN)
    }

    fn with_ending(ending: &str) -> Option<&'static Self> {
        LANGUAGES
            .iter()
            .find(|language| language.endings.contains(&ending))
    }

    /// Whether files in it are rendered as Markdown.
    #[must_use]
    pub fn is_markdown(&self) -> bool {
        self.form == Form::Markdown
    }

    /// Whether it is written by and for programs, and not in sentences.
    pub(crate) const fn is_code(&self) -> bool {
        !matches!(self.form, Form::Plain | Form::Markdown)
    }
}

/// The program that a first line with `#!` names, without its version.
fn program(content: &str) -> Option<&str> {
    let line = content.lines().next()?.strip_prefix("#!")?;
    let mut words = line
        .split_whitespace()
        .map(|word| word.rsplit('/').next().unwrap_or(word));
    let first = words.next()?;
    let program = if first == "env" {
        words.find(|word| !word.starts_with('-'))?
    } else {
        first
    };
    Some(program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.'))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn ids_are_in_order_and_nothing_leads_to_two_languages() {
        assert!(LANGUAGES.is_sorted_by(|a, b| a.id < b.id));
        let mut seen = BTreeSet::new();
        for language in LANGUAGES {
            assert!(!language.name.is_empty());
            assert!(language.id.bytes().all(|byte| byte.is_ascii_lowercase()));
            for ending in language.endings {
                assert!(seen.insert(ending), "{ending}");
                assert_eq!(*ending, ending.to_ascii_lowercase());
            }
        }
        for lists in [
            |language: &Language| language.names,
            |language: &Language| language.programs,
        ] {
            let mut seen = BTreeSet::new();
            for name in LANGUAGES.iter().flat_map(lists) {
                assert!(seen.insert(name), "{name}");
                assert_eq!(*name, name.to_ascii_lowercase());
            }
        }
    }

    #[test]
    fn an_id_is_exact() {
        for language in LANGUAGES {
            assert_eq!(Language::of_id(language.id), Some(language));
        }
        for id in ["", "Rust", "rs", "rust ", "brainfuck"] {
            assert_eq!(Language::of_id(id), None, "{id}");
        }
    }

    #[test]
    fn the_name_of_a_file_says_what_it_is() {
        for (name, id) in [
            ("main.rs", "rust"),
            ("MAIN.RS", "rust"),
            ("a.b.py", "python"),
            ("Dockerfile", "dockerfile"),
            ("web.dockerfile", "dockerfile"),
            ("Containerfile", "dockerfile"),
            ("Makefile", "makefile"),
            ("GNUmakefile", "makefile"),
            ("Gemfile", "ruby"),
            ("Rakefile", "ruby"),
            ("README.md", "markdown"),
            ("notes.txt", "text"),
            ("rs", "text"),
            ("LICENSE", "text"),
            ("x.unknown", "text"),
            ("", "text"),
        ] {
            assert_eq!(Language::of_file(name, "").id, id, "{name}");
        }
    }

    #[test]
    fn a_first_line_names_a_program() {
        for (content, id) in [
            ("#!/bin/sh\n", "shell"),
            ("#!/usr/bin/env python3.12", "python"),
            ("#!/usr/bin/env -S node --test\nx", "javascript"),
            ("#! /usr/local/bin/ruby -w", "ruby"),
            ("#!/bin/bash", "shell"),
            ("#!/usr/bin/lua5.4", "lua"),
            ("#!/usr/bin/php", "php"),
            ("#!/usr/bin/pwsh", "powershell"),
            ("#!/bin/cat", "text"),
            ("#!/usr/bin/env", "text"),
            ("#!", "text"),
            (" #!/bin/sh", "text"),
            ("\n#!/bin/sh", "text"),
            ("/bin/sh", "text"),
            ("", "text"),
        ] {
            assert_eq!(Language::of_file("run", content).id, id, "{content}");
        }
        assert_eq!(Language::of_file("run.py", "#!/bin/sh").id, "python");
        assert_eq!(Language::of_file("run.odd", "#!/bin/sh").id, "shell");
    }

    #[test]
    fn a_block_in_markdown_has_an_id_or_an_ending() {
        for (label, id) in [
            ("rust", "rust"),
            ("RS", "rust"),
            ("js", "javascript"),
            ("yml", "yaml"),
            ("", "text"),
            ("nothing", "text"),
        ] {
            assert_eq!(Language::of_label(label).id, id, "{label}");
        }
    }

    #[test]
    fn only_markdown_is_rendered() {
        let rendered: Vec<_> = LANGUAGES
            .iter()
            .filter(|language| language.is_markdown())
            .map(|language| language.id)
            .collect();
        assert_eq!(rendered, ["markdown"]);
    }
}
