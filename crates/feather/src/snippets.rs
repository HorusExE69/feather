//! Snippets: type a prefix, Tab, and it unfolds into a template whose
//! fields Tab walks through (`main` → a whole main function, cursor inside).
//!
//! Built in for C, Python, shell and Makefile (42 style), plus the user's
//! own in the config folder, `snippets/<language>.toml` (a snippet of the
//! same prefix replaces the built-in one):
//!
//! ```toml
//! [main]
//! prefix = "main"
//! description = "fonction main"
//! body = """
//! int\tmain(void)
//! {
//! \t$0
//! }"""
//! ```
//!
//! The body uses the LSP / VSCode syntax: `$1`, `${1:default}`, `$0` (the
//! cursor at the end), `\$` for a dollar; `${FILE}` and `${HEADER_GUARD}`
//! (ft_strlen.h → FT_STRLEN_H) are the file's name. A tab at the start of a
//! line is one indentation step (spaces where the file indents with spaces).

use std::{ops::Range, path::Path};

use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Snippet {
    pub prefix: String,
    #[serde(default)]
    pub description: String,
    pub body: String,
}

/// A snippet unfolded: its text and its fields, in the order Tab visits
/// them (byte ranges in `text`; the last one is where the cursor ends).
#[derive(Debug, Clone, PartialEq)]
pub struct Expanded {
    pub text: String,
    pub stops: Vec<Range<usize>>,
}

/// Everything about where a snippet lands.
pub struct Context<'a> {
    /// The current line's leading blanks: every later line starts with them.
    pub indent: &'a str,
    /// One indentation step ("\t" or "    ").
    pub unit: &'a str,
    pub file: Option<&'a Path>,
}

fn built_in(language: &str) -> &'static [(&'static str, &'static str, &'static str)] {
    // (prefix, description, body)
    match language {
        "c" | "cpp" => &[
            ("main", "fonction main avec ses arguments", "int\tmain(int argc, char **argv)\n{\n\t$0\n\treturn (0);\n}"),
            ("mainv", "fonction main sans arguments", "int\tmain(void)\n{\n\t$0\n\treturn (0);\n}"),
            ("if", "if", "if (${1:condition})\n{\n\t$0\n}"),
            ("ife", "if … else", "if (${1:condition})\n{\n\t$2\n}\nelse\n{\n\t$0\n}"),
            ("while", "boucle while", "while (${1:condition})\n{\n\t$0\n}"),
            ("inc", "#include <…>", "#include <${1:unistd.h}>$0"),
            ("incl", "#include \"…\"", "#include \"${1:header.h}\"$0"),
            ("guard", "garde d'en-tête (nom du fichier)", "#ifndef ${HEADER_GUARD}\n# define ${HEADER_GUARD}\n\n$0\n\n#endif"),
            ("func", "fonction", "${1:int}\t${2:name}(${3:void})\n{\n\t$0\n}"),
            ("struct", "structure typedef", "typedef struct s_${1:name}\n{\n\t$0\n}\tt_${2:name};"),
            ("printf", "printf", "printf(\"${1:%d}\\n\", ${2:value});$0"),
        ],
        "python" => &[
            ("main", "main et if __name__", "def main():\n\t${0:pass}\n\n\nif __name__ == \"__main__\":\n\tmain()"),
            ("def", "fonction", "def ${1:name}(${2}):\n\t${0:pass}"),
            ("class", "classe", "class ${1:Name}:\n\tdef __init__(self${2}):\n\t\t${0:pass}"),
            ("for", "boucle for", "for ${1:item} in ${2:items}:\n\t${0:pass}"),
            ("try", "try … except", "try:\n\t${1:pass}\nexcept ${2:Exception} as e:\n\t${0:raise}"),
            ("ifmain", "if __name__ == \"__main__\"", "if __name__ == \"__main__\":\n\t${0:main()}"),
        ],
        "bash" => &[
            ("bash", "en-tête bash", "#!/bin/bash\n\n$0"),
            ("sh", "en-tête sh", "#!/bin/sh\n\n$0"),
            ("if", "if", "if [ ${1:condition} ]; then\n\t$0\nfi"),
            ("for", "boucle for", "for ${1:item} in ${2:list}; do\n\t$0\ndone"),
        ],
        "make" => &[(
            "make42",
            "Makefile 42 (all, clean, fclean, re)",
            "NAME\t= ${1:name}\nCC\t\t= cc\nCFLAGS\t= -Wall -Wextra -Werror\nSRCS\t= ${2:main.c}\nOBJS\t= $(SRCS:.c=.o)\n\nall: $(NAME)\n\n$(NAME): $(OBJS)\n\t$(CC) $(CFLAGS) -o $(NAME) $(OBJS)\n\nclean:\n\trm -f $(OBJS)\n\nfclean: clean\n\trm -f $(NAME)\n\nre: fclean all\n\n.PHONY: all clean fclean re\n$0",
        )],
        _ => &[],
    }
}

