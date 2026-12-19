//! The language reference, a section at a time.
//!
//! An agent that has never seen a `.cypcb` file has to learn the language from
//! somewhere, and the page that teaches it is `docs/SYNTAX.md`. It is compiled
//! in, so the reference is always the one for the binary that will read the
//! file, and it is handed out by section because the whole of it is a long
//! read for somebody who wants to know how a zone is written.

const SYNTAX: &str = include_str!("../../../../../docs/SYNTAX.md");

/// A small board that uses most of the language.
const SAMPLE: &str = include_str!("../../../../../examples/blink.cypcb");

struct Section {
    level: usize,
    title: &'static str,
    start: usize,
}

/// Every heading in the reference, skipping `#` lines inside code fences.
fn sections() -> Vec<Section> {
    let mut found = Vec::new();
    let mut fenced = false;
    let mut start = 0;
    for line in SYNTAX.split_inclusive('\n') {
        if line.starts_with("```") {
            fenced = !fenced;
        }
        let level = line.bytes().take_while(|byte| *byte == b'#').count();
        if !fenced && level > 0 {
            found.push(Section {
                level,
                title: line[level..].trim(),
                start,
            });
        }
        start += line.len();
    }
    found
}

/// The sections there are, and one whole board.
pub fn contents() -> String {
    let mut text = String::from(
        "The sections of the .cypcb language reference. Ask again with `section` set to \
         any part of a title to read one.\n\n",
    );
    // The page's own table of contents is the list being written here.
    for section in sections()
        .iter()
        .filter(|section| section.level > 1 && section.title != "Table of Contents")
    {
        let indent = "  ".repeat(section.level - 2);
        text.push_str(&format!("{indent}- {}\n", section.title));
    }
    text.push_str("\nA whole board:\n\n```\n");
    text.push_str(SAMPLE);
    text.push_str("```\n");
    text
}

/// Every section whose title contains `wanted`, each down to the next heading
/// of its own level.
pub fn section(wanted: &str) -> Option<String> {
    let wanted = wanted.trim().to_lowercase();
    let all = sections();
    let mut text = String::new();
    let mut read_to = 0;
    for (index, section) in all.iter().enumerate() {
        // Level one is the title of the page, whose section is the page.
        if section.level == 1
            || section.start < read_to
            || !section.title.to_lowercase().contains(&wanted)
        {
            continue;
        }
        read_to = all[index + 1..]
            .iter()
            .find(|next| next.level <= section.level)
            .map_or(SYNTAX.len(), |next| next.start);
        text.push_str(&SYNTAX[section.start..read_to]);
    }
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_section_ends_where_the_next_of_its_level_begins() {
        let zones = section("zone definition").expect("the reference has it");
        assert!(zones.starts_with("## Zone Definition"));
        assert!(zones.contains("### Stitching a pour"), "its own parts");
        assert!(!zones.contains("## Trace Definition"), "and no more");
    }

    #[test]
    fn a_part_is_not_repeated_after_the_section_that_holds_it() {
        // "Net Definition" holds "Net Classes"; both titles match.
        let nets = section("net").expect("the reference has it");
        assert_eq!(nets.matches("### Net Classes").count(), 1);
    }

    #[test]
    fn a_hash_inside_a_code_block_is_not_a_heading() {
        let fenced: usize = SYNTAX.lines().filter(|l| l.starts_with("```")).count();
        assert_eq!(fenced % 2, 0, "the fences pair up");
        assert!(sections().iter().all(|s| !s.title.is_empty()));
    }
}
