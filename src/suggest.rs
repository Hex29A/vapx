//! "Did you mean": the closest of a list of names to something mistyped.

/// Levenshtein distance between two strings, by characters.
pub fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            cur.push((prev[j] + cost).min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// The candidate closest to `input`, if any is close enough to be a plausible typo: within an
/// edit distance that grows with the length, or one that contains the other.
pub fn closest<'a, I, S>(input: &str, candidates: I) -> Option<&'a str>
where
    I: IntoIterator<Item = &'a S>,
    S: AsRef<str> + 'a + ?Sized,
{
    let input_l = input.to_lowercase();
    let max = (input.chars().count() / 3).max(2);
    let mut best: Option<(&str, usize)> = None;
    for c in candidates {
        let c = c.as_ref();
        let cl = c.to_lowercase();
        let mut d = distance(&input_l, &cl);
        if input_l.len() >= 3 && (cl.contains(&input_l) || input_l.contains(&cl)) {
            d = d.min(1);
        }
        if d <= max && best.is_none_or(|(_, bd)| d < bd || (d == bd && c < best.unwrap().0)) {
            best = Some((c, d));
        }
    }
    best.map(|(c, _)| c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_counts_edits() {
        assert_eq!(distance("kitten", "sitting"), 3);
        assert_eq!(distance("", "abc"), 3);
        assert_eq!(distance("same", "same"), 0);
    }

    #[test]
    fn a_typo_finds_the_camera() {
        let names = vec!["entrance".to_string(), "garage".to_string(), "m1075-lab".to_string()];
        assert_eq!(closest("entrence", &names), Some("entrance"));
        assert_eq!(closest("garge", &names), Some("garage"));
        assert_eq!(closest("lab", &names), Some("m1075-lab"));
    }

    #[test]
    fn something_unrelated_finds_nothing() {
        let names = vec!["entrance".to_string(), "garage".to_string()];
        assert_eq!(closest("zzzzzz", &names), None);
        let none: Vec<String> = vec![];
        assert_eq!(closest("x", &none), None);
    }
}
