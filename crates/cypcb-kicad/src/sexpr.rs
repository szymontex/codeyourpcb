//! KiCad's S-expressions: read from text, and a string written back as one.
//!
//! The tree is [`Sexp`], from the `symbolic_expressions` crate. Its own parser
//! is not used: it has no escapes. A KiCad string holds a quote as `\"`, and
//! that parser took it for the end of the string, so the rest of the text was
//! read as the file. A part described as `2.00mm (.079") Pitch` closed the list
//! it was in and every one around it, and the board ended there without a word:
//! `vme-wren`, the demo board KiCad ships, came in with 1034 of its 1508 parts,
//! no track and no outline (found 2026-12-19).

use std::borrow::Cow;

use symbolic_expressions::Sexp;

/// Why a text is not an S-expression, and where: both counted from 1.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("parse error at line {line}, column {column}: {what}")]
pub(crate) struct Unreadable {
    line: usize,
    column: usize,
    what: &'static str,
}

/// The line and column of a byte of the text, both from 1.
pub(crate) fn place(text: &str, at: usize) -> (usize, usize) {
    let before = &text[..at];
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    (line, column)
}

/// The first expression of the text, and where it ends. An empty text is the
/// empty expression.
pub(crate) fn read(text: &str) -> Result<(Sexp, usize), Unreadable> {
    let unreadable = |at: usize, what: &'static str| {
        let (line, column) = place(text, at);
        Unreadable { line, column, what }
    };
    let bytes = text.as_bytes();
    // The lists open at this point, the outermost first.
    let mut open: Vec<Vec<Sexp>> = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let done = match bytes[at] {
            b' ' | b'\t' | b'\r' | b'\n' => {
                at += 1;
                continue;
            }
            b'(' => {
                at += 1;
                open.push(Vec::new());
                continue;
            }
            b')' => {
                let list = open.pop().ok_or_else(|| unreadable(at, "unexpected )"))?;
                at += 1;
                Sexp::List(list)
            }
            b'"' => {
                let start = at + 1;
                let length = closing_quote(&bytes[start..])
                    .ok_or_else(|| unreadable(at, "a string that does not end"))?;
                at = start + length + 1;
                Sexp::String(unescaped(&text[start..start + length]).into_owned())
            }
            _ => {
                let start = at;
                while at < bytes.len()
                    && !matches!(bytes[at], b' ' | b'\t' | b'\r' | b'\n' | b'(' | b')')
                {
                    at += 1;
                }
                Sexp::String(text[start..at].to_string())
            }
        };
        match open.last_mut() {
            Some(list) => list.push(done),
            None => return Ok((done, at)),
        }
    }
    if open.is_empty() {
        Ok((Sexp::new_empty(), at))
    } else {
        Err(unreadable(at, "the file ends inside a list"))
    }
}

/// How far the quote that ends a string is from its first byte.
fn closing_quote(string: &[u8]) -> Option<usize> {
    let mut at = 0;
    loop {
        match string.get(at)? {
            b'"' => return Some(at),
            b'\\' => at += 2,
            _ => at += 1,
        }
    }
}

/// What a string says, by the escapes KiCad's own reader knows
/// (`DSNLEXER::NextTok`, `dsnlexer.cpp`). Bytes given as numbers are put
/// together before they are read as UTF-8, which is how one letter comes in two.
fn unescaped(string: &str) -> Cow<'_, str> {
    if !string.contains('\\') {
        return Cow::Borrowed(string);
    }
    let bytes = string.as_bytes();
    let mut said = Vec::with_capacity(bytes.len());
    let mut at = 0;
    // As many digits of the base as follow, up to `most`.
    let digits = |from: usize, base: u32, most: usize| {
        bytes[from..]
            .iter()
            .take(most)
            .take_while(|b| char::from(**b).is_digit(base))
            .count()
    };
    let number = |from: usize, length: usize, base: u32| {
        // Three octal digits can say more than a byte holds; KiCad keeps the
        // low eight bits.
        u32::from_str_radix(&string[from..from + length], base).unwrap_or(0) as u8
    };
    while at < bytes.len() {
        if bytes[at] != b'\\' {
            said.push(bytes[at]);
            at += 1;
            continue;
        }
        at += 1;
        let Some(&escape) = bytes.get(at) else { break };
        at += 1;
        said.push(match escape {
            b'"' | b'\\' => escape,
            b'a' => 0x07,
            b'b' => 0x08,
            b'f' => 0x0c,
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'v' => 0x0b,
            b'x' => {
                let length = digits(at, 16, 2);
                at += length;
                if length > 0 {
                    number(at - length, length, 16)
                } else {
                    b'x'
                }
            }
            _ => {
                // Not an escape at all: the backslash was one, and what
                // follows is read again.
                at -= 1;
                let length = digits(at, 8, 3);
                at += length;
                if length > 0 {
                    number(at - length, length, 8)
                } else {
                    b'\\'
                }
            }
        });
    }
    Cow::Owned(String::from_utf8_lossy(&said).into_owned())
}

