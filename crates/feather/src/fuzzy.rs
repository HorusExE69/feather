//! Fuzzy matching for ctrl-p and the palette, VSCode style: the query's
//! characters must appear in order (case-insensitive), and the score favors
//! consecutive characters, word starts and matches in the file name.

/// The match score of `query` in `text` and the matched byte positions, or
/// `None` when `text` does not contain the query's characters in order.
/// `name_start` is where the file name starts in `text` (0 for a command).
pub fn score(query: &str, text: &str, name_start: usize) -> Option<(i64, Vec<usize>)> {
    let query: Vec<char> = query.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect();
    if query.is_empty() {
        return Some((0, Vec::new()));
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();

    // Greedy from the right end of the earliest possible window keeps this
    // linear and good enough: find the match, then score it.
    let mut positions = Vec::with_capacity(query.len());
    let mut qi = 0;
    for (i, &(_, c)) in chars.iter().enumerate() {
        if qi < query.len() && c.to_lowercase().next() == Some(query[qi]) {
            positions.push(i);
            qi += 1;
        }
    }
    if qi < query.len() {
        return None;
    }
    // Prefer the last occurrence of the first character that still allows a
    // full match within the file name, when there is one.
    if let Some(better) = match_in_name(&query, &chars, name_start) {
        positions = better;
    }

    let mut total: i64 = 0;
    for (k, &i) in positions.iter().enumerate() {
        let (byte, c) = chars[i];
        let previous = i.checked_sub(1).map(|p| chars[p].1);
        total += 1;
        if k > 0 && positions[k - 1] + 1 == i {
            total += 8; // consecutive
        }
        let word_start = match previous {
            None => true,
            Some(p) => matches!(p, '/' | '\\' | '_' | '-' | '.' | ' ') || (p.is_lowercase() && c.is_uppercase()),
        };
        if word_start {
            total += 6;
        }
        if byte >= name_start {
            total += 3; // in the file name rather than the folders
        }
    }
    // Shorter texts first, for the same matches.
    total -= (chars.len() as i64) / 8;
    let bytes = positions.iter().map(|&i| chars[i].0).collect();
    Some((total, bytes))
}

/// The query matched entirely inside the file name, if possible.
fn match_in_name(query: &[char], chars: &[(usize, char)], name_start: usize) -> Option<Vec<usize>> {
    let start = chars.iter().position(|&(b, _)| b >= name_start)?;
    let mut positions = Vec::with_capacity(query.len());
    let mut qi = 0;
    for (i, &(_, c)) in chars.iter().enumerate().skip(start) {
        if qi < query.len() && c.to_lowercase().next() == Some(query[qi]) {
            positions.push(i);
            qi += 1;
        }
    }
    (qi == query.len()).then_some(positions)
}

#[cfg(test)]
mod tests {
    use super::score;

    fn s(query: &str, path: &str) -> Option<i64> {
        let name_start = path.rfind('/').map(|i| i + 1).unwrap_or(0);
        score(query, path, name_start).map(|(score, _)| score)
    }

    #[test]
    fn characters_must_appear_in_order() {
        assert!(s("ftsp", "src/ft_split.c").is_some());
        assert!(s("FTSP", "src/ft_split.c").is_some(), "case-insensitive");
        assert!(s("psft", "src/ft_split.c").is_none());
        assert_eq!(s("", "anything"), Some(0));
    }

    #[test]
    fn better_matches_score_higher() {
        // The file name beats a match spread over folders.
        assert!(s("split", "src/ft_split.c") > s("split", "s/p/l/i/t.c"));
        // Consecutive characters beat scattered ones.
        assert!(s("main", "main.c") > s("main", "my_awesome_init.c"));
        // A shorter path wins for the same match.
        assert!(s("libft", "libft.h") > s("libft", "old/backup/libft.h"));
    }

    #[test]
    fn positions_point_at_the_matched_bytes() {
        let (_, positions) = score("fs", "src/ft_split.c", 4).unwrap();
        assert_eq!(positions, vec![4, 7]);
    }
}