/// The snippets of a language: the user's (from `dir/snippets`) over the
/// built-in ones. A broken file is reported and skipped.
pub fn for_language(dir: Option<&Path>, language: &str) -> (Vec<Snippet>, Option<String>) {
    let mut snippets: Vec<Snippet> = built_in(language)
        .iter()
        .map(|(prefix, description, body)| Snippet {
            prefix: (*prefix).into(),
            description: (*description).into(),
            body: (*body).into(),
        })
        .collect();
    let mut error = None;
    if let Some(dir) = dir {
        let path = dir.join("snippets").join(format!("{language}.toml"));
        if let Ok(text) = std::fs::read_to_string(&path) {
            match toml::from_str::<std::collections::BTreeMap<String, Snippet>>(&text) {
                Ok(own) => {
                    for snippet in own.into_values() {
                        snippets.retain(|s| s.prefix != snippet.prefix);
                        snippets.push(snippet);
                    }
                }
                Err(e) => error = Some(format!("snippets/{language}.toml : {e}")),
            }
        }
    }
    (snippets, error)
}

/// Unfolds `body` where it lands.
pub fn expand(body: &str, at: &Context) -> Expanded {
    let file_base = at
        .file
        .and_then(|f| f.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "fichier".into());
    let guard: String = file_base
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' })
        .collect();

    let mut text = String::new();
    // (number, range) of each field, in the order they appear.
    let mut fields: Vec<(u32, Range<usize>)> = Vec::new();
    let mut chars = body.chars().peekable();
    let mut line_start = true;
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'$') => {
                chars.next();
                text.push('$');
                line_start = false;
            }
            '$' if chars.peek().is_some_and(|n| n.is_ascii_digit()) => {
                let mut number = String::new();
                while let Some(d) = chars.peek().filter(|d| d.is_ascii_digit()) {
                    number.push(*d);
                    chars.next();
                }
                let at = text.len();
                fields.push((number.parse().unwrap_or(0), at..at));
                line_start = false;
            }
            '$' if chars.peek() == Some(&'{') => {
                chars.next();
                let mut inside = String::new();
                for d in chars.by_ref() {
                    if d == '}' {
                        break;
                    }
                    inside.push(d);
                }
                let (name, default) = match inside.split_once(':') {
                    Some((n, d)) => (n, d),
                    None => (inside.as_str(), ""),
                };
                if let Ok(number) = name.parse::<u32>() {
                    let start = text.len();
                    text.push_str(default);
                    fields.push((number, start..text.len()));
                } else {
                    text.push_str(match name {
                        "FILE" | "TM_FILENAME" => &file_base,
                        "HEADER_GUARD" => &guard,
                        _ => default,
                    });
                }
                line_start = false;
            }
            '\n' => {
                text.push('\n');
                text.push_str(at.indent);
                line_start = true;
            }
            '\t' if line_start => text.push_str(at.unit),
            c => {
                text.push(c);
                line_start = false;
            }
        }
    }
    // Tab order: 1, 2, 3…, then 0 (or the end); a number seen twice keeps
    // its first place.
    let mut numbered: Vec<(u32, Range<usize>)> = Vec::new();
    for (number, range) in fields.iter().filter(|(n, _)| *n > 0) {
        if !numbered.iter().any(|(n, _)| n == number) {
            numbered.push((*number, range.clone()));
        }
    }
    numbered.sort_by_key(|(n, _)| *n);
    let mut stops: Vec<Range<usize>> = numbered.into_iter().map(|(_, r)| r).collect();
    let end = fields.iter().find(|(n, _)| *n == 0).map(|(_, r)| r.clone()).unwrap_or(text.len()..text.len());
    stops.push(end);
    Expanded { text, stops }
}

/// The word right before `offset` (letters, digits, `_`): where a prefix
/// would be.
pub fn word_before(text: &str, offset: usize) -> Range<usize> {
    let before = &text[..offset.min(text.len())];
    let start = before
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_alphanumeric() || *c == '_')
        .last()
        .map_or(before.len(), |(i, _)| i);
    start..before.len()
}

/// A snippet being filled: its fields (in the document) and the one
/// selected.
#[derive(Debug, Clone)]
pub struct Session {
    pub stops: Vec<Range<usize>>,
    pub current: usize,
    /// The document's length when the current field was selected: what was
    /// typed in it since shifts the later fields.
    pub length: usize,
}

