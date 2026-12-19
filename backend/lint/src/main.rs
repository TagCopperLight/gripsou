use ra_ap_rustc_lexer::{FrontmatterAllowed, Token, TokenKind, tokenize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    collect(root, &mut files);
    files.sort();
    let mut problems = 0;
    for path in &files {
        let source = fs::read_to_string(path).unwrap();
        let in_src = path
            .strip_prefix(root)
            .unwrap()
            .components()
            .nth(1)
            .is_some_and(|c| c.as_os_str() == "src");
        for (offset, message) in check(&source, in_src) {
            let line = source[..offset].matches('\n').count() + 1;
            println!(
                "{}:{line}: {message}",
                path.strip_prefix(root).unwrap().display()
            );
            problems += 1;
        }
    }
    if problems == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn collect(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if path.file_name().unwrap() != "target" {
                collect(&path, files);
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            files.push(path);
        }
    }
}

struct Lexed<'a> {
    kind: TokenKind,
    text: &'a str,
    offset: usize,
}

fn lex(source: &str) -> Vec<Lexed<'_>> {
    let mut offset = 0;
    tokenize(source, FrontmatterAllowed::No)
        .map(|Token { kind, len }| {
            let start = offset;
            offset += len as usize;
            Lexed {
                kind,
                text: &source[start..offset],
                offset: start,
            }
        })
        .collect()
}

fn check(source: &str, in_src: bool) -> Vec<(usize, &'static str)> {
    let all = lex(source);
    let mut problems: Vec<_> = all
        .iter()
        .filter(|t| {
            matches!(
                t.kind,
                TokenKind::LineComment { .. } | TokenKind::BlockComment { .. }
            )
        })
        .map(|t| (t.offset, "comments are not allowed"))
        .collect();
    if in_src {
        let code: Vec<_> = all
            .into_iter()
            .filter(|t| {
                !matches!(
                    t.kind,
                    TokenKind::Whitespace
                        | TokenKind::LineComment { .. }
                        | TokenKind::BlockComment { .. }
                )
            })
            .collect();
        problems.extend(test_attributes(&code).map(|o| (o, "tests live in tests/, not src/")));
    }
    problems.sort();
    problems
}

fn test_attributes<'a>(code: &'a [Lexed<'a>]) -> impl Iterator<Item = usize> + 'a {
    let mut i = 0;
    std::iter::from_fn(move || {
        while i < code.len() {
            if is_macro_call(&code[i..]) {
                i = closing(code, i + 2) + 1;
                continue;
            }
            if code[i].kind == TokenKind::Pound {
                let open = i + 1 + usize::from(code.get(i + 1)?.kind == TokenKind::Bang);
                if code.get(open)?.kind == TokenKind::OpenBracket {
                    let close = closing(code, open);
                    let start = code[i].offset;
                    let attribute = &code[open + 1..close];
                    i = close + 1;
                    if is_test_attribute(attribute) {
                        return Some(start);
                    }
                    continue;
                }
            }
            i += 1;
        }
        None
    })
}

fn is_macro_call(code: &[Lexed]) -> bool {
    matches!(
        code,
        [first, bang, open, ..]
            if first.kind == TokenKind::Ident
                && bang.kind == TokenKind::Bang
                && matches!(open.kind, TokenKind::OpenParen | TokenKind::OpenBracket | TokenKind::OpenBrace)
    )
}

fn closing(code: &[Lexed], open: usize) -> usize {
    let mut depth = 0usize;
    for (j, t) in code.iter().enumerate().skip(open) {
        match t.kind {
            TokenKind::OpenParen | TokenKind::OpenBracket | TokenKind::OpenBrace => depth += 1,
            TokenKind::CloseParen | TokenKind::CloseBracket | TokenKind::CloseBrace => {
                depth -= 1;
                if depth == 0 {
                    return j;
                }
            }
            _ => {}
        }
    }
    code.len() - 1
}

fn is_test_attribute(attribute: &[Lexed]) -> bool {
    let path: Vec<_> = attribute
        .iter()
        .take_while(|t| matches!(t.kind, TokenKind::Ident | TokenKind::Colon))
        .filter(|t| t.kind == TokenKind::Ident)
        .map(|t| t.text)
        .collect();
    match path.as_slice() {
        ["cfg" | "cfg_attr"] => attribute
            .iter()
            .any(|t| t.kind == TokenKind::Ident && t.text == "test"),
        [.., last] => matches!(*last, "test" | "db_test"),
        [] => false,
    }
}
