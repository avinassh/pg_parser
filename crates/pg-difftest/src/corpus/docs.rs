//! The examples of PostgreSQL's documentation: the `<programlisting>`
//! blocks of `doc/src/sgml/**/*.sgml` at the pin (TODO.md item 1,
//! decision D115). The files are DocBook XML, although they end in
//! `.sgml`.
//!
//! [`examples`] reads a file's text and returns each block's text:
//!
//! * the tags inside a block are dropped, and so are comments
//!   (`<!-- ... -->`) and processing instructions (`<? ... ?>`);
//! * a CDATA section (`<![CDATA[ ... ]]>`) gives its text as it is;
//! * the entities `&lt;`, `&gt;`, `&amp;`, `&quot;` and `&apos;` and the
//!   numeric ones (`&#38;`, `&#x26;`) are decoded. An `&` that starts no
//!   entity stays as it is;
//! * a block that holds another entity, such as `&version;`, whose text
//!   the documentation's DTD gives, is left out, and so is one that holds
//!   a `<replaceable>` tag, which shows a placeholder, not SQL
//!   ([`LeftOut`]; a block with both is counted as `entity`).
//!
//! Outside the blocks, comments and CDATA sections are skipped, so that a
//! `<programlisting>` inside one is not read. No guess is made about
//! which blocks are SQL: a block of C, shell or configuration fails on
//! both sides, and the errors are compared too.

use super::Block;

/// Why a block is left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeftOut {
    /// It holds an entity other than the five of XML and the numeric ones.
    Entity,
    /// It holds a `<replaceable>` tag.
    Replaceable,
}

impl LeftOut {
    pub const ALL: [LeftOut; 2] = [LeftOut::Entity, LeftOut::Replaceable];

    /// The name that the manifest counts it under.
    pub fn name(self) -> &'static str {
        match self {
            LeftOut::Entity => "entity",
            LeftOut::Replaceable => "replaceable",
        }
    }
}

/// The blocks of one file.
#[derive(Debug, Default)]
pub struct Examples {
    /// The blocks taken, in order, each with the file's line on which each
    /// of its lines starts.
    pub blocks: Vec<Block>,
    /// The blocks left out, in order.
    pub left_out: Vec<LeftOut>,
}

/// The `<programlisting>` blocks of one file of the documentation.
pub fn examples(sgml: &[u8]) -> Examples {
    let mut out = Examples::default();
    let mut line: u32 = 1;
    let mut i = 0;
    while let Some(rest) = sgml.get(i..).filter(|rest| !rest.is_empty()) {
        if rest.starts_with(b"<!--") {
            i = past(sgml, i + 4, b"-->", &mut line);
        } else if rest.starts_with(b"<![CDATA[") {
            i = past(sgml, i + 9, b"]]>", &mut line);
        } else if starts_tag(rest, b"<programlisting") {
            let end = tag_end(sgml, i, &mut line);
            let empty = end >= 2 && sgml.get(end - 2) == Some(&b'/');
            i = end;
            if !empty {
                let (block, left_out, next) = content(sgml, i, &mut line);
                i = next;
                match left_out {
                    Some(reason) => out.left_out.push(reason),
                    None => out.blocks.push(block),
                }
            }
        } else {
            if rest.first() == Some(&b'\n') {
                line += 1;
            }
            i += 1;
        }
    }
    out
}

/// Whether `rest` starts with the tag `open` (`<name` or `</name`), the
/// whole name: a `>`, a `/` or a space follows it.
fn starts_tag(rest: &[u8], open: &[u8]) -> bool {
    rest.starts_with(open)
        && rest
            .get(open.len())
            .is_some_and(|&c| c == b'>' || c == b'/' || c.is_ascii_whitespace())
}

/// The index past the first `end` at or after `from`, or the text's end,
/// counting the newlines before it.
fn past(text: &[u8], from: usize, end: &[u8], line: &mut u32) -> usize {
    let mut i = from;
    while let Some(rest) = text.get(i..).filter(|rest| !rest.is_empty()) {
        if rest.starts_with(end) {
            return i + end.len();
        }
        if rest.first() == Some(&b'\n') {
            *line += 1;
        }
        i += 1;
    }
    text.len()
}

