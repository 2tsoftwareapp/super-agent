//! A small, language-server-free view of source files: declarations, the line
//! range of each, and comment text.
//!
//! Drift is detected by hashing a declaration's lines, and CI must compute the
//! same hash as the desktop app, so this cannot depend on which language
//! servers happen to be installed.

use regex::Regex;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq)]
pub struct Symbol {
    pub name: String,
    /// 0-based, inclusive.
    pub start: usize,
    pub end: usize,
    pub is_test: bool,
}

#[derive(Debug)]
pub struct SourceFile {
    pub path: String,
    pub lines: Vec<String>,
    /// Comment text of each line, empty when the line has none.
    pub comments: Vec<String>,
    pub symbols: Vec<Symbol>,
}

#[derive(Clone, Copy, PartialEq)]
enum Lang {
    Rust,
    Script,
    Python,
    Curly,
}

fn lang_of(path: &str) -> Option<Lang> {
    Some(match path.rsplit_once('.')?.1 {
        "rs" => Lang::Rust,
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" => Lang::Script,
        "py" => Lang::Python,
        "go" | "java" | "kt" | "kts" | "swift" | "cs" | "c" | "cc" | "cpp" | "h" | "hpp" => {
            Lang::Curly
        }
        _ => return None,
    })
}

pub fn is_source(path: &str) -> bool {
    lang_of(path).is_some()
}

fn is_test_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let file = lower.rsplit('/').next().unwrap_or(&lower);
    lower
        .split('/')
        .any(|p| matches!(p, "tests" | "test" | "__tests__" | "e2e"))
        || file.starts_with("test_")
        || ["_test.", ".test.", ".spec.", "_spec."]
            .iter()
            .any(|m| file.contains(m))
        || path.ends_with("Test.java")
        || path.ends_with("Tests.swift")
        || path.ends_with("Test.kt")
}

/// Splits each line into code (string and comment contents blanked, so braces
/// can be counted) and comment text.
fn lex(lang: Lang, lines: &[String]) -> (Vec<String>, Vec<String>) {
    let mut code = Vec::with_capacity(lines.len());
    let mut comments = Vec::with_capacity(lines.len());
    let mut block_comment = false;
    // The text that closes the string literal we are inside, if it spans lines.
    let mut string_end: Option<String> = None;
    for line in lines {
        let chars: Vec<char> = line.chars().collect();
        let starts = |i: usize, pat: &str| {
            pat.chars()
                .enumerate()
                .all(|(k, c)| chars.get(i + k) == Some(&c))
        };
        let (mut c_out, mut m_out) = (String::new(), String::new());
        let mut i = 0;
        while i < chars.len() {
            if block_comment {
                if starts(i, "*/") {
                    block_comment = false;
                    i += 2;
                } else {
                    m_out.push(chars[i]);
                    i += 1;
                }
            } else if let Some(end) = &string_end {
                if chars[i] == '\\' && !end.ends_with('#') {
                    i += 2;
                } else if starts(i, end) {
                    i += end.chars().count();
                    string_end = None;
                } else {
                    i += 1;
                }
            } else if (lang == Lang::Python && chars[i] == '#')
                || (lang != Lang::Python && starts(i, "//"))
            {
                m_out.extend(&chars[i..]);
                break;
            } else if lang != Lang::Python && starts(i, "/*") {
                block_comment = true;
                i += 2;
            } else if lang == Lang::Python && (starts(i, "\"\"\"") || starts(i, "'''")) {
                string_end = Some(chars[i..i + 3].iter().collect());
                i += 3;
            } else if lang == Lang::Rust && chars[i] == 'r' && {
                let hashes = chars[i + 1..].iter().take_while(|&&c| c == '#').count();
                chars.get(i + 1 + hashes) == Some(&'"')
            } {
                let hashes = chars[i + 1..].iter().take_while(|&&c| c == '#').count();
                string_end = Some(format!("\"{}", "#".repeat(hashes)));
                i += hashes + 2;
            } else if lang == Lang::Rust && chars[i] == '\'' {
                // A char literal; anything else is a lifetime.
                if chars.get(i + 1) == Some(&'\\') {
                    let close = chars.iter().skip(i + 3).position(|&c| c == '\'');
                    i = close.map_or(chars.len(), |p| i + p + 4);
                } else if chars.get(i + 2) == Some(&'\'') {
                    i += 3;
                } else {
                    i += 1;
                }
            } else if matches!(chars[i], '"' | '\'' | '`') {
                string_end = Some(chars[i].to_string());
                i += 1;
            } else {
                c_out.push(chars[i]);
                i += 1;
            }
        }
        // Only some literals may continue on the next line.
        if string_end
            .as_deref()
            .is_some_and(|end| (end == "\"" || end == "'") && lang != Lang::Rust)
        {
            string_end = None;
        }
        code.push(c_out);
        comments.push(m_out);
    }
    (code, comments)
}