impl Session {
    /// After the user typed in the current field (the document is now
    /// `length` long, the cursor at `cursor`): the next field, or None when
    /// the cursor wandered away or the last one was reached.
    pub fn next(&mut self, length: usize, cursor: usize) -> Option<Range<usize>> {
        let delta = length as isize - self.length as isize;
        let shift = |r: &Range<usize>| (r.start as isize + delta).max(0) as usize..(r.end as isize + delta).max(0) as usize;
        let current = self.stops.get(self.current)?.clone();
        let grown = current.start..(current.end as isize + delta).max(current.start as isize) as usize;
        if cursor < grown.start || cursor > grown.end {
            return None;
        }
        for stop in self.stops.iter_mut().skip(self.current + 1) {
            *stop = shift(stop);
        }
        self.stops[self.current] = grown;
        self.current += 1;
        self.length = length;
        self.stops.get(self.current).cloned()
    }

    pub fn is_last(&self) -> bool {
        self.current + 1 >= self.stops.len()
    }
}


/// The completion menu's snippets: those whose prefix starts with the name
/// being typed, beside the language server's proposals (`inner`), or alone
/// where there is no server. Taking one unfolds it (see
/// [`snippet_of_item`]), fields and all, as its prefix and Tab do.
pub struct SnippetProvider {
    pub inner: Option<std::rc::Rc<dyn gpui_kit::component::input::CompletionProvider>>,
    pub language: String,
}

/// The snippet prefix a completion item stands for, when it is one of ours.
pub fn snippet_of_item(item: &lsp_types::CompletionItem) -> Option<String> {
    item.data.as_ref()?.get("feather_snippet")?.as_str().map(String::from)
}

impl gpui_kit::component::input::CompletionProvider for SnippetProvider {
    fn completions(
        &self,
        text: &gpui_kit::component::input::Rope,
        offset: usize,
        trigger: lsp_types::CompletionContext,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::App,
    ) -> gpui_kit::Task<anyhow::Result<lsp_types::CompletionResponse>> {
        use gpui_kit::component::input::RopeExt as _;
        use lsp_types::{CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit, TextEdit};
        let word = crate::lsp::name_before(text, offset);
        let typed = {
            let line = text.slice_line(word.start.line as usize).to_string();
            line.chars().skip(word.start.character as usize).take((word.end.character - word.start.character) as usize).collect::<String>()
        };
        let ours: Vec<CompletionItem> = if typed.is_empty() {
            Vec::new()
        } else {
            for_language(crate::config::loaded_dir(cx).as_deref(), &self.language)
                .0
                .into_iter()
                .filter(|s| s.prefix.starts_with(&typed))
                .map(|s| CompletionItem {
                    label: s.prefix.clone(),
                    kind: Some(CompletionItemKind::SNIPPET),
                    detail: Some(if s.description.is_empty() { "snippet".into() } else { format!("snippet · {}", s.description) }),
                    filter_text: Some(s.prefix.clone()),
                    text_edit: Some(CompletionTextEdit::Edit(TextEdit { range: word, new_text: s.prefix.clone() })),
                    data: Some(serde_json::json!({ "feather_snippet": s.prefix })),
                    ..Default::default()
                })
                .collect()
        };
        let Some(inner) = &self.inner else {
            return gpui_kit::Task::ready(Ok(CompletionResponse::Array(ours)));
        };
        let theirs = inner.completions(text, offset, trigger, window, cx);
        cx.spawn(async move |_| {
            Ok(match theirs.await? {
                CompletionResponse::Array(mut items) => {
                    items.extend(ours);
                    CompletionResponse::Array(items)
                }
                CompletionResponse::List(mut list) => {
                    list.items.extend(ours);
                    CompletionResponse::List(list)
                }
            })
        })
    }

    fn is_completion_trigger(&self, offset: usize, new_text: &str, cx: &mut gpui_kit::App) -> bool {
        match &self.inner {
            Some(inner) => inner.is_completion_trigger(offset, new_text, cx),
            None => new_text.chars().last().is_some_and(|c| c.is_alphanumeric() || c == '_'),
        }
    }
}