/// The index past the `>` of the tag that starts at `from`, outside the
/// quotes of its attributes' values, counting its newlines.
fn tag_end(text: &[u8], from: usize, line: &mut u32) -> usize {
    let mut quote = None;
    let mut i = from;
    while let Some(&c) = text.get(i) {
        i += 1;
        match (quote, c) {
            (_, b'\n') => *line += 1,
            (None, b'>') => return i,
            (None, b'"' | b'\'') => quote = Some(c),
            (Some(q), _) if c == q => quote = None,
            _ => {}
        }
    }
    i
}

/// The text of the block whose content starts at `from`, why it is left
/// out if it is, and the index past its end tag.
fn content(text: &[u8], from: usize, line: &mut u32) -> (Block, Option<LeftOut>, usize) {
    let mut block = Block {
        text: Vec::new(),
        lines: vec![*line],
    };
    let (mut entity, mut replaceable) = (false, false);
    let mut i = from;
    let push = |block: &mut Block, line: &mut u32, bytes: &[u8]| {
        for &c in bytes {
            block.text.push(c);
            if c == b'\n' {
                *line += 1;
                block.lines.push(*line);
            }
        }
    };
    while let Some(rest) = text.get(i..).filter(|rest| !rest.is_empty()) {
        if starts_tag(rest, b"</programlisting") {
            i = tag_end(text, i, line);
            break;
        } else if rest.starts_with(b"<![CDATA[") {
            let start = i + 9;
            let mut end = start;
            while text
                .get(end..)
                .is_some_and(|r| !r.is_empty() && !r.starts_with(b"]]>"))
            {
                end += 1;
            }
            push(&mut block, line, text.get(start..end).unwrap_or_default());
            i = (end + 3).min(text.len());
        } else if rest.starts_with(b"<!--") {
            i = past(text, i + 4, b"-->", line);
        } else if rest.starts_with(b"<?") {
            i = past(text, i + 2, b"?>", line);
        } else if rest.first() == Some(&b'<')
            && rest
                .get(1)
                .is_some_and(|&c| c.is_ascii_alphabetic() || c == b'/')
        {
            replaceable |= starts_tag(rest, b"<replaceable");
            i = tag_end(text, i, line);
        } else if rest.first() == Some(&b'&') {
            match entity_at(rest) {
                Some((Some(c), len)) => {
                    push(&mut block, line, c.encode_utf8(&mut [0; 4]).as_bytes());
                    i += len;
                }
                Some((None, len)) => {
                    entity = true;
                    i += len;
                }
                None => {
                    push(&mut block, line, b"&");
                    i += 1;
                }
            }
        } else {
            push(&mut block, line, rest.get(..1).unwrap_or_default());
            i += 1;
        }
    }
    let left_out = if entity {
        Some(LeftOut::Entity)
    } else if replaceable {
        Some(LeftOut::Replaceable)
    } else {
        None
    };
    (block, left_out, i)
}