fn declaration(lang: Lang, line: &str) -> Option<String> {
    static CELLS: [OnceLock<Vec<Regex>>; 4] = [
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
    ];
    let patterns: &[&str] = match lang {
        Lang::Rust => &[
            r#"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:(?:default|const|async|unsafe|extern(?:\s+"[^"]*")?)\s+)*(?:fn|struct|enum|trait)\s+(\w+)"#,
        ],
        Lang::Script => &[
            r#"^\s*(?:it|test)(?:\.\w+)?\(\s*["'`](.+?)["'`]"#,
            r"^\s*(?:export\s+)?(?:default\s+)?(?:async\s+)?(?:function\*?|class)\s+(\w+)",
            r"^\s*(?:export\s+)?(?:const|let)\s+(\w+)\s*(?::[^=]+)?=\s*(?:async\s+)?(?:function\b|\([^)]*\)\s*(?::\s*[^=]+)?=>|\($|\w+\s*=>|use(?:Callback|Memo)\()",
            r"^\s+(?:(?:public|private|protected|static|readonly|override|async|get|set)\s+)*(\w+)\s*(?:<[^>]*>)?\([^;]*\)\s*(?::\s*[^;{]+)?\{\s*$",
        ],
        Lang::Python => &[r"^\s*(?:async\s+)?(?:def|class)\s+(\w+)"],
        Lang::Curly => &[
            r"^\s*func\s+(?:\([^)]*\)\s*)?(\w+)",
            r"^\s*(?:[\w@]+\s+)*?(?:fun|func|class|struct|interface)\s+(\w+)",
            r"^\s*(?:[\w<>\[\]:*&]+\s+)+[*&]?(\w+)\s*\([^;]*\)\s*(?:const\s*)?(?:throws\s+[\w., ]+)?\{?\s*$",
        ],
    };
    let regexes = CELLS[lang as usize].get_or_init(|| {
        patterns
            .iter()
            .map(|p| Regex::new(p).expect("static pattern"))
            .collect()
    });
    let name = regexes
        .iter()
        .find_map(|r| Some(r.captures(line)?[1].to_string()))?;
    let keyword = matches!(
        name.as_str(),
        "if" | "for" | "while" | "switch" | "catch" | "return" | "else" | "new"
    );
    // `new` is an ordinary method name in Rust.
    (!keyword || (lang == Lang::Rust && name == "new")).then_some(name)
}

/// Last line of the declaration starting at `start`.
fn block_end(lang: Lang, code: &[String], start: usize) -> usize {
    if lang == Lang::Python {
        let indent = |l: &str| l.len() - l.trim_start().len();
        let base = indent(&code[start]);
        // The signature may span lines; the body starts after its `:`.
        let body = (start..code.len())
            .find(|&i| code[i].trim_end().ends_with(':'))
            .unwrap_or(start);
        let mut end = body;
        for (i, line) in code.iter().enumerate().skip(body + 1) {
            if line.trim().is_empty() {
                continue;
            }
            if indent(line) <= base {
                break;
            }
            end = i;
        }
        return end;
    }
    let (mut braces, mut parens, mut opened) = (0i32, 0i32, false);
    for (i, line) in code.iter().enumerate().skip(start) {
        for c in line.chars() {
            match c {
                '{' => {
                    braces += 1;
                    opened |= parens == 0;
                }
                '}' => braces -= 1,
                '(' | '[' => parens += 1,
                ')' | ']' => parens -= 1,
                ';' if braces == 0 && parens == 0 => return i,
                _ => {}
            }
        }
        if opened && braces <= 0 {
            return i;
        }
        // An expression body without braces or semicolon ends at a blank line.
        if !opened && braces == 0 && parens <= 0 && line.trim().is_empty() && i > start {
            return i - 1;
        }
    }
    code.len() - 1
}