/// Adds a snippet to the user's `snippets/<language>.toml` (made if needed)
/// and gives the file back, to finish it there. The body goes in a literal
/// string (three single quotes): its backslashes stay as written.
pub fn create(dir: &Path, language: &str, prefix: &str, body: &str) -> Result<std::path::PathBuf, String> {
    let folder = dir.join("snippets");
    let path = folder.join(format!("{language}.toml"));
    let mut text = std::fs::read_to_string(&path).unwrap_or_else(|_| {
        format!(
            "# Tes snippets {language} : le préfixe puis Tab les déplie (ou choisis-les dans l'autocomplétion).\n\
             # $1, ${{1:défaut}} : les champs que Tab parcourt ; $0 : le curseur à la fin ; \\$ : un dollar.\n"
        )
    });
    let key: String = prefix.chars().map(|c| if c.is_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
    let quoted = |s: &str| format!("{s:?}");
    let body = if body.contains("'''") { quoted(body) } else { format!("'''\n{body}'''") };
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!("\n[{}]\nprefix = {}\ndescription = \"\"\nbody = {body}\n", quoted(&key), quoted(prefix)));
    toml::from_str::<std::collections::BTreeMap<String, Snippet>>(&text).map_err(|e| format!("snippets/{language}.toml : {e}"))?;
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{Context, Session, expand, for_language, word_before};

    fn at<'a>(indent: &'a str, unit: &'a str) -> Context<'a> {
        Context { indent, unit, file: Some(Path::new("/x/ft_strlen.h")) }
    }

    #[test]
    fn a_created_snippet_is_found_and_keeps_its_backslashes() {
        let dir = std::env::temp_dir().join(format!("feather-test-snippet-create-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = super::create(&dir, "c", "pf", "printf(\"${1:%d}\\n\", $0);").unwrap();
        super::create(&dir, "c", "w", "write(1, \"$1\", ${2:1});").unwrap();
        assert!(path.ends_with("snippets/c.toml"));
        let (all, error) = for_language(Some(&dir), "c");
        assert_eq!(error, None);
        let pf = all.iter().find(|s| s.prefix == "pf").unwrap();
        assert_eq!(pf.body, "printf(\"${1:%d}\\n\", $0);");
        assert!(all.iter().any(|s| s.prefix == "w"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn fields_come_in_order_and_the_cursor_last() {
        let e = expand("if (${1:cond})\n{\n\t$0\n}", &at("", "\t"));
        assert_eq!(e.text, "if (cond)\n{\n\t\n}");
        assert_eq!(e.stops, [4..8, 13..13]);
        let e = expand("${2:b} ${1:a}", &at("", "\t"));
        assert_eq!(e.stops, [2..3, 0..1, 3..3], "1, then 2, then the end");
    }

    #[test]
    fn lines_keep_the_indentation_and_tabs_become_the_files_step() {
        let e = expand("while (x)\n{\n\t$0\n}", &at("    ", "    "));
        assert_eq!(e.text, "while (x)\n    {\n        \n    }");
        // Not a tab in the middle of a line (Makefile's NAME\t= …).
        assert_eq!(expand("NAME\t= x\n\trm", &at("", "  ")).text, "NAME\t= x\n  rm");
    }

    #[test]
    fn dollars_variables_and_makefile_text() {
        assert_eq!(expand("${HEADER_GUARD}", &at("", "\t")).text, "FT_STRLEN_H");
        assert_eq!(expand("$(NAME) \\$1", &at("", "\t")).text, "$(NAME) $1");
    }

    #[test]
    fn the_users_snippets_replace_built_in_ones() {
        let dir = std::env::temp_dir().join(format!("feather-test-snippets-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("snippets")).unwrap();
        std::fs::write(dir.join("snippets/c.toml"), "[mine]\nprefix = \"main\"\nbody = \"int main(){$0}\"\n").unwrap();
        let (c, error) = for_language(Some(&dir), "c");
        assert!(error.is_none());
        assert_eq!(c.iter().filter(|s| s.prefix == "main").map(|s| s.body.as_str()).collect::<Vec<_>>(), ["int main(){$0}"]);
        assert!(c.iter().any(|s| s.prefix == "while"), "the others stay");
        std::fs::write(dir.join("snippets/c.toml"), "not toml [").unwrap();
        assert!(for_language(Some(&dir), "c").1.is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_word_before_the_cursor() {
        assert_eq!(word_before("  main", 6), 2..6);
        assert_eq!(word_before("x = ", 4), 4..4);
        assert_eq!(word_before("élan", 5), 0..5);
    }

    #[test]
    fn typing_in_a_field_shifts_the_next_ones() {
        // "if (cond)\n{\n\t\n}": the condition, then inside.
        let mut s = Session { stops: vec![4..8, 12..12], current: 0, length: 15 };
        // "cond" replaced by "x > 0" (one more byte), cursor after it.
        assert_eq!(s.next(16, 9), Some(13..13));
        assert!(s.is_last());
        // The cursor elsewhere: the snippet is done.
        let mut s = Session { stops: vec![4..8, 12..12], current: 0, length: 15 };
        assert_eq!(s.next(15, 0), None);
    }
}