/// The entity at the start of `rest`, which starts with `&`, and its
/// length: its character when it is one of XML's five or a numeric one
/// that names a character, none for any other. None when no entity
/// starts there: no name, or no `;` after it.
fn entity_at(rest: &[u8]) -> Option<(Option<char>, usize)> {
    let len = rest.iter().skip(1).position(|&c| {
        !(c.is_ascii_alphanumeric() || matches!(c, b'#' | b'.' | b'-' | b'_' | b':'))
    })?;
    if len == 0 || rest.get(1 + len) != Some(&b';') {
        return None;
    }
    let name = std::str::from_utf8(rest.get(1..1 + len)?).ok()?;
    let c = match name {
        "lt" => Some('<'),
        "gt" => Some('>'),
        "amp" => Some('&'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => match name.strip_prefix("#x") {
            Some(hex) => u32::from_str_radix(hex, 16).ok().and_then(char::from_u32),
            None => name
                .strip_prefix('#')
                .and_then(|dec| dec.parse::<u32>().ok())
                .and_then(char::from_u32),
        },
    };
    Some((c, len + 2))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(sgml: &str) -> (Vec<(String, Vec<u32>)>, Vec<LeftOut>) {
        let ex = examples(sgml.as_bytes());
        let blocks = ex
            .blocks
            .into_iter()
            .map(|b| (String::from_utf8(b.text).expect("UTF-8"), b.lines))
            .collect();
        (blocks, ex.left_out)
    }

    #[test]
    fn a_block_s_tags_are_dropped_and_its_entities_decoded() {
        let sgml = "<para>Example:\n\
                    <programlisting>\n\
                    SELECT <emphasis>a</emphasis> FROM t WHERE b &lt; 2 AND c &gt;= &#x31; &amp;&amp; d;<co id=\"x\"/>\n\
                    SELECT &quot;q&quot;, &apos;s&#39;; -- &amp; &unknown\n\
                    </programlisting></para>";
        assert_eq!(
            texts(sgml),
            (
                vec![(
                    "\nSELECT a FROM t WHERE b < 2 AND c >= 1 && d;\n\
                     SELECT \"q\", 's'; -- & &unknown\n"
                        .to_owned(),
                    vec![2, 3, 4, 5]
                )],
                vec![]
            )
        );
    }

    #[test]
    fn cdata_is_kept_as_it_is() {
        let sgml = "<programlisting><![CDATA[\nSELECT '<a>&amp;</a>';\n]]></programlisting>";
        assert_eq!(
            texts(sgml).0,
            [("\nSELECT '<a>&amp;</a>';\n".to_owned(), vec![1, 2, 3])]
        );
    }

    #[test]
    fn comments_go_and_keep_the_lines_true() {
        // A dropped comment's newlines are not the text's, but the lines
        // after it are still the file's.
        let sgml = "<programlisting>SELCT 1/0;<!-- a\ntypo -->\nSELECT 2;</programlisting>";
        assert_eq!(
            texts(sgml).0,
            [("SELCT 1/0;\nSELECT 2;".to_owned(), vec![1, 3])]
        );
    }

    #[test]
    fn blocks_with_other_entities_or_placeholders_are_left_out() {
        let sgml = "<programlisting>SELECT &version;</programlisting>\n\
                    <programlisting>DROP TABLE <replaceable>name</replaceable>;</programlisting>\n\
                    <programlisting>SELECT &zwsp;<replaceable>x</replaceable></programlisting>\n\
                    <programlisting>SELECT 1;</programlisting>";
        assert_eq!(
            texts(sgml),
            (
                vec![("SELECT 1;".to_owned(), vec![4])],
                vec![LeftOut::Entity, LeftOut::Replaceable, LeftOut::Entity]
            )
        );
    }

    #[test]
    fn only_programlisting_blocks_outside_comments_count() {
        let sgml = "<!-- <programlisting>SELECT 0;</programlisting> -->\n\
                    <![CDATA[<programlisting>SELECT 0;</programlisting>]]>\n\
                    <programlistingco><programlisting language=\"sql\">SELECT 1;</programlisting>\n\
                    <screen>SELECT 0;</screen><programlisting/>\n\
                    <programlisting attr='a>b'>SELECT 2;</programlisting>";
        assert_eq!(
            texts(sgml).0,
            [
                ("SELECT 1;".to_owned(), vec![3]),
                ("SELECT 2;".to_owned(), vec![5])
            ]
        );
    }

    #[test]
    fn numeric_entities_that_name_no_character_leave_a_block_out() {
        assert_eq!(
            texts("<programlisting>SELECT '&#xD800;';</programlisting>").1,
            [LeftOut::Entity]
        );
        assert_eq!(
            texts("<programlisting>SELECT '&#233;&#x1F600;';</programlisting>").0,
            [("SELECT 'é😀';".to_owned(), vec![1])]
        );
    }
}