/// A string as it stands between its quotes in a KiCad file, by the rule its
/// own writer has (`OUTPUTFORMATTER::Quotes`, `richio.cpp`).
pub(crate) fn escaped(said: &str) -> Cow<'_, str> {
    if !said.contains(['\\', '"', '\n', '\r']) {
        return Cow::Borrowed(said);
    }
    let mut out = String::with_capacity(said.len() + 8);
    for c in said.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The expression as text, every string in quotes.
    fn shown(sexp: &Sexp) -> String {
        match sexp {
            Sexp::String(s) => format!("<{s}>"),
            Sexp::List(list) => {
                format!("({})", list.iter().map(shown).collect::<Vec<_>>().join(" "))
            }
            Sexp::Empty => "empty".into(),
        }
    }

    fn reads(text: &str) -> String {
        shown(&read(text).expect("it reads").0)
    }

    #[test]
    fn lists_strings_and_words() {
        assert_eq!(
            reads("(a \"b c\" (d\te)\r\n  f)"),
            "(<a> <b c> (<d> <e>) <f>)"
        );
        assert_eq!(reads("(a\"b\" \"\" () \"(\")"), "(<a\"b\"> <> () <(>)");
        assert_eq!(reads("word"), "<word>");
        assert_eq!(reads(" \n"), "empty");
        assert_eq!(read(" (a) (b)").expect("the first").1, 4, "where it ends");
    }

    #[test]
    fn a_quote_in_a_string_does_not_end_it() {
        assert_eq!(
            reads(r#"(descr "2.00mm (.079\") Pitch" (at 1 2))"#),
            "(<descr> <2.00mm (.079\") Pitch> (<at> <1> <2>))"
        );
        // A backslash before the last quote, and an escaped one.
        assert_eq!(reads(r#"("C:\\" b)"#), r"(<C:\> <b>)");
        assert_eq!(reads(r#"("a\\\"b")"#), r#"(<a\"b>)"#);
    }

    #[test]
    fn escapes_are_the_ones_kicad_reads() {
        assert_eq!(
            reads(r#"("\a\b\f\n\r\t\v")"#),
            "(<\u{7}\u{8}\u{c}\n\r\t\u{b}>)"
        );
        assert_eq!(reads(r#"("\x414\x4g\xg")"#), "(<A4\u{4}gxg>)");
        assert_eq!(reads(r#"("\101\60\18\q")"#), "(<A0\u{1}8\\q>)");
        assert_eq!(reads(r#"("\xc5\xbc \305\274")"#), "(<\u{17c} \u{17c}>)");
    }

    #[test]
    fn what_is_not_an_expression_says_where() {
        for (text, line, column, what) in [
            ("(a\n (b)", 2, 5, "the file ends inside a list"),
            (")", 1, 1, "unexpected )"),
            ("(a\n  \"b)", 2, 3, "a string that does not end"),
            ("(\"b\\", 1, 2, "a string that does not end"),
        ] {
            assert_eq!(
                read(text).expect_err("it does not read"),
                Unreadable { line, column, what },
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_string_written_is_the_string_read() {
        for said in [
            "plain",
            "2\" x (3)",
            "C:\\",
            "two\nlines\r",
            "\\\"",
            "",
            "\u{17c}\t",
        ] {
            let text = format!("\"{}\"", escaped(said));
            assert!(!text.contains('\n'), "{text}");
            assert_eq!(reads(&text), format!("<{said}>"));
        }
    }
}