pub fn parse(path: &str, content: &str) -> Option<SourceFile> {
    let lang = lang_of(path)?;
    let lines: Vec<String> = content.lines().map(str::to_string).collect();
    let (code, comments) = lex(lang, &lines);
    let test_file = is_test_path(path);
    let cfg_test = (lang == Lang::Rust)
        .then(|| code.iter().position(|l| l.contains("#[cfg(test)]")))
        .flatten()
        .map(|i| (i, block_end(lang, &code, i)));

    let mut symbols = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        // A test title sits inside a string, so match the raw line, but only
        // where the line is not part of a comment or a multi-line string.
        if code[i].trim().is_empty() {
            continue;
        }
        let Some(name) = declaration(lang, line) else {
            continue;
        };
        let end = block_end(lang, &code, i);
        let attributed_test = lang == Lang::Rust
            && lines[..i]
                .iter()
                .rev()
                .take_while(|l| {
                    let t = l.trim();
                    t.starts_with("#[") || t.starts_with("//")
                })
                .any(|l| l.contains("test]") || l.contains("test("));
        let is_test = test_file
            || attributed_test
            || cfg_test.is_some_and(|(a, b)| i >= a && i <= b)
            || name.starts_with("test_")
            || (lang == Lang::Script
                && (line.trim_start().starts_with("it") || line.trim_start().starts_with("test"))
                && line.contains('('));
        symbols.push(Symbol {
            name,
            start: i,
            end,
            is_test,
        });
    }
    Some(SourceFile {
        path: path.to_string(),
        lines,
        comments,
        symbols,
    })
}

impl SourceFile {
    pub fn is_test_file(&self) -> bool {
        is_test_path(&self.path)
    }

    /// The declaration a comment on line `index` talks about: the one it sits
    /// directly above, else the innermost one around it.
    pub fn symbol_for_line(&self, index: usize) -> Option<&Symbol> {
        if let Some(on_line) = self.symbols.iter().find(|s| s.start == index) {
            return Some(on_line);
        }
        let below = self
            .lines
            .iter()
            .enumerate()
            .skip(index + 1)
            .find(|(i, l)| {
                let t = l.trim();
                let annotation = t.starts_with("#[") || t.starts_with('@');
                let comment_only = !self.comments[*i].is_empty()
                    && (t.starts_with("//")
                        || t.starts_with('*')
                        || t.starts_with("/*")
                        || t.starts_with('#'));
                !(t.is_empty() || annotation || comment_only)
            });
        if let Some((i, _)) = below {
            if let Some(symbol) = self.symbols.iter().find(|s| s.start == i) {
                return Some(symbol);
            }
        }
        self.symbols
            .iter()
            .filter(|s| s.start <= index && index <= s.end)
            .max_by_key(|s| s.start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(path: &str, src: &str) -> Vec<(String, usize, usize, bool)> {
        parse(path, src)
            .unwrap()
            .symbols
            .into_iter()
            .map(|s| (s.name, s.start, s.end, s.is_test))
            .collect()
    }

    #[test]
    fn rust_blocks_ignore_braces_in_strings_and_lifetimes() {
        let src = "fn a<'x>(s: &'x str) {\n    let _ = (\"}\", '}', r#\"}\"#);\n}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n";
        assert_eq!(
            names("src/a.rs", src),
            [("a".into(), 0, 2, false), ("t".into(), 6, 6, true)]
        );
    }

    #[test]
    fn script_python_and_go_declarations() {
        let ts = "export const save = async (a: string) => {\n  if (a) {\n  }\n};\nit('rejects empty names', () => {\n});\n";
        assert_eq!(
            names("src/a.ts", ts),
            [
                ("save".into(), 0, 3, false),
                ("rejects empty names".into(), 4, 5, true)
            ]
        );
        let py = "def send(\n    a,\n):\n    return a\n\nx = 1\n";
        assert_eq!(names("app/a.py", py), [("send".into(), 0, 3, false)]);
        let go = "func (s *S) Run() error {\n\treturn nil\n}\n";
        assert_eq!(names("a_test.go", go), [("Run".into(), 0, 2, true)]);
    }
}
