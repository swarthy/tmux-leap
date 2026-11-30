use std::collections::HashSet;

use crate::{Error, Result};

pub const DEFAULT_LABELS: &str = "sfnjklhodweimbuyvrgtaqpcxz/SFNJKLHODWEIMBUYVRGTAQPCXZ?";
pub const DEFAULT_SAFE_LABELS: &str = "sfnut/SFNLHMUGTZ?";

pub fn should_autojump(target_count: usize, labels: &str, safe_labels: &str) -> bool {
    if target_count == 0 {
        return false;
    }
    if labels.is_empty() && safe_labels.is_empty() {
        return true;
    }
    if safe_labels.is_empty() {
        return false;
    }
    let safe_count = safe_labels
        .chars()
        .filter(|character| !character.is_control())
        .count();
    labels.is_empty() || target_count - 1 <= safe_count
}

pub fn generate_labels(count: usize, alphabet: &str) -> Result<Vec<String>> {
    if count == 0 {
        return Ok(Vec::new());
    }

    let mut seen = HashSet::new();
    let chars: Vec<char> = alphabet
        .chars()
        .filter(|character| !character.is_control())
        .filter(|character| seen.insert(*character))
        .collect();
    let base = chars.len();
    if base == 0 || (base == 1 && count > 1) {
        return Err(Error::new(
            "label alphabet must contain at least two characters",
        ));
    }

    let mut length = 1_usize;
    let mut capacity = base;
    while capacity < count {
        length += 1;
        capacity = capacity
            .checked_mul(base)
            .ok_or_else(|| Error::new("too many labels requested"))?;
    }
    if length == 1 {
        return Ok(chars[..count].iter().map(char::to_string).collect());
    }

    let shorter_capacity = capacity / base;
    let single_count = if shorter_capacity == 1 {
        0
    } else {
        ((capacity - count) / (shorter_capacity - 1)).min(base)
    };
    let mut labels: Vec<String> = chars[..single_count].iter().map(char::to_string).collect();

    for prefix in &chars[single_count..] {
        append_descendants(&mut labels, prefix.to_string(), length - 1, &chars, count);
        if labels.len() == count {
            break;
        }
    }
    Ok(labels)
}

fn append_descendants(
    labels: &mut Vec<String>,
    prefix: String,
    remaining: usize,
    alphabet: &[char],
    count: usize,
) {
    if labels.len() == count {
        return;
    }
    if remaining == 0 {
        labels.push(prefix);
        return;
    }
    for character in alphabet {
        let mut child = prefix.clone();
        child.push(*character);
        append_descendants(labels, child, remaining - 1, alphabet, count);
        if labels.len() == count {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_prefix_free(labels: &[String], count: usize) {
        assert_eq!(labels.len(), count);
        let unique: HashSet<_> = labels.iter().collect();
        assert_eq!(unique.len(), count);
        for (index, label) in labels.iter().enumerate() {
            assert!(
                !labels
                    .iter()
                    .skip(index + 1)
                    .any(|other| { other.starts_with(label) || label.starts_with(other) })
            );
        }
    }

    #[test]
    fn copies_the_leap_default_label_sets() {
        assert_eq!(DEFAULT_LABELS.chars().count(), 54);
        assert_eq!(DEFAULT_SAFE_LABELS.chars().count(), 17);
        assert!(DEFAULT_LABELS.contains('/'));
        assert!(DEFAULT_LABELS.contains('?'));
        assert!(DEFAULT_LABELS.contains('S'));
        assert!(DEFAULT_LABELS.contains('Z'));
        assert!(
            DEFAULT_SAFE_LABELS
                .chars()
                .all(|label| DEFAULT_LABELS.contains(label))
        );
    }

    #[test]
    fn autojump_depends_on_the_remaining_safe_label_capacity() {
        assert!(should_autojump(1, DEFAULT_LABELS, DEFAULT_SAFE_LABELS));
        assert!(should_autojump(18, DEFAULT_LABELS, DEFAULT_SAFE_LABELS));
        assert!(!should_autojump(19, DEFAULT_LABELS, DEFAULT_SAFE_LABELS));
        assert!(!should_autojump(0, DEFAULT_LABELS, DEFAULT_SAFE_LABELS));
        assert!(!should_autojump(1, DEFAULT_LABELS, ""));
        assert!(should_autojump(100, "", DEFAULT_SAFE_LABELS));
        assert!(should_autojump(2, "", ""));
    }

    #[test]
    fn generates_boundaries_and_preserves_home_row_priority() {
        for base in 2..=8 {
            let alphabet = &DEFAULT_LABELS[..base];
            for count in [1, base - 1, base, base + 1, base * base, base * base + 1] {
                let labels = generate_labels(count, alphabet).unwrap();
                assert_prefix_free(&labels, count);
                assert!(labels[0].starts_with(alphabet.chars().next().unwrap()));
            }
        }
    }

    #[test]
    fn uses_single_character_labels_until_they_must_be_prefixes() {
        assert_eq!(generate_labels(3, "abc").unwrap(), ["a", "b", "c"]);
        assert_eq!(generate_labels(4, "abc").unwrap(), ["a", "b", "ca", "cb"]);
        assert_eq!(
            generate_labels(9, "abc").unwrap(),
            ["aa", "ab", "ac", "ba", "bb", "bc", "ca", "cb", "cc"]
        );
    }

    #[test]
    fn extends_beyond_two_characters() {
        let labels = generate_labels(10, "abc").unwrap();
        assert_prefix_free(&labels, 10);
        assert!(labels.iter().any(|label| label.len() == 3));
    }

    #[test]
    fn removes_duplicate_and_control_alphabet_characters() {
        assert_eq!(generate_labels(2, "a\nab").unwrap(), ["a", "b"]);
        assert!(generate_labels(2, "a").is_err());
        assert!(generate_labels(1, "\n").is_err());
        assert!(generate_labels(0, "").unwrap().is_empty());
    }
}
